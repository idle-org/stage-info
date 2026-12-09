# Stage Info

A small desktop app for event, rental and staging crews: find an IP
address, check what resolution the computer is sending, and see every other
show computer by its role (PowerPoint Main, PC Video 1, Timer…), without a terminal.

<img src="../assets/app-icon.png" width="96" alt="Stage Info application icon">

Windows is the primary target. Live collection uses native APIs only, with no
admin rights, shell commands or localized `ipconfig` parsing:

| Platform | Network | Displays |
| --- | --- | --- |
| Windows 10/11 | IP Helper `GetAdaptersAddresses` | `QueryDisplayConfig` and `DisplayConfigGetDeviceInfo` |
| Linux | `getifaddrs`, sysfs, `/proc/net` routes | Core Wayland outputs or X11 RandR |
| macOS | `getifaddrs` | CoreGraphics (desktop pixels, refresh, native mode; the signal is not reported) |

**[Read the manual](manual.md)** for a screenshot tour. Example (demo) data
exists only for documentation and debugging: it needs the unlisted
`--demo-data` option, has no switch in the window, and is never shared.

```sh
cargo run --locked -p stage-info
cargo run --locked -p stage-info -- --print          # plain-text summary, no window
cargo run --locked -p stage-info -- --config /path/to/stage-info.json
cargo run --locked -p stage-info -- --renderer wgpu  # Windows: force Direct3D 12
```

Portable archives are produced for Windows, Linux, Apple Silicon macOS and Intel
macOS.

## The window

The header leads with the **machine role**: what this computer does in the show,
such as *PowerPoint Main*, *PC Video 1* or *Timer*. It is shown in large type and
the window title. Until it is set, an amber **Machine role not set** box asks for
it; **Set machine role** / **Edit role** opens a field (Enter saves, Esc cancels)
and the role is saved to `stage-info.json` straight away. Below it are the
computer name and when the values were read. **Refresh
now**, F5 and Ctrl+R read everything again on a background thread: the window
never freezes, previous values stay visible and are marked as refreshing, and a
reading that takes more than a few seconds says so. **Copy summary**
(Ctrl+Shift+C) copies everything as plain text for a chat or handover.

Network and display sections succeed or fail independently: if Windows will not
report displays (for example in some remote sessions), network addresses still
show, with the reason in place of the display cards.

**Overview** shows connected physical adapters (Ethernet, Wi-Fi, cellular) with
each IPv4 address in large selectable text, its prefix beside it, and a Copy IP
button; other values are selectable. Virtual, VPN and disconnected adapters are counted with a link to
the Network tab instead of cluttering the main view. An adapter that only has a
self-assigned 169.254.x.x address is flagged: no DHCP server answered. Windows
address conflicts are flagged too.

**Network** lists every adapter with its type, link state, description, IPv4 and
IPv6 addresses with their origin (manual, DHCP, self-assigned, router
advertisement), gateways, DNS servers, DHCP or manual setup, link speed and MAC
address. Connected adapters come first, then virtual and VPN ones; unplugged or
disabled adapters stay behind **Show N disconnected connections**.

**Displays** uses paired cards to separate desktop pixels from active output
signal pixels, collapsing into one column in narrow windows. Matching and
differing signals are labelled; a rotated (portrait) output is compared in the
signal's orientation, so rotation alone is not reported as a difference. Cards
show the primary display, connector (HDMI, DisplayPort, SDI…), outputs that
duplicate the same desktop, and the exact fractional refresh rate (59.94 vs 60 Hz)
with progressive/interlaced scan format. Details add desktop position, OS
scaling percentage, the GPU scaling mode used when desktop and signal differ,
HDR state and colour depth when Windows reports them. This describes the
computer's reported output, not measurement after an external scaler, switcher
or receiver.

**Machines** lists the other computers running Stage Info on the network, see
[Finding other machines](#finding-other-machines). Overview also shows them as
compact tiles.

Each tab keeps its own scroll position. Stage Info reads; it does not set IP
addresses or output modes, which can disconnect a control machine or blank a live
output. The one exception, on Windows only, is **Match signal to desktop** on a
display whose desktop and signal differ: it makes that output send the desktop's
own size (`SetDisplayConfig` with identity scaling, checked with `SDC_VALIDATE`
first, applied for the session, verified against what the driver really sends,
then kept or restored after a 15-second confirmation).
It is offered for this computer only, never for duplicated, virtual or remote
outputs, other machines, or example data; other systems do not show it. See the
[manual](manual.md#4-display-outputs--displays) and [plan](plan.md).

## Finding other machines

With **Share this computer and find other machines** on (the default), every
Stage Info announces its role, computer name and addresses and finds the others
automatically, with no setup. Each machine card shows the role first, then the
computer name, IP addresses, a status (Online, Listed but not answering, Not
responding, Offline) and the channels it was last heard on. **Click** a machine,
or **right-click** for a menu, to open everything it shares: its full network and
display readings in a separate window, with Copy IP and Copy summary. Offline
machines keep their last values, marked as such. **Forget** hides a machine until
it is heard again.

Discovery is redundant: mDNS/Bonjour on the standard port 5353 and on a backup
port (47353) for when another program holds 5353, a UDP broadcast beacon on
ports 47474/47475, and a direct TCP check (port 47474, else 47475). A machine is
found if any of them gets through. Machines on another subnet or VLAN, or behind
Wi-Fi client isolation, can be added under **Add a machine by IP address**
(`192.168.1.20`, or `192.168.1.20:47475` for a specific port); the list is saved.

All of this is optional. Each channel runs separately; the Machines tab shows
each one as Working, Limited or Not working with the reason (port in use,
blocked, no network). A failure never delays readings or the rest of the window.
On Windows, the firewall asks the first time; allow Stage Info on private
networks, otherwise other machines can only be seen, not reached. Unticking
sharing stops announcing at once and tells the others it left. Demo data is never
shared. Details are readable by anyone on the local network: there is no
authentication, so keep sharing off on untrusted networks. See the
[protocol](interfaces/stage-info.md#discovery-protocol-2).

**Show applications.** Each computer reports which applications from a fixed
catalog of show software are running (PowerPoint, PowerPoint Video Monitor with
its status check, MPC-HC, VLC, vMix, Companion, OBS, Resolume, ProPresenter,
pympress, Zoom), plus any you add, on its card and on the Overview. **Manage
applications…** chooses which are watched, which may be started, and where each
is. On Windows, allowed applications (by default PowerPoint Video Monitor) can
be started or restarted, locally or from another machine when that machine
allows it and someone there accepts (or it accepts those requests without
asking, for all or chosen applications). Detection uses a process snapshot
(Windows) or `/proc` (Linux); macOS reports it unavailable. See the
[manual](manual.md#show-applications).

**Remote IP change (Windows).** A machine running Stage Info as administrator,
with its off-by-default setting on, can be asked from the Machines tab to change
one adapter's IPv4 settings. Someone there must accept; the previous settings
are journalled first and restored automatically unless the requester reaches
the new address within 60 s. See the [manual](manual.md#changing-another-computers-ip-address-windows).

## Windows behavior

- Adapters come from `GetAdaptersAddresses`; `GetIfEntry2` identifies software
  adapters (Hyper-V, VirtualBox, Wi-Fi Direct). VPN adapters are recognised by
  interface type and common driver names. Loopback is hidden.
- Desktop size is the source mode in physical pixels; the active signal is the
  target mode's active size and vertical sync rate. OS scaling comes from the
  monitor's effective DPI, so the process declares per-monitor DPI awareness.
- The display query retries a bounded number of times when a display is plugged
  in during the read.
- Built as a windowed program, it attaches to the starting terminal so `--help`,
  `--version`, `--print` and argument errors are visible there.
- The window uses OpenGL. If OpenGL is unavailable (virtual machines, the
  Microsoft Basic Display Adapter, some remote desktop sessions), Stage Info
  restarts itself with Direct3D 12; `--renderer glow|wgpu` forces one. Startup
  failures are shown in a dialog rather than disappearing silently.

## Linux behavior

- Non-loopback interfaces are grouped by kernel name. sysfs distinguishes Wi-Fi,
  physical, tunnel and software interfaces and provides link speed; default
  gateways come from `/proc/net/route` and `/proc/net/ipv6_route`. DNS and DHCP
  state are not reported.
- Wayland reports each output's current mode, refresh rate and transform. Core
  Wayland does not expose desktop canvas size or scan format, so those stay
  unavailable instead of being inferred.
- X11 RandR reports the CRTC desktop size separately from the active output mode,
  primary output, rotation, outputs sharing a CRTC (duplicates), fractional
  refresh from mode timing, and interlaced modes.

## Preferences

Optional `stage-info.json` lives **beside the executable**, not in the current
working directory. No config is needed to launch. It holds the start tab, the
machine role, whether sharing is on and the manually added machines; the last
three are saved when changed in the window, and never otherwise. Collected
information is never written. If the folder is read-only, the change applies
until Stage Info closes and a notice says so. Invalid preferences produce a
visible error and use defaults without changing the file. Version 1 files are
read as is. See the [config, protocol and text summary
contract](interfaces/stage-info.md) and [example](interfaces/examples/stage-info-v2.json).

[Manual](manual.md) · [Implementation plan and suggested information](plan.md) · [Changelog](changelog.md)
