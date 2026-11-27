# Dependencies and licenses

Generated from `cargo metadata` (2026-11-23). Direct dependencies of the workspace crates; transitive crates are in Cargo.lock.

| Crate | Version | License (as declared) | Used by |
|---|---|---|---|
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | glass-gpu |
| fontdue | 0.9.5 | MIT OR Apache-2.0 OR Zlib | glass-ui |
| memmap2 | 0.9.12 | MIT OR Apache-2.0 | glass-compositor |
| naga | 30.0.2 | MIT OR Apache-2.0 | glass-gpu |
| pollster | 1.0.3 | MIT OR Apache-2.0 | glass-gpu |
| pulldown-cmark | 0.13.6 | MIT | glass-ui |
| regex | 1.13.2 | MIT OR Apache-2.0 | glass-ui |
| serde | 1.0.229 | MIT OR Apache-2.0 | glass-ui, glass-editor, glass-reader |
| serde_json | 1.0.154 | MIT OR Apache-2.0 | glass-shell, glass-ui, glass-editor, glass-reader |
| smithay | 0.7.0 | MIT | glass-compositor |
| softbuffer | 0.4.8 | MIT OR Apache-2.0 | glass-compositor, glass-shell, glass-app |
| tiny-skia | 0.12.0 | BSD-3-Clause | glass-compositor, glass-gpu, glass-shell, glass-ui |
| sha2 | 0.11.2 | MIT OR Apache-2.0 | glass-calendar |
| ureq | 3.5.2 | MIT OR Apache-2.0 | glass-calendar |
| wayland-client | 0.31.15 | MIT | glass-compositor |
| wayland-protocols | 0.32.13 | MIT | glass-compositor |
| wgpu | 30.0.2 | MIT OR Apache-2.0 | glass-gpu |
| winit | 0.30.13 | Apache-2.0 | glass-compositor, glass-shell, glass-app |

## All transitive crates by declared license (306 crates)

- MIT OR Apache-2.0: 145
- MIT: 74
- Apache-2.0 OR MIT: 17
- Apache-2.0: 12
- MIT/Apache-2.0: 9
- Zlib OR Apache-2.0 OR MIT: 8
- Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT: 7
- MIT OR Apache-2.0 OR Zlib: 6
- Zlib: 4
- BSD-3-Clause: 4
- Unlicense OR MIT: 3
- MIT OR Zlib OR Apache-2.0: 2
- BSD-3-Clause OR MIT OR Apache-2.0: 2
- MIT OR Apache-2.0 OR LGPL-2.1-or-later: 2
- Unlicense/MIT: 2
- BSD-2-Clause OR Apache-2.0 OR MIT: 2
- 0BSD OR MIT OR Apache-2.0: 1
- BSD-2-Clause: 1
- Apache-2.0 OR MIT OR Unlicense: 1
- Apache-2.0 AND MIT: 1
- ISC: 1
- Apache-2.0/MIT: 1
- (MIT OR Apache-2.0) AND Unicode-3.0: 1

## Added for the calendar
HTTPS comes from rustls through ureq (nothing from the system):
- rustls 0.23.46: Apache-2.0 OR ISC OR MIT
- ring 0.17.14: Apache-2.0 AND ISC
- rustls-webpki 0.103.17: ISC
- webpki-roots 1.0.12: CDLA-Permissive-2.0
`webpki-roots` carries Mozilla's root certificate list; keep its notice if the program is distributed.

## Obligations (summary, not legal advice)
- Everything in this repository is original code; no third-party artwork or fonts are bundled.
- Dependencies are permissive (MIT/Apache-2.0/BSD/Zlib/ISC/Unicode/MPL-2.0 variants) - check the table before any distribution; MPL-2.0 or LGPL crates need their notices kept and source changes to those crates published.
- System libraries linked at runtime (not bundled): libwayland, libxkbcommon, Mesa (software Vulkan/GL for tests), fontconfig fonts. The shell loads Noto Sans / DejaVu Sans from the system; fonts are not redistributed here.
- Project licence: not chosen yet (decision needed from the owner before any publication).
