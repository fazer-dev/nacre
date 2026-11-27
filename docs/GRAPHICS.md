# Graphics and games

**Settings → Displays → Graphics** (or search "Graphics") shows the graphics cards and checks, by reading files only:
NVIDIA driver loaded and matching the installed one (a mismatch means "restart"), kernel mode setting, Vulkan, 32-bit
graphics libraries, Steam, Proton versions, THE FINALS, fast thread sync (`/dev/ntsync`), the memory map limit and
GameMode. Buttons open NVIDIA Settings and the Task Manager's graphics page. Variable refresh rate is on the Displays
page. On computers with two graphics cards, right-click an application in the launcher → *Run on the other graphics
card* (PRIME offload variables).

Nothing is changed on the system. Fixes that need an administrator, if a check fails:
- 32-bit libraries: enable `[multilib]` in `/etc/pacman.conf`, then `sudo pacman -S lib32-nvidia-utils` (AMD:
  `lib32-vulkan-radeon`, Intel: `lib32-vulkan-intel`).
- Kernel mode setting: add `nvidia_drm.modeset=1` to the kernel options.
- ntsync: `sudo modprobe ntsync` (and `/etc/modules-load.d/ntsync.conf`).
- Memory map limit: `vm.max_map_count = 1048576` in `/etc/sysctl.d/`.
- GameMode: `sudo pacman -S gamemode lib32-gamemode`.

## THE FINALS
**Not tested here** (not installed on this computer). Reports checked on 2026-11-27 say it runs on Linux through Steam
Proton with its anti-cheat supported, currently needing **Proton Experimental**; the developer does not officially
support Linux, and updates have broken it before.
- GamingOnLinux, October 2026: <https://www.gamingonlinux.com/2026/10/the-finals-gets-a-huge-update-with-enhanced-destruction-and-a-free-for-all-mode/>
- GamingOnLinux anti-cheat list: <https://www.gamingonlinux.com/anticheat/>
- PC Gamer, developers on SteamOS support (2025): <https://www.pcgamer.com/games/fps/there-are-no-plans-to-drop-support-for-steamos-the-finals-devs-commit-to-steam-deck-and-linux-players-despite-new-kernel-level-anti-cheat/>

Install it in Steam, pick Proton Experimental under the game's *Properties → Compatibility*, and use the Glass session
on a real display (fullscreen games go directly to the screen). Performance in a Glass session is unmeasured.

## Not done
Changing clocks, fan curves or power limits (needs administrator rights: use NVIDIA Settings or `nvidia-smi`).
