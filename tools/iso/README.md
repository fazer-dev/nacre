# Glass OS ISO

`glass-iso-builder` (the app) builds a bootable **Glass OS** image: a live Arch Linux system that starts the Glass desktop
with the graphical installer open (`glass-installer`), for BIOS and UEFI.

## Build it with the app
1. `cargo build --release`
2. `target/release/glass-iso-builder` (or "ISO Builder" in the Glass launcher). It checks your machine, asks for the
   administrator password (or uses the system dialog) and shows progress. The ISO appears in `build/iso/out/`.
3. "Try in a VM" starts it in QEMU with a blank 24 GB disk so you can run the installer safely.

Needs an Arch Linux host with `archiso` (`sudo pacman -S archiso libisoburn squashfs-tools dosfstools mtools`).

## Or from a terminal
`tools/iso/build-iso.sh [--name NAME] [--extra-packages "pkg ..."] [--serial] [--out DIR]`

## What is on the ISO
Arch base + Mesa/Vulkan/Xwayland/NetworkManager/PipeWire, the Glass desktop (session, shell, Files, installer) and the
installer's tools. Auto-login as `live` on tty1 starts Glass with the installer; tty2+ are plain consoles.

## Graphics
The boot menu has a second entry, **(safe graphics)**, which starts with `nomodeset` for screens that stay black.
On the installer's review page, **Graphics** is detected automatically (click to choose: NVIDIA, older NVIDIA, AMD,
Intel, hybrid laptop, virtual machine). NVIDIA gets `nvidia-open`, its tools and kernel mode setting. **Set up for
games** enables `multilib` and adds Steam, the 32-bit graphics libraries, GameMode, ntsync and a higher memory map
limit. From a terminal: `glass-installer --plan --graphics nvidia --gaming` prints the steps without changing
anything. AMD, Intel and hybrid set-ups are planned from detection tests only; only NVIDIA hardware was available.

## Test it automatically
`tools/iso/vmtest.py build/iso/out/glass-os-*.iso --out vmtest-out` boots the ISO in QEMU (UEFI, KVM), drives the
installer with the keyboard, reboots into the installed system and checks that Glass starts. Needs a build made with `--serial`.
