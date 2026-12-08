# Task: a robust, backward- and forward-compatible discovery protocol

Status: **built** 2026-12-08 (protocol 2). Written 2026-12-08 for a separate agent session.
Requested by the repository owner.

## Goal

Stage Info machines running different versions keep seeing and understanding
each other. Information may be missing or new, but **missing, unknown or
invalid information never breaks a connection, hides a machine, or crashes
anything**: it degrades to "unavailable" for that value only.

The aim is a protocol that practically never needs a breaking change once it is
declared stable.

## Policy: development phase vs. stable

This is the owner's decision, and it overrides "never break" for now.

- **Development phase (now, until the owner declares the protocol stable).**
  A release **may** break compatibility when that gives a better design, so we
  are not stuck with a sub-optimal legacy protocol. Each break must be explicit:
  - bump the protocol number;
  - list the break in the changelog and the release notes ("machines on older
    versions are shown as a different version until updated");
  - keep the existing clear "different Stage Info version" notice, with names
    and versions, instead of silent failure or a crash.
  Do not carry compatibility shims for development-phase versions.
- **Stable phase (after the owner declares it, e.g. "protocol 2 is stable").**
  Only additive, optional changes. Anything else needs a new major protocol that
  is negotiated, with the old one still spoken for a documented overlap period.
- Write this policy in `docs/interfaces/stage-info.md` and `docs/stage-info/plan.md`,
  with the current phase stated clearly, and add a line to `AGENTS.md` so future
  agents follow it.

Since breaks are allowed now, this task is the moment to fix the design. Do
everything below in one deliberate break, then aim to declare it stable.

## Read first

- `AGENTS.md`; `docs/interfaces/stage-info.md` (protocol 1, its compatibility
  section and the config rules, which stay separate); `docs/interfaces/examples/`
  (`stage-info-hello-v1.json`, `stage-info-info-v1.json`) and the tests that
  decode them in `tests/foundation.rs`.
- `src/discovery/wire.rs` (envelope, `check_envelope`, `Identity::validate`,
  `encode_info`/`decode_info`, bounds), `src/discovery/net.rs` (beacon, TCP,
  mDNS TXT, `Rejected::Incompatible` handling), `src/discovery/mod.rs`
  (`incompatible` map, peer state), `src/model.rs` (all shared types: `Snapshot`,
  `Network`, `Address`, `Display`, enums, `Section<T> = Result<T, String>`,
  `try_from` validation for `Address` and `RefreshRate`).
- Related tasks that will add fields and requests:
  `tasks/remote-ip-change.md`, `tasks/show-applications.md`. Their additions
  must fit the rules defined here.

## Weak points found in protocol 1 (verify; there may be more)

1. **All or nothing on the protocol number.** Any other `protocol` value is
   "incompatible": no identity, no role, nothing. Even a purely additive change
   would require a bump and cut off old peers.
2. **Required fields everywhere.** Most `Network`, `Display` and `Identity`
   fields have no `#[serde(default)]`, so a newer peer that drops or renames a
   field makes `decode_info` fail and the whole machine's details vanish.
3. **Unknown enum values fail the whole message** (`AdapterKind`, `LinkState`,
   `AddressOrigin`, `Rotation`, `ScanFormat`, `DisplayKind`…). A new adapter
   type in a newer version would break older readers.
4. **One bad value rejects everything.** A single out-of-range prefix or a zero
   refresh-rate denominator (validated by `try_from`) rejects the full `Info`.
   It should drop that value or item and keep the rest.
5. **Rust-specific encoding.** Sections are serialized as `{"Ok": …}` or
   `{"Err": "…"}`. Choose a language-neutral, documented shape, for example
   `{"status":"ok","items":[…]}` / `{"status":"unavailable","reason":"…"}`, with
   room for a third state.
6. **No capability negotiation.** Feature requests from the related tasks need
   a way to know whether a peer supports them, without guessing from versions.
7. **Size limits and truncation** (1200-byte datagrams with trailing addresses
   dropped, 512 KiB details with the whole snapshot dropped) are reasonable, but
   their behaviour for new fields is unspecified.
8. mDNS TXT keys, the beacon and TCP share identity fields; keep them in step
   from one definition.

## Required design

- **Version fields with meaning.** For example `protocol: {major, minor}` or a
  major number plus `capabilities: [..]`. A different major in the stable phase
  is incompatible. A higher minor, or unknown capabilities, are always readable:
  ignore what you do not know.
- **Tolerant readers.**
  - Every field except a minimal core (app, protocol, id) is optional with a
    defined default meaning "unknown".
  - Unknown fields are ignored. Keep and test this; do not add
    `deny_unknown_fields` to wire types (the config file is different and stays
    strict).
  - Unknown enum values decode to an explicit `Unknown`/`Other` variant (keep
    the raw string if useful), never an error.
  - Invalid values are dropped item by item, with a count of what was dropped
    available for diagnostics.
- **Conservative writers.** Never send a field with a changed meaning; add a new
  field instead. Never reuse removed names. Keep units in names or docs
  (`speed_bps`, pixels, Hz fractions).
- **Graceful UI.** Missing values show "unavailable" in the cards and details.
  A peer whose details partly failed to decode still shows its identity and role,
  plus a quiet note ("Some details from this machine were not understood:
  newer version?").
- **Requests** (IP change, launch): only sent when the peer's capabilities list
  them. An unknown request type gets a structured "unsupported" answer, not a
  dropped connection.
- **Message types:** unknown `type` values on UDP and TCP are ignored without
  marking the peer incompatible.

## Tests (most of the work)

- Golden examples in `docs/interfaces/examples/` for the new protocol, decoded
  by tests. Keep the protocol 1 examples to test that a protocol 1 peer produces
  a clear incompatibility notice rather than a crash.
- Forward compatibility: decode messages with extra fields, extra enum values,
  extra sections, extra capabilities and extra request types; everything known
  still works.
- Backward compatibility: decode messages with every optional field removed, one
  at a time (generate these from the golden example in the test), and confirm
  the identity always survives.
- Robustness: every value invalid in turn (out-of-range numbers, wrong JSON
  types, huge strings and lists, NaN-like values, nested garbage) drops only that
  value or item. Add a small property-style or exhaustive mutation test over the
  golden example; no new heavy dependency without justification. Nothing panics.
- The two-instance loopback test in `tests/foundation.rs` keeps passing, plus a
  variant where one side sends a synthetic "future minor version" payload.

## Docs, gates, commit

- `docs/interfaces/stage-info.md`: the new protocol, its versioning,
  compatibility rules, current phase (development), and examples.
- `plan.md` (policy and validation), changelog Unreleased (state the deliberate
  break and the new guarantees), release notes text for the next release, and
  the `AGENTS.md` line.
- Run every gate in `AGENTS.md` (fmt, clippy for Linux/Windows/macOS/FreeBSD,
  tests on Linux and under Wine, rustdoc, coverage) and commit. Do not push or
  release.

## Open questions for the owner

- What should mark the end of the development phase? For example a named
  release, or a period without protocol changes across real shows.
- Once stable, how long must a new major version keep speaking the previous one?
  (For example two releases or six months.)
