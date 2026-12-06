# 09. Wake delivery

> **For agentic workers:** implement task by task. Read `handoff.md`, `00-architecture.md` (contracts "Authorization", "Contracts and versions", "Trace contexts and tokens", "Wake keys" and "Actor work boundary"), 07a's Interfaces (`RouterCtx`, `Effect`, `RouterPart`, `router/wake_port.rs`, extension points, `WindowClock`, `TestNode`), 07b's `TraceState`, `Op` and `Authorized`, 07c's `resolve_token` and `issue_token`, and this file. Steps use checkboxes (`- [ ]`).

**Goal:** wakes from participants (API `wake`) and from hosted code (`act::wake`) are accepted after `ctx.authorize`, de-duplicated, rate-limited, bound to the entry contract, delivered to a serving connection and acknowledged. They are held while the primary component is connected but not serving, and fail cleanly otherwise. Wake keys survive a crash with the right state.

**Crates:** `bkbus-core` (module `wake/`, plus the marked `// ext(09)` points of 07a and the `// hook: 09 Wakes::shutdown` line of 08b), tests in `bkbus-core/tests/` and `bkbus-api/tests/`. This unit adds no table and no store method (04 owns `wake_keys` and `window_events`).

**Spec:** §10.1, §10.2, §11.5, §11.6, §12.2, §13.7, Appendix B.2 (`wake`, `serve`, `ack`) and B.3 (`wake`, `cancel`).

**Prerequisites:** 07c and 08b merged. Note the unit's base commit with `git rev-parse HEAD`, for the review diff.

## Global constraints (from the spec, verbatim values)

- Payload ≤ 64 KiB. `idempotencyKey` ≤ 128 characters. `maxPerHour` ≤ 3 600 (checked at registration, 03) (§10.1, §10.2).
- Idempotency window 24 hours, scoped to (waker, `<participant>/<entry>`). Same key and payload (equal by RFC 8785) returns the original `wakeId`. Same key with a different payload is refused with `invalid-payload`. A **default key** (hosted caller, no explicit key) with a different payload is a new wake (§10.2).
- A key is released by an `ack` with `outcome: "error"`, by a failure for a changed contract, or by a wake never delivered to any connection (including held when the bus stopped, and a hold that expired). A wake delivered but not acknowledged keeps its key (§10.2).
- Default key for hosted callers: (causing event ID, or the action execution ID for a notification-action handler) + listener ID + ordinal of the call among the invocation's `wake` calls (§10.2).
- Delivery: a serving connection gets the wake; with several, the primary component if connected, otherwise the earliest connection. Each attempt has its own `wakeDeliveryId` bound to that connection. `ack` within 5 s (`timeoutMs: 5000`). If the connection closes before `ack`, the wake is offered to the next serving connection within the 60 s hold, then fails. Primary connected but not serving: hold up to 60 s for `serve`. Up to 32 held wakes per participant; beyond that, `overloaded`. No launch target (slice: everyone, 00): `not-running` unless a serving connection exists (§10.2).
- An accepted wake is bound to the entry version and contract hash active at acceptance. It is delivered only to a connection serving that version, and the grant and contract are re-checked just before delivery. If either changed, the wake fails and is recorded (§10.2).
- Rate (§13.7): the entry's `maxPerHour` in total, and each waker's share per hour as recorded on its grant (`wakeLimitPerHour`, computed by 07a at approval). The participant's own wakes count only against the total. Rolling 60-minute windows. Excess is `rate-limited` with `error.data.retryAfterMs`. Windows and idempotency keys persist across restarts. Held wakes don't.
- `ack` is accepted only from the connection the wake was sent to, for that exact pending attempt. A late `ack` for a cancelled, expired or already acknowledged ID returns `{}` and does nothing. The waker's `wakeId` is never accepted as an acknowledgement (B.2, §10.2).
- Wake notification (B.3): `wake({ wakeDeliveryId, wakeId, entry, entryVersion, payload, source: { participant, verified }, timeoutMs, traceToken, idempotencyKey? })`. For automations, `source.participant` is `owner/<id>` and `verified` is `true` (§5.2). In the slice every participant is unverified (00).
- §11.5 step 10: for a wake, idempotency comes first, so a repeated wake neither counts against `maxPerHour` nor is accepted after its grant was revoked (steps 1–9 still run before it).

## Review focus

1. **Release bound to `wake_id`.** A default-key wake W1 is replaced by W2 (same key, new payload); W1's later `ack` error must not free W2's row. Test in Task 3.
2. **Crash after the `Delivered` commit.** A disk-backed restart that bypasses `shutdown` keeps the key of a delivered (or interrupted-send) wake, releases held ones, and reports `LostInRestart` once. Tests in Task 6.
3. **A burst followed by evenly spaced wakes in the same hour** (§13.7 conformance). The rolling window refuses exactly the wakes that would make any 60-minute span exceed the limit, and a wall-clock jump in either direction neither re-admits nor holds back a wake (07a's `WindowClock`). Tests in Tasks 1 and 3.
4. **The re-offer window** (gap #19): measured from acceptance for the immediate, initially held and disconnected cases. Tests in Task 5.
5. **Error masking through the wake path.** An ungranted caller with an invalid payload, an unknown entry or an older version gets the masked `not-granted` (no message detail, no data); step 0 errors come before it. Tests in Task 2.
6. **An `ack` carrying the `wakeId` instead of the `wakeDeliveryId`**, or from another connection, returns `{}` and the delivery stays pending until its 5 s timeout. Tests in Task 4.

---

## Interfaces

### Consumed (00, 04, 07a–07c, 08b)

- **07a `router/wake_port.rs`:** `WakeRequest`, `KeySpec`, `WakeAccepted` (with `trace_warning`), `WakeFinal` (incl. `NotRunning`), `TraceParent` (`Root | Stale(TokenOrigin) | Token(TokenOrigin) | Node { node_id, ctx, names }`), `TokenOrigin`, the trait `WakePort` (`accept`), and `StubWakes`, which 09 replaces in `Node::start`.
- **07a `RouterPart`:** 09's `Wakes` implements `on_serve` (returns `Result<(), BusError>`), `on_ack`, `on_conn_closed`, `on_tick`, `on_paused`, `on_grantee_blocked`, `on_target_inactive`, `on_grants_changed`, `on_contract_change`, `reconcile_at_start`, `shutdown` and `finish_turn(committed)`. The router calls parts in the order Dispatch, Wakes, Actions; `on_ack` tries Wakes first and stops at the first `true`.
- **07a `RouterCtx`:** `tx`, `now` (monotonic, once per turn), `now_ms` (wall), `wnow_ms` (the `WindowClock` reading, gap #18), `limits`, `state` (the snapshot: `paused`, `participant`, `entry`, `grants_of`), `sessions` (lookups: `conns_of(participant)` in connection order, `info(conn)` with the component's `primary` flag, `serves_entry(conn, entry, version)`), `effects` (`Effect::Send { conn, n }` runs only after commit, and is cleared on rollback), `on_wake_final`. 07b adds `ctx.trace` and `ctx.authorize`.
- **07b:** `ctx.authorize(&Grantee, Op::Wake { participant, entry, entry_version, payload }) -> Result<Authorized, BusError>` (§11.5 steps 1–9, masking, the denial trace node; `Authorized { implicit, grant: Option<GrantView>, version }`); `ctx.trace.derive_child(effects, &TraceParent, Option<&ChainEntry>)` (hop limit), `chain_key`, `repetition_exceeded`, `log_node(tx, TraceRecord, now_ms)`.
- **07c:** `ctx.trace.resolve_token(tx, token, presenter, now_ms) -> (TraceParent, Option<TraceWarning>)` and `ctx.trace.issue_token(node_id, ctx, TokenKind::Wake, now_ms)` (24 h). 07c's `on_wake_started` and `on_wake_final` (action executions) are fed by the router from 09's results.
- **04 (`bkbus-store`):** the types `WakeScope`, `KeyName` (`Explicit(String) | Default { cause_id, listener_id, ordinal }`), `WakeKeyState` (`Accepted | Held | Delivered | Finished | Released`) and the methods `put_wake_key`, `set_wake_state` (→ `bool`), `release_wake_key(scope, key, wake_id)` (→ `bool`, no-op unless `wake_id` matches), `wake_key`, `reconcile_wake_keys_at_start() -> Vec<(wake_id, previous state)>`, `prune_wake_keys(before_ms)`, `window_add(bucket, 1, now)`, `window_sum`, `window_oldest(bucket, since)`, `window_prune`.
- **00:** `Grantee`, `ConnId`, `TraceContext`, `ChainEntry`, `TraceWarning`, `ServerNotification::{Wake(WakeDeliveryParams), Cancel { id }}`, `WakeParams`, `WakeResult`, `ServeParams`, `AckParams`, `BusError::masked()`, `TestClient` (08a, 08b).
- **Test harness (07a, 00):** `TestNode::{new, on_disk(dir) (restart = crash), restart, restart_graceful, participant, seeded_session, automation, approve_all, hosted_wake, fail_next_commit, tick, store, clock, fake, wakes_stub}`, `TestClock::{advance, jump_wall}`, `TestParticipant::{session, open_session, reregister}`, `Node::{revoke_grant, suspend_participant, pause}` (feature `testing`).

**Window clock (gap #18).** 09 uses `ctx.wnow_ms` for every rolling window and for the 24 h key expiry. 07a's `WindowClock` never runs backwards and ignores wall-clock jumps while the process runs; the only accepted gap is a forward wall jump while the bus is stopped, which counts as elapsed time.

### Wiring at extension points (09 edits only these lines of other units' files)

| Place | Change |
|---|---|
| `Node::start` (07a, `ext(09)`) | `wakes: Box<dyn WakePort>` becomes the real `Wakes` instead of `StubWakes` |
| `Wake` command arm (07a `router/mod.rs`, `ext(09)`) | `let (origin, warning) = ctx.trace.resolve_token(tx, p.trace_token, participant, now_ms)`; `WakeRequest { waker: Participant(id), entry_version: Some(p.entry_version), key: p.idempotency_key.map(Explicit).unwrap_or(None), origin, listener: None, .. }`; `wakes.accept`; set `trace_warning = warning` on success |
| `testing.rs` (07a, `ext(09)`) | `TestNode::with_wakes()` and `on_disk_with_wakes(dir)`: the same harness with the real `Wakes`; `new()` keeps `StubWakes` so 07b/07c tests stay unchanged |
| `Node::shutdown` (08b, `// hook: 09 Wakes::shutdown`) | call `Wakes::shutdown` through the router's part list |

The hosted path needs no change: 07b's `HostCall` arm already builds `WakeRequest { entry_version: None, key: Explicit(k) or Default { cause_id: event ID or action execution ID, listener_id, ordinal }, origin: TraceParent::Node { .. }, listener: Some(ChainEntry) }` and calls `wakes.accept`. 07c's `stub_wake_token` stays for its own tests on `StubWakes`.

The waker's result (the API reply or the `HostReply`) is completed only after the command's transaction commits. 09 stages every in-memory change (held queues, in-flight deliveries, timers) during a call and applies it in `finish_turn(true)`; `finish_turn(false)` drops it, so a rolled-back acceptance leaves no wake behind and, because `Effects` are cleared on rollback, sends nothing.

### Produced (`crates/bkbus-core/src/wake/`)

`pub(crate) struct Wakes`, implementing `WakePort` and `RouterPart`. Internal (`pub(crate)`):

```rust
pub(crate) struct Bound { pub version: u32, pub contract_hash: Hash }        // active at acceptance
pub(crate) struct WakeRec { wake_id, waker: Grantee, participant, entry, req_entry_version: Option<u32>, payload: Value,
    key: Option<(WakeScope, KeyName)>, bound: Bound, ctx: TraceContext, accepted_at: Instant,
    ever_delivered: bool, state: Held | ReofferPending | InFlight { delivery_id, conn, ack_deadline: Instant } }
pub(crate) fn render_key(k: &KeySpec) -> Option<String>;   // the delivered idempotencyKey
pub(crate) fn choose_conn(conns: &[(ConnId, bool /* primary */, bool /* serves bound version */)]) -> Option<ConnId>;  // built from ctx.sessions
```

`render_key`: an explicit key is passed as given. A default key is passed as `"default:" + b64url(sha256(canonical({"causeId", "listenerId", "ordinal"})))`, stable across retries and without revealing the causing event or action ID to the recipient (§7.2). Stored keys stay typed (`KeyName::Default` in its own columns), so no explicit key is reserved or refused.

**Key policy at finality** (one table, used by every path):

| Final | Key |
|---|---|
| `Acked`, `AckTimeout`, `ConnectionLost` | kept (`Finished`) |
| `AckedError`, `ContractChanged` | released |
| `HoldExpired`, `NotRunning` | released (never delivered) |
| `Revoked`, `LostInRestart` | released if never delivered, else kept (`Finished`) |

Every release calls `release_wake_key(scope, key, wake_id)`, a no-op unless the row still belongs to that `wake_id`. A final also writes the outcome to the wake's trace node (`log_node`, kind `wake`, record `{ outcome }`).

---

### Task 0: Amendment for gap #19 and the primary-disconnect row

**Files:**
- Create: `docs/amendments/NNNN-wake-reoffer-window.md` (the next free number; follow `docs/amendments/README.md`)

The amendment states, for §10.2 step 1: the 60 s re-offer window is measured from acceptance, for a wake delivered at once, for one first held and then delivered, and for one whose connection closed while no other connection served (it waits for a serving connection until the window ends, then fails `ConnectionLost`, key kept). It also states the new gap row "primary disconnects during a hold": a never-delivered held wake fails with `not-running` (key released) when the participant's primary component disconnects and no serving connection remains, since the hold of step 1 needs the primary connected and a participant without a launch target cannot be woken while not running. Gap #18's amendment (window clock) is written by 07a, which hits it first; 09 implements it.

- [ ] **Step 1:** write the amendment from the rows of `spec-gaps.md`. Sol reviews it with the unit.
- [ ] **Step 2: Commit** `09: amendment for the wake re-offer window`.

### Task 1: Wake keys and rate windows over the store

**Files:**
- Create: `crates/bkbus-core/src/wake/store.rs`
- Test: unit tests in `crates/bkbus-core/src/wake/store.rs` (`#[cfg(test)] mod tests`, because the helpers are `pub(crate)`), on `Store::open_in_memory(Box::new(PlainSealer))`, times passed directly

**Interfaces (produced, `pub(crate)`, times are window-clock ms):**
- `key_get(tx, scope, key: &KeyName, now_ms) -> Result<Option<WakeKeyRow>>`: 04's `wake_key`, treating a `Released` row or one accepted more than 24 h ago as absent.
- `key_put(tx, scope, key, wake_id, payload_hash, now_ms)`: 04's `put_wake_key` (replaces any row of that scope and key, state `Accepted`), then `set_wake_state` to `Held` or `Delivered` in the same transaction.
- `key_finish(tx, scope, key, wake_id, outcome: &WakeFinal, ever_delivered: bool)`: applies the key policy table (release or `Finished`), always naming `wake_id`.
- `rate_record(tx, target: &str, waker: &str, own: bool, now_ms)`: `window_add` (weight 1) on `wake:<target>` and, unless `own`, on `wake:<target>|<waker>`.
- `rate_count(tx, target, waker: Option<&str>, now_ms) -> Result<(u32, Option<i64> /* oldest */)>` over `(now_ms - 3_600_000, now_ms]`.
- `prune(tx, now_ms)`: `window_prune` for `wake:` buckets older than 60 min (called from `on_tick` once a minute). Key rows older than 24 h are ignored by `key_get` and pruned in the same pass with 04's `prune_wake_keys(before_ms)`.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn key_expires_after_24h() { // §10.2
    key_put(&mut tx, &scope("owner/a1", "p/e"), &exp("k"), "w1", h(1), T0).unwrap();
    assert!(key_get(&tx, &scope("owner/a1", "p/e"), &exp("k"), T0 + 24 * HOUR).unwrap().is_some());
    assert!(key_get(&tx, &scope("owner/a1", "p/e"), &exp("k"), T0 + 24 * HOUR + 1).unwrap().is_none()); }
#[test] fn key_scope_is_waker_and_target() { /* put for owner/a1; get for owner/a2 → None; get for p/other → None */ }
#[test] fn explicit_and_default_keys_never_collide() { // typed namespace, gap #17 retired
    key_put(&mut tx, &s, &KeyName::Default { cause_id: "e1".into(), listener_id: "a1".into(), ordinal: 0 }, "w1", h(1), T0).unwrap();
    assert!(key_get(&tx, &s, &exp("~e1/a1/0"), T0).unwrap().is_none());
    assert!(key_get(&tx, &s, &exp("default:e1"), T0).unwrap().is_none()); }
#[test] fn release_names_wake_id() { // 00 "Wake keys"
    key_put(&mut tx, &s, &k, "w1", h(1), T0).unwrap(); key_put(&mut tx, &s, &k, "w2", h(2), T0 + 1).unwrap();
    key_finish(&mut tx, &s, &k, "w1", &WakeFinal::AckedError("x".into()), true).unwrap();
    assert_eq!(key_get(&tx, &s, &k, T0 + 2).unwrap().unwrap().wake_id, "w2"); }
#[test] fn finality_policy_table() { /* each WakeFinal × ever_delivered → released or Finished, per the table above */ }
#[test] fn rate_window_is_rolling_60_min() { // §13.7
    for i in 0..3 { rate_record(&mut tx, "p/e", "owner/a1", false, T0 + i * MINUTE).unwrap(); }
    assert_eq!(rate_count(&tx, "p/e", Some("owner/a1"), T0 + 60 * MINUTE).unwrap().0, 2); }
#[test] fn own_wakes_count_only_in_total() {
    rate_record(&mut tx, "p/e", "p", true, T0).unwrap();
    assert_eq!(rate_count(&tx, "p/e", None, T0).unwrap().0, 1);
    assert_eq!(rate_count(&tx, "p/e", Some("p"), T0).unwrap().0, 0); }
#[test] fn render_default_key_is_stable_and_opaque() {
    let a = render_key(&def("01HEVENT", "lupe-mail", 0)).unwrap();
    assert_eq!(a, render_key(&def("01HEVENT", "lupe-mail", 0)).unwrap()); assert!(!a.contains("01HEVENT"));
    assert_ne!(a, render_key(&def("01HEVENT", "lupe-mail", 1)).unwrap()); assert!(a.len() <= 128); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features testing,dev-approval --lib wake::store`. Expected: FAIL.
- [ ] **Step 3: Implement** the helpers. Survival across a crash is tested in Task 6.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake key and rate helpers over the store`.

### Task 2: Acceptance order and the trace node

**Files:**
- Create: `crates/bkbus-core/src/wake/mod.rs` (`Wakes`: `WakePort` and `RouterPart`, `finish_turn` staging), `crates/bkbus-core/src/wake/accept.rs`, `crates/bkbus-core/src/wake/deliver.rs` (first form), `crates/bkbus-core/tests/common/wake.rs` (fixtures and helpers shared by the `wake_*` tests)
- Modify (at `ext(09)` only): `crates/bkbus-core/src/node.rs` (`Node::start` sets the real `Wakes`), `crates/bkbus-core/src/router/mod.rs` (the `Wake` arm: `resolve_token`, `WakeRequest`, `trace_warning`), `crates/bkbus-core/src/testing.rs` (`with_wakes`, `on_disk_with_wakes`)
- Test: `crates/bkbus-core/tests/wake_accept.rs`; unit test of `choose_conn` in `deliver.rs`

**Interfaces (produced):** `WakePort::accept` runs, in order:
- **Step 0 (caller limits, before `authorize`).** `serialized_len(payload) > 65_536` → `too-large`. An explicit key over 128 characters (Unicode scalar values) → `invalid-payload`. §13.7 has no per-waker request rate for wakes, so nothing else applies here; a hosted call has already passed 07b's invocation budget.
- **Steps 1–9.** `ctx.authorize(&req.waker, Op::Wake { participant, entry, entry_version: req.entry_version, payload })`. It owns paused, caller and target state, existence, implicit right, `wakeableBy`, the grant with its entry contract, the version rule of §10.1 (07b) and schema validation, and masks the error. 09 checks none of these itself. The `Err` is returned as is.
- **Step 10 (09).** (a) idempotency (Task 3); (b) `maxPerHour` total, then the waker's share (Task 3); (c) `ctx.trace.derive_child(ctx.effects, &req.origin, req.listener.as_ref())` for the wake node (hop limit), and for a hosted wake `repetition_exceeded` (§12.3); (d) delivery decision: send if a connection serves the bound version, else `not-running` (this task, with the send of Task 4 in its first form: `on_serve` recording served sets, `choose_conn`, the `Delivered` commit and the queued notification); Task 5 adds the hold branch and `overloaded`. Only when all pass: record the rate entries and the key, bind `Bound` from `ctx.state.entry(..)` (active version and contract hash), write the trace node, stage the record.
- **Trace node.** `log_node`, kind `wake`, ID = wake ID, the derived context, target, waker; no payload (§12.4). For an API wake, `origin` is what `resolve_token` returned (`Root`, `Stale`, or `Token(origin)`, with the presenter); for a hosted wake, `TraceParent::Node` with the listener appended to the chain. 07b's `derive_child` gives hops = parent hops + 1, generation inherited, `caused_by` = the parent node's ID; `Root` and `Stale` start a new trace.

Fixtures (`tests/common/wake.rs`): participant `com.example.src` publishing topic `ping`; participant `com.example.target` with entry `do.it` v1 (`maxPerHour: 20`, `wakeableBy: granted`, schema `{taskId: string}` required); participant `com.example.waker` whose manifest requests `wake com.example.target/do.it`; participant `com.example.stranger` with no request; automations `a1` (dispatch listener `relay` on `ping`, a `FakeBackend` script that plays `act::wake` host calls) and `a2`, both requesting the same wake. Each test approves only the grantees it names (`TestNode::approve_all(&g)`), so `n` in the share formula is what the test says (two automations: shares of 10). Every `wake_*` test builds its node with `TestNode::with_wakes()` (Task 6: `on_disk_with_wakes(dir)`). The target is a session of `TestNode::participant(..)` serving `do.it [1]` unless a test says otherwise. Each limit test raises the other limits so it fails for the limit it names.

- [ ] **Step 1: Write failing tests**

```rust
// deliver.rs unit test: joined components arrive in M2, so the primary preference is tested here
#[test] fn choose_conn_prefers_primary_then_earliest() { // §10.2
    assert_eq!(choose_conn(&[(c(1), false, true), (c(2), true, true)]), Some(c(2)));
    assert_eq!(choose_conn(&[(c(1), true, false), (c(2), true, true), (c(3), true, true)]), Some(c(2)));
    assert_eq!(choose_conn(&[(c(1), true, false)]), None); }

// wake_accept.rs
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
#[tokio::test] async fn older_version_accepted_after_reapproval() { // §10.1; Sol #17
    // v2 raises maxPerHour 20 → 40 (a contract change: version 2, schema and doc unchanged)
    t.target.reregister(manifest_with(|e| { e.version = 2; e.max_per_hour = 40; })).await.unwrap();
    assert_eq!(t.waker.session().wake(wp(TARGET, "do.it", 1, ok())).await.unwrap_err().code, ErrorCode::NotGranted); // suspended
    t.approve_all(&waker_grantee()).await;                                    // re-approval against the v2 contract
    let w = t.waker.session().wake(wp(TARGET, "do.it", 1, ok())).await.unwrap(); // v1: same schema and doc hash
    let p = t.target_next_wake().await; assert_eq!(p["wakeId"], w.wake_id); assert_eq!(p["entryVersion"], 2); } // bound to v2; target serves [1, 2]
#[tokio::test] async fn older_version_with_changed_schema_conflicts() { // §10.1
    /* v2 changes the schema, re-approved; wake naming v1 → SchemaVersionConflict (granted caller, not masked) */ }
#[tokio::test] async fn lowered_max_per_hour_keeps_grant() { // §10.1 narrowing
    t.target.reregister(manifest_with(|e| e.max_per_hour = 10)).await.unwrap();   // same version
    assert!(t.hosted_wake(&a1(), req(KeySpec::None, ok())).await.is_ok()); }
#[tokio::test] async fn wakeable_by_tightened_is_policy_forbids_for_suspended_holder() { // §11.5 step 6, not masked: a suspended grant counts
    /* v2 sets wakeableBy: automations; participant waker (suspended grant) → PolicyForbids; stranger → masked */ }
#[tokio::test] async fn repeat_after_revocation_is_not_granted() { // §11.5 step 10: authorize precedes idempotency
    let w = t.hosted_wake(&a1(), req(exp("k"), ok())).await.unwrap(); t.node().revoke_grant(&wake_grant_id(&t, &a1())).await.unwrap();
    assert_eq!(t.hosted_wake(&a1(), req(exp("k"), ok())).await.unwrap_err().code, ErrorCode::NotGranted); let _ = w; }
#[tokio::test] async fn hosted_wake_trace_node_from_event() { // §12.1, §12.2; Sol #9
    // src publishes ping (root: hops 0, generation G); a1's dispatch listener "relay" is a FakeBackend script that calls act::wake once
    let ev = t.src.session().publish(ping()).await.unwrap().event_id; let w = t.wait_wake_accepted().await;
    let n = t.node.dev_trace(&w).await.into_iter().find(|n| n.node_id == w).unwrap();
    assert_eq!(n.caused_by.as_deref(), Some(ev.as_str())); assert_eq!(n.hops, 1);
    assert_eq!(n.generation, node_of(&t, &ev).await.generation); assert_eq!(n.chain, vec![("owner/a1".into(), "relay".into())]);
    assert!(n.payload.is_none()); }                                         // §12.4
#[tokio::test] async fn hosted_default_keys_use_event_listener_ordinal() { // §10.2
    /* the "relay" script calls act::wake twice without keys: two wakes, delivered idempotencyKey = render_key(Default { event, "relay", 0 }) and (.., 1) */ }
#[tokio::test] async fn commit_failure_returns_error_and_leaves_nothing() { // 00 "Wake keys": result after commit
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
- `check_key(ctx, scope, key: &KeySpec, payload: &Value) -> Result<KeyCheck, BusError>`, `KeyCheck = Repeat(wake_id) | New`. A live row with an equal `canonical_hash(payload)` is a repeat: `accept` returns `WakeAccepted { wake_id, repeated: true }` without counting, delivering or staging anything. An explicit key with a different payload is `invalid-payload`. A default key with a different payload is `New` and its `key_put` replaces the row (the older wake keeps running; its release is a no-op because it names its own `wake_id`). `KeySpec::None` is always `New` and writes no row.
- `check_rate(ctx, target, waker, own: bool, max_per_hour: u32, share: Option<u32>) -> Result<(), BusError>`: the total first, then the share (`None` when `own`). `retryAfterMs` = the largest, over the exceeded windows, of `oldest + 3_600_000 - now_ms` (at least 1).
- `effective_share(authorized: &Authorized, current_max_per_hour: u32) -> u32` = `min(grant.wake_limit_per_hour, current_max_per_hour)`. The share at approval (`max(1, maxPerHour / n)`) and the update of the other grants' shares are 07a's.

- [ ] **Step 1: Write failing tests**

```rust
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
    assert_ne!(a.wake_id, b.wake_id); }
#[tokio::test] async fn old_delivery_failure_does_not_release_replaced_key() { // Sol #11, review focus 1
    let w1 = hosted(&t, def("e1", "a1", 0), p1()).await.unwrap(); let d1 = t.target_next_wake().await["wakeDeliveryId"].clone();
    let w2 = hosted(&t, def("e1", "a1", 0), p2()).await.unwrap();          // replaces the row; w1 still in flight
    t.target.session().ack(ack_err(&d1, "boom")).await.unwrap();            // w1 ends AckedError
    let r = hosted(&t, def("e1", "a1", 0), p2()).await.unwrap(); assert!(r.repeated); assert_eq!(r.wake_id, w2.wake_id); let _ = w1; }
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
- [ ] **Step 3: Implement** in the step 10 order of Task 2. `rate_record` and `key_put` happen only after the delivery decision accepts the wake, in the acceptance transaction.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake idempotency keys and rate limits`.

### Task 4: Delivery, serve and ack

**Files:**
- Modify: `crates/bkbus-core/src/wake/deliver.rs` (re-check, ack, timeouts, close)
- Test: `crates/bkbus-core/tests/wake_deliver.rs` (seeded sessions), `crates/bkbus-api/tests/wake_api.rs` (over the real socket: `ApiServer::start(t.node.clone(), ..)` on a temp socket, `TestClient` paired over the wire with 08b's pairing (`pair_until_code`, `Node::confirm_pairing`, `pair_confirm`), then 08b's session routing for `register`, `serve`, `wake` and `ack`)

**Interfaces (produced):**
- `on_serve(ctx, conn, participant, &ServeParams)`: validates every `wakeEntries` name against the participant's declared entries first; an undeclared one is `unknown-entry` and nothing changes (the hook returns `Result<(), BusError>`, and 07a's `serve` handler stores the served set and `notificationActions` in `Sessions` only after every part returns `Ok`). Otherwise it tries delivery of held wakes in acceptance order, reading this connection's versions from `p` and other connections' from `ctx.sessions.serves_entry`.
- **Send** (initial, after a hold, and each re-offer; Task 5 adds the last two), in one actor turn:
  1. **Re-check** (00 "Wake keys"): the entry's active contract hash equals `bound.contract_hash` (else final `ContractChanged`); `ctx.authorize(waker, Op::Wake { .., entry_version: req_entry_version, payload })` succeeds (else `Revoked`: pause, inactive caller or target, revoked, suspended or expired grant); `now < accepted_at + 60 s` for a held or re-offered wake (else the hold or re-offer final).
  2. Pick the connection with `choose_conn` among connections serving `bound.version`.
  3. New `wakeDeliveryId` (ULID); `set_wake_state(.., Delivered)` in the command's transaction (for a wake with a key).
  4. `ctx.effects.push(Effect::Send { conn, n: ServerNotification::Wake(WakeDeliveryParams { wake_delivery_id, wake_id, entry, entry_version: bound.version, payload, source, timeout_ms: 5000, trace_token, idempotency_key: render_key(..) }) })`, run only after the commit. `trace_token = ctx.trace.issue_token(&wake_id, &wake_ctx, TokenKind::Wake, ctx.now_ms)`: its origin is the wake node itself, so work started from it gets `caused_by = wake_id` and `hops = wake hops + 1` (§12.2).
- **Interrupted send.** Once `Delivered` is committed the key is kept, whatever happens to the hand-off. If the connection is already gone when the queued notification is handed over, the session close (`on_conn_closed`) treats it like a close before `ack`.
- `on_ack(conn, p) -> bool`: `true` only when `p.id` is a pending wake delivery sent to `conn`. `"ok"` → `Acked`; `"error"` → `AckedError(sanitize_display(error, 1024))`, key released. Any other ID (the `wakeId`, an action attempt, a finished or foreign delivery) → `false`; the caller then tries 07c's actions, and the reply is `{}` either way.
- Ack deadline 5 s (monotonic): final `AckTimeout`, `Cancel { id: wakeDeliveryId }` to that connection, key kept.

- [ ] **Step 1: Write failing tests**

```rust
// wake_deliver.rs (bkbus-core, seeded sessions)
#[tokio::test] async fn delivered_after_commit_with_bound_fields() { // §10.2, B.3
    let w = hosted(&t, def("e1", "a1", 0), p1()).await.unwrap(); let p = t.target_next_wake().await;
    assert_eq!(p["wakeId"], w.wake_id); assert_ne!(p["wakeDeliveryId"], p["wakeId"]); assert_eq!(p["entryVersion"], 1);
    assert_eq!(p["source"], json!({"participant":"owner/a1","verified":true})); assert_eq!(p["timeoutMs"], 5000);
    assert_eq!(p["idempotencyKey"], render_key(&def("e1", "a1", 0)).unwrap());
    assert_eq!(key_state(&t, &w).await, WakeKeyState::Delivered); }
#[tokio::test] async fn api_waker_source_is_unverified_participant() { /* waker participant: source {participant: "com.example.waker", verified: false}, no idempotencyKey */ }
#[tokio::test] async fn earliest_serving_connection_of_primary() { // two connections of the primary key; joined components are M2
    let c1 = t.target.open_session().await; let c2 = t.target.open_session().await; serve(&c2).await; serve(&c1).await;
    hosted(&t, KeySpec::None, p1()).await.unwrap(); assert!(c1.next_wake().await.is_some()); assert!(c2.try_next().is_none()); }
#[tokio::test] async fn ack_with_wake_id_is_noop() { // B.2
    assert!(t.target.session().ack(ack_ok(&wake_id)).await.is_ok());
    t.clock().advance(5.s() + 1.ms()); t.tick().await; assert_eq!(t.final_of(&wake_id).await, WakeFinal::AckTimeout); }
#[tokio::test] async fn ack_from_other_connection_is_noop() { /* c1 got delivery d; c2 (same key) acks d: Ok({}) and d stays pending */ }
#[tokio::test] async fn ack_timeout_sends_cancel_and_keeps_key() { // §10.2 step 4
    t.clock().advance(5.s() + 1.ms()); t.tick().await; assert_eq!(c.next().await.unwrap(), ServerNotification::Cancel { id: did });
    assert_eq!(wake_k(&t, &a1(), "k", p1()).await.unwrap().wake_id, wake_id); }
#[tokio::test] async fn ack_error_releases_key() {
    c.ack(ack_err(&did, "conflict")).await.unwrap(); assert_ne!(wake_k(&t, &a1(), "k", p1()).await.unwrap().wake_id, wake_id); }
#[tokio::test] async fn token_round_trip_links_publish_and_wake() { // §12.2; Sol #9
    let w = hosted_from_event(&t).await;                                    // hops 1, generation G (Task 2 setup)
    let tok = t.target_next_wake().await["traceToken"].as_str().unwrap().to_owned();
    let ev = t.target.session().publish(pub_with_token(&tok)).await.unwrap().event_id;
    let n = node_of(&t, &ev).await; assert_eq!(n.caused_by.as_deref(), Some(w.as_str())); assert_eq!(n.hops, 2); assert_eq!(n.generation, gen_of(&t, &w).await);
    let w2 = t.target.session().wake(wp_tok(TARGET, "do.it", 1, ok(), &tok)).await.unwrap();       // own entry, with the token
    let m = node_of(&t, &w2.wake_id).await; assert_eq!(m.caused_by.as_deref(), Some(w.as_str())); assert_eq!(m.hops, 2);
    assert_eq!(m.presenter.as_deref(), Some(TARGET)); assert!(w2.trace_warning.is_none()); }
#[tokio::test] async fn tampered_token_starts_root_with_warning() { // §12.2: flip one byte of a real token issued under the node key
    let r = t.target.session().wake(wp_tok(TARGET, "do.it", 1, ok(), &flip_byte(&real_token))).await.unwrap();
    assert_eq!(r.trace_warning, Some(TraceWarning::InvalidTraceToken)); let m = node_of(&t, &r.wake_id).await;
    assert_eq!(m.hops, 0); assert!(m.caused_by.is_none()); }
#[tokio::test] async fn expired_token_starts_root_without_warning() { /* wall clock + 24 h + 1 ms: root, no warning, stale-parent link in the trace log */ }

// wake_api.rs (bkbus-api, over the wire)
#[tokio::test] async fn wire_wake_notification_shape() { // B.3: exact field set, JSON-RPC notification "wake"
    let (m, p) = client.next_notification(1.s()).await.unwrap(); assert_eq!(m, "wake");
    assert_eq!(keys(&p), set(["wakeDeliveryId","wakeId","entry","entryVersion","payload","source","timeoutMs","traceToken","idempotencyKey"])); }
#[tokio::test] async fn wire_ack_wake_id_returns_empty_object() { assert_eq!(client.call("ack", json!({"id": wake_id, "outcome":"ok"})).await.unwrap(), json!({})); }
#[tokio::test] async fn wire_serve_undeclared_entry_is_unknown_entry() {
    assert_eq!(client.call("serve", json!({"wakeEntries":[{"name":"nope","versions":[1]}]})).await.unwrap_err()["data"]["code"], "unknown-entry"); }
#[tokio::test] async fn wire_api_wake_masked_for_stranger() { /* a second paired participant without a grant: error object equals the masked triple */ }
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
- **Re-offer window (gap #19),** always `accepted_at + 60 s` (monotonic):
  - delivered at once at `t0`, connection closes at `t`: re-offered to another connection serving `bound.version` if `t < t0 + 60 s`; if none serves yet, the wake waits (re-offer pending) until `t0 + 60 s`, then `ConnectionLost`, key kept;
  - held at `t0`, delivered at `t1`, connection closes at `t2`: same deadline `t0 + 60 s`, not `t1 + 60 s`;
  - connection closes at or after `t0 + 60 s`: `ConnectionLost` at once.
  An ack timeout is final (`AckTimeout`) and never re-offered.
- **Hold expiry:** a never-delivered held wake at `t0 + 60 s` → `HoldExpired`, key released.
- **Primary gone (new gap row "primary disconnects during a hold"):** when the participant has no open connection left, never-delivered held wakes fail at once with `NotRunning`, key released. Re-offer-pending wakes keep waiting for their window.
- `on_tick`: ack deadlines, hold and re-offer deadlines; window and key pruning once a minute.
- `on_paused`: every held or re-offer-pending wake is final `Revoked` (§11.6), key per the policy table.
- `on_grantee_blocked(g)` (disabled, suspended, removed or deleted grantee): `g`'s held and re-offer-pending wakes → `Revoked` (key per the policy table). Deliveries awaiting `ack` are left alone (§11.6: what has started may finish).
- `on_grants_changed(ch)`: for a `wake` grant that is `Revoked`, `Expired`, `Suspended` or `Deleted`, the same for that grantee's wakes to that entry; `Carried` changes nothing.
- `on_target_inactive(participant)`: the same for every waker's wakes to that participant.
- `on_contract_change(participant, entry)`: held and re-offer-pending wakes whose `bound.contract_hash` is no longer the active one (or whose entry is gone) → `ContractChanged`, key released. A delivery awaiting `ack` is left to finish: it already reached a connection serving the bound version (new gap row "contract change during an unacknowledged delivery").

- [ ] **Step 1: Write failing tests** (fixtures as Task 2; for the hold-cap test the entry has `maxPerHour: 100` and `a1` is its only grantee, so share 100 leaves headroom)

```rust
#[tokio::test] async fn no_connection_is_not_running_and_nothing_recorded() { // §10.2 step 2, last bullet
    assert_eq!(wake_k(&t, &a1(), "k", p1()).await.unwrap_err().code, ErrorCode::NotRunning);
    assert_eq!(rate_count_now(&t).await, 0); connect_and_serve(&t).await; assert!(!wake_k(&t, &a1(), "k", p1()).await.unwrap().repeated); }
#[tokio::test] async fn primary_not_serving_holds_then_delivers_in_order() {
    let ids = three_held_wakes(&t).await; serve(&c).await;
    for id in ids { assert_eq!(c.next_wake().await.unwrap()["wakeId"], id); } }
#[tokio::test] async fn thirty_third_held_wake_overloaded() { // §10.2 step 5, rate headroom (100/h)
    for i in 0..32 { wake_k(&t, &a1(), &format!("k{i}"), p1()).await.unwrap(); }
    assert_eq!(wake_k(&t, &a1(), "k32", p1()).await.unwrap_err().code, ErrorCode::Overloaded); assert_eq!(rate_count_now(&t).await, 32); }
#[tokio::test] async fn version_bound_connection_only() { // §10.2
    /* c serves do.it [1]; entry becomes v2 (re-approved); wake bound to v2 is held; c gets nothing; c re-serves [2] → delivered */ }
#[tokio::test] async fn recheck_before_send_contract_changed() { /* held; entry v2 registered before serve: final ContractChanged, key released, nothing sent */ }
#[tokio::test] async fn recheck_before_send_paused() { /* held; owner pauses; serve → nothing sent, final Revoked, key released */ }
#[tokio::test] async fn hold_expires_after_60s_and_releases_key() {
    t.clock().advance(60.s() + 1.ms()); t.tick().await; assert_eq!(t.final_of(&id).await, WakeFinal::HoldExpired);
    assert!(!wake_k(&t, &a1(), "k", p1()).await.unwrap().repeated); }
#[tokio::test] async fn reoffer_immediate_case() { // gap #19: delivered at t0 on c1, c1 closes at t0+10s, c2 serving → new delivery id, same wakeId
    drop(c1); let p = c2.next_wake().await.unwrap(); assert_eq!(p["wakeId"], wake_id); assert_ne!(p["wakeDeliveryId"], did1); }
#[tokio::test] async fn reoffer_window_counts_from_acceptance_not_delivery() { // gap #19: held at t0, delivered at t0+50s, closes at t0+55s
    /* c2 starts serving at t0+61s → nothing delivered; final ConnectionLost at t0+60s; key kept */ }
#[tokio::test] async fn reoffer_waits_for_a_serving_connection() { // gap #19: disconnected case
    /* delivered at t0, the only connection closes at t0+5s, a new connection serves at t0+30s → re-offered; final Acked after its ack */ }
#[tokio::test] async fn close_after_window_is_connection_lost_at_once() { /* delivered at t0+59s (held), closes at t0+61s → ConnectionLost, key kept */ }
#[tokio::test] async fn primary_disconnect_fails_held_with_not_running() { // new gap row, amendment of Task 0
    /* held (primary connected, not serving); primary closes → final NotRunning, key released */ }
#[tokio::test] async fn revoking_waker_discards_held_not_in_flight() { // §11.6
    /* a1: one held wake to target T1, one in flight to T2; revoke → held Revoked, key released; in-flight still acks → Acked */ }
#[tokio::test] async fn disabling_target_fails_held() { t.target.session().set_enabled(false).await.unwrap(); assert_eq!(t.final_of(&id).await, WakeFinal::Revoked); }
#[tokio::test] async fn pause_discards_held() { /* owner pause; tick → Revoked, key released */ }
#[tokio::test] async fn contract_change_fails_held_keeps_in_flight() { // §10.2, Sol #8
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
- `reconcile_at_start(ctx)`: calls 04's `reconcile_wake_keys_at_start()` (no dependence on a graceful `shutdown`), which releases `Accepted` and `Held` rows and moves `Delivered` rows to `Finished`, returning the affected `(wake_id, previous state)`. For each, 09 writes the trace outcome `LostInRestart` and calls `ctx.on_wake_final`. Wakes without a key have no row; after a crash their trace node keeps no outcome (new gap row "keyless wakes after a crash").
- `shutdown(ctx)`: the same rules for the live in-memory wakes (never-delivered → released; delivered → `Finished`), `LostInRestart` for each, so the next start finds nothing to reconcile.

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
#[tokio::test] async fn interrupted_send_keeps_key() { // 00 "Wake keys": Delivered committed, hand-off never happened
    /* target session whose receiver is dropped before the wake; crash restart; same key → repeated, original wakeId */ }
#[tokio::test] async fn windows_and_keys_survive_crash() { // §10.2
    for _ in 0..10 { wake(&t, &a1()).await.unwrap(); } t.restart().await; serve_target(&t).await;
    assert_eq!(wake(&t, &a1()).await.unwrap_err().code, ErrorCode::RateLimited); }
#[tokio::test] async fn forward_wall_jump_while_stopped_counts_as_elapsed() { // gap #18: the one accepted gap
    for _ in 0..10 { wake(&t, &a1()).await.unwrap(); } t.clock().jump_wall(2.hours()); t.restart().await; serve_target(&t).await; // a running node ignores the jump; the restart reads it
    assert!(wake(&t, &a1()).await.is_ok()); }
#[tokio::test] async fn reconcile_reports_each_final_once() { /* crash, restart, restart again: one LostInRestart per wake in the trace log */ }
#[tokio::test] async fn graceful_restart_matches_crash() { /* same scenarios with restart_graceful: same keys, same finals, reconcile finds nothing */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features testing,dev-approval --test wake_restart`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake crash and restart reconciliation`.

---

## Section acceptance

```bash
cargo test -p bkbus-core --features testing,dev-approval --lib wake::
cargo test -p bkbus-core --features testing,dev-approval \
  --test wake_accept --test wake_limits --test wake_deliver --test wake_hold --test wake_restart
cargo test -p bkbus-api --features testing,bkbus-core/dev-approval --test wake_api
cargo clippy --workspace -- -D warnings
```

The wire tests (`wake_api.rs`) show an automation's hosted wake reaching a paired `TestClient` that serves the entry over the real socket, and a repeat with the same default key being de-duplicated. Everything else runs on seeded sessions in `bkbus-core`.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-09.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/09-wake.md (read it, and the contracts
"Authorization", "Wake keys" and "Trace contexts and tokens" in docs/plans/m1-core-slice/00-architecture.md) against
docs/spec.md §10.1, §10.2, §11.5, §11.6, §12.2, §13.7 and Appendix B, plus the wake amendment the diff adds. Work
read-only. Look for: steps 1-9 re-checked outside ctx.authorize; key release that does not name the wake_id; a
notification sent before the Delivered state commits; restart behaviour that depends on shutdown; rolling-window
and clock-jump errors; ack binding; re-offer window arithmetic; information leaks through error codes, messages or
data. Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/09-sol.md`, then commit `09: address Sol review`.

## Handoff

Update `handoff.md`:
- the commit range;
- `WakeFinal` and its key policy; 07c's action records consume `on_wake_final`, including `LostInRestart` from `reconcile_at_start`;
- the delivered default-key format `default:<b64url sha256>`; explicit keys are unrestricted;
- launch targets plug in at the `not-running` branch of the acceptance decision in `hold.rs` (launch plan);
- connection choice prefers the primary only through `choose_conn`; the integration test of a joined component comes with joins (M2);
- `TestNode::with_wakes` and `on_disk_with_wakes` build the harness with the real `Wakes`; 07c's `stub_wake_token` stays for its `StubWakes` tests;
- the gaps below, with their amendment status.

## Spec gaps (tracked in `spec-gaps.md`)

1. **#18 persisted windows vs the monotonic clock** (amendment by 07a): 09 uses 07a's `WindowClock` (`ctx.wnow_ms`).
2. **#19 re-offer window** (amendment in Task 0): from acceptance, three cases as in Task 5.
3. **New row: primary disconnects during a hold** (amendment in Task 0): never-delivered held wakes fail `not-running`.
4. **New row: contract change during an unacknowledged delivery** (implementation choice): the delivery finishes; only held and re-offer-pending wakes fail.
5. **New row: keyless wakes after a crash** (implementation choice): no row, so no `LostInRestart` outcome in the trace log.
6. **New row: delivered default-key format** (implementation choice): `default:` + b64url(sha256(canonical { causeId, listenerId, ordinal })).
6. **#17 retired:** default and explicit keys live in a typed namespace; no prefix is reserved.
