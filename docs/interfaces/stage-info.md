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

Clipboard buttons currently copy plain text: IP only; dotted IPv4 mask followed
by a space and `/prefix`; pixel dimensions as `width × height`; or signal timing
as `refresh Hz · scan format`, for example `59.94 Hz · Progressive`. Refresh rates
use up to two decimal places, while exact integer rates omit decimals. Interlaced
timing includes upper/lower field order when known. Missing timing components are
omitted rather than inferred. Demo values are copied literally from the visibly
labelled demo. These strings are for human use, not a versioned machine-readable
report or import/round-trip format. There is no snapshot file export or import in
the foundation.
