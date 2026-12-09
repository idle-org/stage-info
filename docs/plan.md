# Stage Info implementation plan

## Product boundary

Open, read, copy, close. Prioritize Windows, with macOS and Linux backends behind
the same model. Keep collection read-only. No monitoring graphs, benchmarks,
driver management, network scanning or HWiNFO-style inventory. No elevation and
no internet service to determine a public IP.

Machine discovery is the one networked feature: copies of Stage Info announce
themselves and share their own readings on the local network, so the crew can
see every show computer by its role. It never probes address ranges or other
software; it only answers other Stage Info copies and checks addresses the user
typed. It is optional (one switch), has no effect on local readings when any
part fails, and shows each channel's health. Keep it redundant (mDNS on two
ports, broadcast, direct TCP) and unauthenticated. It is read-only except for
the consent-gated requests below.

**Show applications** (built from [tasks/show-applications.md](tasks/show-applications.md)):
a fixed, versioned catalog of show software in `platform/apps.rs`, plus the
applications the user adds in **Manage applications** (preferences
`applications`: name, executable, optional location), reported read-only as
presence, instance count and, for PowerPoint Video Monitor, its `/status`
health. The user chooses which are watched. Not a task manager: no full
process list, graphs or killing; nothing outside that list is shown, started or
closed. By default only PowerPoint Video Monitor may be launched or relaunched;
the owner extended this so the user may allow any listed application, and set
where each is (Windows only). Relaunch asks, sends `WM_CLOSE`, waits 10 s, and ends the process
only after a second confirmation; status-only entries are never closed. Other
machines may request only the applications the target allows to start (it
shares that list, protocol 2 minor 3), only when the target's off-by-default setting is on,
and only after **local consent** on the target (30 s dialog, one request at a
time, 5 s rate limit), because discovery has no authentication. The owner
added an opt-in exception: the target's user may accept launch requests without
asking, for every application allowed to start or for chosen ones (preferences
v5); limits and the second confirmation before ending a process still apply,
and network changes always need consent. Open file names
(the followed presentation) are shared only with the opt-in setting. The
consent/request mechanism (`discovery/requests.rs`) is the one the remote IP
change reuses.

**Remote IPv4 change** (built from [tasks/remote-ip-change.md](tasks/remote-ip-change.md)):
Windows only, IPv4 only. Elevation model (owner's choice): Stage Info itself
must run as administrator and the off-by-default setting must be on; no UAC
per change, no service, no scheduled task, no stored credentials. Every request
needs local consent on the target (60 s dialog). The target journals the
previous settings, applies them with `netsh` argument lists (only the exit
status is used: IP Helper has no call to switch an adapter between DHCP and
static, and netsh avoids mixing two mechanisms for apply and restore), keeps
them only when confirmed over the new address within 60 s, and restores on
timeout, link loss, close, or at the next start. Offered only for online
Windows peers advertising `ipv4-change` with an eligible adapter; never with
demo data.

Configuration mutations are deliberately outside the current application. Windows
exposes IP changes through [IP Helper](https://learn.microsoft.com/en-us/windows/win32/iphlp/ip-helper-start-page)
and display changes through [ChangeDisplaySettingsEx](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-changedisplaysettingsexa)
or `SetDisplayConfig`, but applying them can disconnect the operator or blank a
live output. Do not add general setters to the information tabs. Any change must
validate the change first (`CDS_TEST`, `SDC_VALIDATE`), require an explicit apply action, show a
confirmation countdown and automatically restore the previous configuration.
Network changes need elevation handling, complete address/gateway/DNS semantics
and a tested rollback path. The local Network tab stays read-only; the one
network change is the remote IPv4 change below.

The single exception (Windows, requested by operators) is **Match signal to
desktop**: when an output's desktop and active signal differ, make that output
send the desktop's own size, so the driver stops scaling. Two ways are tried
in order, each checked against the signal really sent: the output's own mode
set again with driver scaling off (`ChangeDisplaySettingsEx`, `DMDFO_DEFAULT`,
tested with `CDS_TEST`), then identity scaling with a target mode Windows picks
(the refresh rate kept when accepted). The first was added in 0.10.1 because
the second alone did not change the signal on the owner's hardware; in 0.10.2
it changed the signal there (confirmed by the owner). Keep and restore use the
way that made the change: for the first, the output's mode is saved with
`CDS_UPDATEREGISTRY` or put back from the mode read before (then Windows' saved
mode), because re-applying the layout does not undo `DMDFO_DEFAULT`. The check
waits up to 5 s for the driver to report the new signal. Its reverse, **Let the
driver scale to the screen's mode** (owner's request, for testing and the
screens that need it), sets `DMDFO_STRETCH` the same way and is shown only with
Full info, on non-duplicated outputs already sending their desktop size; it
succeeds when the signal then differs from the desktop size. It never
changes the desktop, its position or other outputs; it is limited to local,
non-duplicated, non-virtual outputs; it is validated (`CDS_TEST`, `SDC_VALIDATE`),
applied without saving, checked against the signal really sent (put back at once
otherwise), and saved only when the user keeps it within 15 s, otherwise (and on
window close) restored. Other systems do not offer it. Until 0.9.0 the button
did the opposite (resized the desktop to the signal); the owner asked for this
direction instead.

## Interface

- **At a glance:** connected adapter name and state; every assigned IPv4 address
  with smaller adjacent mask/prefix; one Copy IP button per address
  (other values are selectable text; Copy mask, Copy resolution and Copy timing
  were removed after 0.10.2 to declutter).
  Never imply that one address is universally the correct show-network address.
  Show Ethernet and Wi-Fi separately; group virtual/disconnected adapters in details.
- **Displays:** one card per active output, friendly name and primary marker;
  desktop resolution and active signal resolution side by side where space allows;
  output refresh rate (distinguish 59.94 from 60 Hz), progressive/interlaced scan
  format and duplicate/extend mode.
  Highlight differences without claiming the computer or downstream chain is broken.
- All values selectable; controls have text labels, keyboard focus, and copy
  acknowledgement. Use wrapping/scrolling at small sizes and high DPI.
- Refresh collects in a worker with bounded requests; never block the UI. Keep
  old results visibly marked stale while refreshing, clear failed sections, and
  show per-section errors, observation time and manual retry. Never turn failure
  into an empty successful result or overwrite live results with demo data.

Suggested additions, in priority order (all built by 2026-12-09: computer name,
link state and the self-assigned warning, primary output, DHCP/gateway/DNS/MAC/
link speed, IPv6 and VPN/virtual adapters, connector/rotation/OS scaling/HDR/bit
depth, the EDID preferred mode, and the Computer tab):

| Location | Information | Event use |
| --- | --- | --- |
| Main | Computer name | Identify the playback/control machine in a handover |
| Main | Link state; warning for self-assigned IPv4 | Spot unplugged cables or missing DHCP quickly |
| Main | Primary output | Check screen assignment |
| Network details | DHCP/manual, gateway, DNS, MAC, link speed | Match a rental network sheet and identify ports |
| Network details | IPv6 with scope/interface, VPN and virtual adapters | Support mixed networks without cluttering IPv4 |
| Display details | Connector, rotation, OS scaling, HDR, bit depth when exposed | Explain output differences at a switcher |
| Display details | EDID preferred mode, separately labelled | Compare advertised preference with active output |
| Later “Computer” tab | OS version, uptime, power source, default audio output | Brief operator handover; avoid hardware inventory |

## Milestones and acceptance

1. **Foundation (done):** workspace crate, egui shell, explicit demo mode,
   portable versioned config, basic models and tests. No live-data claims.
   Existing Jenkins and cargo coverage commands include every workspace member;
   the new GUI remains in coverage. No new badge or release workflow.
2. **Windows network (implemented, hardware validation pending):** native
   `GetAdaptersAddresses` keeps every unicast IPv4/IPv6 address with its on-link
   prefix, origin and duplicate-address state, plus adapter type/state,
   `GetIfEntry2` hardware flag, gateways, DNS, DHCP, speed and MAC. No localized
   `ipconfig` parsing. The model has per-section results; the GUI tracks freshness.
   Still to test on hardware: multiple NICs, VPN, disconnected, no gateway, DHCP
   and link-local addresses.
3. **Windows displays (implemented, hardware validation pending):**
   `GetDisplayConfigBufferSizes`, `QueryDisplayConfig` active paths and
   `DisplayConfigGetDeviceInfo` (source/target names, advanced colour), plus
   `GetDpiForMonitor` for OS scaling. Resolve source and target indices with
   bounds checks, virtual-mode flags and bounded retries on hotplug. Desktop source
   pixels and target active signal pixels are independent; refresh rate retains
   its rational value and displays to two decimals. DPI/logical coordinates and
   EDID preference must never substitute for active signal. Distinguish physical
   outputs from virtual/remote ones; unknown means unavailable.
4. **Other platforms:** Linux uses native `getifaddrs`, sysfs/procfs, core Wayland
   outputs and X11 RandR; macOS and the BSDs share the `getifaddrs` network
   collector. Wayland leaves desktop size and scan format unavailable because
   its core protocol does not expose them; X11 keeps CRTC and mode pixels separate.
   macOS reads displays through public CoreGraphics calls (`platform/macos.rs`):
   framebuffer pixels as the desktop, refresh, rotation, mirroring and the
   native mode as the screen's preference; macOS does not report the signal, so
   it stays unavailable. Type-checked with clippy for `aarch64-apple-darwin`;
   not yet run on a Mac. FreeBSD CI compiles the shared Unix
   network collector and reports displays as unavailable.
5. **Operator validation and portable packaging:** real Windows hardware with
   1080p desktop/4K signal, equal modes, clone/extend, 59.94 Hz, rotated output,
   docking/hotplug, remote desktop, high DPI and a machine with several NICs.
   Test keyboard selection/copy, clipboard contents, small windows and clear
   failure states on Windows/macOS/Linux. Package without FFprobe; settings stay
   beside the executable and work from a read-only folder using defaults.

Native API references to check during implementation:

- [Microsoft QueryDisplayConfig](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-querydisplayconfig)
  documents separate source/target modes and retry requirements during changes.
- [Microsoft GetAdaptersAddresses](https://learn.microsoft.com/en-us/windows/win32/api/iphlpapi/nf-iphlpapi-getadaptersaddresses)
- [Microsoft DISPLAYCONFIG_VIDEO_SIGNAL_INFO](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_video_signal_info)

Automated gates: workspace fmt, clippy, tests, rustdoc and whole-application
coverage. Native code copies values into plain records in `platform/classify.rs`;
recorded Windows adapter and display-path fixtures exercise the translation on
every host. Mocked data alone cannot validate actual Windows signal timing.

## Planned work (specified, not built)

Requested by the owner. Each specification includes the boundary change it
needs; until it is built and validated, everything above stays as stated.

- [Separate repository](tasks/separate-repository.md): done 2026-12-09; Stage
  Info now lives in `idle-org/stage-info` with its history, keeping users'
  files, binary and protocol.


## Show applications validation

Catalog matching, fixture process lists, health interpretation, bounds,
serialization, the relaunch state machine (graceful close, timeout, second
confirmation, protected entries) with a fake backend, and the consent request
over loopback TCP are tested on every host. Windows clippy passed with the real
Toolhelp/CreateProcessW/WM_CLOSE code; tests and `--print` ran under Wine,
exercising the real process snapshot. Config Central (`../config-central`) was
not available when the catalog was written: compare its profiles and add missing
entries. Not yet checked on Windows hardware: launching and restarting
PowerPoint Video Monitor (portable bundle, Config Central install, a copy in
Downloads or Documents), a monitor that ignores
`WM_CLOSE`, the remote consent flow between two PCs, and the executable names
of vMix, Resolume Avenue and Companion 4/5 (only third-party sources).

## Remote IP change validation

Validation, plausibility warnings, the journal (round trip, unsupported
version, damaged files), netsh argument lists, the target state machine (keep,
timeout, link loss, close, Windows refusing, failed restore, restore on start)
with a fake backend, the consent request and "confirm only over the new
address" over loopback TCP are tested on every host; Windows clippy and the
suite under Wine pass. Real changes cannot be validated under Wine.
Hardware checklist (two Windows PCs on a switch, target run as administrator):
change within the subnet; move to a subnet the requester cannot reach (must roll
back unless a manual peer on that subnet confirms); bad gateway; DHCP to static
and back; refuse at the target; Stage Info not elevated (not offered); kill
Stage Info during the window (restored at next start); unplug the cable during
the window; a second address on the adapter; Windows 10 and 11.

## Discovery protocol policy

Protocol 2 (built from [tasks/protocol-compatibility.md](tasks/protocol-compatibility.md))
has tolerant readers, a minor version and capabilities; see
`docs/interfaces/stage-info.md`. **Current phase: development.** A release may
break compatibility when that gives a better design, if it bumps `protocol`,
lists the break in the changelog and release notes, and keeps the "different
Stage Info version" notice; no shims for development-phase versions. Once the
owner declares the protocol stable, only additive optional changes are allowed;
anything else needs a negotiated new major spoken alongside the old one for a
documented overlap period. Still open for the owner: what ends the development
phase, and how long a new stable major must keep speaking the previous one.

Validation: golden examples decoded by tests; every optional field removed in
turn, every value replaced by garbage (wrong types, huge numbers and strings,
nested values, 5000-item lists) and future fields, enum values, sections,
capabilities and message/request types, all keeping the identity and every
untouched section (`tests/protocol.rs`); protocol 1 examples give the
incompatibility notice; a loopback peer serving a future-minor payload is read
with its dropped value noted.

## Signal matching validation

Pure parts (target signal in signal orientation, mode re-indexing, eligibility,
result-code messages) are tested on every host; the GUI flow is tested to end
with a clear notice when Windows refuses. Windows clippy checks the
`SetDisplayConfig` and `ChangeDisplaySettingsEx` code. On real hardware the
identity-scaling way alone left the signal unchanged; not yet tested on real
Windows hardware: the driver-scaling-off way on a 1080p desktop and 4K signal, a screen without that mode (refused or put back), a rotated output,
59.94 Hz (refresh kept), the countdown restore, Keep surviving a reboot, and
multi-GPU systems.

## Machine discovery validation

Two discovery services in one test process exchange identities and full details
over loopback through a manual address and the TCP details server, on Linux and
as Windows executables under Wine. An opt-in test (`cargo test -p stage-info --
--ignored`) found a second instance by mDNS on Linux. Broadcast cannot be
checked on one host (Linux does not loop a host's own broadcast back to a second
socket); the beacon encoder, decoder and peer state are tested through a real
socket instead. On 2026-12-09 the owner confirmed that discovery works on real
show machines. Not specifically checked yet: Bonjour or another mDNS responder
holding 5353, VLANs and Wi-Fi client isolation.

## Windows overhaul validation

On 2026-12-08, Linux fmt, workspace clippy with warnings denied, all-feature
tests, rustdoc and whole-workspace coverage (86.12%, floor 75%) passed. Windows
(`x86_64-pc-windows-gnu`) clippy passed with warnings denied; macOS and FreeBSD
clippy passed. The full Stage Info test suite and `stage-info.exe --print` ran as
Windows executables under Wine in the local cross image, exercising the real
IP Helper, display-config, DPI and computer-name calls. Not yet validated: the
window, clipboard and Direct3D 12 fallback on real Windows, and the hardware
matrix in milestone 5.

## Foundation validation

On 2026-11-25, workspace formatting, clippy with warnings denied, all-feature
Rust tests and rustdoc passed, as did all 56 Python tests. Whole-workspace
coverage passed at 89.14% against the 75% floor, including production GUI code.
Headless egui tests render every tab in demo and unavailable states. A native
Linux launch was attempted, but this session could connect to neither Wayland
nor X11; visual/clipboard inspection and Windows/macOS builds remain pending.
