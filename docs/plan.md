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
ports, broadcast, direct TCP), unauthenticated and read-only: no remote control
or remote changes, ever.

Configuration mutations are deliberately outside the current application. Windows
exposes IP changes through [IP Helper](https://learn.microsoft.com/en-us/windows/win32/iphlp/ip-helper-start-page)
and display changes through [ChangeDisplaySettingsEx](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-changedisplaysettingsexa)
or `SetDisplayConfig`, but applying them can disconnect the operator or blank a
live output. Do not add setters to the information tabs. A future opt-in setup mode
must enumerate supported values, test display modes with `CDS_TEST`, require an
explicit apply action, show a confirmation countdown and automatically restore the
previous configuration. Network changes need elevation handling, complete
address/gateway/DNS semantics and a tested rollback path. Until all of those exist,
remain read-only rather than exposing a partial setter.

## Interface

- **At a glance:** connected adapter name and state; every assigned IPv4 address
  with smaller adjacent mask/prefix; individual Copy IP and Copy mask buttons.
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

Suggested additions, in priority order (not implemented):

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
   Add CoreGraphics displays on macOS later. FreeBSD CI compiles the shared Unix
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

## Machine discovery validation

Two discovery services in one test process exchange identities and full details
over loopback through a manual address and the TCP details server, on Linux and
as Windows executables under Wine. An opt-in test (`cargo test -p stage-info --
--ignored`) found a second instance by mDNS on Linux. Broadcast cannot be
checked on one host (Linux does not loop a host's own broadcast back to a second
socket); the beacon encoder, decoder and peer state are tested through a real
socket instead. Still to test on real networks: two or more Windows machines,
the firewall prompt, Bonjour/another mDNS responder holding 5353, VLANs and
Wi-Fi client isolation.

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
