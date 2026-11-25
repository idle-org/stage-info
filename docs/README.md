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

The main view puts each adapter's IP in large selectable text with a smaller
netmask alongside it. Copy IP copies only the address; Copy mask includes the mask
and prefix. Displays distinguish desktop pixels from active output signal pixels.
A mismatch is highlighted. This describes the computer's reported output, not
measurement after an external scaler, switcher or receiver.

Optional `stage-info.json` lives **beside the executable**, not in the current
working directory. No config is needed to launch. The app never writes settings or
collected information automatically. Invalid preferences produce a visible error
and use defaults without changing the file. See the [config contract](../interfaces/stage-info.md)
and [example](../interfaces/examples/stage-info-v1.json).

[Implementation plan and suggested information](plan.md) · [Changelog](changelog.md)
