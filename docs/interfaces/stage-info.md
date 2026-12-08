# Stage Info preferences v1

Optional UTF-8 JSON object, named `stage-info.json` beside the executable, or read
from the exact `--config PATH` (relative paths resolve against the working directory).
The [canonical example](examples/stage-info-v1.json) is exercised by Rust tests.

| Field | Type | Meaning/default |
| --- | --- | --- |
| `version` | Required integer | Must equal `1`; unsupported versions are rejected before interpreting fields |
| `start_tab` | Optional string enum | `overview` (default), `network`, or `displays` |

Unknown fields, invalid enum values, malformed JSON and missing versions are
errors. A missing implicit file means defaults; a missing explicit file is an
error. Read or validation errors are shown in the GUI, which opens with defaults.
The original file is never overwritten. There are no units or numeric precision
settings. v1 has no migration; incompatible versions get an explicit error.

The file is portable between supported operating systems and contains no paths,
computer identifiers, IPs, collected observations or demo-mode preference. The
app reads it only at startup. Tab changes last only for the current session.
There is no GUI save/export action; editing or copying this file is manual.
Serialization preserves field values, but not whitespace, key order or omitted
default fields. JSON comments are unsupported.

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
`--print --demo` prints the demo. The exit status is 0 unless both the network
and display sections are unavailable (1); argument errors exit with 2. On
Windows the summary appears in the terminal that started the program.

Layout, in order, with two-space indentation per level:

1. `DEMO DATA — example values, not this computer` only for demo data.
2. `Stage Info <version> — <computer name or "unknown computer">`.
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
