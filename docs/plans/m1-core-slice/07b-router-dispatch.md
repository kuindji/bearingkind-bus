# 07b. Router: dispatch, invocation and authority

**Goal:** the router decides every operation with one §11.5 procedure, accepts `publish`, queues and schedules dispatch invocations on the worker pool, admits them (and hosted action invocations) at the worker-ready boundary, and handles their host calls (KV, publish, wake through 07a's `WakePort`, notify through 07c), outcomes and the circuit breaker. It also owns trace contexts inside the node: `TraceParent`, `derive_child`, the hop and repetition limits, trace-log nodes and the per-use token log. The token codec is 07c's.

**Crate:** `crates/bkbus-core` (adds `hmac`, `sha2`).

**Spec passages (read before starting):** §5.4 (inactive, pause), §6.5 (view-hash exception), §7.1–7.2, §8.1–8.2, §8.5–8.6, §9.2 ("the bus does not trust the worker", worker memory and the slot derivation, load failures), §9.3, §9.4, §9.6 (act authority of superseded versions), §10.1 (incompatible requests), §10.4 (action records, execution IDs), §11.4–11.6, §12.1–12.3, §13.7, Appendix B.2 (`publish`, `kv.*`), Appendix B.4.

**Prerequisites:** 07a merged. Read `handoff.md`, `00-architecture.md` ("Authorization", "Worker authority", "Trace contexts and tokens", "Trace codec", "Command outcomes" and "Router parts and hooks" are normative here) and 07a's Interfaces (`RouterCtx`, `RouterPart`, `Effects`, `TurnResult`, `Refusal`, `RefuseExt`, `WakePort`, `StubWakes`, `FakeBackend`, `TestNode`). Note the base commit.

## Global constraints

- Every limit refusal (`rate-limited`, `overloaded`, `hop-limit`, `too-large`) is also counted with `audit_count_refusal(grantee, limit, minute)` (§13.7 audit aggregation).
- `authorize` is the only implementation of §11.5 steps 1–9. Callers apply step 0 before it and step 10 after it (00 "Authorization"). Masking replaces the whole public error with `BusError::masked()`; the real reason goes to the trace log. `RouterCtx::authorize` returns the whole `Denial`: a caller replies with `denial.public` and logs `denial.real` (token-use records, admission reasons); no caller rebuilds an error from the step.
- **Fallible hooks (00 "Router parts and hooks", round 3 #1).** Every hook `Dispatch` implements returns `TurnResult<()>` (`finish_turn` excepted), and every hook 07b calls is propagated with `?`: the first `Refusal` from any part aborts the handler and rolls the turn back. **Hooks never keep (00 "Command outcomes", round 4 #1):** a hook's `Refusal` rolls back whichever variant it carries, so `Dispatch`'s hooks return only `Discard` (a storage failure through `From<StoreError>`); only a command handler's own `.keep()?` commits. `on_action_admit` returns `TurnResult<Result<(), AdmitRefusal>>`: an inner `Err` is a business refusal that commits; an outer `Refusal` aborts.
- **Trace writes are fallible (round 4 #1).** `log_node`, `set_outcome` and `log_token_use` return `Result<(), StoreError>` and every caller uses `?`, so a failed trace write rolls the turn back. The one write inside an infallible helper is `RouterCtx::authorize`'s denial node: on failure it calls `ctx.poison(e)`, and 07a's actor checks poison before every commit on every turn path, 07b's `Admit`, `HostCall` and `Ended` arms included, so the turn ends as `Discard(overloaded "storage unavailable")`. 07b adds no commit path of its own.
- **Completion reports are retried (00 "Command outcomes", round 4 #2, round 5).** An `Ended` or a `CompileDone` (Task 4) whose turn rolls back (a hook `Refusal`, any `store.write` failure including opening `BEGIN IMMEDIATE`, poison, a failed commit) is kept by 07a's actor and re-run on the next tick until a turn commits it. 07b's `Ended` arm is idempotent by invocation ID: it acts only while the invocation record exists, and the committing turn removes the record, so a repeat after the commit is a no-op. `CompileDone` is idempotent by its attempt ID (round 6): it acts only when its attempt is the staged outstanding one for its (grantee, version), and the turn that commits consumes that mark, so a replay after the commit is a no-op; it binds or suspends only while that version is the grantee's active one.
- **Load failures are version-checked (00 "Command outcomes", round 6).** `fail_load` suspends a listener only when the reporting version (`InvocationRecord.version`, or `CompileJobId.version`) is the grantee's active content hash in the turn. A late report from a superseded version suspends nothing, drops nothing and notifies nobody; the reporting invocation's own end is still classified, recorded and passed to `on_action_ended`. `fail_load` takes a typed `LoadFailure`, so every compile error reaches it without a conversion to `LoadError`.
- **Command outcomes (00).** Every handler of this unit returns `TurnResult<T>` and states each refusal's kind with `.keep()?` or `.discard()?`. `Keep` is used where bookkeeping must survive the refusal: an authorization denial's trace node, the hop-limit owner notice, audit counts of limit refusals, token-use records, and the invocation record's `last_act` and wake ordinal after a refused `act`. `Discard` is for a refusal found after the turn changed state it must not keep, and for storage failures (`From<StoreError>`).
- **Staging (00 "Router parts and hooks").** `Dispatch` changes its in-memory state (queues and their byte accounting, slots, the round-robin cursor, invocation records, breaker mirrors, repetition notices, bound modules and outstanding compile marks with their attempt IDs) only through a per-turn stage: `finish_turn(true)` applies it, `finish_turn(false)` drops it. Every hook below writes to the stage too. `Effect::Spawn` and `Effect::OwnerNotice` go through `ctx.effects`, so a rolled-back turn starts nothing and notifies nobody.
- JSON-profile failures are intrinsic: values arriving as JSON text in host calls are parsed with `bkbus_json::parse` and refused `invalid-payload` before step 0 (08 does the same for the API).
- The actor accepts a side effect only in a turn where `now < authority_until` of the invocation's record, and refuses `act` when the record's mode cannot act. Grantee, listener, mode, version and trace come from the record, never from the worker.
- **Repetition (§12.3) is checked only at invocation start** (Task 4), against the chain of the node about to invoke the listener. No publish or wake acceptance path calls `repetition_exceeded`; they check hops only (`derive_child`).
- Live wake delivery and token round trips are not asserted here: 07b tests reach wakes only through the programmable `StubWakes` (09 and 11 assert delivery, #17).

## Review focus

1. **One decision path.** No operation re-checks mode, policy, grant or version outside `authorize`; publish's per-topic limit is at step 10. Test: Task 5's error matrix through real replies.
2. **Masking.** A caller with no grant and no ownership learns nothing from code, message or data. Test: `masked_error_has_no_message_or_data`.
3. **Worker authority.** Admission re-checks, for dispatch and for actions; a host call past `authority_until` or an `act` from a compute-only record changes nothing. Tests in Task 5.
4. **Breaker classification.** `classify` is 00's `EndClass` table, row for row. Refused-downstream only for errors and traps after a refused **last** act; a timeout (`Outcome(Timeout)` or `Killed(OwnDeadline)`) counts only when the ticket's `cutoff` is `ListenerDeadline`; `Killed(Collateral)` never counts; `Killed(MemoryCeiling)` counts as a crash whatever the cutoff; every load failure suspends the listener (only if the reporting version is still active, Task 5) and never counts. Tests in Task 5.
5. **Fairness.** Per-grantee slot ceiling derived from listeners; round robin across grantees. Tests in Task 4.
6. **Commit and rollback.** Refusals that must leave a record use `Refusal::Keep`; dispatch state of a rolled-back turn is gone; a hook's `Refusal` rolls back the whole turn, whatever its variant; trace writes return their error. Tests in Tasks 3, 4 and 5.
7. **Completion retry.** A rolled-back `Ended` or `CompileDone` is re-run until it commits; a repeat after the commit is a no-op by invocation ID or attempt ID; a compile report for a version that is no longer active binds and suspends nothing. Tests: `failed_ended_turn_is_retried_once`, `compile_report_kept_and_retried`, `failed_compile_report_replay_is_noop`, `compile_report_for_inactive_version_changes_nothing`.
8. **No stranded actions, no stale suspensions.** A load failure (from an invocation, a compile error of any kind or the code cap) of the active version finishes every queued `ActionWork` of the listener with `LoadFailed`; one from a superseded version suspends nothing but still finishes its own invocation; a rolled-back admit turn answers `AdmitRefusal::Unavailable`. Tests: `cold_start_code_cap_fails_pending_action`, `stale_version_load_failure_suspends_nothing`, `non_load_compile_error_is_load_failure`, `failed_admit_turn_answers_unavailable`.

## Module layout (07b's files)

```
crates/bkbus-core/src/router/
  trace.rs     TraceState, derive_child, chain keys, hop and repetition limits, trace-log nodes and their outcome updates, action contexts,
               Resolved, TokenUseResult, log_token_use, the resolve_token stub
  authz.rs     Op, Authorized, Denial, Router::authorize, RouterCtx::authorize, entry_version_accepted, the static step functions
  publish.rs   Session::publish, publish_internal, envelope
  queue.rs     per-listener queues, node byte budget, projection, Dispatch (the RouterPart) and its stage
  sched.rs     slots, round robin, slot ceilings, invocation start, repetition check, WorkerSpec building
  invoke.rs    invocation records, admission, host calls, outcome classification (EndClass), breaker, load failures
  kv.rs        KV operations (API and host calls)
```

## Interfaces

**Consumed from 07a:** `TraceParent`, `TokenOrigin`, `WakeRequest`, `KeySpec`, `WakeAccepted`, `WakeStarted`, `EndClass` (with `Collateral`; 00 "Wakes", data in `router/wake_port.rs`), `RouterCtx` (07b adds the field `trace: &'a mut TraceState` at `ext(07b)`), `RouterPart` with 00's return types (hooks `on_grants_changed`, `on_grantee_blocked`, `on_paused`, `on_topic_version`, `on_tick`, `on_automation_activated`, `on_resume_listener`, `finish_turn`, `shutdown`, and the hosted-action hooks `on_action_admit`, `on_wake_started`, `on_action_ended`), `GrantChange`, `TurnResult`, `Refusal`, `RefuseExt`, `Effect::{Spawn, Prepare, OwnerNotice, Send}`, `PrepareJob` and `Command::is_internal_report()` (07b adds `PrepareJob::Compile` and `Command::CompileDone` at `ext(07b)`), `WakePort` (`accept` returns `TurnResult<WakeAccepted>`), `StubWakes`, `consent::wake_request_compatible(snapshot, grant, current_request)` (the one §10.1 test), `FakeBackend`/`FakeStep` (incl. `on_compile`), `TestNode` (incl. `recording_part` with `fail_after_write(hook)`, which makes the named hook write once and then return a storage-failure `Refusal::Discard`, and `refuse_admit(r)`, which makes its `on_action_admit` return `Ok(Err(r))` once, `fail_next_commit`, `fail_next_begin`, `hold_ticks` (async: tests write `hold_ticks().await`), `seed_grant`, `seeded_session`), the test-only `Node::set_grant_expiry` and `revoke_grant`, `NodeSnapshot` and its views (incl. `requests_of`), `Limits` (incl. `token_ttl_ms`, `action_token_ttl_ms`), `TokenBucket`, `RollingWindow`, `share_for`. From 06: `InvocationTicket` with `cutoff`, `Cutoff`, `AdmitRefusal` (`Expired(Cutoff)`, `Ineligible(String)`, `Unavailable`), `InvocationEnd`, `KillReason` (reported per invocation). From 07a's actor: `ctx.poison` and the retry of a rolled-back internal report (`Ended`, `CompileDone`; 00 "Command outcomes"). From 04: `trace_append`, `trace_set_token`, `trace_set_outcome`. From 05a: `MAX_GRANTEE_CODE_BYTES` and `check_grantee_code_size(total) -> Result<(), LoadError>` (`LoadError::CodeTooLarge(total)`, 00 "Worker channel"). 07b replaces the `stubs` arms `Publish`, `Kv`, `Admit`, `HostCall` and `Ended`, and adds `dispatch: Dispatch` to `Router` at `ext(07b)`.

**Produced:**

```rust
// trace.rs. TraceParent and TokenOrigin are 07a's data (00 "Wakes"):
//   Root; Stale { origin, presenter }: an authentic expired token, a new trace whose first node records staleParent (§12.2);
//   Token { origin, presenter }: from resolve_token; Node { node_id, ctx, names }: a delivered event or an action node inside the node.
pub(crate) struct TraceState { /* trace key (sealed meta "trace_key", id "trace_key_id") and the two token TTLs from Limits; nothing else in memory */ }
impl TraceState {
    pub fn load_or_create(store: &Store, limits: &Limits) -> Result<TraceState, StoreError>;   // 00 "Trace codec": keeps limits.token_ttl_ms and
        // limits.action_token_ttl_ms for 07c's issue_token (so bkbusd-fixture's --token-ttl-ms reaches it); 07c's codec uses the same key
    pub fn chain_key(&self, e: &ChainEntry) -> ChainKey;     // first 8 bytes of HMAC-SHA-256(key, grantee ‖ 0x00 ‖ listener ID)
    pub fn derive_child(&mut self, effects: &mut Effects, parent: &TraceParent, listener: Option<&ChainEntry>) -> Result<Derived, BusError>;
        // Derived { ctx: TraceContext, names: Vec<ChainEntry> /* ctx.chain's names, in order */ }: names = the parent's names (Node's, or
        // Token's after attach_names; none for Root and Stale) plus `listener` when Some. The envelope's EnvelopeTrace.chain, the trace-log
        // record, 09's WakeRec.chain_names and every keep_chain_names call take them from here.
        // Root, Stale → new trace; Token { origin: o, .. } → same trace and generation, caused_by o.origin_node_id, hops o.hops + 1, chain o.chain;
        // Node → same trace and generation, caused_by node_id, hops + 1, chain + chain_key(listener) when Some.
        // hops > hop_limit → HopLimit and Effect::OwnerNotice (§12.3); the caller refuses with Refusal::Keep so the notice runs
    pub fn action_context(&self, notification: &TraceContext, notification_id: &str) -> TraceContext;  // same trace, new generation, hops 0, empty chain (§12.1)
    pub fn repetition_exceeded(&self, ctx: &TraceContext, listener: &ChainEntry) -> bool;   // ≥ repetition_limit occurrences of its key; called only by sched.rs
    pub fn log_node(&mut self, tx: &mut WriteTx, rec: TraceRecord, now_ms: i64) -> Result<(), StoreError>;   // creates a node: 04's trace_append with the caps of §12.4.
        // Never called twice with one node ID: a later outcome goes through set_outcome
    pub fn keep_chain_names(&mut self, tx: &mut WriteTx, chain: &[ChainEntry], until_ms: i64) -> Result<(), StoreError>;   // 04's chain_names_keep with chain_key(e) for each entry; every token issue site, same transaction, until = the token's expiry
    pub fn set_outcome(&mut self, tx: &mut WriteTx, node_id: &str, outcome: &str) -> Result<(), StoreError>;   // 04's trace_set_outcome: updates the
        // existing node's `outcome` in place, keeping its other fields; Ok(()) with nothing written when no node has that ID (evicted). 07b's `expired` and `interrupted`
        // delivery outcomes; 09's wake finals, at finality and at restart reconciliation (round 3 #11)
    // 00 "Trace codec":
    pub fn resolve_token(&self, token: Option<&str>, presenter: &str, now_ms: i64) -> Resolved;
    pub fn attach_names(&self, tx: &WriteTx, r: &mut Resolved) -> Result<(), StoreError>;
        // the one store-backed step after resolve_token, in the same turn and before derive_child: for Token { origin, .. },
        // 04's chain_names_get(&origin.chain); every key found → names filled, in chain order; any key missing →
        // r.parent = Stale { origin, presenter }, r.state = Some(TokenState::Stale), warning unchanged (a new trace linked by staleParent,
        // as for an expired token). Other parents unchanged. derive_child returns them, with the listener's appended, as Derived.names.
        // stub: replaced by 07c Task 1. None → Resolved { parent: Root, warning: None, state: None, presenter };
        // Some(_) → Resolved { parent: Root, warning: None, state: Some(TokenState::Unverifiable), presenter }. Pure, writes nothing.
    pub fn log_token_use(&mut self, tx: &mut WriteTx, r: &Resolved, op: &'static str, result: TokenUseResult, now_ms: i64)
        -> Result<(), StoreError>;   // 00 "Trace codec"; called with `?`, so a failed write rolls the turn back (round 4 #1)
        // Ok(()) and no write when r.state is None. Otherwise a trace-log `token` record { presentedBy, token: state, operation,
        // result: {nodeId} | {repeatOf} | {refused: <the real code, Denial.real, never the masked one>} }, under the origin's trace ID for Valid and Stale, else under the created
        // node's trace ID, else under its own record ID. With Node(id) it also writes the created node's `token`, `presentedBy` and,
        // for Stale, `staleParent: { traceId, nodeId }` onto that node (04's trace_set_token; 00 "Trace codec"), whatever the state
}
pub(crate) struct Resolved { pub parent: TraceParent, pub warning: Option<TraceWarning>, pub state: Option<TokenState> /* None: no token */,
    pub presenter: String }                                                                                                 // 00
pub(crate) enum TokenUseResult { Node(String), Repeat(String), Refused(ErrorCode /* Denial.real.code for a denial */) }    // 00
pub(crate) struct TraceRecord { pub trace_id: String, pub node_id: String,
    pub kind: &'static str /* event | delivery | wake | notification | action | denial | drop | token */,
    pub topic: Option<String>, pub publisher: Option<String>, pub record: Value /* metadata only: caused_by, generation, hops, chain names, codes, outcome */ }

// authz.rs
pub(crate) enum Op<'a> {
    Trigger { topic: &'a str, schema_version: u32, payload: &'a Value },
    Deliver { sub: &'a SubscriptionView, event_version: u32 },              // payload already validated at publish
    Wake { participant: &'a str, entry: &'a str, entry_version: Option<u32> /* Some from the API, None hosted */, payload: &'a Value },
    Notify { notification: &'a Value },
    ActionDelivery,                                                        // the notifier, at each action delivery and hosted action admission
}
pub(crate) struct Authorized { pub implicit: bool, pub grant: Option<GrantView>, pub version: u32 }
pub(crate) struct Denial { pub real: BusError, pub public: BusError /* real, or BusError::masked() */, pub step: u8 }   // 00
impl Router { pub(crate) fn authorize(s: &NodeSnapshot, caller: &Grantee, op: &Op<'_>, now_ms: i64) -> Result<Authorized, Denial>; }
    // pure, no I/O; now_ms is the turn's wall time: a grant with expiresAt ≤ now_ms fails step 7 even before 07a's expiry tick revokes it.
    // For Op::Wake it resolves the caller's current request for the entry from s.requests_of(caller) and calls 07a's
    // consent::wake_request_compatible(s, grant, current_request) for the §10.1 exception (Task 2)
impl RouterCtx<'_> { pub fn authorize(&mut self, caller: &Grantee, op: Op<'_>) -> Result<Authorized, Denial>;   // a failed denial-node write calls ctx.poison
                     pub fn last_denial(&self) -> Option<&Denial>; }                                        // the turn's latest refusing authorize (00 "Authorization"); The slot is reset when each turn's context is built, before the handler runs; a successful `authorize` does not clear it.
    // 07b owns the slot (set by every refusing ctx.authorize, cleared per turn); 09's API Wake arm reads it after WakePort::accept refuses
    // passes self.now_ms; on denial: trace-log `denial` node {caller, op, object, step, real code}; returns the whole Denial.
    // Callers reply with denial.public and refuse with `.keep()?` so the denial node is committed; they log denial.real where a record needs it.
pub(crate) fn entry_version_accepted(entry: &EntryView, requested: Option<u32>, grant: Option<&GrantView>) -> bool;  // §10.1, step 8
pub(crate) mod steps { /* step_1 … step_9 as separate functions over &NodeSnapshot; 07c's judge calls the static ones */ }

// publish.rs
pub(crate) fn publish_internal(ctx: &mut RouterCtx, d: &mut Dispatch, caller: &Grantee, p: PublishParams, parent: TraceParent)
    -> TurnResult<PublishResult>;   // the API path (after token resolution) and the hosted act.publish

// queue.rs, sched.rs
pub(crate) struct Dispatch { /* committed state + per-turn stage: queues, slots, invocation records, breakers, repetition notices */ }   // implements RouterPart
pub(crate) enum WorkItem { Event(Queued), Action(ActionWork) }
pub(crate) struct ActionWork { pub execution_id: String, pub grantee: Grantee /* the notifier */, pub listener_id: String, pub version: Hash /* code hash */,
    pub record_expires_at_ms: i64 /* the persisted action record's expiry: 07c fills it from the record on first enqueue and on re-enqueue at start */,
    pub action: NotificationAction, pub parent: TraceParent /* Node: the action node */ }
pub(crate) enum Enqueued { Queued, ListenerSuspended(String) }   // 00 "Router parts and hooks": onto a suspended listener nothing is queued
impl Dispatch { pub(crate) fn enqueue_action(&mut self, ctx: &mut RouterCtx, w: ActionWork) -> TurnResult<Enqueued>; }   // 07c's hosted actions use the same slots and
    // admission. It stages the work and calls schedule, which may write delivery nodes, so callers (07c's activation and restart) use `?` (round 5)
pub(crate) fn slot_ceiling(s: &NodeSnapshot, g: &Grantee) -> u8;   // §9.2: min(4, dispatch listeners + 1 if any module has an action handler)

// Task 4: the scheduler's compile job and its report (added to 07a's PrepareJob and Command at ext(07b))
pub(crate) struct CompileJobId { pub grantee: Grantee, pub version: Hash /* the grantee's active content hash when queued */,
    pub code_hash: Hash /* the module hash (component) or bundle hash (JS) in the CacheKey */,
    pub attempt: String /* ULID, fresh per queued job; the staged outstanding mark for (grantee, version) holds it (round 6) */ }
// PrepareJob::Compile { id: CompileJobId, key: CacheKey, files, entry }: the preparation pool calls backend.compile (a memory-cache hit returns at once)
// Command::CompileDone { id: CompileJobId, result: Result<Arc<CompiledModule>, CompileError> }: is_internal_report() is true; Clone (the testing replay)

// invoke.rs
pub(crate) struct InvocationRecord { pub id: String, pub delivery_id: String, pub grantee: Grantee, pub listener_id: String,
    pub version: Hash, pub mode: HandlerMode, pub parent: TraceParent /* Node: the delivered event or action node */,
    pub state: InvState /* Started | Admitted { authority_until: Instant, cutoff: Cutoff } */, pub act_authority: bool, pub wake_ordinal: u32,
    pub last_act: Option<LastAct /* Accepted | Refused(ErrorCode) */>, pub action_execution: Option<String>,
    pub expires_at_ms: i64 /* the event's expiry, or the action record's */ }
pub(crate) fn classify(end: &InvocationEnd, rec: &InvocationRecord) -> (EndClass, Option<&'static str>);
    // 00's EndClass table, row for row; the str is the table's "code passed / stored" (the refused act's code for RefusedDownstream,
    // else "error", "trap", "timeout", "expired", "crashed", "interrupted", "expired" or "not-started" for NotAdmitted(Expired(EventExpiry | ListenerDeadline)), "not-admitted",
    // "storage-unavailable" for NotAdmitted(Unavailable), "start-failed", "load-failed"); None only for Ok
pub(crate) enum LoadFailure { Load(LoadError) /* an Ended's LoadFailed, or the code cap's CodeTooLarge */, Compile(CompileError) /* any compile error */ }
    // 00 "Command outcomes", round 6. Display is the stored reason: the inner error's Display (05a's for LoadError, 06's for CompileError)
impl Router { pub(crate) fn fail_load(&mut self, ctx: &mut RouterCtx, grantee: &Grantee, listener_id: &str, version: &Hash, reason: &LoadFailure)
    -> TurnResult<bool>; }
    // Task 5: the one load-failure path, a Router method so it can call on_action_ended on every part; called from the Ended and CompileDone arms.
    // version is the reporting one (InvocationRecord.version or CompileJobId.version). Not the grantee's active content hash in this turn →
    // Ok(false), nothing changed. Otherwise it suspends the listener (Task 5) → Ok(true)
pub(crate) fn notify_hosted(ctx: &mut RouterCtx, rec: &InvocationRecord, notification: Value) -> TurnResult<ActReply>;
    // stub returning not-permitted (Keep); replaced by 07c Task 2
```
`TokenState` is added to `bkbus_proto` (ungated, kebab-case on the wire) by Task 1, because `Resolved` needs it. `Session::publish` calls `ctx.trace.resolve_token`, whose 07b body is the stub above (07c Task 1 replaces the body and moves it to `tokens.rs`; the call site does not change).

---

### Task 1: trace context, chain keys, hop and repetition limits, trace-log nodes, token-use log

**Files:** `router/trace.rs`, `bkbus-proto` (`TokenState`), `router/mod.rs` (`ext(07b)`: the `trace` field of `RouterCtx`, created at start with `load_or_create(&store, &cfg.limits)`), test `tests/trace.rs`.

The trace log stores the names next to each node: a `Node` parent carries its `names`; a child created by a listener has `names + [listener]`. For a `Token` parent the names come from 04's `chain_names` table, which outlives trace-log eviction. `log_node` keeps the names of every chain entry of the node it logs (`chain_names_keep`, same transaction) until `now_ms + max(token_ttl_ms, action_token_ttl_ms)`. Every token issue site also calls `keep_chain_names(tx, names, token_expiry_ms)` in the issuing transaction with the names it holds itself (a held or re-offered wake keeps them in its record, 09), so a token issued later than its node was logged, or after a wall-clock jump, still finds every name until it expires; a later expiry already recorded is never lowered. `purge_chain_names(now_ms)` runs with the trace-log purge. A key with no row makes the token `Stale` through `attach_names`, the one place names are read. The child envelope's `EnvelopeTrace.chain` and the trace log use these names. Test `token_names_survive_trace_eviction` (07b has no token codec yet, so the test seeds the parent: `keep_chain_names` for a chain of one listener until t + TTL, the origin's trace-log row evicted, then `attach_names` on a seeded `Resolved { parent: Token { origin with that chain, names: [] }, state: Some(Valid), .. }` and `derive_child` from it: the child's envelope chain and trace record carry the (grantee, listener ID) names; after `purge_chain_names` past the keep time, the same seeded `Resolved` becomes `Stale` with state `Stale`). The real token round trip is 09's `held_wake_token_keeps_chain_names`. `TraceState` keeps nothing in memory but the key and the two token TTLs, which never change while the node runs, so it needs no staging; the per-(trace, listener) repetition notice set lives in `Dispatch`'s stage (Task 4). A node is created once with `log_node`; a later outcome on it goes through `set_outcome` (00 "Trace codec": updated in place by ID, never a second row with the same ID).

- [ ] **Step 1: tests:**
  - `root_has_new_ids_and_zero_hops` (`traceId` 32 hex, generation `g_<ulid>`, `caused_by` none);
  - `child_of_node_links_to_it` (parent `Node { node_id: "E1", ctx(hops 2) }`, listener `owner/lupe-mail`: `caused_by == "E1"`, hops 3, same trace and generation, chain = parent chain + that listener's key);
  - `child_of_token_origin` (`Token { origin: o, presenter: "gmailtray" }` with `o.hops == 1`: `caused_by == o.origin_node_id`, hops 2, generation `o.generation`);
  - `stale_parent_starts_new_trace` (`Stale { origin: o, presenter }`: new `traceId`, hops 0, `caused_by` none);
  - `created_node_carries_token_fields` (`log_node` of a node `E`, then `log_token_use(&Resolved { Stale .. }, "publish", Node("E"))` → `E`'s stored row has `token: "stale"`, `presentedBy`, `staleParent: { traceId: o.trace_id, nodeId: o.origin_node_id }`; with a `Token { .. }` parent → `token: "valid"`, `presentedBy`, no `staleParent`; with `Root` and state `Forged` or `Unverifiable` → that state and `presentedBy`; with `state: None` → none of the three and no `token` record);
  - `log_token_use_records_each_use` (three calls for one `Resolved`, results `Node("E1")`, `Repeat("E0")`, `Refused(NotGranted)` → three `token` records with `presentedBy`, `token`, `operation`, and `result` `{nodeId}`, `{repeatOf}`, `{refused: "not-granted"}`; a `Valid` use is filed under the origin's trace ID, an `Unverifiable` refused use under its own record ID);
  - `resolve_token_stub_is_pure` (`resolve_token(Some("x"), ..)` writes nothing and returns `Root`, no warning, state `Unverifiable`; `None` → state `None`);
  - `chain_key_is_keyed_hash` (same entry, two keys → different values; fixed key → value from a Python HMAC in the comment);
  - `chain_key_separates_grantee_and_listener` (`("a","bc")` ≠ `("ab","c")`);
  - `hop_17_refused` (`HopLimit`, one `Effect::OwnerNotice`);
  - `action_context_new_generation_hops_zero`;
  - `fifth_repetition_detected` (a listener 4 times in the chain → `repetition_exceeded`; 3 times → not);
  - `trace_log_records_names_not_keys` (`log_node` for a child: the stored record lists `{grantee, listenerId}` pairs);
  - `set_outcome_updates_node_in_place` (`log_node` of a `wake` node `W` with `caused_by`, hops and chain names, then `set_outcome(W, "acked")`; the trace holds exactly one row with ID `W`, with its original metadata and `outcome: "acked"`; an unknown (evicted) ID → `Ok(())`, nothing written);
  - `load_or_create_keeps_key_and_ttls` (`Limits` with `token_ttl_ms: 50` and `action_token_ttl_ms: 70`: the `TraceState` holds both; a second `load_or_create` on the same store returns the same key ID).
- [ ] **Steps 2–5:** run (fail), implement, run (pass), commit `07b: trace context, loop limits, token-use log`.

### Task 2: authorization procedure (§11.4–11.5)

**Files:** `router/authz.rs`, test `tests/authz.rs` (pure cases over a `SnapshotBuilder` snapshot). The matrix through real replies is at the end of Task 5, once publish and host calls exist.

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
7. grant → `NotGranted`: an unexpired (`expiresAt` absent or `> now_ms`, the turn's wall time, so a grant past its expiry fails here before 07a's expiry tick revokes it), unsuspended current revision for (capability, object, active version); view equal to the subscription's or `full`; every field of the effective field set in the grant with the same field schema hash; the recorded payload schema hash (trigger), entry contract (wake) and topic contract hash match the current ones. `Notify` and `ActionDelivery` need a `notify` grant (no implicit right, automations included). **A suspended, expired or wrong-version grant fails here, whatever step 8 would say.** One exception (§10.1 incompatible request, 00 "Authorization"): for `Wake`, if the caller's only matching grant is a `wake` grant suspended with reason `entry-contract`, `authorize` resolves the caller's **current** request for the entry from `s.requests_of(caller)` and calls 07a's `consent::wake_request_compatible(s, grant, current_request)`. When that is false (the current request lists no entry version sharing the active version's schema hash), the request is **inactive**, not denied here: step 7 hands it to step 8 marked incompatible. When it is true, the suspended grant fails step 7 as usual. 07b has no second copy of the §10.1 test.
8. version → `SchemaVersionConflict`: `Trigger.schema_version` is the active version (§8.2); `Deliver.event_version` is the active version and the subscription is active for it (`schemaVersions`, or the view-hash exception of §6.5); `Wake` per `entry_version_accepted` (API: the active version, or an earlier one with the same schema hash and `doc` hash; hosted: the active version is in the grant's `entryVersions` (or the version recorded at approval), or shares a schema hash with one of them, §10.1). A `Wake` marked incompatible by step 7 always fails here; the caller holds a grant, so it is never masked. Step 8 is otherwise reached only with a grant that passed step 7 or an implicit right.
9. payload → `InvalidPayload`: `Trigger` against the active topic schema, `Wake` against the entry schema (`RootKind::WakeEntry`), each with `StepMeter::new(100_000)`; `Notify`: the `Notification` decodes with `bkbus_proto::decode::<Notification>` (00: object positions, unknown fields refused; the API path arrives already decoded through `NotifyParams`, the hosted path is the host call's JSON text parsed with `bkbus_json::parse` and then decoded), at most 3 actions, labels at most 32 characters, action IDs follow §5.3 and are unique, `data` at most 4 KiB serialized. (Cutting and sanitizing `title`/`body` are 07c's, after authorization, and never refuse.)

**Masking:** at the end of `authorize`, if the caller neither owns the object nor holds any grant on it (suspended grants count), a denial from steps 3, 4, 6, 7 or 8 gets `public = BusError::masked()`: code `not-granted`, the fixed message, no data. Steps 1, 2 and 9 are never masked (9 is reached only after 7 or 5 passed). `Notify`/`ActionDelivery` have no object and are never masked.

- [ ] **Step 1: tests (pure):**
  - `step1_paused_first` (paused and caller disabled → `real == BusPaused`);
  - `step2_caller_state_always_real` (a disabled caller without grants → `public == ParticipantDisabled`);
  - `step3_target_disabled_hidden_without_grant` (`real == ParticipantDisabled`, `public == masked`);
  - `step3_target_disabled_visible_with_suspended_grant`;
  - `step4_unknown_topic_hidden` (`real == UnknownTopic`, `public == masked`);
  - `step4_unknown_topic_visible_with_suspended_grant` (`public == UnknownTopic`);
  - `step5_own_topic_needs_no_grant`;
  - `step6_trigger_on_collect_topic_forbidden` (own topic too);
  - `step6_view_not_grantable` (`grantableViews.observe == ["summary"]`, subscription view `headers` → `PolicyForbids` for a caller holding some grant on the topic);
  - `step6_full_permits_named_view` (`grantableViews.observe == ["full"]`, subscription view `headers` → passes step 6);
  - `step6_wakeable_by_automations` (participant waker → `PolicyForbids`; automation → passes);
  - `step6_own_entry_ignores_wakeable_by_self`;
  - `step7_field_hash_mismatch`; `step7_full_grant_covers_named_view`; `step7_suspended_and_expired_grants_deny`; `step7_contract_hash_mismatch_denies`;
  - `step7_expiry_uses_turn_time` (a grant with `expiresAt` T, still unrevoked in the snapshot: `now_ms` T − 1 passes step 7; `now_ms` T → `step == 7`, `NotGranted`);
  - `step7_suspended_grant_wrong_version_not_granted` (suspended trigger grant, `schema_version` ≠ active → `step == 7`, `real == NotGranted`, public as is);
  - `step7_entry_contract_suspension_compatible_not_granted` (a `wake` grant suspended for `entry-contract`, request lists v1, active v2 has v1's schema hash and another `doc` → `step == 7`, `NotGranted`);
  - `step8_current_grant_wrong_version_conflict` (`real == SchemaVersionConflict`, `step == 8`, public as is);
  - `step8_incompatible_wake_request_conflict` (§10.1: a `wake` grant suspended for `entry-contract`, the waker's current request lists only v1, active v2 has another schema hash → `step == 8`, `real == public == SchemaVersionConflict`; the same grant suspended for another reason → `step == 7`, `NotGranted`);
  - `step7_wake_exception_reads_current_request` (the same suspended grant, approved for v1, but the waker's current request in `requests_of` now lists v2 → compatible, so `step == 7`, `NotGranted`, not a conflict);
  - `step8_wake_earlier_version_same_schema_and_doc_accepted`, `step8_wake_earlier_version_other_doc_refused`;
  - `step9_after_grant` (no grant, invalid payload → masked `not-granted`, not `InvalidPayload`);
  - `step9_notification_label_33_refused`, `step9_four_actions_refused`, `step9_duplicate_action_ids_refused`;
  - `masked_error_has_no_message_or_data` (the public error equals `BusError::masked()` field by field; `ctx.authorize` in a `testing` command returned a `Denial` whose `real` is `UnknownTopic` and `step` 4, and wrote a `denial` node with that real code and step, still present after the turn).
- [ ] **Steps 2–5:** run (fail), implement `authorize` as a straight-line function over `&NodeSnapshot` and `now_ms` (no I/O), run (pass), commit `07b: authorization procedure`.

### Task 3: publish

**Files:** `router/publish.rs`, `router/mod.rs` (the `Publish` arm), test `tests/publish.rs`. Delete 07a's `stub_arms_answer` test.

**Interfaces (produces):** the `Session::publish` handler and `publish_internal`.

Order:
- **Token (API only):** `let mut r = ctx.trace.resolve_token(p.trace_token.as_deref(), caller.as_str(), now_ms)` first, then `ctx.trace.attach_names(tx, &mut r)?` (reads only). Neither writes, so every later exit can log the use.
- **Decode:** the API path arrives profile-checked (08); the hosted path parses `payload` text with `bkbus_json::parse` (`InvalidPayload`).
- **Step 0 (caller):** payload at most `limits.payload_bytes` serialized (`TooLarge`); `limits.publish_per_participant_s` per participant (bucket 10×; a hosted publish counts against the automation's bucket) → `RateLimited` with `retryAfterMs`.
- **Steps 1–9:** `ctx.authorize(caller, Op::Trigger { topic, schema_version, payload })`. On `Err(denial)` the reply is `denial.public` (`Keep`) and the token-use record gets `denial.real.code`.
- **Trace parent:** API: `r.parent`; hosted: the invocation's `TraceParent::Node`.
- **Step 10 (object):** `limits.publish_per_topic_s` per (participant, topic) (bucket 10×) → `RateLimited`; `derive_child` → `HopLimit` (hops only; no repetition check, §12.3); the node byte budget: if dropping the oldest events of the largest queues cannot fit the projected copies, `Overloaded` before acceptance (Task 4's `fits`; until Task 4 it is a stub that always fits).
- **Envelope (§7.1):** `id` = ULID; `source = { node, participant: caller.as_str(), verified }` (false for slice participants, true for automations); `time` = now (RFC 3339 ms `Z`); `expiresAt` = now + `expiresInMs` (`u64`, any positive JSON integer, clamped to 24 h before any arithmetic), default 15 min; `trace` = the event node's full context as `bkbus_proto::EnvelopeTrace` (`traceId`, `generation`, `causedBy`, `hops`, `chain` as (grantee, listener ID) names); `signature: None` (written `null`).
- Trace-log `event` node (metadata only; on the API path `log_token_use` with `Node(event_id)` adds the token fields to it, below); enqueue for each eligible subscription (`enqueue_event`, Task 4; until then the call is a no-op stub in `queue.rs`). The reply carries `traceWarning` from `r.warning` and does not wait for listeners.
- **Token-use log:** when a token was presented (`r.state.is_some()`), the `Session::publish` handler calls `log_token_use(&r, "publish", ..)?` exactly once in the turn, whatever happened: `Node(event_id)` on success, `Refused(code)` on any refusal, where `code` is the **real** one: `denial.real.code` for a denial from `ctx.authorize` (the reply is `denial.public`), the refusal's own code otherwise. API `publish` has no idempotency key (B.2), so it is never a `Repeat`. A failure of that write is a storage failure (`Discard`, round 4 #1), whatever the publish's own result.
- **Refusal kinds:** every refusal above is `Refusal::Keep`. It commits only bookkeeping (audit counts, the denial node, the hop-limit notice, the token-use record, the rate tokens taken); the envelope, the event node and the queue entries are written after the last check, so a refused publish changed nothing else. Storage failures are `Discard` (`From<StoreError>`).

- [ ] **Step 1: tests:**
  - `publish_returns_event_id` (26-char ULID; the trace log holds its `event` node; that the reply does not wait for delivery is Task 4's `publish_replies_before_delivery`);
  - `payload_65537_bytes_too_large`;
  - `per_participant_limit_is_step_0` (a caller with no grant: after 1_000 masked refusals in a burst, the next → `RateLimited`);
  - `per_topic_limit_is_step_10` (a granted caller with per-participant headroom: 100 pass, the 101st → `RateLimited` with `retryAfterMs`; an ungranted caller publishing 200 times to the same topic gets masked `not-granted` every time, never the per-topic refusal);
  - `wrong_schema_version_conflict` (a current grant: `SchemaVersionConflict`);
  - `expires_default_15_min_and_clamped_to_24h`;
  - `denial_node_survives_refused_publish` (an ungranted publish → masked reply; the trace log holds the `denial` node with the real code after the turn);
  - `publish_to_collect_topic_policy_forbids`;
  - `source_participant_is_never_from_caller_claim`;
  - `token_use_logged_once_per_publish` (with `traceToken`: an accepted publish → exactly one `token` record, `presentedBy` the caller, `operation: "publish"`, `result: {nodeId: <event id>}`; an ungranted publish with a token → masked reply and exactly one `token` record with `result: {refused: "not-granted"}`; a `rate-limited` one → one record with `{refused: "rate-limited"}`; a publish without a token → no `token` record). The state is not asserted here (the stub says `unverifiable`; 07c asserts the states);
  - `masked_publish_token_log_keeps_real_code` (with `traceToken`, an ungranted caller publishes to a topic that does not exist: the reply equals `BusError::masked()`; the one `token` record has `result: {refused: "unknown-topic"}`, the real code, and the `denial` node has step 4);
  - `expired_grant_refused_before_tick` (`hold_ticks().await`, so no `Tick` runs; a granted caller; 07a's `set_grant_expiry` puts its grant's expiry 1 s ahead; `clock().advance(2 s)` with no `tick`; the next publish → `not-granted`, the `denial` node has step 7, and the grant row is still unrevoked because no expiry tick ran).
  Hosted publishes (`act.publish`) and the rollback of a publish that enqueues are tested once the host-call path and queues exist: `hop_limit_from_invocation_parent` and `hosted_publish_invalid_json_text_refused` in Task 5, `publish_rolled_back_leaves_no_queue_entry` in Task 4.
- [ ] **Steps 2–5**, commit `07b: publish`.

### Task 4: queues, eligibility, projection, scheduling

**Files:** `router/queue.rs`, `router/sched.rs`, `router/prepare.rs` (`ext(07b)`: the `PrepareJob::Compile` job), `testing.rs` (at `ext(07b)`: `TestNode::compile_reports_handled(n: u64)`, which resolves once `n` `CompileDone` turns have committed since the node started (it polls a `testing` counter the actor bumps on each such commit; 2 s timeout, then it panics), and `TestNode::replay_compile_done()`, which sends a clone of the last committed `CompileDone`, attempt ID included, as a new internal report and returns after one `Probe` round-trip, so its turn has run), `router/mod.rs` (`ext(07b)`: `dispatch` field; `Command::CompileDone`, marked `is_internal_report()`, and its arm; the `Ended` arm in its first form, which only removes the invocation record, frees the slot and calls `schedule`, and does nothing when no record has that invocation ID (a repeat after a committed `Ended`, Global constraints); Task 5 adds classification), test `tests/dispatch.rs` (FakeBackend records `InvocationRequest`s and ends them on demand with `fake.end`).

**Interfaces (produces):**
```rust
pub(crate) struct ListenerQueue { /* VecDeque<Queued>, per-topic byte and count accounting */ }
pub(crate) struct Queued { pub envelope: DeliveredEnvelope, pub bytes: usize, pub schema_version: u32, pub parent: TraceParent /* Node: the event */,
    pub queued_at: Instant, pub expires_at_ms: i64 }
impl ListenerQueue { pub fn push(&mut self, q: Queued, subscribed_topics: usize, limits: &Limits) -> Vec<Queued> /* dropped */;
                     pub fn pop_live(&mut self, now_ms: i64) -> (Option<Queued>, Vec<Queued> /* expired */); }
impl Dispatch { fn fits(&self, bytes: usize) -> bool; fn enqueue_event(&mut self, ctx, env: &Envelope, parent: TraceParent) -> TurnResult<()>;
                fn schedule(&mut self, ctx: &mut RouterCtx) -> TurnResult<()>; }   // fills free slots; called after every command that can free or add work.
                // Both write trace nodes (drops, deliveries), so a storage failure is a Discard that rolls the turn back
```
Rules:
- **Staging:** every method above works on the turn's stage (Global constraints); `fits` reads the staged accounting.
- **Eligible:** subscriptions to the topic whose grantee is active, whose subscription is active and whose listener is not suspended (load failure, breaker cool-down or hold; Task 5), and that pass `ctx.authorize(Op::Deliver)`.
- **Projection:** the payload reduced to the effective field set; `source` kept whole (`EnvelopeSource`, `node` included, as Appendix A and D.1 `event-source` give listeners); `trace` reduced to `{traceId, hops}`; `signature` dropped (§7.2). `bytes` is the serialized size of the projected payload.
- **Per-listener bound:** 1 000 events and 4 MiB, each subscribed topic getting an equal share (`limit / topics`). On overflow, drop the oldest event of the topic using the most of the queue. Drops go to the trace log.
- **Node bound:** 64 MiB across all queues. Beyond it, drop the oldest events of the largest queues; if that is not enough, the publish fails with `Overloaded` before acceptance (Task 3).
- **Scheduling:** a listener's dispatch invocations never overlap; 32 slots per node; per grantee at most `slot_ceiling` = min(4, one per dispatch listener + 1 if any module has a notification-action handler) (§9.2; in the slice an automation has one listener, so 1 or 2); free slots go round-robin across grantees with waiting work, in arrival order within a grantee; `WorkItem::Action` (07c) is not blocked behind the listener's dispatch order but uses the same slots; a listener whose `limits.invocations_per_listener_min` bucket is empty stays queued, never dropped; an event that expires while waiting is dropped. A listener in breaker cool-down gets no slot; once the cool-down has passed it gets exactly one (the probe) until that invocation ends (Task 5).
- **Invocation start (event):** re-authorize (`Op::Deliver`, "at the moment the operation would take effect"); **repetition check, the only one in the node** (§12.3: `repetition_exceeded(event ctx, listener)` → skip, record a `drop` node; the first skip per (trace, listener) queues one `Effect::OwnerNotice`, remembered in the stage); `invocation_id` and `delivery_id` = fresh ULIDs (§8.2 `deliveryId`, recorded in the invocation record, the trace-log `delivery` node and the outcome row); `timeout` = min(listener `timeoutMs` or `limits.dispatch_default_ms`, topic `maxListenerTimeoutMs`, `limits.dispatch_max_ms`) (§8.5; the configured values, 1 000 and 5 000 by default; the same two settings give 10a's dry-run deadline and `bkbus guide`; test `configured_dispatch_max_applies`: with `dispatch_max_ms = 500`, a listener without `timeoutMs` on a topic without a cap is invoked with 500 ms); record the invocation (Task 5) with mode `Dispatch` and `expires_at_ms` = the event's expiry; `InvocationRequest { invocation_id, spec, module_id, handler: Handler::Dispatch(envelope), timeout, time_zone: cfg.time_zone, utc_offset_minutes: from the wall clock }`; queue `Effect::Spawn(req)`.
- **Invocation start (action):** no repetition check (an action context has an empty chain, §12.1); record the invocation with mode `Action`, `action_execution = Some(execution_id)`, `expires_at_ms = record_expires_at_ms`, `parent` = the action node, and a fresh `delivery_id` with its trace-log `delivery` node, as for events; `handler: Handler::Action(action)`, `timeout` = min(listener `timeoutMs` or `limits.dispatch_default_ms`, `limits.dispatch_max_ms`), as above without a topic cap; queue `Effect::Spawn(req)`. All authority checks happen at admission (Task 5).
- **WorkerSpec:** one `Arc<WorkerSpec>` per (grantee, active version), `max_in_flight = slot_ceiling`, modules from the bound `ModuleRef`. 07a's activation binds it (after its own `check_grantee_code`). After a restart nothing is bound: when a listener has work and its (grantee, active version) has no bound module and no compile job outstanding, the scheduler stages the outstanding mark `(grantee, version) → attempt` and queues `Effect::Prepare(PrepareJob::Compile { id, key, files, entry })`, with `id = CompileJobId { grantee, version: the active content hash, code_hash: the hash in the key, attempt: a fresh ULID }`; the listener's work waits. The preparation pool calls `backend.compile` and sends `Command::CompileDone { id, result }`.
- **Compile report (`CompileDone`, round 5, round 6).** An internal report (07a keeps and re-runs it after a rollback). The arm first checks the attempt: if the staged outstanding mark for `(id.grantee, id.version)` is missing or holds another attempt ID, the turn commits with nothing changed (a replay after a commit, or a report of an attempt no longer outstanding). Otherwise it removes the mark in the stage, so the mark is consumed only if this turn commits and a rolled-back report finds it again on its retry. Then, if `id.version` is no longer the grantee's active content hash, or a module is already bound for it, the turn calls `schedule` and commits with nothing else changed: no binding, no suspension, no notice (a report for a superseded version). Otherwise, on `Ok(compiled)`: **code cap (§9.2, 00 `MAX_GRANTEE_CODE_BYTES`)**: sum `compiled.code.len()` over the grantee's modules and call 05a's `check_grantee_code_size(total)`, the one typed check (00 "Worker channel", round 4 #10). `Ok` binds the `ModuleRef`, builds the `WorkerSpec` and calls `schedule`. `Err(LoadError::CodeTooLarge(total))` (above 32 MiB) binds nothing and starts nothing, and becomes `LoadFailure::Load(LoadError::CodeTooLarge(total))`; a compile `Err(e)` of any variant (`Load`, `CpuBackstop`, `WallTimeout`, `NoCompileSlot`, `Worker`) becomes `LoadFailure::Compile(e)`, unconverted. Both are load failures (Task 5's `fail_load` with `id.version`, which also finishes the listener's queued `ActionWork`; until Task 5 the arm only consumes the mark and the listener's work waits). 07b never maps them to a `BusError`. The binding, the outstanding mark and the spec are staged, so a rolled-back report leaves none of them.

`Dispatch` hooks (`RouterPart`, all staged; each returns `TurnResult<()>` and passes a storage failure up with `?`, never a `Keep`, 00): `on_paused` discards every queue (§11.6); `on_grantee_blocked` (the grantee's own state changed: disabled, suspended, removed, deleted) discards the grantee's queues; `on_grants_changed` (revoked, expired, suspended) discards the queued events of listeners that relied on that grant; `on_topic_version` discards queued events of the superseded version (recorded as drops, §6.5); `on_tick` expires queued events, prunes outcome minute buckets once a minute (Task 5) and runs `schedule`; `finish_turn(committed)` applies or drops the stage; `shutdown` records the number of undelivered events per listener in the trace log (§8.2).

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
  - `repetition_skips_at_invocation_start_and_notices_once` (an event whose parent chain holds the listener's key 4 times: not invoked, a `drop` node; two such events in one trace → one `OwnerNotice`);
  - `revoked_grant_between_queue_and_start_skips_delivery`;
  - `revocation_discards_queue` (07a's `revoke_grant` → the listener's queued events are dropped and recorded);
  - `grant_expiry_discards_only_that_listener` (07a's `set_grant_expiry` on one of two listeners' grants, then a tick: only that listener's queue is dropped);
  - `pause_discards_queues`;
  - `new_topic_version_drops_old_events` (07a's register of v2 → queued v1 events dropped, drops in the trace log);
  - `inactive_subscription_version_not_in_range`;
  - `view_hash_exception_keeps_subscription_active` (v2 changes only a field outside the view: still active, `schemaVersion` 2 in the envelope);
  - `delivery_ids_unique_per_attempt` (two events → two `delivery_id`s, each ≠ `envelope.id`, each in the trace log);
  - `restart_compiles_before_first_invocation` (`restart`; the next event causes a `compile` call before `invoke`);
  - `compile_report_kept_and_retried` (round 5: `restart`; `hold_ticks().await`; `fake().hold_compiles()`; publish one event for the automation's listener; `fake().compile_waiting().await`; `fail_next_commit`; `release_compiles()`; once `recording_part` shows the report's `finish_turn(false)`: no `invoke`, nothing bound. `tick()`: the kept `CompileDone` runs first and commits, the event is invoked (one `InvocationRequest`), and FakeBackend saw exactly one `Compile` call: the retry reused the report, it did not compile again. A further `tick()` starts nothing new);
  - `publish_replies_before_delivery` (moved from Task 3, round 6: a topic with one eligible listener whose module has no FakeBackend script, so its invocation is never admitted or ended until the test calls `fake.end`; the listener is held at admission. `publish`, wrapped in a 2 s timeout (round 7: a publish that waits for the listener fails the test instead of hanging it), returns `Ok` with the event ID while the listener is still blocked: no `fake.end` has been called. Then the test polls `fake().requests()` (2 s timeout) until it holds one request whose envelope `id` is the returned event ID, which the test has not ended (FakeBackend ends an unscripted invocation only through `fake.end`), and ends it with `fake.end(id, Outcome(Ok))`. The test asserts only that the reply did not wait for the listener, not when the spawn ran relative to the reply);
  - `publish_rolled_back_leaves_no_queue_entry` (moved from Task 3: `hold_ticks().await`, `fail_next_commit`, then a publish that would enqueue for one listener → error `overloaded`, no queued event, no `Effect::Spawn`, `fits` reports the same free bytes as before; the next publish is queued and invoked normally).
- [ ] **Steps 2–5**, commit `07b: queues and scheduling`.

### Task 5: invocations: admission, host calls, outcomes, breaker, load failures

**Files:** `router/invoke.rs`, `router/mod.rs` (the `Admit` and `HostCall` arms, and classification in Task 4's `Ended` arm), `testing.rs` (at `ext(07b)`: `TestNode::enqueue_action_work(w: ActionWork)`, which runs `Dispatch::enqueue_action` (with `?`) in a `testing` command, and `TestNode::admit_at(invocation_id, ready_at: Instant) -> Result<InvocationTicket, AdmitRefusal>`, which sends `Command::Admit` as `RouterHostCalls` does, so a test can model a `ready_at` sampled before the actor's turn, and `TestNode::send_ended(invocation_id, end: InvocationEnd)`, which sends `Command::Ended` as a spawned task does, to model a duplicate report), tests `tests/invoke.rs` and `tests/authz_matrix.rs`.

**Admission** (`Command::Admit { invocation_id, ready_at }`, 00 "Worker authority"): the record must be `Started`, else `Ineligible("unknown invocation")`. Then by mode:
- **Dispatch:** `now_ms < expires_at_ms` (else `AdmitRefusal::Expired(Cutoff::EventExpiry)`); eligibility through `ctx.authorize(Op::Deliver)` (grant, active states, pause, version; a denial → `Ineligible(denial.real.code)`), the listener not suspended or held, and the record's `act_authority` still true (else `Ineligible(reason)`).
- **Action:** `now_ms < expires_at_ms` (the action record's expiry, else `Expired(Cutoff::EventExpiry)`); `ctx.authorize(&rec.grantee, Op::ActionDelivery)` (pause, notifier active, `notify` grant; a denial → `Ineligible(denial.real.code)`); `rec.version` equal to the grantee's active code hash (else `Ineligible("code-changed")`); `act_authority`; then the Router calls `on_action_admit(ctx, execution_id, version)` on the parts in order (Dispatch, Pairings, Wakes, Actions; only 07c answers, persisting the execution as `Running` in this turn). Each returns `TurnResult<Result<(), AdmitRefusal>>` (00): the first `Ok(Err(r))` is the refusal and the turn commits; a `Refusal` from any part aborts the turn (nothing of it remains, the record stays `Started`). Whenever the admit turn rolls back (a hook `Refusal`, a failed trace write, poison from a failed denial node, a failed `BEGIN IMMEDIATE` or commit), the `Admit` arm answers `AdmitRefusal::Unavailable` (round 5), never `Ineligible`: the record and grant may still be valid, so the end is not a stale eligibility. The invocation ends `NotAdmitted(Unavailable)` and `Ended` reports it like any other refusal. `Admit` is not kept: the pool is its waiting caller.
- **Both (00 "Worker authority", round 3 #5):** `authority_until = min(ready_at + timeout, ctx.now + (expires_at_ms − ctx.now_ms))`, with `cutoff = EventExpiry` when the expiry term is strictly earlier, else `ListenerDeadline`. The listener deadline counts from readiness; the remaining wall time is converted at this turn's monotonic `ctx.now`, so the time the admission waited for the actor is not subtracted twice. Record `Admitted { authority_until, cutoff }` with the mode from the record (never from the pool) and return `InvocationTicket { invocation_id, grantee, version, mode, authority_until, cutoff }`.
- The turn commits whether it admits or refuses (a denial's trace node is kept); the reply is the ticket or the `AdmitRefusal`. A refusal ends as `InvocationEnd::NotAdmitted`, classified `EndClass::NotAdmitted`: the event (or action run) dropped with a trace-log drop, never a breaker failure, and no `Invoke` is sent. The pool also refuses to send `Invoke` once the ticket's `authority_until` has passed and reports `NotAdmitted(Expired(ticket.cutoff))` (00 "Pool report per cause"). Per 00's table (round 4 #4, round 5) the code is `"expired"` for `Expired(EventExpiry)` (the event or record expired), `"not-started"` for `Expired(ListenerDeadline)` (the record still has time), `"not-admitted"` for `Ineligible(_)` and `"storage-unavailable"` for `Unavailable` (07c: `failed-action`, not stale).

**Host calls** (`Command::HostCall { ticket, call }`):
- The record must exist and be `Admitted`; `ticket.grantee`, `version`, `mode` and `cutoff` must equal the record's; `now < authority_until` in this turn. Otherwise `NotPermitted` ("the bus does not trust the worker", §9.2), with nothing changed (`Discard`).
- `KvGet`/`KvList` → Task 6.
- `Act`: `!record.mode.may_act()` → `NotPermitted`; paused → `BusPaused` (§5.4: running invocations' `act` calls are refused); `!act_authority` (superseded automation version, §9.6) → `NotGranted`. Then:
  - `Wake` → `wakes.accept(ctx, WakeRequest { waker, participant, entry, entry_version: None, payload, key, origin: record.parent (Node: the delivered event or action node), listener: Some(ChainEntry) })`, where `key` is `KeySpec::Explicit(k)` when the call names one, else `KeySpec::Default { cause_id: the event ID (or the action execution ID), listener_id, ordinal }`. The ordinal increments on every wake call, accepted or not, so a rerun in the same order gets the same keys. On success with `!accepted.repeated` (a **new** wake; an idempotent repeat records no new intent, 00 round 3 #8) the Router calls `on_wake_started(ctx, &WakeStarted { invocation_id, execution: record.action_execution.as_deref().map(|e| (e, ordinal)), req: &req, acc: &accepted })` on the parts in order, before replying `ActReply::Id(wake_id)` (07c records the intent with `acc.delivered_now`); a repeat replies `ActReply::Id(original wake ID)` without calling it. A `Refusal` from `on_wake_started` aborts the turn like a callee's `Discard` (below);
  - `Publish` → `publish_internal` with `record.parent`;
  - `Notify` → `notify_hosted` (stub `not-permitted`; replaced by 07c Task 2);
  - `KvSet`/`KvDelete`/`KvCompareAndSet` → Task 6.
- Every `Act` result updates `last_act` in the stage: `Accepted` on success, `Refused(code)` on refusal. Only the **last** act decides refused-downstream. Act refusals are `Keep`, so `last_act`, the wake ordinal and the callee's bookkeeping survive. A callee's `Discard` (a storage failure) rolls back the whole turn, `last_act` and the ordinal included; the worker gets the callee's error.

**Outcomes** (`Command::Ended { invocation_id, report }`), freeing the slot and calling `schedule`. **Idempotent by invocation ID (round 4 #2):** the arm first looks up the invocation record; with none (a repeat after a committed `Ended`) it changes nothing and calls no hook. Everything below reads the record, so a re-run after a rollback (07a's actor retries it on the next tick) classifies and writes exactly as the first run would have; the turn that commits removes the record. `classify` implements **00's `EndClass` table** ("Wakes", the one mapping) row for row: class, breaker effect, outcome row and code. 07b adds only what the table leaves to it:
- `RefusedDownstream` needs `Outcome(Error | Trap)` with `last_act == Refused(c)` and `c` ∈ {`RateLimited`, `Overloaded`, `ParticipantDisabled`, `NotRunning`, `BusPaused`, `HopLimit`, `NotGranted`} (§8.6); the first per automation per day queues `Effect::OwnerNotice`.
- `Killed` carries the pool's per-invocation `KillReason` (06). `OwnDeadline` is judged by this record's `cutoff`, like `Outcome(Timeout)`: `ListenerDeadline` → `Timeout`, `EventExpiry` → `Expired`. `MemoryCeiling` is `Crashed` whatever the cutoff. `Collateral` (killed for another invocation's deadline, or retired) is `Collateral`. A record that was never `Admitted` has no cutoff and is judged as `ListenerDeadline`.
- `WorkerCrashed` and `Killed(MemoryCeiling)` are reported for each invocation that was running, and each counts.
- An end without an outcome row writes its result to the trace log: `Expired` and `Collateral` update the invocation's `delivery` node with `set_outcome(delivery_id, "expired" | "interrupted")`; `NotAdmitted` records a `drop` node with its code (`expired`, `not-started`, `not-admitted` or `storage-unavailable`); `StartFailed` and `LoadFailed` record a node with their code. `StartFailed` also queues exactly one `OwnerNotice`, for dispatch and action invocations alike; 07c adds none (00's table, round 4 #4).
- The breaker counts exactly the rows marked "counts": `Error`, `Trap`, `Timeout`, `Crashed`. `Ok` resets the streak and trip count (a probe resumes the listener). Every other class leaves the streak unchanged.

- **Load failures (§9.2):** every load failure goes through `Router::fail_load` in the turn that finds it: an `Ended` with `LoadFailed(e)` (`LoadFailure::Load(e)`, `version = rec.version`), on the first load of a version or any later one, and Task 4's `CompileDone` with a compile error (`LoadFailure::Compile(e)`, any variant) or the code cap's `CodeTooLarge` (`LoadFailure::Load(..)`), with `version = id.version` (no invocation started). **Version check (round 6):** if `version` is not the grantee's active content hash in this turn (a v1 report after v2 activated, including a v1 `Ended` re-run after a rollback), `fail_load` returns `Ok(false)` and changes nothing: no suspension, no dropped events, no notice, and the v2 listener's queued `ActionWork` stays queued. The `Ended` arm still classifies its own invocation as `LoadFailed`, records its `load-failed` node and, for an action invocation, calls `on_action_ended` for its own execution, whatever `fail_load` returned. Otherwise, in that one turn it suspends the listener with `set_listener_load_error(Some(&reason.to_string()))` (`ListenerStatus` state `load-failed`, §8.5), drops its queued events (recorded as drops), queues `OwnerNotice`, and **finishes every queued `ActionWork` of that listener** (round 5): each leaves the stage and gets a trace node with code `load-failed`, and the Router calls `on_action_ended(ctx, execution_id, &EndClass::LoadFailed, Some("load-failed"))` on the parts in order for it, with `?`, so no persisted action stays `Pending` (07c ends it `failed-action`). An invocation already started reports through its own `Ended`. No "loaded once" marker is consulted.
- For an action invocation (`action_execution` set), the Router calls `on_action_ended(ctx, execution_id, &class, code)` on the parts in order after classification, for **every** class, with `code` = `classify`'s code from 00's table (`None` only for `Ok`); 07c uses the table's inbox column and closes the execution when its wakes are final too. A `Refusal` from the hook rolls back the whole `Ended` turn (00). This holds for every end, `NotAdmitted` included: whether the admit turn refused, rolled back (`Unavailable`), or `admit` succeeded and the supervisor then ended the invocation `NotAdmitted(Expired(cutoff))` because `authority_until` had passed before `Invoke` could be sent (00 "bkbus-worker-proto"). In the second case 07c already persisted `Running` in `on_action_admit`, and this call is how it finishes that execution.
- `add_outcome` writes the outcome row (kind, error code, `delivery_id`, never the error text, §12.4) to the recent list capped at 50 and updates the separately kept counters (total, the per-minute buckets `outcome_minutes` for `last24h`, `since_approval`, `refused_downstream`). `Dispatch::on_tick` calls 04's `prune_outcome_minutes(now_ms − 24 h)` once a minute. Logs in `InvocationReport.logs` are dropped (retention is off in the slice) and their count added to status.

**Breaker** (§8.6, persisted per (grantee, listener) with `put_breaker`; `breaker` and, at start, `breakers` read it back; the in-memory mirror is staged): 5 consecutive failures trip it; cool-down 1 min, doubling per further consecutive trip, capped at 1 h. While cooling down the listener gets no slot. After the cool-down exactly one invocation is let through (the probe): if it fails, the breaker trips again at once with the doubled cool-down; if it succeeds, the streak and the trip count reset and the listener resumes; if it ends without counting (`Expired`, `RefusedDownstream`, `NotAdmitted`, `StartFailed`, `Collateral`), the next waiting invocation becomes the probe. On the 3rd consecutive trip: `OwnerNotice` and `owner_hold`, and no probe runs until `dev_resume(Resume::Listener)` (`on_resume_listener`, which resets streak and trips). Remaining cool-down is persisted and restored at start.

`on_automation_activated(id, old, new)`: every record of `owner/<id>` with `version == old` gets `act_authority = false` in the activation transaction (staged). (07a resets `since_approval` with `reset_outcomes_since_approval`.)

- [ ] **Step 1: tests:**
  - `admit_rechecks_expiry` (the event expires between start and admission: the reply is `Expired(Cutoff::EventExpiry)`, the end `NotAdmitted(Expired(EventExpiry))`, a trace-log `drop` node with code `expired`, no outcome row, breaker streak 0. Pre-send listener deadline (round 4 #11): `hold_ticks().await`; an event with 15 min left and no FakeBackend script, so the invocation waits; `admit_at(id, now)` → a ticket with `cutoff == ListenerDeadline`; before any end, no `drop` node exists and the listener's slot is still held; then `fake.end(id, NotAdmitted(Expired(ListenerDeadline)))`, as the pool reports a ticket that passed its listener deadline before `Invoke`: a `drop` node with code `not-started`, no outcome row, streak 0);
  - `failed_admit_turn_answers_unavailable` (round 5: `hold_ticks().await`; an event with 15 min left, a valid unchanged grant, no FakeBackend script; `fail_next_commit`; `admit_at(id, now)` → `Err(AdmitRefusal::Unavailable)`, not `Ineligible`; no `drop` node exists yet, and the record is still `Started`. Then `fake.end(id, NotAdmitted(Unavailable))`: a `drop` node with code `storage-unavailable`, no outcome row, streak 0. The same with `fail_next_begin` instead of `fail_next_commit` → `Unavailable`);
  - `admit_rechecks_grant` (grant revoked between start and admission → `Ineligible`);
  - `authority_until_capped_by_event_expiry` (admitted with no actor delay: ticket `authority_until == ready_at + remaining expiry`, `cutoff == EventExpiry`);
  - `delayed_admit_keeps_real_expiry_budget` (round 3 #5: `hold_ticks().await`; an event with 100 ms left at `t0`, listener timeout 1 000 ms, FakeBackend without a script so the invocation waits; `clock().advance(60 ms)`, then `admit_at(id, ready_at: t0)` → admitted, not `Expired`: `authority_until == t0 + 100 ms` (the actor turn's `now` + the 40 ms of wall time left), still after the turn's `now`, `cutoff == EventExpiry`; the old `ready_at + (expires_at_ms − now_ms)` would give `t0 + 40 ms`, already past);
  - `authority_until_at_listener_deadline` (the event has more time left than the timeout: `authority_until == ready_at + timeout`, `cutoff == ListenerDeadline`);
  - `timeout_cut_by_event_expiry_not_counted` (an event with 300 ms left, timeout 1 000 ms; `Admit`, `End(Timeout)` → `EndClass::Expired`, streak unchanged, no outcome row, the `delivery` node says `expired`; five in a row → no trip; the same with `End(Killed(OwnDeadline))`);
  - `timeout_at_listener_deadline_counted` (an event with 15 min left; `Admit`, `End(Timeout)` → `EndClass::Timeout`, streak 1, outcome row `timeout`; the same with `End(Killed(OwnDeadline))` → streak 2);
  - `kill_reasons_classified_per_invocation` (round 3 #6: an automation with an action handler, ceiling 2, two invocations on one worker. One with `cutoff == ListenerDeadline` ends `Killed(OwnDeadline)` → `Timeout`, streak 1; the other ends `Killed(Collateral)` → `Collateral`: streak unchanged, no outcome row, its `delivery` node's outcome is `interrupted`. Then an event with 300 ms left (`cutoff == EventExpiry`) ends `Killed(MemoryCeiling)` → `Crashed`, not `Expired`: streak 2, outcome row `error`. The action invocation is started with `TestNode::enqueue_action_work`);
  - `compute_mode_record_refuses_act` (a `testing` command inserts an admitted record with mode `Collect`; `FakeStep::CallWithTicket` with a matching ticket and an `Act(Publish)` to the automation's own topic → `NotPermitted`; no `event` node);
  - `ticket_disagreeing_with_record_refused` (ticket mode `Dispatch` on a `Collect` record, or another grantee, version or cutoff → `NotPermitted`);
  - `host_call_after_authority_refused` (script: `Admit`, `AdvanceClock(timeout + 1 ms)`, `Call(Act(Publish))` to the automation's own topic: the pool forwarded the call, the actor's turn sees `now ≥ authority_until` → `NotPermitted`, no `event` node, no trace node);
  - `act_in_unknown_invocation_refused`;
  - `act_refused_while_paused`;
  - `default_wake_keys_use_event_listener_ordinal` (StubWakes records `KeySpec::Default` with ordinals 0, 1, 2 and the event ID as `cause_id`; the second call scripted to fail still consumed ordinal 1);
  - `hosted_wake_origin_is_delivered_event` (StubWakes request: `origin == TraceParent::Node { node_id: event ID, .. }`, `listener == Some(owner/lupe-mail, lupe-mail)`);
  - `wake_started_carries_execution_and_ordinal` (`recording_part`: a dispatch invocation's two accepted wakes → `WakeStarted { execution: None, .. }` twice; an action invocation started with `TestNode::enqueue_action_work` (stub until 07c's activation) → `execution == Some((execution_id, 0))`, then `Some((execution_id, 1))`; a refused wake → no `on_wake_started`; an action invocation's wake that StubWakes accepts with `repeated: true` → reply `ActReply::Id` of the original wake, no `on_wake_started`, and the ordinal still advances);
  - `wake_started_failure_rolls_back_act` (round 3 #1: `recording_part().fail_after_write("on_wake_started")`; an action invocation's `Call(Act(Wake))` that StubWakes accepts → the worker gets `overloaded`; the turn rolled back: the record's `last_act` and wake ordinal are as before, and the next wake call is recorded by StubWakes with the same ordinal);
  - `refusal_then_success_then_error_counts` (#18: a wake refused `RateLimited`, then a wake StubWakes accepts, then `End(Error)` → breaker streak 1, refused-downstream 0);
  - `refused_then_error_is_refused_downstream` (StubWakes scripted `ParticipantDisabled`; 10 such invocations → streak 0, counter 10, one `OwnerNotice` that day);
  - `refused_then_timeout_counts` (`Timeout` at `ListenerDeadline` after a refused wake → streak 1);
  - `act_refusal_bookkeeping_kept` (a hosted publish refused with masked `not-granted`: after the turn the `denial` node exists and the record's `last_act == Refused(NotGranted)`);
  - `host_call_rolled_back_leaves_record` (`hold_ticks().await`, `fail_next_commit`, then `Call(Act(Wake))` → `overloaded`; the record's `last_act` is as before and the next wake call is recorded by StubWakes with ordinal 0 again);
  - `breaker_trips_after_5` (5 failures → no slot for queued work; `breaker` row has trips 1 and a 1 min cool-down);
  - `breaker_probe_after_cooldown` (after the first trip, 3 events queued: `advance(59 s)` + tick → no invoke; `advance(1 s)` + tick → exactly one invoke, and none more while it runs. Probe `End(Error)` → trip 2, cool-down 2 min: no invoke at 1 min 59 s, one probe at 2 min. That probe `End(Ok)` → streak and trips 0, the remaining events are invoked one after another);
  - `breaker_third_trip_holds_and_notifies` (every event published with `expiresInMs: 86_400_000`, so the queued ones outlive the hold; trip 1 by 5 failures, then failing probes after 1 min and after 2 min → trip 3: one `OwnerNotice`, `owner_hold`; `advance(1 h)` + tick → no probe although events are still queued and unexpired; a fresh event published then is queued, not invoked; `dev_resume(Resume::Listener)` → the oldest queued event is invoked);
  - `breaker_state_survives_restart` (trip, `advance(30 s)`, `restart`: still no slot; at 1 min exactly one probe);
  - `crash_counts_for_each_running_invocation` (an automation with an action handler, ceiling 2: two invocations running end with `WorkerCrashed` → streak 2; the action invocation is started with `TestNode::enqueue_action_work` until 07c);
  - `load_failure_suspends_listener` (first invocation of a version ends `LoadFailed` → listener `load-failed` with the reason, queue dropped, `OwnerNotice`, streak 0. Round 5: an automation with an action handler, ceiling 2; a dispatch invocation and action invocation A hold both slots and action item B (`enqueue_action_work`) waits; the dispatch invocation ends `LoadFailed`: in that turn `recording_part` saw exactly one `on_action_ended(B's execution, &EndClass::LoadFailed, Some("load-failed"))`, B is gone from the queue and never invoked; A is untouched until its own `End`, which reports it once);
  - `later_load_failure_suspends` (an invocation of the version is admitted and ends `Ok`; the next ends `LoadFailed` → listener `load-failed`, queue dropped, streak unchanged; after `restart` the listener is still `load-failed` and gets no slot);
  - `start_failed_not_counted` (`End(StartFailed(_))` → streak unchanged, no outcome row, a node with code `start-failed`, exactly one `OwnerNotice`);
  - `grantee_code_over_cap_is_load_failure` (§9.2, 00 `MAX_GRANTEE_CODE_BYTES`: after activation, `fake.on_compile` returns a module whose `code` is `MAX_GRANTEE_CODE_BYTES + 1` bytes, then `restart`; the next event → `compile`, no `invoke`, and the `CompileDone` turn leaves the listener `load-failed` with the reason `LoadError::CodeTooLarge(total).to_string()` (`LoadFailure` is crate-private; its `Display` is the inner error's, round 7), queue dropped, `OwnerNotice`, streak 0. The same with exactly `MAX_GRANTEE_CODE_BYTES` bytes → invoked);
  - `cold_start_code_cap_fails_pending_action` (round 5: an automation with an action handler is activated; `fake.on_compile` then returns `MAX_GRANTEE_CODE_BYTES + 1` bytes; `restart`; `hold_ticks().await`; `enqueue_action_work(w)`: the scheduler queues one compile job and no invocation; once the `CompileDone` turn has committed (the test polls `snapshot()` for the listener's `load-failed` state, 2 s timeout): FakeBackend holds no `InvocationRequest`, `recording_part` saw exactly one `on_action_ended(w.execution_id, &EndClass::LoadFailed, Some("load-failed"))`, the listener is `load-failed` with the `CodeTooLarge` reason, one `OwnerNotice`, streak 0, and nothing of `w` is left queued. 07c re-runs it with an action persisted by its activation and checks the execution leaves `Pending`);
  - `compile_report_for_inactive_version_changes_nothing` (round 5, round 6: v1 active; `restart`; `hold_ticks().await`; `on_compile` returns a compile error for v1's module hash and succeeds for any other; v2 is proposed, so its preflight module is in FakeBackend's cache; `fake().hold_compiles()`; an event for the listener queues v1's compile job; `fake().compile_waiting().await`; v2 is activated through `dev_decide` (a cache hit, so no compile waits); `release_compiles()`, then `compile_reports_handled(1).await`, so v1's report has committed before anything is asserted (releasing the fake does not show the actor has handled the reply). Then: no binding for v1, no suspension and no `OwnerNotice`; the listener is not `load-failed`, and the queued event is invoked with v2's module);
  - `failed_compile_report_replay_is_noop` (round 6: after activation, `on_compile` returns `Err(CompileError::Load(LoadError::JsSyntax(..)))`; `restart`; `hold_ticks().await`; `fake().hold_compiles()`; one event for the listener and one `enqueue_action_work` item `w` (both committed, `w` returns `Enqueued::Queued`) queue the compile job; `fake().compile_waiting().await`; `release_compiles()`; `compile_reports_handled(1).await` (round 7: held, so the report cannot suspend the listener before `w` is queued): the listener is `load-failed`, one `OwnerNotice`, one `on_action_ended(w.execution_id, &EndClass::LoadFailed, Some("load-failed"))`. `replay_compile_done().await`, then `compile_reports_handled(2).await` (the replay's turn committed): still one `OwnerNotice`, no further `on_action_ended`, no `drop` node added, FakeBackend saw one `Compile` call, and the listener's reason is unchanged. Without the attempt check the replay would run `fail_load` a second time);
  - `stale_version_load_failure_suspends_nothing` (round 6: an automation with an action handler, v1 active; `hold_ticks().await`; action invocation A of v1 (`enqueue_action_work`; no FakeBackend script and not admitted, so it waits before admission, where the real pool reports a load failure, 06 step 3); v2 is activated through `dev_decide` with the same listener ID; then `fake.end(A, LoadFailed(LoadError::Engine(..)))`: the `Ended` turn commits; the listener is not `load-failed` (snapshot and `listeners` row), no `OwnerNotice`, no queued work dropped, and `recording_part` saw exactly one `on_action_ended(A's execution, &EndClass::LoadFailed, Some("load-failed"))` with A's `load-failed` trace node. A later event for the listener is invoked with v2's module. Retry variant, on a fresh `TestNode`: A ends `LoadFailed` while v1 is still active, under `recording_part().fail_after_write("on_action_ended")`, so the `Ended` turn rolls back (the listener is not `load-failed`, no `OwnerNotice`); v2 is then activated through `dev_decide`; `tick()` re-runs the kept `Ended` and commits it with the same result: no suspension, no `OwnerNotice`, and the retry's `on_action_ended(A's execution, &EndClass::LoadFailed, Some("load-failed"))` followed by `finish_turn(true)`);
  - `non_load_compile_error_is_load_failure` (round 6: after activation, `on_compile` returns `Err(CompileError::CpuBackstop)`; `restart`; `hold_ticks().await`; an event for the listener → one `Compile`, no `invoke`; `compile_reports_handled(1).await`: the listener is `load-failed` with the reason `CompileError::CpuBackstop.to_string()` (the stored reason is the inner error's `Display`; the integration test cannot name the crate-private `LoadFailure`, round 7), queue dropped, one `OwnerNotice`, streak 0. That `LoadFailure`'s `Display` equals the inner error's for both variants, and that `CodeTooLarge` is wrapped as `Load`, is a unit test inside `router/invoke.rs`: `load_failure_display_is_inner`);
  - `hop_limit_from_invocation_parent` (moved from Task 3: a hosted publish whose event parent has hops 16 → `HopLimit` in the reply; the owner notice was committed: one `OwnerNotice` row after the turn);
  - `hosted_publish_invalid_json_text_refused` (moved from Task 3: `payload: "{\"a\":1,\"a\":2}"` → `invalid-payload` before any rate bucket is taken);
  - `action_admission_checks_record_grant_and_code` (an `enqueue_action_work` item: the notifier's `notify` grant revoked before admission → `Ineligible`; a new code version activated before admission → `Ineligible("code-changed")`; otherwise `recording_part` sees `on_action_admit(execution_id, version)` before the ticket is returned, with mode `Action`);
  - `action_admit_hook_refusal_commits_failure_aborts` (round 3 #1, round 4 #11; `hold_ticks().await`; an `enqueue_action_work` item with no FakeBackend script, so the fake waits and sends no `End` until the test calls `fake.end`; the test admits with `admit_at`. With `recording_part().refuse_admit(Ineligible("x"))`: the reply is `Ineligible("x")`, and before any `End` the `recording` window holds the one entry `refuse_admit` wrote in the admit turn, so that turn committed. Then `fake.end(id, NotAdmitted(Ineligible("x")))` → `on_action_ended(execution_id, &EndClass::NotAdmitted, Some("not-admitted"))` once. With `recording_part().fail_after_write("on_action_admit")` instead: the reply is `AdmitRefusal::Unavailable` (round 5), the `recording` window is empty and `recording_part` saw `finish_turn(false)`, so the admit turn rolled back and the record stayed `Started`; `fake.end(id, NotAdmitted(Unavailable))` → `on_action_ended(execution_id, &EndClass::NotAdmitted, Some("storage-unavailable"))` once);
  - `pending_action_expires_before_worker_ready` (an `enqueue_action_work` item with a record expiring in 1 s; script `AdvanceClock(2 s)`, `Admit` → the router refuses `Expired(Cutoff::EventExpiry)` and the end is `NotAdmitted(Expired(EventExpiry))`: no `Invoke` sent, no host call answered, `on_action_admit` not called, `on_action_ended(execution_id, &EndClass::NotAdmitted, Some("expired"))` called once);
  - `action_expired_after_admit_reports_not_admitted` (round 4 #4, #11; as the supervisor ends an invocation whose ticket passed `authority_until` before sending. `hold_ticks().await`; an `enqueue_action_work` item whose record has 15 min left, no FakeBackend script, so the invocation waits; `admit_at(id, now)` → a ticket with `cutoff == ListenerDeadline`; before any end, `recording_part` saw `on_action_admit(execution_id, version)` and no `on_action_ended` (the intermediate state: admitted, 07c would show `Running`); then `fake.end(id, NotAdmitted(Expired(ListenerDeadline)))` → exactly one `on_action_ended(execution_id, &EndClass::NotAdmitted, Some("not-started"))`. A record with 300 ms left: `admit_at` → `cutoff == EventExpiry`, the same intermediate check, then `fake.end(id, NotAdmitted(Expired(EventExpiry)))` → one `on_action_ended(.., Some("expired"))`. Both: no outcome row, breaker streak unchanged);
  - `action_end_reports_class_and_code` (round 3 #7, one action invocation per row of 00's `EndClass` table, each on a fresh `TestNode` so no breaker trip or load failure affects the next, started with `enqueue_action_work`: a wake refused `NotGranted`, then `End(Error)` → `(RefusedDownstream, Some("not-granted"))`; `Ok` → `(Ok, None)`; `Error` → `(Error, "error")`; `Trap` → `(Trap, "trap")`; `Timeout` at `ListenerDeadline` → `(Timeout, "timeout")`; `Killed(OwnDeadline)` at `EventExpiry` → `(Expired, "expired")`; `WorkerCrashed` and `Killed(MemoryCeiling)` → `(Crashed, "crashed")`; `Killed(Collateral)` → `(Collateral, "interrupted")`; `NotAdmitted(Expired(EventExpiry))` → `(NotAdmitted, "expired")`; `NotAdmitted(Expired(ListenerDeadline))` → `(NotAdmitted, "not-started")`; `NotAdmitted(Ineligible(_))` → `(NotAdmitted, "not-admitted")`; `NotAdmitted(Unavailable)` → `(NotAdmitted, "storage-unavailable")`; `StartFailed` → `(StartFailed, "start-failed")` and exactly one `OwnerNotice`; `LoadFailed` → `(LoadFailed, "load-failed")`; `recording_part` sees exactly one `on_action_ended` per invocation with that class and code);
  - `failed_ended_turn_is_retried_once` (round 4 #2: `hold_ticks().await`; an automation with an action handler, ceiling 2; one dispatch invocation and action invocation A (`enqueue_action_work`, admitted with `admit_at`) hold both slots, and a second `enqueue_action_work` item B waits (FakeBackend has 2 requests). `recording_part().fail_after_write("on_action_ended")`; `fake.end(A, Outcome(Error(..)))`: the `Ended` turn rolls back: the `recording` window is empty, `finish_turn(false)`, no outcome row, streak 0, still 2 requests. `tick()`: the actor re-runs A's `Ended` and commits it: exactly one outcome row (`error`), streak 1, `recording_part` saw `on_action_ended(A's execution, &EndClass::Error, Some("error"))` a second time, followed by `finish_turn(true)`, and B is invoked (3 requests). Then `send_ended(A, Outcome(Error(..)))`: a no-op: still one outcome row, streak 1, no further `on_action_ended`, no new request);
  - `activation_ends_old_act_authority` (v1 invocation admitted; v2 activated through `dev_decide`; its next `act` → `NotGranted`);
  - `counters_survive_recent_list_cap` (60 outcomes: recent 50, total 60, `last24h` 60; after `advance(25 h)` `last24h` 0 and `since_approval` 60; after a new activation `since_approval` 0);
  - `logs_dropped_and_counted`; `outcome_keeps_no_error_text`.
- [ ] **Step 1b: authorization matrix through real replies (#2, round 2 #9)**, in `tests/authz_matrix.rs`, using Task 3's `Session::publish` and this task's host calls:
  - `foreign_target_error_matrix`: targets {missing topic, publisher disabled, `triggerableBy: publisher-only`, wrong `schemaVersion`} × caller grants {absent, suspended, current}. For each cell, the JSON-RPC-level `BusError` from `Session::publish` (a seeded participant session) and the `BusErrorWire` from a hosted `act.publish` (an automation scripted with `FakeStep::Call`, reply read with `fake.replies`) are asserted exactly:
    - absent → masked `not-granted` in all four rows;
    - suspended → `UnknownTopic`, `ParticipantDisabled`, `PolicyForbids`, and `NotGranted` for the wrong version (step 7 fails first);
    - current → `UnknownTopic`, `ParticipantDisabled`, `PolicyForbids`, `SchemaVersionConflict`.
    The missing-topic row uses a topic the publisher removed (its grants are suspended) for "suspended", and a grant written with `seed_grant` for a topic name with no active version for "current".
  - `wake_error_matrix`: the same for `Op::Wake` (missing entry, owner disabled, `wakeableBy: self`, other `entryVersion`) through `ctx.authorize` in a `testing` command, asserting the returned `Denial`'s `public` (and `real`), since the wake call path is 09's (09 re-runs it through `Session::wake` and `act.wake`): absent → masked; suspended → `UnknownEntry`, `ParticipantDisabled`, `PolicyForbids`, `NotGranted`; current → the same with `SchemaVersionConflict` for the version row.
  - `wake_refused_after_entry_contract_suspension` (07a's `entry_new_version_suspends_wake_grants` state with a v2 that keeps the schema hash, then `Op::Wake` → `NotGranted`, public as is: the caller holds a suspended grant).
  - `wake_incompatible_request_version_conflict` (§10.1: v2 changes the schema hash; the waker holds a suspended grant and its current request lists only v1 → `SchemaVersionConflict`, public as is; after the waker re-registers with a request naming v2, the same call → `NotGranted` at step 7).
  - `denials_leave_trace_nodes` (every refused cell above left one `denial` node with its real code after the turn).
- [ ] **Steps 2–5**, commit `07b: invocations, admission, breaker, authorization matrix`.

### Task 6: KV

**Files:** `router/kv.rs`, `router/mod.rs` (the `Kv` arm), test `tests/kv.rs`.

**Interfaces (produces):** the `Session::kv(KvOp)` handler and the host-call paths, both returning `TurnResult`. Namespaces are the participant ID or `owner/<id>`; nobody reads another's (§11.1 implicit right, so no grant step).

Rules:
- Decode: host-call values are JSON text, parsed strictly (`InvalidPayload`); API values are profile-checked by 08.
- Step 0: `limits.kv_ops_per_grantee_s` per grantee (`RateLimited`, `Keep` for its audit count); keys 0–`limits.kv_key_bytes` bytes (§9.4 sets no minimum: `""` is a key; `InvalidPayload` above the limit).
- Steps 1–2 over the API: refused while paused (`BusPaused`) or the participant is inactive (`ParticipantDisabled`). Hosted reads follow the invocation's admission; hosted writes are `act` calls (Task 5 checks).
- Values canonicalized before storing through 04's `kv_*` methods; quota `limits.kv_quota` (`KvQuotaExceeded`).
- `list`: `limit` default `limits.kv_list_default`, capped at `limits.kv_list_max` (100 and 1 000 by default; test `kv_list_cap_is_configured`: with `kv_list_max = 200`, `limit: 500` returns at most 200 keys and a cursor); the cursor is opaque and **issued**: `base64url(tag ‖ last key)`, `tag` = the first 8 bytes of HMAC-SHA-256(cursor key, len(grantee) ‖ grantee ‖ len(prefix) ‖ prefix ‖ len(last key) ‖ last key), each `len` a 4-byte big-endian byte count (keys and prefixes may contain NUL, so no separator byte is unambiguous), the cursor key derived from the node's trace key with the label `kv-cursor`; a cursor that does not decode, is shorter than the tag, or whose tag does not verify for this grantee and prefix is unknown → `BusError { code: InvalidPayload, data: {"invalidParams": true} }` (08 maps it to JSON-RPC invalid params), before any store query (B.2: an unknown cursor is invalid params). A verified cursor seeks strictly after its last key, whether or not that key still exists. Tests: `list_cursor_never_issued_refused` (`base64url("missing")`, `""`, a cursor issued for another prefix, and one issued for prefix `"a\u0000b"` with last key `"c"` presented with prefix `"a"` → invalid params, no store read), `list_cursor_survives_deleted_key` (the last key of page 1 deleted, page 2 still continues after it), `empty_key_round_trips` (`set("")`, `get("")`, and `list` returns `""` first).
- CAS: `expected {found:false}` creates only if absent; a present value is compared by canonical form.
- **Value depth (amendment 0005, 00 "KV value depth"):** this handler is the one place that enforces it, for API and host-call writes alike. `kv.set` and the CAS `value` with `bkbus_json::depth(v) > MAX_KV_DEPTH` (64) → `InvalidPayload` (`Discard`: nothing written). In a CAS that passes every other check (profile, key rules, quota, `value` within 64), an `expected.value` deeper than 64 is not an error: the result is `{ ok: false }` over the API and `false` through the listener interface, and nothing is written.

- [ ] **Step 1: tests:** `kv_quota_1mib`, `key_257_bytes_refused`, `cas_compares_canonically` (stored `{"b":1,"a":2}`, expected `{"a":2,"b":1}` → true), `list_pagination_cursor_opaque`, `kv_list_default_is_configured` (`kv_list_default = 5`, no `limit` → 5 keys and a cursor), `publish_buckets_are_configured` (`publish_per_participant_s = 2` and `publish_per_topic_s = 1`: the bucket holds 10× each; the next publish past each is `RateLimited`), `kv_rate_limit_50_per_s`, `automation_and_participant_namespaces_isolated`, `kv_refused_when_paused`, `hosted_kv_set_invalid_json_refused`, `kv_value_depth_64_written_65_refused` (API and host call: a value of depth 64 is written and `kv.get` returns it unchanged at depth 64; depth 65 → `invalid-payload`, nothing stored), `cas_value_depth_65_refused`, `cas_expected_deeper_than_64_is_false` (API `{ ok: false }`, host call `false`, stored value unchanged).
- [ ] **Steps 2–5**, commit `07b: KV`.

---

## Section acceptance

```bash
cargo test -p bkbus-core --features testing,dev-approval      # 07a's tests and 07b's: actor, requests, consent, register, approval, lifecycle, automation, trace, authz, publish, dispatch, invoke, authz_matrix, kv
cargo test -p bkbus-proto                                      # TokenState round trip
cargo test -p bkbus-core --lib
cargo clippy -p bkbus-core --features testing,dev-approval --all-targets -- -D warnings
cargo build -p bkbus-core
```
Grep checks:
- no `ErrorCode` from steps 3, 4, 6, 7 or 8 reaches a `Session` reply or a `HostReply` without passing through `RouterCtx::authorize` (`rg "PolicyForbids|UnknownTopic|UnknownEntry|SchemaVersionConflict" crates/bkbus-core/src/router` lists only `authz.rs` and 07a's install and proposal paths, where the owner channel hides nothing);
- `rg "repetition_exceeded" crates/bkbus-core/src` lists only `trace.rs` and `sched.rs`.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-07b.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/07b-router-dispatch.md (read it) under
docs/plans/m1-core-slice/00-architecture.md ("Authorization", "Worker authority", "Trace contexts and tokens", "Trace codec",
"Command outcomes", "Router parts and hooks") and docs/spec.md §5.4, §7.2, §8.1-8.2, §8.5-8.6, §9.2, §9.4, §9.6, §10.1, §10.4,
§11.4-11.6, §12.1-12.3, §13.7. Work read-only.
Look for: a mode, policy, grant or version check outside authorize; a suspended, expired or wrong-version grant reaching step 8 other
than through the §10.1 incompatible-request exception (judged on the waker's current request); a masked error that leaks a code,
message or data, or a masked code reaching a token-use record; a caller limit
applied after authorization or an object limit before it; a side effect accepted at or after authority_until or from a
record whose mode cannot act; authority_until not converted at the actor turn's ctx.now; trust in the worker's ticket over the router's record; an action admitted without the record
expiry, notify grant, code hash and on_action_admit checks; NotAdmitted(Expired(..)) classified without its cutoff ("expired" vs
"not-started"); a StartFailed end without its one owner notice; an Ended arm that acts on an invocation ID with no record, or whose
re-run after a rollback writes differently; a hook returning Keep; a trace write (log_node, set_outcome, log_token_use) whose error
is dropped instead of passed up with ?; classification that departs from 00's EndClass table: counting refused-downstream
for timeouts, ignoring the last act, counting a timeout whose cutoff is EventExpiry, or a Collateral kill, or treating a memory kill
as Expired; an action end passed to on_action_ended without its class and code; on_wake_started called for a repeated wake;
a hook Refusal swallowed instead of rolling the turn back; a trace node written twice with one ID instead of updated in place;
a WorkerSpec built over MAX_GRANTEE_CODE_BYTES; a load failure counted by the breaker or
not suspending the listener, or leaving a queued ActionWork of the listener without on_action_ended(LoadFailed); a load
failure from a version that is not active suspending, dropping or notifying anything, or not finishing its own invocation; a
compile error converted to a LoadError instead of passed as LoadFailure::Compile; a compile
report that binds or suspends for a version no longer active, acts without matching the staged outstanding attempt, consumes
that mark in a turn that rolls back, or is lost after a rollback; a test that asserts the absence of an effect before the
report or reply that would cause it has been handled; a rolled-back admit turn answered
other than AdmitRefusal::Unavailable; a test relying on no automatic tick without hold_ticks().await; a probe rule that lets more than one invocation through after a cool-down; a refusal that
loses a denial node, hop-limit notice, audit count or token-use record (Discard where Keep is required); dispatch state
changed outside the turn's stage; a repetition check outside invocation start; a presented token not logged exactly once
per publish; slot ceilings not derived from listeners; queue or node bounds that drop the wrong event.
Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```
Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/07b-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the unit's last commit with:
- the commit range;
- the stubs still in place: `TraceState::resolve_token` (07c Task 1), `notify_hosted` (07c Task 2), `StubWakes` (09), `TestNode::enqueue_action_work`, used by Task 5's action tests (07c's activation replaces it in 07c's tests);
- for 09: `ctx.authorize(Op::Wake)` returns `Result<Authorized, Denial>` (reply with `denial.public`, log `Refused(denial.real.code)`); `RouterCtx::last_denial()` is the per-turn denial slot for the API `Wake` arm and owns steps 1–9 incl. grant expiry at turn time, `entry_version_accepted`, the §10.1 incompatible-request exception (on the waker's current request) and payload validation; a wake's final outcome goes to its original node through `TraceState::set_outcome`, never a second `log_node`; 07b calls `on_wake_started` only when `!acc.repeated`; 09 does step 0 and step 10 only (hop check through `derive_child`, no repetition check), calls `log_token_use` once per presented token (`Repeat` for an idempotent repeat), gets the wake node's token fields from that `log_token_use` with `Node(wake_id)`, and re-runs Task 5's wake matrix through `Session::wake` and `act.wake`;
- for 07a: `Ended` is idempotent by invocation ID and `CompileDone` by its attempt ID (the staged outstanding mark, consumed on commit, round 6), so the actor may re-run a rolled-back one (round 4 #2, round 5); `log_node`, `set_outcome` and `log_token_use` return `Result`;
- for 07c: `Dispatch::enqueue_action` (returns `TurnResult<Enqueued>`, called with `?`; `ListenerSuspended(code)` means nothing was queued; with `record_expires_at_ms` from the persisted record, on first enqueue and on re-enqueue at start), `NotAdmitted(Unavailable)` (a rolled-back admit turn) passed as `(NotAdmitted, "storage-unavailable")`, and a load failure finishing every queued `ActionWork` of the listener with `(LoadFailed, "load-failed")` in the suspension turn, including the cold-start `CodeTooLarge` path, `TraceState::action_context`, `on_action_admit` (`TurnResult<Result<(), AdmitRefusal>>`), `on_wake_started(&WakeStarted)` (new wakes only), `on_action_ended(execution_id, &EndClass, code)` (every class, with the code of 00's `EndClass` table, `None` only for `Ok`: `NotAdmitted` gives `"expired"`, `"not-started"` or `"not-admitted"`; 07b already queued the one `StartFailed` owner notice); `TraceState::load_or_create(store, limits)` holds the two token TTLs `issue_token` uses; `Resolved`, `TokenUseResult` and `log_token_use` stay in `trace.rs` (07c replaces only `resolve_token`'s body and adds the codec and `issue_token`);
- the 04 items this unit relied on (outcome counters, `set_listener_load_error`, `trace_set_outcome`; the per-version load marker is unused), if they differ from 04. `set_listener_load_error` needs no version argument: `fail_load` checks the reporting version against the active content hash in the same turn and transaction, before it writes;
- `fail_load(.., version, &LoadFailure)` and `LoadFailure::{Load, Compile}` (round 6), and that a superseded version's load failure suspends nothing (07c relies on it: its own execution still gets `on_action_ended(LoadFailed)`).
