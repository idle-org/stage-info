# Stage Info

A small, read-only desktop app for event, rental and staging crews: find an IP
address or check what resolution the computer is sending, without a terminal.

<img src="../../crates/stage-info/assets/app-icon.png" width="96" alt="Stage Info application icon">

Linux live collection is implemented. Network interfaces and IPv4 masks come from
the native `getifaddrs` API. Active display modes come from core Wayland output
events or X11 RandR. Demo values remain explicit and are never presented as live
data. Windows and macOS collectors are still pending.

```sh
cargo run --locked -p stage-info
cargo run --locked -p stage-info -- --demo
cargo run --locked -p stage-info -- --config /path/to/stage-info.json
```

The Linux app needs no admin rights or external command-line utilities. Portable
archives are produced for Windows, Linux, Apple Silicon macOS and Intel macOS.
Windows and macOS do not yet collect live values, and their native runtime
validation remains pending.

The dark, high-contrast main view puts each adapter's IP in large selectable text
with its netmask directly below it. Copy IP copies only the address; Copy mask
includes the mask and prefix. A persistent **Refresh now** button, F5 and Ctrl+R
reload the information without restarting the app. Displays use paired cards to
distinguish desktop pixels from active output signal pixels, collapsing into a
single column in narrow windows. Matching and differing signals are marked with
clear status labels. Active signals also show their exact fractional refresh rate
to two decimals and progressive/interlaced scan format when the platform provides
them; **Copy timing** copies both as one readable value. This describes the
computer's reported output, not measurement after an external scaler, switcher or
receiver.

Adapter and display counts stay visible in the tabs and above each overview
section. Each tab keeps its own scroll position, so reviewing a long network list
does not move the display list. Interfaces without an assigned IPv4 address remain
visible with a clear status instead of producing an empty card.

Stage Info remains read-only. It does not set IP addresses or display modes: either
operation can disconnect a control machine or blank a live output. A future setup
mode would require an explicit opt-in, supported-value enumeration, preflight,
confirmation and automatic rollback; it does not belong in the quick information
workflow until those guarantees are implemented and tested on real Windows systems.

## Linux behavior

- All non-loopback interfaces are grouped by kernel interface name. Interfaces
  without IPv4 remain visible; multiple addresses on one interface remain grouped.
- Wayland reports each compositor output's current mode and refresh rate. Core
  Wayland does not expose desktop canvas size or progressive/interlaced format, so
  those values stay unavailable instead of being inferred.
- X11 RandR reports the CRTC desktop size separately from the active output mode,
  calculates fractional refresh from mode timing, and identifies interlaced modes.
- If the desktop session does not expose output information, network collection
  still succeeds and the GUI shows a platform note for the display limitation.

Optional `stage-info.json` lives **beside the executable**, not in the current
working directory. No config is needed to launch. The app never writes settings or
collected information automatically. Invalid preferences produce a visible error
and use defaults without changing the file. See the [config contract](../interfaces/stage-info.md)
and [example](../interfaces/examples/stage-info-v1.json).

[Implementation plan and suggested information](plan.md) · [Changelog](changelog.md)
