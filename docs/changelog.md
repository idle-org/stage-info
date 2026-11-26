# Stage Info changelog

## Unreleased

- Added coordinated Stage Info artwork in source PNG, desktop PNG, Windows ICO
  and macOS ICNS formats; embed it in the egui window and Windows executable,
  support desktop launchers, include it in portable bundles and show it in both
  READMEs. Native Windows/macOS visual acceptance remains pending.

## v0.8.0 — 2026-11-26

- Publish Stage Info for the first time with portable Windows, Linux and two
  macOS architecture bundles. Linux collection is live; Windows and macOS remain
  clearly unsupported rather than showing sample values.
- Make the missing-signal regression test independent of whether the build host
  has a working desktop session; native collector behavior remains covered by its
  platform tests and hardware validation notes.

- Added live Linux collection without shell commands: non-loopback IPv4 interfaces
  through `getifaddrs`, active Wayland modes and refresh rates, and X11 RandR CRTC,
  signal, refresh and interlace information. Unsupported display sessions leave
  network results usable and show a platform note. Validated on KDE Wayland with
  three adapters and three outputs; X11 still needs native-session validation.

- Added selectable and copyable active-signal refresh rates and scan formats,
  retaining fractional rates such as 59.94 Hz. Documented why IP/display setters
  remain outside the read-only workflow and the safety requirements for any future
  opt-in setup mode. Live platform collection is still pending.

- Kept large setups manageable with per-tab scroll positions, adapter/display
  counts, explicit no-address cards, a multi-device demo and stress coverage for
  dozens of interfaces, addresses and monitors at compact and normal sizes.

- Redesigned the desktop interface for fast backstage reading: strong visual
  hierarchy, responsive network and resolution cards, persistent refresh control
  with keyboard shortcuts, focused status banners and specific copy confirmation.

- Added the Rust/egui workspace foundation with selectable IP/mask and separate
  desktop/signal values, copy controls, explicit demo mode, portable v1 JSON
  preferences and a Windows-first implementation plan. Tests cover config
  compatibility, mask boundaries, missing signal handling and headless GUI
  rendering; native hardware validation is still required.
