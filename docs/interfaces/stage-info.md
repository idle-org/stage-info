# Stage Info preferences v2

Optional UTF-8 JSON object, named `stage-info.json` beside the executable, or read
from the exact `--config PATH` (relative paths resolve against the working directory).
The canonical [v2 example](examples/stage-info-v2.json) and [v1
example](examples/stage-info-v1.json) are exercised by Rust tests.

| Field | Type | Meaning/default |
| --- | --- | --- |
| `version` | Required integer | `2`; `1` is migrated (below); any other value is rejected before interpreting fields |
| `start_tab` | Optional string enum | `overview` (default), `network`, `displays` or `machines` |
| `role` | Optional string | Machine role, e.g. `PowerPoint Main`; default empty (not set). At most 48 characters; control characters are removed and surrounding whitespace trimmed |
| `sharing` | Optional boolean | Announce this computer and find other machines; default `true` |
| `manual_peers` | Optional array of strings | Machines to check directly: `IP` or `IP:port` (IPv6 with port as `[addr]:port`; port 1–65535); at most 64; default empty |

Unknown fields, invalid enum values or entries, an over-long role, malformed JSON
and missing versions are errors. A missing implicit file means defaults; a missing
explicit file is an error. Read or validation errors are shown in the GUI, which
opens with defaults and then never writes that file, so the original can be fixed.

**Migration.** A v1 file (`version` and optional `start_tab` among `overview`,
`network`, `displays`) is read as v2 with the new fields at their defaults. It is
rewritten as v2 only when the user saves a change. v2 files are not readable by
Stage Info 0.8.7 and earlier, which report an unsupported version.

**Saving.** Setting the role, switching sharing, and adding or removing a manual
machine save immediately: pretty-printed v2 JSON with every field, written to
`<name>.json.tmp` and renamed over the file. A failed save leaves the old file in
place, keeps the change for the session and shows a notice. Tab changes are not
saved. Serialization preserves field values, but not whitespace, key order or
unknown text; JSON comments are unsupported.

The file is portable between supported operating systems. It contains no
collected observations or computer identifiers, but `role` and `manual_peers`
describe the show network. Demo mode is never saved.

## Discovery protocol 1

With sharing on, Stage Info announces itself and finds other copies on the local
network through four independent channels. Each runs on its own thread; any
channel may fail (port in use, firewall, no multicast) without affecting the
others or the rest of the app, and its state is shown on the Machines tab.

| Channel | Transport | Default ports |
| --- | --- | --- |
| mDNS | DNS-SD service `_stage-info._tcp.local.` | UDP 5353 |
| mDNS (backup port) | same service, private multicast port | UDP 47353 |
| Broadcast | JSON `hello`/`bye` datagrams | UDP 47474 and 47475 |
| Direct | TCP details server, one query per connection | TCP 47474, else 47475, else any free port |

Beacon and mDNS sockets use address/port reuse, so several programs (and several
Stage Info copies) can share them. Text is UTF-8 JSON. Received values are
validated and bounded: oversized or invalid messages are ignored.

**Identity** (in every message): `id` (1–32 ASCII letters, digits or `-`; stable
per computer: FNV-1a 64-bit hash of the lowercased computer name and sorted
Ethernet/Wi-Fi MAC addresses, as 16 hex digits), `name` (computer name, at most
64 characters), `role` (as in the preferences; empty when not set), `version`
(Stage Info version), `os` (`windows`, `linux`, `macos`…), `port` (details server
TCP port, `0` while unavailable) and `addresses` (IP strings, most useful first,
at most 32).

**Beacon datagrams** (at most 1200 bytes) are sent every 2 s to
255.255.255.255, each adapter's directed broadcast address and every IPv4
manual machine, on each beacon port. [`hello`](examples/stage-info-hello-v1.json) is
`{"type":"hello","app":"stage-info","protocol":1, …identity}`; trailing
`addresses` are dropped to fit. When sharing stops,
`{"type":"bye","app":"stage-info","protocol":1,"id":…}` marks the machine offline
at once.

**mDNS.** The service instance carries TXT keys `app`, `protocol`, `id`, `name`,
`role`, `version` and `os`; the SRV port is the details server port. It is
re-registered when the role, addresses or port change.

**Details.** A client connects to the details port, sends
`{"app":"stage-info","protocol":1,"type":"query"}` and a newline, and reads one
newline-terminated [`Info`](examples/stage-info-info-v1.json) object (at most
512 KiB) before the server closes: `app`, `protocol`, the identity fields, and
`snapshot`, the machine's latest live reading or `null` before the first one (or
if it would exceed the limit). Demo data is never shared. The snapshot holds
`computer`, `networks`, `displays` and `notes`; each section is `{"Ok":[…]}` or
`{"Err":"reason"}`. Its fields mirror the window: addresses carry `ip`, `prefix`
(0–32 IPv4, 0–128 IPv6), `origin` (`manual`, `dhcp`, `link_local`,
`router_advertisement`, `other`) and `conflict`; speeds are bits per second;
displays carry `desktop`/`signal` as `[width, height]` pixels, `position`, and
`refresh_rate` as an exact `numerator`/`denominator` (non-zero) fraction in Hz.
Unknown values are `null`.

Machines are checked every 5 s (3 s while their details window is open, 20 s
when broadcasts arrive and details are known, 60 s after `bye`); manual machines
every 5 s on their port, or on both default ports when none is given.

**Status.** A machine heard by broadcast or a direct answer within 8 s is
*Online*; listed only by mDNS, *Listed, not answering*; silent for up to 30 s,
*Not responding*; then, or after `bye`, *Offline*. Its last details stay readable.

**Compatibility.** The protocol is in its **development phase**: a release may
change it incompatibly, with a new protocol number and a note in the release
notes, until it is declared stable (see
[the planned redesign](../stage-info/tasks/protocol-compatibility.md)). Messages
with another `app` are ignored. A different
`protocol` number is incompatible: the machine is named in a notice, never
interpreted. Additive optional fields may appear within protocol 1 and must be
ignored by readers; anything else needs a new protocol number. Like the text
summary, the snapshot is not a file export or import format.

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
5. `Note: <text>` for each platform note.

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
