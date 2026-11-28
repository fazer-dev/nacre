# Nacre images

See [docs/ISO.md](../../docs/ISO.md) for the ISO Creator and [docs/BOOT.md](../../docs/BOOT.md) for how installed
computers start.

```sh
tools/iso/build-iso.sh [--name NAME] [--type live|flash] [--offline] [--extra-packages "pkg ..."] [--serial]
tools/iso/vmtest.py ISO [--flash] [--encrypt] [--out DIR]     # QEMU: install, first start, sign in, recovery
tools/vm/try.sh [live|flash] [--fresh]                        # try an image yourself in a window
```
Needs an Arch Linux host with `archiso`, `libisoburn`, `squashfs-tools`, `dosfstools` and `mtools`. `vmtest.py` needs
an image built with `--serial`, KVM and OVMF.

On the installer's options page, graphics are detected (or chosen). AMD, Intel and hybrid set-ups are planned from
detection tests only; only NVIDIA hardware and virtual machines were available.
