# 07c. Router: notifications, actions and trace tokens

**Goal:** the amendment for dry-run judging, trace tokens (the codec, the one resolve path used by publish, wake and notify, and the per-use log), the owner-interruption budget, `notify` with its inbox and action records, action activation with persisted executions, action delivery (hosted actions through 07b's scheduler, API-posted actions to a serving connection of the posting component key), dry-run judging, and the router-level §17.1 integration test.

**Crates:** `crates/bkbus-core` (adds `chacha20poly1305`, `unicode-segmentation`); `crates/bkbus-proto` (adds `InboxEntry`, `TraceNodeInfo`, `StaleParent` to `bkbus_proto::owner`; `TokenState` is 07b's, already ungated in `bkbus_proto`).

**Spec passages (read before starting):** §5.3 (display strings, identifier grammar), §10.4 (all of it), §11.5 (step order for notify), §11.6, §12.1–12.4, §13.6 (dry runs), §13.7 (notification and action-record limits), Appendix B.2 (`notify`, `ack`), B.3 (`action`, `cancel`), Appendix E (`DryRunResult`, the paragraph on `would-accept`). Amendment: one, for gap #30, written in Task 0 with the next free number and Sol-reviewed with the unit.

**Prerequisites:** 07b merged. Read `handoff.md`, `00-architecture.md` ("Trace codec", "Router parts and hooks", "Command outcomes", "Owner wire types", and the contracts "Trace contexts and tokens", "Action delivery", "Worker authority" and "Authorization" are normative here), 07a's Interfaces (`RouterCtx`, `RouterPart`, `TurnResult`, `Refusal`, `RefuseExt`, `Effects`, `Sessions`, `StubWakes`, `TestNode`, `FakeStep`) and 07b's (`TraceState`, `Resolved`, `TokenUseResult`, `log_token_use`, `derive_child`, `log_node`, `Op::Notify`, `Op::ActionDelivery`, `Dispatch::enqueue_action`, `ActionWork`, `InvocationRecord`). Note the base commit.

## Global constraints

- `resolve_token` is the only place a presented token becomes a trace parent. It is pure: it writes nothing. Every operation that presented a token calls `log_token_use` exactly once in its turn, whether it created a node, was an idempotent repeat or was refused. A token never fails an operation; only a forged one adds `traceWarning: "invalid-trace-token"` to the result (§12.2).
- Handlers return `TurnResult<T>`, and so does every hook 07c implements (00 "Router parts and hooks", round 3 #1): `TurnResult<()>`, except `on_ack` (`TurnResult<bool>`) and `on_action_admit` (`TurnResult<Result<(), AdmitRefusal>>`).
- **Hooks never keep (00 "Command outcomes", round 4 #1).** A `Refusal` returned by a hook rolls the whole turn back, whichever variant it carries. A hook never swallows a store error: `?` returns it and the router rolls back. A business result a hook must commit is written and the hook returns `Ok`: a stale action found by `offer` in `on_served`, a hold that passed at a `Tick`, a failed re-check at start, and `on_action_admit`'s inner `Err(AdmitRefusal)` all commit as `Ok`. Only a command handler (the `Notify`, `DevActivateAction` and dry-run charge arms, and hosted notify in the `HostCall` turn) uses `Refusal::Keep` (`.keep()?`) for a refusal whose bookkeeping must survive: token-use records, an authorization denial's trace node, the hop-limit owner notice, a stale action's discard and its owner notice at activation, rate refusals that record nothing. A refusal after the turn changed state it must not keep is `Refusal::Discard`. Storage errors are `Discard` through `From<StoreError>`.
- **Cross-part calls are fallible too (00 "Router parts and hooks", round 5).** `Dispatch::enqueue_action` returns `TurnResult<Enqueued>`: it may schedule and write delivery nodes. 07c calls it with `?` in exactly two places, activation (Task 3, step 5) and restart (`reconcile_at_start`), so a store error there rolls the whole turn back. Both places **match** the `Enqueued` value; neither discards it (round 6). On `Enqueued::Queued` the execution stays `Pending`. On `Enqueued::ListenerSuspended(code)` nothing was queued, and 07c ends the execution in the same turn through `fail_unrun(ctx, execution_id, code)` (Task 3), the one finalizer the `StartFailed` and `LoadFailed` rows of `on_action_ended` also use: execution `Failed` with that code and no outcome, pending action `Failed`, inbox `failed-action` with that code, no `OwnerNotice` from 07c. Tests `activation_onto_load_failed_listener_fails_at_once` and `restart_onto_load_failed_listener_fails_at_once` (Task 3).
- **Trace writes are fallible.** 07b's `log_node`, `set_outcome` and `log_token_use` return `Result<(), StoreError>`; 07c calls each with `?`, so a failed trace write rolls the turn back with everything else. `interrupt_owner` returns `Result<(), StoreError>` too. Only `ctx.authorize`'s denial node uses `ctx.poison`, and the router checks poison before every commit (00).
- `Actions` keeps in-memory state (attempt deadlines, excluded connections, each primary hold's monotonic deadline, queued offers) and changes it only through a per-turn stage: `finish_turn(true)` applies it, `finish_turn(false)` drops it. Nothing done in a rolled-back turn is visible afterwards, and its `Effect::Send`s are dropped with the effects queue.
- 07c owns delivery of notification actions, hosted and API-posted alike (00 "Action delivery"). 09 has no action path.
- An action is delivered only after re-checking, at that attempt: record not expired, notifier active and holding `notify` (`ctx.authorize(Op::ActionDelivery)`; a `Denial` replies with `public` and logs `real`), and for hosted code the same code hash (07b's admission, then `on_action_admit`), for API-posted actions the posting key still paired (§10.4).
- Every **hosted** activation persists a stable execution ID, each wake intent (with its `delivered` flag from the acceptance) and the outcome with its classified error code, so the later rerun command can retry selectively (gap #35). An API-posted action has no execution: its pending action is its record (00 "Action delivery").
- Tests reach wakes only through `StubWakes`; live wake delivery and token propagation over the wire are asserted in 09 (wake tokens) and 11 (end to end) (#17).

## Review focus

1. **Token provenance.** Exact `caused_by`, hops and generation from a real token; forged (authentication failure under a held key only), stale and unverifiable kept apart; one use record per presenting operation, refused ones included, each with the presenter. Tests in Task 1.
2. **Action recipient.** Only a connection of the posting key that serves actions receives it; `ack` only from that connection, for that attempt, before its 5 s deadline. Re-offer goes to the next serving connection, never straight back to the failed one. Tests in Task 4.
3. **Action durability.** Consumption, execution IDs, wake intents and pending state survive restarts; revocation and key retirement stop delivery; an execution ends only when the handler and every wake are done; a hook failure rolls the turn back, and a business result commits as the hook's `Ok`. Tests in Tasks 3 and 4.
4. **Dry-run honesty.** `judge` applies exactly the listed static checks and the result is a prediction (amendment of Task 0). Tests in Task 5.

## Module layout (07c's files)

```
crates/bkbus-core/src/router/
  tokens.rs     TokenKind, the codec, TraceState::{issue_token, resolve_token (the real body)}, Node::dev_trace
  interrupt.rs  owner-interruption budget (replaces 07a's plain OwnerNotice handler)
  notify.rs     the Notify arm, notify_internal, hosted notify (replaces 07b's notify_hosted stub), inbox, action records, Node::dev_inbox
  actions.rs    Actions (the RouterPart): activation, executions, hosted and API delivery, ack, re-offer, primary hold, restart
  dryrun.rs     judge, RequestSet, Node::charge_dry_run, Node::compile_draft, Node::dry_run
crates/bkbus-proto/src/
  owner.rs      InboxEntry, TraceNodeInfo, StaleParent (in 07a's dev-approval-gated module)
```

## Interfaces

**Consumed:** 07a's `RouterCtx`, `TurnResult`, `Refusal`, `RefuseExt`, `RouterPart` (07c adds `actions: Actions` to `Router` at `ext(07c)` and routes the `Notify`, `DevActivateAction`, `DevInbox`, `DevTrace` arms; it implements `on_served`, `on_ack`, `on_conn_closed`, `on_tick`, `on_grants_changed`, `on_key_retired`, `on_automation_activated`, `on_action_admit`, `on_wake_started`, `on_wake_final`, `on_action_ended`, `reconcile_at_start`, `finish_turn`; return types as in Global constraints), `Sessions` (`conns_of`, `info(conn).component_key`, `serves_actions`, with the turn's staged serve flags), `Effect::{Send, OwnerNotice}`, `StubWakes`, `TestNode`, `FakeStep`, `Limits`, `RollingWindow`, `TokenBucket`; 07a's `TraceParent` (`Token { origin, presenter }`, `Stale { origin, presenter }`), `TokenOrigin`, `WakeStarted`, `WakeAccepted`, `WakeFinal`, `EndClass`; 07b's `TraceState` (its key, key ID and the two token TTLs that `load_or_create(store, limits)` keeps), `Resolved` (with `presenter`), `TokenUseResult`, `log_token_use` (it already writes the token record and the created node's token fields; returns `Result<(), StoreError>`), the `resolve_token` call sites, `derive_child`, `log_node` and `set_outcome` (both return `Result<(), StoreError>`), `action_context`, `ctx.authorize`, `Dispatch::enqueue_action` (returns `TurnResult<Enqueued>`), `ActionWork`, `InvocationRecord`, `TestNode::admit_at` (feature `testing`). From 04, used as is: `Poster { Hosted { listener_id, code_hash }, Component { component_key } }`, `InboxState` (with `Stale`), `PendingState`, `ExecutionState` (with `Pending`), `OutcomeKind`, and the inbox, action-record, pending-action and execution methods (`ack_pending_action(id, attempt, conn, at_ms)`, the `hold_until_ms` field of `PendingActionRow`, `trace_set_outcome`). From 06: `DryRunRecorder`, `DryRunRequest`, `DryRunReport`, `AdmitRefusal` (`Expired(Cutoff)`, `Ineligible`, `Unavailable`), `Cutoff`.

**Produced:**

```rust
// bkbus_proto::owner (feature dev-approval), shapes exactly as 00 "Owner wire types": TraceNodeInfo and StaleParent (Task 1), InboxEntry (Task 2).
// TokenState, Resolved, TokenUseResult and log_token_use are 07b's (Task 1 there); 07c does not redefine them.

// tokens.rs: the rest of 00 "Trace codec"
pub(crate) enum TokenKind { Wake /* token_ttl_ms, 24 h */, Action /* action_token_ttl_ms, 1 h */ }   // the TTLs TraceState holds, never Limits::default()
impl TraceState {
    pub fn issue_token(&self, origin_node_id: &str, ctx: &TraceContext, kind: TokenKind, now_ms: i64) -> String;  // 09 for wakes, 07c for actions;
                                                                                                                  // expiry = now_ms + the TTL for `kind` held by this TraceState
    pub fn resolve_token(&self, token: Option<&str>, presenter: &str, now_ms: i64) -> Resolved;                   // pure; replaces 07b's stub body
}
impl Node { #[cfg(feature = "dev-approval")] pub async fn dev_trace(&self, id: &str) -> Vec<TraceNodeInfo>; }
// private to tokens.rs: the XChaCha20-Poly1305 codec and its decode result; nothing else decodes a token

// interrupt.rs
pub(crate) fn interrupt_owner(tx: &mut WriteTx, budget: &mut InterruptBudget, cause: &str, text: &str, now_ms: i64) -> Result<(), StoreError>;
    // the caller passes a copy of the budget and keeps it only if the notice's transaction commits

// notify.rs
pub(crate) fn notification_content(n: &Value) -> Value;   // step 7 below: title and body cut at a grapheme boundary with "…", then sanitized;
                                                          // labels sanitized. The one content step: 10a's dry-run recorder calls it too
pub(crate) fn notify_internal(ctx: &mut RouterCtx, actions: &mut Actions, notifier: &Grantee, poster: Poster,
    has_action_handler: bool, n: Value, parent: TraceParent) -> TurnResult<NotifyResult>;
impl Node { #[cfg(feature = "dev-approval")] pub async fn dev_inbox(&self) -> Vec<InboxEntry>; }

// actions.rs
pub(crate) struct Actions;                                            // implements RouterPart; staged in-memory state
impl Node { #[cfg(feature = "dev-approval")] pub async fn dev_activate_action(&self, notification_id: &str, action_id: &str) -> Result<(), BusError>; }

// dryrun.rs (00 names it router::dryrun::judge)
pub struct RequestSet { /* request keys the draft is assumed to hold */ }
impl RequestSet { pub fn from_draft(grantee: &Grantee, draft: &ValidatedAutomation) -> RequestSet; }  // explicit + derived subscription requests
pub fn judge(snapshot: &NodeSnapshot, limits: &Limits, caller: &Grantee, op: &ActCall, assume_requested: &RequestSet, draft: &ValidatedAutomation, handlers: &HandlerSet)
    -> Result<(), BusError>;
impl Node {
    pub async fn charge_dry_run(&self) -> Result<(), BusError>;   // rolling 60/h window `dry-run`, persisted, WindowClock; rate-limited with retryAfterMs
    pub async fn compile_draft(&self, kind: ModuleKind, files: BTreeMap<String, Vec<u8>>, entry: String) -> Result<HandlerSet, CompileError>;
    pub async fn dry_run(&self, req: DryRunRequest) -> DryRunReport;
}
```

Token wire form (00 "Trace contexts and tokens"): unpadded base64url of `key_id(8) ‖ nonce(24) ‖ ciphertext ‖ tag(16)`, the AEAD over `postcard{ origin_node_id, trace_id, generation, hops, chain: Vec<[u8; 8]>, expires_at_ms }` with `aad = key_id`. Flipping a byte of the tag is a forgery. The bus never issues a token longer than 4 KiB: the hop limit keeps the chain at 16 × 8 bytes.

---

### Task 0: amendment for dry-run judging (gap #30)

**Files:**
- Create: `docs/amendments/NNNN-dry-run-would-accept.md` (the next free number; follow `docs/amendments/README.md`)

Appendix E says a dry run judges each call "as the real run would … within limits", but `judge` (Task 5) checks no rate windows. The amendment states, for Appendix E's `would-accept` paragraph: `would-accept` means the call passes the static checks of 07c Task 5's table, that is the size limits and §11.5 steps 3–6, 8 and 9, with step 7 replaced by "the draft requests this grant". Rate windows, idempotency and budgets (per-topic rates, `maxPerHour` usage and shares, node budgets) are not judged, because the draft holds no grant or share yet, with one exception: a static fact, a target entry whose current `maxPerHour` is 0, judged `{"refused": "rate-limited"}` **after** authorization and payload validation (so a zero-cap wake with an invalid payload is `invalid-payload`; an exhausted positive window stays `would-accept`; spec-gaps #71). The result is a prediction, not a promise. "Within limits" in Appendix E means the size limits and that one zero-cap check.

- [ ] **Step 1:** write the amendment from gap #30 of `spec-gaps.md` and the paragraph above. Sol reviews it with the unit.
- [ ] **Step 2: Commit** `07c: amendment for dry-run judging`.

### Task 1: trace tokens, the per-use log, owner interruptions, dev_trace

**Files:** `router/tokens.rs`, `router/trace.rs` (07b's `resolve_token` stub body moves to `tokens.rs`; its call sites in `publish.rs` and the `Wake` arm do not change), `router/interrupt.rs`, `router/mod.rs` (route `OwnerNotice` to `interrupt_owner`; the `DevTrace` arm), `crates/bkbus-proto/src/owner.rs` (`TraceNodeInfo`, `StaleParent`), tests `tests/tokens.rs` (feature `dev-approval`), a `#[cfg(test)]` module in `tokens.rs`, and `crates/bkbus-proto/tests/owner_trace.rs` (feature `dev-approval`).

`issue_token` sets the expiry from the TTL `TraceState` holds for the kind (`token_ttl_ms` or `action_token_ttl_ms`, kept by 07b's `load_or_create(store, limits)` from `NodeConfig.limits`), so `bkbusd-fixture --token-ttl-ms` reaches every wake token.

`resolve_token(token, presenter, now_ms)` classifies, exactly as 00 "Trace codec":
- `None` → `Resolved { parent: Root, warning: None, state: None, presenter }`.
- longer than `Limits::token_max_len` (4 KiB), not unpadded base64url, shorter than 8 + 24 + 16 bytes, or naming a key ID the bus does not hold (with no rotation in the slice, any other key ID) → `Unverifiable`: `Root`, no warning.
- authentication fails under the key it names, which the bus holds → `Forged`: `Root`, `Some(InvalidTraceToken)`.
- authentic and `expires_at_ms ≤ now_ms` → `Stale`: `TraceParent::Stale { origin, presenter }`, no warning.
- authentic and live → `Valid`: `TraceParent::Token { origin, presenter, names: Vec::new() }` (07b's `attach_names` fills `names`).

The presenter is the caller's participant ID, attached here, never decoded. `resolve_token` writes nothing.

**Per-use log (§12.2): 07b's, unchanged.** 07b's `log_token_use` already writes one `token` record per presenting operation (presenter, state, operation, and `result` `{ nodeId }`, `{ repeatOf }` or `{ refused: <code string> }`; under the origin's trace for `Valid` and `Stale`, else the created node's, else its own record ID) and, with `Node(id)`, writes `token`, `presentedBy` and, for `Stale`, `staleParent` onto the created node, whatever the state (00 "Trace codec"). 07b's API `Publish` arm already calls `resolve_token` first and `log_token_use` once on every exit; 09's `Wake` arm does the same. With this task's real `resolve_token`, those records now carry the real states. 07c adds the same calls to the API `Notify` arm (Task 2).

Owner interruptions (§12.3): one budget for every bus notice (hop limit, repetition, breaker, refused downstream, load failure, stale action): at most 1 per cause per 10 minutes (`interruptions_per_cause_ms`) and 10 per hour; the rest are coalesced into one summary inbox entry whose count is updated. `Effect::OwnerNotice` now runs `interrupt_owner` in its own post-commit transaction; a `StoreError` rolls that transaction back, the budget copy is dropped, and the error is logged (the turn that queued the notice has already committed).

`dev_trace(id)`: a trace ID, or any node or token-record ID in it, returns the trace's nodes and token records in order as `TraceNodeInfo` (00 "Owner wire types": field `id` for every entry; `kind` `token` for use records, with `operation` and `result` (`{ nodeId }`, `{ repeatOf }` or `{ refused: <code> }`) set only on those; `outcome` as the node's record holds it, for a wake node 09's kebab-case `WakeFinal` string, which 09 writes onto the original node with 04's `trace_set_outcome` (one node per ID, never a second row), `acked`, `acked-error`, … `not-running`) (gap #32).

- [ ] **Step 1: tests:**
  - `token_roundtrip` (issue for node `W1` with hops 1 and a chain of one key; resolve → `Token { origin, presenter, names }` with the same origin and `names` empty, as `resolve_token` never reads the store);
  - `resolve_is_pure_and_attaches_presenter` (one token resolved for presenters `a` and `b`: each `Resolved` names its own presenter; the store's trace log is unchanged after both calls);
  - `publish_with_token_links_to_origin` (a token issued for a synthetic wake node `W1` (hops 1, generation `g1`); `Session::publish` with it: the event's `caused_by == "W1"`, hops 2, generation `g1`, same `traceId`; the event node has `presentedBy` = the participant and `token: "valid"`; one token record `{ operation: "publish", token: "valid", presentedBy, result: { nodeId: <event ID> } }` under `W1`'s trace);
  - `action_token_child_has_hops_one` (token for an action node: hops 0, new generation; a publish with it has hops 1 in that generation);
  - `tampered_ciphertext_is_forged` (issue a real token under the test key, flip one ciphertext byte, re-encode: `publish` succeeds, starts a new trace, returns `traceWarning: "invalid-trace-token"`; the event node has `token: "forged"` and `presentedBy` (written by `log_token_use`); a token record `forged` with `result.nodeId` = the event);
  - `tag_flip_is_forged` (flip one byte of the 16-byte tag: the same result as above);
  - `truncated_token_is_unverifiable` (40 bytes after decoding, shorter than 8 + 24 + 16: no warning, new trace, a token record `unverifiable`);
  - `non_base64url_token_is_unverifiable` (a `+` in the text: no warning, `unverifiable`);
  - `expired_token_is_stale_parent` (issue with the 24 h TTL; `clock().advance(24 h + 1 ms)`; `publish`: new trace, no warning; the event node has `token: "stale"`, `presentedBy` and `staleParent { traceId, nodeId }` naming the old trace and node; the token record is under the old trace);
  - `action_token_expires_after_1h`;
  - `short_token_ttl_makes_token_stale` (in `tokens.rs`'s test module, on `Store::open_in_memory`: `TraceState::load_or_create(&store, &Limits { token_ttl_ms: 1_000, ..Limits::default() })`; a `Wake` token issued at `t` resolves `Valid` at `t + 999` and `Stale` at `t + 1_000`; with the default limits the same token is still `Valid` at `t + 1_000`);
  - `unknown_key_id_is_unverifiable` (replace the clear key ID: no warning, new trace, `unverifiable` record);
  - `oversize_token_is_unverifiable` (4 097 bytes → `unverifiable`, no warning);
  - `hop_limit_from_token` (a valid token with hops 16 → `publish` refused `HopLimit`, distinct from any token warning; the token record `{ result: { refused: "hop-limit" } }` and the owner notice are both committed);
  - `refused_publish_keeps_token_record` (a valid token on a publish with the wrong `schemaVersion` → `schema-version-conflict`; the token record with `result: { refused: "schema-version-conflict" }` and the presenter is in the origin's trace);
  - `refused_forged_use_listed_by_its_own_id` (a forged token on a refused publish: `dev_trace(record ID)` returns exactly that record, `token: "forged"`, with the presenter);
  - `interruptions_coalesce_after_10_per_hour` (12 causes in an hour → 10 entries plus one summary with count 2);
  - `same_cause_once_per_10_min`;
  - `dev_trace_by_node_id` (by a node ID and by a token-record ID: the whole trace, each entry with `id`);
  - in `bkbus-proto`: `trace_node_info_roundtrip` (`TraceNodeInfo` with `token`, `presentedBy`, `staleParent`, `operation`, `result` serializes camelCase, `TokenState` kebab-case; an unknown field is refused).
- [ ] **Steps 2–5:** run (fail), implement, run (pass), commit `07c: trace tokens, per-use log and owner interruptions`.

### Task 2: notify, inbox, action records

**Files:** `router/notify.rs`, `router/invoke.rs` (replace `notify_hosted` with a call to `notify_internal`), `router/mod.rs` (the `Notify` and `DevInbox` arms), `crates/bkbus-proto/src/owner.rs` (`InboxEntry`), test `tests/notify.rs` (feature `dev-approval`).

Order (00 "Authorization"); every refusal below is `Keep`, since nothing the turn must undo has been written before the inbox row:
1. Decode: API params are profile-checked (08); the hosted notification text is parsed strictly (`InvalidPayload`).
2. Trace parent: API → `r = resolve_token(traceToken, participant)` then `attach_names(tx, &mut r)?` (07b), parent `r.parent`; hosted → the invocation's `TraceParent::Node` and no token. Resolving first lets every exit below log the use.
3. Step 0 (notifier): no size check (§10.4 has no whole-notification limit; the text is bounded only by its transport, the 8 MiB WebSocket message for the API and the module's linear memory for hosted calls). §10.4's own limits are 07b's step 9, run once, live and in `judge` alike (`InvalidPayload` for more than 3 actions, a label over 32 characters, bad or duplicate action IDs and `data` over 4 KiB); `title` and `body` are never refused, they are cut at step 7 (test `long_body_is_cut_not_refused`: a 70 000-character body is accepted and stored cut to 300 characters); the burst bucket (`limits.notify_burst`, refilling at `limits.notify_per_hour`) and the rolling `limits.notify_per_hour` window `notify:<grantee>` (5 and 30 by default) are **checked** here (`RateLimited` with `retryAfterMs`) and charged at step 10 with the accepted notification, so a refused notify uses no budget. The bucket take is staged.
4. Steps 1, 2, 7, 9: `ctx.authorize(notifier, Op::Notify { notification })`; a `Denial` replies with its `public` error and its `real` code goes to the token record (step 11). Every notifier needs a `notify` grant, automations included; the structural refusals (actions, labels, IDs, `data`) are step 9 in 07b.
5. Actions posted while `has_action_handler` is false → `NotPermitted` (§10.4). Hosted: the active version's `HandlerSet.action` (as 07b's `slot_ceiling` reads it). API: always true; serving is checked at delivery.
6. Step 10: `derive_child` (`HopLimit`, with its owner notice); charge the bucket and window.
7. Content (`notification_content`): `title` cut to 80 characters and `body` to 300, at a grapheme boundary (`unicode-segmentation`), ended with "…"; then both sanitized as display strings (§5.3); labels sanitized (never cut).
8. Inbox row with `put_inbox` (sealed content, cap 1 000, oldest evicted), state `Shown`. The slice has no OS notifications, so the node-wide 120/h limit (inbox only beyond it) changes nothing and is not implemented.
9. With actions: `put_action_record` with the notifier, the permitted action IDs, the notification's trace node ID and `TraceContext`, expiry 24 h, and the poster: `Poster::Hosted { listener_id, code_hash }` or `Poster::Component { component_key }` (the session's key); caps 50 per notifier and 1 000 in total, oldest evicted.
10. Trace-log `notification` node (`log_node(..)?`); `notificationId` = the node ID (ULID). Result `NotifyResult { notificationId, traceWarning: r.warning }`.
11. API, a token presented: `log_token_use(&r, "notify", Node(notification ID) | Refused(code))?` on every exit after step 2, with `code` the real one (`Denial.real` for an authorization denial, never the masked public code). A store error from it rolls the turn back (`Discard`), the refusal included.

`dev_inbox()` returns the inbox as `InboxEntry` (00 "Owner wire types"), newest first, `state` in kebab-case (`stale` included).

- [ ] **Step 1: tests:**
  - `notify_needs_grant_for_automations` (hosted, no grant → `not-granted` in the `HostReply`);
  - `title_500_chars_cut_to_80_with_ellipsis` (§10.4 M1 fixture);
  - `cut_respects_grapheme_clusters` (an emoji ZWJ sequence at the boundary is not split);
  - `label_33_chars_refused`, `four_actions_refused`, `duplicate_action_ids_refused` (through `Session::notify`, the codes from step 9);
  - `actions_without_handler_not_permitted` (hosted, `HandlerSet.action == false`);
  - `notify_burst_5_then_rate_limited` (granted notifier, other limits with headroom);
  - `notify_limits_are_configured` (`notify_burst = 2`, `notify_per_hour = 3`: two at once, the third `RateLimited`; after the bucket refills, the fourth in the hour is refused by the window);
  - `refused_notify_charges_nothing` (5 notifies refused at step 9, then 5 valid ones pass before the burst is empty);
  - `notify_child_of_event` (hosted notify from an invocation of event `E3` with hops 4: notification `caused_by == "E3"`, hops 5);
  - `notify_forged_token_warns` (API notify with a tampered token: accepted, `traceWarning` set; the token record names the notification);
  - `refused_notify_keeps_token_record` (a valid token on a notify refused `RateLimited`: the token record `{ operation: "notify", result: { refused: "rate-limited" } }` is committed);
  - `action_record_stores_poster` (API notify with actions from component key K: `Poster::Component { K }`; hosted: `Poster::Hosted { listener_id, code_hash }`);
  - `action_record_caps_evict_oldest`;
  - `dev_inbox_lists_entries` (`InboxEntry` with the cut title and the actions).
- [ ] **Steps 2–5**, commit `07c: notify, inbox, action records`.

### Task 3: action activation, executions, hosted actions

**Files:** `router/actions.rs`, `router/mod.rs` (`ext(07c)`: the `actions` field; the `DevActivateAction` arm), test `tests/actions.rs` (feature `dev-approval`).

`dev_activate_action(notification_id, action_id)`:
1. Paused → `BusPaused`; notifier inactive → `ParticipantDisabled`; both refused **without consuming** the record (§10.4), `Discard` (nothing written).
2. In one transaction: `consume_action_record` (consumed, expired or unknown action → `NotPermitted`, `Discard`); then the delivery checks: `ctx.authorize(notifier, Op::ActionDelivery)`; hosted: code hash equal to the active hash; API: the posting key still paired (an active component row for it). A failed check makes the action **stale**: record discarded, inbox entry `InboxState::Stale` (`set_inbox_state`), `OwnerNotice` (cause `stale-action`); the reply is `NotPermitted` with `Refusal::Keep`, so the discard, the inbox state and the notice commit.
3. Allocate the action node: ID = ULID, context = `action_context(notification ctx, notification_id)` (same trace, new generation, hops 0, empty chain); trace-log `action` node (`log_node(..)?`). Inbox state `Acted`.
4. `put_pending_action` (poster copied from the record, action node, state `Waiting`). Hosted only: `start_action_execution` with `execution_id` (ULID), notification and action IDs, the grantee, listener and code hash, state `ExecutionState::Pending`, no wakes, no outcome, and the pending action's `execution_id` set to it. An API-posted action gets no execution row: its pending action is its record (00 "Action delivery"), so `action_executions` never holds a row without a grantee, listener and code hash.
5. Hosted: `dispatch.enqueue_action(ctx, ActionWork { execution_id, grantee, listener_id, version: code_hash, record_expires_at_ms: the consumed record's `expires_at_ms`, action: NotificationAction { notification_id, action_id, data, trace: {traceId, hops: 0} }, parent: TraceParent::Node { node_id: action node, ctx: action ctx, names: [] } })?`. It returns `TurnResult<Enqueued>` (round 5): a `Refusal` from it rolls the activation back, the consumed record included. The arm matches the value (round 6): `Enqueued::Queued` → the execution stays `Pending` and the arm returns `Ok(())`; `Enqueued::ListenerSuspended(code)` → nothing was queued, the arm calls `fail_unrun(ctx, execution_id, &code)?` and returns `Ok(())`, so the consumption, the action node and the failed execution commit together (as `primary_not_connected_not_running_at_once` does for an API action). A queued action takes a slot under the grantee's ceiling and goes through admission and authority like dispatch (07b); `act` from it is allowed (`HandlerMode::Action`); default wake keys use `cause_id = execution_id`.
6. API: Task 4.

**Admission** (00 "Worker authority", action branch). 07b's admit turn checks the record's expiry (a passed one is `AdmitRefusal::Expired(Cutoff::EventExpiry)`), `authorize(Op::ActionDelivery)` and the code hash, then calls `on_action_admit(ctx, execution_id, version) -> TurnResult<Result<(), AdmitRefusal>>`. 07c checks that the pending action still exists in `Waiting` (not discarded by revocation, key retirement, version activation or expiry since it was queued) and that the execution is `Pending`; otherwise it returns `Ok(Err(AdmitRefusal::Ineligible("action discarded")))`: the inner `Err` is the business result, and the turn commits. On success it moves the pending action to `Running` (`set_pending_action_state`) and the execution with 04's `run_action_execution(execution_id, now_ms)` (`Pending` → `Running`, runs + 1) in this turn, so `Running` is committed before `Invoke` is sent (§10.4). A store error in either write returns the `Refusal` (`?`), so the admit turn rolls back both (hooks never keep). Whenever the admit turn rolls back, the pool gets `AdmitRefusal::Unavailable` and the end arrives as `NotAdmitted(Unavailable)` (the table below, round 5).

**Executions** (hosted actions only; `Actions` as `RouterPart`):
- `on_wake_started(ctx, &WakeStarted)`: 07b calls it only for a **new** wake (`!acc.repeated`, round 3 #8). An idempotent repeat records no intent: the original wake's single final reaches the execution that recorded it, and an execution whose only wake calls were repeats ends when its handler does. When `execution` is `Some((execution_id, ordinal))`, `record_action_wake` with the execution ID, the ordinal, `req`'s key, target and payload (sealed), `acc.wake_id`, the current run, and `delivered = acc.delivered_now`, in the same transaction, before the reply returns the `wakeId` to the handler (§10.4). No lookup into 07b's records is needed.
- A wake delivered in its accepting turn is recorded delivered by the insert above (`acc.delivered_now`); 09 does not call `mark_action_wake_delivered` in that turn, since the intent row does not exist yet. Only a wake first held (or re-offer-pending) and delivered in a later turn is marked by 09 with `mark_action_wake_delivered(wake_id)`, in the transaction that moves its journal row to `Delivered` (a no-op for wakes no action started). 07c assumes nothing else about 09's wake states.
- `on_wake_final(ctx, wake_id, f)`: `action_wake_by_wake_id`, then `finish_action_wake` with the final (`Acked`, `AckedError` with its text cut to 1 KiB and sanitized, `AckTimeout`, `HoldExpired`, `Revoked`, `ConnectionLost`, `LostInRestart`, `NotRunning`, `ContractChanged`); then try to finish the execution.
- `on_action_ended(ctx, execution_id, &EndClass, code)` (07b calls it for every end of an action invocation, with the class and code of 00's `EndClass` table; 07c derives no code of its own and tells the `NotAdmitted` rows apart by the code). 07c applies the table's last column:

  | `EndClass` (code) | Handler ran | Execution | Pending action, inbox |
  |---|---|---|---|
  | `Ok` | yes | `record_action_handler_end(Some(Ok), None)`; ends when every wake is final | per Finishing |
  | `RefusedDownstream` (the refused `act`'s code), `Error` (`error`), `Trap` (`trap`), `Timeout` (`timeout`) | yes | `record_action_handler_end` with that `OutcomeKind` and code | `failed-action` with the code, once finished |
  | `Crashed` (`crashed`) | yes | `record_action_handler_end(Some(Error), "crashed")` | `failed-action`, once finished |
  | `Expired` (`expired`) | yes | `record_action_handler_end(None, code)` | `failed-action`, once finished |
  | `Collateral` (`interrupted`) | yes, or no `Invoke` was sent after the admit turn committed `Running` (the worker died while the admit reply was pending, round 5, or after the ticket arrived and before the `Invoke` frame was written, round 6) | `record_action_handler_end(None, "interrupted")` | `failed-action` with `interrupted`, once finished |
  | `StartFailed` (`start-failed`), `LoadFailed` (`load-failed`) | no | ends at once through `fail_unrun(ctx, execution_id, code)` | pending `Failed`, inbox `failed-action` with the code; 07c queues no `OwnerNotice` (07b queues the one notice for `StartFailed` and for a load failure) |
  | `NotAdmitted` (`expired`: `NotAdmitted(Expired(EventExpiry))`, the record expired) | no | ends at once: `end_action_execution(Failed, None, "expired")` | pending `Failed`, inbox `stale`; no owner notice |
  | `NotAdmitted` (`not-started`: `NotAdmitted(Expired(ListenerDeadline))`, the listener deadline passed before `Invoke`; the record still has time) | no | ends at once through `fail_unrun(ctx, execution_id, "not-started")` | pending `Failed`, inbox `failed-action` with `not-started`; no owner notice |
  | `NotAdmitted` (`not-admitted`: `NotAdmitted(Ineligible)`) | no | ends at once: `end_action_execution(Failed, None, "not-admitted")` | pending `Failed`, inbox `stale`, `OwnerNotice` (cause `stale-action`) |
  | `NotAdmitted` (`storage-unavailable`: `NotAdmitted(Unavailable)`, the admit turn rolled back; the record and grant may still be valid, round 5) | no | ends at once through `fail_unrun(ctx, execution_id, "storage-unavailable")` | pending `Failed`, inbox `failed-action` with `storage-unavailable`, never `stale`; no owner notice |

  A class whose handler ran arrives with the execution `Running` (`on_action_admit` ran). `Collateral` arrives with the execution `Running` too when no `Invoke` was sent: the admit turn committed `Running`, and the worker died in either pre-send window, while the admit reply was pending or after the ticket arrived and before the `Invoke` frame was written. 06 keeps the invocation tied to that worker until the frame is written and reports `Killed(Collateral)` once, after the admit reply (00 "Pool report per cause", rounds 5 and 6). The router sees the same report in both windows. No wake exists then, so the execution finishes in that turn, `Failed` with `interrupted`.
  **`fail_unrun(ctx, execution_id, code) -> TurnResult<()>`** (private to `actions.rs`, round 6) is the one finalizer for an execution whose handler never ran and that ends `failed-action`: `end_action_execution(Failed, None, code)`, pending action `Failed`, inbox `failed-action` with the code, and the execution's in-memory state dropped; it queues no `OwnerNotice`. A pending action or inbox row already removed is skipped, never an error. The `StartFailed`, `LoadFailed`, `not-started` and `storage-unavailable` rows above and both `Enqueued::ListenerSuspended(code)` paths (activation step 5 and `reconcile_at_start`) call it; nothing else writes that combination. A class whose handler never ran may arrive with the execution `Pending` (admission refused it, the admit turn rolled back (`Unavailable`), or the worker failed to start or load before `admit`) or `Running` (the supervisor found the ticket expired before sending `Invoke`, 00 "bkbus-worker-proto"); either way no wake exists and it ends at once.
  **Load failure of a queued action (00 "Worker authority", round 5).** In the turn that suspends a listener for a load failure, 07b calls `on_action_ended(ctx, execution_id, &EndClass::LoadFailed, Some("load-failed"))` for every queued `ActionWork` of that listener, by execution ID, including one dropped by a scheduler-side `CodeTooLarge` before any invocation started. No invocation record exists for it. 07c finds the execution `Pending` and ends it by the `LoadFailed` row, through `fail_unrun`: `Failed` with `load-failed`, pending action `Failed`, inbox `failed-action`, so no persisted action stays `Pending`. Rows already removed (a discarded pending action, an inbox row `expire_notifications` deleted) are skipped, never an error. The execution row is never removed by a discard (04's `discard_actions_of_*` remove records and pending actions only), so an execution whose pending action was discarded while it was queued is still finalized here, on its own.
  A store error in this hook (or in `on_wake_final`) rolls the whole turn back (the `Ended` turn, or 07b's suspension turn for a load failure); 07b keeps the report (`Ended` or the compile report) and re-runs it on the next tick (00 "Internal completion events are retried"), so the hook runs again with nothing of the failed run left.
- **Finishing** runs from whichever of the two hooks completes the execution: the handler has ended (`handler_ended_at_ms` set) **and** every recorded wake is final. Then `end_action_execution` with `Succeeded` (handler `Ok` and every wake `Acked`) or `Failed` with the classified error code (the handler's code, else the first failed wake's final kind); the pending action becomes `Done` or `Failed`; a failure sets the inbox to `failed-action` with the text (the recipient's error text for `AckedError`, else the code) (gap #35). The execution keeps the per-wake intents and outcomes for the later rerun command.
- `on_grants_changed(ctx, ch)` for a `notify` grant that is `Revoked`, `Expired` or `Deleted`: `discard_actions_of_notifier(notifier)` (records and pending actions not yet running, §11.6), and drop their in-memory state. A hosted action already queued in 07b keeps its `Pending` execution row: admission refuses it, and `on_action_ended` finalizes that execution on its own. `on_grantee_blocked` discards nothing: a disabled or suspended notifier's pending actions stay, and the next attempt finds them stale.
- `on_key_retired(ctx, participant, key_spki)`: `discard_actions_of_component_key(key)` and drop their in-memory state, cancelling an open attempt. This is the only hook through which unregister discards a key's actions.
- `on_automation_activated(ctx, id, old, _)`: discard the action records of the old version (§9.6), with their `Waiting` pending actions; an old-version action already queued in 07b is refused at admission.
- `reconcile_at_start` (`reconcile_actions_at_start`): a hosted execution in state `Running` → outcome `unknown`, inbox `outcome-unknown`; not rerun (§10.4). A hosted pending action whose execution is still `Pending` → re-checked (step 2's checks; a failure makes it stale and ends its `Pending` execution `Failed` with code `not-admitted` through `end_action_execution`, and the hook returns `Ok` so both commit; test `restart_stale_pending_action_fails_execution`) and enqueued again with `dispatch.enqueue_action(ctx, ..)?` (round 5), with the same execution ID and `record_expires_at_ms` = the pending action's `expires_at_ms` (copied from the record at activation). The hook matches the `Enqueued` value as activation does (round 6): `Queued` → the execution stays `Pending`; `ListenerSuspended(code)` (the listener was suspended before the restart, so nothing is queued and no load failure will report it) → `fail_unrun(ctx, execution_id, &code)?`, and the hook returns `Ok` so it commits (test `restart_onto_load_failed_listener_fails_at_once`). Part order puts `Wakes` before `Actions`, and the router drains `wake_finals` after each part call, so wakes 09 finals as `LostInRestart` reach `on_wake_final` first: an execution whose handler had already ended is then finished as `Failed`, not shown as unknown.

- [ ] **Step 1: tests:**
  - `action_consumed_once` (a second activation → `NotPermitted`);
  - `action_refused_while_paused_keeps_record` (then resumed: activation succeeds);
  - `action_refused_while_notifier_inactive_keeps_record`;
  - `action_starts_new_generation` (StubWakes: the handler's wake request has `origin == Node { node_id: action node }` with hops 0 in a new generation, same `traceId`; `caused_by` of the action node is the notification);
  - `action_wake_keys_from_execution_id` (`KeySpec::Default { cause_id: execution_id, .. }`);
  - `action_uses_grantee_slots` (an automation whose dispatch invocation is running: the action runs alongside it, ceiling 2; a second action waits);
  - `execution_pending_until_admitted` (the action module has **no** FakeBackend script, so the fake holds the invocation at admission: it receives the `InvocationRequest` and never calls `admit`. After activation `fake().requests()` holds the action invocation and the execution is `Pending`; the test then admits it itself with 07b's `admit_at(invocation_id, clock().now())` → a ticket, and the execution is `Running` (runs 1) after that turn; `fake().end(invocation_id, Outcome(Ok))` → `Succeeded`, pending action `Done`);
  - `pending_action_expires_before_readiness` (`hold_ticks().await` first, so `expire_notifications` does not run; FakeBackend script `[AdvanceClock(24 h + 1 ms), Admit { after: 0 }, ..]`: admission refused `Expired(EventExpiry)`, so the handler is never invoked and makes no host call; the execution never reaches `Running` and ends `Failed` with code `expired`; no wake request; inbox `stale` and no `OwnerNotice`; the pending action `Failed`);
  - `expired_after_admit_finishes_running_execution` (round 4 #11: `hold_ticks().await`, so `expire_notifications` does not run; the action module has no script, so the fake holds the invocation at admission as in `execution_pending_until_admitted`; the notification's record is activated 50 ms before its expiry (`advance(24 h − 50 ms)` after notify); `admit_at(invocation_id, clock().now())` → a ticket with `cutoff == EventExpiry`, and the execution reads `Running` (runs 1); `clock().advance(51 ms)`, then `fake().end(invocation_id, NotAdmitted(Expired(EventExpiry)))`, the supervisor's end when that ticket passed before `Invoke`: the execution is `Failed` with code `expired` and no outcome, the pending action `Failed`, no wake request, inbox `stale` and no `OwnerNotice`);
  - `not_started_action_fails_with_record_time_left` (round 4 #4, #11: `hold_ticks().await`; the record has about 24 h left; the action module has no script; `admit_at(invocation_id, clock().now())` → a ticket with `cutoff == ListenerDeadline`, and the execution reads `Running`; then `fake().end(invocation_id, NotAdmitted(Expired(ListenerDeadline)))`, the supervisor's end when the listener deadline passed before `Invoke`: the execution is `Failed` with code `not-started` and no outcome, the pending action `Failed`, no wake request, inbox `failed-action` with `not-started` (never `stale`), no `OwnerNotice`);
  - `discarded_action_refused_at_admission` (no script for the action module, so the fake holds the invocation at admission as in `execution_pending_until_admitted`; activate; revoke `notify`: the pending action is discarded, the execution row stays `Pending`; `admit_at(invocation_id, clock().now())` → refused `Ineligible` by 07b's `authorize(Op::ActionDelivery)`; `fake().end(invocation_id, NotAdmitted(Ineligible("not-granted")))`, as the pool reports that refusal: the handler is never invoked, no wake request; the surviving execution is finalized on its own, `Failed` with `not-admitted`, though its pending action is gone; inbox `stale` with one `OwnerNotice`);
  - `admit_rollback_fails_action_storage_unavailable` (round 5: the action module has no script; activate; `recording_part().fail_after_write("on_action_admit")` (`RecordingPart` runs after `Actions`, so `Actions` has already staged `Running`); `admit_at(invocation_id, clock().now())` → `Err(AdmitRefusal::Unavailable)`; the admit turn rolled back: the execution is still `Pending` (runs 0), the pending action `Waiting`; `fake().end(invocation_id, NotAdmitted(Unavailable))`: the execution is `Failed` with code `storage-unavailable` and no outcome, the pending action `Failed`, no wake request, inbox `failed-action` with `storage-unavailable` (never `stale`), no `OwnerNotice`; the notifier's `notify` grant is unchanged and active, and the active code hash is the one the action was queued with);
  - `load_failure_finishes_queued_action` (round 5: `TestNode::on_disk`; the action module has no script; activate, so the execution is `Pending` and the fake holds the invocation; `fake().on_compile` now returns a module whose `code` is `MAX_GRANTEE_CODE_BYTES + 1` bytes; `restart` without shutdown: `reconcile_at_start` enqueues the action again, the cache is cold, the compile fails the scheduler's code-cap check (`CodeTooLarge`), and once that compile report's turn has run: the listener is `load-failed`, `fake().requests()` gained no request after the restart, the execution is `Failed` with code `load-failed`, no outcome, runs 0; the pending action `Failed`; inbox `failed-action` with `load-failed`; exactly one `OwnerNotice`, 07b's load-failure notice, none from 07c);
  - `activation_onto_load_failed_listener_fails_at_once` (round 6: `TestNode::on_disk`; the notifier's notification with an action is posted; the listener is then seeded `load-failed` through `TestNode::store()` (04's `set_listener_load_error(grantee, listener_id, Some("x"))` in one write) and the node `restart`s, so the actor loads the suspended state, as a real suspension survives a restart (07b `later_load_failure_suspends`); `dev_activate_action` → `Ok(())`; in that one turn the record is consumed (a second activation → `NotPermitted`), the action node is logged, and the execution is `Failed` with code `load-failed`, no outcome, runs 0; the pending action `Failed`; inbox `failed-action` with `load-failed`; `fake().requests()` and `fake().calls()` gained nothing (no compile, no invocation); no `OwnerNotice`);
  - `restart_onto_load_failed_listener_fails_at_once` (round 6: `TestNode::on_disk`; the action module has no script; activate, so the execution is `Pending` and the fake holds the invocation; seed the listener `load-failed` through `TestNode::store()` as above; `restart` without shutdown: `reconcile_at_start`'s re-check passes, `enqueue_action` returns `ListenerSuspended("load-failed")`, and once start has finished: the execution is `Failed` with code `load-failed`, no outcome, runs 0 (never `unknown`, never left `Pending`); the pending action `Failed`; inbox `failed-action` with `load-failed`; `fake().requests()` gained no request after the restart; no `OwnerNotice`);
  - `collateral_before_invoke_finishes_running_execution` (rounds 5 and 6, 00 "Pool report per cause": the action module has no script; activate; `admit_at(invocation_id, clock().now())` → a ticket, the execution reads `Running` (runs 1); `fake().end(invocation_id, Killed(Collateral))`, as the pool reports a worker lost after the admit turn committed and before the `Invoke` frame was written (06 tests both pre-send windows; the router sees the same report for either): the execution is `Failed` with code `interrupted` and no handler outcome, the pending action `Failed`, no wake request, inbox `failed-action` with `interrupted`, no `OwnerNotice`);
  - `start_failed_action_fails_at_once` (script `[End(StartFailed("spawn"))]`, no `Admit`: the execution, still `Pending`, ends `Failed` with code `start-failed` and no outcome; pending action `Failed`; inbox `failed-action` with `start-failed`; exactly one `OwnerNotice`, 07b's start-failure notice, and none from 07c);
  - `action_ended_store_failure_rolls_back_and_retries` (round 4 #1, #11: `hold_ticks().await`; the action module has no script; `admit_at(invocation_id, clock().now())`; the execution reads `Running`; `recording_part().fail_after_write("on_action_ended")`; `fake().end(invocation_id, Outcome(Ok))`, no wakes: the `Ended` turn rolls back, so the execution is still `Running` with no `handler_ended_at_ms` and the pending action `Running`; `tick()` re-runs the kept report: the execution is `Succeeded`, the pending action `Done`, and `recording_part().calls()` shows `on_action_ended` twice);
  - `handler_end_codes_follow_endclass_table` (three actions, no wakes, scripts `[Admit, End(WorkerCrashed)]`, `[Admit, End(Killed(Collateral))]`, `[Admit, End(Outcome(Trap(..)))]`: executions `Failed` with (`handler_outcome`, `code`) = (`Error`, `crashed`), (none, `interrupted`), (`Trap`, `trap`); each inbox `failed-action` with that code, never the trap text);
  - `wake_intent_recorded_before_reply` (the execution row holds the wake's target, key and payload in the same turn as the `wakeId` reply);
  - `wake_intent_delivered_now_persists` (`TestNode::on_disk`; StubWakes scripted with two acceptances, `delivered_now: true` then `false`; the handler wakes twice; `restart`; `action_execution` reads ordinal 0 with `delivered == true` and ordinal 1 with `delivered == false`);
  - `action_ends_after_all_wakes_final` (`StubWakes::finish(w, Acked)` → execution `Succeeded`, pending action `Done`);
  - `handler_ok_then_last_wake_fails_marks_failed_action` (script `[Admit, Call(wake), End(Ok)]`: after the handler ends the execution is still `Running`, with `handler_outcome == Some(Ok)` and `handler_ended_at_ms` set; `StubWakes::finish(w, AckTimeout)` and a `tick` → execution `Failed` with code `ack-timeout`, inbox `failed-action`);
  - `acked_error_marks_failed_action` (`AckedError("revision conflict")` → inbox `failed-action` with the text);
  - `handler_error_marks_failed_action` (`End(Outcome(Error(..)))`, no wakes → execution `Failed` with code `error`, inbox `failed-action` with `error`);
  - `repeat_before_ack_single_intent` (StubWakes scripted: the first acceptance new (`w`), the second `repeated: true` with the same `w`; script `[Admit, Call(wake k), Call(wake k), End(Ok)]` with one explicit key and payload: `on_wake_started` ran once, `action_execution` has exactly one intent row (ordinal 0, `w`); the execution stays `Running` until `StubWakes::finish(w, Acked)`, then `Succeeded`, pending action `Done`);
  - `repeat_after_ack_execution_ends` (action 1's handler wakes with key `k`, `finish(w, Acked)`: execution 1 `Succeeded`. Action 2 of the same automation wakes with the same `k` and payload; StubWakes answers `repeated: true` with `w`; `End(Ok)`: execution 2 has no intent row and is `Succeeded` in the end turn, pending action `Done`; execution 1 is unchanged);
  - `superseded_code_makes_action_stale` (activation after a new version: `NotPermitted`, and the discard, inbox `stale` and the owner notice are committed);
  - `revoke_notify_discards_records`;
  - `disabled_notifier_keeps_pending_action` (`on_grantee_blocked` leaves the pending action; re-enabled before admission, it runs);
  - `restart_during_handler_is_unknown` (`TestNode::on_disk`; the action invocation admitted; `restart` without shutdown → execution `unknown`, not rerun, inbox `outcome-unknown`; this also shows `Running` was committed by the admission turn);
  - `restart_before_start_reenqueues` (activation committed, `restart` before the invocation was admitted → the action is enqueued again with the same execution ID, still `Pending`; it is then admitted and runs);
  - `restart_requeue_keeps_record_expiry` (`hold_ticks().await` first, as in `pending_action_expires_before_readiness`, so no `Tick` runs `expire_notifications` before admission; then as above, with the action module's script after the restart `[AdvanceClock(24 h + 1 ms), Admit { after: 0 }, ..]`: admission refuses it `Expired(EventExpiry)`, so the requeued `ActionWork` carries the record's expiry; the execution ends `Failed` with `expired`, inbox `stale`);
  - `review_ready_approve_wakes_task_update` (FakeBackend plays the §17.1 `review-ready` action handler: notify, activate `approve` → one wake request for `com.bearingkind.tasktray/task.update` with the scripted payload).
- [ ] **Steps 2–5**, commit `07c: action activation and executions`.

### Task 4: API action delivery

**Files:** `router/actions.rs`, test `tests/action_delivery.rs` (feature `dev-approval`; sessions are 07a seeded sessions with explicit component keys, `seeded_session(participant, primary, key)`).

Rules (00 "Action delivery", §10.4). An API-posted action has no execution row (Task 3); its pending action carries its whole state.
- **Recipients:** connections whose component key equals the record's `Poster::Component` key and that serve notification actions, in connection order. Another key of the same participant never receives it.
- **Attempt: the one offer path.** Every send of `action`, whether from activation, `on_served`, a re-offer or start, goes through one function, `offer(ctx, id, conn)`. It returns `TurnResult<()>`: a failed check writes its result and returns `Ok(())`, so the result commits even when `offer` runs inside a hook; only a store error is returned (`?`). Before every send it checks, in this order: the primary hold (the action has a hold deadline in the stage and `ctx.now ≥` it, monotonic → the action fails `not-running`: pending action `Failed`, inbox `failed-action` with `not-running`, nothing sent); the record (not expired); `ctx.authorize(notifier, Op::ActionDelivery)`; and that the key is still paired. A failure of the last three discards the pending action as stale (inbox `stale`, `OwnerNotice`). Otherwise: a fresh `actionDeliveryId` (ULID); `mark_action_delivered(id, attempt, conn, now_ms)` (which also clears `hold_until_ms`; the stage drops the hold deadline: the hold ends with the first delivered attempt) is **committed before** the notification is sent; the staged attempt records the connection and the monotonic deadline `now + action_ack_ms` (5 s); `Effect::Send(conn, ServerNotification::Action(ActionDeliveryParams { actionDeliveryId, action, timeoutMs: 5000, traceToken: issue_token(action node, action ctx, TokenKind::Action, now_ms) }))`.
- **ack:** `on_ack` returns `TurnResult<bool>`: `true` for any attempt ID it issued, `false` otherwise. The `ack` turn itself accepts it only when it comes from the attempt's connection, names the current attempt, `ctx.now < attempt deadline` and `ctx.now_ms <` the record's expiry. Then `ack_pending_action(id, attempt, conn, now_ms)` ends the pending action: `ok` → pending `Done`; `error` → pending `Failed` (`set_pending_action_state`), the text cut to 1 KiB and sanitized → inbox `failed-action`. Any other `ack` returns `{}` and changes nothing (B.2), whatever the next `Tick` would do.
- **Re-offer:** at a `Tick` past the attempt's deadline, or when its connection closes first: `withdraw_action_delivery(id, attempt, now_ms)`, `cancel({id})` where the connection is still open, and the failed connection is excluded. The next attempt goes to the next serving connection of the key **in connection order after the failed one**, skipping excluded ones, with a new `actionDeliveryId`. An excluded connection becomes eligible again only when it calls `serve` again. With no eligible connection the action waits.
- **Delivery on serve:** `Actions` does nothing in `on_serve`. In `on_served(ctx, conn)`, which sees the connection's new flags through `ctx.sessions`, a connection that now serves actions is removed from every exclusion set, and every waiting action of its key without a current attempt is offered to it through `offer`. A rolled-back serve turn sends nothing and leaves no attempt (the stage is dropped).
- **Initial hold (§10.4, gap #45, round 3 #9, round 4 #6):** at activation, if no connection of the key serves actions:
  - the key is the participant's **primary** component and one of its connections is open → the hold lasts 60 s of elapsed time. While the bus runs, its boundary is the monotonic deadline `ctx.now + action_hold_ms`, kept in the stage; a wall-clock change never moves it. `put_pending_action` persists `hold_until_ms = now_ms + action_hold_ms` (activation wall ms + 60 000), which is read only at restart. A `serve` before the deadline delivers the action through `offer`; at a `Tick` with `ctx.now ≥` the deadline and nothing delivered, the action fails `not-running`: pending action `Failed`, inbox `failed-action` with `not-running`. Because `offer` checks the same deadline before every send, a `serve` after it fails the action instead of delivering it, whether or not a `Tick` ran first;
  - primary with no open connection → fails `not-running` at once in the activation turn (no launch targets in the slice, as for a wake);
  - any other component (a CLI) → `hold_until_ms` is `None`; it waits until the record expires.
  Once an attempt was delivered (`hold_until_ms` cleared), re-offers continue until an `ack` or the record's expiry; the hold no longer applies.
- **Expiry:** `on_tick` runs `expire_notifications(now_ms)`; the pending actions whose record expired end, their attempts and holds are dropped, and an open attempt gets `cancel`.
- **Restart:** pending API actions are persisted with their `hold_until_ms`. `reconcile_actions_at_start` voids every offer (its connection is gone). For a never-delivered primary action, the remaining hold is `clamp(hold_until_ms − now_ms, 0, action_hold_ms)`: zero → it fails `not-running` at start (the hook writes it and returns `Ok`); otherwise its new monotonic deadline is `ctx.now + remaining`, so with an unchanged wall clock the restart keeps the original boundary, and a wall clock set back never grants more than 60 s. The `Tick` and `offer` checks apply to it as before (none of its connections can exist yet, so the not-connected rule does not apply at start). `hold_until_ms` itself is not rewritten. Any other waiting action waits for the next serving connection until the record expires.

- [ ] **Step 1: tests:**
  - `delivered_only_to_serving_connection_of_posting_key` (key K has two connections, only the second serves actions: the first receives nothing, the second receives `action`);
  - `other_component_of_same_participant_never_receives` (key K2 of the same participant serving actions gets nothing);
  - `wrong_connection_ack_ignored` (an `ack` with the right ID from K's other connection → `Ok`, the attempt stays pending, and times out after 5 s);
  - `stale_attempt_ack_ignored` (after a re-offer, an `ack` with the first ID does nothing; the new ID completes it);
  - `ack_just_before_deadline_accepted` (`advance(4 999 ms)`, then `ack` → `Done`);
  - `ack_after_deadline_ignored_then_reoffered` (`hold_ticks().await` first; two serving connections; `advance(5 s + 1 ms)` with **no** `tick`; the right `ack` from the right connection → `{}`, the pending action is still `Delivered`; then `tick` → the first connection gets `cancel`, the second gets `action` with a new `actionDeliveryId`);
  - `reoffer_skips_failed_connection_until_it_serves_again` (one serving connection: after the timeout it gets `cancel` and nothing else; it calls `serve({ notificationActions: true })` again → it receives the action with a new ID);
  - `connection_close_reoffers`;
  - `waits_for_serve` (CLI key, no serving connection: nothing sent; when a connection of K serves actions, it receives the action);
  - `rolled_back_serve_sends_nothing` (`hold_ticks().await` first, so no automatic `Tick` takes the failing commit; `fail_next_commit` on the serve turn that would offer: no `action` is sent, the pending action is `Waiting` with no attempt; the next `serve` offers it with a fresh ID);
  - `primary_hold_served_within_60s_delivered` (primary connected, not serving; activate: the pending action's `hold_until_ms` is activation wall ms + 60 000; `advance(59 s)`, `tick`; `serve` → `action` received, and `hold_until_ms` is now `None`);
  - `primary_hold_expires_not_running` (primary connected, not serving; activate; `advance(60 s)`, `tick` → inbox `failed-action` with `not-running`, pending action `Failed`; a later `serve` receives nothing);
  - `late_serve_after_hold_fails` (`hold_ticks().await` first; primary connected, not serving; activate; `advance(60 s)` with **no** `tick`; `serve({ notificationActions: true })` → no `action` is sent; in that serve turn the pending action becomes `Failed` and the inbox `failed-action` with `not-running`; a following `tick` changes nothing);
  - `wall_setback_does_not_extend_primary_hold` (round 4 #6: `hold_ticks().await` first; primary connected, not serving; activate at wall `W0`: `hold_until_ms == W0 + 60 000`; `clock().jump_wall(-10 min)`; `advance(60 s)` with **no** `tick`, so the wall clock reads `W0 − 9 min`, before `hold_until_ms`, while 60 s of monotonic time have passed; `serve({ notificationActions: true })` → no `action` is sent, and in that serve turn the pending action becomes `Failed` and the inbox `failed-action` with `not-running`. A second run of the same steps with `tick()` in place of the `serve` → the action fails `not-running` at that `tick`, nothing sent);
  - `restart_clamps_hold_after_wall_setback` (`on_disk`; `hold_ticks().await`; primary connected, not serving; activate; `jump_wall(-1 h)`; `restart`: `hold_until_ms` is unchanged, more than an hour ahead of the wall clock; `advance(60 s)`, `tick()` → `failed-action` `not-running`, nothing sent: the remaining hold was clamped to 60 s);
  - `primary_not_connected_not_running_at_once` (no connection of the primary key: activation returns `Ok`, and in the same turn the action fails `not-running`, inbox `failed-action`);
  - `cli_key_waits_until_record_expiry` (non-primary seeded key, no connection: `advance(23 h)`, connect and serve → delivered; a second action: `advance(24 h)`, `tick` → ended with its record, nothing sent);
  - `revocation_before_delivery_discards` (revoke `notify` while the action waits: no `action` is ever sent, the record is gone);
  - `notify_grant_expiry_discards` (`set_grant_expiry` on the notifier's `notify` grant, then `tick`: the pending action is gone through `on_grants_changed(Expired)`);
  - `retired_key_discards` (unregister before delivery: `on_key_retired` discards; an open attempt gets `cancel`);
  - `disabled_notifier_makes_attempt_stale` (`set_enabled(false)` on the notifier: the pending action stays; when a connection of K serves, the attempt finds the notifier inactive → the `serve` returns `Ok`, nothing is sent, and the serve turn commits the discard, inbox `stale` and one `OwnerNotice`: a hook's business result is its `Ok`, never a kept refusal);
  - `record_expiry_ends_pending` (`advance(24 h)`);
  - `restart_after_consumption_reoffers` (`on_disk`; a CLI key; activate, `restart` before any serving connection; a new session of K serving actions receives it with a new `actionDeliveryId`; no `action_executions` row exists for it);
  - `restart_keeps_primary_hold_boundary` (`on_disk`; primary connected, not serving; activate; `advance(50 s)`; `restart`: `hold_until_ms` is unchanged, and the remaining hold is 10 s; `advance(9 s)`, connect and `serve` → delivered. A second run of the same steps with `advance(10 s)` and `tick` after the restart → `failed-action` `not-running`, nothing sent, so the restart granted no new 60 s);
  - `restart_with_expired_hold_fails_at_start` (`on_disk`; `hold_ticks().await`; primary connected, not serving; activate; `advance(61 s)` with no `tick`; `restart` → in `reconcile_at_start` the pending action becomes `Failed` and the inbox `failed-action` with `not-running`; a connection of the key that then serves receives nothing);
  - `error_ack_marks_failed_action`.
- [ ] **Steps 2–5**, commit `07c: API action delivery`.

### Task 5: dry-run judging, the dry-run window, compile_draft, dry_run

**Files:** `router/dryrun.rs`, `node.rs` (`charge_dry_run`, `compile_draft`, `dry_run`), test `tests/dryrun.rs`.

The dry-run path: 10a validates the draft, builds a `DryRunRequest` whose `recorder` is 10a's implementation of 06's `DryRunRecorder` (00 "Worker pool"), and calls `Node::dry_run`, which forwards it to `backend.dry_run` unchanged. 06 runs it under a fresh `GranteeId::DryRun(<ulid>)` and calls `recorder.compiled(&HandlerSet)` in the dry-run lane before `admit`, so the recorder holds the draft's `HandlerSet` when it judges each `act` with `judge` and records it. The actor records nothing: it never sees a dry run's host calls. `compile_draft` compiles with `GranteeId::DryRun(<ulid>)` and calls `backend.forget` on it after; both go to the backend from the `Node` handle, without an actor turn. `charge_dry_run` is one actor turn: `RollingWindow::admit` on bucket `dry-run` (limit `limits.dry_runs_per_hour`, 60 by default, weight 1, `wnow_ms`; test `dry_run_window_is_configured`: with 2, the third dry run in the hour is `RateLimited`); over the limit → `RateLimited` with `retryAfterMs` (`Refusal::Keep`, it records nothing). 10a calls it before every `automation.test` (§13.7 "dry runs").

`judge(snapshot, limits, caller = owner/<draft id>, op, assume_requested, draft, handlers)` is a **prediction** (gap #30, Task 0's amendment, Appendix E): `Ok` means "valid now, and accepted at run time once the requested grants are approved, subject to rate limits and the state then". It uses 07b's `authz::steps` functions on `&NodeSnapshot`, with the draft's own namespace resolved by 07a's own-namespace rule (only from the draft's declarations, the draft as enabled publisher; installed topics under `owner/<id>/` are not visible), so implicit rights apply first.

| Check | Applied |
|---|---|
| JSON-profile decoding of the call's JSON texts | yes |
| Step 0 sizes, through the live functions with the node's `Limits` (passed to `judge` by 10a's recorder from `Node::limits()`): publish `check_publish_size` (`limits.payload_bytes`), wake `check_wake_input` (`limits.wake_payload_bytes` and the 128-character explicit key, test `judge_wake_key_length`), notify: none at step 0 (07b's step 9 checks §10.4's action and `data` limits for both paths; title and body are cut, never refused), KV keys `limits.kv_key_bytes`. Test `judge_sizes_match_live` (`payload_bytes = 32 KiB`, `wake_payload_bytes = 48 KiB`: a 40 KiB publish is refused and a 40 KiB wake judged acceptable, a 50 KiB wake refused; 09's `wake_payload_cap_is_configured` checks the live wake route with the same settings) | yes |
| Step 0 rate limits (publish, notify, KV), step 10 limits (idempotency, `maxPerHour` usage and shares, per-topic rate, node budgets) | no, except a target entry whose current `maxPerHour` is 0: `{"refused": "rate-limited"}` (spec-gaps #71; static, whatever the window holds) |
| Step 1 pause, step 2 caller active | no (the draft is judged as an enabled automation) |
| Step 3 target active, step 4 object exists | yes, against the current snapshot |
| Step 5 implicit rights (the draft's own topics) | yes |
| Step 6 policy (`triggerableBy`, mode, `wakeableBy`, views) | yes → `policy-forbids` |
| Step 7 grants | replaced: the call's request key must be in `assume_requested`, else `not-granted` (never masked: the owner channel hides nothing) |
| Step 8 versions (topic `schemaVersion`; hosted wake against the draft's `entryVersions`) | yes |
| Step 9 payload schema; notification structure | yes |
| Hosted notify with actions and `handlers.action == false` | yes → `not-permitted` |
| Hop and repetition limits, act authority, admission | no (a dry run is a root and is not a real invocation) |

- [ ] **Step 1: tests:**
  - `unrequested_wake_judged_not_granted`;
  - `wakeable_by_self_judged_policy_forbids`;
  - `own_topic_publish_needs_no_request`;
  - `judge_invalid_payload` (a wake payload missing a required field → `invalid-payload`);
  - `judge_ignores_rate_limits` (a notifier at its hourly limit is still judged `Ok`; a wake to an entry whose window is exhausted is `Ok`);
  - `judge_zero_max_per_hour` (a wake to an entry declaring `maxPerHour: 0`, empty window, request assumed granted → `Err(RateLimited)`);
  - `judge_uses_authorize_steps` (for each 07b Task 2 pure case that has a `judge` counterpart, both return the same real code);
  - `judge_actions_without_handler_not_permitted` (`HandlerSet { action: false, .. }`);
  - `dry_run_forwards_unchanged` (FakeBackend receives the `DryRunRequest` with the same recorder; the actor's state and the store are unchanged);
  - `dry_run_window_60_per_hour` (60 `charge_dry_run` calls pass, the 61st → `RateLimited` with `retryAfterMs`; after `restart` the count is kept; after `advance(60 min)` one passes);
  - `compile_draft_forgets_grantee` (FakeBackend sees `compile`, then `forget`, for the same `DryRun` grantee).
- [ ] **Steps 2–5**, commit `07c: dry-run judging`.

### Task 6: router integration (§17.1 inside the core)

**Files:** test `crates/bkbus-core/tests/flow_17_1.rs` (feature `dev-approval`; FakeBackend scripted per module: on invoke it plays the host calls the fixture's JS would make; `StubWakes` records wake requests). `TestNode::stub_wake_token(wake_id)` and `TestNode::activate_action(nid, aid)` (feature `testing`, without `dev-approval`; 07c adds both to `testing.rs` through `ext(07c)`): `stub_wake_token` derives the wake's context from the recorded request with `let d = derive_child(origin, listener)`, and in one write transaction calls `keep_chain_names(tx, &d.names, now_ms + token_ttl_ms)` and then `issue_token(wake_id, &d.ctx, TokenKind::Wake, now_ms)`, as 09 will on delivery, so the token's keys resolve when TaskTray presents it (`caused_by == W1`, `hops == 2`) (stub: replaced by 09, which issues the token on the real `wake` notification; 11 checks it end to end).

- [ ] **Step 1: test** `mail_to_review_path` (§17.1 table):
  - GmailTray, TaskTray (C.1 verbatim, `launch` stored inertly) and Taskflow register (`conformance/fixtures/participants/{gmailtray,tasktray,taskflow}/`). Three automations (`conformance/fixtures/automations/{lupe-mail-js,agent-tasks,review-ready}/`) are proposed as one group and approved with `approve_all`.
  - GmailTray publishes `mail.received` (event `E1`, hops 0) → `lupe-mail`'s request to wake `dev.taskflow/agent.run` has `origin == Node { node_id: E1 }`; the derived wake context `W1` has `caused_by == E1`, hops 1.
  - TaskTray publishes `task.created` with `stub_wake_token(W1)` → event `E2` with `caused_by == W1`, hops 2, same generation, `presentedBy` TaskTray; `agent-tasks` wakes again (`W2`, hops 3).
  - TaskTray publishes `task.status-changed` to `review` with the token of `W2` → `E3`, hops 4 → `review-ready` notifies: notification `N1`, `caused_by == E3`, hops 5.
  - `dev_activate_action(N1, "approve")` → action node `A1` (`caused_by == N1`, hops 0, a new generation) → a wake request for `task.update` with `origin == Node { node_id: A1 }`; its derived context has hops 1 in `A1`'s generation; the execution row records the intent.
  - `dev_trace(E1)` lists the persisted nodes under one `traceId` (the events `E1`–`E3`, the notification `N1` and the action `A1`, with their exact parent IDs and hops), and the two `valid` token records naming TaskTray as presenter. `StubWakes` writes no wake node, so `W1` and `W2` are asserted from the captured `WakeRequest`s and their derived contexts (`origin`, `caused_by`, hops); the persisted wake nodes are 09's, asserted in its real-wake flow and in 11.
- [ ] **Step 2: test** `foreign_trigger_carries_true_source` (a grantee holding `trigger` on a `triggerableBy: granted` topic publishes: the listener's `DeliveredEnvelope.source.participant` is that grantee, never GmailTray; whether `lupe-mail` then declines to wake is the fixture's own logic and is asserted in 11 with the real JS).
- [ ] **Steps 3–5:** run, fix what fails (in 07a–07c code only), run, commit `07c: §17.1 flow inside the router`.

---

## Section acceptance

```bash
cargo test -p bkbus-core --features testing,dev-approval      # all of 07a–07c, including tokens, notify, actions, action_delivery, dryrun, flow_17_1
cargo test -p bkbus-core --lib
cargo test -p bkbus-proto --features dev-approval             # owner_trace round trip
cargo clippy -p bkbus-core --features testing,dev-approval --all-targets -- -D warnings
cargo build -p bkbus-core     # no dev_* method without dev-approval
```
Grep checks: only `tokens.rs` decodes a token (`rg "decode\(" crates/bkbus-core/src/router` lists only `tokens.rs`); no file outside `actions.rs` sends `ServerNotification::Action`; `Actions` has no `on_serve` delivery (`rg "fn on_serve\b" crates/bkbus-core/src/router/actions.rs` finds nothing).

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-07c.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/07c-router-notify.md (read it) under
docs/plans/m1-core-slice/00-architecture.md ("Trace codec", "Router parts and hooks", "Command outcomes", and the contracts
"Trace contexts and tokens", "Action delivery", "Worker authority", "Authorization") and docs/spec.md §10.4, §11.6,
§12.1-12.4, §13.6 and Appendix E. The diff includes the dry-run amendment of Task 0 under docs/amendments/: check it
against Appendix E and gap #30. Work read-only. Look for: a token path other than resolve_token; resolve_token writing
anything; a presenting operation without exactly one token-use record, refused ones and idempotent repeats included;
wrong caused_by, hops or generation from a token or an action; forged, stale and unverifiable tokens confused (forged
only for an authentication failure under a held key); an action delivered to a connection of another key or one not
serving actions; an ack accepted from the wrong connection, for an old attempt, after its 5 s deadline or after record
expiry; a re-offer sent straight back to the failed connection; the primary hold wrong (measured on the wall clock while
running, a send at or after its monotonic deadline, or a restart granting more than clamp(hold_until_ms - now_ms, 0, 60 s));
a token TTL not taken from TraceState; pending actions, executions or wake intents
lost or rerun across a restart; ActionWork without the record's expiry; an end code or inbox state that differs from
00's EndClass table (expired → stale, not-started → failed-action, storage-unavailable → failed-action and never stale,
no second notice for start-failed); a queued action left Pending after its listener's load failure; a Collateral end
of a Running execution that never finishes it; a Dispatch::enqueue_action result not propagated with ?, or an Enqueued
value discarded at activation or restart (ListenerSuspended must end the execution through the one finalizer); an intent recorded
for a repeated wake; an execution ended before the handler and every wake were
done; a hook that swallows a store error instead of returning the Refusal, or that returns Refusal::Keep to commit a
business result instead of Ok; a trace write (log_node, set_outcome, log_token_use) whose error is ignored; delivery
after revocation or key retirement; in-memory action state surviving a rolled-back turn; judge applying a check it
claims not to, or omitting one it lists.
Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```
Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/07c-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the unit's last commit with:
- the commit range, and the amendment number written in Task 0;
- for 08: `ServerNotification::Action` carries `ActionDeliveryParams`; `Session::ack` reaches `Actions` through 07a's `on_ack` chain; actions are offered in `on_served`; `NotifyResult` and `PublishResult` carry `traceWarning`;
- for 09: `TraceState::issue_token(wake_id, ctx, TokenKind::Wake, now_ms)` for wake deliveries; in the `Wake` arm, `resolve_token` (pure) and then exactly one `log_token_use(.., "wake", Node | Repeat | Refused, ..)`, with refusals `Keep`, tested by 09's `token_use_logged_for_new_repeat_and_refused_wakes`; `mark_action_wake_delivered(wake_id)` when a held wake is delivered in a later turn; `on_wake_started` takes `WakeStarted` with `delivered_now` and is called only for new wakes (a repeat records no intent); `on_wake_final` feeds executions, including `LostInRestart` at start (a 09 restart test should cover an action whose handler ended before the crash); `stub_wake_token` to delete when the real delivery lands;
- for 10a: `judge`, `RequestSet`, `charge_dry_run`, `compile_draft`, `dry_run`, `router::notify::notification_content` (the content step its dry-run recorder reuses), `dev_activate_action`, `dev_inbox`, `dev_trace`; `judge`'s result is a prediction (`would-accept`, Task 0's amendment);
- the stubs remaining in the router after 07c (only `StubWakes`, replaced by 09).
