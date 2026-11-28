# Starting a Nacre computer

## A normal start
GRUB has no wait and shows nothing; the kernel starts quietly; the loading screen is the mark with a small bar under it
(`assets/boot/plymouth`, a Plymouth script theme). An encrypted computer asks for its passphrase on that screen.

## Recovery: hold Esc
The start-up image carries the `nacre-recovery` hook (`assets/boot/initcpio`). After the keyboard and disks are ready,
and before anything is unlocked or mounted, `glass-recovery --held` looks at the keyboards (about a tenth of a second).
If Esc is held, the recovery screens open:

| Choice | What it does |
| --- | --- |
| Start Nacre | Carries on starting |
| Disk utility | The installer's partition editor. Changes are queued and applied only after pressing Apply twice |
| Reset a password | Sets a new password for an account (or root) |
| Erase this computer | Type `ERASE`. Removes accounts, passwords, home folders, saved networks and Bluetooth pairings, then arranges the first-start setup. The system and its apps stay |
| Recovery terminal | A text-only shell inside the installed system (`pacman`, `journalctl`, `mkinitcpio -P`, `grub-mkconfig`) |

An encrypted computer asks for its passphrase before password reset, erasing or the terminal. Without encryption, anyone
with the computer in their hands can reset a password here, as with any Linux rescue medium; encryption is the protection.

The boot menu also has a **Nacre Recovery** entry (`/etc/grub.d/41_nacre_recovery`, kernel option `nacre.recovery`). It is
the way in if the firmware or GRUB takes the Esc key first. If no screen can be drawn, a numbered text menu appears.

Erasing is not secure wiping: deleted files can be recovered from an unencrypted disk with forensic tools.

## First start
A flashed or erased computer has `/var/lib/nacre/first-boot`. `nacre-setup.service` then runs
`glass-installer --setup` full screen (hello, language, keyboard, time zone, account, look) and the login screen is held
back. Finishing removes the flag and disables the service.

## Testing
`python3 -I tools/vm/recovery_vm.py WORKDIR` boots the hook in QEMU without root, using this machine's kernel and a
stand-in installed system: normal start, holding Esc, erase, terminal, password reset and the boot menu entry. QEMU does
not repeat held keys as keyboards do, so the test repeats Esc itself. The Plymouth theme and GRUB entry need an installed
system to be seen.
