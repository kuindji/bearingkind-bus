# 08b. Local API: pairing, sessions and `bkbusd`

**Goal:** an unpaired component pairs through one connection-bound state machine (commit, reveal, code, owner confirmation, commit point), and a paired component's requests are routed to the `Session` bound to its key, with the connection limits. `bkbusd` runs the node and the listener.

**Crates:** `crates/bkbus-api` (`pairing_slot.rs`, session routing), `crates/bkbus-core` (`pairing/`, `session::admit_in_actor` in `session.rs`, the session and pairing fields of `Limits`, the pairing and shutdown methods of `node.rs`), `crates/bkbusd` (new), `conformance/vectors/pairing/`.

**Spec:** §5.1 (pairing, lost confirmation, rate limits), §5.3 (binding, conflicts, refused names, retiring a key), §5.4 (30-day binding after `unregister`), §11.5 (masking), §13.3, §13.7 (unpaired connections, connection limits, pairing requests), Appendix B (B.1–B.4), and the amendment 08a Task 0 wrote (third socket tier, decline delay capped by the five-minute limit).

**Prerequisites:** 08a is merged. Read `handoff.md`, `00-architecture.md` (in particular "Router, Node and Session", "Router parts and hooks" (staging), "Command outcomes", "Processes", "Feature policy", "Time", and the contracts "Pairing", "Authorization", "Identity and consent lifecycle", "Action delivery"), `08a-api-transport.md` (its Interfaces and Task 5, in particular `PairingSlot`) and this file. Note the unit's base commit with `git rev-parse HEAD`, for the review diff.

**Layering:** `bkbus-core` owns everything the pairing decides: the state machine, its order and `pairingId` checks, the code, the owner queue, rate limits, decline memory, conflicts, expiry, the commit point, and session admission with its connection limits (`session::admit_in_actor`, used by `open_session` and by the pairing commit). The connection task (08a) forwards each pairing message through its `PairingSlot`, which this unit fills, and acts on the reply. `bkbusd` composes `Node` and `ApiServer`.

**Tech stack:** as 08a, plus data-encoding (base32), clap, iana-time-zone.

**Features:** as 08a. Pairing confirmation in tests uses `Node::confirm_pairing`, compiled under `testing` (00). Tests built with `testing` alone never call `approve_all` (it needs `dev-approval`); grants come from `TestNode::seed_grant`. The only target built with `dev-approval` is `bkbus-core`'s `pairing_dev_rows` test (`--features testing,dev-approval`, 00 "Feature policy"). `bkbusd` and its tests never see either feature.

## Global constraints (from the spec, verbatim values)

- Socket: `~/Library/Application Support/bearingkind-bus-api/api.sock`; if that path does not fit in `sun_path` (104 bytes including the NUL), `~/.bearingkind-bus/api/api.sock`; if neither fits, `/tmp/bkbus-<uid>/api/api.sock` (gap #48, 08a's amendment; `bkbus_proto::paths`). Socket mode `0600`, in a directory of its own that contains nothing else (§13.1). Linux (`$XDG_RUNTIME_DIR/bearingkind-bus-api/api.sock`) is M3 and only compiled here.
- Data dir `~/Library/Application Support/bearingkind-bus`, mode `0700` (§13.5).
- WebSocket path `/`. UTF-8 text frames only. No JSON-RPC batches. `hello` MUST be first. Ping every 30 s, close if no answer within 10 s. Message ≤ 8 MiB; larger closes the connection. Handshakes carrying an `Origin` header are rejected (§13.1).
- TLS 1.3 only, mutual, self-signed P-256 certificates. Each side checks only the peer's SubjectPublicKeyInfo (§13.3).
- Exporter: label `EXPORTER-bearingkind-bus-pairing`, empty context, 32 bytes. Code = first 4 bytes of `SHA-256(E ‖ nonceB ‖ nonceC ‖ busSPKI ‖ componentSPKI)` as a big-endian u32, mod 1 000 000, 6 digits with leading zeros (§13.3).
- Nonces are 32 bytes in standard padded base64. Commitment = `SHA-256(nonceC)`. Hashes are over raw bytes (§5.1, Appendix B "Encodings").
- Unpaired connection: only `hello`, `pair`, `pairCommit`, `pairReveal`, `pairChallenge`, `pairConfirm`, each ≤ 16 KiB, in that order. Anything out of order closes the connection; anything else fails with `not-paired`. One active `pair` per connection. Expiry 5 minutes. `paired { approved: true }` only after both confirmations arrive on the same live connection. A pairing request lives as long as its connection (§5.1).
- A decline, a binding conflict, a refused name and a discarded join all look the same to the component: `paired { approved: false }` after a random delay of 20–60 s from the decision, never past the pairing's five-minute limit: at the limit the decline is delivered and the connection closed (gap #53, 08a's amendment). A binding conflict is shown to the owner as a conflict (§5.3). A declined key is not re-offered for 30 days (§5.1). After `unregister` the binding stays 30 days: only the same binding identity may pair under the ID (§5.4).
- Limits (§13.7): pending TLS handshakes on Unix sockets 32, closed if not completed within 2 s. Unpaired connections 8 (the 2 reserved for Owner UI windows do not apply to the Unix socket). An unpaired connection that has not sent `pairReveal` within 10 s of its TLS handshake is closed. Concurrent connections per participant 16. Connection attempts per participant 60/min (token bucket). Pairing requests 5/hour per process and 20/hour in total (rolling windows).
- Error objects (B.4): `error.code` = the integer; `error.data.code` = the string code. Parse error -32700, invalid request -32600, method not found -32601, invalid params -32602. A JSON-profile violation is `invalid-payload` inside participant data and invalid params in protocol fields (Appendix B).


## Review focus

1. **The commit point.** Disconnect, expiry, owner decision and `pairConfirm` all pass through the actor in order. Expiry is checked in `pairConfirm`, `confirm_pairing` and the commit, from the connection's TLS completion, not only on `Tick`. A close observed before the commit withdraws; after it the binding stands. The commit re-checks the key (bound anywhere, even when the participant ID has no row), the participant ID (case-insensitive) and the 30-day tombstone, reserves the session through `admit_in_actor` **before** writing (a failed reservation writes nothing and declines), and `paired: true` is sent only after the commit. Pairing state is staged: a rolled-back turn leaves none. Tests in Tasks 7 and 8.
2. **Uniform declines.** Owner decline, binding conflict, refused name, discarded join, recently declined key and a failed session reservation give the same replies, the same notification and the same delay window (capped at the five-minute limit). Only the binding conflict is recorded for the owner. Tests in Tasks 7 and 8.
3. **Peer admission happens before TLS.** A foreign or unreadable peer credential never reaches the TLS or WebSocket upgrade, in the real accept loop. Test in Task 5.
4. **Error mapping.** A masked denial is exactly `BusError::masked()` on the wire (code, message and data). A JSON-profile failure is rejected at decoding, before authorization, distinct from a schema failure. Tests in 08a Task 4 and Task 9.
5. **Session identity.** The participant comes from the authenticated key. A paired primary that registers another participant's manifest gets `identity-mismatch`. Test in Task 9.
6. **`ack` is connection-bound.** `ack` goes to the `Session` of the connection it arrived on, which tries 09's wake deliveries, then 07c's action deliveries; an unknown or late ID returns `{}`. Test in Task 9.


---

### Task 6: Pairing cryptography and the shared transcript vector

**Files:**
- Create: `crates/bkbus-core/src/pairing/mod.rs` (declares `pub mod crypto;` only, for now), `crates/bkbus-core/src/pairing/crypto.rs`
- Create: `conformance/vectors/pairing/gen.py`, `conformance/vectors/pairing/transcript.json`
- Test: `crates/bkbus-core/tests/pairing_crypto.rs`

The crypto lives in core because the state machine (Task 7) checks the commitment and computes the code; `TestClient` and 11's SDK compute the component side from the same vector.

**Interfaces (produces):**
- `pub fn pairing_code(e: &[u8; 32], nonce_b: &[u8; 32], nonce_c: &[u8; 32], bus_spki: &[u8], comp_spki: &[u8]) -> String`
- `pub fn commitment(nonce_c: &[u8; 32]) -> [u8; 32]`
- `pub fn decode_nonce(b64: &str) -> Result<[u8; 32], BusError>` (standard padded base64, exactly 32 bytes; otherwise an error, which the state machine turns into a close)
- **Vector format** (normative for 08 and 11): `{ "version": 1, "cases": [ { "name", "busScalarHex", "busSpkiHex", "componentScalarHex", "componentSpkiHex", "exporterHex", "nonceB", "nonceC", "commitment", "code", "messages": [ { "dir": "c2b" | "b2c", "json": <JSON-RPC object> } ] } ] }`. Nonces and the commitment are standard padded base64. `messages` is the component-side wire transcript of one Unix-socket pairing with fixed IDs: `hello` and its result, `pair` and `{pairingId}`, `pairCommit` and `{nonceB}`, `pairReveal` and `{challengeRequired: false}`, `pairConfirm` and `{}`, then `paired {approved: true}`. Case names: `basic` (scalars `0x11…11` and `0x22…22`), `leading-zeros` (a case whose code is below 100000, found by `gen.py` by varying `nonceB[0]`).
- `gen.py` writes `transcript.json`; with `--check` it exits 1 if the file differs from what it would write. It uses only the Python standard library (`hashlib`, `base64`, `json`). It takes the two SPKIs as hex constants and computes commitment and code independently of the Rust code. The SPKI constants are printed once by the Rust test `print_vector_spkis` (`#[ignore]`) from the fixed scalars with `p256`, and pasted into `gen.py`.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn transcript_vector() { // §13.3, §5.1 step 3; shared with 11
    for c in load("conformance/vectors/pairing/transcript.json")["cases"].as_array().unwrap() {
        let (nb, nc) = (decode_nonce(s(c, "nonceB")).unwrap(), decode_nonce(s(c, "nonceC")).unwrap());
        assert_eq!(b64::std_encode(&commitment(&nc)), s(c, "commitment"), "{}", s(c, "name"));
        assert_eq!(pairing_code(&hex32(c, "exporterHex"), &nb, &nc, &hex(c, "busSpkiHex"), &hex(c, "componentSpkiHex")), s(c, "code"));
        assert_eq!(spki_of_scalar(&hex(c, "busScalarHex")), hex(c, "busSpkiHex"));          // real P-256 keys
        assert_eq!(spki_of_scalar(&hex(c, "componentScalarHex")), hex(c, "componentSpkiHex"));
        assert_eq!(msg(c, "pairCommit")["params"]["commitment"], c["commitment"]); } }
#[test] fn leading_zeros_case_present() {
    assert!(cases().iter().any(|c| s(c, "code").starts_with('0') && s(c, "code").len() == 6)); }
#[test] fn nonce_must_be_32_bytes() {
    assert!(decode_nonce(&b64::std_encode(&[0; 31])).is_err());
    assert!(decode_nonce(&b64::url_encode(&[0xfb; 32])).is_err()); }                       // base64url is not accepted
```

- [ ] **Step 2: Run** `python3 -I conformance/vectors/pairing/gen.py` (writes `transcript.json`), then `cargo test -p bkbus-core --test pairing_crypto`. Expected: FAIL (functions missing).
- [ ] **Step 3: Implement** `crypto.rs` with `bkbus_json::sha256` and `bkbus_json::b64`. Compare codes elsewhere with `subtle::ConstantTimeEq`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08b: pairing code, commitment and the shared transcript vector`.

### Task 7: Session admission and the pairing state machine (00 contract "Pairing")

Session admission comes first in this task because the pairing commit reserves its session through it.

**Files:**
- Create: `crates/bkbus-core/src/pairing/machine.rs`
- Modify: `crates/bkbus-core/src/session.rs` (the limit checks inside 07a's `admit_in_actor`, at its `// ext(08b)` line; 07a's `open_in_actor` already runs `component_by_key` → `admit_in_actor` → `open_reserved`), `crates/bkbus-core/src/limits.rs` (the fields below, at 07a's `// ext(08b)` line), `crates/bkbus-core/src/pairing/mod.rs`, `crates/bkbus-core/src/node.rs` (pairing methods), and 07a's `// ext(08b)` lines in `router/mod.rs`: the arm for `Command::Pairing(pairing::PairingCmd)`, the part `pairing: Pairings` in `Router`, and (feature `dev-approval`) the merge of `Pairings::dev_rows()` into `Node::dev_requests`
- Test: `crates/bkbus-core/tests/session_limits.rs`, `crates/bkbus-core/tests/pairing.rs` (feature `testing`), `crates/bkbus-core/tests/pairing_dev_rows.rs` (features `testing,dev-approval`)

**Interfaces (produces; 00 lists the `Node` methods):**

```rust
// limits.rs, added to 07a's Limits
pub sessions_per_participant: usize,      // 16 (§13.7)
pub session_attempts_per_min: u32,        // 60 (token bucket holding 60, refilling evenly, on Clock::now)
pub pairing_per_process_hour: u32, pub pairing_total_hour: u32,   // 5, 20 (rolling windows on the WindowClock)
pub pairing_ttl_ms: u64,                  // 300_000, from TLS completion
pub decline_delay_ms: (u64, u64),         // (20_000, 60_000)

// session.rs (the one admission path: Node::open_session and the pairing commit). 07a defines SessionSlot, admit_in_actor
// (with no limit) and open_reserved; 08b adds the checks below inside admit_in_actor, and the signatures do not change.
pub(crate) struct SessionSlot { /* participant, primary, conn: ConnInfo; staged in ctx.sessions */ }
/// In this order: take one token from the participant's attempt bucket (every call counts) → empty: rate-limited with
/// retryAfterMs = the bucket's retry time in ms, rounded up; then count the participant's live and reserved connections
/// → already sessions_per_participant: rate-limited with retryAfterMs = 1000 (a fixed hint: a concurrency limit has no
/// refill time, gap #49). Both the token and the reservation are staged in ctx.sessions; a refusal after the take is
/// Refusal::Keep, so the attempt stays counted.
pub(crate) fn admit_in_actor(ctx: &mut RouterCtx, participant: &str, primary: bool, conn: &ConnInfo) -> Result<SessionSlot, BusError>;
pub(crate) fn open_reserved(ctx: &mut RouterCtx, slot: SessionSlot) -> Session;   // registers the connection in Sessions (staged)
// open_in_actor (07a, unchanged): component_by_key (no active row → not-paired, nothing counted) → admit_in_actor → open_reserved

// pairing/mod.rs
pub struct PairingRequest { pub participant_id: String, pub name: String, pub component: String, pub component_name: String, pub launch: Option<Launch> }  // the `pair` params
pub struct PairingConn { pub conn: ConnInfo, pub exporter: [u8; 32], pub since_tls: Duration /* time since TLS completion, measured by the connection task */ }
pub enum PairingFault { Close, Error(BusError) }                                 // Close: no reply; Error: reply, then close
pub enum PairingEvent { Approved(Session), Declined, Expired }
pub struct PairingHandle { /* pairing_id, conn_id, actor sender, events: mpsc::Receiver<PairingEvent> */ }
impl PairingHandle {
    pub fn id(&self) -> &str;
    pub async fn commit(&self, p: PairCommitParams) -> Result<PairCommitResult, PairingFault>;   // nonceB from OsRng
    pub async fn reveal(&self, p: PairRevealParams) -> Result<PairRevealResult, PairingFault>;   // {challengeRequired: false}
    pub async fn challenge(&self, p: PairChallengeParams) -> Result<(), PairingFault>;           // always Close in the slice
    pub async fn confirm(&self, p: PairConfirmParams) -> Result<(), PairingFault>;               // pairConfirm
    pub async fn event(&mut self) -> PairingEvent;                                               // cancel-safe
    pub fn try_event(&mut self) -> Option<PairingEvent>;
    pub async fn close(self);                                     // the connection closed; Drop sends the same command
}
pub struct PendingPairing { pub pairing_id: String, pub participant_id: String, pub name: String, pub component: String,
    pub component_name: String, pub code: String, pub launch: Option<Launch>, pub verified: bool /* false in the slice */,
    pub name_collides: bool /* the name collides now (below): the owner must give a local name to approve */ }
pub struct PairingConflict { pub record_id: String, pub at_ms: i64, pub participant_id: String, pub component: String, pub key_hash: Hash, pub reason: ConflictReason }
pub enum ConflictReason { BoundToOtherKeys, TombstoneOtherKeys, KeyBoundElsewhere }
// Node (00): pairing_begin(req, PairingConn) -> Result<PairingHandle, BusError>;
//   #[cfg(any(feature = "testing", feature = "dev-approval"))] pending_pairings, confirm_pairing, pairing_conflicts
// Pairings (RouterPart, part order 07b Dispatch, 08b Pairings, 09 Wakes, 07c Actions): on_tick, on_conn_closed(ctx, conn, closed_at) and shutdown return
//   TurnResult<()> (00 "Router parts and hooks", round 3 #1): a store write uses `?`, and the router rolls the whole turn back on the
//   first Refusal; finish_turn stays infallible and only applies or drops the stage
#[cfg(feature = "dev-approval")] pub(crate) fn dev_rows(&self) -> Vec<DevRequest>;   // merged at 07a's ext(08b) line in Node::dev_requests
```

`dev_rows` gives, per 00 "Owner wire types": one `DevRequest { id: pairing ID, kind: Pairing, grantee: participant ID, code: Some(code), rows: [one row, shown {kind: "pairing", rowKey: pairing ID, participantId, component, name, nameCollides}, state Open, approvable false] }` per `Revealed` pairing with no owner decision (decided only by `confirm_pairing`; a `dev_decide` naming it is `not-permitted`), and one `DevRequest { id: audit record ID, kind: PairingConflict, rows: [one Informational row, shown {kind: "pairing-conflict", rowKey: audit record ID, participantId, component, reason}] }` per conflict record. 10b's `dev.requests` reads them through `Node::dev_requests` and adds nothing.

**Staging (00 "Router parts and hooks").** `Pairings` changes its registry only through a per-turn stage: new pairings, state moves, owner and component confirmations, decline schedules, removals, and the `PairingEvent`s to send. `finish_turn(true)` applies the stage and then sends the staged events; `finish_turn(false)` drops it. A rolled-back turn leaves no pairing, no state move and no event. Every `PairingCmd` handler returns `TurnResult<T>`, and the hooks return `TurnResult<()>` (00), so a store failure in any of them (an audit append, the commit's inserts) aborts the turn through the same rollback. Session reservations are staged in `ctx.sessions` the same way.

**The state machine.** The registry is actor state (`pairing::Pairings`), keyed by pairing ID and by `ConnId`. Each pairing moves through `AwaitCommit → AwaitReveal → Revealed { owner: Option<OwnerDecision>, component_confirmed: bool }` (`OwnerDecision { approve: bool, local_name: Option<String> }`: the owner's decision, kept with its local name until the commit, which may come later from `pairConfirm`) `→ Committed | Declined { deliver_at } | Withdrawn | Expired`. Every command names the `ConnId` (from the handle) and the `pairingId` (from the message); a pairing ID that is not the active one of that connection, a second `pair` on the connection, or any message out of order is `Close`, and a `Close` fault changes nothing. Commands are handled one at a time in the actor, so the following never race:

- **`pair`** (`pairing_begin`): first check and charge the rolling windows `pairing/pid/<pid or "unknown">` (`pairing_per_process_hour`) and `pairing/all` (`pairing_total_hour`) through 07a's `RollingWindow` on the WindowClock (`ctx.wnow_ms`, 00 "Time"): `check` both, then `record` both. Over either → `rate-limited`, `retryAfterMs` by 00's rule (the latest, over the refusing windows, of `window_free_at(bucket, since, need) + 1 h − now`, `need = sum + weight − limit`), returned with `Refusal::Keep`. Then check identifiers (`check_identifier(ParticipantId, …)`, `component` is `primary` or a `LocalName`, `check_display("name", …, 64)`), and `launch` from a non-primary component, and a primary's `launch` through `bkbus_manifest::validate_launch(participant_id, &launch)` (the same §10.1 rules as registration: an app bundle target names the participant ID, launchd labels, commands and Linux targets well formed), so pairing never stores a target registration would refuse; failures → `invalid-manifest` with `Refusal::Keep`, so the window charge stays. Test `pair_launch_target_validated` (`launch.macos.bundleId: "com.example.other"` for `com.example.app` → `invalid-manifest`, nothing pending). The pairing's deadline is `expires_at = ctx.now − since_tls + pairing_ttl_ms`, on the node's clock: the five-minute limit runs from TLS completion, not from `pair`.
- **`pairCommit`**: store the commitment (32 bytes after base64 decoding, else `Close`); answer a fresh `nonceB`.
- **`pairReveal`**: `commitment(nonceC)` must equal the stored commitment, else `Close` and nothing is recorded. Compute the code from the connection's exporter, both nonces and both SPKIs. Then classify, in this order; the first match **auto-declines** and the pairing never enters the owner queue:
  1. the key was declined by the owner within 30 days (`pairing_declined_since`) → discard;
  2. `component != "primary"` (a join needs a token, M2) → discard;
  3. `bkbus_manifest::is_reserved_name(name)` (03: the shared list, compared by `NameKeys::collides` on the sanitized name; 07a uses the same check; also true for a name the check cannot analyse, a unit past 256 case-form combinations, spec-gaps #73: such a name is refused like a reserved one, never offered the local-name path, because its collisions cannot be computed) → refused name;
  4. the binding check below fails → **binding conflict**: append audit record `pairing-conflict` (participant ID, component, key hash, reason, pairing ID), which `pairing_conflicts` returns.
  Otherwise the pairing becomes `Revealed` and appears in `pending_pairings`; append audit record `pairing-request`. The reply is `{challengeRequired: false}` in every case.
- **Binding check** (used at reveal and again at commit), in this order: (a) the key is active for any component → conflict `KeyBoundElsewhere`, **whether or not** a participant row matches the requested ID; (b) let `p` be the participant whose `lower(id)` equals `lower(participant_id)`; no `p` → free; `p` active (not removed) → conflict `BoundToOtherKeys`; `p` removed less than 30 days ago (§5.4) → free only if this key is one of `p`'s component keys, retired ones included, else conflict `TombstoneOtherKeys`; `p` removed 30 days ago or more → free (the commit deletes the old row).
- **Expiry check** (`expired(now)` = `now ≥ expires_at`), run first in `pairConfirm`, `confirm_pairing` and the commit, and on every `Tick`. A pairing past its limit with a scheduled decline delivers it now (`Declined`); any other uncommitted pairing becomes `Expired`: removed from the queue, `PairingEvent::Expired` sent (the connection task closes). No key is recorded. `pairConfirm` on an expired pairing answers `Close`; `confirm_pairing` answers `not-paired` with `Refusal::Keep`, so the expiry it applied stays. A `Tick` is therefore never needed for a late confirmation to fail.
- **Shown-name collision** (§5.3: a colliding participant is not refused; the owner gives it a local display name). The name a pairing would show is `local_name` if the owner gave one, else the manifest `name`. It collides when `name_key_owners(&name_keys(shown))` names anything other than a tombstoned row of the same `lower(id)` (which the commit replaces), or when another pairing the owner has approved but not yet committed shows a colliding name (`NameKeys::collides`), so two approvals cannot take one name.
- **`confirm_pairing(id, code, approve, local_name: Option<&str>)`** (owner): after the expiry check, the pairing must be `Revealed` with no owner decision yet, else `not-paired` ("no such pending pairing"). The code must match (constant time), else `not-permitted` and nothing changes. `approve = false` → record the owner's decline by key hash (`record_pairing_decline`) and decline. `approve = true` → a given `local_name` must pass `check_display("localName", _, 64)`, be non-empty after `sanitize_display`, and not be `is_reserved_name`; then the shown name must not collide; any failure → `not-permitted` naming the reason ("the name collides with …; give a local name"), nothing changes and the owner may retry. Then record the decision with its `local_name`; if the component has confirmed, run the commit; else wait.
- **`pairConfirm`** (component): after the expiry check, allowed in `Revealed` and in a declined state, where it is answered `{}` and changes nothing, so it looks the same. In `Revealed`, mark `component_confirmed`; if the owner approved, run the commit. Answer `{}`.
- **The commit point** (one actor turn, inside the handler that completed both confirmations): (1) the expiry check; (2) the binding check again; if it fails, write only the `pairing-conflict` audit record and decline; (2b) the shown-name collision again (an automation or a rename approved since may have taken the name): if it collides, clear the owner's decision (`owner: None`, the component's confirmation kept; a later approval brings its own `local_name`), write nothing, and the pairing is back in `pending_pairings` with `name_collides: true` for the owner to give a local name; (3) reserve the session: `admit_in_actor(ctx, participant_id, true, &conn)`; if it fails, write nothing and decline (no audit record; to the component it is the same decline); (4) insert the participant with `approved_name` = the manifest `name`, `local_name`, (or, for a tombstoned ID with the same key, `restore_participant(id, name, local_name)`, which sets the same names and clears `removed_at_ms`, so the name stored is always the name shown; or delete an expired tombstone and insert anew), insert the `primary` component row with the key, store `launch` as an unapproved launch target, append audit record `pairing-approved`; (5) `open_reserved` and stage `PairingEvent::Approved(session)`. The event is sent by `finish_turn(true)`, after the transaction committed; a rolled-back turn sends nothing and leaves the reservation and the pairing as they were before the command. If the handle's receiver is gone when the event is sent, close that session at once (`Effect::CloseConn`); the binding stands.
- **Decline delivery.** Every decline, whatever its cause, sets `deliver_at = min(decided_at + uniform(decline_delay_ms), expires_at)` (`OsRng`) and sends `PairingEvent::Declined` on the first `Tick` at or after `deliver_at`, or from the expiry check of a confirmation handler (gap #53: the delay never outlives the five-minute limit).
- **Close** (`PairingHandle::close` or drop): before the commit → `Withdrawn`, removed from the owner queue at once; later `confirm_pairing` → `not-paired`. After the commit → the record is dropped, the session opened for that connection is closed if the connection task never took it, and the binding stands.

- [ ] **Step 1: Write failing tests** (on a `TestNode`; `conn(n, key, pid)` builds a `PairingConn` with a fixed exporter and `since_tls` 0; `reveal_ok(...)` drives `pair`, `pairCommit`, `pairReveal` and returns the handle and the code computed with `crypto`; `advance(&tn, d)` is `tn.clock().advance(d)` then `tn.tick()`; `advance_no_tick(&tn, d)` only advances the clock; every test that uses it calls 07a's `tn.hold_ticks()` first, so no automatic `Tick` can run between the advance and the next command)

```rust
// crates/bkbus-core/tests/session_limits.rs
#[tokio::test] async fn unknown_key_not_paired() { assert_eq!(node.open_session(spki(&kx), ci(1)).await.unwrap_err().code, ErrorCode::NotPaired); }
#[tokio::test] async fn seventeenth_session_refused() { // §13.7, gap #49; 17 attempts < 60/min
    let ss: Vec<_> = futures::future::join_all((0..16).map(|i| node.open_session(key.clone(), ci(i)))).await;
    assert!(ss.iter().all(|s| s.is_ok()));
    let e = node.open_session(key.clone(), ci(16)).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::RateLimited); assert_eq!(e.data.unwrap()["retryAfterMs"], 1000); }
#[tokio::test] async fn sixty_one_attempts_per_minute_refused() { // §13.7; each session closed before the next (< 16)
    for i in 0..60 { node.open_session(key.clone(), ci(i)).await.unwrap().close().await; }
    let e = node.open_session(key.clone(), ci(60)).await.unwrap_err(); assert_eq!(e.code, ErrorCode::RateLimited);
    assert!(e.data.unwrap()["retryAfterMs"].as_u64().unwrap() <= 1_000);
    tn.clock().advance(1.s()); node.open_session(key.clone(), ci(61)).await.unwrap(); }
#[tokio::test] async fn refused_concurrent_attempt_still_counts() { /* 16 open; 44 refused 17th attempts; the 61st attempt (after closing one) is refused by the bucket */ }
#[tokio::test] async fn rolled_back_open_reserves_nothing() { // 00 staging
    tn.fail_next_commit(); assert_eq!(node.open_session(key.clone(), ci(0)).await.unwrap_err().code, ErrorCode::Overloaded);
    for i in 1..17 { node.open_session(key.clone(), ci(i)).await.unwrap(); } }   // 16 still fit: the rolled-back slot was dropped
// crates/bkbus-core/tests/pairing.rs
#[tokio::test] async fn enqueued_only_after_reveal() { // §5.1 step 5
    let h = node.pairing_begin(req("com.example.app"), conn(1, &ka, 10)).await.unwrap();
    h.commit(commit_params(&h, &nc)).await.unwrap(); assert!(node.pending_pairings().await.is_empty());
    h.reveal(reveal_params(&h, &nc)).await.unwrap(); assert_eq!(node.pending_pairings().await.len(), 1); }
#[tokio::test] async fn commitment_mismatch_closes_and_never_enqueues() {
    /* commit to nonce A, reveal nonce B */ assert!(matches!(r, Err(PairingFault::Close)));
    assert!(node.pending_pairings().await.is_empty()); assert!(audit_kinds(&tn).is_empty()); }
#[tokio::test] async fn wrong_pairing_id_and_order_close() {
    /* commit naming another connection's pairingId → Close; reveal before commit → Close;
       a second pairing_begin on the same ConnId → Err; challenge → Close */ }
#[tokio::test] async fn rolled_back_begin_leaves_nothing() { // 00 staging
    tn.fail_next_commit(); assert_eq!(node.pairing_begin(req("com.example.app"), conn(1, &ka, 10)).await.unwrap_err().code, ErrorCode::Overloaded);
    let h = node.pairing_begin(req("com.example.app"), conn(1, &ka, 10)).await.unwrap();   // same ConnId: not a second pair
    assert_eq!(window_sum(&tn, "pairing/all"), 1); drop(h); }
#[tokio::test] async fn owner_wrong_code_refused_and_state_kept() {
    assert_eq!(node.confirm_pairing(&id, "000000", true, None).await.unwrap_err().code, ErrorCode::NotPermitted);
    assert_eq!(node.pending_pairings().await.len(), 1); }
#[tokio::test] async fn happy_path_commits_and_opens_session() {
    let (mut h, code) = reveal_ok(&node, "com.example.app", &ka).await;
    node.confirm_pairing(h.id(), &code, true, None).await.unwrap(); h.confirm(confirm_params(&h)).await.unwrap();
    let PairingEvent::Approved(s) = h.event().await else { panic!() };
    assert_eq!(s.participant(), "com.example.app"); assert!(node.is_paired(&spki(&ka)).unwrap()); }
#[tokio::test] async fn competing_pairings_first_commit_wins() { // §5.3 uniqueness, re-checked at commit
    let (mut a, ca) = reveal_ok(&node, "com.example.app", &ka).await;
    let (mut b, cb) = reveal_ok(&node, "COM.example.App", &kb).await;             // case-insensitive duplicate
    assert_eq!(node.pending_pairings().await.len(), 2);                             // both unbound at reveal
    node.confirm_pairing(a.id(), &ca, true, None).await.unwrap(); node.confirm_pairing(b.id(), &cb, true, None).await.unwrap();
    a.confirm(confirm_params(&a)).await.unwrap(); b.confirm(confirm_params(&b)).await.unwrap();
    assert!(matches!(a.event().await, PairingEvent::Approved(_)));
    advance(&tn, 60.s()).await; assert!(matches!(b.event().await, PairingEvent::Declined));
    assert!(!node.is_paired(&spki(&kb)).unwrap());
    assert_eq!(node.pairing_conflicts().await[0].reason, ConflictReason::BoundToOtherKeys); }
#[tokio::test] async fn key_bound_elsewhere_with_fresh_participant_id() { // §5.3; the ID has no row
    // at reveal: KA already bound to com.example.a; a pairing of KA as com.example.fresh is auto-declined
    tn.seeded_session("com.example.a", true, &spki(&ka)).await;
    let (mut h, _) = reveal_ok(&node, "com.example.fresh", &ka).await;
    assert!(node.pending_pairings().await.is_empty());
    advance(&tn, 60.s()).await; assert!(matches!(h.try_event(), Some(PairingEvent::Declined)));
    // at commit: KB revealed as com.example.fresh2, then bound to com.example.b, then both confirmations
    let (mut g, code) = reveal_ok(&node, "com.example.fresh2", &kb).await;
    tn.seeded_session("com.example.b", true, &spki(&kb)).await;
    node.confirm_pairing(g.id(), &code, true, None).await.unwrap(); g.confirm(confirm_params(&g)).await.unwrap();
    advance(&tn, 60.s()).await; assert!(matches!(g.try_event(), Some(PairingEvent::Declined)));
    assert!(tn.node().snapshot().participant("com.example.fresh2").is_none());
    assert!(node.pairing_conflicts().await.iter().all(|c| c.reason == ConflictReason::KeyBoundElsewhere)); }
#[tokio::test] async fn failed_reservation_writes_nothing_and_declines() { // 00 "Pairing": reserve before writing
    /* tn.participant(C.1 manifest of com.example.app with KA); 59 more open_session + close on KA (the bucket is now empty);
       Session::unregister (tombstone, KA retired); re-pair KA as com.example.app: queued (same key), both confirmations →
       no Approved; after 60 s Declined; the participant is still removed (removed_at_ms unchanged), no "pairing-approved"
       audit record, no conflict record; advance 1 min, pair again: commits */ }
#[tokio::test] async fn disconnect_before_commit_withdraws() { // §5.1 "lives as long as its connection"
    let (h, code) = reveal_ok(&node, "com.example.app", &ka).await; let id = h.id().to_owned();
    node.confirm_pairing(&id, &code, true, None).await.unwrap();                          // owner approved, component not yet
    h.close().await;
    assert!(node.pending_pairings().await.is_empty());
    assert_eq!(node.confirm_pairing(&id, &code, true, None).await.unwrap_err().code, ErrorCode::NotPaired);
    assert!(!node.is_paired(&spki(&ka)).unwrap()); }
#[tokio::test] async fn disconnect_after_commit_binding_stands() {
    let (h, code) = reveal_ok(&node, "com.example.app", &ka).await;
    node.confirm_pairing(h.id(), &code, true, None).await.unwrap(); h.confirm(confirm_params(&h)).await.unwrap();
    h.close().await;                                                               // Approved never read
    assert!(node.is_paired(&spki(&ka)).unwrap()); assert_eq!(open_sessions_of(&tn, "com.example.app"), 0); }
#[tokio::test] async fn close_racing_confirm_is_all_or_nothing() {
    for i in 0..50 { let (h, code) = reveal_ok(&node, &format!("com.example.a{i}"), &key(i)).await;
        node.confirm_pairing(h.id(), &code, true, None).await.unwrap();
        let p = confirm_params(&h); let (r, ()) = tokio::join!(h.confirm(p), send_conn_closed(&tn, h.conn_id()));  // the command close() sends
        let bound = node.is_paired(&spki(&key(i))).unwrap();
        assert_eq!(bound, component_row_exists(&tn, &key(i)));
        if r.is_err() { assert!(!bound); } } }                                     // a Close never leaves a half-applied binding
#[tokio::test] async fn expiry_after_5_minutes() { // §5.1
    let (mut h, code) = reveal_ok(&node, "com.example.app", &ka).await;
    node.confirm_pairing(h.id(), &code, true, None).await.unwrap();                      // component never confirms
    advance(&tn, 5.min()).await; assert!(matches!(h.event().await, PairingEvent::Expired));
    assert!(node.confirm_pairing(h.id(), &code, true, None).await.is_err()); assert!(!node.is_paired(&spki(&ka)).unwrap()); }
#[tokio::test] async fn component_confirm_at_limit_plus_1ms_without_tick() { // 00 "Pairing": expiry in the handler
    tn.hold_ticks().await; let (mut h, code) = reveal_ok(&node, "com.example.app", &ka).await;
    node.confirm_pairing(h.id(), &code, true, None).await.unwrap();
    advance_no_tick(&tn, 5.min() + 1.ms()).await;
    assert!(matches!(h.confirm(confirm_params(&h)).await, Err(PairingFault::Close)));
    assert!(matches!(h.try_event(), Some(PairingEvent::Expired))); assert!(!node.is_paired(&spki(&ka)).unwrap()); }
#[tokio::test] async fn owner_confirm_at_limit_plus_1ms_without_tick() {
    tn.hold_ticks().await; let (mut h, code) = reveal_ok(&node, "com.example.app", &ka).await; h.confirm(confirm_params(&h)).await.unwrap();
    advance_no_tick(&tn, 5.min() + 1.ms()).await;
    assert_eq!(node.confirm_pairing(h.id(), &code, true, None).await.unwrap_err().code, ErrorCode::NotPaired);
    assert!(matches!(h.try_event(), Some(PairingEvent::Expired))); assert!(!node.is_paired(&spki(&ka)).unwrap()); }
#[tokio::test] async fn limit_runs_from_tls_completion() {
    /* conn with since_tls = 4 min: the pairing expires 1 min after pair (advance 59 s: pending; advance 1 s more: Expired) */ }
#[tokio::test] async fn declines_are_uniform() { // §5.3: decline, conflict, refused name, discarded join, recent decline
    for case in [OwnerDecline, BindingConflict, RefusedName("System"), NonPrimary("cli"), RecentlyDeclinedKey] {
        let run = drive_case(&tn, case).await;                 // all replies, then decided_at
        assert_eq!(run.replies, uniform_replies());            // pairingId, nonceB shape, {challengeRequired:false}, confirm {}
        advance(&tn, 19_999.ms()).await; assert!(run.handle.try_event().is_none());
        advance(&tn, 40_001.ms()).await; assert!(matches!(run.handle.try_event(), Some(PairingEvent::Declined)));
        assert_eq!(run.was_in_owner_queue, case == OwnerDecline); }
    assert_eq!(node.pairing_conflicts().await.len(), 1); }                         // only the binding conflict
#[tokio::test] async fn decline_delay_capped_at_limit() { // gap #53, 08a's amendment
    let (mut h, code) = reveal_ok(&node, "com.example.app", &ka).await;
    advance(&tn, 4.min() + 50.s()).await; node.confirm_pairing(h.id(), &code, false, None).await.unwrap();
    advance(&tn, 9_999.ms()).await; assert!(h.try_event().is_none());
    advance(&tn, 1.ms()).await; assert!(matches!(h.try_event(), Some(PairingEvent::Declined))); }   // at the limit: Declined, not Expired
#[tokio::test] async fn owner_decline_remembered_30_days() { // §5.1
    /* decline key K; at +30 d - 1 ms a new pairing with K is discarded (never queued);
       at +30 d + 1 ms it is queued again */ }
#[tokio::test] async fn binding_tombstone_30_days() { // §5.4
    /* pair com.example.app with KA, register, Session::unregister; within 30 days: KB → conflict TombstoneOtherKeys,
       KA → queued and commits (removed_at cleared); after 30 days: KB → queued and commits */ }
#[tokio::test] async fn pairing_rate_limits() { // §13.7: 5/hour per process, 20/hour total; other limits have headroom
    for i in 0..5 { begin(&node, pid 1, key(i)).await.unwrap(); advance(&tn, 1.min()).await; }   // hits at t0 .. t0+4 min
    let e = begin(&node, pid 1, key(5)).await.unwrap_err(); assert_eq!(e.code, ErrorCode::RateLimited);
    assert_eq!(e.data.unwrap()["retryAfterMs"], json!(55 * 60_000));                   // 00 "Time": t0 + 1 h − now, need 1
    for p in 2..17 { begin(&node, pid p, key(100 + p)).await.unwrap(); }          // total now 20
    assert_eq!(begin(&node, pid 99, key(999)).await.unwrap_err().code, ErrorCode::RateLimited);
    advance(&tn, 61.min()).await; begin(&node, pid 99, key(999)).await.unwrap(); } // rolling window
#[tokio::test] async fn pairing_windows_ignore_wall_jumps() { // 00 "Time", WindowClock
    /* 5 hits for pid 1; tn.clock().jump_wall(+2 h): the 6th is still refused; advance 61 min (monotonic): admitted */ }
#[tokio::test] async fn invalid_params_keep_the_window_charge() { // Refusal::Keep
    /* five pair calls for pid 1 with a bad participant ID: each invalid-manifest; the sixth (valid) is rate-limited */ }
#[tokio::test] async fn pair_param_errors() { // §5.3, §10.1
    /* bad participant ID → invalid-manifest; launch with component "cli" → invalid-manifest; name of 65 chars → invalid-manifest */ }
// crates/bkbus-core/tests/pairing_dev_rows.rs (features testing, dev-approval)
#[tokio::test] async fn pairing_rows_in_dev_requests() { // 00 "Owner wire types"
    /* one revealed pairing and one binding conflict: Node::dev_requests holds a Pairing request (code, one row with the
       pairing ShownHashes, approvable false) and a PairingConflict request (one Informational row), each exactly once;
       after confirm_pairing(approve) the Pairing request is gone */ }
```

The rate-limit tests close each pairing before the next (`close()`), so the 8-connection cap (an API limit) and the queue do not interfere. `failed_reservation_writes_nothing_and_declines` uses `tn.participant` (07a's seeded binding) for the first binding, then pairs through the machine.

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features testing --test session_limits --test pairing && cargo test -p bkbus-core --features testing,dev-approval --test pairing_dev_rows`. Expected: FAIL.
- [ ] **Step 3: Implement** the `Limits` fields and the checks inside `admit_in_actor` (07a's `open_in_actor` and `open_reserved` stay as they are), then `machine.rs`, the `PairingCmd` variants (`Begin`, `Commit`, `Reveal`, `Challenge`, `ComponentConfirm`, `OwnerConfirm`, `ConnClosed`, `Pending`, `Conflicts`), their handling on `Tick` (decline delivery, expiry), the stage and `finish_turn`, `dev_rows`, and the `Node` methods. The handle's `Drop` sends `ConnClosed` with `try_send` on the actor channel, falling back to a spawned send.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08b: session admission and the pairing state machine with a single commit point`.

### Task 8: Pairing over the wire

**Files:**
- Modify: `crates/bkbus-api/src/pairing_slot.rs` (08a's opaque slot: this task replaces its body; `conn.rs` is unchanged), `crates/bkbus-api/src/testing.rs` (`pair_until_code`, `pair_confirm`)
- Create: `crates/bkbus-api/tests/common/mod.rs` (`client_paired(&tn, id) -> TestClient`, which runs the real pairing, confirms with `Node::confirm_pairing`, waits for `paired: true` and returns the connection that paired, now a session)
- Test: `crates/bkbus-api/tests/pairing.rs`

**Interfaces:**
- Consumes: Task 7's `PairingHandle`, `PairingConn`, `Node::pairing_begin`, `Node::confirm_pairing`, `Node::pending_pairings`; Task 6's `crypto`; 08a's `PairingSlot`, `SlotReply`, `SlotEvent` contract.
- Produces: `PairingSlot` holding `Option<PairingHandle>` plus the `ConnInfo`, exporter and `tls_done` it was created with; `TestClient::pair_until_code(&mut self, req: Value) -> (String /* pairingId */, String /* code */)` (sends `pair`, `pairCommit`, `pairReveal`, computes the code from its own exporter), `TestClient::pair_confirm(&mut self)`.

The slot, driven by 08a's connection task in `Unpaired`:
- The 16 KiB limit for an unpaired key is 08a's complete-message check in the connection loop, before dispatch; the slot receives decoded parameters and does not check sizes.
- `pair` with no handle: `node.pairing_begin(params.into(), PairingConn { conn, exporter, since_tls: tls_done.elapsed() })`. `Ok(h)` → `Reply({pairingId})`. `Err(e)` → `Error(e)` (reply, close).
- `pairCommit`, `pairReveal`, `pairChallenge`, `pairConfirm`: forward to the handle. `Ok` → `Reply`; `Err(Close)` → `Close`; `Err(Error(e))` → `Error(e)`. A pairing method before `pair` → `Close`. `revealed()` is true once `pairReveal` succeeded.
- `event()`: `PairingEvent::Approved(session)` → `SlotEvent::Approved { session, paired: {pairingId, approved: true} }`; `Declined` → `SlotEvent::Declined { paired: {pairingId, approved: false} }`; `Expired` → `SlotEvent::Closed`.
- `close()`: `handle.close()` (08a's task calls it before releasing the unpaired permit).

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test] async fn happy_path_then_session() { // §5.1
    let mut c = client_unpaired().await; c.hello().await;
    let (id, code) = c.pair_until_code(pair_req("com.example.app", "primary")).await;
    assert_eq!(node.pending_pairings().await[0].code, code);                       // both sides computed the same code
    node.confirm_pairing(&id, &code, true, None).await.unwrap();
    assert_eq!(c.call("pairConfirm", json!({"pairingId": id})).await.unwrap(), json!({}));
    assert_eq!(c.next_notification(1.s()).await.unwrap(), ("paired".into(), json!({"pairingId": id, "approved": true})));
    let mut c2 = TestClient::connect(&sock, &c.key_pkcs8, Some(c.bus_spki.clone())).await.unwrap();   // a reconnect is paired
    assert_eq!(c2.hello().await["paired"], true); }   // a call on the same connection needs Task 9's routing: grants_roundtrip
#[tokio::test] async fn confirm_before_owner_waits_then_approves() { /* pairConfirm first, then the owner; paired arrives */ }
#[tokio::test] async fn wrong_reveal_closes_and_never_enqueues() { /* commit to A, reveal B */ assert!(c.is_closed().await);
    assert!(node.pending_pairings().await.is_empty()); }
#[tokio::test] async fn out_of_order_and_wrong_id_close() {
    /* pairCommit before pair; pairChallenge after reveal; pairCommit naming a made-up pairingId: each closes */ }
#[tokio::test] async fn unpaired_non_pairing_method_not_paired() {
    let mut c = client_unpaired().await; c.hello().await;
    assert_eq!(c.call("publish", json!({"topic":"a.b/c","schemaVersion":1,"payload":{}})).await.unwrap_err()["code"], -32002);
    assert!(c.is_closed().await); }
#[tokio::test] async fn unpaired_message_over_16_kib_closes() { /* pair with a 17 KiB componentName */ }
#[tokio::test] async fn reveal_timeout() { /* reveal_timeout 200 ms; hello + pair, then silence: closed; pending empty */ }
#[tokio::test] async fn disconnect_withdraws_request() {
    let (id, code) = c.pair_until_code(req).await; drop(c); settle().await;
    assert!(node.pending_pairings().await.is_empty());
    assert!(node.confirm_pairing(&id, &code, true, None).await.is_err()); }
#[tokio::test] async fn lost_confirmation_binding_stands() { // §5.1 "Lost confirmation"
    let (id, code) = c.pair_until_code(req).await; node.confirm_pairing(&id, &code, true, None).await.unwrap();
    c.send_call_no_wait("pairConfirm", json!({"pairingId": id})).await;
    wait_until(|| component_row_exists(&tn, &key), 2.s()).await;                // the binding is committed in the store …
    c.close_now().await;                                                          // … before the client drops, never reading paired
    let mut again = TestClient::connect(&sock, &key, Some(bus_spki)).await.unwrap();          // tentative pin
    assert_eq!(again.hello().await["paired"], true); }
#[tokio::test] async fn decline_and_conflict_transcripts_identical() { // §5.3
    let a = transcript_of(owner_declines).await;                  // frames: replies, notification, close code
    let b = transcript_of(binding_conflict_with_existing_key).await;
    assert_eq!(normalize(a), normalize(b));                       // pairingId and nonceB replaced by placeholders
    assert_eq!(a.last_notification, json!({"pairingId": "<id>", "approved": false}));
    assert_eq!(node.pairing_conflicts().await.len(), 1); }
#[tokio::test] async fn declined_key_not_reoffered() { /* owner declines; same key pairs again: never in pending; paired false after the delay */ }
#[tokio::test] async fn expiry_closes_connection() { /* advance the test clock 5 min and tick: closed (1000), no paired frame, no key recorded */ }
#[tokio::test] async fn decline_at_limit_is_delivered_then_closed() { // gap #53
    /* owner declines at 4 min 55 s (test clock); advance 5 s and tick: paired {approved: false}, then close 1000 */ }
#[tokio::test] async fn session_slot_released_after_pairing() { /* 8 unpaired, one of them pairs: a 9th unpaired is admitted */ }
#[tokio::test] async fn wire_code_matches_vector_transcript_shape() {
    /* the frames TestClient sent, matched by method, equal transcript.json's "messages" after replacing ids, nonces and commitment */ }
```

Decline timing in wire tests uses the node's test clock: advance 60 s, tick, then read the notification. `since_tls` is real elapsed time (milliseconds in these tests), so the test clock decides expiry.

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing --test pairing`. Expected: FAIL.
- [ ] **Step 3: Implement** `pairing_slot.rs` and the `TestClient` pairing helpers.
- [ ] **Step 4: Run** `cargo test -p bkbus-api --features testing` (08a's `server` tests must still pass with the real slot). Expected: PASS.
- [ ] **Step 5: Commit** `08b: Unix-socket pairing over the wire`.

### Task 9: Paired sessions: identity, method routing, notifications

**Files:**
- Create: `crates/bkbus-api/src/methods.rs`
- Modify: `crates/bkbus-api/src/conn.rs` (`Paired` state: routing and notification forwarding)
- Test: `crates/bkbus-api/tests/session.rs`

**Interfaces:**
- Consumes: `Session` and its methods (00; 07a–c), `ServerNotification { Wake(WakeDeliveryParams), Cancel { id }, GrantsChanged(GrantsResult), Action(ActionDeliveryParams), Close { reason } }`, `KvOp`, `ConnInfo` (00); `Node::open_session` with Task 7's admission. From 07a's `TestNode` (feature `testing`): `participant`, `seed_grant`, `clock`, `tick`; `Node::revoke_grant` (testing). From 07c (feature `testing`): `TestNode::activate_action(notification_id, action_id)`. No test here calls `approve_all`.
- Produces:
  - `pub async fn route(session: &Session, method: &str, params: Value) -> Result<Value, RpcError>`. Params decode into the 03 structs with `bkbus_proto::decode` (00: object positions, then serde; never `serde_json::from_value`); a `DecodeError` is `InvalidParams` (a request's version decodes as `RequestedVersion`, any JSON-profile integer, so `publish` with `schemaVersion: 4294967296` is not a decode error: tests `oversized_version_is_conflict_when_granted` (granted → `schema-version-conflict`) and `oversized_version_is_masked_when_ungranted` (a caller that neither owns the topic nor holds a grant → the masked `not-granted`, `-32010`, §11.5: the grant check comes first), for `publish`; the `wake` cases are 09's, with real `Wakes`), so `"wakeEntries":[["task.update",[1]]]` is -32602. The table:
    - `register`, `unregister`, `setEnabled`, `serve` (`wakeEntries` and `notificationActions`), `publish`, `wake`, `notify`, `ack`, `kv.get`, `kv.set`, `kv.delete`, `kv.list`, `kv.compareAndSet`, `grants` → the `Session` method of the same name. `ack` goes only to `Session::ack`, which tries 09's wake deliveries and then 07c's action deliveries and returns `{}` for an unknown or late ID (B.2).
    - A `BusError` from `Session::kv` with `data.invalidParams == true` (an undecodable `kv.list` cursor, 07b) is mapped to -32602.
    - `hello` again → `InvalidRequest`.
    - `collect`, `pipe` → `policy-forbids` (00 slice simplifications).
    - `issueJoinToken`, `launchChallenge` and the pairing methods → `not-permitted`, message "not available in this build" (gap #25).
    - anything else → `MethodNotFound`.
  - Notification forwarding: `notification_frame(&ServerNotification) -> Option<String>` maps `Wake` → `wake`, `Cancel` → `cancel`, `GrantsChanged` → `grantsChanged`, `Action` → `action`; `Close` closes the WebSocket with 1008 and the reason, then calls `Session::close`.
  - On a `hello` whose `open_session` fails (Task 7's limits), 08a's connection task replies the error and closes; the 17th connection's error carries `retryAfterMs: 1000`.

- [ ] **Step 1: Write failing tests** (clients paired over the wire with `tests/common::client_paired`)

```rust
#[tokio::test] async fn pong_then_rpc_succeeds() { /* 08a's pong_answer_keeps_connection, completed: the client answers a Ping, then `grants` succeeds */ }
#[tokio::test] async fn message_over_8_mib_closes() { // §13.1 (moved here from 08a: it needs a paired client)
    let mut c = client_paired(&tn, "com.example.a").await;
    c.send_raw(Message::Text("x".repeat(8 * 1024 * 1024 + 1).into())).await; assert!(c.is_closed().await); }
#[tokio::test] async fn register_with_other_participant_id_is_identity_mismatch() { // §5.3, 00 "Identity"
    let mut c = client_paired(&tn, "com.example.other").await;
    let e = c.call("register", register_params("conformance/fixtures/participants/tasktray")).await.unwrap_err();
    assert_eq!(e["code"], -32003);
    assert!(tn.node().snapshot().participant("com.bearingkind.tasktray").is_none()); }
#[tokio::test] async fn masked_errors_identical_on_the_wire() { // §11.5
    let topic = registered_publisher(&tn, "tasktray").await;       // first topic of the C.1 fixture; c holds no grant on it
    let mut c = client_paired(&tn, "com.example.other").await;
    let a = c.call("publish", json!({"topic": topic, "schemaVersion": 9, "payload": {}})).await.unwrap_err();          // step 7/8
    let b = c.call("publish", json!({"topic": "com.bearingkind.tasktray/nope", "schemaVersion": 1, "payload": {}})).await.unwrap_err();  // step 4
    assert_eq!(a, b); assert_eq!(a, masked_error_object()); }   // code, message and data, from BusError::masked()
#[tokio::test] async fn profile_failure_rejected_before_authorization() { // Appendix B, 00 "Authorization"
    let mut c = client_paired(&tn, "com.example.other").await;
    let e = c.call_raw(r#"{"jsonrpc":"2.0","id":5,"method":"publish","params":{"topic":"com.x.y/none","schemaVersion":1,"payload":{"a":1,"a":2}}}"#).await;
    assert_eq!(e["error"]["code"], -32020);                         // not masked: decided before step 0
    assert!(e["error"]["message"].as_str().unwrap().contains("JSON profile")); }
#[tokio::test] async fn schema_failure_is_step_9() {
    /* the publisher publishes {"title": 5} on its own topic: -32020 whose message is the validator's, not "JSON profile" */ }
#[tokio::test] async fn grants_roundtrip() { // client_paired pairs on this connection, so the call runs on the connection that paired (§5.1)
    assert!(client_paired(&tn, "com.example.a").await.call("grants", json!({})).await.unwrap()["grants"].is_array()); }
#[tokio::test] async fn collect_refused_in_slice() {
    assert_eq!(c.call("collect", json!({"topic":"a.b/c","schemaVersion":1,"payload":{},"strategy":"all"})).await.unwrap_err()["code"], -32011); }
#[tokio::test] async fn unknown_method() { assert_eq!(c.call("nope", json!({})).await.unwrap_err()["code"], -32601); }
#[tokio::test] async fn bad_params() { assert_eq!(c.call("publish", json!({"topic": 5})).await.unwrap_err()["code"], -32602); }
#[tokio::test] async fn late_ack_is_empty_object() { // B.2
    assert_eq!(c.call("ack", json!({"id":"01UNKNOWN","outcome":"ok"})).await.unwrap(), json!({})); }
#[tokio::test] async fn action_goes_to_serving_connection_and_ack_is_connection_bound() { // B.2, B.3, 00 "Action delivery"
    let (mut a, mut b) = two_connections_of(&tn, notifier_manifest()).await;     // same key; notify grant via tn.seed_grant
    a.call("serve", json!({"notificationActions": true})).await.unwrap();
    let nid = a.call("notify", notification_with_action("ok")).await.unwrap()["notificationId"].clone();
    tn.activate_action(nid.as_str().unwrap(), "ok").await.unwrap();
    let (m, p) = a.next_notification(1.s()).await.unwrap(); assert_eq!(m, "action");
    assert!(b.next_notification(200.ms()).await.is_none());                       // b does not serve actions
    assert_eq!(b.call("ack", json!({"id": p["actionDeliveryId"], "outcome": "ok"})).await.unwrap(), json!({}));   // ignored
    tn.clock().advance(5_100.ms()); tn.tick().await;
    let (m2, p2) = a.next_notification(1.s()).await.unwrap();                    // re-offered: b's ack did not count
    assert_eq!(m2, "action"); assert_ne!(p2["actionDeliveryId"], p["actionDeliveryId"]);
    assert_eq!(a.call("ack", json!({"id": p2["actionDeliveryId"], "outcome": "ok"})).await.unwrap(), json!({}));
    tn.clock().advance(10.s()); tn.tick().await; assert!(a.next_notification(200.ms()).await.is_none()); }
#[test] fn notification_frames() { // B.3
    /* each ServerNotification variant, built directly (WakeDeliveryParams with all B.3 fields, ActionDeliveryParams,
       Cancel, GrantsChanged), maps to the method name and params of B.3; Close maps to None.
       stub: the real wake over the wire is 09's acceptance */ }
#[tokio::test] async fn grants_changed_is_forwarded() {
    /* register a manifest with a request; tn.seed_grant(grantee, request) → grant ID; node.revoke_grant(id):
       the client receives grantsChanged (00 "Identity and consent lifecycle": post-commit notification) */ }
#[tokio::test] async fn retired_key_closes_connection() { /* Session::unregister from another connection of the key: this one closes with 1008 */ }
#[tokio::test] async fn seventeenth_connection_closed_after_hello_error() { // §13.7 over the wire, gap #49
    let _cs = connect_n_paired(&key, 16).await; let mut c = connect_paired(&key).await;
    let e = c.call("hello", json!({"versions":[1]})).await.unwrap_err();
    assert_eq!(e["code"], -32030); assert_eq!(e["data"]["retryAfterMs"], 1000); assert!(c.is_closed().await); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing --test session`. Expected: FAIL.
- [ ] **Step 3: Implement** `route` and notification forwarding.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08b: session identity, method routing, notifications`.

### Task 10: `Node::shutdown` and `bkbusd`

**Files:**
- Create: `crates/bkbusd/Cargo.toml`, `crates/bkbusd/src/main.rs`
- Modify: `crates/bkbus-core/src/node.rs` (`Node::shutdown`), `crates/bkbus-core/src/lib.rs` (`pub const DEV_APPROVAL: bool = cfg!(feature = "dev-approval");` if 07a has not added it)
- Test: `crates/bkbus-core/tests/shutdown.rs`, `crates/bkbusd/tests/daemon.rs`

**Interfaces:**
- Consumes: `Node::start`, `ApiServer::start`, `bind_unix`, `api_socket_path`, `SocketPath::explicit`, `data_dir` (08a); 07b's shutdown hook (undelivered counts per listener to the trace log, §8.2); the signed worker `target/worker/bkbus-worker` (06's `cargo xtask sign`).
- Produces:
  - `Node::shutdown(&self) -> Result<()>`: an actor command that stops accepting new commands (later ones fail with an internal "shutting down" error), withdraws every pairing, closes every session, calls 07b's hook, and calls `backend.forget` for every grantee in `stats()`. The handler marks the place where 09 adds `Wakes::shutdown` (`// hook: 09 Wakes::shutdown`). No correctness depends on `shutdown` running (00 "Wake keys").
  - `bkbusd [--home <dir>] [--data-dir <dir>] [--api-socket <path>] [--worker-exe <path>] [--time-zone <IANA>]` (00 "Processes"; 10b adds `--owner-socket`). Defaults: `$HOME`, `data_dir(home)`, `api_socket_path(home, geteuid())` (an explicit `--api-socket` is `SocketPath::explicit`), the `bkbus-worker` next to the `bkbusd` executable, the system zone from `iana-time-zone`.
  - In `main.rs`: `const _: () = assert!(!bkbus_core::DEV_APPROVAL, "dev-approval in a production daemon");`. 10b extends it with `bkbus_owner::DEV_APPROVAL` (00). `bkbusd` depends on no crate with `testing` or `dev-approval` enabled, and its dev-dependencies enable only `bkbus-api/testing` (which does not enable any `bkbus-core` feature). Its tests run in their own `cargo test -p bkbusd` invocation, never together with a `bkbus-core` feature.

- [ ] **Step 1: Write failing tests**

```rust
// crates/bkbus-core/tests/shutdown.rs
#[tokio::test] async fn shutdown_records_undelivered_and_refuses_work() { // §8.2
    /* FakeBackend holds the first invocation; publish 3 more events to the listener; node.shutdown():
       trace log has the listener's undelivered count 3; a later session call fails; a pairing handle gets Expired */ }
// crates/bkbusd/tests/daemon.rs
// signed_worker(): <workspace>/target/worker/bkbus-worker; panics with "run cargo xtask jsrt && cargo xtask fixtures && cargo xtask sign" if missing.
// Every daemon is started with --worker-exe signed_worker(): Node::start may spawn a worker (the pool learns the engine
// build from one), and production runs only the signed worker.
#[test] fn daemon_creates_dirs_and_socket_then_stops_on_sigterm() {
    let home = tempfile::Builder::new().prefix("bk").tempdir_in("/tmp").unwrap();   // short: tier 1
    std::fs::create_dir_all(home.path().join("Library/Application Support")).unwrap();   // as on macOS (an ancestor: checked, not created)
    let mut d = Command::new(env!("CARGO_BIN_EXE_bkbusd")).arg("--home").arg(home.path())
        .arg("--worker-exe").arg(signed_worker()).spawn().unwrap();
    let sock = home.path().join("Library/Application Support/bearingkind-bus-api/api.sock");
    wait_for(|| sock.exists(), 5.s());
    assert_eq!(mode(&sock) & 0o777, 0o600); assert_eq!(mode(sock.parent().unwrap()) & 0o777, 0o700);
    assert_eq!(mode(&home.path().join("Library/Application Support/bearingkind-bus")) & 0o777, 0o700);
    kill(d.id(), SIGTERM); assert!(d.wait().unwrap().success()); assert!(!sock.exists()); }
#[test] fn second_daemon_refuses_live_socket() {
    /* start one daemon; a second with the same --home exits non-zero with "already running"; the first still answers hello */ }
#[test] fn unsafe_socket_dir_refused() {
    /* bearingkind-bus-api pre-created 0755: bkbusd exits non-zero naming the directory, and creates no socket */ }
#[tokio::test] async fn pairing_against_running_daemon_stays_pending() {
    /* TestClient: hello paired false; pair_until_code succeeds; the production daemon has no way to confirm it,
       so after pairConfirm no paired notification arrives within 1 s. 10b runs the full check on bkbusd-fixture. */ }
```

- [ ] **Step 2: Run** `cargo xtask jsrt && cargo xtask fixtures && cargo xtask sign`, then `cargo test -p bkbus-core --features testing --test shutdown` and, separately, `cargo test -p bkbusd`. Expected: FAIL.
- [ ] **Step 3: Implement** `Node::shutdown`, then `main` with `clap`: create the data dir with `0700`, start the node, start `ApiServer` (its `bind_unix` refuses an unsafe directory with an error naming it → exit 1; it returns `AddrInUse` for a live endpoint → exit 1 with "already running"), wait for SIGTERM or SIGINT (`tokio::signal::unix`), call `ApiServer::shutdown`, then `Node::shutdown`, then remove the socket. Exit 0.
- [ ] **Step 4: Run.** Expected: PASS. Also check the compile-time assertion: `cargo build -p bkbusd --features bkbus-core/dev-approval` must fail with "dev-approval in a production daemon".
- [ ] **Step 5: Commit** `08b: Node::shutdown and the bkbusd daemon`.

---


## Section acceptance

Runs only code that exists at the end of 08b. Only `pairing_dev_rows` is built with `dev-approval`, and in its own `bkbus-core` invocation; `bkbusd` is built and tested on its own feature graph.

```bash
cargo xtask jsrt && cargo xtask fixtures && cargo xtask sign            # the signed worker the daemon tests run
cargo test -p bkbus-core --features testing --test pairing_crypto --test pairing --test session_limits --test shutdown
cargo test -p bkbus-core --features testing,dev-approval --test pairing_dev_rows
cargo test -p bkbus-api --features testing
cargo test -p bkbusd
cargo clippy -p bkbus-api --all-targets --features testing -- -D warnings
cargo clippy -p bkbusd --all-targets -- -D warnings
! cargo build -p bkbusd --features bkbus-core/dev-approval 2>/dev/null   # the production daemon refuses the feature
python3 -I conformance/vectors/pairing/gen.py --check                   # transcript.json matches the generator
```

The pairing round trip with owner confirmation is covered by `bkbus-api`'s `tests/pairing.rs` (`happy_path_then_session`, using `Node::confirm_pairing` under `testing`). The same check against a running daemon needs an owner confirmation path, which only `bkbusd-fixture` has: 10b runs it.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-08b.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/08b-pairing-sessions.md (read it, and the "Pairing",
"Authorization" and "Identity and consent lifecycle" contracts in 00-architecture.md) against docs/spec.md §5.1,
§5.3, §5.4, §11.5, §13.1, §13.3, §13.7 and Appendix B. Work read-only. Look for: pairing messages accepted out of
order or for another connection's pairingId; races between disconnect, expiry, owner decision and pairConfirm
around the commit point; a commit that writes before reserving its session, skips the key check for a new
participant ID, or confirms past the five-minute limit (measured from TLS completion) when no Tick ran; pairing
state or session reservations that survive a rolled-back turn; pairing windows not on the WindowClock; a decline
delivered after the five-minute limit; anything that lets a component tell a binding conflict, refused name, discarded join or
recent decline from an owner decline (replies, notification, timing, close code); peer credentials checked after
TLS or not at all; stale-socket handling that could unlink a live endpoint; TLS pinning or exporter mistakes;
error objects that leak more than BusError::masked(); JSON-profile failures that reach authorization; sessions
whose participant could come from params; connection-limit bypasses; dev-approval reachable from bkbusd.
Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Run it in the background. Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/08b-sol.md`, then commit `08b: address Sol review`.


## Handoff

Update `handoff.md` in the unit's last commit:
- the commit range;
- `session::admit_in_actor` (the one session admission path, shared by `open_session` and the pairing commit) and the `Limits` fields this unit added;
- `Pairings::dev_rows`, merged into `Node::dev_requests` at 07a's `ext(08b)` line: 10b reads pairing rows from there;
- `bkbus-api` feature `testing`: `TestClient` (`connect`, `hello`, `pair_until_code`, `pair_confirm`, `call`, `next_notification`, `send_raw`, `is_closed`, `close_code`) and `tests/common::client_paired`, for 09, 10b and 11;
- `bkbus_api::peer::{Admission, bind_unix, CredSource, OsCreds}` and `testing::FixedCreds` are the peer admission path 10b reuses for the owner socket (10b adds the executable lookup for `PeerInfo.exe`);
- `conformance/vectors/pairing/transcript.json` and its format, for 11;
- 09 adds `Wakes::shutdown` at the marked hook in `Node::shutdown`, and runs the real wake over the wire (08 tests only the `wake` frame mapping);
- 10b adds `--owner-socket`, extends the `DEV_APPROVAL` assertion with `bkbus_owner`, and runs pairing confirmation against `bkbusd-fixture`;
- any change made to 00's signatures in this unit.

