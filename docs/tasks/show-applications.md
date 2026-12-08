# Task: show the show applications running on each machine, and launch or relaunch some

Status: **built** 2026-12-08 (protocol 2 minor 1). Written 2026-12-08 for a separate agent session.
Requested by the repository owner.

## Goal

Each Stage Info computer reports which **show applications** it is running, and
the Machines tab shows them on every machine card and in the details window. An
operator can **launch or relaunch** a small allow-listed set, above all
**PowerPoint Video Monitor** (`crates/powerpoint-video-monitor/`), locally and,
with consent, on another machine.

This is not a task manager: no full process list, no CPU or memory graphs, no
killing arbitrary programs.

## Read first

- `AGENTS.md` (Stage Info entry, conventions, gates, commit rules).
- `docs/stage-info/plan.md`, **Product boundary**: it rules out monitoring and
  remote control. Rewrite it to allow exactly this: a fixed catalog of show
  applications, read-only presence and state, and launching or relaunching
  catalog entries under the safety rules below. Nothing wider.
- `docs/interfaces/stage-info.md` (discovery protocol 1, compatibility rules);
  `src/model.rs` (`Snapshot`, shared to other machines over TCP);
  `src/discovery/wire.rs` (validation and bounds); `src/gui/machines.rs`
  (cards with `summarize`, details window, context menu); `src/platform/`
  (native code copied into pure records in `classify.rs`, tested on every host).
- Prior art for an action with confirmation: `src/platform/display_mode.rs` and
  `src/gui/display_match.rs`. Related specification:
  `docs/stage-info/tasks/remote-ip-change.md`. Share the consent and remote
  request design with it if both are built; do not build two mechanisms.
- **Config Central** (`../config-central`, Windows provisioning with WinGet and
  JSON profiles in `profiles/*.json`, machines in `machines/*.json`): the
  catalog must cover every program it manages that matters on a show machine
  (today: MPC-HC `clsid2.mpc-hc`, PowerPoint Video Monitor, Deckstride,
  pympress, PDF Presenter, Stage Info itself, Zoom, LibreOffice Impress…). Read
  the profiles; do not copy this list. Do not edit that repository from this task;
  propose changes there separately if needed.
- PowerPoint Video Monitor: binary `powerpoint-video-monitor`, serves
  `GET http://<host>:18080/status` (`PPT_VIDEO_PORT` overrides), documented in
  `docs/interfaces/powerpoint-video-status.md`. Its status can show whether it is
  answering, not just running.

## Catalog

A small, versioned, tested catalog in code (for example
`src/platform/apps_catalog.rs`), each entry with: id, display name, category
(presentation, playback, show control, streaming, Stage tools), Windows
executable names, macOS bundle ids where relevant, optional health check, and
whether launch/relaunch is allowed. Start with at least:

| Application | Detect (Windows) | Launch/relaunch |
| --- | --- | --- |
| PowerPoint Video Monitor | `powerpoint-video-monitor.exe`; health `GET :18080/status` | **Yes: the main case** |
| Microsoft PowerPoint | `POWERPNT.EXE` (+ slide show running, if cheaply known) | Launch only, never kill |
| MPC-HC | `mpc-hc64.exe`, `mpc-hc.exe`; web interface reachable if enabled | Yes |
| VLC | `vlc.exe` | Yes |
| vMix | `vMix64.exe`, `vMix.exe` | No (show-critical: status only) |
| QLab (macOS) / Keynote (macOS) | bundle ids | Status only (macOS) |
| Companion | `Companion.exe` / Bitfocus Companion | Status only |
| Resolume, Millumin, OBS, Watchout, Disguise, ProPresenter, Ableton Live | executable names | Status only |
| Config Central managed tools | from its profiles | Decide per entry |

Verify every executable name against current installations or vendor
documentation and cite sources in the catalog comments; do not guess. Unknown
applications are not shown.

## Detection

- Windows: a process snapshot (`CreateToolhelp32Snapshot` /
  `Process32FirstW`), matching executable names case-insensitively against the
  catalog only; copy into plain records and classify in pure code. Optional:
  window title of the main window only when it carries useful state (for
  example the open presentation name), bounded and opt-in for privacy.
- macOS: running applications by bundle id, if cheaply available; otherwise
  report the section unavailable, as displays are on macOS today.
- Linux: process names from `/proc` for the few relevant players (VLC, OBS);
  otherwise unavailable.
- Collect with the existing worker-thread reading. The section has its own
  error (`Section<Vec<RunningApp>>`), so a failure never hides network or
  displays. Report: running instances, since when (if known), and health check
  result for entries that have one.

## Sharing and protocol

Add `applications` to `Snapshot` as an optional field (absent from older
peers). Check it against protocol 1's rules ("additive optional fields may
appear"): readers must tolerate its absence, and old readers ignore it. Bound
the list (for example 64 entries, 64-character names). Update the interface doc,
the `Info` example file and its decode test, and the text summary (`report.rs`:
an `APPLICATIONS` section).

## Interface

- Machine card: a compact line of chips per running catalog application, for
  example `PowerPoint · PPT Video Monitor ✓ · MPC-HC`, with a warning colour when
  a health check fails ("running, not answering on :18080"). Check glyph support
  in the bundled fonts first: "→" did not render, so test any symbol.
- Details window and a new local section (Overview or its own tab; propose
  which): the full catalog list with state, and buttons.
- Demo data (`--demo-data`) includes example applications for the manual
  screenshots; add capture scenes in `src/gui/capture.rs` and refresh
  `docs/stage-info/images/`.

## Launch and relaunch

- Local first: **Launch** when a launchable entry is installed and not running;
  **Relaunch** asks for confirmation ("PowerPoint Video Monitor is running.
  Close it and start it again?"), then asks the program to close
  (`WM_CLOSE` to its windows), waits a bounded time, and only then, after a
  second explicit confirmation, terminates it. Never terminate PowerPoint,
  vMix or other status-only entries.
- Find executables without a shell: Config Central install locations, App
  Paths registry keys, the folder beside `stage-info.exe` for the portable
  bundles, known install folders. Start with `CreateProcessW` and argument
  lists, never through `cmd /c`. Show where it was found.
- Remote (from the Machines tab): only for allow-listed entries, only when the
  target advertises support and has the opt-in setting enabled (off by
  default), and only after **local consent on the target** (dialog with
  timeout), because discovery has no authentication. Rate-limit requests. Report
  each step to the requester: sent, waiting for consent, started, running and
  healthy, or failed with the reason.
- Windows only for launching in the first version; other systems show status.

## Tests and validation

- Catalog matching, classification of fixture process lists, health
  interpretation, bounds and serialization tested on every host.
- A backend trait for process listing, starting and closing, so the relaunch
  state machine (confirmations, graceful close timeout, refusal for protected
  entries, remote consent) is tested with a fake on every host.
- Windows: clippy with the host stub toolchain; tests and `--print` under Wine
  (process snapshot works there). Real launch and close of PowerPoint Video
  Monitor must be checked on Windows hardware; list it in `plan.md`.

## Docs, gates, commit

Update `plan.md` (boundary, milestone, validation), the manual (new section and
screenshots), `docs/stage-info/README.md`, the interface doc and examples, the
changelog (Unreleased) and the `AGENTS.md` Stage Info entry. Run every gate in
`AGENTS.md` (fmt, clippy for Linux/Windows/macOS/FreeBSD, tests on Linux and
Wine, rustdoc, coverage) and commit. Do not push or release.

## Open questions for the owner

- Besides PowerPoint Video Monitor, which entries may be launched or
  relaunched, and which may be relaunched remotely?
- Should window titles (open presentation or media name) be shared, or only
  application presence and health?
- Where should the local list live: Overview, Displays, or a new tab?
