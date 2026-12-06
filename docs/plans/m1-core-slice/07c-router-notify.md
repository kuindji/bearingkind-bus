# 07c. Router: notifications, actions and trace tokens

**Goal:** trace tokens (the codec and the one resolve path used by publish, wake and notify), the owner-interruption budget, `notify` with its inbox and action records, action activation with persisted executions, action delivery (hosted actions through 07b's scheduler, API-posted actions to a serving connection of the posting component key), dry-run judging, and the router-level §17.1 integration test.

**Crate:** `crates/bkbus-core` (adds `chacha20poly1305`, `unicode-segmentation`).

**Spec passages (read before starting):** §5.3 (display strings, identifier grammar), §10.4 (all of it), §11.5 (step order for notify), §11.6, §12.1–12.4, §13.6 (dry runs), §13.7 (notification and action-record limits), Appendix B.2 (`notify`, `ack`), B.3 (`action`, `cancel`), Appendix E (`DryRunResult`, the paragraph on `would-accept`).

**Prerequisites:** 07b merged. Read `handoff.md`, `00-architecture.md` ("Trace contexts and tokens", "Action delivery" and "Authorization" are normative here), 07a's Interfaces (`RouterCtx`, `RouterPart`, `Effects`, `Sessions`, `StubWakes`, `TestNode`) and 07b's (`TraceState`, `TraceParent`, `TokenOrigin`, `Op::Notify`, `Op::ActionDelivery`, `Dispatch::enqueue_action`, `ActionWork`, `InvocationRecord`). Note the base commit.

## Global constraints

- `resolve_token` is the only place a presented token becomes a trace parent. A token never fails an operation; only a forged one adds `traceWarning: "invalid-trace-token"` to the result (§12.2).
- 07c owns delivery of notification actions, hosted and API-posted alike (00 "Action delivery"). 09 has no action path.
- An action is delivered only after re-checking, at that attempt: record not expired, notifier active and holding `notify` (`ctx.authorize(Op::ActionDelivery)`), and for hosted code the same code hash, for API-posted actions the posting key still paired (§10.4).
- Every activation persists a stable execution ID, each wake intent and the outcome, so the later rerun command can retry selectively (gap #35).
- Tests reach wakes only through `StubWakes`; live wake delivery and token propagation over the wire are asserted in 09 (wake tokens) and 11 (end to end) (#17).

## Review focus

1. **Token provenance.** Exact `caused_by`, hops and generation from a real token; forged, stale and unverifiable each recorded with the presenter. Tests in Task 1.
2. **Action recipient.** Only a connection of the posting key that serves actions receives it; `ack` only from that connection for that attempt. Tests in Task 4.
3. **Action durability.** Consumption, execution IDs and pending state survive restarts; revocation stops delivery. Tests in Tasks 3 and 4.
4. **Dry-run honesty.** `judge` applies exactly the listed static checks and the result is a prediction. Tests in Task 5.

## Module layout (07c's files)

```
crates/bkbus-core/src/router/
  tokens.rs     TokenCodec, TokenDecode, TraceState::issue_token, TraceState::resolve_token, Node::dev_trace
  interrupt.rs  owner-interruption budget (replaces 07a's plain OwnerNotice handler)
  notify.rs     Session::notify, hosted notify (replaces 07b's notify_hosted stub), inbox, action records, Node::dev_inbox
  actions.rs    Actions (the RouterPart): activation, executions, hosted and API delivery, ack, re-offer, restart
  dryrun.rs     judge, RequestSet, Node::compile_draft, Node::dry_run
```

## Interfaces

**Consumed:** 07a's `RouterCtx`, `RouterPart` (07c adds `actions: Actions` to `Router` at `ext(07c)` and routes the `Notify`, `DevActivateAction`, `DevInbox`, `DevTrace` arms), `Sessions` (`conns_of`, `info(conn).component_key`, `serves_actions`), `Effect::{Send, OwnerNotice}`, `StubWakes`, `TestNode`; 07a's `TraceParent` and `TokenOrigin` (data); 07b's `TraceState` (its key and key ID), `derive_child`, `action_context`, `ctx.authorize`, `Dispatch::enqueue_action`, `ActionWork`, `InvocationRecord`, `on_action_ended`, `on_wake_started`.

**Produced:**

```rust
// tokens.rs
pub(crate) enum TokenKind { Wake, Action }                            // 24 h and 1 h TTL (§12.2)
pub(crate) enum TokenDecode { Valid(TokenOrigin), Expired(TokenOrigin), Forged, Unverifiable }
pub(crate) struct TokenCodec;                                         // XChaCha20-Poly1305 under TraceState's key
impl TokenCodec {
    pub fn issue(&self, origin_node_id: &str, ctx: &TraceContext, ttl_ms: i64, now_ms: i64) -> String;
    pub fn decode(&self, token: &str, now_ms: i64) -> TokenDecode;
}
impl TraceState {
    pub fn issue_token(&self, node_id: &str, ctx: &TraceContext, kind: TokenKind, now_ms: i64) -> String;  // 09 for wakes, 07c for actions
    pub fn resolve_token(&mut self, tx: &mut WriteTx, token: Option<&str>, presenter: &str, now_ms: i64) -> (TraceParent, Option<TraceWarning>);
}

// interrupt.rs
pub(crate) fn interrupt_owner(tx: &mut WriteTx, budget: &mut InterruptBudget, cause: &str, text: &str, now_ms: i64);

// notify.rs
pub(crate) fn notify_internal(ctx: &mut RouterCtx, actions: &mut Actions, notifier: &Grantee, poster: Poster, n: Value, parent: TraceParent)
    -> Result<NotifyResult, BusError>;
pub(crate) enum Poster { Hosted { listener_id: String, code_hash: Hash, has_action_handler: bool }, Api { component_key: Vec<u8> } }

// actions.rs
pub(crate) struct Actions;                                            // implements RouterPart
impl Node { #[cfg(feature = "dev-approval")] pub async fn dev_activate_action(&self, notification_id: &str, action_id: &str) -> Result<(), BusError>; }

// dryrun.rs (00 names it authz::judge; authz.rs is 07b's file, so it lives here; see the report's requests for 00)
pub struct RequestSet { /* request keys the draft is assumed to hold */ }
impl RequestSet { pub fn from_draft(grantee: &Grantee, draft: &ValidatedAutomation) -> RequestSet; }  // explicit + derived subscription requests
pub fn judge(snapshot: &NodeSnapshot, caller: &Grantee, op: &ActCall, assume_requested: &RequestSet, draft: &ValidatedAutomation, handlers: &HandlerSet)
    -> Result<(), BusError>;
impl Node {
    pub async fn charge_dry_run(&self) -> Result<(), BusError>;   // rolling 60/h window `dry-run`, persisted, WindowClock; rate-limited with retryAfterMs
    pub async fn compile_draft(&self, kind: ModuleKind, files: BTreeMap<String, Vec<u8>>, entry: String) -> Result<HandlerSet, CompileError>;
    pub async fn dry_run(&self, req: DryRunRequest) -> DryRunReport;
}
```

Token format: `base64url(key_id(8) ‖ nonce(24) ‖ XChaCha20-Poly1305(postcard{ origin_node_id, trace_id, generation, hops, chain: Vec<[u8; 8]>, expires_at_ms }, aad = key_id))`. The bus never issues a token longer than 4 KiB: the hop limit keeps the chain at 16 × 8 bytes.

---

### Task 1: trace tokens, resolve path, owner interruptions, dev_trace

**Files:** `router/tokens.rs`, `router/interrupt.rs`, `router/publish.rs` (replace `resolve_token_stub` with `resolve_token`), `router/mod.rs` (route `OwnerNotice` to `interrupt_owner`; the `DevTrace` arm), test `tests/tokens.rs`.

`resolve_token(token, presenter, now)`:
- `None` → `(Root, None)`.
- longer than 4 KiB → `Unverifiable` ("ignored", §12.2).
- not base64url, or shorter than 8 + 24 + 16 bytes, or failing authentication under the key whose ID it names → `Forged`.
- a key ID the bus does not hold → `Unverifiable` (with no rotation in the slice, any other key ID).
- authentic and `expires_at_ms ≤ now_ms` → `Expired(origin)` → `TraceParent::Stale(origin)`.
- authentic and live → `TraceParent::Token(origin)` with `origin.presenter = presenter`.
- Forged → `(Root, Some(InvalidTraceToken))`; Unverifiable → `(Root, None)`. Each non-valid case writes a trace-log `token` node `{result: "forged" | "unverifiable" | "stale", presenter}` (stale under the old trace ID). A valid one is recorded on the derived node (07b's `log_node` writes the presenter).

Owner interruptions (§12.3): one budget for every bus notice (hop limit, repetition, breaker, refused downstream, load failure, stale action): at most 1 per cause per 10 minutes and 10 per hour; the rest are coalesced into one summary inbox entry whose count is updated. `Effect::OwnerNotice` now runs `interrupt_owner` in its own post-commit transaction.

`dev_trace(id)`: a trace ID, or any node ID in it, returns the trace's nodes in order as `TraceNodeInfo { node_id, kind, caused_by, generation, hops, chain names, presenter?, codes }` (gap #32).

- [ ] **Step 1: tests:**
  - `token_roundtrip` (issue for node `W1` with hops 1 and a chain of one key; decode → the same origin);
  - `publish_with_token_links_to_origin` (a token issued for a synthetic wake node `W1` (hops 1, generation `g1`); `Session::publish` with it: the event's `caused_by == "W1"`, hops 2, generation `g1`, same `traceId`; its trace-log record names the presenting participant);
  - `action_token_child_has_hops_one` (token for an action node: hops 0, new generation; a publish with it has hops 1 in that generation);
  - `tampered_token_is_forged` (issue a real token under the test key, flip one ciphertext byte, re-encode: `publish` succeeds, starts a new trace, returns `traceWarning: "invalid-trace-token"`; the trace log has a `token` node `forged` with the presenter);
  - `truncated_token_is_forged`;
  - `expired_token_is_stale_parent` (issue with the 24 h TTL; `clock().advance(24 h + 1 ms)`; `publish`: new trace, no warning, the new node links `staleParent` to the old trace and node);
  - `action_token_expires_after_1h`;
  - `unknown_key_id_is_unverifiable` (replace the clear key ID: no warning, new trace, `unverifiable` node);
  - `oversize_token_ignored` (4 097 bytes → unverifiable, no warning);
  - `hop_limit_from_token` (a valid token with hops 16 → `publish` refused `HopLimit`, distinct from any token warning);
  - `interruptions_coalesce_after_10_per_hour` (12 causes in an hour → 10 entries plus one summary with count 2);
  - `same_cause_once_per_10_min`;
  - `dev_trace_by_node_id`.
- [ ] **Steps 2–5:** run (fail), implement, run (pass), commit `07c: trace tokens and owner interruptions`.

### Task 2: notify, inbox, action records

**Files:** `router/notify.rs`, `router/invoke.rs` (replace `notify_hosted` with a call to `notify_internal`), `router/mod.rs` (the `Notify` and `DevInbox` arms), test `tests/notify.rs`.

Order (00 "Authorization"):
1. Decode: API params are profile-checked (08); the hosted notification text is parsed strictly (`InvalidPayload`).
2. Step 0 (notifier): the serialized notification at most 64 KiB (`TooLarge`); a burst bucket of 5 refilling at 30/h and the rolling 30/h window `notify:<grantee>` (`RateLimited` with `retryAfterMs`).
3. Steps 1, 2, 7, 9: `ctx.authorize(notifier, Op::Notify { notification })`. Every notifier needs a `notify` grant, automations included; the structural refusals (actions, labels, IDs, `data`) are step 9 in 07b.
4. A hosted notifier whose module has no action handler posting actions → `NotPermitted` (§10.4).
5. Trace parent: API → `resolve_token(traceToken, presenter)`; hosted → the invocation's `TraceParent::Node`. Step 10: `derive_child` (`HopLimit`).
6. Content: `title` cut to 80 characters and `body` to 300, at a grapheme boundary (`unicode-segmentation`), ended with "…"; then both sanitized as display strings (§5.3); labels sanitized (never cut).
7. Inbox row with `put_inbox` (sealed content, cap 1 000, oldest evicted). The slice has no OS notifications, so the node-wide 120/h limit (inbox only beyond it) changes nothing and is not implemented.
8. With actions: `put_action_record` with the notifier, the permitted action IDs, the notification's `TraceContext`, expiry 24 h, and the poster (`Poster::Hosted { listener_id, code_hash }` or `Poster::Api { component_key }`); caps 50 per notifier and 1 000 in total, oldest evicted.
9. Trace-log `notification` node; `notificationId` = the node ID (ULID). Result `NotifyResult { notificationId, traceWarning? }`.

- [ ] **Step 1: tests:**
  - `notify_needs_grant_for_automations` (hosted, no grant → `not-granted` in the `HostReply`);
  - `title_500_chars_cut_to_80_with_ellipsis` (§10.4 M1 fixture);
  - `cut_respects_grapheme_clusters` (an emoji ZWJ sequence at the boundary is not split);
  - `label_33_chars_refused`, `four_actions_refused`, `duplicate_action_ids_refused` (through `Session::notify`, the codes from step 9);
  - `actions_without_handler_not_permitted`;
  - `notify_burst_5_then_rate_limited` (granted notifier, other limits with headroom);
  - `notify_child_of_event` (hosted notify from an invocation of event `E3` with hops 4: notification `caused_by == "E3"`, hops 5);
  - `notify_forged_token_warns` (API notify with a tampered token: accepted, `traceWarning` set);
  - `action_record_stores_poster_key` (API notify with actions from component key K: the record holds K; hosted: listener ID and code hash);
  - `action_record_caps_evict_oldest`.
- [ ] **Steps 2–5**, commit `07c: notify, inbox, action records`.

### Task 3: action activation, executions, hosted actions

**Files:** `router/actions.rs`, `router/mod.rs` (`ext(07c)`: the `actions` field; the `DevActivateAction` arm), test `tests/actions.rs` (feature `dev-approval`).

`dev_activate_action(notification_id, action_id)`:
1. Paused → `BusPaused`; notifier inactive → `ParticipantDisabled`; both refused **without consuming** the record (§10.4).
2. In one transaction: `consume_action_record` (consumed, expired or unknown action → `NotPermitted`); then the delivery checks: `ctx.authorize(notifier, Op::ActionDelivery)`; hosted: code hash equal to the active hash; API: the posting key still paired. A failed check makes the action **stale**: record discarded, inbox entry marked `stale` (`set_inbox_state`), `OwnerNotice`.
3. Allocate the action node: ID = ULID, context = `action_context(notification ctx, notification_id)` (same trace, new generation, hops 0, empty chain); trace-log `action` node.
4. `put_pending_action` (recipient, action node, state `waiting`) and `start_action_execution`: `execution_id` (ULID), notification and action IDs, recipient, state `pending`, no wakes, outcome null.
5. Hosted: `dispatch.enqueue_action(ActionWork { execution_id, grantee, listener_id, version: code_hash, action: NotificationAction { notification_id, action_id, data, trace: {traceId, hops: 0} }, parent: TraceParent::Node { node_id: action node, ctx: action ctx, names: [] } })`. It takes a slot under the grantee's ceiling and goes through admission and authority like dispatch (07b); `act` from it is allowed (`HandlerMode::Action`); default wake keys use `cause_id = execution_id`. The execution state becomes `running` when admission succeeds (recorded before the handler runs, §10.4).
6. API: Task 4.

**Executions** (`Actions` as `RouterPart`):
- `on_wake_started(invocation_id, req, acc)`: if the invocation has an `action_execution`, `record_action_wake(execution_id, { wake_id, participant, entry, key, payload (sealed) })` in the same transaction, before the reply returns the `wakeId` to the handler (§10.4).
- Delivery of such a wake is marked by 09 with `mark_action_wake_delivered(wake_id)` in the transaction that moves its key to `Delivered` (a no-op for other wakes). 07c assumes nothing about the other wake-key states (04 has `Accepted`, `Held`, `Delivered`, `Finished`, `Released`).
- `on_wake_final(wake_id, f)`: `action_wake_by_wake_id`, then `finish_action_wake` with the final (`Acked`, `AckedError` with its text cut to 1 KiB and sanitized, `AckTimeout`, `HoldExpired`, `Revoked`, `ConnectionLost`, `LostInRestart`, `NotRunning`, `ContractChanged`).
- `on_action_ended(execution_id, outcome)`: record the handler outcome; when every recorded wake is final too, `end_action_execution`.
- The pending action ends when the handler has finished and every recorded wake is final, or when the record's expiry passes. Handler failure (including refused downstream) or any final other than `Acked` → inbox `failed-action` (gap #35); the execution keeps the per-wake intents and outcomes for the later rerun command.
- `on_grants_changed` for a revoked or expired `notify` grant, and unregister or key retirement: `discard_actions_of_notifier(notifier)` (records and pending actions not yet running, §11.6); a retired key uses `discard_actions_of_component_key(key)`.
- `on_automation_activated(id, old, _)`: discard the action records of the old version (§9.6).
- `reconcile_at_start` (`reconcile_actions_at_start`): a hosted execution in state `running` → outcome `unknown`, inbox shows it; not rerun (§10.4). A hosted pending action that never started → re-checked (step 2's checks) and enqueued again.

- [ ] **Step 1: tests:**
  - `action_consumed_once` (a second activation → `NotPermitted`);
  - `action_refused_while_paused_keeps_record` (then resumed: activation succeeds);
  - `action_refused_while_notifier_inactive_keeps_record`;
  - `action_starts_new_generation` (StubWakes: the handler's wake request has `origin == Node { node_id: action node }` with hops 0 in a new generation, same `traceId`; `caused_by` of the action node is the notification);
  - `action_wake_keys_from_execution_id` (`KeySpec::Default { cause_id: execution_id, .. }`);
  - `action_uses_grantee_slots` (an automation whose dispatch invocation is running: the action runs alongside it, ceiling 2; a second action waits);
  - `wake_intent_recorded_before_reply` (the execution row holds the wake's target, key and payload in the same turn as the `wakeId` reply);
  - `action_ends_after_all_wakes_final` (`StubWakes::finish(w, Acked)` → execution closed `ok`);
  - `acked_error_marks_failed_action` (`AckedError("revision conflict")` → inbox `failed-action` with the text);
  - `superseded_code_makes_action_stale`;
  - `revoke_notify_discards_records`;
  - `restart_during_handler_is_unknown` (`TestNode::on_disk`; the action invocation admitted; `restart` without shutdown → execution `unknown`, not rerun, inbox shows it);
  - `restart_before_start_reenqueues` (activation committed, `restart` before the invocation started → the action is enqueued again with the same execution ID);
  - `review_ready_approve_wakes_task_update` (FakeBackend plays the §17.1 `review-ready` action handler: notify, activate `approve` → one wake request for `com.bearingkind.tasktray/task.update` with the scripted payload).
- [ ] **Steps 2–5**, commit `07c: action activation and executions`.

### Task 4: API action delivery

**Files:** `router/actions.rs`, test `tests/action_delivery.rs` (feature `dev-approval`; sessions are 07a seeded sessions with explicit component keys).

Rules (00 "Action delivery", §10.4):
- **Recipients:** connections whose component key equals the record's poster key and that called `serve({ notificationActions: true })`, in connection order. Another key of the same participant never receives it.
- **Attempt:** every attempt re-checks the record (not expired), `ctx.authorize(notifier, Op::ActionDelivery)` and that the key is still paired; a failure discards the pending action as stale (`OwnerNotice`). Otherwise: a fresh `actionDeliveryId` (ULID); `mark_action_delivered(id, attempt, conn, now_ms)` is **committed before** the notification is sent; `Effect::Send(conn, ServerNotification::Action(ActionDeliveryParams { actionDeliveryId, action, timeoutMs: 5000, traceToken: issue_token(action node, action ctx, TokenKind::Action) }))`.
- **ack:** accepted only from the attempt's connection with the attempt's ID: `ack_pending_action(id, attempt, conn)` (04: matches only the current attempt on its connection) ends the pending action (execution outcome `ok`, or `error` with the text cut to 1 KiB and sanitized → inbox `failed-action`). An `ack` from another connection, or for an old attempt, returns `{}` and changes nothing (B.2); `on_ack` returns `true` for any ID it issued, `false` otherwise.
- **Re-offer:** no `ack` within 5 s (Tick), or the connection closes first: `withdraw_action_delivery(id, attempt, now_ms)`, send `cancel({id})` where the connection is still open, and offer the action to the next serving connection of the key with a new `actionDeliveryId`.
- **No serving connection:** the action stays pending until the record expires and is offered when a connection of the key next calls `serve({ notificationActions: true })`: `Actions::on_serve` returns `Ok(())` and queues the offer, which 07a's `serve` records only once every part returned `Ok` (`finish_turn(false)` drops a queued offer of a rolled-back turn). The slice has no launch targets, so a primary's action waits like a CLI's (spec-gaps #37).
- **Restart:** pending API actions are persisted; at start, `reconcile_actions_at_start` voids every offer (its connection is gone) and the action waits for the next serving connection.

- [ ] **Step 1: tests:**
  - `delivered_only_to_serving_connection_of_posting_key` (key K has two connections, only the second serves actions: the first receives nothing, the second receives `action`);
  - `other_component_of_same_participant_never_receives` (key K2 of the same participant serving actions gets nothing);
  - `wrong_connection_ack_ignored` (an `ack` with the right ID from K's other connection → `Ok`, the attempt stays pending, and times out after 5 s);
  - `stale_attempt_ack_ignored` (after a re-offer, an `ack` with the first ID does nothing; the new ID completes it);
  - `ack_timeout_reoffers_with_new_id` (two serving connections: after 5 s the first gets `cancel`, the second gets the action with a new `actionDeliveryId`);
  - `connection_close_reoffers`;
  - `waits_for_serve` (no serving connection: nothing sent; when a connection of K serves actions, it receives the action);
  - `revocation_before_delivery_discards` (revoke `notify` while the action waits: no `action` is ever sent, the record is gone);
  - `retired_key_discards` (unregister before delivery);
  - `record_expiry_ends_pending` (`advance(24 h)`);
  - `restart_after_consumption_reoffers` (`on_disk`; activate, `restart` before any serving connection; a new session of K serving actions receives it; the execution ID is unchanged);
  - `error_ack_marks_failed_action`.
- [ ] **Steps 2–5**, commit `07c: API action delivery`.

### Task 5: dry-run judging, the dry-run window, compile_draft, dry_run

**Files:** `router/dryrun.rs`, `node.rs` (`compile_draft`, `dry_run`), test `tests/dryrun.rs`.

The dry-run path: 10a validates the draft, builds a `DryRunRequest` whose `recorder` is 10a's `DryRunRecorder` (it judges each `act` with `judge` and records it), and calls `Node::dry_run`, which forwards it to `backend.dry_run` unchanged. 06 runs it under a fresh `GranteeId::DryRun(<ulid>)`. The actor records nothing: it never sees a dry run's host calls. `compile_draft` compiles with `GranteeId::DryRun(<ulid>)` and calls `backend.forget` on it after; both go to the backend from the `Node` handle, without an actor turn. `charge_dry_run` is one actor turn: `RollingWindow::admit` on bucket `dry-run` (limit 60 per hour, weight 1, `wnow_ms`), committed; over the limit → `RateLimited` with `retryAfterMs`. 10a calls it before every `automation.test` (§13.7 "dry runs").

`judge(snapshot, caller = owner/<draft id>, op, assume_requested, draft, handlers)` is a **prediction** (gap #30, Appendix E): `Ok` means "valid now, and accepted at run time once the requested grants are approved, subject to rate limits and the state then". It uses 07b's `authz::steps` functions on `&NodeSnapshot`, with the draft's own topics added (so implicit rights apply first).

| Check | Applied |
|---|---|
| JSON-profile decoding of the call's JSON texts | yes |
| Step 0 sizes: payload 64 KiB, wake payload 64 KiB, notification 64 KiB, KV key 256 bytes | yes |
| Step 0 rate limits (publish, notify, KV), step 10 limits (idempotency, `maxPerHour` and shares, per-topic rate, node budgets) | no |
| Step 1 pause, step 2 caller active | no (the draft is judged as an enabled automation) |
| Step 3 target active, step 4 object exists | yes, against the current snapshot |
| Step 5 implicit rights (the draft's own topics) | yes |
| Step 6 policy (`triggerableBy`, mode, `wakeableBy`, views) | yes → `policy-forbids` |
| Step 7 grants | replaced: the call's request key must be in `assume_requested`, else `not-granted` (never masked: the owner channel hides nothing) |
| Step 8 versions (topic `schemaVersion`; hosted wake against the draft's `entryVersions`) | yes |
| Step 9 payload schema; notification structure | yes |
| Hosted notify with actions and no action handler | yes → `not-permitted` |
| Hop and repetition limits, act authority, admission | no (a dry run is a root and is not a real invocation) |

- [ ] **Step 1: tests:**
  - `unrequested_wake_judged_not_granted`;
  - `wakeable_by_self_judged_policy_forbids`;
  - `own_topic_publish_needs_no_request`;
  - `judge_invalid_payload` (a wake payload missing a required field → `invalid-payload`);
  - `judge_ignores_rate_limits` (a notifier at its hourly limit is still judged `Ok`);
  - `judge_uses_authorize_steps` (for each 07b Task 2 pure case that has a `judge` counterpart, both return the same real code);
  - `judge_actions_without_handler_not_permitted`;
  - `dry_run_forwards_unchanged` (FakeBackend receives the `DryRunRequest` with the same recorder; the actor's state and the store are unchanged);
  - `dry_run_window_60_per_hour` (60 `charge_dry_run` calls pass, the 61st → `RateLimited` with `retryAfterMs`; after `restart` the count is kept; after `advance(60 min)` one passes);
  - `compile_draft_forgets_grantee` (FakeBackend sees `compile`, then `forget`, for the same `DryRun` grantee).
- [ ] **Steps 2–5**, commit `07c: dry-run judging`.

### Task 6: router integration (§17.1 inside the core)

**Files:** test `crates/bkbus-core/tests/flow_17_1.rs` (FakeBackend scripted per module: on invoke it plays the host calls the fixture's JS would make; `StubWakes` records wake requests). `TestNode::stub_wake_token(wake_id)` and `TestNode::activate_action(nid, aid)` (feature `testing`, without `dev-approval`; 07c adds both to `testing.rs` through `ext(07c)`) derives the wake's context from the recorded request with `derive_child(origin, listener)` and issues a wake token, as 09 will on delivery (stub: replaced by 09, which issues the token on the real `wake` notification; 11 checks it end to end).

- [ ] **Step 1: test** `mail_to_review_path` (§17.1 table):
  - GmailTray, TaskTray (C.1 verbatim, `launch` stored inertly) and Taskflow register (`conformance/fixtures/participants/{gmailtray,tasktray,taskflow}/`). Three automations (`conformance/fixtures/automations/{lupe-mail-js,agent-tasks,review-ready}/`) are proposed as one group and approved with `approve_all`.
  - GmailTray publishes `mail.received` (event `E1`, hops 0) → `lupe-mail`'s request to wake `dev.taskflow/agent.run` has `origin == Node { node_id: E1 }`; the derived wake context `W1` has `caused_by == E1`, hops 1.
  - TaskTray publishes `task.created` with `stub_wake_token(W1)` → event `E2` with `caused_by == W1`, hops 2, same generation; `agent-tasks` wakes again (`W2`, hops 3).
  - TaskTray publishes `task.status-changed` to `review` with the token of `W2` → `E3`, hops 4 → `review-ready` notifies: notification `N1`, `caused_by == E3`, hops 5.
  - `dev_activate_action(N1, "approve")` → action node `A1` (`caused_by == N1`, hops 0, a new generation) → a wake request for `task.update` with `origin == Node { node_id: A1 }`; its derived context has hops 1 in `A1`'s generation; the execution row records the intent.
  - `dev_trace(E1)` lists every node above under one `traceId`, with the exact parent IDs and hops asserted.
- [ ] **Step 2: test** `foreign_trigger_carries_true_source` (a grantee holding `trigger` on a `triggerableBy: granted` topic publishes: the listener's `DeliveredEnvelope.source.participant` is that grantee, never GmailTray; whether `lupe-mail` then declines to wake is the fixture's own logic and is asserted in 11 with the real JS).
- [ ] **Steps 3–5:** run, fix what fails (in 07a–07c code only), run, commit `07c: §17.1 flow inside the router`.

---

## Section acceptance

```bash
cargo test -p bkbus-core --features testing,dev-approval      # all of 07a–07c, including tokens, notify, actions, action_delivery, dryrun, flow_17_1
cargo test -p bkbus-core --lib
cargo clippy -p bkbus-core --features testing,dev-approval --all-targets -- -D warnings
cargo build -p bkbus-core     # no dev_* method without dev-approval
```
Grep check: `resolve_token` is the only caller of `TokenCodec::decode` (`rg "decode\(" crates/bkbus-core/src/router` lists only `tokens.rs`), and no file outside `actions.rs` sends `ServerNotification::Action`.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-07c.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/07c-router-notify.md (read it) under
docs/plans/m1-core-slice/00-architecture.md ("Trace contexts and tokens", "Action delivery", "Authorization") and
docs/spec.md §10.4, §11.6, §12.1-12.4, §13.6 and Appendix E. Work read-only. Look for: a token path other than
resolve_token; wrong caused_by, hops or generation from a token or an action; forged, stale and unverifiable tokens
confused or not recorded with the presenter; an action delivered to a connection of another key or one not serving
actions; an ack accepted from the wrong connection or for an old attempt; pending actions or executions lost or
rerun across a restart; delivery after revocation; judge applying a check it claims not to, or omitting one it lists.
Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```
Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/07c-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the unit's last commit with:
- the commit range;
- for 08: `ServerNotification::Action` carries `ActionDeliveryParams`; `Session::ack` reaches `Actions` through 07a's `on_ack` chain; `NotifyResult` and `PublishResult` carry `traceWarning`;
- for 09: `TraceState::issue_token(wake_id, ctx, TokenKind::Wake, now)` for wake deliveries, `resolve_token` for `Session::wake`'s `traceToken`, `on_wake_started`/`on_wake_final` feed executions, `stub_wake_token` to delete when the real delivery lands;
- for 10a: `judge`, `RequestSet`, `charge_dry_run`, `compile_draft`, `dry_run`, `dev_activate_action`, `dev_inbox`, `dev_trace`; `judge`'s result is a prediction (`would-accept`);
- the stubs remaining in the router after 07c (only `StubWakes`, replaced by 09).
