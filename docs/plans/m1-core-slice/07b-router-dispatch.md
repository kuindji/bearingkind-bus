# 07b. Router: dispatch, invocation and authority

**Goal:** the router decides every operation with one §11.5 procedure, accepts `publish`, queues and schedules dispatch invocations on the worker pool, admits them at the worker-ready boundary, and handles their host calls (KV, publish, wake through 07a's `WakePort`, notify through 07c), outcomes and the circuit breaker. It also owns trace contexts inside the node: `TraceParent`, `derive_child`, the hop and repetition limits, and trace-log nodes. Tokens are 07c's.

**Crate:** `crates/bkbus-core` (adds `hmac`, `sha2`).

**Spec passages (read before starting):** §5.4 (inactive, pause), §6.5 (view-hash exception), §7.1–7.2, §8.1–8.2, §8.5–8.6, §9.2 ("the bus does not trust the worker", worker memory and the slot derivation), §9.3, §9.4, §9.6 (act authority of superseded versions), §11.4–11.6, §12.1, §12.3, §13.7, Appendix B.2 (`publish`, `kv.*`), Appendix B.4.

**Prerequisites:** 07a merged. Read `handoff.md`, `00-architecture.md` ("Authorization", "Worker authority", "Trace contexts and tokens" are normative here) and 07a's Interfaces (`RouterCtx`, `RouterPart`, `Effects`, `WakePort`, `StubWakes`, `FakeBackend`, `TestNode`). Note the base commit.

## Global constraints

- Every limit refusal (`rate-limited`, `overloaded`, `hop-limit`, `too-large`) is also counted with `audit_count_refusal(grantee, limit, minute)` (§13.7 audit aggregation).
- `authorize` is the only implementation of §11.5 steps 1–9. Callers apply step 0 before it and step 10 after it (00 "Authorization"). Masking replaces the whole public error with `BusError::masked()`; the real reason goes to the trace log.
- JSON-profile failures are intrinsic: values arriving as JSON text in host calls are parsed with `bkbus_json::parse` and refused `invalid-payload` before step 0 (08 does the same for the API).
- The actor accepts a side effect only in a turn where `now < authority_until` of the invocation's record, and refuses `act` when the record's mode cannot act. Grantee, listener, mode, version and trace come from the record, never from the worker.
- Live wake delivery and token round trips are not asserted here: 07b tests reach wakes only through the programmable `StubWakes` (09 and 11 assert delivery, #17).

## Review focus

1. **One decision path.** No operation re-checks mode, policy, grant or version outside `authorize`; publish's per-topic limit is at step 10. Test: Task 2's error matrix through real replies.
2. **Masking.** A caller with no grant and no ownership learns nothing from code, message or data. Test: `masked_error_has_no_message_or_data`.
3. **Worker authority.** Admission re-checks; a host call past `authority_until` or an `act` from a compute-only record changes nothing. Tests in Task 5.
4. **Breaker classification.** Refused-downstream only for errors and traps after a refused **last** act; load failures as §9.2/§8.6 say. Tests in Task 5.
5. **Fairness.** Per-grantee slot ceiling derived from listeners; round robin across grantees. Tests in Task 4.

## Module layout (07b's files)

```
crates/bkbus-core/src/router/
  trace.rs     TraceState, TraceParent, derive_child, chain keys, hop and repetition limits, trace-log nodes, action contexts
  authz.rs     Op, Authorized, Denial, Router::authorize, RouterCtx::authorize, entry_version_accepted, the static step functions
  publish.rs   Session::publish, publish_internal, envelope
  queue.rs     per-listener queues, node byte budget, projection, Dispatch (the RouterPart)
  sched.rs     slots, round robin, slot ceilings, invocation start, WorkerSpec building
  invoke.rs    invocation records, admission, host calls, outcomes, breaker, load failures
  kv.rs        KV operations (API and host calls)
```

## Interfaces

**Consumed from 07a:** `TraceParent`, `TokenOrigin`, `RouterCtx` (07b adds the field `trace: &'a mut TraceState` at `ext(07b)`), `RouterPart`, `Effect::{Spawn, Prepare, OwnerNotice, Send}`, `PrepareJob::Compile`, `WakePort`, `WakeRequest`, `KeySpec`, `WakeAccepted`, `StubWakes`, `FakeBackend`/`FakeStep`, `TestNode`, `NodeSnapshot` and its views, `Limits`, `TokenBucket`, `RollingWindow`, `share_for`. 07b replaces the `stubs` arms `Publish`, `Kv`, `Admit`, `HostCall` and `Ended`, and adds `dispatch: Dispatch` to `Router` at `ext(07b)`.

**Produced:**

```rust
// trace.rs. TraceParent and TokenOrigin are data types in 07a's wake_port.rs:
//   Root; Stale(TokenOrigin): an authentic expired token, a new trace whose first node records "staleParent" (§12.2);
//   Token(TokenOrigin): from 07c's resolve_token; Node { node_id, ctx, names }: a delivered event or an action node inside the node.
pub(crate) struct TraceState { /* trace key (sealed meta "trace_key", id "trace_key_id"), repetition notices */ }
impl TraceState {
    pub fn load_or_create(tx: &mut WriteTx) -> Result<TraceState, StoreError>;   // 07c's codec uses the same key
    pub fn chain_key(&self, e: &ChainEntry) -> ChainKey;     // first 8 bytes of HMAC-SHA-256(key, grantee ‖ 0x00 ‖ listener ID)
    pub fn derive_child(&mut self, effects: &mut Effects, parent: &TraceParent, listener: Option<&ChainEntry>) -> Result<TraceContext, BusError>;
        // Root, Stale → new trace; Token(o) → same trace and generation, caused_by o.origin_node_id, hops o.hops + 1, chain o.chain;
        // Node → same trace and generation, caused_by node_id, hops + 1, chain + chain_key(listener) when Some.
        // hops > hop_limit → HopLimit and Effect::OwnerNotice (§12.3)
    pub fn action_context(&self, notification: &TraceContext, notification_id: &str) -> TraceContext;  // same trace, new generation, hops 0, empty chain (§12.1)
    pub fn repetition_exceeded(&self, ctx: &TraceContext, listener: &ChainEntry) -> bool;   // ≥ repetition_limit occurrences of its key
    pub fn notice_repetition(&mut self, effects: &mut Effects, trace_id: &str, listener: &ChainEntry);  // once per (trace, listener)
    pub fn log_node(&mut self, tx: &mut WriteTx, rec: TraceRecord, now_ms: i64);   // 04's trace_append with the caps of §12.4
}
pub(crate) struct TraceRecord { pub trace_id: String, pub node_id: String,
    pub kind: &'static str /* event | delivery | wake | notification | action | denial | drop | token */,
    pub topic: Option<String>, pub publisher: Option<String>, pub record: Value /* metadata only: caused_by, generation, hops, chain names, codes */ }

// authz.rs
pub(crate) enum Op<'a> {
    Trigger { topic: &'a str, schema_version: u32, payload: &'a Value },
    Deliver { sub: &'a SubscriptionView, event_version: u32 },              // payload already validated at publish
    Wake { participant: &'a str, entry: &'a str, entry_version: Option<u32> /* Some from the API, None hosted */, payload: &'a Value },
    Notify { notification: &'a Value },
    ActionDelivery,                                                        // the notifier, at each action delivery (07c)
}
pub(crate) struct Authorized { pub implicit: bool, pub grant: Option<GrantView>, pub version: u32 }
pub(crate) struct Denial { pub step: u8, pub real: BusError, pub public: BusError /* real, or BusError::masked() */ }
impl Router { pub(crate) fn authorize(s: &NodeSnapshot, caller: &Grantee, op: &Op<'_>) -> Result<Authorized, Denial>; }  // pure, no I/O
impl RouterCtx<'_> { pub fn authorize(&mut self, caller: &Grantee, op: Op<'_>) -> Result<Authorized, BusError>; }
    // on denial: trace-log `denial` node {caller, op, object, step, real code}; returns Denial.public
pub(crate) fn entry_version_accepted(entry: &EntryView, requested: Option<u32>, grant: Option<&GrantView>) -> bool;  // §10.1, step 8
pub(crate) mod steps { /* step_1 … step_9 as separate functions over &NodeSnapshot; 07c's judge calls the static ones */ }

// publish.rs
pub(crate) fn publish_internal(ctx: &mut RouterCtx, d: &mut Dispatch, caller: &Grantee, p: PublishParams, parent: TraceParent)
    -> Result<PublishResult, BusError>;   // the API path and the hosted act.publish

// queue.rs, sched.rs
pub(crate) struct Dispatch { /* queues, slots, invocation records, breakers */ }   // implements RouterPart
pub(crate) enum WorkItem { Event(Queued), Action(ActionWork) }
pub(crate) struct ActionWork { pub execution_id: String, pub grantee: Grantee, pub listener_id: String, pub version: Hash,
    pub action: NotificationAction, pub parent: TraceParent /* Node: the action node */ }
impl Dispatch { pub(crate) fn enqueue_action(&mut self, ctx: &mut RouterCtx, w: ActionWork); }   // 07c's hosted actions use the same slots and admission
pub(crate) fn slot_ceiling(s: &NodeSnapshot, g: &Grantee) -> u8;   // §9.2: min(4, dispatch listeners + 1 if any module has an action handler)

// invoke.rs
pub(crate) struct InvocationRecord { pub id: String, pub delivery_id: String, pub grantee: Grantee, pub listener_id: String,
    pub version: Hash, pub mode: HandlerMode, pub parent: TraceParent /* Node: the delivered event or action node */,
    pub state: InvState /* Started | Admitted { authority_until: Instant } */, pub act_authority: bool, pub wake_ordinal: u32,
    pub last_act: Option<LastAct /* Accepted | Refused(ErrorCode) */>, pub action_execution: Option<String>, pub expires_at_ms: Option<i64> }
pub(crate) fn notify_hosted(ctx: &mut RouterCtx, rec: &InvocationRecord, notification: Value) -> Result<ActReply, BusError>;
    // stub returning not-permitted; replaced by 07c Task 2
```
`Session::publish` resolves `traceToken` through `resolve_token_stub(token) -> (TraceParent::Root, None)` in `publish.rs` (stub: replaced by 07c Task 1, which calls `TraceState::resolve_token`).

---

### Task 1: trace context, chain keys, hop and repetition limits, trace-log nodes

**Files:** `router/trace.rs`, `router/mod.rs` (`ext(07b)`: the `trace` field of `RouterCtx`, created at start with `load_or_create`), test `tests/trace.rs`.

The trace log stores the names next to each node: a `Node` parent carries its `names`; a child created by a listener has `names + [listener]`. For a `Token` parent the names are copied from the origin node's trace-log record while it is retained, else recorded as hex keys.

- [ ] **Step 1: tests:**
  - `root_has_new_ids_and_zero_hops` (`traceId` 32 hex, generation `g_<ulid>`, `caused_by` none);
  - `child_of_node_links_to_it` (parent `Node { node_id: "E1", ctx(hops 2) }`, listener `owner/lupe-mail`: `caused_by == "E1"`, hops 3, same trace and generation, chain = parent chain + that listener's key);
  - `child_of_token_origin` (`Token(o)` with `o.hops == 1`: `caused_by == o.origin_node_id`, hops 2, generation `o.generation`; the node's trace-log record names the presenter);
  - `stale_parent_starts_new_trace_with_link` (`Stale(o)`: new `traceId`, hops 0, and the node's record has `staleParent: { traceId: o.trace_id, nodeId: o.origin_node_id }` and the presenter);
  - `chain_key_is_keyed_hash` (same entry, two keys → different values; fixed key → value from a Python HMAC in the comment);
  - `chain_key_separates_grantee_and_listener` (`("a","bc")` ≠ `("ab","c")`);
  - `hop_17_refused` (`HopLimit`, one `Effect::OwnerNotice`);
  - `action_context_new_generation_hops_zero`;
  - `fifth_repetition_detected_and_noticed_once` (a listener 4 times in the chain → `repetition_exceeded`; two notices for one trace → one `OwnerNotice`);
  - `trace_log_records_names_not_keys` (`log_node` for a child: the stored record lists `{grantee, listenerId}` pairs).
- [ ] **Steps 2–5:** run (fail), implement, run (pass), commit `07b: trace context and loop limits`.

### Task 2: authorization procedure (§11.4–11.5)

**Files:** `router/authz.rs`, test `tests/authz.rs` (pure cases over a `SnapshotBuilder` snapshot, plus matrix cases through `TestNode`).

Steps (00 "Authorization"; numbers as §11.5):
1. paused → `BusPaused`.
2. caller active (participant both switches and not removed; automation enabled) → `ParticipantDisabled`. Always reported as is: "the caller always learns its own state".
3. target active: the topic's publisher, or the entry's participant → `ParticipantDisabled`.
4. object exists: `Trigger`/`Deliver` the topic with an active version → `UnknownTopic`; `Wake` the entry → `UnknownEntry`.
5. implicit right: own topic, own entry, own KV (§11.1; `owner/<id>/…` for automations) → skip 7. 6's structural checks still apply.
6. policy ceiling → `PolicyForbids`:
   - `Trigger`: the topic's mode must be dispatch (a collect or pipe topic is refused here, owner or not, §9.6); a foreign caller needs `triggerableBy: granted`;
   - `Deliver`: the subscription's view, or `full`, is in `grantableViews.observe` (a named view is never wider than `full`);
   - `Wake`: by anyone but the entry's participant, `wakeableBy` admits the waker (`self` nobody, `automations` only automations, `granted` anyone);
   - `Notify`, `ActionDelivery`: none.
7. grant → `NotGranted`: an unexpired, unsuspended current revision for (capability, object, active version); view equal to the subscription's or `full`; every field of the effective field set in the grant with the same field schema hash; the recorded payload schema hash (trigger), entry contract (wake) and topic contract hash match the current ones. `Notify` and `ActionDelivery` need a `notify` grant (no implicit right, automations included).
8. version → `SchemaVersionConflict`: `Trigger.schema_version` is the active version (§8.2); `Deliver.event_version` is the active version and the subscription is active for it (`schemaVersions`, or the view-hash exception of §6.5); `Wake` per `entry_version_accepted` (API: the active version, or an earlier one with the same schema hash and `doc` hash; hosted: the active version is in the grant's `entryVersions` (or the version recorded at approval), or shares a schema hash with one of them, §10.1).
9. payload → `InvalidPayload`: `Trigger` against the active topic schema, `Wake` against the entry schema (`RootKind::WakeEntry`), each with `StepMeter::new(100_000)`; `Notify`: the `Notification` decodes (unknown fields refused), at most 3 actions, labels at most 32 characters, action IDs follow §5.3 and are unique, `data` at most 4 KiB serialized. (Cutting and sanitizing `title`/`body` are 07c's, after authorization, and never refuse.)

**Masking:** at the end of `authorize`, if the caller neither owns the object nor holds any grant on it (suspended grants count), a denial from steps 3, 4, 6, 7 or 8 gets `public = BusError::masked()`: code `not-granted`, the fixed message, no data. Steps 1, 2 and 9 are never masked (9 is reached only after 7 or 5 passed). `Notify`/`ActionDelivery` have no object and are never masked.

- [ ] **Step 1: tests (pure):**
  - `step1_paused_first` (paused and caller disabled → `real == BusPaused`);
  - `step2_caller_state_always_real` (a disabled caller without grants → `public == ParticipantDisabled`);
  - `step3_target_disabled_hidden_without_grant` (`real == ParticipantDisabled`, `public == masked`);
  - `step3_target_disabled_visible_with_suspended_grant`;
  - `step4_unknown_topic_hidden` (`real == UnknownTopic`, `public == masked`);
  - `step5_own_topic_needs_no_grant`;
  - `step6_trigger_on_collect_topic_forbidden` (own topic too);
  - `step6_view_not_grantable` (`grantableViews.observe == ["summary"]`, subscription view `headers` → `PolicyForbids` for a caller holding some grant on the topic);
  - `step6_full_permits_named_view` (`grantableViews.observe == ["full"]`, subscription view `headers` → passes step 6);
  - `step6_wakeable_by_automations` (participant waker → `PolicyForbids`; automation → passes);
  - `step6_own_entry_ignores_wakeable_by_self`;
  - `step7_field_hash_mismatch`; `step7_full_grant_covers_named_view`; `step7_suspended_and_expired_grants_deny`; `step7_contract_hash_mismatch_denies`;
  - `step8_wrong_version` (`real == SchemaVersionConflict`, public as is when the caller holds a grant);
  - `step8_wake_earlier_version_same_schema_and_doc_accepted`, `step8_wake_earlier_version_other_doc_refused`;
  - `step9_after_grant` (no grant, invalid payload → masked `not-granted`, not `InvalidPayload`);
  - `step9_notification_label_33_refused`, `step9_four_actions_refused`, `step9_duplicate_action_ids_refused`;
  - `masked_error_has_no_message_or_data` (the public error equals `BusError::masked()` field by field; the trace log holds a `denial` node with the real code and step).
- [ ] **Step 1b: matrix through real replies (#2).** `foreign_target_error_matrix`: targets {missing topic, publisher disabled, `triggerableBy: publisher-only`, wrong `schemaVersion`} × caller grants {absent, suspended, current}. For each cell, the JSON-RPC-level `BusError` from `Session::publish` (a seeded participant session) and the `BusErrorWire` from a hosted `act.publish` (an automation scripted with `FakeStep::Call`, reply read with `fake.replies`) are asserted exactly: absent → masked in all four rows; suspended and current → the real codes (`UnknownTopic` for a removed topic whose grant is suspended, `ParticipantDisabled`, `PolicyForbids`, `SchemaVersionConflict`). The same matrix for `Op::Wake` (missing entry, owner disabled, `wakeableBy: self`, other `entryVersion`) runs through `ctx.authorize` in a `testing` command, since the wake call path is 09's (09 re-runs it through `Session::wake` and `act.wake`). Also `wake_refused_after_entry_contract_suspension` (07a's `entry_new_version_suspends_wake_grants` state, then `Op::Wake` → `NotGranted`, public as is: the caller holds a suspended grant).
- [ ] **Steps 2–5:** run (fail), implement `authorize` as a straight-line function over `&NodeSnapshot` (no I/O), run (pass), commit `07b: authorization procedure`.

### Task 3: publish

**Files:** `router/publish.rs`, `router/mod.rs` (the `Publish` arm), test `tests/publish.rs`. Delete 07a's `stub_arms_answer` test.

**Interfaces (produces):** the `Session::publish` handler and `publish_internal`.

Order:
- **Decode:** the API path arrives profile-checked (08); the hosted path parses `payload` text with `bkbus_json::parse` (`InvalidPayload`).
- **Step 0 (caller):** payload at most 64 KiB serialized (`TooLarge`); 100/s per participant (bucket 1_000; a hosted publish counts against the automation's bucket) → `RateLimited` with `retryAfterMs`.
- **Steps 1–9:** `ctx.authorize(caller, Op::Trigger { topic, schema_version, payload })`.
- **Trace parent:** API: `resolve_token_stub` (07c replaces it); hosted: the invocation's `TraceParent::Node`.
- **Step 10 (object):** 10/s per (participant, topic) (bucket 100) → `RateLimited`; `derive_child` → `HopLimit`; the node byte budget: if dropping the oldest events of the largest queues cannot fit the projected copies, `Overloaded` before acceptance (Task 4's `fits`).
- **Envelope (§7.1):** `id` = ULID; `source = { node, participant: caller.as_str(), verified }` (false for slice participants, true for automations); `time` = now (RFC 3339 ms `Z`); `expiresAt` = now + `expiresInMs`, default 15 min, clamped to 24 h; `signature: null`.
- Trace-log `event` node (metadata only); enqueue for each eligible subscription (Task 4). The reply does not wait for listeners.

- [ ] **Step 1: tests:**
  - `publish_returns_event_id_before_delivery` (FakeBackend sees no invoke before the reply; 26-char ULID);
  - `payload_65537_bytes_too_large`;
  - `per_participant_limit_is_step_0` (a caller with no grant: after 1_000 masked refusals in a burst, the next → `RateLimited`);
  - `per_topic_limit_is_step_10` (a granted caller with per-participant headroom: 100 pass, the 101st → `RateLimited` with `retryAfterMs`; an ungranted caller publishing 200 times to the same topic gets masked `not-granted` every time, never the per-topic refusal);
  - `wrong_schema_version_conflict`;
  - `expires_default_15_min_and_clamped_to_24h`;
  - `hop_limit_from_invocation_parent` (a hosted publish whose event parent has hops 16 → `HopLimit` in the reply);
  - `publish_to_collect_topic_policy_forbids`;
  - `source_participant_is_never_from_caller_claim`;
  - `hosted_publish_invalid_json_text_refused` (`payload: "{\"a\":1,\"a\":2}"` → `invalid-payload` before any rate bucket is taken).
- [ ] **Steps 2–5**, commit `07b: publish`.

### Task 4: queues, eligibility, projection, scheduling

**Files:** `router/queue.rs`, `router/sched.rs`, `router/mod.rs` (`ext(07b)`: `dispatch` field), test `tests/dispatch.rs` (FakeBackend records `InvocationRequest`s and ends them on demand).

**Interfaces (produces):**
```rust
pub(crate) struct ListenerQueue { /* VecDeque<Queued>, per-topic byte and count accounting */ }
pub(crate) struct Queued { pub envelope: DeliveredEnvelope, pub bytes: usize, pub schema_version: u32, pub parent: TraceParent /* Node: the event */,
    pub queued_at: Instant, pub expires_at_ms: i64 }
impl ListenerQueue { pub fn push(&mut self, q: Queued, subscribed_topics: usize, limits: &Limits) -> Vec<Queued> /* dropped */;
                     pub fn pop_live(&mut self, now_ms: i64) -> (Option<Queued>, Vec<Queued> /* expired */); }
impl Dispatch { fn fits(&self, bytes: usize) -> bool; fn enqueue_event(&mut self, ctx, env: &Envelope, parent: TraceParent);
                fn schedule(&mut self, ctx: &mut RouterCtx); }   // fills free slots; called after every command that can free or add work
```
Rules:
- **Eligible:** subscriptions to the topic whose grantee is active, whose subscription is active and whose listener is not suspended (load failure, breaker hold), and that pass `ctx.authorize(Op::Deliver)`.
- **Projection:** the payload reduced to the effective field set; `trace` reduced to `{traceId, hops}`; `signature` dropped (§7.2). `bytes` is the serialized size of the projected payload.
- **Per-listener bound:** 1 000 events and 4 MiB, each subscribed topic getting an equal share (`limit / topics`). On overflow, drop the oldest event of the topic using the most of the queue. Drops go to the trace log.
- **Node bound:** 64 MiB across all queues. Beyond it, drop the oldest events of the largest queues; if that is not enough, the publish fails with `Overloaded` before acceptance (Task 3).
- **Scheduling:** a listener's dispatch invocations never overlap; 32 slots per node; per grantee at most `slot_ceiling` = min(4, one per dispatch listener + 1 if any module has a notification-action handler) (§9.2; in the slice an automation has one listener, so 1 or 2); free slots go round-robin across grantees with waiting work, in arrival order within a grantee; `WorkItem::Action` (07c) is not blocked behind the listener's dispatch order but uses the same slots; a listener whose 600/min bucket is empty stays queued, never dropped; an event that expires while waiting is dropped.
- **Invocation start:** re-authorize (`Op::Deliver`, "at the moment the operation would take effect"); repetition check (`repetition_exceeded` → skip, record a drop, `notice_repetition`); `invocation_id` and `delivery_id` = fresh ULIDs (§8.2 `deliveryId`, recorded in the invocation record, the trace-log `delivery` node and the outcome row); `timeout` = min(listener `timeoutMs` or 1 000, topic `maxListenerTimeoutMs`, 5 000); record the invocation (Task 5); `InvocationRequest { invocation_id, spec, module_id, handler: Handler::Dispatch(envelope), timeout, time_zone: cfg.time_zone, utc_offset_minutes: from the wall clock }`; queue `Effect::Spawn(req)`.
- **WorkerSpec:** one `Arc<WorkerSpec>` per (grantee, active version), `max_in_flight = slot_ceiling`, modules from 07a's bound `ModuleRef`. After a restart the in-memory cache is empty: `backend.cached(key)` misses, so the scheduler queues `Effect::Prepare(PrepareJob::Compile { grantee, key, files, entry })` and the listener's work waits until the compiled module is bound; a compile failure is an initial load failure (Task 5).

`Dispatch` hooks (`RouterPart`): `on_paused` discards every queue (§11.6); `on_grantee_blocked` discards the grantee's queues; `on_grants_changed` (revoked, expired, suspended) discards the queued events of listeners that relied on that grant; `on_topic_version` discards queued events of the superseded version (recorded as drops, §6.5); `on_tick` expires queued events and runs `schedule`; `shutdown` records the number of undelivered events per listener in the trace log (§8.2).

- [ ] **Step 1: tests:**
  - `listener_never_overlaps` (two events: one invoke until the first ends);
  - `slot_ceiling_derived_from_listeners` (an automation without an action handler: `WorkerSpec.max_in_flight == 1`; with one: 2);
  - `slots_32_per_node` (33 automations with work → 32 invokes; the 33rd starts when one ends);
  - `round_robin_across_grantees` (all 32 slots busy; grantee A has 10 waiting, B has 1; as slots free one by one, B is invoked before A's second);
  - `queue_1000_drops_oldest_of_busiest_topic` (listener subscribed to T1 and T2; 600 events on T1 and 400 on T2, then 1 more on T2 → the oldest T1 event is dropped; listener held busy so nothing drains);
  - `queue_bytes_4mib_bound` (event counts well below 1 000);
  - `node_64mib_overload_refuses_publish` (per-listener limits raised for the test so only the node bound applies);
  - `expired_while_queued_dropped_not_invoked`;
  - `rate_limited_listener_waits_not_dropped` (601 events in a minute → 600 invoked, 1 left waiting, queue bounds not reached);
  - `projection_hides_unselected_fields` (§17.4 `starred-to-task` with `fields: ["subject","threadId"]` never receives `fromAddress`);
  - `delivered_trace_is_reduced`;
  - `revoked_grant_between_queue_and_start_skips_delivery`;
  - `revocation_discards_queue` (07a's `revoke_grant` → the listener's queued events are dropped and recorded);
  - `pause_discards_queues`;
  - `new_topic_version_drops_old_events` (07a's register of v2 → queued v1 events dropped, drops in the trace log);
  - `inactive_subscription_version_not_in_range`;
  - `view_hash_exception_keeps_subscription_active` (v2 changes only a field outside the view: still active, `schemaVersion` 2 in the envelope);
  - `delivery_ids_unique_per_attempt` (two events → two `delivery_id`s, each ≠ `envelope.id`, each in the trace log);
  - `restart_compiles_before_first_invocation` (`restart`; the next event causes a `compile` call before `invoke`).
- [ ] **Steps 2–5**, commit `07b: queues and scheduling`.

### Task 5: invocations: admission, host calls, outcomes, breaker, load failures

**Files:** `router/invoke.rs`, `router/mod.rs` (the `Admit`, `HostCall` and `Ended` arms), test `tests/invoke.rs`.

**Admission** (`Command::Admit { invocation_id, ready_at }`, 00 "Worker authority"): the record must be `Started`. Re-check: for dispatch, `now_ms < expires_at_ms` (else `AdmitRefusal::Expired`); eligibility through `ctx.authorize(Op::Deliver)` (grant, active states, pause, version), the listener not suspended or held, and the record's `act_authority` still true (else `Ineligible(reason)`). Set `authority_until = ready_at + timeout`, capped for dispatch at `ready_at + (expires_at_ms − now_ms)`; record it with the mode (from the record, never from the pool) and return `InvocationTicket { invocation_id, grantee, version, mode, authority_until }`. A refusal ends as `InvocationEnd::NotAdmitted`: recorded as `not-admitted`, the event dropped with a trace-log drop, never a breaker failure.

**Host calls** (`Command::HostCall { ticket, call }`):
- The record must exist and be `Admitted`; `ticket.grantee`, `version` and `mode` must equal the record's; `now < authority_until` in this turn. Otherwise `NotPermitted` ("the bus does not trust the worker", §9.2), with nothing changed.
- `KvGet`/`KvList` → Task 6.
- `Act`: `!record.mode.may_act()` → `NotPermitted`; paused → `BusPaused` (§5.4: running invocations' `act` calls are refused); `!act_authority` (superseded automation version, §9.6) → `NotGranted`. Then:
  - `Wake` → `wakes.accept(ctx, WakeRequest { waker, participant, entry, entry_version: None, payload, key, origin: record.parent (Node: the delivered event or action node), listener: Some(ChainEntry) })`, where `key` is `KeySpec::Explicit(k)` when the call names one, else `KeySpec::Default { cause_id: the event ID (or the action execution ID), listener_id, ordinal }`. The ordinal increments on every wake call, accepted or not, so a rerun in the same order gets the same keys. On success call `on_wake_started(invocation_id, &req, &accepted)` before replying `ActReply::Id(wake_id)` (07c records the intent);
  - `Publish` → `publish_internal` with `record.parent`;
  - `Notify` → `notify_hosted` (stub `not-permitted`; replaced by 07c Task 2);
  - `KvSet`/`KvDelete`/`KvCompareAndSet` → Task 6.
- Every `Act` result updates `last_act`: `Accepted` on success, `Refused(code)` on refusal. Only the **last** act decides refused-downstream.

**Outcomes** (`Command::Ended { invocation_id, report }`), freeing the slot and calling `schedule`:
- `Outcome(Ok(_))` → `ok`; breaker streak and trip count reset.
- `Outcome(Error | Trap)` → `refused-downstream` if `last_act == Refused(c)` with `c` ∈ {`RateLimited`, `Overloaded`, `ParticipantDisabled`, `NotRunning`, `BusPaused`, `HopLimit`, `NotGranted`} (not counted by the breaker, counted for status; the first per automation per day → `Effect::OwnerNotice`), else a failure (`error` / `trap`).
- `Outcome(Timeout)` and `Killed` → `timeout`, a failure. The §8.6 refusal classification does not apply: a timeout is at the listener's own deadline.
- `WorkerCrashed` → a failure for each invocation that was running.
- `StartFailed(_)` → `start-failed`, recorded and `OwnerNotice`, not a breaker failure (not the listener's error, invalid output or timeout, §8.6).
- `LoadFailed(e)`: if this (grantee, version) has never loaded (no admission recorded; persisted per listener so it survives restarts) → **initial**: suspend the listener with `set_listener_load_error` (`ListenerStatus` reason `load-failed`, §8.5), drop its queue, `OwnerNotice`; else **later** → a breaker failure (§9.2).
- `NotAdmitted(_)` → as above.
- For an action invocation (`action_execution` set), call `on_action_ended(execution_id, kind)` after the outcome is classified (07c closes the execution).
- `add_outcome` writes the outcome row (kind, error code, `delivery_id`, never the error text, §12.4) to the recent list capped at 50 and updates the separately kept counters (total, hourly buckets for `last24h`, `since_approval`, `refused_downstream`). Logs in `InvocationReport.logs` are dropped (retention is off in the slice) and their count added to status.

**Breaker** (§8.6, persisted per (grantee, listener) with `put_breaker`; `breaker` and, at start, `breakers` read it back): 5 consecutive failures trip it; cool-down 1 min, doubling per further consecutive trip up to 1 h; after the cool-down one invocation is let through; success resets the streak and the trip count; on the 3rd consecutive trip `OwnerNotice` and `owner_hold` until `dev_resume(Resume::Listener)` (`on_resume_listener`). Remaining cool-down is persisted and restored at start.

`on_automation_activated(id, old, new)`: every record of `owner/<id>` with `version == old` gets `act_authority = false` in the activation transaction. (07a resets `since_approval` with `reset_outcomes_since_approval`.)

- [ ] **Step 1: tests:**
  - `admit_rechecks_expiry` (the event expires between start and admission: `NotAdmitted(Expired)`, outcome `not-admitted`, breaker streak 0);
  - `admit_rechecks_grant` (grant revoked between start and admission → `Ineligible`);
  - `authority_until_capped_by_event_expiry`;
  - `remaining_ms_from_authority` (the ticket's `authority_until` equals `ready_at + timeout` when the event has time left);
  - `compute_mode_record_refuses_act` (a `testing` command inserts an admitted record with mode `Collect`; `FakeStep::CallWithTicket` with a matching ticket and `Act(KvSet)` → `NotPermitted`; KV unchanged);
  - `ticket_disagreeing_with_record_refused` (ticket mode `Dispatch` on a `Collect` record, or another grantee, or another version → `NotPermitted`);
  - `host_call_after_authority_refused` (script: `Admit`, `AdvanceClock(timeout + 1 ms)`, `Call(Act(KvSet))`: the pool forwarded the call, the actor's turn sees `now ≥ authority_until` → `NotPermitted`, KV unchanged, no trace node);
  - `act_in_unknown_invocation_refused`;
  - `act_refused_while_paused`;
  - `default_wake_keys_use_event_listener_ordinal` (StubWakes records `KeySpec::Default` with ordinals 0, 1, 2 and the event ID as `cause_id`; the second call scripted to fail still consumed ordinal 1);
  - `hosted_wake_origin_is_delivered_event` (StubWakes request: `origin == TraceParent::Node { node_id: event ID, .. }`, `listener == Some(owner/lupe-mail, lupe-mail)`);
  - `refusal_then_success_then_error_counts` (#18: a wake refused `RateLimited`, then a `KvSet` accepted, then `End(Error)` → breaker streak 1, refused-downstream 0);
  - `refused_then_error_is_refused_downstream` (StubWakes scripted `ParticipantDisabled`; 10 such invocations → streak 0, counter 10, one `OwnerNotice` that day);
  - `refused_then_timeout_counts` (`Timeout` after a refused wake → streak 1);
  - `breaker_trips_after_5`; `breaker_cooldown_doubles_to_1h`; `breaker_third_trip_holds_and_notifies`; `resume_listener_clears_hold`;
  - `breaker_state_survives_restart`;
  - `crash_counts_for_each_running_invocation` (an automation with an action handler, ceiling 2: two invocations running end with `WorkerCrashed` → streak 2; the action invocation is started with a `testing` `ActionWork` until 07c);
  - `initial_load_failure_suspends_listener` (first invocation of a version ends `LoadFailed` → listener suspended `load-failed`, queue dropped, no breaker failure);
  - `later_load_failure_counts_for_breaker` (an admitted invocation first, then `LoadFailed` → streak 1; also after `restart`);
  - `start_failed_not_counted`;
  - `activation_ends_old_act_authority` (v1 invocation admitted; v2 activated through `dev_decide`; its next `act` → `NotGranted`);
  - `counters_survive_recent_list_cap` (60 outcomes: recent 50, total 60, `last24h` 60; after `advance(25 h)` `last24h` 0 and `since_approval` 60; after a new activation `since_approval` 0);
  - `logs_dropped_and_counted`; `outcome_keeps_no_error_text`.
- [ ] **Steps 2–5**, commit `07b: invocations, admission, breaker`.

### Task 6: KV

**Files:** `router/kv.rs`, `router/mod.rs` (the `Kv` arm), test `tests/kv.rs`.

**Interfaces (produces):** the `Session::kv(KvOp)` handler and the host-call paths. Namespaces are the participant ID or `owner/<id>`; nobody reads another's (§11.1 implicit right, so no grant step).

Rules:
- Decode: host-call values are JSON text, parsed strictly (`InvalidPayload`); API values are profile-checked by 08.
- Step 0: 50 ops/s per grantee (`RateLimited`); keys 1–256 bytes (`InvalidPayload`).
- Steps 1–2 over the API: refused while paused (`BusPaused`) or the participant is inactive (`ParticipantDisabled`). Hosted reads follow the invocation's admission; hosted writes are `act` calls (Task 5 checks).
- Values canonicalized before storing through 04's `kv_*` methods; quota 1 MiB (`KvQuotaExceeded`).
- `list`: `limit` default 100, capped at 1 000; cursor is the opaque `base64url(last key)`; an undecodable cursor → `BusError { code: InvalidPayload, data: {"invalidParams": true} }` (08 maps it to JSON-RPC invalid params).
- CAS: `expected {found:false}` creates only if absent; a present value is compared by canonical form.

- [ ] **Step 1: tests:** `kv_quota_1mib`, `key_257_bytes_refused`, `cas_compares_canonically` (stored `{"b":1,"a":2}`, expected `{"a":2,"b":1}` → true), `list_pagination_cursor_opaque`, `kv_rate_limit_50_per_s`, `automation_and_participant_namespaces_isolated`, `kv_refused_when_paused`, `hosted_kv_set_invalid_json_refused`.
- [ ] **Steps 2–5**, commit `07b: KV`.

---

## Section acceptance

```bash
cargo test -p bkbus-core --features testing,dev-approval      # 07a's tests and 07b's: actor, requests, consent, register, approval, lifecycle, automation, trace, authz, publish, dispatch, invoke, kv
cargo test -p bkbus-core --lib
cargo clippy -p bkbus-core --features testing,dev-approval --all-targets -- -D warnings
cargo build -p bkbus-core
```
Grep check: no `ErrorCode` from steps 3, 4, 6, 7 or 8 reaches a `Session` reply or a `HostReply` without passing through `RouterCtx::authorize` (`rg "PolicyForbids|UnknownTopic|UnknownEntry|SchemaVersionConflict" crates/bkbus-core/src/router` lists only `authz.rs` and 07a's install and proposal paths, where the owner channel hides nothing).

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-07b.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/07b-router-dispatch.md (read it) under
docs/plans/m1-core-slice/00-architecture.md ("Authorization", "Worker authority", "Trace contexts and tokens") and
docs/spec.md §5.4, §7.2, §8.1-8.2, §8.5-8.6, §9.2, §9.4, §9.6, §11.4-11.6, §12.1, §12.3, §13.7. Work read-only.
Look for: a mode, policy, grant or version check outside authorize; a masked error that leaks a code, message or data;
a caller limit applied after authorization or an object limit before it; a side effect accepted at or after
authority_until or from a record whose mode cannot act; trust in the worker's ticket over the router's record; breaker
classification that counts refused-downstream for timeouts or ignores the last act; load failures handled the same
for initial and later loads; slot ceilings not derived from listeners; queue or node bounds that drop the wrong event.
Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```
Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/07b-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the unit's last commit with:
- the commit range;
- the stubs still in place: `resolve_token_stub` (07c Task 1), `notify_hosted` (07c Task 2), `StubWakes` (09);
- for 09: `ctx.authorize(Op::Wake)` owns steps 1–9 incl. `entry_version_accepted` and payload validation; 09 does step 0 and step 10 only, and re-runs Task 2's wake matrix through `Session::wake` and `act.wake`;
- for 07c: `Dispatch::enqueue_action`, `TraceState::action_context`, `on_wake_started`;
- the 04 columns this unit relied on (per-listener "loaded once" flag, outcome counters), if they differ from 04.
