# Stage Info

A small, read-only desktop app for event, rental and staging crews: find an IP
address or check what resolution the computer is sending, without a terminal.

**Foundation only:** the egui shell, selectable values, copy buttons, portable
preferences and data model exist. Native information collection is not implemented
on any platform yet. Demo values are labelled and never presented as live data.

```sh
cargo run --locked -p stage-info
cargo run --locked -p stage-info -- --demo
cargo run --locked -p stage-info -- --config /path/to/stage-info.json
```

The intended distribution is an extract-and-run executable, without installation,
admin rights or external command-line utilities. Release bundles and native
Windows/macOS validation are still pending; this is not a released portable app.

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

Optional `stage-info.json` lives **beside the executable**, not in the current
working directory. No config is needed to launch. The app never writes settings or
collected information automatically. Invalid preferences produce a visible error
and use defaults without changing the file. See the [config contract](../interfaces/stage-info.md)
and [example](../interfaces/examples/stage-info-v1.json).

[Implementation plan and suggested information](plan.md) · [Changelog](changelog.md)
