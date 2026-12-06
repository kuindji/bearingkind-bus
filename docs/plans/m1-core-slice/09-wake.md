# 09. Wake delivery

> **For agentic workers:** implement task by task. Read `handoff.md`, `00-architecture.md`, sections 07 and 08 (their Interfaces blocks), and this file. Spec references: §10.1, §10.2, §11.5, §11.6, §12.2, §13.7, Appendix B. Steps use checkboxes (`- [ ]`).

**Goal:** wakes from participants (API `wake`) and from hosted code (`act::wake`) are authorized, de-duplicated, rate-limited, bound to the entry contract, delivered to a serving connection and acknowledged. They are held while the primary component is connected but not serving, and fail cleanly otherwise.

**Architecture:** a `Wakes` component inside the router actor (07) owns accepted wakes, held queues, in-flight deliveries and timers. The persistent parts (idempotency keys, rate windows) live in two store tables that this section adds to `bkbus-store`. The API side is thin: `Session::wake`, `Session::serve` and `Session::ack` (00) send router commands, and deliveries reach the component as `ServerNotification::Wake` and `ServerNotification::Cancel`. In the slice there are no launch targets (00).

## Global constraints (from the spec, verbatim values)

- Payload ≤ 64 KiB. `idempotencyKey` ≤ 128 characters. `maxPerHour` ≤ 3 600 (checked at registration, 03) (§10.1, §10.2).
- Idempotency window 24 hours, scoped to (waker, `<participant>/<entry>`). Same key and payload (equal by RFC 8785) returns the original `wakeId`. Same key with a different payload is refused with `invalid-payload`. A **default key** (hosted caller, no explicit key) with a different payload is a new wake (§10.2).
- A key is released by an `ack` with `outcome: "error"`, by a failure for a changed contract, or by a wake never delivered to any connection (including held when the bus stopped, and a hold that expired). A wake delivered but not acknowledged keeps its key (§10.2).
- Default key for hosted callers: (causing event ID, or the action execution ID for a notification-action handler) + listener ID + ordinal of the call among the invocation's `wake` calls (§10.2).
- Delivery: a serving connection gets the wake; with several, the primary component if connected, otherwise the earliest connection. Each attempt has its own `wakeDeliveryId` bound to that connection. `ack` within 5 s (`timeoutMs: 5000`). If the connection closes before `ack`, the wake is offered to the next serving connection within the 60 s hold, then fails. Primary connected but not serving: hold up to 60 s for `serve`. Up to 32 held wakes per participant; beyond that, `overloaded`. No launch target (slice: everyone): `not-running` unless a serving connection exists (§10.2).
- An accepted wake is bound to the entry version and contract hash active at acceptance. It is delivered only to a connection serving that version, and the grant and contract are re-checked just before delivery. If either changed, the wake fails and is recorded (§10.2).
- Rate (§13.7): the entry's `maxPerHour` in total, and each waker's share `max(1, floor(maxPerHour / n))` per hour, where `n` counts the grantees holding a `wake` grant for the entry. The share is recorded on the grant at approval (`wakeLimitPerHour`). The participant's own wakes count only against the total. Rolling 60-minute windows. Excess is `rate-limited` with `error.data.retryAfterMs`. Windows and idempotency keys persist across restarts. Held wakes don't.
- `ack` is accepted only from the connection the wake was sent to, for that exact pending attempt. A late `ack` for a cancelled, expired or already acknowledged ID returns `{}` and does nothing. The waker's `wakeId` is never accepted as an acknowledgement (B.2, §10.2).
- Wake notification (B.3): `wake({ wakeDeliveryId, wakeId, entry, entryVersion, payload, source: { participant, verified }, timeoutMs, traceToken, idempotencyKey? })`. For automations, `source.participant` is `owner/<id>` and `verified` is `true` (§5.2).

## Review focus

1. **A burst followed by evenly spaced wakes in the same hour** (§13.7 conformance). The rolling window must refuse exactly the wakes that would make any 60-minute span exceed the limit. Test in Task 3.
2. **Restart with a wake that was delivered but not yet acknowledged.** Its key is kept, so a retry with the same key returns the same `wakeId` and is not delivered again. Test in Task 6.
3. **The waker's grant is revoked while its wake is held.** The held wake is discarded (§11.6) and its key released, since it was never delivered. Test in Task 5.
4. **A connection serving only entry version 1 while the accepted wake is bound to version 2.** It must not receive the wake, which stays held. Test in Task 4.
5. **An `ack` carrying the `wakeId` instead of the `wakeDeliveryId`.** It returns `{}`, and the delivery stays pending until its 5 s timeout. Test in Task 4.

---

## Interfaces (the wake API)

Consumed from 07 (defined in 07's Interfaces; these names are canonical):
- `RouterCtx<'a>`: `ctx.tx: &mut WriteTx`, `ctx.clock: &dyn Clock`, `ctx.limits: &Limits`, `ctx.state: &NodeSnapshot` (participants, entries with their contracts, grants), `ctx.sessions` (`fn send(&self, conn: ConnId, n: ServerNotification)`, `fn primary_conn(&self, participant: &str) -> Option<ConnId>`, `fn conns(&self, participant: &str)` in connection order), `ctx.trace: &mut TraceState` (`fn derive_child(&mut self, parent: &TraceContext, cause_id: &str, by: Option<&ChainEntry>) -> Result<TraceContext, BusError>`, which enforces the hop limit; `fn issue_token(&self, ctx: &TraceContext, now_ms: i64) -> String`; `fn log_node(&mut self, tx: &mut WriteTx, rec: TraceRecord, now_ms: i64)`), `ctx.authorize(caller: &Grantee, op: Op::Wake { target, entry_version }) -> Result<(), BusError>` (the §11.5 procedure, error masking included), and `ctx.on_wake_final(wake_id, &WakeFinal)`.
- `Grantee` (`Participant(String) | Automation(String)`), `ConnId`, `TraceContext`, `ChainEntry`, `Op`, `ServerNotification` (`Wake`, `Cancel`, `GrantsChanged`, `Action`, `Close`), `RollingWindow`, `Limits`.

Produced (`crates/bkbus-core/src/wake/mod.rs`):

```rust
pub struct WakeRequest {
    pub waker: Grantee,
    pub participant: String,                  // target participant ID
    pub entry: String,
    pub entry_version: Option<u32>,           // Some(v) from API callers (B.2); None from hosted code
    pub payload: Value,
    pub key: KeySpec,
    pub parent: TraceContext,                 // trace token context (API) or the invocation's node (hosted)
    pub listener: Option<ChainEntry>,         // hosted: appended to the chain
}
pub enum KeySpec { Explicit(String), Default { cause_id: String, listener_id: String, ordinal: u32 }, None }
pub struct WakeAccepted { pub wake_id: String, pub repeated: bool }
pub enum WakeFinal { Acked, AckedError(String /* ≤ 1 KiB, display-sanitized */), AckTimeout, HoldExpired,
                     ContractChanged, Revoked, ConnectionLost, LostInRestart }

pub(crate) struct Wakes { /* accepted, held per participant, in-flight by delivery ID, timers */ }
impl Wakes {
    pub(crate) fn accept(&mut self, ctx: &mut RouterCtx, req: WakeRequest) -> Result<WakeAccepted, BusError>;
    pub(crate) fn on_serve(&mut self, ctx: &mut RouterCtx, conn: ConnId, participant: &str, entries: &[ServedEntry]);
    pub(crate) fn on_ack(&mut self, ctx: &mut RouterCtx, conn: ConnId, p: &AckParams) -> bool;   // false: not a wake delivery (try actions)
    pub(crate) fn on_conn_closed(&mut self, ctx: &mut RouterCtx, conn: ConnId);
    pub(crate) fn on_tick(&mut self, ctx: &mut RouterCtx);                                       // ack 5 s and hold 60 s timers
    pub(crate) fn on_contract_change(&mut self, ctx: &mut RouterCtx, participant: &str, entry: &str);
    pub(crate) fn on_grantee_blocked(&mut self, ctx: &mut RouterCtx, waker: &Grantee);           // revocation, suspension, disable
    pub(crate) fn on_target_inactive(&mut self, ctx: &mut RouterCtx, participant: &str);
    pub(crate) fn shutdown(&mut self, ctx: &mut RouterCtx);                                      // LostInRestart, release keys
}
pub struct ServedEntry { pub name: String, pub versions: Vec<u32> }
```

The final outcome of each wake is reported once through `ctx.on_wake_final(wake_id, &WakeFinal)`. Section 07's action records use it (§10.4: an action stays open until every wake it started is final). The trace log gets the wake node at acceptance and its outcome at final.

`Session::wake(WakeParams) -> Result<WakeResult, BusError>` (00) turns into `WakeRequest { waker: Participant(id), entry_version: Some(p.entryVersion), key: p.idempotencyKey.map(Explicit).unwrap_or(None), parent: trace token, … }`. The hosted `act::wake` (07) builds `KeySpec::Explicit` or `KeySpec::Default { cause_id: event or action-execution ID, listener_id, ordinal }`, with `entry_version: None`.

---

### Task 1: Wake keys and rate windows over the store

The tables already exist: 04 Task 8 creates `wake_keys` and `window_events` with their repository methods (`put_wake_key`, `release_wake_key`, `prune_wake_keys`, `wake_key`, `window_add`, `window_prune`, `window_count`, `window_oldest`). This task adds no table and no store method; it adds the wake-specific helpers over them, in wall-clock milliseconds because they must survive restarts (see `spec-gaps.md`).

**Files:**
- Create: `crates/bkbus-core/src/wake/store.rs`
- Test: `crates/bkbus-core/tests/wake_store.rs` (on `Store::open_in_memory(Box::new(PlainSealer))`)

**Interfaces:**
- Produces (`pub(crate)`, taking `&mut WriteTx` or `&ReadTx`, times as `now_ms: i64` from `ctx.clock.wall()`):
  - `key_get(tx, waker: &str, target: &str, key: &str, now_ms) -> Result<Option<WakeKeyRow>>`: 04's `wake_key`, ignoring a row older than 24 h.
  - `key_put(tx, waker, target, key, payload_hash: Hash, wake_id: &str, now_ms)`: 04's `put_wake_key`, which replaces an existing row (released or expired).
  - `key_release(tx, waker, target, key)`: 04's `release_wake_key`. `Wakes` keeps `(waker, target, key)` for each accepted wake, so it never needs a lookup by wake ID.
  - `rate_record(tx, target: &str, waker: &str, own: bool, now_ms)`: `window_add` on the total bucket `wake:<target>`, and also on the share bucket `wake:<target>|<waker>` unless `own`.
  - `rate_count(tx, target, waker: Option<&str>, now_ms) -> Result<(u32, Option<i64> /* oldest */)>`: `window_count`/`window_oldest` over `(now - 60 min, now]` on the total bucket (`None`) or the waker's share bucket (`Some`).
  - Pruning is 07's Tick (`prune_wake_keys` at 24 h, `window_prune` at 60 min for `wake:` buckets).

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn key_expires_after_24h() { key_put(&mut tx, "owner/a", "p/e", "k", h(1), "w1", T0).unwrap();
    assert!(key_get(&tx, "owner/a", "p/e", "k", T0 + 23 * HOUR).unwrap().is_some());
    assert!(key_get(&tx, "owner/a", "p/e", "k", T0 + 24 * HOUR + 1).unwrap().is_none()); }
#[test] fn key_scope_is_waker_and_target() { key_put(&mut tx, "owner/a", "p/e", "k", ..).unwrap();
    assert!(key_get(&tx, "owner/b", "p/e", "k", T0).unwrap().is_none()); }
#[test] fn rate_window_is_rolling_60_min() { for i in 0..3 { rate_record(&mut tx, "p/e", "owner/a", false, T0 + i * MINUTE).unwrap(); }
    assert_eq!(rate_count(&tx, "p/e", Some("owner/a"), T0 + 60 * MINUTE).unwrap().0, 2); }
#[test] fn own_wakes_count_only_in_total() { rate_record(&mut tx, "p/e", "p", true, T0).unwrap();
    assert_eq!(rate_count(&tx, "p/e", None, T0).unwrap().0, 1);
    assert_eq!(rate_count(&tx, "p/e", Some("p"), T0).unwrap().0, 0); }
#[test] fn released_key_is_replaced() { /* put, release, put again with another wake id → the new id is returned */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --test wake_store`. Expected: FAIL.
- [ ] **Step 3: Implement** the helpers. Survival across restarts is tested in Task 3 (`windows_and_keys_survive_restart`).
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake key and rate helpers over the store`.

### Task 2: Acceptance: contract, version, policy and payload

**Files:**
- Create: `crates/bkbus-core/src/wake/mod.rs`, `crates/bkbus-core/src/wake/accept.rs`
- Modify: `crates/bkbus-core/src/router/mod.rs` (command `Wake`, the `Wakes` field, wiring of `Session::wake`), `crates/bkbus-core/src/router/invoke.rs` (replace 07's `Wakes::accept` stub call path for `act::wake`)
- Test: `crates/bkbus-core/tests/wake_accept.rs`

**Interfaces:**
- Consumes: the 07 test harness `bkbus_core::testing::TestNode` (`TestNode::new().await`, `participant(manifest_json) -> TestParticipant` with `.session()`, `automation(bundle_files) -> String`, `approve_all(&Grantee)`, `clock().advance(Duration)`, `hosted_wake(automation, WakeRequest)`). Defined in 07's Interfaces.
- Produces: `Wakes::accept` steps, in order (§11.5):
  - **0.** Payload ≤ 64 KiB (`too-large`); key ≤ 128 characters (`invalid-payload`).
  - **1–5.** 07's generic `ctx.authorize` (paused, caller active, target active, entry exists, implicit right for own entries).
  - **6.** `wakeableBy`: `self` admits only the participant itself; `automations` admits only `Grantee::Automation`; `granted` admits anyone. A participant's own wakes skip this step.
  - **7.** Grant: an unsuspended `wake` grant whose `entryContract` matches the current contract. Equal `version`, `schemaHash`, `docHash` and `wakeableBy`. Current `maxPerHour` ≤ recorded. `activates` equal, or recorded `true` and current `false`.
  - **8.** Version. API caller: accepted if `entryVersion` is the active version, or an earlier recorded version with the same schema hash and `doc` hash; else `schema-version-conflict`. Hosted caller: the grant's request is inactive if none of its `entryVersions` (default: the version recorded at approval) has the active schema hash; then `schema-version-conflict`.
  - **9.** Payload validates against the entry schema (`invalid-payload`), with the waker's validation meter.
  - **10.** Idempotency (Task 3), then the rate limits (Task 3), then `ctx.trace.derive_child` (hop limit, `hop-limit`).
  - Then delivery or hold (Task 4).

  Error masking (no grant and not own entry: steps 3–8 report `not-granted`) is applied by `ctx.authorize`'s result wrapper (07).

- [ ] **Step 1: Write failing tests** (fixtures: participant `com.example.target` with entry `do.it` v1, `maxPerHour: 20`, schema `{taskId: string}` required; automation `a1` with a `wake` request)

```rust
#[tokio::test] async fn own_entry_needs_no_grant() { assert!(target.session().wake(wp("com.example.target","do.it",1,json!({"taskId":"t"}))).await.is_ok()); }
#[tokio::test] async fn ungranted_is_not_granted_even_for_unknown_entry() { // §11.5 no leak
    assert_eq!(other.session().wake(wp("com.example.target","nope",1,json!({}))).await.unwrap_err().code, ErrorCode::NotGranted); }
#[tokio::test] async fn wakeable_by_automations_refuses_participant_grantee() { /* entry wakeableBy: automations; participant holding no grant */ }
#[tokio::test] async fn earlier_version_same_schema_and_doc_accepted() { // §10.1
    // target re-registers do.it as v2 raising maxPerHour 20 -> 40 (a contract change, so the version rises); schema and doc unchanged
    assert!(waker_api.wake(wp("com.example.target", "do.it", 1, ok_payload())).await.is_ok()); }
#[tokio::test] async fn earlier_version_with_changed_schema_conflicts() {
    assert_eq!(waker_api.wake(wp(.., 1, ok_payload())).await.unwrap_err().code, ErrorCode::SchemaVersionConflict); }
#[tokio::test] async fn invalid_payload_after_grant_check() { assert_eq!(granted.wake(wp(.., 1, json!({"taskId": 5}))).await.unwrap_err().code, ErrorCode::InvalidPayload); }
#[tokio::test] async fn lowered_max_per_hour_keeps_grant() { /* re-register target with maxPerHour 10, same version: hosted wake still accepted */ }
#[tokio::test] async fn raised_contract_suspends_grant() { /* target changes doc and raises to v2 */
    assert_eq!(hosted(&a1, KeySpec::None, ok_payload()).await.unwrap_err().code, ErrorCode::NotGranted); } // §10.1: grant suspended
#[tokio::test] async fn oversized_payload_too_large() { assert_eq!(err(wake_with_payload_bytes(64 * 1024 + 1)).code, ErrorCode::TooLarge); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features dev-approval --test wake_accept`. Expected: FAIL.
- [ ] **Step 3: Implement** `accept.rs` following the step list. The current contract comes from the store's entry-version history (04/07). For hosted callers, the grant's `entryVersions` come from the automation manifest's request.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake acceptance (contract, version, policy, payload)`.

### Task 3: Idempotency and rate limits

**Files:**
- Create: `crates/bkbus-core/src/wake/limits.rs`
- Test: `crates/bkbus-core/tests/wake_limits.rs`

**Interfaces:**
- Produces:
  - `fn check_key(ctx, waker: &Grantee, target: &str, key: &KeySpec, payload: &Value) -> Result<Option<WakeAccepted>, BusError>`. `Some` is a repeat: it returns the original ID, and the caller returns `WakeAccepted { repeated: true }` without counting or delivering. An explicit key with a different payload is `invalid-payload`; a default key with a different payload is treated as new. The stored key string for defaults is `"~" + cause_id + "/" + listener_id + "/" + ordinal`, which can't collide with explicit keys because those may not start with `~`. Explicit keys starting with `~` are rejected with `invalid-payload` as reserved; this is a gap to record (below).
  - `fn check_rate(ctx, waker: &Grantee, own: bool, target: &str, max_per_hour: u32, share: Option<u32>) -> Result<(), BusError>`, where `retryAfterMs` is the time until the oldest timestamp in the exceeded window leaves it.
  - `fn effective_share(grant: &Grant, current_max_per_hour: u32) -> u32` = `min(grant.wake_limit_per_hour, current_max_per_hour)`.
- The share at approval is computed by 07's grant approval: `max(1, maxPerHour / n)` (integer division), `n` counting grantees with a `wake` grant for the entry, the new one included. Approval updates the other grants' shares on the same screen (§13.7). This task adds the helper `pub fn share_for(max_per_hour: u32, n: u32) -> u32` and its test; 07 calls it.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn share_formula() { assert_eq!(share_for(20, 2), 10); assert_eq!(share_for(20, 3), 6); assert_eq!(share_for(2, 3), 1); } // §13.7
#[tokio::test] async fn same_key_same_payload_returns_original_and_counts_once() {
    let a = wake_k(&a1, "k", p1()).await.unwrap(); let b = wake_k(&a1, "k", p1()).await.unwrap();
    assert_eq!(a.wake_id, b.wake_id); assert!(b.repeated); assert_eq!(rate_count("com.example.target/do.it").await, 1); }
#[tokio::test] async fn same_key_other_payload_refused() { wake_k(&a1, "k", p1()).await.unwrap();
    assert_eq!(wake_k(&a1, "k", p2()).await.unwrap_err().code, ErrorCode::InvalidPayload); }
#[tokio::test] async fn default_key_other_payload_is_new_wake() {
    let a = hosted(&a1, KeySpec::Default{cause_id:"e1".into(), listener_id:"a1".into(), ordinal:0}, p1()).await.unwrap();
    let b = hosted(&a1, KeySpec::Default{cause_id:"e1".into(), listener_id:"a1".into(), ordinal:0}, p2()).await.unwrap();
    assert_ne!(a.wake_id, b.wake_id); }
#[tokio::test] async fn repeat_after_revocation_still_returns_original() { // §11.5 step 10: idempotency first
    let a = wake_k(&a1, "k", p1()).await.unwrap(); revoke(&a1).await;
    assert_eq!(wake_k(&a1, "k", p1()).await.unwrap_err().code, ErrorCode::NotGranted); } // step 7 precedes step 10
#[tokio::test] async fn share_limits_each_waker() { // two automations granted, maxPerHour 20 => 10 each
    for _ in 0..10 { wake(&a1).await.unwrap(); }
    let e = wake(&a1).await.unwrap_err(); assert_eq!(e.code, ErrorCode::RateLimited);
    assert!(e.data.unwrap()["retryAfterMs"].as_u64().unwrap() > 0); assert!(wake(&a2).await.is_ok()); }
#[tokio::test] async fn burst_then_evenly_spaced_within_hour() { // §13.7 conformance
    for _ in 0..10 { wake(&a1).await.unwrap(); }                         // burst at t0
    for i in 1..=5 { clock.advance(10.minutes()); assert_eq!(wake(&a1).await.unwrap_err().code, ErrorCode::RateLimited, "{i}"); }
    clock.advance(10.minutes() + 1.ms()); assert!(wake(&a1).await.is_ok()); }    // t0+60min: burst leaves the window
#[tokio::test] async fn own_wakes_use_total_only() { /* target wakes its own entry 20 times; 21st rate-limited; a1 now also refused (total) */ }
#[tokio::test] async fn windows_and_keys_survive_restart() { /* 10 wakes, `TestNode::restart` (same store), 11th refused; repeat key returns same id */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features dev-approval --test wake_limits`. Expected: FAIL.
- [ ] **Step 3: Implement.** Order inside step 10: `check_key` (repeat or conflict), then `check_rate` for the total and then the share, then record the rate entry and the key (`rate_record`, `key_put` with `canonical_hash(payload)`, Task 1), in the same transaction as acceptance.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake idempotency keys and rate limits`.

### Task 4: Delivery, serve and ack

**Files:**
- Create: `crates/bkbus-core/src/wake/deliver.rs`
- Modify: `crates/bkbus-core/src/node.rs` (`Session::serve`, `Session::ack` commands), `crates/bkbus-core/src/router/mod.rs` (call `Wakes::on_tick` from 07's 100 ms Tick)
- Test: `crates/bkbus-core/tests/wake_deliver.rs`, `crates/bkbus-api/tests/wake_api.rs` (over the real socket with `TestClient`)

**Interfaces:**
- Produces:
  - `serve`. Replaces the connection's served set. An entry the participant doesn't declare is `unknown-entry` (§13.4). It takes effect only while the participant is active (§5.4). Triggers delivery of held wakes in acceptance order.
  - Delivery. Choose the connection (primary among those serving the bound version, else the earliest), make a new `wakeDeliveryId` (ULID), and send `ServerNotification::Wake(WakeParams)` with:
    - `timeoutMs: 5000`;
    - `entryVersion` = the bound version;
    - `source = { participant: waker ID or "owner/<id>", verified }`;
    - `traceToken = ctx.trace.issue_token(&wake_ctx, now_ms)` (its `causedBy` is the wake ID, §12.2);
    - `idempotencyKey`: the explicit key or the default key string.

    Before sending, re-check the grant (step 7 against the bound contract) and that the entry's active version and contract hash still equal the bound ones. On a mismatch the wake is final with `ContractChanged`, which releases the key.
  - `ack`. Matches only (`conn`, `wakeDeliveryId`) of a pending attempt. `outcome: "ok"` → `Acked`. `"error"` → `AckedError(sanitize_display(error, 1024))`, which releases the key. Anything else, the `wakeId` included, returns `{}` with no effect.
  - Ack timeout 5 s: `AckTimeout`; send `Cancel { id: wakeDeliveryId }` to that connection; the key is kept.
  - Connection closed before `ack`: re-offer to another serving connection with a new delivery ID while within 60 s of acceptance, else `ConnectionLost`, keeping the key because the wake was delivered.

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test] async fn delivered_to_primary_with_fields() { // B.3
    let (m, p) = target_primary.next_notification(1.s()).await.unwrap(); assert_eq!(m, "wake");
    assert_eq!(p["timeoutMs"], 5000); assert_eq!(p["source"], json!({"participant":"owner/a1","verified":true}));
    assert_ne!(p["wakeDeliveryId"], p["wakeId"]); assert!(p["traceToken"].as_str().unwrap().len() > 0);
    assert_eq!(p["entryVersion"], 1); assert_eq!(p["idempotencyKey"], "~e1/a1/0"); }
#[tokio::test] async fn primary_preferred_over_earlier_cli() { /* cli serves first, primary later; wake goes to primary */ }
#[tokio::test] async fn ack_with_wake_id_is_noop() { // B.2
    assert_eq!(c.call("ack", json!({"id": wake_id, "outcome":"ok"})).await.unwrap(), json!({}));
    clock.advance(5.s() + 1.ms()); assert_eq!(final_of(&wake_id).await, WakeFinal::AckTimeout); }
#[tokio::test] async fn ack_from_other_connection_is_noop() { /* second serving connection acks first's delivery id: {} and still pending */ }
#[tokio::test] async fn ack_timeout_sends_cancel_and_keeps_key() {
    clock.advance(5.s() + 1.ms()); assert_eq!(c.next_notification(1.s()).await.unwrap().0, "cancel");
    assert_eq!(wake_k(&a1, "k", p1()).await.unwrap().wake_id, wake_id); }       // key kept
#[tokio::test] async fn ack_error_releases_key() { c.call("ack", json!({"id": did, "outcome":"error","error":"conflict"})).await.unwrap();
    assert_ne!(wake_k(&a1, "k", p1()).await.unwrap().wake_id, wake_id); }
#[tokio::test] async fn close_before_ack_reoffers_with_new_delivery_id() {
    drop(c1); let (_, p) = c2.next_notification(1.s()).await.unwrap(); assert_eq!(p["wakeId"], wake_id); assert_ne!(p["wakeDeliveryId"], did1); }
#[tokio::test] async fn version_bound_connection_only() { // review focus 4
    /* c serves do.it [1]; entry now v2; wake accepted bound to v2; c gets nothing; c re-serves [2] -> delivered */ }
#[tokio::test] async fn contract_change_before_delivery_fails_and_releases() { /* held, then re-register raises version: final ContractChanged */ }
#[tokio::test] async fn serve_undeclared_entry_is_unknown_entry() { assert_eq!(c.call("serve", json!({"wakeEntries":[{"name":"nope","versions":[1]}]})).await.unwrap_err()["code"], -32041); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features dev-approval --test wake_deliver && cargo test -p bkbus-api --features testing,bkbus-core/dev-approval --test wake_api`. Expected: FAIL.
- [ ] **Step 3: Implement** `deliver.rs`. In-flight deliveries are keyed by `wakeDeliveryId` and record `conn`, `wake_id` and `deadline`. Connection choice uses the connection list kept in `ctx.sessions` in connection order.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake delivery, serve and ack`.

### Task 5: Holding, not-running, revocation and inactive targets

**Files:**
- Create: `crates/bkbus-core/src/wake/hold.rs`
- Test: `crates/bkbus-core/tests/wake_hold.rs`

**Interfaces:**
- Produces:
  - At acceptance, with no serving connection for the bound version: if the primary is connected, hold. That is FIFO per participant, at most 32 (`overloaded` beyond, checked before the key and rate are recorded), and expires 60 s after acceptance as `HoldExpired`, releasing the key. If the primary isn't connected, return `not-running` without recording the key or counting the rate. That is §10.2 for participants without a launch target, which in the slice is everyone.
  - `on_grantee_blocked` discards the waker's held wakes (`Revoked`, key released) and leaves in-flight deliveries alone (§11.6: what has started may finish).
  - `on_target_inactive` fails every held wake of that participant (`Revoked`, key released).

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test] async fn no_connection_is_not_running_and_key_unused() {
    assert_eq!(wake_k(&a1, "k", p1()).await.unwrap_err().code, ErrorCode::NotRunning);
    connect_and_serve(&target).await; assert!(!wake_k(&a1, "k", p1()).await.unwrap().repeated); }
#[tokio::test] async fn primary_not_serving_holds_then_delivers_in_order() {
    let ids: Vec<_> = (0..3).map(|i| wake_k(&a1, &format!("k{i}"), p1())).collect();
    serve(&primary).await; for id in ids { assert_eq!(primary.next_notification(1.s()).await.unwrap().1["wakeId"], id); } }
#[tokio::test] async fn thirty_third_held_wake_overloaded() { // §10.2 step 5
    for i in 0..32 { wake_k(&a1, &format!("k{i}"), p1()).await.unwrap(); }
    assert_eq!(wake_k(&a1, "k32", p1()).await.unwrap_err().code, ErrorCode::Overloaded); }
#[tokio::test] async fn hold_expires_after_60s_and_releases_key() {
    clock.advance(60.s() + 1.ms()); tick().await; assert_eq!(final_of(&id).await, WakeFinal::HoldExpired);
    assert!(!wake_k(&a1, "k", p1()).await.unwrap().repeated); }
#[tokio::test] async fn revoking_waker_discards_held() { revoke(&a1).await; assert_eq!(final_of(&id).await, WakeFinal::Revoked); }
#[tokio::test] async fn disabling_target_fails_held() { target.session().set_enabled(false).await.unwrap(); assert_eq!(final_of(&id).await, WakeFinal::Revoked); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features dev-approval --test wake_hold`. Expected: FAIL.
- [ ] **Step 3: Implement.** 07's revocation, suspension and enable paths call `on_grantee_blocked` and `on_target_inactive`; this task adds those calls.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: held wakes, not-running, revocation`.

### Task 6: Restart behaviour and trace records

**Files:**
- Modify: `crates/bkbus-core/src/wake/mod.rs` (`shutdown`), `crates/bkbus-core/src/router/mod.rs` (`Node::shutdown`, added by 08, sends a command whose handler calls it)
- Test: `crates/bkbus-core/tests/wake_restart.rs`

**Interfaces:**
- Produces:
  - `shutdown` makes every held or accepted-but-never-delivered wake final with `LostInRestart` and releases its key. Wakes delivered but not acknowledged are recorded as outcome unknown, and their keys are kept (§10.2, §10.4 "outcome unknown").
  - Every acceptance writes a trace node: kind `wake`, ID = wake ID, the trace context, the target and the waker, with no payload (§12.4). Every final writes the outcome kind.

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test] async fn held_wake_lost_in_restart_releases_key() {
    let id = held_wake(&a1, "k").await; node.restart().await;
    assert!(!wake_k(&a1, "k", p1()).await.unwrap().repeated); }
#[tokio::test] async fn delivered_unacked_keeps_key_across_restart() { // review focus 2
    let id = delivered_unacked(&a1, "k").await; node.restart().await; serve(&primary).await;
    let r = wake_k(&a1, "k", p1()).await.unwrap(); assert_eq!(r.wake_id, id); assert!(r.repeated);
    assert!(primary.next_notification(500.ms()).await.is_none()); }
#[tokio::test] async fn trace_records_have_no_payload() { /* owner trace read: wake node present, no payload field */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-core --features dev-approval --test wake_restart`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `09: wake restart semantics and trace records`.

---

## Section acceptance

- `cargo test -p bkbus-store --test wake && cargo test -p bkbus-core --features dev-approval --tests wake_ && cargo test -p bkbus-api --features testing,bkbus-core/dev-approval --test wake_api` all pass.
- An automation's hosted wake reaches a `TestClient` serving the entry over the real socket. A repeat of the same invocation (same default key) is de-duplicated.

## Sol review

- [ ] Run in the background, with `$ART/prompt.md`: "Review section 09 (brief: `docs/plans/m1-core-slice/09-wake.md`) against `docs/spec.md` §10.1, §10.2, §11.5, §11.6, §13.7 and Appendix B. Diff: `$ART/diff.patch`. Focus: key release rules, the ack binding, contract re-checks, rolling windows, information leaks through error codes. Numbered findings with severity."

```bash
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o $ART/report.md - < $ART/prompt.md > $ART/log 2>&1
```

- [ ] Verify each finding, record the dispositions in `reviews/09-sol.md`, fix, and commit `09: address Sol review`.

## Handoff

Update `handoff.md`:
- the commit range;
- the `Wakes` API and `WakeFinal` (07's action records consume `on_wake_final`);
- the default-key format `~cause/listener/ordinal`, and that explicit keys starting with `~` are reserved;
- that launch targets plug in at the `not-running` branch in `hold.rs` (later plan);
- the spec gaps below, if not yet resolved by amendment.

## Spec gaps found while planning (tracked in `spec-gaps.md`; amendments written at the start of this section)

1. **Persisted rate windows vs the monotonic clock.** §8.5 says rate-limit windows use a monotonic clock, but §10.2 requires `maxPerHour` windows to persist across restarts, which a monotonic clock can't do. The plan stores wall-clock timestamps for the persisted hourly windows. Proposal: §8.5 names persisted hourly windows as a wall-clock exception.
2. **Default-key namespace.** §10.2 defines default keys but not how they are kept apart from explicit keys. The plan reserves explicit keys starting with `~`. Proposal: state that explicit `idempotencyKey` values must not start with `~`, or that the two namespaces are separate.
3. **The re-offer window after a connection drop.** §10.2 says re-offer "within the 60 s hold of step 2" without saying when the hold starts for a wake that was delivered at once. The plan measures 60 s from acceptance.
