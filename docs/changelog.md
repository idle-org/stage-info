# Stage Info changelog

## Unreleased

- Kept large setups manageable with per-tab scroll positions, adapter/display
  counts, explicit no-address cards, a multi-device demo and stress coverage for
  dozens of interfaces, addresses and monitors at compact and normal sizes.

- Redesigned the desktop interface for fast backstage reading: strong visual
  hierarchy, responsive network and resolution cards, persistent refresh control
  with keyboard shortcuts, focused status banners and specific copy confirmation.

- Added the Rust/egui workspace foundation with selectable IP/mask and separate
  desktop/signal values, copy controls, explicit demo mode, portable v1 JSON
  preferences and a Windows-first implementation plan. Live collectors and release
  packaging remain pending. Tests cover config compatibility, mask boundaries,
  missing signal handling and headless GUI rendering; native hardware validation
  is still required.
