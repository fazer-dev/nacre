# Task Manager

Open with **Ctrl+Shift+Esc**, the **GPU** reading in the taskbar, a right-click on an empty part of the taskbar or the desktop, the launcher, or Settings → General.

- **Processes**: apps (processes that own a window), your background processes, system processes. Columns name, PID, CPU % (share of the whole machine), memory, disk rate, **GPU %** (the busiest engine) and **GPU memory**; totals in the header; click a column to sort; search by name, command or PID. **End task** (SIGTERM) and **Force end** (SIGKILL, asks twice). Only your own processes can be ended; the session itself is protected.
- **Performance**: CPU, memory, each graphics card, each disk and network interface: 60-second graph and facts (model, cores, speeds, up time, capacity and volumes, link speed). Graphics cards also get a dedicated-memory graph and whatever the driver reports: video encode/decode, memory controller, clocks, power, fan, temperature, performance state, bus, driver.
- **Startup**: everything that starts at sign-in (XDG autostart). Switch entries on and off (system files are never changed; your override is written to `~/.config/autostart`), **Run** now, **Remove** your own (asks twice), add an installed app, or add your own command or script path (a command line runs through `sh -c`; a non-executable script through `sh`).

Data comes from `/proc` and `/sys`, sampled in the background once a second only while the window is open. NVIDIA data (including per process) comes from `nvidia-smi`; AMD adapters from sysfs; per-process use on open drivers from the kernel's `fdinfo` counters (only your own processes). A sleeping adapter is not woken.

## Limits
No per-process network use (the kernel does not report it without extra privileges); disk rates only for your own processes; apps running through Xwayland are not grouped under "Apps"; no process tree, priorities or per-core graphs; memory module details need root and are not shown; GPU readings depend on the driver (Intel reports no adapter-wide figure, so it is the sum over your processes; AMD and Intel paths are tested with sample data only).
