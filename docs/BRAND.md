# Nacre

The desktop, its applications and installation images are called **Nacre** (mother of pearl: layered, glassy,
iridescent). The frosted-glass look keeps the name "Glass" where it means the material (Settings → Glass, the Glass
taskbar style).

**Mark:** a nautilus seen from the side, the shell lined with nacre: nine curved chambers winding out from a pearl,
coloured from rose through violet and blue to pale pearl, on a deep-sea tile. Drawn in code
(`crates/glass-ui/src/brand.rs`), so it is sharp at any size and follows the icon styles. Export PNGs:
`GLASS_LOGO_OUT=DIR cargo test --release -p glass-ui --lib brand`.

**Kept for compatibility:** program names (`glass-*`), the settings folder `~/.config/glass-desktop`, the
`XDG_CURRENT_DESKTOP=Glass` identifier and the portal configuration, so existing installations keep working.

**Not checked:** whether the name or mark conflicts with a registered trademark. A quick web search found no Linux
desktop or distribution using the name.
