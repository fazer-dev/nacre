#!/usr/bin/env python3
"""Boot a Nacre ISO in QEMU (UEFI, KVM) and check the whole path with the keyboard, inside a throw-away VM and disk:
the live medium (or flash writer) installs, the installed computer starts, a flashed one sets itself up, the login screen
signs in to the desktop, and holding Esc opens recovery.

  tools/iso/vmtest.py ISO [--flash] [--encrypt] [--out DIR] [--disk-size 24G] [--keep] [--no-kvm] [--stage live|install|all]

--flash expects an image built with `--type flash`, --offline one built with `--offline` (the machine then has no
network). The image must have been built with --serial. Evidence (screenshots,
serial logs, results.json) goes to --out.
"""
import argparse, json, os, re, shutil, socket, subprocess, sys, tempfile, threading, time

KEYS = {" ": "spc", "-": "minus", ".": "dot", "_": ("shift", "minus"), "/": "slash"}


def plain(text):
    """What a terminal would show: without the escape sequences the shell writes around its output."""
    text = re.sub(r"\x1b\][^\x07\x1b]*(\x07|\x1b\\)", "", text)
    text = re.sub(r"\x1bP.*?\x1b\\", "", text)
    return re.sub(r"\x1b[\[(][0-9;?]*[ -/]*[@-~]", "", text).replace("\r", "")


class Qmp:
    def __init__(self, path):
        self.s = socket.socket(socket.AF_UNIX)
        for _ in range(100):
            try:
                self.s.connect(path)
                break
            except OSError:
                time.sleep(0.1)
        self.f = self.s.makefile("rw")
        self.f.readline()
        self.cmd("qmp_capabilities")

    def cmd(self, name, **args):
        self.f.write(json.dumps({"execute": name, "arguments": args}) + "\n")
        self.f.flush()
        while True:
            line = self.f.readline()
            if not line:
                return {}
            r = json.loads(line)
            if "return" in r or "error" in r:
                return r

    def key(self, *qcodes, hold=60, pause=0.35):
        self.cmd("send-key", keys=[{"type": "qcode", "data": q} for q in qcodes], **{"hold-time": hold})
        time.sleep(pause)

    def type(self, text):
        for ch in text:
            if ch.isupper():
                self.key("shift", ch.lower(), pause=0.08)
            elif ch in KEYS:
                k = KEYS[ch]
                self.key(*(k if isinstance(k, tuple) else (k,)), pause=0.08)
            else:
                self.key(ch, pause=0.08)

    def last(self):
        """Back to the last control of the page (its main button) and press it."""
        self.key("shift", "tab")
        self.key("ret")

    def shot(self, path):
        self.cmd("screendump", filename=path, format="png")


class Serial:
    def __init__(self, path, logfile):
        self.buf = ""
        self.lock = threading.Lock()
        self.log = open(logfile, "w")
        self.s = socket.socket(socket.AF_UNIX)
        for _ in range(100):
            try:
                self.s.connect(path)
                break
            except OSError:
                time.sleep(0.1)
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        while True:
            try:
                d = self.s.recv(4096)
            except OSError:
                return
            if not d:
                return
            t = d.decode("utf-8", "replace")
            self.log.write(t)
            self.log.flush()
            with self.lock:
                self.buf += t

    def send(self, text):
        self.s.sendall(text.encode())

    def wait(self, pat, timeout, since=0):
        t0 = time.time()
        while time.time() - t0 < timeout:
            with self.lock:
                i = self.buf.find(pat, since)
                if i >= 0:
                    return i + len(pat)
            time.sleep(0.3)
        return -1

    def mark(self):
        with self.lock:
            return len(self.buf)

    def tail(self, n=1500):
        with self.lock:
            return self.buf[-n:]


class Test:
    def __init__(self, args):
        self.args = args
        self.out = os.path.abspath(args.out)
        os.makedirs(self.out, exist_ok=True)
        self.work = tempfile.mkdtemp(prefix="nacre-vmtest-", dir=self.out)
        self.disk = os.path.join(self.work, "disk.qcow2")
        self.vars = os.path.join(self.work, "vars.fd")
        subprocess.check_call(["qemu-img", "create", "-f", "qcow2", self.disk, args.disk_size], stdout=subprocess.DEVNULL)
        shutil.copy("/usr/share/edk2/x64/OVMF_VARS.4m.fd", self.vars)
        self.results = {}
        self.boots = 0
        self.p = self.q = self.s = None

    def ok(self, name, cond, detail=""):
        self.results[name] = bool(cond)
        print(("[PASS] " if cond else "[FAIL] ") + name + (f" — {detail}" if detail else ""), flush=True)
        return bool(cond)

    def shot(self, name):
        self.q.shot(os.path.join(self.out, name + ".png"))

    def boot(self, tag, with_iso):
        self.boots += 1
        sd = os.path.join(self.work, f"s{self.boots}")
        os.makedirs(sd)
        code = "/usr/share/edk2/x64/OVMF_CODE.4m.fd"
        firmware = [] if self.args.bios else ["-drive", f"if=pflash,format=raw,readonly=on,file={code}", "-drive", f"if=pflash,format=raw,file={self.vars}"]
        c = ["qemu-system-x86_64", "-machine", "q35", "-m", "4096", "-smp", "4", "-name", "nacre-test", *firmware,
             "-drive", f"file={self.disk},if=virtio,format=qcow2",
             "-device", "virtio-vga", "-display", "none",
             "-device", "qemu-xhci", "-device", "usb-kbd", "-device", "usb-tablet",
             "-nic", "none" if self.args.offline else "user,model=virtio-net-pci",
             "-serial", f"unix:{sd}/serial.sock,server,nowait", "-qmp", f"unix:{sd}/qmp.sock,server,nowait", "-no-reboot"]
        if not self.args.no_kvm:
            c += ["-enable-kvm", "-cpu", "host"]
        if with_iso:
            c += ["-drive", f"file={os.path.abspath(self.args.iso)},media=cdrom,if=none,id=cd0,readonly=on", "-device", "ide-cd,drive=cd0,bootindex=0"]
        self.p = subprocess.Popen(c, stdout=subprocess.DEVNULL, stderr=open(os.path.join(self.out, f"qemu-{tag}.err"), "w"))
        self.q = Qmp(os.path.join(sd, "qmp.sock"))
        self.s = Serial(os.path.join(sd, "serial.sock"), os.path.join(self.out, f"serial-{tag}.log"))

    def stop(self):
        try:
            # a machine that has restarted or switched off is already gone
            if self.p.poll() is None:
                self.q.cmd("quit")
            else:
                self.q.f = open(os.devnull, "w")
        except Exception:
            pass
        try:
            self.p.wait(timeout=20)
        except Exception:
            self.p.kill()

    def page(self, name, action, timeout=30):
        """Do `action` and wait for the installer to say it reached `name`."""
        m = self.s.mark()
        action()
        good = self.s.wait(f"page {name}", timeout, m) >= 0
        self.ok(f"reached {name}", good, "" if good else self.s.tail(600))
        if not good:
            self.shot(f"failed-before-{name}")
            raise SystemExit(self.finish())
        time.sleep(1.0)

    def account(self):
        a, q = self.args, self.q
        q.type(a.user)
        q.key("ret")
        q.type(a.password)
        q.key("ret")
        q.type(a.password)
        q.key("ret")

    def run_install_steps(self, tag, since):
        t1 = time.time()
        last = 0
        while time.time() - t1 < 2400:
            if self.s.wait("GLASS-INSTALL: DONE", 20, since) >= 0:
                break
            if self.s.wait("GLASS-INSTALL: FAILED", 0.1, since) >= 0:
                break
            if time.time() - last > 120:
                last = time.time()
                self.shot(f"{tag}-progress")
        done = self.s.wait("GLASS-INSTALL: DONE", 1, since) >= 0
        time.sleep(1)
        self.shot(f"{tag}-finished")
        return self.ok(f"{tag}: every step finished without errors", done, f"{time.time() - t1:.0f}s" if done else self.s.tail(2500))

    def install(self):
        a = self.args
        self.boot("medium", True)
        t0 = time.time()
        up = self.s.wait("installer window opened", 420) >= 0
        self.ok("the medium boots and opens the installer", up, f"{time.time() - t0:.0f}s" if up else self.s.tail())
        if not up:
            self.shot("00-medium-failed")
            return False
        time.sleep(6)
        self.shot("01-hello")
        q = self.q
        self.page("Welcome", lambda: q.key("spc"))
        self.shot("02-welcome")
        self.page("Region", lambda: q.key("ret"))
        self.shot("03-region")
        self.page("Where", q.last)
        q.key("down")
        self.shot("04-where")
        self.page("Encrypt", q.last)
        if a.encrypt:
            q.key("spc")
            q.key("tab")
            q.type(a.passphrase)
            q.key("ret")
            q.type(a.passphrase)
            self.shot("05-encrypt")
            advance = lambda: q.key("ret")
        else:
            self.shot("05-encrypt")
            advance = q.last
        if a.flash:
            self.page("Options", advance)
        else:
            self.page("Account", advance)
            self.account()
            self.shot("06-account")
            self.page("Options", lambda: q.key("ret"))
        self.shot("07-options")
        self.page("Review", q.last)
        q.key("spc")
        self.shot("08-review")
        m = self.s.mark()
        self.page("Install", lambda: (q.key("tab"), q.key("tab"), q.key("ret")))
        done = self.run_install_steps("09-install", m)
        self.stop()
        return done

    def unlock(self):
        if self.args.encrypt:
            time.sleep(14)
            self.shot("10-passphrase")
            self.q.type(self.args.passphrase)
            self.q.key("ret")

    def first_start(self):
        self.boot("first-start", False)
        self.unlock()
        up = self.s.wait("installer window opened", 300) >= 0
        self.ok("a flashed computer starts into setup", up, "" if up else self.s.tail())
        if not up:
            self.shot("11-setup-failed")
            return False
        time.sleep(6)
        self.shot("11-setup-hello")
        q = self.q
        self.page("Region", lambda: q.key("spc"))
        self.shot("12-setup-region")
        self.page("Account", q.last)
        self.account()
        self.shot("13-setup-account")
        self.page("Appearance", lambda: q.key("ret"))
        self.shot("14-setup-appearance")
        self.page("Review", q.last)
        m = self.s.mark()
        self.page("Install", q.last)
        done = self.run_install_steps("15-setup", m)
        if done:
            q.key("ret")  # Restart now
            gone = self.p.wait(timeout=120) is not None
            self.ok("finishing setup restarts the computer", gone)
        self.stop()
        return done

    def run(self, cmd, wait=4):
        m = self.s.mark()
        self.s.send(cmd + "\n")
        time.sleep(wait)
        with self.s.lock:
            return plain(self.s.buf[m:])

    def installed(self):
        a = self.args
        self.boot("installed", False)
        t = time.time()
        self.unlock()
        login = self.s.wait("login:", 300) >= 0
        self.ok("the installed system boots from the disk", login, f"{time.time() - t:.0f}s" if login else self.s.tail())
        if not login:
            self.shot("16-boot-failed")
            return
        time.sleep(15)
        self.shot("16-login-screen")
        self.s.send(a.user + "\n")
        time.sleep(1.5)
        self.s.send(a.password + "\n")
        time.sleep(4)
        o = self.run("pgrep -af sddm-greeter | head -3; echo END-1")
        self.ok("the login screen is showing", "--socket" in o, o.strip()[-300:])
        o = self.run("systemctl is-active NetworkManager ufw apparmor; id -un; test -e /var/lib/nacre/first-boot || echo NO-FLAG; echo END-2")
        self.ok("services, firewall and account are as chosen", o.split().count("active") >= 3 and a.user in o and "NO-FLAG" in o, o.strip()[-400:])
        o = self.run("echo " + a.password + " | sudo -S ufw status 2>/dev/null; cat /proc/cmdline; echo END-3", 6)
        self.ok("the firewall is on", "Status: active" in o, o.strip()[-400:])
        if a.encrypt:
            self.ok("the system disk is encrypted", "cryptdevice=UUID=" in o)
        o = self.run("ls /usr/local/bin/ | tr '\\n' ' '; ls /usr/share/plymouth/themes/nacre /etc/initcpio/hooks; command -v mkarchiso; echo END-4")
        self.ok("the Nacre apps, theme, recovery hook and ISO tools are installed", all(w in o for w in ["glass-iso-builder", "glass-firewall", "glass-recovery", "nacre.script", "nacre-recovery", "mkarchiso"]), o.strip()[-500:])
        for pair in a.check:
            cmd, want = pair.split("::", 1)
            o = self.run(cmd + "; echo END-C", 4)
            # what the command printed, not the echo of the command itself
            printed = o.split("\n", 1)[-1]
            self.ok(f"{cmd} shows {want}", want in printed, printed.strip()[-300:])
        # sign in at the login screen with the keyboard
        self.q.type(a.password)
        self.q.key("ret")
        time.sleep(30)
        self.shot("17-desktop")
        o = self.run("pgrep -a glass-session; echo END-5")
        self.ok("signing in starts the Nacre desktop", "--drm" in o, o.strip()[-300:])
        o = self.run("tail -n 25 ~/.local/state/glass-desktop/session.log; echo END-6")
        open(os.path.join(self.out, "installed-session-log.txt"), "w").write(o)
        m = self.s.mark()
        self.s.send("echo " + a.password + " | sudo -S reboot\n")
        self.s.wait("reboot", 30, m)
        try:
            self.p.wait(timeout=90)
        except subprocess.TimeoutExpired:
            pass
        self.stop()

    def recovery(self):
        self.boot("recovery", False)
        # the start-up image says what it runs; (this kernel is too quiet to announce itself)
        started = self.s.wait(":: running early hook", 120) >= 0
        end = time.time() + 12
        while started and time.time() < end:
            # QEMU does not repeat a held key as a keyboard would
            self.q.key("esc", hold=30, pause=0.05)
        time.sleep(4)
        self.shot("18-recovery")
        # nothing after the recovery hook may have run yet
        stayed = self.s.wait(":: running hook [plymouth]", 4) < 0
        self.ok("holding Esc stops at the recovery screens", started and stayed, "see 18-recovery.png")
        self.q.key("ret")  # Start Nacre
        self.unlock()
        self.ok("recovery carries on starting", self.s.wait("login:", 240) >= 0, self.s.tail(400))
        self.stop()

    def finish(self):
        json.dump(self.results, open(os.path.join(self.out, "results.json"), "w"), indent=1)
        if self.p and self.p.poll() is None:
            self.p.kill()
        if not self.args.keep:
            shutil.rmtree(self.work, ignore_errors=True)
        bad = [k for k, v in self.results.items() if not v]
        print(f"{len(self.results) - len(bad)}/{len(self.results)} checks passed")
        return 1 if bad else 0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("iso")
    ap.add_argument("--out", default="vmtest-out")
    ap.add_argument("--disk-size", default="24G")
    ap.add_argument("--keep", action="store_true")
    ap.add_argument("--no-kvm", action="store_true")
    ap.add_argument("--flash", action="store_true")
    ap.add_argument("--encrypt", action="store_true")
    ap.add_argument("--stage", default="all", choices=["live", "install", "all"])
    ap.add_argument("--user", default="tester")
    ap.add_argument("--password", default="glass-test")
    ap.add_argument("--passphrase", default="ocean pearl")
    ap.add_argument("--resume", help="work folder of an earlier run (--keep): start from its disk, without installing")
    ap.add_argument("--bios", action="store_true", help="start the machine the old way (BIOS) instead of UEFI")
    ap.add_argument("--offline", action="store_true", help="give the machine no network: the image must carry everything")
    ap.add_argument("--check", action="append", default=[], metavar="COMMAND::TEXT", help="run on the installed system and expect TEXT")
    args = ap.parse_args()
    t = Test(args)
    try:
        if args.resume:
            for name in ["disk.qcow2", "vars.fd"]:
                shutil.copy(os.path.join(args.resume, name), os.path.join(t.work, name))
            if not args.flash or t.first_start():
                t.installed()
                t.recovery()
        elif args.stage == "live":
            t.boot("medium", True)
            up = t.s.wait("installer window opened", 420) >= 0
            t.ok("the medium boots and opens the installer", up, "" if up else t.s.tail())
            time.sleep(6)
            t.shot("01-hello")
            if up:
                t.page("Welcome", lambda: t.q.key("spc"))
                time.sleep(2)
                t.shot("02-welcome")
                # the installer's window still has the keyboard
                t.page("Region", lambda: t.q.key("ret"))
                t.shot("03-region")
            t.stop()
        elif t.install() and args.stage == "all":
            if not args.flash or t.first_start():
                t.installed()
                t.recovery()
    finally:
        code = t.finish()
    sys.exit(code)


if __name__ == "__main__":
    main()
