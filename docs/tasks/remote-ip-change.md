# Task: request an IP address change from the Machines tab, with automatic rollback

Status: **built** 2026-12-08 (protocol 2 minor 2; owner chose run-as-administrator with an opt-in setting). Written 2026-12-08 for a separate agent session.
Owner of the decision to build it: the repository owner (requested it).

## Goal

From the Machines tab on one Stage Info computer (the *requester*), an operator
asks another Stage Info computer (the *target*) to change the IPv4 settings of
one of its adapters, for example to move a playback PC onto the show subnet.
If the new settings stop the connection from working, the target **rolls back
automatically** to the last working settings. Offer the action only when it is
plausible that it will work.

## Read first

- `AGENTS.md` (Stage Info entry, conventions, gates, commit rules).
- `docs/stage-info/plan.md`: **Product boundary** currently says network
  settings stay read-only and discovery has "no remote control or remote
  changes, ever". This task changes that boundary at the owner's request:
  rewrite those paragraphs to describe exactly what is now allowed and the
  safety rules below. Do not widen it further.
- `docs/interfaces/stage-info.md`: discovery protocol 1 (TCP details server,
  versioning and compatibility rules). Any protocol change is documented there
  with tested examples in `docs/interfaces/examples/`.
- Prior art to follow: `src/platform/display_mode.rs` and
  `src/gui/display_match.rs` (Windows-only change: test, session-only apply,
  countdown, automatic restore, worker threads, readable result codes, pure
  helpers tested on every host).
- `src/discovery/` (`wire.rs` validation and bounds, `net.rs` details server and
  `fetch`, `mod.rs` state), `src/platform/windows.rs` (adapter LUIDs/indexes via
  `GetAdaptersAddresses`), `src/gui/machines.rs` (cards, context menu, details).

## Hard constraints discovered so far

1. **Windows only**, like Match desktop to signal. Other systems do not offer
   or accept it (`SUPPORTED = cfg!(windows)`); the target advertises support.
2. **Administrator rights.** Changing addresses, gateway and DNS needs an
   elevated process. Stage Info runs unelevated. Options to evaluate and
   document (pick one, explain why):
   - A UAC prompt on the target via `ShellExecuteExW` with `runas`, relaunching
     `stage-info.exe` with a hidden one-shot subcommand that applies a JSON
     change file and exits. UAC appears on the target's secure desktop, so
     **someone must be at the target** to accept: say so in the UI.
   - An opt-in "allow network changes from other machines" mode that requires
     Stage Info itself to be started as administrator. No UAC per change, but
     the setting must be explicit, visible and off by default.
   - Never install a service or scheduled task, and never store credentials.
3. **No authentication** exists in discovery: anyone on the LAN can talk to the
   details server. The target must not apply a request without **local
   consent**: at minimum a dialog on the target ("PowerPoint Main asks to change
   Ethernet to 10.0.0.12/24. Accept / Refuse", auto-refuse after ~60 s), and
   the opt-in setting above, off by default. Consider a short code shown on the
   target and typed on the requester. Refuse requests while a dialog is open,
   and rate-limit them.
4. **The target drives the rollback.** After the change, the requester may be
   unreachable, so the decision cannot depend on the requester alone.
5. **Native APIs, no localized command parsing.** Prefer IP Helper:
   `CreateUnicastIpAddressEntry` / `DeleteUnicastIpAddressEntry`,
   `CreateIpForwardEntry2` / `DeleteIpForwardEntry2` (default gateway),
   `SetInterfaceDnsSettings` (Windows 10 2004+; otherwise document the
   fallback), and DHCP enable/disable. If `netsh` is used anywhere, pass
   arguments only and never parse its localized output.
6. IPv4 only for the first version. IPv6 stays read-only.

## Required behaviour

### Plausibility: when the action is offered

Show **Change IP address…** (card button and right-click menu) only when:

- the target is ONLINE through the Direct channel (TCP works now) and advertises
  the capability and that the setting is enabled;
- the target runs Windows and a compatible protocol;
- this is not example data.

In the dialog, validate before sending (pure functions, tested on every host):

- address, prefix (8–30), optional gateway, optional DNS (max 2), or "use DHCP";
- the address is not the network or broadcast address of its subnet; the gateway
  is inside the new subnet and differs from the address;
- warn (and require an explicit tick) when the new address is already used by a
  known machine or appears in the target's own snapshot on another adapter;
- warn when the requester has no address in the new subnet: "This computer will
  lose contact with it; the change will be rolled back unless the target
  confirms its connection" (see confirmation);
- refuse virtual, VPN and disconnected adapters; pick the adapter by a stable
  identifier (LUID or `IfIndex` plus name), not by display name alone.

### The change, step by step (target side)

1. Receive a bounded, validated request on the TCP details port (new message
   type; see Protocol). Reply immediately with `pending_consent`.
2. Ask local consent (dialog, auto-refuse on timeout). Reply refused/accepted
   on the same or a follow-up connection.
3. **Journal first:** write the complete previous settings for that adapter
   (addresses with prefixes, DHCP state, gateways with metrics, DNS servers) to
   `stage-info-network-rollback.json` beside the executable (atomic write),
   with a deadline. Document this file under `docs/interfaces/`.
4. Apply the new settings (elevated path).
5. Confirmation window (suggest 60 s, configurable within bounds): the change is
   **kept only if** a confirmation arrives over the **new** address. The
   requester keeps trying the new address (it knows it) and sends `confirm`.
   Optionally also accept a local "Keep" click on the target.
6. If no confirmation arrives in time, or the adapter loses its link, or Stage
   Info closes, **restore the journal** and report it. On restore failure, show a
   persistent, clear error on the target with the previous values written out.
7. On the next start, if a journal exists with a passed deadline, restore it
   before doing anything else (covers crashes, power loss and kills), then delete
   the journal. A kept change deletes the journal.

"Last working connection" therefore means the settings recorded in step 3, the
ones over which the request was accepted.

### Requester side

- Shows progress: sent → waiting for consent at target → applying → checking
  the new address (countdown) → kept / rolled back / refused / failed, with
  reasons. Never blocks the window (worker threads, like `display_match.rs`).
- After success, add the new address as a manual peer if the subnet is not
  directly reachable, and refresh.

### Protocol

Protocol 1 says additive optional fields are fine but anything else needs a new
protocol number. Either bump to protocol 2 with a documented compatibility story
(2 must still talk to 1 for discovery; 1 peers simply never see the action) or
add a capability list to `Identity` (`"capabilities": ["ipv4-change"]`) plus new
TCP request types, and justify it against the documented rules. Bound and
validate everything as `wire.rs` does; reject unknown adapters and oversized
messages. Document messages, states and timeouts in `docs/interfaces/stage-info.md`
with example files exercised by tests.

## Tests and validation

- Pure validation, plausibility and journal (round-trip, migration/versioning,
  corrupt file) tested on every host.
- A backend trait for the platform calls so the target state machine (consent,
  apply, confirm, timeout, restore, restore-on-start, restore failure) is tested
  with a fake on every host, including the two-instance loopback style used in
  `tests/foundation.rs`.
- Windows: clippy with the host stub toolchain and the test suite under Wine
  (see how previous sessions ran it). Real API calls cannot be validated under
  Wine; say so.
- Manual hardware checklist to add to `plan.md`: two Windows PCs on a switch;
  change within the subnet; move to a subnet the requester cannot reach (must
  roll back unless a manual peer on that subnet confirms); bad gateway; DHCP to
  static and back; refuse at the target; UAC declined; kill Stage Info during
  the window (restore on next start); unplug the cable during the window.

## Docs, gates, commit

Update `plan.md` (boundary + validation), the manual (new section with the
safety story in plain words), `README.md` in `docs/stage-info/`, the interface
doc, the changelog (Unreleased) and the `AGENTS.md` Stage Info entry. Run every
gate listed in `AGENTS.md` (fmt, clippy for Linux/Windows/macOS/FreeBSD, tests
on Linux and Wine, rustdoc, coverage) and commit. Do not push or release.

## Open questions for the owner (ask before building if unclear)

- Elevation model: UAC per change (someone at the target) vs. run Stage Info as
  administrator with an opt-in setting.
- Is a consent dialog on the target acceptable for every change, or is a code
  typed on the requester enough?
- Confirmation window length (60 s suggested).
