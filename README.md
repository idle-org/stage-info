<div align="center">

<img src="assets/app-icon.png" width="112" alt="Stage Info application icon">

# Stage Info

**Every show computer's IP address, screen signal and role, at a glance.**

A small desktop app for event, rental and staging crews.<br>
No terminal, no `ipconfig`, no admin rights.

<p>
  <img src="https://assets.dandaedre.com/coverage/idle-org/stage-info/main/version.svg" alt="Current version">
  <img src="https://assets.dandaedre.com/coverage/idle-org/stage-info/main/test.svg" alt="Test status">
  <img src="https://assets.dandaedre.com/coverage/idle-org/stage-info/main/coverage.svg" alt="Line coverage">
</p>

<a href="https://github.com/idle-org/stage-info/releases/latest"><img src="https://img.shields.io/badge/Download-latest-4db3ff?style=for-the-badge" alt="Download the latest release"></a>
<a href="https://idle-org.github.io/stage-info/"><img src="https://img.shields.io/badge/Website-idle--org.github.io-1d4f78?style=for-the-badge" alt="Visit the Stage Info website"></a>

🌐 **[idle-org.github.io/stage-info](https://idle-org.github.io/stage-info/)**: the friendly tour, with screenshots and step-by-step install ·
[Manual](docs/manual.md) ·
[Changelog](docs/changelog.md)

<img src="docs/images/01-overview.png" width="640" alt="Stage Info overview: machine role, IP addresses with copy buttons">

</div>

---

## Why Stage Info?

During a setup, someone always asks *"what's the IP of the PowerPoint machine?"*
or *"why is the projector getting 4K?"*. Stage Info answers in one look:

- 🏷️ **Which computer is this?** Give it a role (*PowerPoint Main*, *PC Video 1*,
  *Timer*…) and it is shown in large type at the top of the window.
- 🌐 **What is its IP address?** Every connected network card, with its address
  in big text and a **Copy IP** button.
- 🖥️ **What is it sending to the screens?** Desktop resolution *and* the real
  output signal, side by side.
- 🔎 **Where are the other show computers?** Every other copy of Stage Info on
  the network appears automatically, by role.

## Install

### Download (recommended)

1. Open the [**Releases page**](https://github.com/idle-org/stage-info/releases/latest)
   and download the *portable* archive for your system:

   | System | File |
   | --- | --- |
   | Windows 10 / 11 | `stage-info-portable-x86_64-pc-windows-gnu-vX.Y.Z.zip` |
   | Linux (x86-64) | `stage-info-portable-x86_64-unknown-linux-gnu-vX.Y.Z.tgz` |
   | macOS, Apple Silicon | `stage-info-portable-aarch64-apple-darwin-vX.Y.Z.zip` |
   | macOS, Intel | `stage-info-portable-x86_64-apple-darwin-vX.Y.Z.zip` |

2. Unzip it anywhere: desktop, USB stick, show drive.
3. Double-click **`stage-info.exe`** (Windows) or run `./stage-info` (Linux).

That's it: nothing to install, no administrator access needed. Settings are
saved in `stage-info.json` next to the program, so a USB stick keeps its roles
and machine list from one computer to the next. A newer version unpacked into
a new folder copies the previous copy's settings at its first start.

> [!TIP]
> On Windows, the firewall asks the first time Stage Info starts. Allow it on
> **private networks** so the other show computers can see this one.

> [!NOTE]
> On macOS the program is not signed. If macOS refuses to open it, choose
> **System Settings → Privacy & Security → Open Anyway**.

### With cargo-binstall

If you have Rust and [`cargo-binstall`](https://github.com/cargo-bins/cargo-binstall),
this fetches the prebuilt binary from the releases:

```sh
cargo binstall --git https://github.com/idle-org/stage-info stage-info
```

<details>
<summary>Build from source instead</summary>

```sh
cargo install --locked --git https://github.com/idle-org/stage-info stage-info
```

Or, from a clone of this repository, `cargo run --release`.
</details>

## What it does

### 🏷️ Name each computer by its job

Set a **machine role** once and everyone can tell *PowerPoint Main* from
*PowerPoint Backup*. It appears in large type and in the window title.

### 🌐 See network addresses instantly

The **Overview** shows each connected network card with its IP address in large,
copyable text. Stage Info warns you when something is off:

- ⚠️ a **169.254.x.x** address means no DHCP server answered (check the cable,
  the switch or set a manual address);
- ⚠️ an **IP address conflict** on Windows.

The **Network** tab has the full details: gateway, DNS, DHCP or manual, link
speed, MAC address, Wi-Fi and VPN adapters.

### 🖥️ Check what goes to every screen

The **Displays** tab compares what Windows *draws* (desktop resolution) with
what the cable actually *sends* (output signal), so you immediately see when a
1080p desktop is being scaled to a 4K signal. It also shows the connector
(HDMI, DisplayPort…), mirrored outputs, and the exact refresh rate (59.94 vs
60 Hz, interlaced or progressive).

On Windows, **Match signal to desktop** fixes a mismatch in one click: the
output sends the desktop's own size, so nothing is scaled. If you do
not confirm within 15 seconds, the previous setting comes back by itself.

### 🔎 Find all the other show computers

The **Machines** tab lists every computer running Stage Info on the network,
by role, with its addresses, screens and status (online, not answering,
offline). Click one to see everything it reports. It works with no setup; a
machine on another subnet or VLAN can be added by its IP address.

<div align="center">
<img src="docs/images/07-machines.png" width="560" alt="Machines tab listing other Stage Info computers by role">
</div>

Don't want to be seen? Untick **Share this computer**: everything else keeps
working.

### 🎬 Know which show software is running

Each computer reports which show applications are open: PowerPoint, PowerPoint
Video Monitor, VLC, MPC-HC, vMix, OBS, Companion, Resolume, ProPresenter, Zoom…
Add your own software, choose what to watch, and tell Stage Info where each
program is. On Windows, **PowerPoint Video Monitor** (or any program you allow)
can be started or restarted from here, or from another machine: someone there
accepts, or, if you choose, those requests are accepted without asking.

### 📋 Hand it over in one click

**Copy summary** (Ctrl+Shift+C) copies everything as plain text, ready for a
chat message or a handover note. `stage-info --print` prints the same summary in
a terminal.

### 🔐 Remote IP change, safely (Windows, opt-in)

Change another computer's IP address from the Machines tab, but only if that
computer has turned the option on and someone sitting at it accepts. If the new
address does not work within 60 seconds, the old settings are restored
automatically.

## Safe by design

- **Read-only by default.** Stage Info never touches your network settings on
  its own. The only changes are the two above, both of which ask first and undo
  themselves if not confirmed.
- **Never freezes.** Refreshing (F5) runs in the background; the last values
  stay on screen.
- **Portable.** One program, one optional settings file beside it.
- **Local network only.** Sharing has no password: turn it off on networks you
  don't trust.

## Platforms

| | Network | Displays | Other machines |
| --- | :---: | :---: | :---: |
| **Windows 10 / 11** | ✅ | ✅ | ✅ |
| **Linux** (Wayland / X11) | ✅ | ✅ | ✅ |
| **macOS** | ✅ | ✅ (no signal details) | ✅ |

## Learn more

- 🌐 [Website](https://idle-org.github.io/stage-info/): features, install steps per system and FAQ
- 📖 [Manual](docs/manual.md): a screenshot tour of every tab
- 🧭 [Overview and platform details](docs/README.md)
- 🧩 [Config, discovery protocol and text summary](docs/interfaces/stage-info.md) ·
  [Desktop launcher output](docs/interfaces/desktop-launchers.md)
- 🗺️ [Implementation plan](docs/plan.md) · [Changelog](docs/changelog.md)

Stage Info reads PowerPoint Video Monitor's
[status interface](https://proxy.dandaedre.com/gitea/Beffroi/beffroi-tools/src/branch/main/docs/interfaces/powerpoint-video-status.md),
owned by `beffroi-tools`. It was developed in `beffroi-tools` up to 0.8.9 and
kept its history when it moved here.

<details>
<summary>For developers</summary>

```sh
cargo run --release                 # open the window
cargo run --release -- --print      # text summary in the terminal
cargo run --release -- --demo-data  # labelled example data (hidden debug flag)
```

Releases are built and published by GitHub Actions when a `vX.Y.Z` tag is
pushed; see [releases](docs/development/releases.md). Local archives:
`rust_realease . --package stage-info --config rust-release.toml`.
Contribution rules and quality gates are in [AGENTS.md](AGENTS.md).
</details>

---

<div align="center">
MIT licensed, see <a href="LICENSE">LICENSE</a>.
</div>
