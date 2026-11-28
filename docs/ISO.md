# Installation media: the ISO Creator

Open **ISO Creator** (installed with Nacre) or run `glass-iso-builder`. Choices are remembered in
`~/.config/glass-desktop/iso-recipe.json`.

| Tab | What it sets |
| --- | --- |
| Image | Live installer or flash writer, name, folders, carrying packages for installing without internet, serial console |
| Apps | Leaving out Firefox, VLC or Kitty; adding popular apps; more packages; Flatpak apps; AUR packages; a folder of `*.pkg.tar.zst` files |
| Defaults | Computer name, language, keyboard, time zone, encryption, automatic sign-in, login screen, firewall, drivers, games, appearance |
| Files | A folder copied into every new user's home; a folder laid over the system (like `/`); starting new users with your desktop settings |
| Build | Checklist, progress and log; trying the image in a virtual machine |

## The two kinds of image
* **Live installer**: starts a Nacre desktop to try, with the installer open. Installing asks for disk, account and
  options. Extra apps are on the live desktop too.
* **Flash writer**: starts straight into setup-less writing: choose a disk or partitions, optionally encrypt, write. The
  computer's first start says hello and asks for language, keyboard, account and look, then shows the login screen.

Both use the same installer (`glass-installer`; the kernel option `nacre.mode=flash` picks writing), both can encrypt
with LUKS, and both detect drivers for the computer they install on.

## Building
`tools/iso/build-iso.sh --help` lists the options the app passes. `glass-iso-builder --stage DIR` prepares a build of the saved choices and prints the command, for
building without the window. Packages come fresh from the Arch repositories at
every build. With archiso 87 or newer and a line for your user in `/etc/subuid`, images are built without root;
otherwise the app asks for the administrator password (given to `sudo`, never stored).

Notes:
* Copied files are readable by anyone who has the image. Do not include passwords or keys.
* Carrying all packages adds several gigabytes. Setting up games still needs the internet.
* AUR packages are built on your computer with `makepkg`; install `base-devel`, `git` and their build dependencies
  first. Read an AUR package before building it: it is code from other users.
* Flatpak apps are installed on the new computer at its first start, which needs the internet.

## What is on the medium
The Nacre programs and apps, the loading screen and recovery hook (the live medium also opens recovery when Esc is
held), the first-start service, the SDDM theme, wallpapers, the ISO Creator and what it builds from
(`/usr/share/glass-desktop/kit`), the package list (`/usr/share/glass-installer/packages-target.txt`) and your defaults
(`/usr/share/nacre`).
