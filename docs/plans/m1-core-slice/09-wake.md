# 09. Wake delivery

> **For agentic workers:** implement task by task. Read `handoff.md`, `00-architecture.md` (contracts "Authorization", "Contracts and versions", "Trace contexts and tokens", "Wake keys and the wake journal" and "Actor work boundary"; "Command outcomes", "Router parts and hooks", "Trace codec", "Wakes" and the "Time" convention), 07a's Interfaces (`RouterCtx`, `Effect`, `RouterPart`, `router/wake_port.rs`, extension points, `WindowClock`, `RollingWindow`, `RefuseExt`, `TestNode`), 07b's `TraceState`, `Op`, `Authorized`, `Denial`, `Resolved`, `log_token_use` and `set_outcome`, 07c's `resolve_token` and `issue_token`, and this file. Steps use checkboxes (`- [ ]`).

**Goal:** wakes from participants (API `wake`) and from hosted code (`act::wake`) are accepted after `ctx.authorize`, de-duplicated, rate-limited, bound to the entry contract, delivered to a serving connection and acknowledged. They are held while the primary component is connected but not serving, and fail cleanly otherwise. Every accepted wake, keyed or keyless, has a journal row, so its delivery state and final outcome survive a crash and a key replacement.

**Crates:** `bkbus-core` (module `wake/`, plus the marked `// ext(09)` points of 07a and the `// hook: 09 Wakes::shutdown` line of 08b), tests in `bkbus-core/tests/` and `bkbus-api/tests/`. This unit adds no table and no store method (04 owns `wake_keys`, `wake_journal` and `window_events`). It adds the workspace dependencies `sha2` and `hex` to `bkbus-core` if they are not there yet (for the delivered default key).

**Spec:** §10.1, §10.2, §11.5, §11.6, §12.2, §13.7, Appendix B.2 (`wake`, `serve`, `ack`) and B.3 (`wake`, `cancel`). Amendment: one, for gaps #19, #55 and #58, written in Task 0 with the next free number and Sol-reviewed with the unit.

**Prerequisites:** 07c and 08b merged. Note the unit's base commit with `git rev-parse HEAD`, for the review diff.

## Global constraints (from the spec, verbatim values)

- Payload ≤ 64 KiB. `idempotencyKey` ≤ 128 characters. `maxPerHour` ≤ 3 600 (checked at registration, 03) (§10.1, §10.2).
- Idempotency window 24 hours, scoped to (waker, `<participant>/<entry>`). Same key and payload (equal by RFC 8785) returns the original `wakeId`. Same key with a different payload is refused with `invalid-payload`. A **default key** (hosted caller, no explicit key) with a different payload is a new wake (§10.2).
- A key is released by an `ack` with `outcome: "error"`, by a failure for a changed contract, or by a wake never delivered to any connection (including held when the bus stopped, and a hold that expired). A wake delivered but not acknowledged keeps its key (§10.2).
- Default key for hosted callers: (causing event ID, or the action execution ID for a notification-action handler) + listener ID + ordinal of the call among the invocation's `wake` calls (§10.2).
- Delivery: a serving connection gets the wake; with several, the primary component if connected, otherwise the earliest connection. Each attempt has its own `wakeDeliveryId` bound to that connection. `ack` within 5 s (`timeoutMs: 5000`). If the connection closes before `ack`, the wake is offered to the next serving connection within the 60 s hold, then fails. Primary connected but not serving: hold up to 60 s for `serve`. Up to 32 held wakes per participant; beyond that, `overloaded`. No launch target (slice: everyone, 00): `not-running` unless a serving connection exists (§10.2).
- An accepted wake is bound to the entry version and contract hash active at acceptance. It is delivered only to a connection serving that version, and the grant and contract are re-checked just before delivery. If either changed, the wake fails and is recorded (§10.2).
- Rate (§13.7): the entry's `maxPerHour` in total, and each waker's share per hour as recorded on its grant (`wakeLimitPerHour`, computed by 07a at approval). The participant's own wakes count only against the total. Rolling 60-minute windows. Excess is `rate-limited` with `error.data.retryAfterMs`. Windows and idempotency keys persist across restarts. Held wakes don't.
- `ack` is accepted only from the connection the wake was sent to, for that exact pending attempt, and only before its 5 s deadline. A late `ack` for a cancelled, expired or already acknowledged ID returns `{}` and does nothing. The waker's `wakeId` is never accepted as an acknowledgement (B.2, §10.2).
- Wake notification (B.3): `wake({ wakeDeliveryId, wakeId, entry, entryVersion, payload, source: { participant, verified }, timeoutMs, traceToken, idempotencyKey? })`. For automations, `source.participant` is `owner/<id>` and `verified` is `true` (§5.2). In the slice every participant is unverified (00).
- §11.5 step 10: for a wake, idempotency comes first, so a repeated wake neither counts against `maxPerHour` nor is accepted after its grant was revoked (steps 1–9 still run before it).
- §12.3: the repetition limit applies where a listener is about to be invoked (07b's invocation start), never at wake acceptance. A wake is checked only against the hop limit.

## Review focus

1. **State follows `wake_id`, not the key row.** A default-key wake W1 is replaced by W2 (same key, new payload). W1's later delivery, `ack` and final are still recorded in W1's journal row and reach `on_wake_final`; W1's `ack` error must not free W2's key row. Tests in Tasks 1, 4, 5 and 6.
2. **Crash after the `Delivered` commit.** A disk-backed restart that bypasses `shutdown` keeps the key of a delivered (or interrupted-send) wake, releases held ones, and finals every outstanding wake once with `LostInRestart`, keyless and replaced wakes included. Tests in Task 6.
3. **A burst followed by evenly spaced wakes in the same hour** (§13.7 conformance). The rolling window refuses exactly the wakes that would make any 60-minute span exceed the limit, `retryAfterMs` is when enough hits have left the window, and a wall-clock jump in either direction neither re-admits nor holds back a wake (07a's `WindowClock`). Tests in Tasks 1 and 3.
4. **The re-offer window** (gap #19): measured from acceptance for the immediate, initially held and disconnected cases. Tests in Task 5.
5. **Error masking through the wake path.** An ungranted caller with an invalid payload, an unknown entry or an older version gets the masked `not-granted` (no message detail, no data); step 0 errors come before it. Tests in Task 2.
6. **`ack` binding and deadline.** An `ack` carrying the `wakeId` instead of the `wakeDeliveryId`, or from another connection, returns `{}` and the delivery stays pending until its 5 s timeout; an `ack` after the deadline, before any `tick`, is a no-op, and the tick finals the timeout. Tests in Task 4.
7. **Finality order and one trace node.** A contract change finals a held or re-offer-pending wake `ContractChanged` before the grant suspension it causes; a close after the 5 s ack deadline finals `AckTimeout` and never re-offers; every final updates the wake's original trace node and never appends a second one; a store error inside any hook rolls the whole turn back. Tests in Tasks 4–6.

---

## Interfaces

### Consumed (00, 04, 07a–07c, 08b)

- **07a `router/wake_port.rs`** (00 "Wakes"): `WakeRequest`, `KeySpec`, `WakeAccepted { wake_id, repeated, delivered_now, trace_warning }`, `WakeStarted`, `WakeFinal` (incl. `NotRunning`), `TraceParent` (`Root | Stale { origin, presenter } | Token { origin, presenter } | Node { node_id, ctx, names }`), `TokenOrigin`, the trait `WakePort` (`accept`), and `StubWakes`, which 09 replaces in `Node::start`.
- **07a command outcomes** (00 "Command outcomes"): `TurnResult<T> = Result<T, Refusal>`, `Refusal::{Keep, Discard}`, `RefuseExt` (`.keep()?`, `.discard()?`), `From<StoreError> for Refusal` (`Discard`, `overloaded`).
- **07a `RouterPart`:** 09's `Wakes` implements `on_serve` (validation only), `on_served` (delivery), `on_ack`, `on_conn_closed` (`(ctx, conn, closed_at: Instant)`: 07a passes the monotonic time the close first reached the actor, the same on every retry, round 6), `on_tick`, `on_paused`, `on_grantee_blocked`, `on_target_inactive`, `on_grants_changed`, `on_contract_change`, `reconcile_at_start`, `shutdown` and `finish_turn(committed)`. Every one of them except `finish_turn` returns `TurnResult<()>`, and `on_ack` returns `TurnResult<bool>` (00 "Router parts and hooks", round 3 #1). 09 propagates every store error with `?` (`From<StoreError>` gives `Discard`), so a failure between two writes of one hook rolls the whole turn back; no hook swallows an error. **Hooks never keep** (00 "Command outcomes", round 4 #1): any `Refusal` a hook returns, or one from the `wake_finals` drain, rolls the turn back whatever its variant, so no 09 hook returns `Keep`. The router checks poison before every commit. The one part order is Dispatch, Pairings, Wakes, Actions; `on_ack` tries Wakes first and stops at the first `Ok(true)`. When a registration changes an entry's contract, 07a calls `on_contract_change` **before** the `on_grants_changed(Suspended("entry-contract"))` calls it causes (round 3 #10).
- **07a `RouterCtx`:** `tx`, `clock`, `now` (monotonic, once per turn), `now_ms` (wall), `wnow_ms` (the `WindowClock` reading, gap #18), `limits`, `state` (the snapshot: `paused`, `participant`, `entry`, `grants_of`), `sessions` (lookups: `conns_of(participant)` in connection order, `info(conn)` with the component's `primary` flag, `serves_entry(conn, entry, version)`; inside a `serve` turn they already show the connection's new served set; a connection whose close has reached the actor is dead: `conns_of`, `serves_entry` and `serves_actions` skip it even while its close turn is retried, while `info(conn)` still returns its record and `is_dead(conn)` is true, round 6), `effects` (`Effect::Send { conn, n }` runs only after commit, and is cleared on rollback), `on_wake_final`. 07b adds `ctx.trace` and `ctx.authorize`.
- **07a `RollingWindow`** (00 "Time"): `check(tx, bucket, limit, weight, wnow) -> Result<(), i64 /* retryAfterMs */>` and `record(tx, bucket, weight, wnow)`. 09 computes no retry time of its own.
- **07b:** `ctx.authorize(&Grantee, Op::Wake { participant, entry, entry_version, payload }) -> Result<Authorized, Denial>` (§11.5 steps 1–9 at the turn's `now_ms`, masking, the denial trace node; `Authorized { implicit, grant: Option<GrantView>, version }`; `Denial { step, real, public }`, where `public` is already masked where §11.5 says so and `real` is the unmasked error, 00 "Authorization"); `ctx.last_denial() -> Option<&Denial>`, 07b's per-turn denial slot (the latest refusing `authorize` of the turn), which the `Wake` arm reads; `ctx.trace.derive_child(effects, &TraceParent, Option<&ChainEntry>)` (hop limit), `log_node(tx, TraceRecord, now_ms)` (writes a node once), and `set_outcome(tx, node_id, outcome)`, the path to 04's `trace_set_outcome`, which updates an existing node's outcome in place (00 "Trace codec", round 3 #11). `log_node`, `set_outcome` and `log_token_use` return `Result<(), StoreError>`, and 09 calls each with `?` (round 4 #1). An `authorize` denial node that fails to write poisons the turn (00 "Command outcomes"); 09 does nothing for it. 07b's `HostCall` arm builds the hosted `WakeRequest`, calls `wakes.accept`, and calls `on_wake_started(&WakeStarted { invocation_id, execution, req, acc })` only for a new wake (`Ok(acc)` with `!acc.repeated`, round 3 #8).
- **07b and 07c** (00 "Trace codec"): 07c's `ctx.trace.resolve_token(token: Option<&str>, presenter, now_ms) -> Resolved { parent, warning, state, presenter }` (pure) and `ctx.trace.issue_token(origin_node_id, ctx, TokenKind::Wake, now_ms)` (24 h); 07b's `ctx.trace.log_token_use(tx, &Resolved, "wake", TokenUseResult, now_ms) -> Result<(), StoreError>`, which with `Node(wake_id)` also writes the wake node's `token`, `presentedBy` and `staleParent`. 07c's `on_wake_started` inserts the action-wake intent with `delivered = acc.delivered_now` (it never sees a repeat); its `on_wake_final` closes action executions.
- **04 (`bkbus-store`, 00 "bkbus-store" and contract "Wake keys and the wake journal"):** the types `WakeScope`, `KeyName` (`Explicit(String) | Default { cause_id, listener_id, ordinal }`), `JournalState` (`Accepted | Held | Delivered | Final(kind)`), `JournalRow`, and the methods `put_wake_key(scope, key, wake_id, payload_hash, now_ms)`, `wake_key(scope, key, now_ms)` (the live row or `None`: released rows and rows with `now_ms ≥ accepted_at_ms + 24 h` are absent), `release_wake_key(scope, key, wake_id) -> bool` (no change unless the row names `wake_id`), `prune_wake_keys(before_ms)` (deletes `accepted_at_ms ≤ before_ms`), `journal_accept(wake_id, scope_key, state, now_ms)`, `journal_set(wake_id, state) -> bool`, `journal_final(wake_id, kind, ever_delivered) -> bool`, `reconcile_wakes_at_start() -> Vec<JournalRow>`, `prune_journal(before_ms)`, `mark_action_wake_delivered(wake_id) -> bool`, `trace_set_outcome(node_id, outcome)` (through 07b's `set_outcome`), `window_sum` (test helpers only), and the read accessors `journal_row(wake_id)` and `action_execution(execution_id) -> Option<(ActionExecutionRow, Vec<ActionWakeRow>)>` the tests use.
- **00:** `Grantee`, `ConnId`, `TraceContext`, `ChainEntry`, `TraceWarning`, `TokenState`, `TraceNodeInfo` (field `id`), `StaleParent`, `ServerNotification::{Wake(WakeDeliveryParams), Cancel { id }}`, `WakeParams`, `WakeResult`, `ServeParams`, `AckParams`, `BusError::masked()`, `TestClient` (08a, 08b).
- **Test harness (07a, 07c, 00):** `TestNode::{new, on_disk(dir) (restart = crash), restart, restart_graceful, participant, seeded_session, automation, approve_all, hosted_wake, fail_next_commit, tick, hold_ticks (returns once the actor has acknowledged the hold; no automatic `Tick` runs after it, round 4 #11), store, clock, fake, wakes_stub, recording_part (with `calls()` and `wake_finals()`), activate_action}`, `TestClock::{advance, jump_wall}`, `TestParticipant::{session, open_session, reregister}`, `Node::{revoke_grant, set_grant_expiry, suspend_participant, pause, dev_requests, dev_decide}`. Every acceptance command enables `testing,dev-approval`, so `approve_all` and the `dev_*` calls are available.

**Window clock (gap #18).** 09 uses `ctx.wnow_ms` for every rolling window, for key and journal timestamps and for the 24 h key expiry. 07a's `WindowClock` never runs backwards and ignores wall-clock jumps while the process runs; the only accepted gap is a forward wall jump while the bus is stopped, which counts as elapsed time.

### Wiring at extension points (09 edits only these lines of other units' files)

| Place | Change |
|---|---|
| `Node::start` (07a, `ext(09)`) | `wakes: Box<dyn WakePort>` becomes the real `Wakes` instead of `StubWakes` |
| `crates/bkbus-core/src/lib.rs` | the one line `pub(crate) mod wake;` (Task 1) |
| `Wake` command arm (07a `router/mod.rs`, `ext(09)`) | `let mut r = ctx.trace.resolve_token(p.trace_token.as_deref(), participant, ctx.now_ms); ctx.trace.attach_names(tx, &mut r)?;` (both read only); `let res = wakes.accept(ctx, WakeRequest { waker: Grantee::Participant(participant), participant: p.participant, entry: p.entry, entry_version: Some(p.entry_version), payload: p.payload, key: p.idempotency_key.map(KeySpec::Explicit).unwrap_or(KeySpec::None), origin: r.parent.clone(), listener: None });` then, when `r.state.is_some()`, exactly one `ctx.trace.log_token_use(ctx.tx, &r, "wake", result, ctx.now_ms)?` with `Node(wake_id)` for a new wake, `Repeat(wake_id)` for a repeat, `Refused(ctx.last_denial().map_or(public.code, |d| d.real.code))` for a `Refusal::Keep(public)` (the **real** code: `Denial.real`'s for an authorization denial, so a masked reply still logs, for example, `unknown-entry`; 00 "Trace codec"); on success the reply carries `trace_warning = r.warning`. The arm returns `res` (a `Discard` rolls the turn back, the token-use record with it); a store error from `log_token_use` returns `Discard` instead, even after a `Keep`, so the turn rolls back |
| `testing.rs` (07a, `ext(09)`) | `TestNode::with_wakes()` and `on_disk_with_wakes(dir)`: the same harness with the real `Wakes`; `new()` keeps `StubWakes` so 07b/07c tests stay unchanged |
| `Node::shutdown` (08b, `// hook: 09 Wakes::shutdown`) | call `Wakes::shutdown` through the router's part list |

The hosted path needs no change: 07b's `HostCall` arm already builds `WakeRequest { entry_version: None, key: Explicit(k) or Default { cause_id: event ID or action execution ID, listener_id, ordinal }, origin: TraceParent::Node { .. }, listener: Some(ChainEntry) }`, calls `wakes.accept`, and calls `on_wake_started` for a new wake only. 07c's `stub_wake_token` stays for its own tests on `StubWakes`.

**Real refusal code.** After a refused `accept`, the `Wake` arm logs `TokenUseResult::Refused(ctx.last_denial().map_or(public.code, |d| d.real.code))` (00 "Authorization"): the real code for an authorization denial, the public code for every other refusal. 07b owns the slot (set by a refusing `authorize`, cleared per turn), so a refusal at step 0 or step 10 that follows an earlier turn's denial logs its own code; `token_use_logged_for_new_repeat_and_refused_wakes` checks both (round 6). `accept` stages nothing for it, and `WakePort` has no second method.

**Turn outcomes and staging (00 "Command outcomes").** `WakePort::accept` returns `TurnResult<WakeAccepted>`. Every refusal `accept` produces is `Refusal::Keep`: 09 writes and stages nothing before it decides, and what the turn did write must survive (07b's denial trace node, the hop-limit owner notice, the token-use record). `accept` is called only from command handlers (the API `Wake` arm and 07b's `HostCall` arm), whose own `Keep` commits. Hooks are different: `on_serve` refuses with `.discard()`, and every other hook refusal is a propagated store error, so a hook never returns `Keep` (round 4 #1). A storage error is `Discard` (`From<StoreError>`), in `accept` and in every hook alike. The waker's result (the API reply or the `HostReply`) is completed only after the command's transaction commits. 09 stages every in-memory change (held queues, in-flight deliveries, timers) during a call and applies it in `finish_turn(true)`; `finish_turn(false)` drops it, so a rolled-back acceptance leaves no wake behind and, because `Effects` are cleared on rollback, sends nothing.

**Action-wake delivery flag (ordering).** For a wake sent in its accepting turn, 09 writes the journal row as `Delivered` and returns `WakeAccepted { delivered_now: true }`. It does **not** call `mark_action_wake_delivered` in that turn: the intent row does not exist yet. 07b then calls `on_wake_started` (a new wake), and 07c inserts the intent with `delivered = delivered_now`, in the same transaction. For a wake first held or re-offer-pending and delivered in a later turn, the intent row exists by then, and 09 calls `mark_action_wake_delivered(wake_id)` in the turn that moves the journal to `Delivered` (a no-op for wakes not started by an action). Test in Task 6.

**Repeats (round 3 #8).** A repeat returns `WakeAccepted { wake_id: <original>, repeated: true, delivered_now: false, .. }` and changes nothing. These two fields are the whole input 07b uses: `repeated: true` means 07b does not call `on_wake_started`, so no second intent exists for the original wake, and the original's intent (if an action started it) is closed by the original's one final. `delivered_now` is `true` only for a new wake whose `Delivered` state committed in this turn; a repeat never sets it, whatever state the original is in. Test in Task 4.

### Produced (`crates/bkbus-core/src/wake/`)

`pub(crate) struct Wakes`, implementing `WakePort` and `RouterPart`. Internal (`pub(crate)`):

```rust
pub(crate) struct Bound { pub version: ContractVersion, pub contract_hash: Hash }        // active at acceptance
pub(crate) struct WakeRec { wake_id, waker: Grantee, participant, entry, req_entry_version: Option<RequestedVersion>, payload: Value,
    key: Option<(WakeScope, KeyName)>, bound: Bound, ctx: TraceContext, chain_names: Vec<ChainEntry> /* Derived.names from step 10 (c): the names of ctx.chain, in order */, accepted_at: Instant,
    ever_delivered: bool, state: Held | ReofferPending | InFlight { delivery_id, conn, ack_deadline: Instant } }
pub(crate) fn render_key(k: &KeySpec) -> Option<String>;   // the delivered idempotencyKey
pub(crate) fn choose_conn(conns: &[(ConnId, bool /* primary */, bool /* serves bound version */)]) -> Option<ConnId>;  // built from ctx.sessions
```

`render_key` (00 "Wake keys and the wake journal", gap #58): an explicit key is passed as given (≤ 128 characters). A default key is passed as `"default:" + hex(SHA-512(canonical({"causeId", "listenerId", "ordinal"})))`, lowercase hex, 136 characters, so no explicit key can equal it, and it is stable across retries without revealing the causing event or action ID to the recipient (§7.2). Stored keys stay typed (`KeyName::Default` in its own columns), so no explicit key is reserved.

**Key policy at finality** (one table, used by every path). Every final also writes `journal_final(wake_id, kind, ever_delivered)`, keyed or keyless.

| Final | Key |
|---|---|
| `Acked`, `AckTimeout`, `ConnectionLost` | kept |
| `AckedError`, `ContractChanged` | released |
| `HoldExpired`, `NotRunning` | released (never delivered) |
| `Revoked`, `LostInRestart` | released if never delivered, else kept |

Every release calls `release_wake_key(scope, key, wake_id)`, a no-op unless the row still belongs to that `wake_id`; `journal_final` alone never touches `wake_keys`. The one exception is start: 04's `reconcile_wakes_at_start` finals and releases in one call, and 09 releases nothing itself then (Task 6). A final also sets the outcome on the wake's **original** trace node in place, through 07b's `ctx.trace.set_outcome(tx, wake_id, outcome)` (04's `trace_set_outcome`), at normal finality and at reconciliation alike. It never calls `log_node` a second time: one node per wake ID, keeping its causal fields (`caused_by`, `hops`, `generation`, `chain`) and its token fields (`token`, `presentedBy`, `staleParent`) (00 "Trace codec", round 3 #11). The final is then reported once through `ctx.on_wake_final`. The trace `outcome` is the kebab-case form of the `WakeFinal` variant, which `dev_trace` returns as `TraceNodeInfo.outcome`: `acked`, `acked-error`, `ack-timeout`, `hold-expired`, `contract-changed`, `revoked`, `connection-lost`, `lost-in-restart`, `not-running` (the journal's `Final(kind)` uses the snake-case form, 04).

---

### Task 0: Amendment for gaps #19, #55, #58 and #71

**Files:**
- Create: `docs/amendments/NNNN-wake-delivery.md` (the next free number; follow `docs/amendments/README.md`)

The amendment states four rules:
- **#19, §10.2 step 1:** the 60 s re-offer window is measured from acceptance, for a wake delivered at once, for one first held and then delivered, and for one whose connection closed while no other connection served (it waits for a serving connection until the window ends, then fails `ConnectionLost`, key kept).
- **#55, primary disconnects during a hold:** a never-delivered held wake fails with `not-running` (key released) when the participant's primary component disconnects and no serving connection remains, since the hold of step 1 needs the primary connected and a participant without a launch target cannot be woken while not running.
- **#58, delivered default key:** a default key reaches the recipient as `"default:" + hex(SHA-512(canonical {causeId, listenerId, ordinal}))`, 136 characters. It is longer than any explicit key may be (128, §10.2), so a recipient de-duplicating on `(source, idempotencyKey)` never confuses a default key with an explicit one, and the causing event or action ID stays hidden.

- **#71, a zero wake limit (§10.1, §13.7):** an entry may declare `maxPerHour: 0`; a wake to it (after authorization and the idempotency check) is refused with `rate-limited` and no `retryAfterMs`, the one `rate-limited` without it, since no wait can admit the wake. It stays a rate limit for §8.6 (refused downstream, never a breaker failure), and a dry run reports it (Appendix E). §13.7's `retryAfterMs` rule gains this exception.

Gap #18's amendment (window clock) is written by 07a, which hits it first; 09 implements it.

- [ ] **Step 1:** write the amendment from the rows of `spec-gaps.md`. Sol reviews it with the unit.
- [ ] **Step 2: Commit** `09: amendment for the wake re-offer window, primary disconnect and default-key form`.

### Task 1: Keys, journal and rate windows over the store

**Files:**
- Create: `crates/bkbus-core/src/wake/mod.rs` (only `mod store;` for now; Task 2 adds `Wakes`), `crates/bkbus-core/src/wake/store.rs`
- Modify: `crates/bkbus-core/src/lib.rs` (`pub(crate) mod wake;`), so the filtered run below compiles and runs the module's tests
- Test: unit tests in `crates/bkbus-core/src/wake/store.rs` (`#[cfg(test)] mod tests`, because the helpers are `pub(crate)`), on `Store::open_in_memory(Box::new(PlainSealer))`, times passed directly

**Interfaces (produced, `pub(crate)`, times are window-clock ms):**
- `key_get(tx, scope, key: &KeyName, now_ms) -> Result<Option<WakeKeyRow>>`: 04's `wake_key(scope, key, now_ms)`, which already treats a released row or one with `now_ms ≥ accepted_at_ms + 24 h` as absent. 09 adds no age rule of its own.
- `record_accept(tx, wake_id, key: Option<(&WakeScope, &KeyName)>, payload_hash, state: Held | Delivered, now_ms)`: for a keyed wake `put_wake_key` (replaces any row of that scope and key); for every wake `journal_accept(wake_id, key, state, now_ms)`.
- `mark_delivered(tx, wake_id) -> Result<bool>`: `journal_set(wake_id, Delivered)` and `mark_action_wake_delivered(wake_id)` (a later-turn delivery; see "Action-wake delivery flag").
- `finish(tx, wake_id, key: Option<(&WakeScope, &KeyName)>, outcome: &WakeFinal, ever_delivered: bool) -> Result<bool>`: `journal_final(wake_id, kind, ever_delivered)`, then the key policy table (release names `wake_id`). Returns `Ok(false)`, and changes nothing, if the journal row was already final. Every store error is returned, never dropped. (The trace outcome and `on_wake_final` are the caller's, in `Wakes`, which has the `RouterCtx`.)
- `rate_check(tx, target: &str, waker: &str, own: bool, max_per_hour: u32, share: Option<u32>, now_ms) -> Result<(), i64 /* retryAfterMs */>`: 07a's `RollingWindow::check` (weight 1) on `wake:<target>` with `max_per_hour` and, unless `own`, on `wake:<target>|<waker>` with `share`, both before recording either. If one or both refuse, the result is the larger retry of the refusing windows (00 "Time"). No `oldest` computation in 09.
- `rate_record(tx, target, waker, own, now_ms)`: `RollingWindow::record` on the same buckets.
- `prune(tx, now_ms)`: `window_prune` for `wake:` buckets older than 60 min, `prune_wake_keys(now_ms − 24 h)` and `prune_journal(now_ms − 24 h)` (called from `on_tick` once a minute).

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn key_expires_at_exactly_24h() { // §10.2; 00: key_get and pruning agree at the boundary
    record_accept(&mut tx, "w1", Some((&scope("owner/a1", "p/e"), &exp("k"))), h(1), Held, T0).unwrap();
    assert!(key_get(&tx, &scope("owner/a1", "p/e"), &exp("k"), T0 + 24 * HOUR - 1).unwrap().is_some());
    assert!(key_get(&tx, &scope("owner/a1", "p/e"), &exp("k"), T0 + 24 * HOUR).unwrap().is_none());
    prune(&mut tx, T0 + 24 * HOUR).unwrap(); assert!(tx.wake_key(&scope("owner/a1", "p/e"), &exp("k"), T0).unwrap().is_none()); } // the row is gone
#[test] fn key_scope_is_waker_and_target() { /* put for owner/a1; get for owner/a2 → None; get for p/other → None */ }
#[test] fn explicit_and_default_keys_never_collide() { // typed namespace, gap #17 retired
    record_accept(&mut tx, "w1", Some((&s, &KeyName::Default { cause_id: "e1".into(), listener_id: "a1".into(), ordinal: 0 })), h(1), Held, T0).unwrap();
    assert!(key_get(&tx, &s, &exp("~e1/a1/0"), T0).unwrap().is_none());
    assert!(key_get(&tx, &s, &exp("default:e1"), T0).unwrap().is_none()); }
#[test] fn release_names_wake_id() { // 00 "Wake keys and the wake journal"
    record_accept(&mut tx, "w1", Some((&s, &k)), h(1), Delivered, T0).unwrap(); record_accept(&mut tx, "w2", Some((&s, &k)), h(2), Delivered, T0 + 1).unwrap();
    assert!(finish(&mut tx, "w1", Some((&s, &k)), &WakeFinal::AckedError("x".into()), true).unwrap());
    assert_eq!(key_get(&tx, &s, &k, T0 + 2).unwrap().unwrap().wake_id, "w2"); }
#[test] fn journal_follows_wake_id_after_key_replacement() { // Sol round 2 #15
    record_accept(&mut tx, "w1", Some((&s, &k)), h(1), Held, T0).unwrap(); record_accept(&mut tx, "w2", Some((&s, &k)), h(2), Held, T0 + 1).unwrap();
    assert!(mark_delivered(&mut tx, "w1").unwrap()); assert_eq!(tx.journal_row("w1").unwrap().unwrap().state, JournalState::Delivered);
    assert!(finish(&mut tx, "w1", Some((&s, &k)), &WakeFinal::Acked, true).unwrap());
    assert_eq!(tx.journal_row("w1").unwrap().unwrap().state, JournalState::Final(WakeFinalKind::Acked));
    assert!(!finish(&mut tx, "w1", Some((&s, &k)), &WakeFinal::Acked, true).unwrap());             // finals once
    assert_eq!(tx.journal_row("w2").unwrap().unwrap().state, JournalState::Held); assert_eq!(key_get(&tx, &s, &k, T0 + 2).unwrap().unwrap().wake_id, "w2"); }
#[test] fn keyless_wake_has_a_journal_row() { record_accept(&mut tx, "w1", None, h(1), Held, T0).unwrap(); assert!(tx.journal_row("w1").unwrap().is_some()); }
#[test] fn finality_policy_table() { /* each WakeFinal × ever_delivered → key released or kept, per the table above; journal Final(kind) every time */ }
#[test] fn rate_window_is_rolling_60_min() { // §13.7
    for i in 0..3 { rate_record(&mut tx, "p/e", "owner/a1", false, T0 + i * MINUTE).unwrap(); }
    assert_eq!(tx.window_sum("wake:p/e|owner/a1", T0).unwrap(), 2); }                 // since = (T0 + 60 min) − 60 min: the T0 hit has left
#[test] fn own_wakes_count_only_in_total() {
    rate_record(&mut tx, "p/e", "p", true, T0).unwrap();
    assert_eq!(tx.window_sum("wake:p/e", T0 - HOUR).unwrap(), 1); assert_eq!(tx.window_sum("wake:p/e|p", T0 - HOUR).unwrap(), 0); }
#[test] fn retry_after_waits_for_enough_hits_to_leave() { // 00 "Time": need = sum + weight − limit; Sol round 2 #17
    for i in 0..20 { rate_record(&mut tx, "p/e", "owner/a1", false, T0 + i * MINUTE).unwrap(); }    // 20 hits under a cap narrowed to 10
    let now = T0 + 19 * MINUTE; let r = rate_check(&tx, "p/e", "owner/a1", false, 10, Some(10), now).unwrap_err();
    assert_eq!(r, T0 + 10 * MINUTE + HOUR - now);                                     // the 11th oldest (T0 + 10 min) must leave
    assert!(rate_check(&tx, "p/e", "owner/a1", false, 10, Some(10), now + r - 1).is_err());
    assert!(rate_check(&tx, "p/e", "owner/a1", false, 10, Some(10), now + r).is_ok()); }
#[test] fn render_default_key_is_stable_opaque_and_longer_than_any_explicit_key() { // gap #58
    let a = render_key(&def("01HEVENT", "lupe-mail", 0)).unwrap();
    assert_eq!(a, render_key(&def("01HEVENT", "lupe-mail", 0)).unwrap()); assert!(!a.contains("01HEVENT"));
    assert_ne!(a, render_key(&def("01HEVENT", "lupe-mail", 1)).unwrap());
    assert!(a.starts_with("default:")); assert_eq!(a.chars().count(), 136);
    assert!(a[8..].chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    assert_eq!(render_key(&KeySpec::Explicit("default:e1".into())).as_deref(), Some("default:e1")); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features testing,dev-approval --lib wake::store`. Expected: FAIL.
- [ ] **Step 3: Implement** the helpers. Survival across a crash is tested in Task 6.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake key, journal and rate helpers over the store`.

### Task 2: Acceptance order and the trace node

**Files:**
- Modify: `crates/bkbus-core/src/wake/mod.rs` (add `Wakes`: `WakePort` and `RouterPart`, `finish_turn` staging)
- Create: `crates/bkbus-core/src/wake/accept.rs`, `crates/bkbus-core/src/wake/deliver.rs` (first form), `crates/bkbus-core/tests/common/wake.rs` (fixtures and helpers shared by the `wake_*` tests)
- Modify (at `ext(09)` only): `crates/bkbus-core/src/node.rs` (`Node::start` sets the real `Wakes`), `crates/bkbus-core/src/router/mod.rs` (the `Wake` arm: `resolve_token`, `WakeRequest`, `log_token_use`, `trace_warning`), `crates/bkbus-core/src/testing.rs` (`with_wakes`, `on_disk_with_wakes`)
- Test: `crates/bkbus-core/tests/wake_accept.rs`; unit test of `choose_conn` in `deliver.rs`

**Interfaces (produced):** `WakePort::accept(ctx, req) -> TurnResult<WakeAccepted>` runs, in order:
- **Step 0 (caller limits, before `authorize`).** `serialized_len(payload) > limits.wake_payload_bytes` (§13.7 "Wake payload", 64 KiB by default) → `too-large`, and an explicit key over 128 characters → `invalid-payload`, both through `authz::check_wake_input(&limits, &payload, key)`, the same function 07c's `judge` calls (test `wake_key_128_ok_129_refused`, live; 07c's `judge_wake_key_length` the same cases in a dry run). §13.7 has no per-waker request rate for wakes, so nothing else applies here; a hosted call has already passed 07b's invocation budget.
- **Steps 1–9.** `ctx.authorize(&req.waker, Op::Wake { participant, entry, entry_version: req.entry_version, payload })`. It owns paused, caller and target state, existence, implicit right, `wakeableBy`, the grant with its entry contract, the version rule of §10.1 (including the inactive-request path that ends in `schema-version-conflict`, 00 "Authorization") and schema validation, and masks the error. It runs at the turn's `now_ms`, and for the §10.1 incompatible-request exception it resolves the waker's **current** request itself (00 "Authorization"). 09 checks none of these itself. `Err(denial)` is returned as `Refusal::Keep(denial.public)`, unchanged. The denial stays in 07b's slot, where the `Wake` arm reads it through `ctx.last_denial()`; 09 stages nothing for it.
- **Step 10 (09).** (a) idempotency (Task 3); (b) `maxPerHour` total and the waker's share (Task 3); a current `maxPerHour` of 0 (so an effective share of 0) can never admit a wake: `RateLimited` **without** `retryAfterMs` (spec-gaps #71: no wait can admit it; still a rate limit, so §8.6 counts a handler ending on it as refused downstream, not a breaker failure), still after (a); (c) `let d = ctx.trace.derive_child(ctx.effects, &req.origin, req.listener.as_ref()).keep()?` for the wake node (`Keep`, so a hop-limit refusal's owner notice runs; there is no `From<BusError> for Refusal`) (`d.ctx` becomes `WakeRec.ctx`, `d.names` `WakeRec.chain_names`): the hop limit only (`hop-limit`); there is no repetition check here (§12.3: 07b checks repetition when a listener is about to be invoked); (d) delivery decision: send if a connection serves the bound version, else `not-running` (this task, with the send of Task 4 in its first form: `choose_conn`, the `Delivered` journal commit and the queued notification); Task 5 adds the hold branch and `overloaded`. Only when all pass: `rate_record`, `record_accept` (journal row for every wake, key row for a keyed one), bind `Bound` from `ctx.state.entry(..)` (active version and contract hash), write the trace node (`log_node(..)?`), stage the record, and return `WakeAccepted { wake_id, repeated: false, delivered_now, trace_warning: None }` (the `Wake` arm sets the warning). Each refusal of step 10 is `Refusal::Keep`.
- **Trace node.** `ctx.trace.log_node(ctx.tx, record, ctx.now_ms)?`, kind `wake`, ID = wake ID, the derived context, target, waker; no payload (§12.4). For an API wake, `origin` is the `parent` that `resolve_token` returned (`Root`, `Stale { origin, presenter }` or `Token { origin, presenter }`); the `token`, `presentedBy` and `staleParent` fields on the node come from the `Wake` arm's `log_token_use` with `Node(wake_id)` (00 "Trace codec"). For a hosted wake, `TraceParent::Node` with the listener appended to the chain. 07b's `derive_child` gives hops = parent hops + 1, generation inherited, `caused_by` = the parent node's ID; `Root` and `Stale` start a new trace.

Fixtures (`tests/common/wake.rs`): participant `com.example.src` publishing topic `ping`; participant `com.example.target` with entries `do.it` v1 (`maxPerHour: 20`, `wakeableBy: granted`, schema `{taskId: string}` required) and `do.other` v1 (same shape); participant `com.example.waker` whose manifest requests `wake com.example.target/do.it`; participant `com.example.stranger` with no request; automations `a1` (dispatch listener `relay` on `ping`, a `FakeBackend` script that plays `act::wake` host calls; requests `wake` on `do.it` and `do.other`) and `a2` (requests `wake` on `do.it`). Each test approves only the grantees it names (`TestNode::approve_all(&g)`), so `n` in the share formula is what the test says (two automations on `do.it`: shares of 10). Every `wake_*` test builds its node with `TestNode::with_wakes()` (Task 6: `on_disk_with_wakes(dir)`). The target is a session of `TestNode::participant(..)` serving `do.it [1]` and `do.other [1]` unless a test says otherwise. Each limit test raises the other limits so it fails for the limit it names. Helpers: `journal_state(&t, &wake_id)` reads 04's `journal_row`; `t.final_of(&id)` waits until that row is `Final` and returns the last entry for `id` in `recording_part().wake_finals()` (the committing turn's report, since a rolled-back report leaves the row non-final); `key_row(&t, waker, entry, key)` reads the live key row (`wake_key`); `nodes_with_id(&t, id)` returns every `TraceNodeInfo` with that `id` from `dev_trace`; `node_of(&t, id)` returns the only one (it panics on zero or several); `token_records(&t, trace_id)` returns its `token` records; `trace_record_json(&t, id)` reads the stored trace record; `node_parent_with_chain` and `node_parent_with_hops` build a `TraceParent::Node` from a logged node with the given chain or hops; `rate_count_now(&t)` sums the `wake:` total bucket; `manifest_with`, `waker_manifest_with` and `a1_manifest_with` edit the target's entry, the waker's request and `a1`'s request. Action helpers (used from Task 4): `action_notification(&t)` posts, as `a1`, a notification with action `run` and returns its ID; `script_action_handler(&t, steps)` scripts `a1`'s action handler (FakeBackend, reused for every run); `admit_wakes_end(&[(entry, key, payload)])` builds the steps `Admit`, one `Call` of `act::wake` per item (explicit key when given, else the default key), `End(Ok)`; `execution_id_of(&t, &nid, "run")`; `execution_when_ended(&t, &exec)` waits until the execution is no longer `Pending` or `Running` and returns 04's `action_execution` unwrapped as `(ActionExecutionRow, Vec<ActionWakeRow>)` (it panics if the row is missing); `intents_when(&t, &exec, n)` waits until the execution has `n` intent rows and returns them.

- [ ] **Step 1: Write failing tests**

```rust
// deliver.rs unit test: joined components arrive in M2, so the primary preference is tested here
#[test] fn choose_conn_prefers_primary_then_earliest() { // §10.2
    assert_eq!(choose_conn(&[(c(1), false, true), (c(2), true, true)]), Some(c(2)));
    assert_eq!(choose_conn(&[(c(1), true, false), (c(2), true, true), (c(3), true, true)]), Some(c(2)));
    assert_eq!(choose_conn(&[(c(1), true, false)]), None); }

// wake_accept.rs
#[tokio::test] async fn wake_payload_cap_is_configured() { // §13.7 "Wake payload", separate from payload_bytes
    // node with payload_bytes = 32 KiB and wake_payload_bytes = 48 KiB: a 40 KiB wake is accepted, a 50 KiB wake is too-large
}
#[tokio::test] async fn own_entry_needs_no_grant() { // §10.1 implicit right
    assert!(t.target.session().wake(wp(TARGET, "do.it", 1, json!({"taskId":"t"}))).await.is_ok()); }
#[tokio::test] async fn stranger_gets_masked_not_granted_for_unknown_entry() { // §11.5 no leak
    let e = t.stranger.session().wake(wp(TARGET, "nope", 1, json!({}))).await.unwrap_err();
    assert_eq!(e, BusError::masked()); }                                    // code, message and data all masked
#[tokio::test] async fn invalid_payload_granted_vs_ungranted() { // §11.5 step 9 after step 7
    assert_eq!(t.waker.session().wake(wp(TARGET, "do.it", 1, json!({"taskId": 5}))).await.unwrap_err().code, ErrorCode::InvalidPayload);
    assert_eq!(t.stranger.session().wake(wp(TARGET, "do.it", 1, json!({"taskId": 5}))).await.unwrap_err(), BusError::masked()); }
#[tokio::test] async fn oversized_payload_is_too_large_before_authorize() { // §11.5 step 0
    assert_eq!(t.stranger.session().wake(wp(TARGET, "do.it", 1, payload_of_bytes(64 * 1024 + 1))).await.unwrap_err().code, ErrorCode::TooLarge); }
#[tokio::test] async fn key_over_128_chars_refused_before_authorize() { /* stranger, 129-char key → InvalidPayload, not masked */ }
#[tokio::test] async fn explicit_key_equal_to_rendered_default_refused_at_step_0() { // gap #58: 136 > 128
    let k = render_key(&def("e1", "relay", 0)).unwrap();
    let e = t.stranger.session().wake(wp_key(TARGET, "do.it", 1, ok(), &k)).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidPayload); assert_ne!(e, BusError::masked()); }        // step 0, before authorize
#[tokio::test] async fn older_version_accepted_after_reapproval() { // §10.1; Sol #17
    // v2 raises maxPerHour 20 → 40 (a contract change: version 2, schema and doc unchanged)
    t.target.reregister(manifest_with(|e| { e.version = 2; e.max_per_hour = 40; })).await.unwrap();
    assert_eq!(t.waker.session().wake(wp(TARGET, "do.it", 1, ok())).await.unwrap_err().code, ErrorCode::NotGranted); // suspended: step 7
    t.approve_all(&waker_grantee()).await;                                    // re-approval: v1 shares v2's schema hash, so the request is eligible
    let w = t.waker.session().wake(wp(TARGET, "do.it", 1, ok())).await.unwrap(); // v1: same schema and doc hash
    let p = t.target_next_wake().await; assert_eq!(p["wakeId"], w.wake_id); assert_eq!(p["entryVersion"], 2); } // bound to v2; target serves [1, 2]
#[tokio::test] async fn changed_schema_needs_a_revised_waker() { // §10.1, 00 "Authorization"; Sol round 2 #8
    t.approve_all(&a1()).await; t.approve_all(&waker_grantee()).await;       // both requests name do.it v1
    t.target.reregister(manifest_with(|e| { e.version = 2; e.schema = task_schema_v2(); })).await.unwrap();  // schema changed; target serves [2]
    // the old request is inactive: Incompatible, not approvable, and its wakes are refused with the version error
    let row = wake_row(&t.node().dev_requests().await, &a1(), "do.it");
    assert_eq!(row.state, RowState::Incompatible); assert!(!row.approvable);
    assert_eq!(t.node().dev_decide(approve_row(&row)).await.unwrap_err().code, ErrorCode::NotPermitted);
    let e = t.hosted_wake(&a1(), req(exp("k"), ok())).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::SchemaVersionConflict); assert_eq!(e.code.rpc_code(), -32025);
    // a revised waker (new automation version requesting v2) is approved and wakes
    t.automation(a1_manifest_with(|r| r.entry_versions = vec![2])).await; t.approve_all(&a1()).await;
    let w = t.hosted_wake(&a1(), req(exp("k"), ok_v2())).await.unwrap();
    let p = t.target_next_wake().await; assert_eq!(p["wakeId"], w.wake_id); assert_eq!(p["entryVersion"], 2);
    // an old API version against a current grant (round 3 #4): the API waker is revised to request v2 and re-approved first,
    // so its v1 call fails the version rule of step 8, not the suspended-grant exception the hosted case above covers
    t.waker.reregister(waker_manifest_with(|r| r.entry_versions = vec![2])).await.unwrap(); t.approve_all(&waker_grantee()).await;
    assert!(t.waker.session().wake(wp(TARGET, "do.it", 2, ok_v2())).await.is_ok());   // the grant is current
    let e = t.waker.session().wake(wp(TARGET, "do.it", 1, ok())).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::SchemaVersionConflict); assert_ne!(e, BusError::masked()); }   // the reply is denial.public, not masked: the caller holds a grant
#[tokio::test] async fn lowered_max_per_hour_keeps_grant() { // §10.1 narrowing
    t.target.reregister(manifest_with(|e| e.max_per_hour = 10)).await.unwrap();   // same version
    assert!(t.hosted_wake(&a1(), req(KeySpec::None, ok())).await.is_ok()); }
#[tokio::test] async fn wakeable_by_tightened_is_policy_forbids_for_suspended_holder() { // §11.5 step 6, not masked: a suspended grant counts
    /* v2 sets wakeableBy: automations; participant waker (suspended grant) → PolicyForbids; stranger → masked */ }
#[tokio::test] async fn repeat_after_revocation_is_not_granted() { // §11.5 step 10: authorize precedes idempotency
    let w = t.hosted_wake(&a1(), req(exp("k"), ok())).await.unwrap(); t.node().revoke_grant(&wake_grant_id(&t, &a1(), "do.it")).await.unwrap();
    assert_eq!(t.hosted_wake(&a1(), req(exp("k"), ok())).await.unwrap_err().code, ErrorCode::NotGranted); let _ = w; }
#[tokio::test] async fn hosted_wake_trace_node_from_event() { // §12.1, §12.2; Sol #9
    // src publishes ping (root: hops 0, generation G); a1's dispatch listener "relay" is a FakeBackend script that calls act::wake once
    let ev = t.src.session().publish(ping()).await.unwrap().event_id; let w = t.wait_wake_accepted().await;
    let n = node_of(&t, &w).await;
    assert_eq!(n.caused_by.as_deref(), Some(ev.as_str())); assert_eq!(n.hops, Some(1));
    assert_eq!(n.generation, node_of(&t, &ev).await.generation);
    assert_eq!(n.chain, vec![ChainEntry { grantee: "owner/a1".into(), listener_id: "relay".into() }]);
    assert!(trace_record_json(&t, &w).await.get("payload").is_none()); }    // §12.4: the stored record has no payload
#[tokio::test] async fn hosted_wake_has_no_repetition_check() { // §12.3: repetition is 07b's, at invocation start; Sol round 2 #16
    let parent = node_parent_with_chain(&t, &[("owner/a1", "relay"); 4]).await;   // the listener already 4 times, hops below the limit
    assert!(t.hosted_wake(&a1(), req(KeySpec::None, ok()).with_origin(parent)).await.is_ok()); }
#[tokio::test] async fn hop_limit_refuses_wake_and_records_nothing() { // §12.3 hop limit on the new node
    let parent = node_parent_with_hops(&t, t.limits().hop_limit).await;
    assert_eq!(t.hosted_wake(&a1(), req(KeySpec::None, ok()).with_origin(parent)).await.unwrap_err().code, ErrorCode::HopLimit);
    assert_eq!(rate_count_now(&t).await, 0); assert!(t.target_rx().try_recv().is_err()); }
#[tokio::test] async fn hosted_default_keys_use_event_listener_ordinal() { // §10.2
    /* the "relay" script calls act::wake twice without keys: two wakes, delivered idempotencyKey = render_key(Default { event, "relay", 0 }) and (.., 1) */ }
#[tokio::test] async fn commit_failure_returns_error_and_leaves_nothing() { // 00 "Command outcomes": result after commit
    t.fail_next_commit(); assert!(t.waker.session().wake(wp(TARGET, "do.it", 1, ok())).await.is_err());
    assert!(t.target_rx().try_recv().is_err()); assert_eq!(rate_count_now(&t).await, 0); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features testing,dev-approval --lib wake::deliver && cargo test -p bkbus-core --features testing,dev-approval --test wake_accept`. Expected: FAIL.
- [ ] **Step 3: Implement** `accept.rs` in the order above, and `finish_turn` staging in `mod.rs`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake acceptance after authorize, trace node`.

### Task 3: Idempotency and rate limits (step 10)

**Files:**
- Create: `crates/bkbus-core/src/wake/limits.rs`
- Test: `crates/bkbus-core/tests/wake_limits.rs`

**Interfaces (produced):**
- `check_key(ctx, scope, key: &KeySpec, payload: &Value) -> Result<KeyCheck, BusError>`, `KeyCheck = Repeat(wake_id) | New`. A live row (`key_get`) with an equal `canonical_hash(payload)` is a repeat: `accept` returns `WakeAccepted { wake_id, repeated: true, delivered_now: false, .. }` without counting, delivering or staging anything. An explicit key with a different payload is `invalid-payload`. A default key with a different payload is `New`, and its `record_accept` replaces the key row; the older wake keeps running and keeps its own journal row, and its release is a no-op because it names its own `wake_id`. `KeySpec::None` is always `New` and writes no key row (it still gets a journal row).
- `check_rate(ctx, target, waker, own: bool, max_per_hour: u32, share: Option<u32>) -> Result<(), BusError>`: Task 1's `rate_check` (`share` is `None` when `own`). First, `max_per_hour == 0` (or `share == Some(0)`) → `rate-limited` with no `data` and no window call (spec-gaps #71). Otherwise a refusal is `rate-limited` with `data: {"retryAfterMs": n}`, `n` from 07a's `RollingWindow` rule (00 "Time"); a retry time is given only for a positive cap.
- `effective_share(authorized: &Authorized, current_max_per_hour: u32) -> u32` = `min(grant.wake_limit_per_hour, current_max_per_hour)`. The share at approval (`max(1, maxPerHour / n)`) and the update of the other grants' shares are 07a's.

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test] async fn zero_max_per_hour_refuses_every_wake() { // §10.1: 0 is valid (03); spec-gaps #71; moved here from Task 2 (needs idempotency)
    // a granted waker's keyed wake (key "k1") is accepted and delivered; tasktray-create re-registers with a new manifest
    // `version` label, task.create's entry version unchanged, maxPerHour 0 → accepted (a narrowing), the grant kept;
    // a fresh authorized wake → rate-limited with no retryAfterMs (#71); repeating key "k1" with an equal payload → the original
    // wakeId, no second delivery and no rate charge (idempotency first)
}
#[tokio::test] async fn same_key_same_payload_returns_original_and_counts_once() { // §10.2
    let a = wake_k(&t, &a1(), "k", p1()).await.unwrap(); let b = wake_k(&t, &a1(), "k", p1()).await.unwrap();
    assert_eq!(a.wake_id, b.wake_id); assert!(b.repeated); assert_eq!(rate_count_now(&t).await, 1);
    assert_eq!(t.target_deliveries().await, 1); }
#[tokio::test] async fn same_explicit_key_other_payload_refused() {
    wake_k(&t, &a1(), "k", p1()).await.unwrap();
    assert_eq!(wake_k(&t, &a1(), "k", p2()).await.unwrap_err().code, ErrorCode::InvalidPayload); }
#[tokio::test] async fn explicit_key_with_tilde_is_an_ordinary_key() { assert!(wake_k(&t, &a1(), "~e1/a1/0", p1()).await.is_ok()); } // gap #17 retired
#[tokio::test] async fn default_key_other_payload_is_new_wake() {
    let a = hosted(&t, def("e1", "a1", 0), p1()).await.unwrap(); let b = hosted(&t, def("e1", "a1", 0), p2()).await.unwrap();
    assert_ne!(a.wake_id, b.wake_id);
    assert_eq!(key_row(&t, &a1(), "do.it", def("e1", "a1", 0)).await.unwrap().wake_id, b.wake_id); }   // the key row names the newer wake
// the replaced-key cases that need ack finalization are in Task 4, the held one in Task 5
#[tokio::test] async fn share_limits_each_waker() { // §13.7: two automations granted, maxPerHour 20 → 10 each
    for _ in 0..10 { wake(&t, &a1()).await.unwrap(); }
    let e = wake(&t, &a1()).await.unwrap_err(); assert_eq!(e.code, ErrorCode::RateLimited);
    assert!(e.data.unwrap()["retryAfterMs"].as_u64().unwrap() > 0); assert!(wake(&t, &a2()).await.is_ok()); }
#[tokio::test] async fn total_limits_all_wakers() { // §13.7: shares 10 each, total 20
    /* target wakes its own entry 10 times, a1 ×10 ok; a2's first → RateLimited, retryAfterMs from the total window */ }
#[tokio::test] async fn burst_then_evenly_spaced_within_hour() { // §13.7 conformance, review focus 3
    for _ in 0..10 { wake(&t, &a1()).await.unwrap(); }                     // burst at t0
    for i in 1..=5 { t.clock().advance(10.minutes()); assert_eq!(wake(&t, &a1()).await.unwrap_err().code, ErrorCode::RateLimited, "{i}"); }
    t.clock().advance(10.minutes() + 1.ms()); assert!(wake(&t, &a1()).await.is_ok()); }   // t0 + 60 min: the burst leaves the window
#[tokio::test] async fn retry_after_counts_enough_hits_after_narrowing() { // 00 "Time"; Sol round 2 #17
    // a1 is do.it's only grantee (share 20); 20 wakes one minute apart from t0
    for i in 0..20 { if i > 0 { t.clock().advance(1.minutes()); } wake(&t, &a1()).await.unwrap(); }   // t0 .. t0 + 19 min
    t.target.reregister(manifest_with(|e| e.max_per_hour = 10)).await.unwrap();   // narrowing: cap 10, share capped at 10
    let e = wake(&t, &a1()).await.unwrap_err(); let n = e.data.unwrap()["retryAfterMs"].as_u64().unwrap();   // now = t0 + 19 min
    assert_eq!(n, 51 * 60_000);                                               // the 11th oldest (t0 + 10 min) leaves at t0 + 70 min
    t.clock().advance((n - 1).ms()); assert_eq!(wake(&t, &a1()).await.unwrap_err().code, ErrorCode::RateLimited);
    t.clock().advance(1.ms()); assert!(wake(&t, &a1()).await.is_ok()); }
#[tokio::test] async fn backward_wall_jump_never_readmits() { // gap #18 clock-jump rule
    for _ in 0..10 { wake(&t, &a1()).await.unwrap(); }
    t.clock().jump_wall(-(2.hours())); assert_eq!(wake(&t, &a1()).await.unwrap_err().code, ErrorCode::RateLimited);
    t.clock().advance(60.minutes() + 1.ms()); assert!(wake(&t, &a1()).await.is_ok()); } // monotonic time alone moves the window
#[tokio::test] async fn forward_wall_jump_while_running_does_not_expire() { // gap #18, WindowClock
    for _ in 0..10 { wake(&t, &a1()).await.unwrap(); } t.clock().jump_wall(2.hours());
    assert_eq!(wake(&t, &a1()).await.unwrap_err().code, ErrorCode::RateLimited); }
#[tokio::test] async fn own_wakes_use_total_only() { /* target wakes its own entry 20 times; 21st RateLimited; a1 now also refused (total) */ }
#[tokio::test] async fn lowered_max_per_hour_caps_share() { /* share 10 recorded; maxPerHour lowered to 4 (narrowing): a1's 5th → RateLimited */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features testing,dev-approval --test wake_limits`. Expected: FAIL.
- [ ] **Step 3: Implement** in the step 10 order of Task 2. `rate_record` and `record_accept` happen only after the delivery decision accepts the wake, in the acceptance transaction.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake idempotency keys and rate limits`.

### Task 4: Delivery, serve and ack

**Files:**
- Modify: `crates/bkbus-core/src/wake/deliver.rs` (re-check, ack, timeouts, close)
- Test: `crates/bkbus-core/tests/wake_deliver.rs` (seeded sessions), `crates/bkbus-api/tests/wake_api.rs` (over the real socket: `ApiServer::start(t.node.clone(), ..)` on a temp socket, `TestClient` paired over the wire with 08b's pairing (`pair_until_code`, `Node::confirm_pairing`, `pair_confirm`), then 08b's session routing for `register`, `serve`, `wake` and `ack`)

**Interfaces (produced):**
- `on_serve(ctx, conn, participant, &ServeParams) -> TurnResult<()>`: validation only. Every `wakeEntries` name must be one of the participant's declared entries; an undeclared one is `unknown-entry` as `Refusal::Discard`, and the serve turn writes nothing. No delivery here.
- `on_served(ctx, conn) -> TurnResult<()>`: runs after 07a staged the connection's new served set in `ctx.sessions`. For the connection's participant it sends held wakes in acceptance order, then re-offer-pending ones, each to the connection `choose_conn` picks among those serving its `bound.version` (all read from `ctx.sessions`, which shows the new flags).
- **Send** (initial, after a hold, and each re-offer; Task 5 adds the last two), in one actor turn:
  1. **Re-check** (00 "Wake keys and the wake journal"): the entry's active contract hash equals `bound.contract_hash` (else final `ContractChanged`); `ctx.authorize(waker, Op::Wake { .., entry_version: req_entry_version, payload })` succeeds (else `Revoked`: pause, inactive caller or target, revoked, suspended or expired grant); `now < accepted_at + 60 s` for a held or re-offered wake (else the hold or re-offer final).
  2. Pick the connection with `choose_conn` among connections serving `bound.version`.
  3. New `wakeDeliveryId` (ULID). In the accepting turn: `record_accept(.., Delivered, ..)` and `delivered_now = true`. In a later turn: `mark_delivered(wake_id)` (journal `Delivered` and `mark_action_wake_delivered`). `ack_deadline = ctx.now + 5 s`.
  4. `ctx.effects.push(Effect::Send { conn, n: ServerNotification::Wake(WakeDeliveryParams { wake_delivery_id, wake_id, entry, entry_version: bound.version, payload, source, timeout_ms: 5000, trace_token, idempotency_key: render_key(..) }) })`, run only after the commit. `trace_token = ctx.trace.issue_token(&wake_id, &wake_ctx, TokenKind::Wake, ctx.now_ms)`, and in the same transaction `ctx.trace.keep_chain_names(tx, &rec.chain_names, ctx.now_ms + token_ttl_ms)?` (07b: the record's own names, kept until this token expires, whatever was purged since acceptance; Sol 03 rounds 6–8; tested in Task 5's `held_wake_token_keeps_chain_names`): its origin is the wake node itself, so work started from it gets `caused_by = wake_id` and `hops = wake hops + 1` (§12.2).
- **Interrupted send.** Once `Delivered` is committed in the journal the key is kept, whatever happens to the hand-off. If the connection is already gone when the queued notification is handed over, the session close (`on_conn_closed`) treats it like a close before `ack`.
- `on_ack(ctx, conn, p) -> TurnResult<bool>`: `Ok(true)` when `p.id` is an in-flight wake delivery sent to `conn`. The `ack` turn itself checks the monotonic deadline (Sol round 2 #13): if `ctx.now ≥ ack_deadline`, the `ack` is a **no-op** (B.2: the reply is `{}`, nothing is written or staged) and the delivery stays in flight until `on_tick` finals it (round 3 #10). Otherwise `"ok"` → `Acked`; `"error"` → `AckedError(sanitize_display(error, 1024))`, key released. Any other ID (the `wakeId`, an action attempt, a finished or foreign delivery) → `Ok(false)`; the caller then tries 07c's actions, and the reply is `{}` either way. A store error in the final returns `Refusal::Discard`, and the turn rolls back.
- Ack deadline 5 s (monotonic), enforced by `on_tick` while the connection is open and not dead (round 7: the sweep skips a delivery whose connection has `ctx.sessions.is_dead(conn)`; its kept close owns it and judges the deadline at `closed_at`, however many retries it takes; `info(conn)` returning a record is not the open check): final `AckTimeout`, `Cancel { id: wakeDeliveryId }` to that connection, key kept. A close after the deadline is Task 5's.
- **Finality in `Wakes`** (every path): `finish(..)?` (Task 1); if it returned `true`, `ctx.trace.set_outcome(ctx.tx, wake_id, outcome)?` on the original node, then `ctx.on_wake_final(wake_id, &final)`; the in-memory record is removed in the stage. Each step's error propagates.

- [ ] **Step 1: Write failing tests**

```rust
// wake_deliver.rs (bkbus-core, seeded sessions)
#[tokio::test] async fn delivered_after_commit_with_bound_fields() { // §10.2, B.3
    let w = hosted(&t, def("e1", "a1", 0), p1()).await.unwrap(); let p = t.target_next_wake().await;
    assert!(w.delivered_now);
    assert_eq!(p["wakeId"], w.wake_id); assert_ne!(p["wakeDeliveryId"], p["wakeId"]); assert_eq!(p["entryVersion"], 1);
    assert_eq!(p["source"], json!({"participant":"owner/a1","verified":true})); assert_eq!(p["timeoutMs"], 5000);
    assert_eq!(p["idempotencyKey"], render_key(&def("e1", "a1", 0)).unwrap());
    assert_eq!(journal_state(&t, &w.wake_id).await, JournalState::Delivered); }
#[tokio::test] async fn explicit_default_prefixed_key_delivered_as_given() { // gap #58: no explicit key is reserved
    wake_k(&t, &a1(), "default:e1", p1()).await.unwrap(); assert_eq!(t.target_next_wake().await["idempotencyKey"], "default:e1"); }
#[tokio::test] async fn api_waker_source_is_unverified_participant() { /* waker participant: source {participant: "com.example.waker", verified: false}, no idempotencyKey */ }
#[tokio::test] async fn earliest_serving_connection_of_primary() { // two connections of the primary key; joined components are M2
    let c1 = t.target.open_session().await; let c2 = t.target.open_session().await; serve(&c2).await; serve(&c1).await;
    hosted(&t, KeySpec::None, p1()).await.unwrap(); assert!(c1.next_wake().await.is_some()); assert!(c2.try_next().is_none()); }
#[tokio::test] async fn ack_with_wake_id_is_noop() { // B.2
    assert!(t.target.session().ack(ack_ok(&wake_id)).await.is_ok());
    t.clock().advance(5.s() + 1.ms()); t.tick().await; assert_eq!(t.final_of(&wake_id).await, WakeFinal::AckTimeout); }
#[tokio::test] async fn ack_from_other_connection_is_noop() { /* c1 got delivery d; c2 (same key) acks d: Ok({}) and d stays pending */ }
#[tokio::test] async fn ack_before_deadline_is_accepted() { t.clock().advance(5.s() - 1.ms()); c.ack(ack_ok(&did)).await.unwrap(); assert_eq!(t.final_of(&wake_id).await, WakeFinal::Acked); }
#[tokio::test] async fn late_ack_is_a_noop_and_the_tick_times_out() { // B.2; Sol round 2 #13, round 3 #10: the ack turn checks the deadline
    t.hold_ticks().await;                                                    // acknowledged: no automatic Tick after this boundary (round 4 #11)
    t.clock().advance(5.s() + 1.ms());                                       // no tick
    assert!(c.ack(ack_ok(&did)).await.is_ok());                              // reply {}
    assert_eq!(journal_state(&t, &wake_id).await, JournalState::Delivered);  // nothing written
    assert!(t.recording_part().wake_finals().iter().all(|f| f.0 != wake_id)); assert!(c.try_next().is_none());
    t.tick().await;                                                          // the timer does the timeout
    assert_eq!(t.final_of(&wake_id).await, WakeFinal::AckTimeout);
    assert_eq!(journal_state(&t, &wake_id).await, JournalState::Final(WakeFinalKind::AckTimeout));
    assert_eq!(c.next().await.unwrap(), ServerNotification::Cancel { id: did.clone() });
    assert_eq!(key_row(&t, &a1(), "do.it", exp("k")).await.unwrap().wake_id, wake_id); } // key kept
#[tokio::test] async fn final_updates_the_original_trace_node() { // 00 "Trace codec", round 3 #11
    // setup as token_round_trip_links_publish_and_wake: tok is the traceToken of an earlier wake delivered to c (acked)
    let w = t.target.session().wake(wp_tok(TARGET, "do.it", 1, ok(), &tok)).await.unwrap().wake_id;   // own entry, token presented
    let before = node_of(&t, &w).await; assert!(before.outcome.is_none());
    let d = c.next_wake().await.unwrap(); assert_eq!(d["wakeId"], w); c.ack(ack_ok(&d["wakeDeliveryId"])).await.unwrap();
    let nodes = nodes_with_id(&t, &w).await; assert_eq!(nodes.len(), 1);     // updated in place, no second node
    let n = &nodes[0]; assert_eq!(n.outcome.as_deref(), Some("acked"));
    assert_eq!((&n.caused_by, n.hops, &n.generation, &n.chain), (&before.caused_by, before.hops, &before.generation, &before.chain));
    assert!(n.caused_by.is_some());                                          // causal metadata kept
    assert_eq!(n.token, Some(TokenState::Valid)); assert_eq!(n.presented_by.as_deref(), Some(TARGET)); }   // token metadata kept
#[tokio::test] async fn hook_store_failure_rolls_back_the_turn() { // 00 "Router parts and hooks", round 3 #1
    // wake W (key k) delivered to c as did; the ack's final writes journal_final, then the trace outcome
    t.recording_part().fail_after_write("on_wake_final");                 // the drain's refusal comes after 09's journal and trace writes
    assert_eq!(c.ack(ack_ok(&did)).await.unwrap_err().code, ErrorCode::Overloaded);   // Discard: "storage unavailable"
    assert_eq!(journal_state(&t, &wake_id).await, JournalState::Delivered);  // the first write rolled back too
    assert!(node_of(&t, &wake_id).await.outcome.is_none());                  // the trace update rolled back too
    c.ack(ack_ok(&did)).await.unwrap();                                      // still in flight: the retry is accepted and commits
    assert_eq!(journal_state(&t, &wake_id).await, JournalState::Final(WakeFinalKind::Acked));
    assert_eq!(node_of(&t, &wake_id).await.outcome.as_deref(), Some("acked")); assert_eq!(t.final_of(&wake_id).await, WakeFinal::Acked); }
#[tokio::test] async fn repeated_action_wake_adds_no_intent() { // 00 "Router parts and hooks": on_wake_started only for a new wake; round 3 #8
    // a1's action handler calls act::wake(do.it, key "k", p1()) and ends Ok; three notifications with action "run"; c serves do.it [1]
    script_action_handler(&t, admit_wakes_end(&[("do.it", Some("k"), p1())]));
    let (n1, n2, n3) = (action_notification(&t).await, action_notification(&t).await, action_notification(&t).await);
    t.activate_action(&n1, "run").await; let d = c.next_wake().await.unwrap(); let w = d["wakeId"].as_str().unwrap().to_owned();
    t.activate_action(&n2, "run").await;                                     // repeat while the original awaits its ack
    let (r2, i2) = execution_when_ended(&t, &execution_id_of(&t, &n2, "run").await).await;
    assert!(c.try_next().is_none());                                         // nothing delivered for the repeat
    c.ack(ack_ok(&d["wakeDeliveryId"])).await.unwrap();
    t.activate_action(&n3, "run").await;                                     // repeat after the original's ack (key kept)
    let (r3, i3) = execution_when_ended(&t, &execution_id_of(&t, &n3, "run").await).await;
    let (r1, i1) = execution_when_ended(&t, &execution_id_of(&t, &n1, "run").await).await;
    assert_eq!(i1.iter().map(|x| (x.wake_id.as_str(), x.delivered)).collect::<Vec<_>>(), vec![(w.as_str(), true)]);   // the one intent
    assert!(i2.is_empty()); assert!(i3.is_empty());                          // no intent for a repeat
    for r in [r1, r2, r3] { assert_eq!(r.state, ExecutionState::Succeeded); } }   // every execution ends
#[tokio::test] async fn ack_timeout_sends_cancel_and_keeps_key() { // §10.2 step 4
    t.clock().advance(5.s() + 1.ms()); t.tick().await; assert_eq!(c.next().await.unwrap(), ServerNotification::Cancel { id: did });
    assert_eq!(wake_k(&t, &a1(), "k", p1()).await.unwrap().wake_id, wake_id); }
#[tokio::test] async fn ack_error_releases_key() {
    c.ack(ack_err(&did, "conflict")).await.unwrap(); assert_ne!(wake_k(&t, &a1(), "k", p1()).await.unwrap().wake_id, wake_id); }
#[tokio::test] async fn old_delivery_failure_does_not_release_replaced_key() { // Sol #11, review focus 1; moved from Task 3 (needs ack finalization)
    let w1 = hosted(&t, def("e1", "a1", 0), p1()).await.unwrap(); let d1 = t.target_next_wake().await["wakeDeliveryId"].clone();
    let w2 = hosted(&t, def("e1", "a1", 0), p2()).await.unwrap();          // replaces the key row; w1 still in flight
    t.target.session().ack(ack_err(&d1, "boom")).await.unwrap();            // w1 ends AckedError; its release names w1, a no-op
    assert_eq!(t.final_of(&w1.wake_id).await, WakeFinal::AckedError("boom".into()));
    let r = hosted(&t, def("e1", "a1", 0), p2()).await.unwrap(); assert!(r.repeated); assert_eq!(r.wake_id, w2.wake_id); }
#[tokio::test] async fn token_round_trip_links_publish_and_wake() { // §12.2; Sol #9
    let w = hosted_from_event(&t).await;                                    // hops 1, generation G (Task 2 setup)
    let tok = t.target_next_wake().await["traceToken"].as_str().unwrap().to_owned();
    let ev = t.target.session().publish(pub_with_token(&tok)).await.unwrap().event_id;
    let n = node_of(&t, &ev).await; assert_eq!(n.caused_by.as_deref(), Some(w.as_str())); assert_eq!(n.hops, Some(2)); assert_eq!(n.generation, node_of(&t, &w).await.generation);
    let w2 = t.target.session().wake(wp_tok(TARGET, "do.it", 1, ok(), &tok)).await.unwrap();       // own entry, with the token
    let m = node_of(&t, &w2.wake_id).await; assert_eq!(m.caused_by.as_deref(), Some(w.as_str())); assert_eq!(m.hops, Some(2));
    assert_eq!(m.presented_by.as_deref(), Some(TARGET)); assert_eq!(m.token, Some(TokenState::Valid)); assert!(w2.trace_warning.is_none()); }
#[tokio::test] async fn token_use_logged_for_new_repeat_and_refused_wakes() { // §12.2 per-use log, 00 "Trace codec"
    let a = t.target.session().wake(wp_tok_key(TARGET, "do.it", 1, ok(), &tok, "k")).await.unwrap();
    let b = t.target.session().wake(wp_tok_key(TARGET, "do.it", 1, ok(), &tok, "k")).await.unwrap(); assert!(b.repeated);
    let m = t.stranger.session().wake(wp_tok(TARGET, "nope", 1, ok(), &tok)).await.unwrap_err();
    assert_eq!(m, BusError::masked());                                       // a masked authorization refusal: the owner-only record has last_denial's real code
    let e = t.target.session().wake(wp_tok_key(TARGET, "do.it", 1, ok_other(), &tok, "k")).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidPayload);                           // the next refusal, at step 10 (Refusal::Keep, no denial in this turn): a last_denial
                                                                             // slot that survived the previous turn would log "unknown-entry" here (round 5)
    assert_eq!(t.stranger.session().wake(wp_tok(TARGET, "nope", 1, ok(), &tok)).await.unwrap_err(), BusError::masked());   // a fresh masked denial
    let big = t.stranger.session().wake(wp_tok(TARGET, "do.it", 1, payload_of_bytes(64 * 1024 + 1), &tok)).await.unwrap_err();
    assert_eq!(big.code, ErrorCode::TooLarge);                               // refused at step 0, before authorize runs: a slot cleared only by a later
                                                                             // authorize (not at the start of the turn) would still log "unknown-entry" (round 6)
    let uses = token_records(&t, &origin_trace_id).await;                  // kind "token", operation "wake"
    assert_eq!(uses.iter().map(|u| u.result.clone().unwrap()).collect::<Vec<_>>(),
        vec![json!({"nodeId": a.wake_id}), json!({"repeatOf": a.wake_id}), json!({"refused": "unknown-entry"}), json!({"refused": "invalid-payload"}),
             json!({"refused": "unknown-entry"}), json!({"refused": "too-large"})]);
    assert_eq!(uses[2].presented_by.as_deref(), Some(STRANGER)); assert_eq!(uses[3].presented_by.as_deref(), Some(TARGET));
    assert_eq!(uses[4].presented_by.as_deref(), Some(STRANGER)); assert_eq!(uses[5].presented_by.as_deref(), Some(STRANGER)); }
#[tokio::test] async fn tampered_token_starts_root_with_warning() { // §12.2: flip one byte of the tag of a real token issued under the node key
    let r = t.target.session().wake(wp_tok(TARGET, "do.it", 1, ok(), &flip_tag_byte(&real_token))).await.unwrap();
    assert_eq!(r.trace_warning, Some(TraceWarning::InvalidTraceToken)); let m = node_of(&t, &r.wake_id).await;
    assert_eq!(m.hops, Some(0)); assert!(m.caused_by.is_none()); assert_eq!(m.token, Some(TokenState::Forged)); }
#[tokio::test] async fn expired_token_starts_root_without_warning() { // §12.2 stale token
    /* wall clock + 24 h + 1 ms: root, no warning; node token Some(Stale), stale_parent == Some(StaleParent { trace_id: origin trace, node_id: origin wake }) */ }

// wake_api.rs (bkbus-api, over the wire)
#[tokio::test] async fn wire_wake_notification_shape() { // B.3: exact field set, JSON-RPC notification "wake"
    let (m, p) = client.next_notification(1.s()).await.unwrap(); assert_eq!(m, "wake");
    assert_eq!(keys(&p), set(["wakeDeliveryId","wakeId","entry","entryVersion","payload","source","timeoutMs","traceToken","idempotencyKey"])); }
#[tokio::test] async fn wire_ack_wake_id_returns_empty_object() { assert_eq!(client.call("ack", json!({"id": wake_id, "outcome":"ok"})).await.unwrap(), json!({})); }
#[tokio::test] async fn wire_serve_undeclared_entry_is_unknown_entry() {
    assert_eq!(client.call("serve", json!({"wakeEntries":[{"name":"nope","versions":[1]}]})).await.unwrap_err()["data"]["code"], "unknown-entry"); }
#[tokio::test] async fn wire_api_wake_masked_for_stranger() { /* a second paired participant without a grant: error object equals the masked triple */ }
#[tokio::test] async fn wire_wake_oversized_entry_version() { /* entryVersion 4294967296 (a RequestedVersion, 08b): a granted waker → schema-version-conflict; a stranger → the masked not-granted (-32010), the grant check first */ }
#[tokio::test] async fn wire_hosted_wake_dedup() { // section acceptance: same default key twice → one notification, second repeated
    let a = t.hosted_wake(&a1(), req(def("e1","a1",0), p1())).await.unwrap(); let b = t.hosted_wake(&a1(), req(def("e1","a1",0), p1())).await.unwrap();
    assert!(b.repeated); assert!(client.next_notification(1.s()).await.is_some()); assert!(client.next_notification(300.ms()).await.is_none()); let _ = a; }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features testing,dev-approval --test wake_deliver && cargo test -p bkbus-api --features testing,bkbus-core/dev-approval --test wake_api`. Expected: FAIL.
- [ ] **Step 3: Implement** the rest of `deliver.rs`. In-flight deliveries are keyed by `wakeDeliveryId` and record `conn`, `wake_id` and the ack deadline.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake delivery, serve and ack`.

### Task 5: Holding, re-offer, not-running, revocation, contract change

**Files:**
- Create: `crates/bkbus-core/src/wake/hold.rs`
- Test: `crates/bkbus-core/tests/wake_hold.rs`

**Interfaces (produced):**
- **Decision at acceptance.** A connection serves `bound.version` → send. Else the primary component is connected → hold (FIFO per participant, at most 32 held wakes counting re-offer-pending ones; the 33rd is `overloaded`, decided before the key and rate are recorded). Else → `not-running`, nothing recorded. This last branch is where the launch plan plugs in.
- **`on_conn_closed(ctx, conn, closed_at: Instant) -> TurnResult<()>`, ack deadline first (00 "Wake keys and the wake journal", round 3 #10; 00 "Command outcomes", round 6).** `closed_at` is the monotonic time the close first reached the actor; 07a passes the same value to every run of that close. For each delivery in flight on `conn`: if `closed_at ≥ ack_deadline`, final `AckTimeout` at once (key kept; no `Cancel`, the connection is gone) and never re-offered, even inside the 60 s window. Only an attempt still inside its 5 s deadline at `closed_at` goes on: if the entry's active contract hash no longer equals `bound.contract_hash`, final `ContractChanged` and the key released (test `close_after_contract_change_finals_contract_changed`); else, if `ctx.authorize(waker, Op::Wake ..)` now fails, final `Revoked`, key kept since the attempt was sent (test `close_after_revocation_finals_revoked`); else, if `ctx.now ≥ accepted_at + 60 s`, final `ConnectionLost` at once, key kept, no backlog slot (test `close_at_window_end_finals_connection_lost`: first sent at `t0 + 58 s`, closed at `t0 + 60 s` with no serving replacement); else, if another connection serves `bound.version`, it is re-offered at once through Task 4's send checks, with no backlog check (§10.2; test `immediate_reoffer_ignores_full_backlog`: 32 held wakes for entry B, an A wake's connection closes while a second connection serves A → delivered there); else, waiting for a serving connection, if the participant already has 32 held and re-offer-pending wakes, final `ConnectionLost` at once (the existing final: the attempt was sent, its connection is gone and it cannot wait for a re-offer; key kept; test `close_with_33_unacked_caps_reoffers`: 33 wakes sent to one connection, closed before their deadlines with no other serving → 32 re-offer pending, 1 `ConnectionLost`); otherwise it goes to the re-offer window below, and that window is checked against `ctx.now` when the re-offer happens (the Send re-check of Task 4), not against `closed_at`. Held wakes follow "Primary gone". **A rolled-back close is re-run (00 "Command outcomes", round 5).** If the close turn rolls back (a store error in this hook or a later part's), 07a keeps the close, keyed by connection ID, with its `closed_at`, and re-runs it at the next `Tick` until a turn commits it and the session is gone. 09's stage was dropped with the rollback, so the re-run starts from the pre-close state: each in-flight delivery is finalled or re-offered once, in the committing run. A retry that runs after the 5 s boundary still judges the ack deadline by the first arrival's `closed_at`, but the re-offer window is judged by `ctx.now` at the retry: past `accepted_at + 60 s` the delivery finals `ConnectionLost`, key kept (tests `close_retry_across_ack_deadline_judges_first_arrival`; `close_retry_past_reoffer_window_connection_lost`: accepted at `t0`, sent at `t0 + 58 s`, closed at `t0 + 59 s`, retried at `t0 + 64 s`).
- **A closed connection is dead at once (00 "Command outcomes", round 6).** 07a marks the connection dead in memory before its close turn runs, and the mark survives a rollback: no `ctx.sessions` lookup (`conns_of`, `serves_entry`) returns it. So between a rolled-back close and its retry, `choose_conn` never picks it: a fresh wake goes to another serving connection, is held, or is `not-running`, exactly as if the session were gone. 09 adds no dead-connection check of its own (test `rolled_back_close_is_retried_and_reoffers_once`). Its own record of the deliveries in flight on that connection stays until the committing run removes it.
- **Re-offer window (gap #19),** always `accepted_at + 60 s` (monotonic), for an attempt closed inside its ack deadline:
  - delivered at once at `t0`, connection closes at `t`: re-offered to another connection serving `bound.version` if the close turn (or its retry) runs before `t0 + 60 s` by `ctx.now`; if none serves yet, the wake waits (re-offer pending) until `t0 + 60 s` when a backlog slot is free, and otherwise finishes `ConnectionLost` at once (the close rule above); at the boundary or later, `ConnectionLost`, key kept;
  - held at `t0`, delivered at `t1`, connection closes at `t2`: same deadline `t0 + 60 s`, not `t1 + 60 s`;
  - connection closes at or after `t0 + 60 s`: `ConnectionLost` at once.
  An ack timeout is final (`AckTimeout`) and never re-offered. So every re-offer test closes the connection inside the attempt's 5 s ack deadline: at `t0 + 2 s` for a wake delivered at once, and, to isolate the 60 s window, delivery at `t0 + 58 s` with the close at `t0 + 60 s` or `t0 + 61 s` (round 4 #9).
- **Hold expiry:** a never-delivered held wake at `t0 + 60 s` → `HoldExpired`, key released.
- **Primary gone (gap #55):** when the participant's primary component is no longer connected and no open connection serves the held wake's bound entry version (a connected secondary that does not serve it does not count), never-delivered held wakes fail at once with `NotRunning`, key released (test `primary_gone_with_idle_secondary_fails_held`). Re-offer-pending wakes keep waiting for their window.
- `on_tick`: ack deadlines, hold and re-offer deadlines; window, key and journal pruning once a minute.
- Every hook below returns `TurnResult<()>` and finals through "Finality in `Wakes`" (Task 4). A hook reads the turn's stage, so a wake another hook already finalled in the same turn is gone and is never finalled twice.
- `on_paused`: every held or re-offer-pending wake is final `Revoked` (§11.6), key per the policy table.
- `on_grants_changed(ch)` (00 "Grant changes are target-specific"): for a `wake` grant whose change is `Revoked`, `Expired`, `Suspended` or `Deleted`, the held and re-offer-pending wakes of exactly that (waker, entry) → `Revoked` (key per the policy table). Other entries of the same waker are untouched. `Carried` changes nothing.
- `on_grantee_blocked(g)`: only for a change of `g`'s own state (disabled, suspended, removed, deleted): all of `g`'s held and re-offer-pending wakes → `Revoked`. Grant revocation and expiry never arrive here.
- `on_target_inactive(participant)`: the same for every waker's wakes to that participant.
- Deliveries awaiting `ack` are left alone by all four (§11.6: what has started may finish).
- `on_contract_change(participant, entry)`: held and re-offer-pending wakes whose `bound.contract_hash` is no longer the active one (or whose entry is gone) → `ContractChanged`, key released (a re-offer-pending wake too, though it was delivered once: §10.2 releases on a changed contract). A delivery awaiting `ack` is left to finish: it already reached a connection serving the bound version (gap #56). 07a calls this hook before the `on_grants_changed(Suspended("entry-contract"))` it causes, so those wakes are already final and the grant hook finds nothing of theirs to final as `Revoked` (round 3 #10).

- [ ] **Step 1: Write failing tests** (fixtures as Task 2; for the hold-cap test the entry has `maxPerHour: 100` and `a1` is its only grantee, so share 100 leaves headroom)
  - `held_wake_token_keeps_chain_names` (Sol 03 rounds 6–8): the waker is a listener invoked from an event, so the wake's chain is non-empty; the target's primary is connected but has not called `serve`, so the wake is held. Assert the chain's `chain_names` rows exist; jump the wall clock past acceptance + the longest token TTL and run `purge_chain_names`; assert the rows are gone. Within the 60 s monotonic hold, the primary serves the entry, the wake is delivered (its transaction keeps the record's names until the new token's expiry), and a publish with the delivered token derives a child whose `caused_by` is the wake ID, with the wake's trace ID and generation, the wake's hops + 1 and the chain names.

```rust
#[tokio::test] async fn no_connection_is_not_running_and_nothing_recorded() { // §10.2 step 2, last bullet
    assert_eq!(wake_k(&t, &a1(), "k", p1()).await.unwrap_err().code, ErrorCode::NotRunning);
    assert_eq!(rate_count_now(&t).await, 0); connect_and_serve(&t).await; assert!(!wake_k(&t, &a1(), "k", p1()).await.unwrap().repeated); }
#[tokio::test] async fn primary_not_serving_holds_then_delivers_in_order() { // delivery happens in on_served
    let ids = three_held_wakes(&t).await; assert!(ids.iter().all(|w| !w.delivered_now)); serve(&c).await;
    for id in ids { assert_eq!(c.next_wake().await.unwrap()["wakeId"], id.wake_id); } }
#[tokio::test] async fn replaced_wake_keeps_its_own_delivery_and_final() { // review focus 1; Sol round 2 #15; moved from Task 3 (needs the hold)
    // target's primary c connected but not serving: both wakes are held
    let w1 = hosted(&t, def("e1", "a1", 0), p1()).await.unwrap().wake_id;
    let w2 = hosted(&t, def("e1", "a1", 0), p2()).await.unwrap().wake_id;   // replaces the key row while w1 is held
    serve(&c).await; let d1 = c.next_wake().await.unwrap(); assert_eq!(d1["wakeId"], w1);
    assert_eq!(journal_state(&t, &w1).await, JournalState::Delivered);
    c.ack(ack_ok(&d1["wakeDeliveryId"])).await.unwrap();
    assert_eq!(journal_state(&t, &w1).await, JournalState::Final(WakeFinalKind::Acked));
    assert_eq!(t.final_of(&w1).await, WakeFinal::Acked);
    assert_eq!(key_row(&t, &a1(), "do.it", def("e1", "a1", 0)).await.unwrap().wake_id, w2); }
#[tokio::test] async fn serve_with_unknown_entry_delivers_nothing() { // on_serve validates before on_served delivers
    let id = held_wake(&t, &a1(), "k").await;
    assert_eq!(c.serve(serve_params(&[("do.it", &[1]), ("nope", &[1])])).await.unwrap_err().code, ErrorCode::UnknownEntry);
    assert!(c.try_next().is_none()); serve(&c).await; assert_eq!(c.next_wake().await.unwrap()["wakeId"], id); }
#[tokio::test] async fn thirty_third_held_wake_overloaded() { // §10.2 step 5, rate headroom (100/h)
    for i in 0..32 { wake_k(&t, &a1(), &format!("k{i}"), p1()).await.unwrap(); }
    assert_eq!(wake_k(&t, &a1(), "k32", p1()).await.unwrap_err().code, ErrorCode::Overloaded); assert_eq!(rate_count_now(&t).await, 32); }
#[tokio::test] async fn version_bound_connection_only() { // §10.2
    /* c serves do.it [1]; target registers do.it v2 with the same schema and doc (maxPerHour raised); a1's request is eligible and re-approved;
       wake bound to v2 is held; c gets nothing; c re-serves [2] → delivered with entryVersion 2 */ }
#[tokio::test] async fn recheck_before_send_contract_changed() { /* held; entry v2 registered before serve: final ContractChanged, key released, nothing sent */ }
#[tokio::test] async fn recheck_before_send_paused() { /* held; owner pauses; serve → nothing sent, final Revoked, key released */ }
#[tokio::test] async fn hold_expires_after_60s_and_releases_key() {
    t.clock().advance(60.s() + 1.ms()); t.tick().await; assert_eq!(t.final_of(&id).await, WakeFinal::HoldExpired);
    assert!(!wake_k(&t, &a1(), "k", p1()).await.unwrap().repeated); }
#[tokio::test] async fn reoffer_immediate_case() { // gap #19: W delivered at t0 on c1 as did1; c2 also serves do.it [1]
    t.clock().advance(2.s()); c1.close().await;                              // the close turn, inside the 5 s ack deadline and the 60 s window
    let p = c2.next_wake().await.unwrap(); assert_eq!(p["wakeId"], wake_id); assert_ne!(p["wakeDeliveryId"], did1);   // new delivery id, same wakeId
    assert_eq!(journal_state(&t, &wake_id).await, JournalState::Delivered);
    c2.ack(ack_ok(&p["wakeDeliveryId"])).await.unwrap(); assert_eq!(t.final_of(&wake_id).await, WakeFinal::Acked); }
#[tokio::test] async fn rolled_back_close_is_retried_and_reoffers_once() { // rounds 5 and 6: a close is kept and re-run until the session is gone
    // W delivered at t0 on c1 as did1; c2 also serves do.it [1]; c1 is the earlier connection, so choose_conn picks it while it lives
    t.hold_ticks().await;                                                    // no automatic Tick: only t.tick() re-runs the kept close
    t.clock().advance(2.s());                                                // inside did1's 5 s ack deadline and the 60 s window
    t.recording_part().fail_after_write("on_conn_closed");                 // one-shot; RecordingPart runs after Wakes, so 09's re-offer is rolled back too
    c1.close().await;                                                        // the close turn rolls back
    assert!(c2.try_next().is_none()); assert_eq!(journal_state(&t, &wake_id).await, JournalState::Delivered);
    // round 6: between the rollback and the retry, c1 is already dead to routing (07a's mark survives the rollback)
    let fresh = hosted(&t, KeySpec::None, p1()).await.unwrap(); assert!(fresh.delivered_now);
    let f = c2.next_wake().await.unwrap(); assert_eq!(f["wakeId"], fresh.wake_id);   // sent to the surviving c2, not to c1, the earliest
    assert_eq!(journal_state(&t, &fresh.wake_id).await, JournalState::Delivered);
    t.tick().await;                                                          // the kept close runs first, in its own turn, and commits
    let p = c2.next_wake().await.unwrap(); assert_eq!(p["wakeId"], wake_id); assert_ne!(p["wakeDeliveryId"], did1);
    t.tick().await; assert!(c2.try_next().is_none());                        // re-offered exactly once; the fresh wake was not re-offered
    assert_eq!(t.recording_part().calls().iter().filter(|h| h.starts_with("on_conn_closed")).count(), 2);   // the session is gone: no third run
    c2.ack(ack_ok(&p["wakeDeliveryId"])).await.unwrap(); assert_eq!(t.final_of(&wake_id).await, WakeFinal::Acked);
    c2.ack(ack_ok(&f["wakeDeliveryId"])).await.unwrap(); assert_eq!(t.final_of(&fresh.wake_id).await, WakeFinal::Acked); }
#[tokio::test] async fn close_retry_across_ack_deadline_judges_first_arrival() { // round 6: the deadline is judged at the close's first arrival
    // W (a1, key k) delivered at t0 on c1 as did1 (ack deadline t0+5s); c2 also serves do.it [1]
    t.hold_ticks().await;
    t.clock().advance(4950.ms());                                            // the close arrives at t0+4.95s, inside the ack deadline
    t.recording_part().fail_after_write("on_conn_closed");                 // one-shot: the first close turn rolls back
    c1.close().await;
    assert!(c2.try_next().is_none()); assert_eq!(journal_state(&t, &wake_id).await, JournalState::Delivered);
    t.clock().advance(100.ms());                                             // t0+5.05s: past did1's ack deadline
    t.recording_part().fail_after_write("on_conn_closed");                 // round 7: the first retry rolls back too
    t.tick().await;                                                          // the retry rolls back; the Tick's own on_tick then runs
    assert!(t.recording_part().wake_finals().iter().all(|f| f.0 != wake_id));   // the sweep skipped the dead connection: no AckTimeout
    assert!(c2.try_next().is_none()); assert_eq!(journal_state(&t, &wake_id).await, JournalState::Delivered);
    t.tick().await;                                                          // the kept close re-runs with closed_at = t0+4.95s, before the Tick's own deadline pass
    let p = c2.next_wake().await.unwrap(); assert_eq!(p["wakeId"], wake_id); assert_ne!(p["wakeDeliveryId"], did1);   // re-offered
    assert!(t.recording_part().wake_finals().iter().all(|f| f.0 != wake_id));   // never AckTimeout
    assert_eq!(journal_state(&t, &wake_id).await, JournalState::Delivered);
    c2.ack(ack_ok(&p["wakeDeliveryId"])).await.unwrap(); assert_eq!(t.final_of(&wake_id).await, WakeFinal::Acked); }
#[tokio::test] async fn reoffer_window_counts_from_acceptance_not_delivery() { // gap #19
    /* held at t0 (c1 and c2 connected, neither serving); c1 serves at t0+58s and gets did1; c2 serves at t0+59s;
       c1.close() at t0+61s, inside did1's ack deadline (t0+63s) → ConnectionLost at once, key kept; c2 gets nothing
       (a window counted from delivery would end at t0+118s and re-offer to c2) */ }
#[tokio::test] async fn reoffer_waits_for_a_serving_connection() { // gap #19: disconnected case
    /* delivered at t0; the only connection closes (close()) at t0+2s → re-offer pending; a new connection serves at t0+30s
       → re-offered with a new wakeDeliveryId; final Acked after its ack */ }
#[tokio::test] async fn close_at_window_end_is_connection_lost_at_once() {
    /* held at t0; c1 serves and gets it at t0+58s; c2 serves; c1.close() at exactly t0+60s (ack deadline t0+63s) → ConnectionLost at once,
       key kept, c2 gets nothing */ }
#[tokio::test] async fn close_after_ack_deadline_is_ack_timeout_not_reoffered() { // round 3 #10
    // W (a1, key k) delivered at t0 to c1 as did1; c2 also serves do.it [1]
    t.hold_ticks().await;                                                    // acknowledged: no automatic Tick after this boundary (round 4 #11)
    t.clock().advance(5.s() + 1.ms());                                       // past the ack deadline, inside the 60 s window, no tick
    c1.close().await;                                                        // the close turn checks the deadline first
    assert_eq!(t.final_of(&w).await, WakeFinal::AckTimeout);
    assert_eq!(journal_state(&t, &w).await, JournalState::Final(WakeFinalKind::AckTimeout));
    assert_eq!(key_row(&t, &a1(), "do.it", exp("k")).await.unwrap().wake_id, w);   // key kept
    assert!(c2.try_next().is_none()); t.tick().await; assert!(c2.try_next().is_none()); }   // never re-offered
#[tokio::test] async fn contract_change_finals_reoffer_pending_before_grant_suspension() { // round 3 #10: hook order
    // W (a1, key k) delivered at t0 to c, the only serving connection; c closes at t0+2s: W is re-offer pending
    t.target.reregister(manifest_with(|e| { e.version = 2; e.schema = task_schema_v2(); })).await.unwrap();   // suspends a1's grant
    assert_eq!(t.recording_part().wake_finals().iter().filter(|f| f.0 == w).cloned().collect::<Vec<_>>(), vec![(w.clone(), WakeFinal::ContractChanged)]);
    assert_eq!(journal_state(&t, &w).await, JournalState::Final(WakeFinalKind::ContractChanged));
    assert!(key_row(&t, &a1(), "do.it", exp("k")).await.is_none());         // key released, not kept as Revoked would
    let calls = t.recording_part().calls(); let i = calls.iter().position(|h| h.starts_with("on_contract_change")).unwrap();
    assert!(calls[i..].iter().any(|h| h.starts_with("on_grants_changed"))); }   // the grant hook ran after, and finalled nothing
#[tokio::test] async fn primary_disconnect_fails_held_with_not_running() { // gap #55, amendment of Task 0
    /* held (primary connected, not serving); primary closes → final NotRunning, key released */ }
#[tokio::test] async fn revoking_wake_grant_discards_that_entry_only() { // §11.6; 00 "Grant changes are target-specific"; Sol round 2 #10
    // W1 (a1 → do.it) delivered to c, awaiting ack; c re-serves no entries; W2 (a1 → do.it, key k2) and W3 (a1 → do.other, key k3) held
    t.node().revoke_grant(&wake_grant_id(&t, &a1(), "do.it")).await.unwrap();
    assert_eq!(t.final_of(&w2).await, WakeFinal::Revoked); assert!(key_row(&t, &a1(), "do.it", exp("k2")).await.is_none()); // key released
    c.ack(ack_ok(&d1)).await.unwrap(); assert_eq!(t.final_of(&w1).await, WakeFinal::Acked);   // in flight finishes
    serve(&c).await; assert_eq!(c.next_wake().await.unwrap()["wakeId"], w3);                    // other entry untouched
    assert!(t.recording_part().calls().iter().all(|h| !h.starts_with("on_grantee_blocked"))); }
#[tokio::test] async fn wake_grant_expiry_discards_that_entry_only() { // 00: expiry is handled like revocation, through on_grants_changed
    /* W2 (a1 → do.it) and W3 (a1 → do.other) held; set_grant_expiry on a1's do.it grant to now; tick → W2 Revoked, W3 still held, then delivered on serve */ }
#[tokio::test] async fn suspending_waker_discards_all_its_held() { // on_grantee_blocked: the grantee's own state
    /* W2 (a1 → do.it) and W3 (a1 → do.other) held; disable automation a1 → both Revoked, keys released */ }
#[tokio::test] async fn disabling_target_fails_held() { t.target.session().set_enabled(false).await.unwrap(); assert_eq!(t.final_of(&id).await, WakeFinal::Revoked); }
#[tokio::test] async fn pause_discards_held() { /* owner pause; tick → Revoked, key released */ }
#[tokio::test] async fn contract_change_fails_held_keeps_in_flight() { // §10.2, gap #56
    /* one held (bound v1), one in flight (bound v1); re-register v2 → held ContractChanged (key released), in-flight acks → Acked */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features testing,dev-approval --test wake_hold`. Expected: FAIL.
- [ ] **Step 3: Implement** `hold.rs`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: held wakes, re-offer window, revocation, contract change`.

### Task 6: Crash and graceful restart

**Files:**
- Modify: `crates/bkbus-core/src/wake/mod.rs` (`reconcile_at_start`, `shutdown`), `crates/bkbus-core/src/node.rs` (08b's `// hook: 09 Wakes::shutdown` line in `Node::shutdown`)
- Test: `crates/bkbus-core/tests/wake_restart.rs` (disk-backed: `TestNode::on_disk_with_wakes(dir)`, whose `restart()` drops the actor and the store **without** `shutdown` and reopens the database from the path, modelling a crash)

**Interfaces (produced):**
- `reconcile_at_start(ctx) -> TurnResult<()>`: calls 04's `reconcile_wakes_at_start()` once (no dependence on a graceful `shutdown`). That one store call finals every non-final journal row, keyed or keyless, as `LostInRestart`, and releases the key of each wake never delivered (`ever_delivered` false) whose key row still names it; a wake ever delivered keeps its key. 09 calls neither `journal_final` nor `release_wake_key` at start. The call returns the rows as they were before the change. For each, 09 sets the outcome `lost-in-restart` on the wake's original trace node (`ctx.trace.set_outcome(..)?`, never a second `log_node`) and calls `ctx.on_wake_final(wake_id, &LostInRestart)`; a store error aborts the start turn; 07a drains these into every part right after 09's `reconcile_at_start`, before 07c's runs. A second start finds nothing (gap #57 retired: keyless wakes are journalled too).
- `shutdown(ctx) -> TurnResult<()>`: the same rules for the live in-memory wakes through "Finality in `Wakes`" (never delivered → key released; delivered → key kept), `LostInRestart` for each, so the next start finds nothing to reconcile.

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test] async fn crash_releases_held_key() { // §10.2: held wakes do not survive a restart
    let id = held_wake(&t, &a1(), "k").await; t.restart().await;           // crash: no shutdown
    assert_eq!(t.final_of(&id).await, WakeFinal::LostInRestart); serve_target(&t).await;
    assert!(!wake_k(&t, &a1(), "k", p1()).await.unwrap().repeated); }
#[tokio::test] async fn crash_keeps_delivered_unacked_key() { // review focus 2
    let id = delivered_unacked(&t, &a1(), "k").await; t.restart().await; serve_target(&t).await;
    let r = wake_k(&t, &a1(), "k", p1()).await.unwrap(); assert_eq!(r.wake_id, id); assert!(r.repeated);
    assert!(t.target_next_wake_within(500.ms()).await.is_none()); }
#[tokio::test] async fn interrupted_send_keeps_key() { // 00 "Wake keys and the wake journal": Delivered committed, hand-off never happened
    /* target session whose receiver is dropped before the wake; crash restart; same key → repeated, original wakeId */ }
#[tokio::test] async fn replaced_key_then_crash_reconciles_both() { // review focus 2; Sol round 2 #15
    let w1 = delivered_unacked_default(&t, def("e1", "a1", 0), p1()).await;
    let w2 = delivered_unacked_default(&t, def("e1", "a1", 0), p2()).await;   // replaces the key row; w1 still in flight
    t.restart().await;
    let finals = t.recording_part().wake_finals();
    assert_eq!(finals.iter().filter(|f| f.0 == w1).count(), 1); assert_eq!(finals.iter().filter(|f| f.0 == w2).count(), 1);
    assert_eq!(t.final_of(&w1).await, WakeFinal::LostInRestart); assert_eq!(t.final_of(&w2).await, WakeFinal::LostInRestart);
    serve_target(&t).await; let r = hosted(&t, def("e1", "a1", 0), p2()).await.unwrap(); assert!(r.repeated); assert_eq!(r.wake_id, w2); } // w2's key kept
#[tokio::test] async fn keyless_wake_reconciled_after_crash() { // gap #57 retired
    let w = t.waker.session().wake(wp(TARGET, "do.it", 1, ok())).await.unwrap().wake_id;   // no idempotencyKey; delivered, not acked
    let before = node_of(&t, &w).await;                                       // read before the restart
    t.restart().await;
    assert_eq!(t.final_of(&w).await, WakeFinal::LostInRestart);
    let nodes = nodes_with_id(&t, &w).await; assert_eq!(nodes.len(), 1);     // round 3 #11: updated in place at reconciliation
    assert_eq!(nodes[0].outcome.as_deref(), Some("lost-in-restart"));
    assert_eq!((&nodes[0].caused_by, nodes[0].hops, &nodes[0].generation), (&before.caused_by, before.hops, &before.generation));
    assert_eq!(journal_state(&t, &w).await, JournalState::Final(WakeFinalKind::LostInRestart)); }
#[tokio::test] async fn action_wake_delivered_flags_survive_restart() { // 00 "Action delivery"; Sol round 2 #11
    // c serves do.it [1] only; a1's action handler calls act::wake on do.it (served: delivered in the accepting turn)
    // and on do.other (not served, primary connected: held); then c serves do.other too (delivered in a later turn)
    script_action_handler(&t, admit_wakes_end(&[("do.it", None, p1()), ("do.other", None, p1())]));
    let nid = action_notification(&t).await; t.activate_action(&nid, "run").await; let exec = execution_id_of(&t, &nid, "run").await;
    let w1 = c.next_wake().await.unwrap(); assert_eq!(w1["entry"], "do.it");
    assert_eq!(intents_when(&t, &exec, 2).await.len(), 2);                   // both wake calls recorded; the second is held
    serve_entries(&c, &[("do.it", &[1]), ("do.other", &[1])]).await;
    let w2 = c.next_wake().await.unwrap(); assert_eq!(w2["entry"], "do.other");
    t.restart().await;
    let (_, mut rows) = t.store().read(|r| r.action_execution(&exec)).unwrap().expect("execution row"); rows.sort_by_key(|w| w.ordinal);
    assert_eq!(rows.iter().map(|w| (w.ordinal, w.wake_id.as_str(), w.delivered)).collect::<Vec<_>>(),
        vec![(0, w1["wakeId"].as_str().unwrap(), true), (1, w2["wakeId"].as_str().unwrap(), true)]); }   // first from delivered_now, second from mark_action_wake_delivered
#[tokio::test] async fn windows_and_keys_survive_crash() { // §10.2
    for _ in 0..10 { wake(&t, &a1()).await.unwrap(); } t.restart().await; serve_target(&t).await;
    assert_eq!(wake(&t, &a1()).await.unwrap_err().code, ErrorCode::RateLimited); }
#[tokio::test] async fn forward_wall_jump_while_stopped_counts_as_elapsed() { // gap #18: the one accepted gap
    for _ in 0..10 { wake(&t, &a1()).await.unwrap(); } t.clock().jump_wall(2.hours()); t.restart().await; serve_target(&t).await; // a running node ignores the jump; the restart reads it
    assert!(wake(&t, &a1()).await.is_ok()); }
#[tokio::test] async fn reconcile_reports_each_final_once() { /* crash, restart, restart again: one LostInRestart per wake in the trace log and in on_wake_final */ }
#[tokio::test] async fn graceful_restart_matches_crash() { /* same scenarios with restart_graceful: same keys, same finals, reconcile finds nothing */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features testing,dev-approval --test wake_restart`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake crash and restart reconciliation`.

---

## Section acceptance

```bash
cargo xtask jsrt
cargo test -p bkbus-core --features testing,dev-approval --lib wake::
cargo test -p bkbus-core --features testing,dev-approval \
  --test wake_accept --test wake_limits --test wake_deliver --test wake_hold --test wake_restart
cargo test -p bkbus-api --features testing,bkbus-core/dev-approval --test wake_api
cargo clippy --workspace -- -D warnings
```

`cargo xtask jsrt` (05b) runs first: it builds the embedded JS runtime artifact that `bkbus-runtime` includes, which the workspace clippy compiles; without it a clean checkout fails.

The wire tests (`wake_api.rs`) show an automation's hosted wake reaching a paired `TestClient` that serves the entry over the real socket, and a repeat with the same default key being de-duplicated. Everything else runs on seeded sessions in `bkbus-core`.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-09.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/09-wake.md (read it, and the contracts
"Authorization", "Wake keys and the wake journal", "Trace contexts and tokens", "Command outcomes" and "Router parts
and hooks" in docs/plans/m1-core-slice/00-architecture.md) against docs/spec.md §10.1, §10.2, §11.5, §11.6, §12.2,
§12.3, §13.7 and Appendix B, plus the wake amendment the diff adds. Work read-only. Look for: steps 1-9 re-checked
outside ctx.authorize; a repetition check at wake acceptance; key release that does not name the wake_id; a state
change keyed by the key row instead of the wake_id; a wake without a journal row; a notification sent before the
Delivered state commits; mark_action_wake_delivered called before the intent row exists; restart behaviour that
depends on shutdown; rolling-window, retryAfterMs and clock-jump errors; ack binding and the ack deadline checked
in the ack turn; delivery in on_serve instead of on_served; held wakes discarded beyond the (waker, entry) of a
grant change; refusals that roll back the token-use record, or a masked code in it instead of the real one; re-offer
window arithmetic; a close past the ack deadline that re-offers; a rolled-back close whose re-run re-offers twice or leaves the
session serving; a close retry that judges ack deadlines at the retry time instead of the close's first arrival; a wake routed
to a connection whose close has reached the actor; a late ack that changes state; a re-offer-pending
wake finalled Revoked instead of ContractChanged; a final that appends a second trace node; a hook that swallows a
store error; a hook that returns Keep; a log_node, set_outcome or log_token_use error that is not propagated with ?;
a refusal code staged by 09 instead of read from ctx.last_denial(); a re-offer test whose close falls past the 5 s ack deadline;
a repeat reported with delivered_now; information leaks through error codes, messages or data. Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/09-sol.md`, then commit `09: address Sol review`.

## Handoff

Update `handoff.md`:
- the commit range;
- `WakeFinal` and its key policy; every wake has a journal row, and every final reaches `on_wake_final` once, including `LostInRestart` from `reconcile_at_start` for keyed, keyless and replaced wakes; 07c's action records consume it;
- `WakeAccepted.delivered_now` feeds 07c's intent insert; 09 calls `mark_action_wake_delivered` only for wakes delivered in a later turn; a repeat returns `repeated: true, delivered_now: false` and gets no intent;
- a final updates the wake's original trace node through `set_outcome`; there is one node per wake ID;
- every hook returns `TurnResult` and propagates store errors; hooks never keep (any hook `Refusal` rolls the turn back); trace writes are called with `?`; a close past the ack deadline finals `AckTimeout`; a close whose turn rolled back is re-run by 07a until the session is gone, and `on_conn_closed` starts again from the pre-close stage, judging ack deadlines at the close's first-arrival `closed_at` and the 60 s window at the re-offer; a closed connection is dead to routing from the moment its close reaches the actor; a late ack is a no-op;
- the API `Wake` arm logs a refused token use with `ctx.last_denial()`'s real code (07b's slot), else the public code;
- the delivered default-key format `"default:" + hex(SHA-512(..))` (136 characters); explicit keys are unrestricted up to 128;
- launch targets plug in at the `not-running` branch of the acceptance decision in `hold.rs` (launch plan);
- connection choice prefers the primary only through `choose_conn`; the integration test of a joined component comes with joins (M2);
- `TestNode::with_wakes` and `on_disk_with_wakes` build the harness with the real `Wakes`; 07c's `stub_wake_token` stays for its `StubWakes` tests;
- the gaps below, with their amendment status.

## Spec gaps (tracked in `spec-gaps.md`)

1. **#18 persisted windows vs the monotonic clock** (amendment by 07a): 09 uses 07a's `WindowClock` (`ctx.wnow_ms`) and `RollingWindow`.
2. **#19 re-offer window** (amendment in Task 0): from acceptance, three cases as in Task 5.
3. **#55 primary disconnects during a hold** (amendment in Task 0): never-delivered held wakes fail `not-running`.
4. **#56 contract change during an unacknowledged delivery** (implementation choice): the delivery finishes; only held and re-offer-pending wakes fail.
5. **#57 retired:** every wake, keyless included, has a journal row and is reconciled after a crash.
6. **#58 delivered default-key format** (amendment in Task 0): `"default:" + hex(SHA-512(canonical { causeId, listenerId, ordinal }))`, 136 characters, longer than any explicit key.
7. **#17 retired:** default and explicit keys live in a typed namespace; no prefix is reserved.
