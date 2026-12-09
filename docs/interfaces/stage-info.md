# Stage Info preferences v5

Optional UTF-8 JSON object, named `stage-info.json` beside the executable, or read
from the exact `--config PATH` (relative paths resolve against the working directory).
The canonical [v5 example](examples/stage-info-v5.json), [v4
example](examples/stage-info-v4.json), [v3
example](examples/stage-info-v3.json), [v2 example](examples/stage-info-v2.json) and [v1 example](examples/stage-info-v1.json)
are exercised by Rust tests.

| Field | Type | Meaning/default |
| --- | --- | --- |
| `version` | Required integer | `5`; `1` to `4` are migrated (below); any other value is rejected before interpreting fields |
| `start_tab` | Optional string enum | `overview` (default), `network`, `displays`, `machines` or `computer` (v4 and later) |
| `role` | Optional string | Machine role, e.g. `PowerPoint Main`; default empty (not set). At most 48 characters; control characters are removed and surrounding whitespace trimmed |
| `sharing` | Optional boolean | Announce this computer and find other machines; default `true` |
| `manual_peers` | Optional array of strings | Machines to check directly: `IP` or `IP:port` (IPv6 with port as `[addr]:port`; port 1–65535); at most 64; default empty |
| `recent_roles` | Optional array of strings | Roles saved on this computer, most recent first, offered when editing the role; at most 12, each at most 48 characters; cleaned like `role`, case-insensitive duplicates removed; default empty. v3 and later |
| `allow_remote_launch` | Optional boolean | Let other machines ask (with consent here) to start or restart the applications allowed to start (`launch`; by default PowerPoint Video Monitor); Windows only; default `false`. v3 and later |
| `auto_accept_remote_launch` | Optional boolean | Accept those requests without asking here, for every application allowed to start; only while `allow_remote_launch` is on; default `false`. v5 only |
| `share_app_titles` | Optional boolean | Share what show applications have open (the followed presentation name); default `false`. v3 and later |
| `allow_remote_network_changes` | Optional boolean | Let other machines ask (with consent here) to change this computer's IPv4 settings; Windows only, and only offered while Stage Info runs as administrator; default `false`. v3 and later |
| `applications` | Optional array of objects | Show applications to watch and start, and where they are; at most 64; default empty (the catalog's defaults). v4 and later; see below |

Each `applications` entry has `id` (required, 1–32 lowercase letters, digits or
`-`, unique) and optional `monitor` (boolean, default `true`: report it when
running), `launch` (boolean: offer start/restart; missing keeps the catalog
default, which is `true` only for `powerpoint-video-monitor`, and `false` for
added applications), `auto_accept` (boolean, default `false`, v5 only: accept
other machines' requests to start or restart it without asking here, only while
it may be started and `allow_remote_launch` is on; written only when `true`)
and `path` (the executable's full path, 1–1024 characters
without control characters; missing means search the usual places; when set,
only that file is started). An `id` from the catalog (`powerpoint-video-monitor`,
`powerpoint`, `mpc-hc`, `vlc`, `vmix`, `companion`, `obs`, `resolume`,
`propresenter`, `pympress`, `zoom`) adjusts that entry and must not carry
`name`, `process` or `category`. Any other `id` adds an application (the app
creates `custom-<name>`): `name` (required, 1–64 characters), `process`
(executable or process name matched case-insensitively, at most 64 characters;
`.exe` is added on Windows when missing, and Linux matches the first 15 bytes
without `.exe`; defaults to the file name of `path`, one of the two is
required) and `category` (`presentation`, `playback`, `show_control`,
`streaming`, `stage_tools`, `other`; default `other`). Catalog entries that only
repeat the defaults are not written.

Unknown fields, invalid enum values or entries, an over-long role, malformed JSON
and missing versions are errors. A missing implicit file means defaults; a missing
explicit file is an error. Read or validation errors are shown in the GUI, which
opens with defaults and then never writes that file, so the original can be fixed.

**Migration.** A v4 file has the same fields without `auto_accept_remote_launch`
and the applications' `auto_accept` (rejected there) and is read as v5 with
both off. A v3 file has the same fields without `applications` (rejected
there) and is read as v4 with an empty list. A v2 file has the same fields without `recent_roles`,
`allow_remote_launch`, `share_app_titles` and `allow_remote_network_changes`
(rejected there) and is read as v3 with an empty list. A v1 file (`version` and optional `start_tab` among `overview`,
`network`, `displays`) is read as v2 with the new fields at their defaults. It is
rewritten as v5 only when the user saves a change. v5 files are not readable by
Stage Info 0.10.3 and earlier, v4 files not by 0.9.0 and earlier, v3 files not by 0.8.9 and earlier, and v2 files not by 0.8.7 and earlier; they report
an unsupported version.

**Saving.** Setting the role, removing a recent role, switching sharing, and
adding or removing a manual machine, the Show applications settings and changes in **Manage applications** save immediately: pretty-printed v5 JSON with every field, written to
`<name>.json.tmp` and renamed over the file. A failed save leaves the old file in
place, keeps the change for the session and shows a notice. Tab changes are not
saved. Serialization preserves field values, but not whitespace, key order or
unknown text; JSON comments are unsupported.

**Preferences of a previous copy.** When the implicit file does not exist
(no `--config`, not demo mode), Stage Info looks, before its window opens, for
another copy's `stage-info.json`: one with a `stage-info.exe` or `stage-info`
executable beside it, other than its own. It looks beside the copy the sign-in
entry starts (when that is another copy), then up to three folders below the
folder holding this copy's release folders (above `stage-info…`, `versions`
and version-number folders, otherwise the executable folder's parent), then up
to three folders below the user's Downloads, Documents and Desktop (also
OneDrive's); at most 2000 folders per root, links not followed. The most
recently modified readable file wins (any version 1 to 5, migrated as above);
unreadable ones are skipped. Its values are kept except
`allow_remote_launch`, `auto_accept_remote_launch`,
`allow_remote_network_changes` and the applications' `auto_accept`, which are
turned off. The result is saved at once as this copy's file (a failed save is
shown as usual), the window names the source file, and the source is never
changed. Implemented and tested in `src/recover.rs`.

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
version (`2`). The identity also carries `minor` (`3` today) and `capabilities`.
Minor 1 added the `applications` section, the `app-launch` capability and the
`app-launch`/`request-status` requests; minor 2 added adapters' `if_index`, the
`ipv4-change` capability and the `ipv4-change`/`ipv4-confirm` requests; minor 3
added the snapshot's `launchable` list and `system` object and displays'
`preferred`/`preferred_refresh_rate`.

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
`allow_remote_launch` is on; `ipv4-change` (minor 2), offered only on Windows
while `allow_remote_network_changes` is on and Stage Info runs elevated.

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

The snapshot holds `computer`, `networks`, `displays`, `applications`, `notes`,
`launchable` and `system`. Each section
is `{"status":"ok","items":[…]}` or `{"status":"unavailable","reason":"…"}`; a
missing section means the machine did not report it, and any other `status`
reads as unavailable ("not understood"), leaving room for a third state.
Addresses carry `ip`, `prefix` (0–32 IPv4, 0–128 IPv6), `origin` (`manual`,
`dhcp`, `link_local`, `router_advertisement`, `other`) and `conflict`; adapters
carry `name`, `description`, `kind` (`ethernet`, `wi_fi`, `cellular`, `tunnel`,
`virtual`, `other`), `state` (`up`, `down`, `unknown`), `mac`, `dhcp`,
`gateways`, `dns`, `speed_bps` (bits per second), `addresses` and `if_index`
(the operating system's interface index, Windows only, else `null`); displays carry
`desktop`/`signal` as `[width, height]` pixels, `position` as `[x, y]`, and
`refresh_rate` as an exact `numerator`/`denominator` (non-zero) fraction in Hz,
plus the other fields of the example. `preferred` (minor 3) is the screen's own
preferred mode as `[width, height]` (EDID preferred timing; on macOS the native
mode) with `preferred_refresh_rate` like `refresh_rate`: a preference, never the
signal sent. `system` (minor 3, an object or `null`) carries `os_version`
(text), `uptime_seconds` (integer), `power_source` (`ac`, `battery`; unknown
values read as `null`), `battery_percent` (0–100, `null` without a battery) and
`audio_output` (name of the default sound output); each is `null` when unknown. Unknown values are `null`.
Applications (at most 64) carry `id` (catalog id, e.g. `powerpoint-video-monitor`),
`name`, `category` (`presentation`, `playback`, `show_control`, `streaming`,
`stage_tools`, `other`), `instances`, `health` (`answering`, `not_answering` or
`null` without a health check), `health_detail` (e.g. `answering on :18080`)
and `title` (what it has open, `null` unless the sender enabled
`share_app_titles`); text is cut to 64 characters. Only catalog applications and the
applications the sender's user added are ever reported; an added application's
`id` is the sender's own (e.g. `custom-millumin`). `launchable` (minor 3, a
plain list, at most 64 read) names the applications other machines may ask the
sender to start, as `{"id":…,"name":…}`; it is empty unless the sender allows
remote launches (Windows). Missing means none, or a sender before minor 3: a
sender with the `app-launch` capability and a lower minor offers only
`powerpoint-video-monitor`.

### Requests

Requests change something on the target, so each needs **local consent**
there: a dialog naming the requester (as it describes itself, plus its IP),
auto-refused after 30 s. The one exception: the target's user may accept
`app-launch` requests without asking (preferences `auto_accept_remote_launch`
or an application's `auto_accept`); such a request goes straight to `working`
with the detail "Accepted automatically". Nothing on the wire changes and the
requester cannot tell in advance; `ipv4-change` always needs consent. One request waits at a time, and a new one within 5 s
of the last is refused. Send them only to machines listing the capability.

- `{"type":"app-launch","request_id":…,"application":"powerpoint-video-monitor",
  "action":"launch"|"relaunch","from_name":…,"from_role":…}`. `request_id` is
  1–32 lowercase letters, digits or `-`. Only an `application` in the target's
  own `launchable` list is accepted (checked again when someone accepts). A relaunch accepted remotely still asks
  at the target before ending a process that did not close within 10 s.
- `{"type":"request-status","request_id":…}` polls an outcome; the requester
  polls every second for up to 2 minutes.

- `{"type":"ipv4-change","request_id":…,"if_index":12,"adapter":"Ethernet",
  "settings":{"dhcp":false,"addresses":[["10.0.0.12",24]],"gateway":"10.0.0.1"|null,
  "dns":["10.0.0.53"]},"from_name":…,"from_role":…}`. IPv4 only. `adapter` must
  match the name (first 64 characters) of the adapter with that index in the
  target's current reading, which must be connected Ethernet, Wi-Fi or
  unclassified (not virtual, VPN or disconnected). Settings follow the journal's
  `previous` shape below: one address with prefix 8–30, not the network or
  broadcast address; an optional gateway inside that subnet; at most two DNS
  servers; or `{"dhcp":true,"addresses":[],"gateway":null,"dns":[]}`. Consent
  waits 60 s. After applying, the target keeps the change only if
  `{"type":"ipv4-confirm","request_id":…}` reaches it **over the new address**
  within 60 s (for DHCP, any address); otherwise, if the link drops, or if Stage
  Info closes, it restores the journal. The requester polls `request-status` on
  the old address during consent, then sends `ipv4-confirm` to the new address
  every second. Final states: `done` (kept) or `failed` (rolled back, with the
  reason, or not restorable, with the previous values written out).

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

## Network rollback journal

`stage-info-network-rollback.json`, beside the executable, exists only while an
accepted IP change is unconfirmed (or could not be restored). It is written
atomically (temporary file renamed) **before** anything is changed; the
[example](examples/stage-info-network-rollback-v1.json) is exercised by tests.

| Field | Type | Meaning |
| --- | --- | --- |
| `version` | Required integer | `1`; any other version is reported ("restore the settings by hand"), never interpreted |
| `if_index` | Required integer | Windows interface index of the adapter |
| `adapter` | Required string | Adapter name, for messages |
| `previous` | Required object | `dhcp` (boolean), `addresses` (list of `["IPv4", prefix]`; empty with DHCP), `gateway` (IPv4 or `null`), `dns` (list of IPv4 in order; empty means from DHCP or none) |
| `deadline_unix` | Required integer | Seconds since 1970-01-01 UTC when the confirmation window ends |

Unknown fields are rejected. The journal is deleted when the change is kept or
restored. At start-up, any journal means a change was never confirmed (crash,
power loss, kill): Stage Info restores it before anything else, deletes it and
shows a notice; if restoring fails the journal stays and the notice gives the
previous values. Only IPv4 is recorded (IPv6 stays read-only); gateway metrics
and DHCP-provided DNS overrides are not recorded. Settings are applied with
`netsh interface ipv4 set|add address|dnsservers` argument lists using the
interface index; only its exit status is used.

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
   HDR on/off, bit depth, and `duplicated with <names>`; before it,
   `Screen prefers <w × h> @ <rate> (EDID)` when the screen's preference is known.
5. `APPLICATIONS`, then one line per running catalog application: name, `×N`
   for several instances, `(health detail)` and `— title` when known.
6. `COMPUTER` when known: `System`, `Uptime` (`3 h 25 min`, `2 d 4 h`), `Power`
   (`Mains power`, `On battery · battery 64%`) and `Sound`, each `unavailable`
   when not read.
7. `Note: <text>` for each platform note.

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
