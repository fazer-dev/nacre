# Programs that need a nudge

Nacre sets these for every program it starts (`glass_shell::links::compat_env`, and `tools/glass-start` for the session):

| Setting | When | Why |
|---|---|---|
| `WEBKIT_DISABLE_DMABUF_RENDERER=1` | NVIDIA's own driver is loaded (`/proc/driver/nvidia/version`) | WebKitGTK cannot create the buffers it draws pages into ("Failed to create GBM buffer: Invalid argument") and every web view is blank. **Bambu Studio's Home, Device, Online Models, MakerLab and help pages were white**; they render with this. Other drivers are left alone. |
| `SSL_CERT_FILE=<system bundle>` | the program is Bambu Studio or OrcaSlicer, and the variable is not set | Their first start otherwise stops at "use system SSL certificate … Do you want to continue?" |

Checked on a fresh and a full copy of a Bambu Studio 2.9.1 profile (without account data) in a headless Nacre session on an
RTX 3060: before, Home was blank and the certificate question appeared; after, both are gone and the Home page loads.

Bambu Studio *crashes at start* when its settings folder is only partly there (for instance a hand-made BambuStudio.conf
without the printer and filament presets): that is Bambu's own (an endless JSON error handler), not Nacre's.

Not tried (needs real input): menus, dragging in the 3D view, the file dialogs, drag and drop of files into the window.
