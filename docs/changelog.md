# Stage Info changelog

## Unreleased

## v0.10.6 — 2026-12-09

- **Machine details: tidier window, same Full info button as the header.** The
  details open on a card with the role, status, computer, addresses and the
  **Copy summary** and **Full info / Less info** buttons; networks, displays,
  show applications and (with Full info) the computer details follow as
  cards, like the main tabs. The window's button is the header's toggle
  repeated, so Full info can be switched without closing the window (it no
  longer resets when a window opens). Tested with unit tests and a demo
  screenshot.

## v0.10.5 — 2026-12-09

- **A new version keeps the previous one's settings.** A copy started without
  `stage-info.json` looks for the most recently saved preferences of another
  copy (the one the sign-in entry starts, sibling release or Config Central
  version folders, Downloads, Documents, Desktop; bounded search), copies them
  beside itself and says where they came from. Permissions for other
  machines' requests (remote launch, auto-accept, network changes) are turned
  off and must be turned on again. Format unchanged; tested with unit tests,
  not yet tried on Windows.

- **Machines tab: shorter discovery status, after the list.** The channel
  status moved below the machines; without **Full info** it is one line
  (**Finding machines** Working, Limited with how many ways work, Not working
  or Starting), with **Full info** the per-channel list as before.
- **Machine details: short by default, with a Full info button.** The details
  window shows role, status, addresses, networks, displays and applications;
  its **Full info** button (reset each time it opens, always on when Full info
  is on in the header) adds version, channels, timings, every network and
  display detail and the computer section. Tested with unit tests.

- **Applications are found in their usual install folders.** Each catalog
  application lists where its installers put it, searched under Program Files,
  Program Files (x86), `ProgramW6432`, `%LOCALAPPDATA%\Programs` and
  `%APPDATA%`: PowerPoint in `Microsoft Office\root\Office16`/`Office15`
  (Click-to-Run) and `Microsoft Office\Office16`…`OFFICE11` (MSI, 2003–2019),
  VLC in `VideoLAN\VLC`, OBS in `obs-studio\bin\64bit`, Zoom in `Zoom\bin`,
  and others. Every executable name is tried (`mpc-hc.exe` after
  `mpc-hc64.exe`). Tested with unit tests; folders other than VLC and
  PowerPoint Office16 are from vendor conventions, to confirm on hardware.

## v0.10.4 — 2026-12-09

- **Accept launch requests without asking.** Under **Let other machines ask to
  start or restart these applications here**, **Accept their requests without
  asking** covers every application allowed to start; the new **Auto-accept**
  column in **Manage applications** chooses single applications. Such requests
  skip the consent dialog (the requester sees "Accepted automatically", the
  card shows the last one); the one-at-a-time and 5 s limits and the second
  confirmation before ending an application that does not close still apply.
  Never with example data, never for network changes. Preferences v5 adds
  `auto_accept_remote_launch` and the applications' `auto_accept`; v4 files are
  read unchanged, v5 files are not readable by 0.10.3 and earlier. Tested with
  unit tests; not yet tried between two Windows PCs.

## v0.10.3 — 2026-12-09

- **Let the driver scale to the screen's mode.** The reverse of Match signal to
  desktop, with **Full info** on an output already sending its desktop size:
  turns the driver's scaling back on (`DMDFO_STRETCH`), so the output sends the
  screen's own mode. Same test, session-only apply, check of the signal sent,
  Keep and 15 s restore. Not yet tried on real hardware.

- **Match signal to desktop: no more false "Display not changed".** On real
  hardware (0.10.2) turning driver scaling off worked, but the check read the
  signal before the driver had switched, reported a failure, and the restore
  that followed only re-applied the display layout, which does not undo that
  setting, so the new signal stayed with an error message. The check now waits
  up to 5 s for the driver; **Keep** saves the mode the way it was changed
  (`CDS_UPDATEREGISTRY`), and **Put back**, the countdown and closing the window
  restore the previous mode itself (falling back to Windows' saved mode) as
  well as the layout. **Refresh now** also clears an old Match signal message.

- **Fewer copy buttons.** Copy mask, Copy resolution, Copy timing and the
  Machines menu's "Copy role and computer name" are gone; those values stay
  selectable (select, then Ctrl+C). Copy IP, Copy summary and a machine's
  Copy summary remain.

## v0.10.2 — 2026-12-09

- **Smaller, tighter window.** The role and the computer name share the header
  with the buttons (no "Stage Info" eyebrow), tabs fit their labels, tab
  headings lose their repeated eyebrow, and cards, buttons, spacing, IP
  addresses (24 pt) and resolutions (22 pt) are smaller. The window opens at
  760 × 620 instead of 820 × 680. Everything is still there; nothing moved tabs.

- **Start Stage Info when I sign in.** A switch on the Computer tab adds or
  removes a per-user startup entry: the `Run` registry value on Windows
  (also undoing "Disabled" in Task Manager), an XDG autostart file on Linux and
  BSD, a launch agent on macOS. It notices an entry that starts a moved copy or
  was switched off and offers to fix it. Tested by writing, reading and removing
  the entry on Linux and in Wine's registry; macOS only type-checked.

- **Fix: Match signal to desktop always said the output was "no longer an
  active output".** The display's source is shown without Windows' `\\.\`
  prefix (`DISPLAY2`) but was compared with the full name (`\\.\DISPLAY2`),
  so no output ever matched and nothing was tried. Names are now compared and
  passed to Windows in full; a test ties what the Displays tab shows to what
  Match signal looks for.

## v0.10.1 — 2026-12-09

- **Match signal to desktop tries another way.** It now first sets the
  output's own mode again with the graphics driver's scaling turned off
  (`ChangeDisplaySettingsEx` with `DMDFO_DEFAULT`, tested first, session only),
  and only then the identity-scaling layout used before, which left the signal
  unchanged on real hardware. Each way is checked against the signal really
  sent; the error names what each gave. Keep, the countdown restore and the
  desktop size are unchanged. Not yet confirmed on real hardware; a driver
  control panel forcing GPU scaling can still override it.

- **Less by default, Full info on request.** The window shows the essentials:
  addresses with their prefix (`/24`), one **Copy IP**, a short self-assigned
  warning, no "Connected" pill, short display and Machines cards. **Full info**
  in the header (session only) brings back masks, **Copy mask**, address
  origins, adapter descriptions, detail rows, explanations, the Stage Info
  version and discovery channels. **Copy summary** and other machines' details
  windows are unchanged.
- **One box when desktop and signal are identical.** A display whose desktop
  and signal have the same size shows a single **Resolution** box and no
  "Matching" pill; rotation is now a pill.

## v0.10.0 — 2026-12-09

- **Computer tab.** Operating system and version, uptime, power (mains or
  battery, with the charge) and the default sound output, for a handover; also
  in other machines' details window and as a `COMPUTER` block in the summary.
  Windows reads the registry, `GetTickCount64`, `GetSystemPowerStatus` and Core
  Audio; Linux `/etc/os-release`, `/proc/uptime`, `/sys/class/power_supply` and
  `pactl` (when installed); macOS and the BSDs `sysctl` (and `pmset` on macOS).
  Protocol 2 minor 3 adds the snapshot's `system`; preferences v4 accept
  `start_tab` `computer`. Checked live on Linux and under Wine (registry, uptime
  and power; Wine has no sound device).
- **Screen's preferred mode (EDID).** Display details show **Screen prefers
  (EDID)**, the screen's own preferred timing, kept apart from the signal sent;
  also in the summary and shared as `preferred`/`preferred_refresh_rate`
  (minor 3). Windows reads the monitor's EDID from the registry, Linux from the
  X11 RandR `EDID` property or `/sys/class/drm`. Checked on two real screens
  under X11.
- **macOS displays.** CoreGraphics now fills the Displays tab on macOS: desktop
  pixels, refresh rate, rotation, mirroring, OS scaling and the native mode. The
  signal stays unavailable because macOS does not report it. Type-checked for
  Apple Silicon; not yet run on a Mac.
- **Manage show applications.** **Manage applications…** under the Overview's
  list chooses which applications are watched, which may be started and
  restarted (Windows; by default only PowerPoint Video Monitor), and where each
  program is (**Find** and **Use** fill it in). Your own software can be added
  by name, executable and location, and is reported like catalog entries.
  Machine cards offer **Start …**/**Restart …** for every application the other
  computer allows. Preferences v4 add `applications` (v3 files migrate);
  protocol 2 minor 3 adds the snapshot's `launchable` list, and older machines
  with remote launch still get PowerPoint Video Monitor. Tested on Linux (the
  settings, search, request checks and a loopback request); starting other
  applications not yet on Windows hardware.
- **Match signal to desktop replaces Match desktop to signal (Windows).** The
  button under a scaled output now makes the output send the desktop's own size
  (identity scaling, with a target mode Windows picks, through
  `SetDisplayConfig`), instead of resizing the desktop. It is validated first,
  applied for the session, checked against the signal really sent (put back at
  once if the driver sends something else), and kept only when confirmed within
  15 s. Pure parts tested on every host and Windows clippy passes; not yet tested
  on Windows hardware.
- **PowerPoint Video Monitor is found in more places.** Besides the folder next
  to Stage Info and the program folders, **Start PowerPoint Video Monitor**
  follows Config Central's install receipt
  (`%LOCALAPPDATA%\ConfigCentral\apps\<source>\powerpoint-video-monitor\current.json`)
  and then searches Downloads, Documents and Desktop (and their OneDrive copies),
  three folders deep, newest copy first, reading at most 4000 folders and never
  following links. Tested with temporary folders on Linux; not yet on Windows.
- **Machines tab: Details works again.** A click area laid over each machine
  card took every click, so its Details, Change IP address… and Start/Restart
  PPT Video Monitor… buttons did nothing (right-click still worked). The card now
  takes clicks only where no button is, and clicking the card itself opens the
  details, as the tab says. A headless click test covers the button and the card.
- **Releases are copied to Gitea.** After publishing on GitHub, the release
  workflow creates the same release (title, message, files) on the Gitea mirror
  with `scripts/gitea_release.py`, once the mirrored tag is there. Tested against
  a fake Gitea server and for real: 0.9.0 was copied, its 9 files match
  `SHA256SUMS`, and a second run left no duplicates.
- **Website.** Linked from the top of the README. A one-page site at `https://idle-org.github.io/stage-info/`
  (`site/`, published by `.github/workflows/pages.yml`): features with
  screenshots, per-system install steps with a download button that picks the
  visitor's system and the latest release, and a FAQ. Checked in headless
  Firefox at desktop and phone widths; the first deployment needs Pages enabled
  with source "GitHub Actions".

## v0.9.0 — 2026-12-09

- **Remote IP change (Windows).** From a machine card, **Change IP address…**
  asks another computer to change one adapter's IPv4 settings (address, prefix,
  gateway, DNS, or DHCP). Only when that computer runs Stage Info as
  administrator with its new off-by-default setting on, and someone there
  accepts. It journals the previous settings in
  `stage-info-network-rollback.json`, applies them, and restores them unless
  confirmed over the new address within 60 s (also on link loss, close, or at
  the next start). Protocol 2 minor 2 adds adapters' `if_index` and the
  `ipv4-change`/`ipv4-confirm` requests; preferences v3 gain
  `allow_remote_network_changes`. Tested with a fake backend, over loopback and
  under Wine; real changes still need the Windows hardware checklist in the plan.
- **Show applications.** Every computer reports running show software from a
  fixed catalog (PowerPoint, PowerPoint Video Monitor with its `/status` check,
  MPC-HC, VLC, vMix, Companion, OBS, Resolume, ProPresenter, pympress, Zoom) on
  machine cards, in details, on the Overview and in the text summary
  (`APPLICATIONS`). On Windows, PowerPoint Video Monitor can be started or
  restarted (graceful close, then a second confirmation to end it), and other
  machines may request it when the off-by-default setting allows it and someone
  at the target accepts. Open presentation names are shared only when opted in.
  Protocol 2 minor 1 adds the `applications` section, the `app-launch`
  capability and `app-launch`/`request-status` requests; preferences v3 gain
  `allow_remote_launch` and `share_app_titles`. Tested with a fake backend,
  over loopback and under Wine; real launches still need Windows hardware.
- Editing the machine role offers the roles used before on this computer (each
  with **×** to remove, e.g. a typo) and common presets (PowerPoint Main, PC
  Video 1, Timer…). Saved as `recent_roles` in preferences **v3**; v1/v2 files
  migrate, but 0.8.9 and older cannot read v3 files.
- Machines tab: each card now lists the machine's connected adapters with
  IPv4 address and prefix, and every output's size and refresh rate, with
  desktop/signal differences in amber (from its last shared reading).
- **Discovery protocol 2 (deliberate break).** Machines running 0.8.9 or older
  (protocol 1) and this version see each other only as "different Stage Info
  version" until all are updated. In exchange, missing, unknown or invalid
  values from a newer or older protocol 2 machine never hide it: each reads as
  unavailable on its own, and a quiet note says some details were not
  understood. Adds a minor version and capabilities to the identity,
  language-neutral sections (`{"status":"ok","items":[…]}`), and a structured
  `unsupported` answer to unknown requests. The protocol stays in its
  development phase (breaks still possible, always announced). Tested by
  exhaustive removal/mutation of the golden example and a future-minor loopback
  peer; not yet checked between real machines.
  Release note: *Update every show computer together: older Stage Info copies
  are listed as a different version and their details are not shown.*
- **Gitea is now a mirror of GitHub.** `.github/workflows/mirror-gitea.yml`
  force-pushes every GitHub branch and tag to Gitea (pruning Gitea-only refs)
  after each push, every 8 hours and on demand, so Jenkins CI and badges keep
  running from Gitea. Needs the `GITEA_MIRROR_TOKEN` repository secret. Tested
  as a dry run against Gitea; the first real run happens after the push.
- **GitHub first, automatic releases.** The repository now lives at
  `https://github.com/idle-org/stage-info` (`Cargo.toml` `repository`, README
  links and cargo-binstall now point there). Pushing a `vX.Y.Z` tag matching
  `Cargo.toml` runs `.github/workflows/release.yml`: Windows and Linux via
  `cross`, Apple Silicon and Intel macOS natively, the same archive names and
  layouts as `rust_realease` (read from `rust-release.toml`), `SHA256SUMS`, and a
  GitHub release whose message is the version's changelog section. See
  `docs/development/releases.md`. Tested locally: archive layouts match a local
  `rust_realease` build and macOS compiles (`cargo check`); the workflow itself
  runs for the first time on the first tag. macOS binaries are unsigned.
- **README for users.** The repository README now leads with a screenshot,
  download and `cargo binstall` instructions, and a plain-language tour of the
  features; developer commands moved to a collapsed section. No code change.
- **Own repository.** Stage Info moved from `beffroi-tools` to
  `idle-org/stage-info` with its history; no user-visible change (same binary,
  preferences file, protocol, archives and version line). Gates rerun in the new
  repository.

## v0.8.9 — 2026-12-08

- Example data now needs the unlisted `--demo-data` option (was `--demo`) and the
  in-window "Demo data" checkbox is gone, so crews cannot mistake it for live
  values. With `--capture DIR` it saves a screenshot of every scene for the
  docs; saves are skipped in demo sessions.
- Network tab: unplugged or disabled adapters are hidden behind **Show N
  disconnected connections** (also in other machines' details); opening the
  list scrolls to it.
- Added a short [manual](manual.md) with screenshots of every tab.
- Windows: **Match desktop to signal** on displays whose desktop and signal
  sizes differ resizes the desktop to the signal already sent (refresh rate kept
  when possible), via `ChangeDisplaySettingsEx` with `CDS_TEST`, a session-only
  apply and a 15 s Keep/put-back countdown that also restores on close. Not
  offered for duplicated, virtual, remote or other machines' outputs, example
  data, or on other systems. Tested: refusal path on Linux and under Wine; not
  yet on real Windows display hardware.

## v0.8.8 — 2026-12-08

- Added machine roles and automatic discovery of other Stage Info computers. The
  user-entered **machine role** (e.g. PowerPoint Main, PC Video 1, Timer) leads
  the header and window title, with an unmissable prompt until it is set. The new
  **Machines** tab and Overview tiles list every other copy by role, computer
  name, IPs and status; click or right-click opens everything it shares (full
  network and display readings), with Copy IP/summary and Forget.
- Discovery is redundant and optional: mDNS on 5353 and a backup port 47353, a
  UDP broadcast beacon (47474/47475), direct TCP details checks, and machines
  added by IP. Each channel runs on its own panic-isolated thread with visible
  health; failures never affect local readings. One switch turns sharing off.
- Preferences move to version 2 (`role`, `sharing`, `manual_peers`, `machines`
  start tab), saved atomically on explicit changes; v1 files migrate on read, and
  a file that failed to load is never overwritten. Discovery protocol 1, the
  config and Copy summary's new `Role:` line are documented in
  `docs/interfaces/stage-info.md` with tested examples.
- Tested: Linux and Windows (Wine) suites including a live two-instance exchange
  over loopback; opt-in mDNS test between two instances on Linux. Not yet tested
  between real machines, on Windows with its firewall prompt, or with another
  mDNS responder on 5353. Discovery is unauthenticated: anyone on the local
  network can read shared details.

## v0.8.7 — 2026-12-08

- Overhauled Stage Info for Windows, its primary target, which previously showed
  only "not implemented". Native `GetAdaptersAddresses` network collection (IPv4
  and IPv6 with origin, adapter type and state, virtual/VPN detection, gateways,
  DNS, DHCP, speed, MAC, address conflicts) and `QueryDisplayConfig` display
  collection (desktop vs signal, fractional refresh, scan order, connector,
  primary, duplicates, rotation, GPU scaling, OS scale, HDR, bit depth) with
  bounded hotplug retries. Raw values pass through `platform/classify.rs`, whose
  recorded Windows fixtures run on every host. The Windows build attaches to the
  launching terminal, declares per-monitor DPI awareness, retries with Direct3D 12
  when OpenGL is unavailable and shows startup failures in a dialog.
- Reading now runs on a background thread with stale marking, a slow-reading
  notice and independent network/display errors. Added the computer name,
  "updated N s ago", Copy summary (Ctrl+Shift+C), `--print`, per-adapter details,
  a self-assigned-address warning, and Overview grouping of virtual, VPN and
  disconnected adapters. Rotated outputs are no longer reported as differing.
- Linux gains IPv6, link state, MAC, sysfs type and speed, default gateways, and
  RandR/Wayland rotation, position, primary and duplicate detection; macOS and
  FreeBSD gain `getifaddrs` network collection.
- Tested: Linux workspace gates and coverage (86.12%); Windows clippy, and the
  Windows test suite and `--print` run as Windows executables under Wine, which
  exercised the real IP Helper and display-config calls. Not yet tested: the
  window on real Windows hardware, clipboard, Direct3D fallback, and hardware
  validation (4K signal, 59.94 Hz, clone, rotation, RDP).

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
