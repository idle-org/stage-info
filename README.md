# Stage Info

<p>
  <img src="https://assets.dandaedre.com/coverage/idle-org/stage-info/main/version.svg" alt="Current version">
  <img src="https://assets.dandaedre.com/coverage/idle-org/stage-info/main/test.svg" alt="Test status">
  <img src="https://assets.dandaedre.com/coverage/idle-org/stage-info/main/coverage.svg" alt="Line coverage">
</p>

<img src="assets/app-icon.png" width="96" alt="Stage Info application icon">

A small desktop app for event, rental and staging crews: find an IP address,
check what resolution the computer is sending, and see every other show
computer by its role, without a terminal. Windows is the primary target; Linux
is supported and macOS shows network information.

## Quick start

```sh
cargo run --release                 # open the window
cargo run --release -- --print      # text summary in the terminal
cargo run --release -- --demo-data  # labelled example data (hidden debug flag)
```

Portable archives are built with `rust_realease . --package stage-info --config rust-release.toml`.

## Documentation

- [Overview and features](docs/README.md)
- [Manual](docs/manual.md)
- [Config, discovery protocol and text summary contract](docs/interfaces/stage-info.md)
- [Desktop launcher output](docs/interfaces/desktop-launchers.md)
- [Implementation plan](docs/plan.md) · [Changelog](docs/changelog.md)

Stage Info reads PowerPoint Video Monitor's
[status interface](https://proxy.dandaedre.com/gitea/Beffroi/beffroi-tools/src/branch/main/docs/interfaces/powerpoint-video-status.md),
owned by `beffroi-tools`.

Stage Info was developed in `beffroi-tools` up to 0.8.9; its history was kept
when it moved here. MIT licensed, see [LICENSE](LICENSE).
