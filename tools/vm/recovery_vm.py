#!/usr/bin/env python3
"""Boot Nacre's recovery hook in QEMU, without root: builds a start-up image with this machine's kernel and mkinitcpio,
a small stand-in installed system, and drives the screens through the QEMU monitor.

    python3 -I tools/vm/recovery_vm.py WORKDIR

Checks: a normal start goes straight through; holding Esc opens recovery; erasing removes the people and files and
sets up the first start; the terminal and the password reset work; the boot menu entry opens recovery. Screenshots and logs are left in WORKDIR."""
import os, shutil, socket, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
work = os.path.abspath(sys.argv[1])
os.makedirs(work, exist_ok=True)
KERNEL = "/boot/vmlinuz-linux"
VERSION = os.uname().release


def sh(*a, **k):
    return subprocess.run(a, check=True, **k)


def build_image():
    conf = os.path.join(work, "mkinitcpio.conf")
    open(conf, "w").write("MODULES=(virtio_pci virtio_blk virtio_gpu virtio_input ext4)\nBINARIES=()\nFILES=()\n"
                          "HOOKS=(base udev keyboard modconf block nacre-recovery filesystems)\nCOMPRESSION=zstd\n")
    env = dict(os.environ, NACRE_RECOVERY=os.path.join(ROOT, "target/release/glass-recovery"))
    image = os.path.join(work, "initramfs.img")
    # without root, a few of this machine's own files cannot be read, so look at what was reported instead of the status
    log = subprocess.run(["mkinitcpio", "-c", conf, "-D", os.path.join(ROOT, "assets/boot/initcpio"), "-D", "/usr/lib/initcpio",
                          "-k", VERSION, "-g", image], env=env, capture_output=True, text=True)
    text = log.stdout + log.stderr
    open(os.path.join(work, "mkinitcpio.log"), "w").write(text)
    bad = [line for line in text.split("\n") if "==> ERROR" in line]
    if bad or not os.path.exists(image):
        sys.exit("the start-up image was not built:\n" + "\n".join(bad or [text[-2000:]]))


def build_root():
    fake = os.path.join(work, "fake")
    shutil.rmtree(fake, ignore_errors=True)
    for d in ["etc/sddm.conf.d", "usr/bin", "usr/lib", "home/ada", "root", "var/log", "var/tmp", "proc", "sys", "dev", "run", "tmp"]:
        os.makedirs(os.path.join(fake, d), exist_ok=True)
    for link, to in [("bin", "usr/bin"), ("sbin", "usr/bin"), ("lib", "usr/lib"), ("lib64", "usr/lib"), ("usr/lib64", "lib")]:
        os.symlink(to, os.path.join(fake, link))
    # bash and what it needs, so that commands can run inside
    shutil.copy("/usr/bin/bash", os.path.join(fake, "usr/bin/bash"))
    for line in subprocess.check_output(["ldd", "/usr/bin/bash"], text=True).split("\n"):
        for word in line.split():
            if word.startswith("/"):
                shutil.copy(os.path.realpath(word), os.path.join(fake, "usr/lib", os.path.basename(word)))
                break

    def put(path, text, mode=0o644):
        p = os.path.join(fake, path)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        open(p, "w").write(text)
        os.chmod(p, mode)

    put("etc/os-release", "ID=arch\nNAME=Nacre\n")
    put("etc/passwd", "root:x:0:0::/root:/usr/bin/bash\nada:x:1000:1000::/home/ada:/usr/bin/bash\n")
    put("home/ada/diary", "secret\n")
    put("etc/sddm.conf.d/10-glass.conf", "[Autologin]\nUser=ada\n")
    put("usr/bin/glass-installer", "", 0o755)
    for tool in ["userdel", "passwd", "systemctl"]:
        put("usr/bin/" + tool, f'#!/usr/bin/bash\necho "{tool} $*" >> /var/log/calls\n', 0o755)
    put("usr/bin/chpasswd", '#!/usr/bin/bash\nread -r line\necho "chpasswd $line" >> /var/log/calls\n', 0o755)
    put("usr/bin/fakeinit", "#!/usr/bin/bash\necho NACRE-BOOTED > /dev/ttyS0\nread -t 60 < /dev/ttyS0\n", 0o755)
    img = os.path.join(work, "root.img")
    if os.path.exists(img):
        os.remove(img)
    sh("mke2fs", "-q", "-t", "ext4", "-d", fake, img, "200M")  # disks under 128 MB are not listed


class Machine:
    def __init__(self, name, extra=""):
        self.mon = os.path.join(work, "mon.sock")
        self.serial = os.path.join(work, name + ".serial")
        for f in [self.mon, self.serial]:
            if os.path.exists(f):
                os.remove(f)
        self.p = subprocess.Popen([
            "qemu-system-x86_64", "-enable-kvm", "-m", "1024", "-smp", "2", "-no-reboot",
            "-kernel", KERNEL, "-initrd", os.path.join(work, "initramfs.img"),
            "-append", f"root=/dev/vda rw init=/usr/bin/fakeinit quiet loglevel=3 console=tty0 {extra}",
            "-drive", f"file={work}/root.img,if=virtio,format=raw",
            "-vga", "none", "-device", "virtio-vga,xres=1280,yres=800", "-display", "none",
            # a keyboard on USB, which turns up late, as well as the built-in kind
            "-device", "qemu-xhci", "-device", "usb-kbd",
            "-serial", "file:" + self.serial, "-monitor", f"unix:{self.mon},server,nowait"])
        for _ in range(100):
            if os.path.exists(self.mon):
                break
            time.sleep(0.05)
        self.s = socket.socket(socket.AF_UNIX)
        self.s.connect(self.mon)
        self.s.settimeout(5)
        self._prompt()

    def _prompt(self):
        data = b""
        while b"(qemu) " not in data:
            data += self.s.recv(4096)

    def cmd(self, c):
        self.s.sendall((c + "\n").encode())
        self._prompt()

    def keys(self, *ks, pause=0.25):
        for k in ks:
            self.cmd("sendkey " + k)
            time.sleep(pause)

    def type(self, text):
        names = {" ": "spc", ">": "shift-dot", "/": "slash", "-": "minus", ".": "dot", "\n": "ret"}
        self.keys(*[names.get(c, "shift-" + c.lower() if c.isupper() else c) for c in text], pause=0.08)

    def shot(self, name):
        ppm = os.path.join(work, name + ".ppm")
        self.cmd("screendump " + ppm)
        time.sleep(0.3)
        sh("magick", ppm, os.path.join(work, name + ".png"))
        os.remove(ppm)

    def booted(self, wait):
        end = time.time() + wait
        while time.time() < end:
            if os.path.exists(self.serial) and "NACRE-BOOTED" in open(self.serial, errors="replace").read():
                return True
            time.sleep(0.2)
        return False

    def quit(self):
        self.p.kill()
        self.p.wait()


def debugfs(cmd):
    return subprocess.run(["debugfs", "-R", cmd, os.path.join(work, "root.img")], capture_output=True, text=True).stdout


failed = 0


def check(what, ok):
    global failed
    print(("ok    " if ok else "FAIL  ") + what, flush=True)
    failed += 0 if ok else 1


build_image()
build_root()

m = Machine("normal")
start = time.time()
check("a normal start goes straight to the system", m.booted(40))
print(f"      ({time.time() - start:.1f} s from power-on)")
m.shot("0-normal")
m.quit()

m = Machine("held")
# QEMU does not repeat a held key as keyboards do (and forgets one pressed before the driver is ready), so repeat it here
end = time.time() + 5
while time.time() < end:
    m.cmd("sendkey esc 30")
    time.sleep(0.05)
time.sleep(2)
m.shot("1-menu")
check("holding Esc stops the start", not m.booted(1))
# down to "Erase this computer", open it, type the word, move to the button
m.keys("down", "down", "down", "ret")
time.sleep(1.5)
m.shot("2-erase")
m.keys("shift-e", "shift-r", "shift-a", "shift-s", "shift-e", pause=0.15)
m.keys("tab", "ret")
time.sleep(3)
m.shot("3-erased")
calls = debugfs("cat /var/log/calls")
check("the people were removed and the first start set up", "userdel -f -r ada" in calls and "systemctl enable nacre-setup" in calls)
check("their files are gone", "diary" not in debugfs("ls /home/ada"))
check("the first-start flag is there", "first-boot" in debugfs("ls /var/lib/nacre"))
m.quit()

m = Machine("terminal", "nacre.recovery")
time.sleep(7)
m.keys("down", "down", "down", "down", "ret")
time.sleep(3)
m.type("echo here >/var/log/term\n")
time.sleep(0.5)
m.shot("4-terminal")
m.type("exit\n")
time.sleep(2)
m.shot("5-back-from-terminal")
check("the terminal works inside the installed system", "here" in debugfs("cat /var/log/term"))
# the menu is back (at its first tile): reset a password for the first account
m.keys("down", "down", "ret")
time.sleep(2)
m.shot("6-reset")
m.keys("tab", "tab")
m.type("newpass1\n")
m.type("newpass1\n")
time.sleep(3)
m.shot("7-changed")
check("a password is set from the recovery screens", "chpasswd ada:newpass1" in debugfs("cat /var/log/calls"))
m.keys("ret")
m.keys("down", "ret")
time.sleep(2)
m.shot("8-disks")
m.quit()

m = Machine("menu-entry", "nacre.recovery")
time.sleep(7)
m.shot("9-from-boot-menu")
# the first tile starts the computer
m.keys("ret")
check("'Start Nacre' carries on starting", m.booted(30))
m.quit()
print(f"{failed} failed")
sys.exit(1 if failed else 0)
