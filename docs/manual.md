# Stage Info manual

Stage Info shows, on one screen, what a show computer is: its role, its IP
addresses and what it sends to each display, plus every other show computer
running Stage Info. It changes nothing on the computer, except one desktop
size on Windows when you ask (below). All screenshots use labelled example data.

## Start

Run `stage-info.exe` (Windows) or `stage-info` (Linux, macOS). No installation or
administrator rights are needed. Keep the folder anywhere; preferences are saved
in `stage-info.json` beside the program. When you unpack a newer version into a
new folder, its first start copies the role and settings of your most recently
used previous copy (it names the file it used); permissions for other machines'
requests stay off until you turn them on again.

## 1. Set the machine role

The first time, an amber box asks what the computer does. Click **Set machine
role**, type a short name such as *PowerPoint Main*, *PC Video 1* or *Timer*, and
press Enter (Esc cancels). Below the field, click a role used before on this
computer or a common suggestion to fill it in; **×** removes a previous role
from the list, for example one saved with a typo.

![Machine role not set](images/02-role-not-set.png)

![Editing the machine role](images/03-role-edit.png)

The role is then shown in large type at the top, in the window title and on
every other Stage Info screen on the network. **Edit role** changes it.

## 2. Read the IP addresses — Overview

![Overview](images/01-overview.png)

Each connected cable or Wi-Fi network has a card with its IPv4 addresses in large
type and the prefix length beside them (`/24`). **Copy IP** copies only the
address; every other value can be selected and copied with Ctrl+C. An amber line under an adapter means it gave itself a 169.254.x.x
address: no DHCP server answered, so check the cable, the switch or set a manual
address.

Stage Info shows only the essentials by default. **Full info** (in the header)
adds everything else in every tab: the full netmask, how each
address was set, adapter descriptions, the Network and Displays detail rows,
explanations, and on the Machines tab the Stage Info version and how each
machine was found. **Less info** goes back. The choice lasts until Stage Info
closes.

**Refresh now** (F5) reads everything again. **Copy summary** (Ctrl+Shift+C)
copies all information as text for a chat or handover, whatever is shown.

## 3. Every adapter — Network

![Network tab](images/04-network.png)

The Network tab lists every adapter; with **Full info** each card adds IPv6,
gateway, DNS, DHCP or manual setup, link speed and MAC address. Virtual and VPN adapters follow the connected
ones. Unplugged or switched-off adapters are hidden: click **Show N disconnected
connections** to see them, and **Hide** to tuck them away again.

![Disconnected connections shown](images/05-network-disconnected.png)

## 4. Display outputs — Displays

![Displays tab](images/06-displays.png)

When the desktop and the signal have the same size, the card shows one
**Resolution** box with the exact refresh rate (59.94 Hz is not 60 Hz) and
progressive/interlaced scan. Otherwise it has two boxes: **Desktop**, the canvas
Windows draws, and **Active signal**, what actually leaves the computer, with
the card marked **Signal differs** and the scaling named: the graphics driver
is resizing the picture, which often explains a soft image at a projector or
switcher. Duplicated (cloned) and rotated outputs are labelled. **Full info**
adds the detail rows (type, source, position, OS and GPU scaling, HDR, colour
depth) and **Screen prefers (EDID)**: the mode the screen itself asks for (its preferred
timing), read from the screen. It is only a preference, never what is sent.

On macOS the card shows the desktop in pixels (the framebuffer, for example
3024 × 1964 on a Retina panel at 200 %), the refresh rate and the screen's
native mode; macOS does not say which signal leaves the computer, so **Active
signal** stays unavailable.

**Match signal to desktop (Windows).** Under a differing output, this button
makes the output send the desktop's own size (for example a 1080p signal for a
1080p desktop instead of a 4K signal scaled from it), so the picture is sent
pixel for pixel. The desktop, its layout and its text size do not change; the
screen, projector or switcher must accept that size. The screen may go dark for
a moment, then a dialog asks **Keep this signal?** Click **Keep** within 15
seconds, or the previous signal comes back by itself (also if the dialog is off
screen or Stage Info closes). Stage Info first turns the graphics driver's
scaling off for that output (waiting up to 5 seconds for the driver to switch) (as the Windows and driver control panels do), and
if the signal still differs, asks Windows for an unscaled layout. If the driver
still sends something else than the desktop size, Stage Info puts the previous
signal back at once and says what each way gave. If a driver control panel
(NVIDIA, AMD, Intel) forces "GPU scaling", switch it to display scaling there. The button is unavailable for duplicated outputs, virtual or remote
outputs, and with example data; change those in Windows display settings.

**Let the driver scale to the screen's mode (Windows, Full info).** The
reverse, for testing or a screen that needs it: on an output that already sends
its desktop size, it turns the graphics driver's scaling back on, so the output
sends the screen's own mode (for example 4K) and the driver scales the desktop
to it. Same confirmation: **Keep** within 15 seconds or the previous signal
comes back. If the signal stays the same, the screen's own mode is already the
desktop size and there is nothing to scale.

## 5. Other show computers — Machines

![Machines tab](images/07-machines.png)

Every computer running Stage Info on the same network appears automatically,
named by its role, with its addresses (adapter, IP and prefix) and every
display's size and refresh rate; amber marks a desktop scaled to a different
signal size. The status tells you whether it answers now:

| Status | Meaning |
| --- | --- |
| ONLINE | Heard in the last few seconds |
| LISTED ONLY | Announced, but a firewall blocks direct checks |
| NOT RESPONDING | Silent for a few seconds: busy, unplugged or asleep |
| OFFLINE | Gone for 30 s or more, or Stage Info was closed there |

Click a machine, or right-click it for a menu, to open its details: role,
status, addresses, networks, displays and show applications. The window has
its own **Full info / Less info** button, the same switch as the header's (it
changes both), so it can be toggled without closing the window. Full info adds
its Stage Info version, the channels that reach it, when it was last heard,
every network and display detail and the computer details:

![Machine details](images/08-machine-details.png)

The menu also copies its IP or role. **Forget** hides it until it is heard
again.

**Not finding a machine?**

- On Windows, allow Stage Info through the firewall when asked (private network).
- Both computers need **Share this computer and find other machines** ticked.
- On another subnet or VLAN, or on Wi-Fi with client isolation, type its IP
  under **Add a machine by IP address**.
- Below the machines, **Finding machines** says whether discovery works
  (Working, Limited, Not working); with **Full info** it lists each channel
  (mDNS, its backup port, broadcast, direct) and why one does not work.

### Show applications

Each machine card lists the show applications running there, for example
`PowerPoint · PowerPoint Video Monitor ✔ · MPC-HC`. ✔ means PowerPoint Video
Monitor answers on its status port; in amber, it is running but not answering.
The Overview tab shows the same list for this computer, with what each has open:

![Show applications on the Overview](images/09-show-applications.png)

**Manage applications…** (under the list) chooses what Stage Info watches and
starts:

![Manage applications](images/11-manage-applications.png)

- **Watch**: untick to hide an application, here and on other machines.
- **Start**: tick to offer **Start …** and **Restart …** for it (Windows). By
  default only PowerPoint Video Monitor has it.
- **Auto-accept**: tick to accept other machines' requests to start or restart
  it without the dialog (below). Only for applications ticked under Start; off
  by default.
- **Location**: where its program is, for example
  `D:\Show\powerpoint-video-monitor.exe`. Leave it empty to let Stage Info
  search (below). **Find** searches now and **Use** saves what it found. A
  location that does not exist is shown in amber; then nothing else is searched.
- **Add an application**: a name, the executable (for example `Millumin.exe`,
  or leave it empty and give the location), an optional location and its kind.
  Added applications can be removed again.

Changes are saved at once in `stage-info.json`.

On Windows, **Start PowerPoint Video Monitor** (or any application allowed to
start, without a location) finds it, in this order: beside
Stage Info (or in a sibling `powerpoint-video-monitor` folder), in the usual
program folders (including each catalog application's own install folders, such
as `VideoLAN\VLC` or PowerPoint's `Microsoft Office\root\Office16`, `Office16`,
`Office15`, `Office14`, `Office12` and `OFFICE11`, in both 64- and 32-bit
Program Files, newest version first, and every executable name it has), where Config Central installs it
(`%LOCALAPPDATA%\ConfigCentral\apps\…\powerpoint-video-monitor`, the version it
marks current), and otherwise in your Downloads, Documents and Desktop folders
(also their OneDrive copies), up to three folders deep, newest copy first. **Restart PowerPoint Video
Monitor…** asks first, asks it to close, waits 10 s, and only ends it after a
second confirmation. Stage Info never closes PowerPoint, vMix or anything else
unless you allowed it to start that application.

To let the crew start or restart them from another computer, tick **Let other
machines ask to start or restart these applications here** on that computer
(off by default). Its card then offers **Start …** or **Restart …** for each
application allowed to start there; the request shows
a dialog on that computer, and nothing happens unless someone there clicks
**Accept** within 30 s. The requesting window follows each step.

To skip that dialog, for example on an unattended playback PC, tick **Accept
their requests without asking** under that setting (every application allowed
to start), or tick only some applications under **Auto-accept** in **Manage
applications**. The request is then carried out at once, and the card shows
the last one accepted this way. Anyone on the network can send such a request
and Stage Info cannot verify who sent it, so turn this on only on a show
network you trust. Ending an application that does not close still asks at
that computer, and the one-request-at-a-time and 5 s limits still apply.
Network changes always need someone to accept. Open
presentation names are only shared when **Share open presentation names with
other machines** is ticked.

### Changing another computer's IP address (Windows)

To move a playback PC onto the show subnet from where you sit: on **that**
computer, start Stage Info **as administrator** (right-click, *Run as
administrator*) and tick **Let other machines ask to change this computer's IP
addresses** on the Network tab (off by default). Its card then offers
**Change IP address…**. Pick the adapter, type the address, prefix (or mask),
optional gateway and DNS, or choose DHCP. Stage Info warns when the address is
already used, or when this computer has no address in the new subnet.

Someone at the other computer must click **Accept** within 60 s. It then
writes down its current settings, applies the new ones, and keeps them only if
this computer reaches it on the new address within 60 s. Otherwise, if its
cable is unplugged, or if Stage Info is closed meanwhile, it puts the old
settings back by itself; after a crash or power cut it does so at the next
start. The person there can also click **Keep it now** or **Undo now**. When the
new subnet is not reachable from here, the new address is added as a manual
machine once the change is kept.

Untick sharing on untrusted networks: anyone on the local network can read what
Stage Info shares. Everything else keeps working with sharing off.

## 6. This computer — Computer

![Computer tab](images/10-computer.png)

The **Computer** tab is for a handover: computer name, machine role, operating
system and version (for example *Windows 11 Pro 24H2 (build 26100.2605)*), time
since it started, power (mains or battery, with the charge), the default sound
output, and the Stage Info version. Other machines see the same in their
details window, and **Copy summary** adds it as a `COMPUTER` block. A value
that cannot be read says *unavailable*.

**Start Stage Info when I sign in** (below) makes Stage Info open by itself
when this user signs in; untick it to stop. It changes only this user's
startup programs (Windows: the same list as Task Manager → Startup apps).
If the portable folder moved, it says the entry starts another copy:
**Start this copy instead** fixes it. If Task Manager switched it off,
**Turn it back on**. On Linux the sound output comes from
`pactl` (PulseAudio or PipeWire) when installed; macOS shows no sound output.

## Command line

| Command | Does |
| --- | --- |
| `stage-info --print` | Print the summary to the terminal, no window |
| `stage-info --config FILE` | Use another preferences file |
| `stage-info --renderer wgpu` | Windows: use Direct3D 12 if the window will not open |

## For maintainers: refreshing these screenshots

Demo data is for documentation and debugging only; it has no switch in the
window and is not listed in `--help`. To retake every screenshot:

```sh
mkdir -p /tmp/stage-info-shots
printf '{"version":4,"sharing":false}\n' > /tmp/stage-info-shots/config.json
cargo run --locked -p stage-info -- --demo-data \
  --config /tmp/stage-info-shots/config.json --capture /tmp/stage-info-shots
for f in /tmp/stage-info-shots/*.ppm; do magick "$f" "docs/images/$(basename "${f%.ppm}").png"; done
```

The window opens, steps through each scene and closes. `--demo-data --print`
prints the example summary.
