# Stage Info preferences v3

Optional UTF-8 JSON object, named `stage-info.json` beside the executable, or read
from the exact `--config PATH` (relative paths resolve against the working directory).
The canonical [v3 example](examples/stage-info-v3.json), [v2
example](examples/stage-info-v2.json) and [v1 example](examples/stage-info-v1.json)
are exercised by Rust tests.

| Field | Type | Meaning/default |
| --- | --- | --- |
| `version` | Required integer | `3`; `1` and `2` are migrated (below); any other value is rejected before interpreting fields |
| `start_tab` | Optional string enum | `overview` (default), `network`, `displays` or `machines` |
| `role` | Optional string | Machine role, e.g. `PowerPoint Main`; default empty (not set). At most 48 characters; control characters are removed and surrounding whitespace trimmed |
| `sharing` | Optional boolean | Announce this computer and find other machines; default `true` |
| `manual_peers` | Optional array of strings | Machines to check directly: `IP` or `IP:port` (IPv6 with port as `[addr]:port`; port 1–65535); at most 64; default empty |
| `recent_roles` | Optional array of strings | Roles saved on this computer, most recent first, offered when editing the role; at most 12, each at most 48 characters; cleaned like `role`, case-insensitive duplicates removed; default empty. v3 only |
| `allow_remote_launch` | Optional boolean | Let other machines ask (with consent here) to start or restart PowerPoint Video Monitor; Windows only; default `false`. v3 only |
| `share_app_titles` | Optional boolean | Share what show applications have open (the followed presentation name); default `false`. v3 only |

Unknown fields, invalid enum values or entries, an over-long role, malformed JSON
and missing versions are errors. A missing implicit file means defaults; a missing
explicit file is an error. Read or validation errors are shown in the GUI, which
opens with defaults and then never writes that file, so the original can be fixed.

**Migration.** A v2 file has the same fields without `recent_roles`,
`allow_remote_launch` and `share_app_titles` (rejected there) and is read as v3 with an empty list. A v1 file (`version` and optional `start_tab` among `overview`,
`network`, `displays`) is read as v2 with the new fields at their defaults. It is
rewritten as v3 only when the user saves a change. v3 files are not readable by
Stage Info 0.8.9 and earlier, and v2 files not by 0.8.7 and earlier; they report
an unsupported version.

**Saving.** Setting the role, removing a recent role, switching sharing, and
adding or removing a manual machine save immediately: pretty-printed v3 JSON with every field, written to
`<name>.json.tmp` and renamed over the file. A failed save leaves the old file in
place, keeps the change for the session and shows a notice. Tab changes are not
saved. Serialization preserves field values, but not whitespace, key order or
unknown text; JSON comments are unsupported.

The file is portable between supported operating systems. It contains no
collected observations or computer identifiers, but `role` and `manual_peers`
describe the show network. Demo mode is never saved.

## Discovery protocol 2

With sharing on, Stage Info announces itself and finds other copies on the local
network through four independent channels. Each runs on its own thread; any
channel may fail (port in use, firewall, no multicast) without affecting the
others or the rest of the app, and its state is shown on the Machines tab.

| Channel | Transport | Default ports |
| --- | --- | --- |
| mDNS | DNS-SD service `_stage-info._tcp.local.` | UDP 5353 |
| mDNS (backup port) | same service, private multicast port | UDP 47353 |
| Broadcast | JSON `hello`/`bye` datagrams | UDP 47474 and 47475 |
| Direct | TCP details server, one request per connection | TCP 47474, else 47475, else any free port |

Beacon and mDNS sockets use address/port reuse, so several programs (and several
Stage Info copies) can share them. Text is UTF-8 JSON.

### Versioning and phase

Every message carries `app` (`"stage-info"`) and `protocol`, the **major**
version (`2`). The identity also carries `minor` (`1` today) and `capabilities`.
Minor 1 added the `applications` section, the `app-launch` capability and the
`app-launch`/`request-status` requests.

- A different major is incompatible: the machine is named, with its protocol,
  in the "different Stage Info version" notice and is not interpreted further.
  A details server answers a request of another major with its own identity only
  (an `info` without snapshot), so the other side can name it too.
- A higher minor, unknown capabilities, unknown fields, unknown message or
  request types, and unknown enum values are always readable: whatever is not
  understood is ignored.

**Current phase: development.** Until the owner declares the protocol stable, a
release may change it incompatibly when that gives a better design. Each break
bumps `protocol`, is listed in the changelog and the release notes ("machines on
older versions are shown as a different Stage Info version until updated"), and
keeps the clear notice above. No compatibility shims are kept for
development-phase versions. Protocol 1 (Stage Info 0.8.7–0.8.9) is such a
version: it and protocol 2 see each other only in that notice.

**Stable phase** (after the owner declares, for example, "protocol 2 is
stable"): only additive, optional changes, signalled by a higher `minor` or a new
capability. Anything else needs a new major protocol that is negotiated, while
the previous one is still spoken for a documented overlap period.

### Reading and writing rules

Readers are tolerant. Only `app`, `protocol`, `type` and the machine `id` are
required; without them a message is ignored. Every other field is optional and,
when missing, means "unknown" (`null`, empty or `0` as listed below).

- Unknown fields are ignored (wire types never deny unknown fields; the
  preferences file above stays strict).
- `kind` and `state` of adapters and `origin` of addresses map unknown values to
  `other`/`unknown`. Other optional enums (`kind`, `scan_format`, `rotation` of
  displays) read an unknown value as unknown (`null`).
- A value of the wrong type or out of range is dropped on its own: an invalid
  address (bad IP or prefix) or display is removed from its list, an invalid
  refresh rate (zero numerator or denominator) becomes unknown. Lists keep at
  most 256 items and text at most 256 characters (identity texts 64, the role
  48), control characters removed.
- Values present but not understood are counted; a machine with any shows
  "Some details from this machine were not understood: newer version?" on its
  card and in its details.

Writers are conservative: a field never changes meaning (a new field is added
instead), removed names are never reused, and units are in names or here
(`speed_bps`, pixels, Hz fractions). Writers always send every field they know.

### Identity

In every `hello` and `info`: `id` (required; 1–32 ASCII letters, digits or `-`;
stable per computer: FNV-1a 64-bit hash of the lowercased computer name and
sorted Ethernet/Wi-Fi MAC addresses, as 16 hex digits), `name` (computer name,
at most 64 characters; "Unnamed computer" when empty), `role` (as in the
preferences; empty when not set), `version` (Stage Info version), `os`
(`windows`, `linux`, `macos`…), `port` (details server TCP port, `0` while
unavailable or unknown), `addresses` (IP strings, most useful first, at most
32), `minor` (integer) and `capabilities` (at most 32 names of 1–32 lowercase
letters, digits or `-`; others are ignored). A capability says the machine
offers an optional feature *now*; requests for it are only sent to machines that
list it. Defined: `app-launch` (minor 1), offered only on Windows while
`allow_remote_launch` is on.

### Beacon and mDNS

**Beacon datagrams** (at most 1200 bytes) are sent every 2 s to
255.255.255.255, each adapter's directed broadcast address and every IPv4
manual machine, on each beacon port. [`hello`](examples/stage-info-hello-v2.json)
is `{"type":"hello","app":"stage-info","protocol":2, …identity}`; trailing
`addresses`, then trailing `capabilities`, are dropped to fit. When sharing
stops, `{"type":"bye","app":"stage-info","protocol":2,"id":…}` marks the machine
offline at once. Datagrams of any other `type` are ignored.

**mDNS.** The service instance carries TXT keys `app`, `protocol`, `minor`, `id`,
`name`, `role`, `version`, `os` and `caps` (capabilities, comma-separated, at
most 200 bytes); the SRV port is the details server port and the address records
give `addresses`. These keys come from the same definition as the JSON identity.
It is re-registered when the role, addresses, capabilities or port change.

### Details server

A client connects to the details port, sends one newline-terminated request
line (at most 4096 bytes) `{"app":"stage-info","protocol":2,"type":…, …}` and
reads one newline-terminated reply (at most 512 KiB) before the server closes.

- `query` is answered with an [`info`](examples/stage-info-info-v2.json):
  `type` `"info"`, `app`, `protocol`, the identity fields, and `snapshot`, the
  machine's latest live reading or `null` before the first one (or if it would
  exceed the limit). Demo data is never shared.
- Any request type the server does not handle is answered with
  `{"app":"stage-info","protocol":2,"type":"unsupported","request":"<type>"}`,
  never by dropping the connection silently.

The snapshot holds `computer`, `networks`, `displays`, `applications` and `notes`. Each section
is `{"status":"ok","items":[…]}` or `{"status":"unavailable","reason":"…"}`; a
missing section means the machine did not report it, and any other `status`
reads as unavailable ("not understood"), leaving room for a third state.
Addresses carry `ip`, `prefix` (0–32 IPv4, 0–128 IPv6), `origin` (`manual`,
`dhcp`, `link_local`, `router_advertisement`, `other`) and `conflict`; adapters
carry `name`, `description`, `kind` (`ethernet`, `wi_fi`, `cellular`, `tunnel`,
`virtual`, `other`), `state` (`up`, `down`, `unknown`), `mac`, `dhcp`,
`gateways`, `dns`, `speed_bps` (bits per second) and `addresses`; displays carry
`desktop`/`signal` as `[width, height]` pixels, `position` as `[x, y]`, and
`refresh_rate` as an exact `numerator`/`denominator` (non-zero) fraction in Hz,
plus the other fields of the example. Unknown values are `null`.
Applications (at most 64) carry `id` (catalog id, e.g. `powerpoint-video-monitor`),
`name`, `category` (`presentation`, `playback`, `show_control`, `streaming`,
`stage_tools`, `other`), `instances`, `health` (`answering`, `not_answering` or
`null` without a health check), `health_detail` (e.g. `answering on :18080`)
and `title` (what it has open, `null` unless the sender enabled
`share_app_titles`); text is cut to 64 characters. Only catalog applications are
ever reported.

### Requests

Requests change something on the target, so each needs **local consent**
there: a dialog naming the requester (as it describes itself, plus its IP),
auto-refused after 30 s. One request waits at a time, and a new one within 5 s
of the last is refused. Send them only to machines listing the capability.

- `{"type":"app-launch","request_id":…,"application":"powerpoint-video-monitor",
  "action":"launch"|"relaunch","from_name":…,"from_role":…}`. `request_id` is
  1–32 lowercase letters, digits or `-`. Only launchable catalog entries are
  accepted (PowerPoint Video Monitor). A relaunch accepted remotely still asks
  at the target before ending a process that did not close within 10 s.
- `{"type":"request-status","request_id":…}` polls an outcome; the requester
  polls every second for up to 2 minutes.

Both are answered with `{"type":"request-status","request_id":…,"state":…,
"detail":"…"}`, where `state` is `waiting_consent`, `working`, `done`,
`refused`, `failed` or `unknown` (unknown id; the last 16 outcomes are kept).
Readers treat any other state as unknown. A target without the capability
answers `refused` ("remote launch is turned off there").

### Checks and status

Machines are checked every 5 s (3 s while their details window is open, 20 s
when broadcasts arrive and details are known, 60 s after `bye`); manual machines
every 5 s on their port, or on both default ports when none is given.

A machine heard by broadcast or a direct answer within 8 s is *Online*; listed
only by mDNS, *Listed, not answering*; silent for up to 30 s, *Not responding*;
then, or after `bye`, *Offline*. Its last details stay readable. Like the text
summary, the snapshot is not a file export or import format.

The [protocol 1 examples](examples/stage-info-info-v1.json) are kept to test
that a protocol 1 peer produces the incompatibility notice, not a crash.

## Clipboard values

Clipboard buttons copy plain text: IP only; dotted IPv4 mask followed by a space
and `/prefix`; pixel dimensions as `width × height`; or signal timing as
`refresh Hz · scan format`, for example `59.94 Hz · Progressive`. Refresh rates
use up to two decimal places, while exact integer rates omit decimals. Interlaced
timing includes upper/lower field order when known. Missing timing components are
omitted rather than inferred. Demo values are copied literally from the visibly
labelled demo.

## Text summary (`--print` and Copy summary)

`stage-info --print` writes the summary to standard output and exits without a
window; **Copy summary** (Ctrl+Shift+C) puts the same UTF-8 text on the clipboard.
`--print --demo-data` prints the example data (a debugging option not listed in `--help`). The exit status is 0 unless both the network
and display sections are unavailable (1); argument errors exit with 2. On
Windows the summary appears in the terminal that started the program.

Layout, in order, with two-space indentation per level:

1. `DEMO DATA — example values, not this computer` only for demo data.
2. `Stage Info <version> — <computer name or "unknown computer">`, then
   `Role: <role>` when a machine role is set.
3. `NETWORK`, then one block per adapter: `<name> [<kind>, <state>]`; each IPv4
   then IPv6 address as `<ip>  <mask>  (<origin>)` using the clipboard mask form
   (`/prefix` alone for IPv6); then optional `Gateway`, `DNS` and a `·`-separated
   line with DHCP on/off, link speed (`1 Gbit/s`, `866.7 Mbit/s`) and `MAC`.
   An adapter without addresses shows `No IP address assigned`.
4. `DISPLAYS`, then one block per active output: `<name> [primary, <connector>]`;
   `Desktop  <w × h>`; `Signal   <w × h> @ <timing>`; and a `·`-separated line
   with any of: signal differs from desktop, GPU scaling, rotation, OS scale %,
   HDR on/off, bit depth, and `duplicated with <names>`.
5. `APPLICATIONS`, then one line per running catalog application: name, `×N`
   for several instances, `(health detail)` and `— title` when known.
6. `Note: <text>` for each platform note.

A section that could not be read prints `Unavailable: <reason>` instead of
entries; an empty section says so. Unknown values are written as `unavailable`
or omitted, never inferred. Address origins are `Manual`, `DHCP`,
`Self-assigned` (IPv4 169.254/16), `Link-local` (IPv6 fe80::/10),
`Router advertisement` or `Other`. Kinds are `Ethernet`, `Wi-Fi`, `Cellular`,
`VPN / tunnel`, `Virtual adapter` or `Network adapter`; states are `Connected`,
`Disconnected` or `State unknown`.

The summary is for people: pasting into chat, tickets or handover notes. It is
not versioned, may gain lines or wording in any release, and is not an import or
round-trip format; do not parse it. There is no snapshot file export or import.
