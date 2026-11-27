#!/usr/bin/env python3
"""Boot the Glass OS ISO in QEMU (UEFI, KVM), run the graphical installer by keyboard, reboot into the installed system and
check that it boots to the Glass desktop. Everything happens inside a throw-away VM and a throw-away virtual disk.

  tools/iso/vmtest.py ISO [--out DIR] [--disk-size 24G] [--keep] [--no-kvm] [--stage live|install|boot]

Evidence (screenshots of every installer page, the serial log, the installed system's session log) goes to --out.
Stages: `live` only boots the ISO and checks the installer opens; `install` also runs the install; default runs everything.
"""
import argparse, json, os, shutil, socket, subprocess, sys, tempfile, threading, time

KEYS = {" ": "spc", "-": "minus", ".": "dot", "_": ("shift", "minus"), "/": "slash"}

class Qmp:
    def __init__(self, path):
        self.s = socket.socket(socket.AF_UNIX)
        for _ in range(100):
            try:
                self.s.connect(path); break
            except OSError:
                time.sleep(0.1)
        self.f = self.s.makefile("rw")
        self.f.readline()
        self.cmd("qmp_capabilities")
    def cmd(self, name, **args):
        self.f.write(json.dumps({"execute": name, "arguments": args}) + "\n"); self.f.flush()
        while True:
            line = self.f.readline()
            if not line:
                return {}
            r = json.loads(line)
            if "return" in r or "error" in r:
                return r
    def key(self, *qcodes, hold=60):
        self.cmd("send-key", keys=[{"type": "qcode", "data": q} for q in qcodes], **{"hold-time": hold})
    def type(self, text):
        for ch in text:
            if ch.isupper():
                self.key("shift", ch.lower())
            elif ch in KEYS:
                k = KEYS[ch]
                self.key(*(k if isinstance(k, tuple) else (k,)))
            else:
                self.key(ch)
            time.sleep(0.04)
    def shot(self, path):
        self.cmd("screendump", filename=path, format="png")

class Serial:
    def __init__(self, path, logfile):
        self.buf = ""; self.lock = threading.Lock(); self.log = open(logfile, "w")
        self.s = socket.socket(socket.AF_UNIX)
        for _ in range(100):
            try:
                self.s.connect(path); break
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
            self.log.write(t); self.log.flush()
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

def qemu_cmd(args, iso, disk, vars_path, sock_dir, with_iso):
    code = "/usr/share/edk2/x64/OVMF_CODE.4m.fd"
    c = ["qemu-system-x86_64", "-machine", "q35", "-m", "4096", "-smp", "4", "-name", "glass-os-test",
         "-drive", f"if=pflash,format=raw,readonly=on,file={code}", "-drive", f"if=pflash,format=raw,file={vars_path}",
         "-drive", f"file={disk},if=virtio,format=qcow2",
         "-device", "virtio-vga", "-display", "none",
         "-device", "qemu-xhci", "-device", "usb-kbd", "-device", "usb-tablet",
         "-nic", "user,model=virtio-net-pci",
         "-serial", f"unix:{sock_dir}/serial.sock,server,nowait", "-qmp", f"unix:{sock_dir}/qmp.sock,server,nowait", "-no-reboot"]
    if not args.no_kvm:
        c += ["-enable-kvm", "-cpu", "host"]
    if with_iso:
        c += ["-drive", f"file={iso},media=cdrom,if=none,id=cd0,readonly=on", "-device", "ide-cd,drive=cd0,bootindex=0"]
    return c

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("iso"); ap.add_argument("--out", default="vmtest-out"); ap.add_argument("--disk-size", default="24G")
    ap.add_argument("--keep", action="store_true"); ap.add_argument("--no-kvm", action="store_true")
    ap.add_argument("--stage", default="all", choices=["live", "install", "all"])
    ap.add_argument("--user", default="tester"); ap.add_argument("--password", default="glass-test")
    args = ap.parse_args()
    iso = os.path.abspath(args.iso); out = os.path.abspath(args.out); os.makedirs(out, exist_ok=True)
    work = tempfile.mkdtemp(prefix="glass-vmtest-")
    disk = os.path.join(work, "disk.qcow2"); vars_path = os.path.join(work, "vars.fd")
    subprocess.check_call(["qemu-img", "create", "-f", "qcow2", disk, args.disk_size], stdout=subprocess.DEVNULL)
    shutil.copy("/usr/share/edk2/x64/OVMF_VARS.4m.fd", vars_path)
    results = {}
    def ok(name, cond, detail=""):
        results[name] = bool(cond)
        print(("[PASS] " if cond else "[FAIL] ") + name + (f" — {detail}" if detail else ""), flush=True)
        return cond

    def boot(with_iso, tag):
        sd = os.path.join(work, tag); os.makedirs(sd, exist_ok=True)
        p = subprocess.Popen(qemu_cmd(args, iso, disk, vars_path, sd, with_iso), stdout=subprocess.DEVNULL, stderr=open(os.path.join(out, f"qemu-{tag}.err"), "w"))
        q = Qmp(os.path.join(sd, "qmp.sock")); s = Serial(os.path.join(sd, "serial.sock"), os.path.join(out, f"serial-{tag}.log"))
        return p, q, s
    def stop(p, q):
        try:
            q.cmd("quit")
        except Exception:
            pass
        try:
            p.wait(timeout=20)
        except Exception:
            p.kill()

    # ------------------------------------------------------------------ 1. live ISO
    p, q, s = boot(True, "live")
    t0 = time.time()
    up = s.wait("installer window opened", 420) >= 0
    ok("the live ISO boots and the Glass desktop opens the graphical installer", up, f"{time.time()-t0:.0f}s" if up else s.tail())
    if not up:
        q.shot(os.path.join(out, "00-live-failed.png")); stop(p, q); sys.exit(1)
    time.sleep(3); q.shot(os.path.join(out, "01-installer-welcome.png"))
    if args.stage == "live":
        stop(p, q); return finish(results, out, work, args)

    # ------------------------------------------------------------------ 2. drive the installer
    steps = [("Disk", lambda: q.key("ret")), ("Account", lambda: (q.key("down"), time.sleep(.5), q.shot(os.path.join(out, "02-installer-disk.png")), q.key("ret")))]
    m = s.mark(); steps[0][1](); ok("Welcome -> Disk", s.wait("page Disk", 20, m) >= 0)
    time.sleep(1); m = s.mark(); steps[1][1](); ok("Disk chosen -> Account", s.wait("page Account", 20, m) >= 0)
    time.sleep(1)
    q.key("ret")                       # computer name: keep default
    q.type(args.user); q.key("ret")
    q.type(args.password); q.key("ret")
    q.type(args.password); q.key("ret")
    q.key("ret")                       # time zone: keep UTC
    time.sleep(.5); q.shot(os.path.join(out, "03-installer-account.png"))
    m = s.mark(); q.key("ret"); ok("Account filled in -> Review", s.wait("page Review", 20, m) >= 0)
    time.sleep(1); q.key("tab"); q.key("tab"); q.key("spc"); time.sleep(.5)   # past Graphics and Games to the confirmation; q.shot(os.path.join(out, "04-installer-review.png"))
    m = s.mark(); q.key("tab"); q.key("tab"); q.key("ret")
    ok("Install started", s.wait("page Install", 20, m) >= 0)
    t1 = time.time(); last = 0
    while time.time() - t1 < 1800:
        r = s.wait("GLASS-INSTALL: DONE", 20, m)
        if r >= 0:
            break
        if "GLASS-INSTALL: FAILED" in s.tail(20000):
            break
        if time.time() - last > 120:
            last = time.time(); q.shot(os.path.join(out, "05-installer-progress.png"))
    done = "GLASS-INSTALL: DONE" in s.tail(40000)
    q.shot(os.path.join(out, "06-installer-finished.png"))
    steps_seen = sorted(set(l.split("step ")[1].split(" ")[0] for l in s.tail(200000).splitlines() if "GLASS-INSTALL: step " in l))
    ok("the installer completed every step without errors", done, f"{time.time()-t1:.0f}s, steps seen: {steps_seen}" if done else s.tail(1500))
    stop(p, q)
    if not done or args.stage == "install":
        return finish(results, out, work, args)

    # ------------------------------------------------------------------ 3. boot the installed system
    p, q, s = boot(False, "installed")
    t2 = time.time()
    login = s.wait("login:", 300) >= 0
    ok("the installed system boots from the disk (no ISO)", login, f"{time.time()-t2:.0f}s" if login else s.tail())
    if login:
        s.send(args.user + "\n"); time.sleep(1.5); s.send(args.password + "\n"); time.sleep(3)
        def run(cmd, wait=4):
            mk = s.mark(); s.send(cmd + "\n"); time.sleep(wait)
            with s.lock:
                return s.buf[mk:]
        time.sleep(25)  # the desktop starts on tty1 (automatic login)
        out1 = run("pgrep -a glass-session; echo SESSION-END")
        ok("the Glass session (glass-session) is running on the installed system", "glass-session" in out1 and "--drm" in out1, out1.strip()[-200:])
        out2 = run("tail -n 12 ~/.local/state/glass-desktop/session.log; echo LOG-END", 3)
        open(os.path.join(out, "installed-session-log.txt"), "w").write(out2)
        out3 = run("systemctl is-active NetworkManager; id -un; hostnamectl --static; echo X-END", 3)
        ok("services and account are as configured", "active" in out3 and args.user in out3, out3.strip()[-200:])
    q.shot(os.path.join(out, "07-installed-desktop.png"))
    stop(p, q)
    return finish(results, out, work, args)

def finish(results, out, work, args):
    json.dump(results, open(os.path.join(out, "results.json"), "w"), indent=1)
    if not args.keep:
        shutil.rmtree(work, ignore_errors=True)
    bad = [k for k, v in results.items() if not v]
    print(f"{len(results) - len(bad)}/{len(results)} checks passed")
    sys.exit(1 if bad else 0)

main()
