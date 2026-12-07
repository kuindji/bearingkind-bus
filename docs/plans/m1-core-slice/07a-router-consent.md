# 07a. Router: actor and durable consent

**Goal:** the router actor in `bkbus-core` and everything that decides what is installed and granted: the actor loop with its command outcomes (`TurnResult`, `Refusal`) and post-commit effects queue, the clock, limits and rolling windows, the backend trait and a programmable `FakeBackend`, pause, the node identity, the `NodeSnapshot`, requests and request keys, grant records, wake-share allocation and the grant lifecycle, approval binding (`dev_requests`/`dev_decide`) with the owner wire types in `bkbus_proto::owner`, `register`/`unregister`/`setEnabled` with real topic and entry installation, automations (propose, status, per-member activation, enable, delete), and the `TestNode` harness. Dispatch, authorization and host calls are 07b's; notifications, trace tokens and actions are 07c's.

**Crates:** `crates/bkbus-core` (depends on `bkbus-json`, `bkbus-types`, `bkbus-schema`, `bkbus-proto`, `bkbus-manifest`, `bkbus-store`, `bkbus-worker-proto`; `tokio`, `async-trait`, `p256`, `zeroize`, `time`). Task 5 also adds `crates/bkbus-proto/src/owner.rs` and the `bkbus-proto` feature `dev-approval` (00 "Owner wire types").

**Spec passages (read before starting):** §5.3 (names, skeletons), §5.4, §6.2–6.5, §9.5–9.6, §10.1 (entry contract, launch target), §11.1–11.3, §11.6, §13.7 (the limits listed in 00, rolling windows), §14.2 (node ID), Appendix C (`Grant`, `Pending`, `ListenerStatus`, `Request`), Appendix E (`AutomationStatus`, `ProposeResult`). Amendments: two, for gaps #12 and #18, written in Task 0 with the next free numbers and Sol-reviewed with the unit.

**Prerequisites:** 03, 04 and 06 merged. Read `handoff.md` and `00-architecture.md` (in full: "Command outcomes", "Router parts and hooks", "Owner wire types" and "Cross-section contracts" are normative here: approval binding, authorization's §10.1 exception, contracts and versions, identity and consent lifecycle, actor work boundary). Note the unit's base commit with `git rev-parse HEAD` for the review diff.

## Global constraints

- One actor owns all mutable node state. Every command runs to completion, with its store writes in one `store.write` transaction. The actor never awaits the pool or the preparation pool (00, "Actor work boundary").
- A handler returns `TurnResult<T>` (00 "Command outcomes"). `Ok` and `Refusal::Keep` commit; `Refusal::Discard` rolls back. A handler names each refusal's kind with `.keep()?` or `.discard()?`; there is no `From<BusError> for Refusal`, so a bare `?` on a `BusError` does not compile.
- Every hook that can write returns `TurnResult` (00 "Router parts and hooks", round 3 #1). The router calls each hook with `?` and drains `wake_finals` with `?`, so the first `Refusal` from any part ends the handler; a storage failure between two writes of one hook rolls the whole turn back. 07a's own writing helpers (`reevaluate_waiting`, `write_revision`, `write_allocation`, `revoke`, `install_topics`, `install_entries`) return `TurnResult<()>` too.
- **Hooks never keep** (00 "Command outcomes", round 4 #1). A `Refusal` from a hook or from the `wake_finals` drain rolls the turn back whatever its variant: the router turns a hook's `Keep` into `Discard`. Only a command handler's own `Keep` commits. **Poison** is checked before every commit, on every turn path, in the one turn runner.
- **Internal reports are retried** (round 4 #2, round 5). An `Ended`, a connection close, 07b's compile report (or another prepare result no caller waits for) whose turn rolls back is kept by the actor and run again at the next `Tick` until a turn commits it. Every failure of the turn's `store.write` counts: opening `BEGIN IMMEDIATE`, a write, poison or the commit.
- **A closing connection is dead at once** (00 "Command outcomes", round 6). When a close reaches the actor, the actor marks the connection dead in `Sessions` before its turn runs. The mark is not staged, so a rollback keeps it: `conns_of`, `serves_entry` and `serves_actions` skip a dead connection, and nothing is routed to it while the cleanup retries. The close carries `closed_at`, the actor's monotonic time at its first arrival; every retry passes that same value to `on_conn_closed`, so parts judge ack deadlines at the time the connection actually closed.
- Effects that leave the node (snapshot publication, notifications to sessions, worker retirement, cache eviction, invocation spawns, owner notices) are queued during the transaction and run only after it commits. A rolled-back transaction produces none.
- Every part that keeps in-memory state stages it per turn (00 "Router parts and hooks", Staging). 07a's own in-memory state (`StateCow`, `Sessions`) follows the same rule.
- Owner approvals are bound to the hashes the client was shown (00, "Approval binding"). A grant is never written for a row whose recomputed `ShownHashes` differ.
- A session's participant comes only from its authenticated key. `register` with another `manifest.id` is `identity-mismatch` before anything derives a name from that ID.
- `dev-approval` and `testing` code compiles only behind those features (00, "Feature policy"). Never run `--all-features`.

## Review focus

1. **Stale approvals.** A target change between `dev_requests` and `dev_decide` (entry `doc`, field schema, policy, grantee version, wake share, row state, a removed target) writes nothing for that row; in an automation group, nothing for any member. The deciding turn compares first, so such a row is `stale`, never `not-permitted`. Tests in Tasks 5 and 7.
2. **Actor boundary and refusals.** Byte charge before decoding (proposal files reach the actor still base64-encoded), preparation outside the actor, recheck in the commit turn, effects only after commit. `Keep` refusals commit their bookkeeping; `Discard` refusals leave nothing. Tests in Tasks 1, 4 and 7.
3. **Contract immutability.** Same topic version with another contract hash, or an entry change other than narrowing without a new version, is `schema-version-conflict` (−32025); suspended grants stay suspended across versions; a `wake` request whose listed versions no longer share the schema hash is `Incompatible`, never approvable. Tests in Tasks 4 and 5.
4. **Identity and names.** Mismatched `manifest.id` (its byte charge kept), the approved name kept until a rename is confirmed. Tests in Tasks 4 and 5.
5. **Wake shares.** The shown `wakeShares` are the whole allocation the commit writes, over the decision's projected grant set (grants the decision removes excluded); shares never rise; coupled `wake` rows are approved together. Tests in Tasks 3, 5, 6 and 7.
6. **Group activation.** Per member version: a member activates when all its rows are approved; a decline declines one member; any stale row writes nothing for any member; supersession removes only the named member. Act authority of the old version ends in the activation transaction. Tests in Task 7.
7. **Fallible hooks and hook order.** Every writing hook returns `TurnResult`; a `Refusal` from a hook or from the `wake_finals` drain rolls the whole turn back, a `Keep` included. A poisoned turn never commits, on any path. A rolled-back internal report (a connection close included) runs again until it commits, once, whichever `store.write` step failed. A connection whose close rolled back is never returned by a lookup, and every retry of the close passes the first arrival's `closed_at`. `on_contract_change` runs before the grant suspensions it causes. Tests in Tasks 1 and 4.

## Module layout (07a's files, 00 "Module and table ownership")

```
crates/bkbus-core/src/
  clock.rs            Clock trait, SystemClock, TestClock
  limits.rs           Limits (slice defaults), TokenBucket, WindowClock, RollingWindow
  grantee.rs          Grantee, Grantee -> GranteeId, ChainEntry helpers
  identity.rs         NodeIdentity (node key, node ID); 08 uses it for TLS
  backend.rs          InvocationBackend, impl for WorkerPool, RouterHostCalls, FakeBackend (testing)
  node.rs             Node, Session, the router commands behind OwnerOps (thin wrappers that send Commands)
  snapshot.rs         NodeSnapshot and its views (ParticipantView, TopicView, EntryView, AutomationView, ListenerView, SubscriptionView, GrantView, RequestView)
  testing.rs          TestNode (feature "testing"; used by 07b, 07c, 08, 09, 10a)
  session.rs          session::open_in_actor(ctx, key_spki, conn) = component_by_key → admit_in_actor → open_reserved; SessionSlot (08b adds the limits)
  router/mod.rs       Router, Command, actor loop, Tick, RouterCtx, TurnResult/Refusal/RefuseExt, Effects, Sessions (staged), RouterPart hooks, stub arms
  router/wake_port.rs 00's Wakes types (WakeRequest, TraceParent, TokenOrigin, KeySpec, WakeAccepted, WakeStarted, WakeFinal, EndClass), WakePort trait, StubWakes
  router/load.rs      rebuild in-memory state from the store at start
  router/prepare.rs   bounded preparation pool (2 concurrent): base64 decoding (decode_files), bundle expansion, validation, schema and code compilation
  router/requests.rs  request derivation, request keys, dispositions, Pending view, re-evaluation when targets appear
  router/consent.rs   grant records, contract_check, share_for, wake_allocation, wake compatibility, approval binding (shown_for), dev_requests, dev_decide, grant lifecycle
  router/register.rs  register, unregister, setEnabled; topic and entry installation shared with automation activation
  router/automation.rs proposals, per-member supersession, status, per-member activation, enable/disable, delete

crates/bkbus-proto/src/
  owner.rs            Task 5: the dev-approval-gated owner wire types of 00 (07c and 10a add to this module)
```

## Interfaces

**Consumed from 06 (`bkbus-core::workers`), exactly as 00 lists them:** `WorkerPool`, `GranteeId`, `WorkerSpec`, `ModuleRef`, `InvocationRequest`, `InvocationTicket`, `AdmitRefusal`, `InvocationReport`, `InvocationEnd`, `HostCallRouter`, `CompileRequest`, `CacheKey`, `CompileError`, `DryRunRequest`, `DryRunReport`, `PoolStats`. From `bkbus-types`: `HostCall`, `HostReply`, `ActCall`, `ActReply`, `BusErrorWire`, `HandlerSet`, `HandlerMode`, `ModuleKind`, `CompiledModule`, `LoadError`, `MAX_GRANTEE_CODE_BYTES`. From 05a: `check_grantee_code_size(total) -> Result<(), LoadError>`, the one typed grantee code-size check (00 "Worker channel", round 4 #10). From 03: `validate_manifest`, `validate_automation`, `ValidatedTopic`, `ValidatedEntry`, `EntryContract::change_from`, `ContractChange`, `Bundle`, `name_keys` (`NameKeys::collides`), `check_identifier`, `split_topic`. From 04: the repositories (00 "bkbus-store"), with weighted `window_*` methods.

```rust
// backend.rs: the trait the router uses to reach the pool (00 "Invocation backend")
#[async_trait]
pub trait InvocationBackend: Send + Sync + 'static {
    async fn invoke(&self, req: InvocationRequest) -> InvocationReport;
    async fn compile(&self, req: CompileRequest) -> Result<Arc<CompiledModule>, CompileError>;
    fn cached(&self, key: &CacheKey) -> Option<Arc<CompiledModule>>;
    fn evict(&self, key: &CacheKey);
    async fn retire(&self, grantee: &GranteeId, keep_version: Option<Hash>);
    async fn forget(&self, grantee: &GranteeId);
    async fn dry_run(&self, req: DryRunRequest) -> DryRunReport;
    fn stats(&self) -> PoolStats;
    async fn engine_build(&self) -> Result<String, CompileError>;   // 06: learned from a worker's Ready frame
}
impl InvocationBackend for WorkerPool { /* each method forwards to the inherent method of the same name */ }

/// The router's side of the pool's callbacks: each call becomes a Command with a oneshot reply.
pub(crate) struct RouterHostCalls { cmd: mpsc::Sender<Command> }
#[async_trait] impl HostCallRouter for RouterHostCalls {
    async fn admit(&self, invocation_id: &str, ready_at: Instant) -> Result<InvocationTicket, AdmitRefusal>;  // Command::Admit
    async fn host_call(&self, ticket: &InvocationTicket, call: HostCall) -> Result<HostReply, BusErrorWire>; // Command::HostCall
    // a closed actor: admit → Ineligible("node stopping"), host_call → BusErrorWire { code: "not-running", .. }
}

/// Programmable test double (feature "testing"). Records every call. Per grantee and module hash, a test installs
/// a script; with no script, invoke waits until the test ends it (`fake.end(invocation_id, end)`).
pub struct FakeBackend;
pub enum FakeStep {
    Admit { after: Duration },                    // calls router.admit(id, clock.now() + after); a refusal ends the script with NotAdmitted
    Call(HostCall),                               // calls router.host_call with the admitted ticket; the reply is recorded
    CallWithTicket(InvocationTicket, HostCall),   // a forged or altered ticket (07b's authority tests)
    AdvanceClock(Duration),                       // TestClock.advance before the next step
    End(InvocationEnd),                           // report: ready = admit time, ended = clock.now(), no logs
}
impl FakeBackend {
    pub fn script(&self, grantee: &GranteeId, module_hash: Hash, steps: Vec<FakeStep>);   // reused for every invocation of that module
    pub fn script_dry_run(&self, steps: Vec<FakeStep>);   // the steps every dry_run plays against its recorder
    pub fn on_compile(&self, f: impl Fn(&CompileRequest) -> Result<CompiledModule, CompileError> + Send + Sync + 'static);
    pub fn set_engine_build(&self, build: Result<String, CompileError>);   // what engine_build() returns next (default Ok("fake-1"))
    pub fn hold_compiles(&self);                 // from now on compile() waits (async) until release_compiles()
    pub async fn compile_waiting(&self);         // resolves once a compile() is waiting on the hold
    pub fn release_compiles(&self);              // lets every waiting and later compile() run
    pub fn requests(&self) -> Vec<InvocationRequest>;
    pub fn replies(&self, invocation_id: &str) -> Vec<Result<HostReply, BusErrorWire>>;
    pub fn calls(&self) -> Vec<FakeCall>;        // Compile, Cached, Evict, Retire, Forget, DryRun, in order
    pub async fn end(&self, invocation_id: &str, end: InvocationEnd);
}
```
`FakeBackend::dry_run(req)` records `FakeCall::DryRun`, compiles `req.files` through the `on_compile` hook (with no hook installed, the `HandlerSet` has every handler), calls `req.recorder.compiled(&handlers)` **before** any `admit`, as 06's dry-run lane does (00 `DryRunRecorder`), then plays the steps installed with `script_dry_run` (none: the invocation ends `Ok`) with `req.recorder` in place of the router (`Admit` → `recorder.admit`, `Call` → `recorder.host_call`) and returns the `DryRunReport`. 06 and 10a rely on that order.
`Node::start` construction order: create the command channel, build `RouterHostCalls` from its sender, build `WorkerPool::new(pool_cfg, Arc::new(router_host_calls))`, start the actor with `Arc<dyn InvocationBackend>` = the pool. `Node::start_with` (tests) takes the store, backend and clock.

**Produced (beyond 00):**

```rust
// router/mod.rs: command outcomes (00 "Command outcomes")
pub(crate) type TurnResult<T> = Result<T, Refusal>;
pub(crate) enum Refusal { Keep(BusError) /* commit, then reply with the error */, Discard(BusError) /* roll back, reply with the error */ }
impl Refusal { pub fn error(&self) -> &BusError; pub fn into_error(self) -> BusError;
    pub fn into_discard(self) -> Refusal; /* Keep(e) → Discard(e); the router applies it to every hook result (hooks never keep, round 4 #1) */ }
impl From<StoreError> for Refusal { /* Discard(BusError::new(ErrorCode::Overloaded, "storage unavailable")), spec-gaps #64 */ }
// Deliberately no `impl From<BusError> for Refusal`.
pub(crate) trait RefuseExt<T> { fn keep(self) -> TurnResult<T>; fn discard(self) -> TurnResult<T>; }
impl<T> RefuseExt<T> for Result<T, BusError> { /* Err(e) → Refusal::Keep(e) or Refusal::Discard(e) */ }

pub(crate) struct RouterCtx<'a> {          // what every part receives; built per command turn
    pub tx: &'a mut WriteTx<'a>,
    pub clock: &'a dyn Clock,
    pub now: Instant,                      // read once per turn
    pub now_ms: i64,                       // wall ms, read once per turn (expiry, records)
    pub wnow_ms: i64,                      // WindowClock reading for rolling windows (gap #18)
    pub limits: &'a Limits,
    pub state: &'a mut StateCow,           // Arc<NodeSnapshot> + make_mut; the new snapshot is published by Effect::PublishSnapshot
    pub sessions: &'a mut Sessions,        // lookups (conns_of(participant), info(conn), serves_entry(conn, entry, version), serves_actions(conn))
                                           // see the turn's staged changes; stage_open, stage_close, stage_serve; applied on commit, dropped on rollback.
                                           // conns_of, serves_entry and serves_actions skip a dead connection (is_dead(conn), round 6); info(conn)
                                           // still returns its record until the close commits, so on_conn_closed can read it
    pub effects: &'a mut Effects,          // post-commit queue
    pub wake_finals: &'a mut Vec<(String, WakeFinal)>,   // through on_wake_final; drained after each part call
    // ext(07b): pub trace: &'a mut TraceState,
}
impl RouterCtx<'_> {
    pub fn on_wake_final(&mut self, wake_id: &str, f: &WakeFinal);  // queued; Router drains it into RouterPart::on_wake_final
    pub fn grants_changed(&mut self, grantee: &Grantee);              // queues one grantsChanged per grantee per turn
    pub fn poison(&mut self, e: StoreError);                          // a write inside an infallible helper failed (00 "Command outcomes"):
                                                                      // the turn ends as Discard(overloaded "storage unavailable") whatever the handler returned.
                                                                      // Only RouterCtx::authorize's denial node (07b) calls it; every other write returns
                                                                      // Result and is called with `?`. RecordingPart::poison_in calls it in tests.
}
pub(crate) enum Effect {
    PublishSnapshot,
    Send { conn: ConnId, n: ServerNotification },
    GrantsChanged { grantee: Grantee },        // resolved to every session of a participant at run time
    CloseConn { conn: ConnId, reason: String },
    Retire { grantee: GranteeId, keep: Option<Hash> },
    Forget { grantee: GranteeId },
    Evict(CacheKey),
    Spawn(InvocationRequest),                  // 07b: the task awaiting backend.invoke, then Command::Ended
    Prepare(PrepareJob),                       // hand work to the preparation pool: Register, Propose, Activate (07a); 07b adds Compile at ext(07b)
    OwnerNotice { cause: String, text: String }, // 07a writes an inbox row; replaced by 07c Task 1 (interruption budget)
}
pub(crate) struct Effects { /* Vec<Effect>; cleared on rollback, run in order after commit */ }

/// Lifecycle hooks. Every method has a no-op default (`Ok(())`, `Ok(false)`, `Ok(Ok(()))`). Router calls the parts in the
/// one order of 00: 07b Dispatch, 08b Pairings, 09 Wakes, 07c Actions (then RecordingPart, in tests). on_ack tries Wakes,
/// then Actions, and stops at the first `Ok(true)`; on_action_admit stops at the first inner `Err`.
/// After each command every part gets finish_turn(committed).
///
/// Fallible hooks (00, round 3 #1): every hook that can write returns TurnResult. The router calls each one with `?`, and
/// drains ctx.wake_finals into every part's on_wake_final with `?` after each part call, so the first Refusal from any hook
/// ends the handler. Hooks never keep (00, round 4 #1): the router's part-calling helpers and the drain pass every hook
/// result through Refusal::into_discard, so a hook's Keep(e) rolls the turn back exactly like Discard(e), and the reply is e.
/// A StoreError becomes Discard(Overloaded) through From<StoreError>. A business result a hook wants committed is its Ok
/// value: on_action_admit's inner Err commits; a Refusal from it aborts the turn.
///
/// Staging (00): a part that keeps in-memory state (07b queues, slots and invocation records; 08b pairings; 09 held and
/// in-flight wakes and timers; 07c action offers and attempts) changes it only through a per-turn stage. finish_turn(true)
/// applies the stage, finish_turn(false) drops it. Nothing a part does in a rolled-back turn is visible afterwards.
pub(crate) trait RouterPart: Send {
    // Serve, three steps in one turn (00): (1) on_serve on each part, validation only, no delivery; the first Err is the
    // reply (a validation failure is returned with .discard()). (2) 07a stages the connection's new entries and
    // notificationActions flag in ctx.sessions. (3) on_served on each part: 09 delivers held wakes, 07c offers waiting
    // actions, both reading the new flags.
    fn on_serve(&mut self, ctx: &mut RouterCtx, conn: ConnId, participant: &str, p: &ServeParams) -> TurnResult<()> { Ok(()) }
    fn on_served(&mut self, ctx: &mut RouterCtx, conn: ConnId) -> TurnResult<()> { Ok(()) }
    fn on_ack(&mut self, ctx: &mut RouterCtx, conn: ConnId, p: &AckParams) -> TurnResult<bool> { Ok(false) }
    fn on_conn_closed(&mut self, ctx: &mut RouterCtx, conn: ConnId, closed_at: Instant) -> TurnResult<()> { Ok(()) }  // closed_at: the close's first
                                           // arrival at the actor, the same on every retry (round 6); judge ack deadlines against it, not ctx.now
    fn on_tick(&mut self, ctx: &mut RouterCtx) -> TurnResult<()> { Ok(()) }
    fn on_paused(&mut self, ctx: &mut RouterCtx) -> TurnResult<()> { Ok(()) }                    // §5.4, §11.6
    fn on_grantee_blocked(&mut self, ctx: &mut RouterCtx, g: &Grantee) -> TurnResult<()> { Ok(()) }  // the grantee's own state only: disabled, suspended, removed, deleted; never for one grant
    fn on_target_inactive(&mut self, ctx: &mut RouterCtx, participant: &str) -> TurnResult<()> { Ok(()) }
    fn on_grants_changed(&mut self, ctx: &mut RouterCtx, ch: &GrantChange) -> TurnResult<()> { Ok(()) }  // the only hook for one grant's revocation, expiry, suspension, deletion or carry-over
    fn on_key_retired(&mut self, ctx: &mut RouterCtx, participant: &str, key_spki: &[u8]) -> TurnResult<()> { Ok(()) }  // unregister or test-only removal; 07c discards the key's action records and pending actions
    fn on_topic_version(&mut self, ctx: &mut RouterCtx, topic: &str, active: Option<ContractVersion>) -> TurnResult<()> { Ok(()) }  // new active version or removal
    fn on_contract_change(&mut self, ctx: &mut RouterCtx, participant: &str, entry: &str) -> TurnResult<()> { Ok(()) }  // always before the grant hooks the same change causes (round 3 #10)
    fn on_automation_activated(&mut self, ctx: &mut RouterCtx, id: &str, old: Option<Hash>, new: Hash) -> TurnResult<()> { Ok(()) }
    fn on_resume_listener(&mut self, ctx: &mut RouterCtx, g: &Grantee, listener_id: &str) -> TurnResult<()> { Ok(()) }
    fn on_action_admit(&mut self, ctx: &mut RouterCtx, execution_id: &str, version: &Hash) -> TurnResult<Result<(), AdmitRefusal>> { Ok(Ok(())) } // 07b's admission of an action invocation; only 07c answers (persists Running)
    fn on_wake_started(&mut self, ctx: &mut RouterCtx, w: &WakeStarted) -> TurnResult<()> { Ok(()) }  // 07b, only for a new wake (!acc.repeated); 07c records the per-wake intent
    fn on_wake_final(&mut self, ctx: &mut RouterCtx, wake_id: &str, f: &WakeFinal) -> TurnResult<()> { Ok(()) }
    fn on_action_ended(&mut self, ctx: &mut RouterCtx, execution_id: &str, end: &EndClass, code: Option<&str>) -> TurnResult<()> { Ok(()) }  // 07b, when an action invocation ends; 07c may close the execution
    fn reconcile_at_start(&mut self, ctx: &mut RouterCtx) -> TurnResult<()> { Ok(()) }
    fn shutdown(&mut self, ctx: &mut RouterCtx) -> TurnResult<()> { Ok(()) }
    fn finish_turn(&mut self, committed: bool) {}   // apply (true) or drop (false) the turn's stage; infallible, in memory only
}
pub(crate) struct GrantChange { pub grant: GrantView, pub kind: GrantChangeKind /* Revoked | Expired | Suspended(reason) | Deleted | Carried */ }

// router/wake_port.rs: the types of 00's Wakes block, exactly as 00 lists them, owned here so 07b and 07c compile before 09
pub struct WakeRequest { pub waker: Grantee, pub participant: String, pub entry: String, pub entry_version: Option<RequestedVersion>,
    pub payload: Value, pub key: KeySpec, pub origin: TraceParent, pub listener: Option<ChainEntry> }
// Trace parents are data here so WakeRequest compiles; 07b gives them meaning (derive_child) and 07c produces Token/Stale.
// The presenter is the caller's, attached on resolution, never part of the decoded origin.
pub enum TraceParent { Root, Stale { origin: TokenOrigin, presenter: String }, Token { origin: TokenOrigin, presenter: String, names: Vec<ChainEntry> /* empty from resolve_token; filled by 07b's attach_names */ },
    Node { node_id: String, ctx: TraceContext, names: Vec<ChainEntry> } }
pub struct TokenOrigin { pub origin_node_id: String, pub trace_id: String, pub generation: String, pub hops: u32, pub chain: Vec<ChainKey> }
pub enum KeySpec { Explicit(String), Default { cause_id: String, listener_id: String, ordinal: u32 }, None }
pub struct WakeAccepted { pub wake_id: String, pub repeated: bool, pub delivered_now: bool, pub trace_warning: Option<TraceWarning> }
pub struct WakeStarted<'a> { pub invocation_id: &'a str, pub execution: Option<(&'a str, u32)>, pub req: &'a WakeRequest, pub acc: &'a WakeAccepted }
pub enum WakeFinal { Acked, AckedError(String), AckTimeout, HoldExpired, ContractChanged, Revoked, ConnectionLost, LostInRestart, NotRunning }
pub enum EndClass { Ok, Error, Trap, Timeout, Expired, RefusedDownstream, NotAdmitted, StartFailed, LoadFailed, Crashed, Collateral }  // 07b classifies (00's EndClass table); 04's OutcomeKind is what gets stored
pub(crate) trait WakePort: RouterPart { fn accept(&mut self, ctx: &mut RouterCtx, req: WakeRequest) -> TurnResult<WakeAccepted>; }
pub struct StubWakes;   // records each WakeRequest; returns scripted results in order, then a fresh WakeAccepted (delivered_now: false); feature "testing"
impl StubWakes { pub fn script(&self, results: Vec<Result<WakeAccepted, BusError>>); /* a scripted Err(e) is returned as Refusal::Keep(e), as 09's refusals are */
                 pub fn requests(&self) -> Vec<WakeRequest>;
                 pub fn finish(&self, wake_id: &str, f: WakeFinal); /* reports through ctx.on_wake_final in the next Tick; staged: a rolled-back Tick reports it again in the next one */ }
```

**Extension points.** Later units add to 07a's files only at marked lines: `// ext(07b)`, `// ext(07c)`, `// ext(08b)`, `// ext(09)`. They are: the `RouterCtx` field above; one field per part in `Router`, held and called in the one part order (`dispatch: Dispatch` 07b, `pairing: Pairings` 08b, `wakes: Box<dyn WakePort>` (exists from 07a with `StubWakes`; 09 sets the real `Wakes` in `Node::start`), `actions: Actions` 07c); the `Command` match arms; `testing.rs` helpers (07b: `enqueue_action_work`; 07c: `activate_action` and its own test helpers; 09: `with_wakes`, `on_disk_with_wakes`); `limits.rs` (08b: the session and pairing fields); `session.rs` (08b: the limit checks inside `admit_in_actor`); and for 08b: the variant `Command::Pairing(pairing::PairingCmd)`, its pairing and conflict rows in `Node::dev_requests` (the one merge point; `OwnerOps::dev_requests` is a pass-through), and the `StoreReader` the `Node` keeps for `is_paired`. 07a defines **every** `Command` variant 00 implies (one per `Session` method, per `Node` router command, plus `Admit`, `HostCall`, `Ended`, `Tick`, `RegisterPrepared`, `ProposePrepared`, `DecidePrepared`, `Shutdown`, and the `testing`-only `Probe`, `ProbeEnded` and `HoldTicks`). `Command::is_internal_report()` is true for `Ended`, `ProbeEnded` and `Close` (a connection close, keyed by connection ID, round 5, carrying `closed_at`, round 6); 07b adds `PrepareJob::Compile` and its report `Command::CompileDone` at `ext(07b)` and marks `CompileDone` there. These have no caller waiting on their outcome and are retried after a rollback (Task 1). An arm whose handler belongs to a later unit calls a named stub in `router/mod.rs`'s `stubs` section, which the later unit deletes when it routes the arm to its own file:

| Arm | Stub behaviour in 07a | Replaced by |
|---|---|---|
| `Publish`, `Kv` | `not-permitted` "not in this build" | 07b Tasks 3, 6 |
| `Admit` | unknown invocation → `Ineligible("unknown invocation")` | 07b Task 5 |
| `HostCall` | unknown invocation → `not-permitted` | 07b Task 5 |
| `Ended` | dropped (a turn that writes nothing and commits) | 07b Task 4 (first form), Task 5 |
| `Notify` | `not-permitted` | 07c Task 2 |
| `DevActivateAction`, `DevInbox`, `DevTrace` | `not-permitted` / empty | 07c Tasks 3, 1 |
| `Wake` | `wakes.accept` (StubWakes in 07a) | 09 (real `Wakes`) |

```rust
// grantee.rs
pub enum Grantee { Participant(String), Automation(String) }   // as_str(): id or "owner/<id>"; FromStr
impl Grantee { pub fn to_id(&self) -> GranteeId; }             // also From<&Grantee> for GranteeId; DryRun has no Grantee

// requests.rs
pub fn request_key(grantee: &Grantee, r: &RequestKeyInput) -> String; // hex SHA-256 of canonical {grantee, capability, object, view?, fields? (sorted)}

// prepare.rs; re-exported as bkbus_core::decode_files (10a reuses it for check and test)
pub fn decode_files(files: &BTreeMap<String, String /* standard base64 */>) -> Result<BTreeMap<String, Vec<u8>>, BusError>;
// standard base64 only; a bad value → invalid-bundle whose message names the entry; keys come back unchanged and are never opened as paths
pub(crate) fn check_grantee_code(modules: &[&CompiledModule]) -> Result<(), BusError>;
// §9.2, round 4 #10: sums `code.len()` over a grantee's modules and calls 05a's typed check_grantee_code_size(total), the one
// code-size check; its Err(LoadError::CodeTooLarge(total)) maps to invalid-bundle with that error's Display text. No second
// comparison against MAX_GRANTEE_CODE_BYTES here. 07a calls it on every compile result it would bind (Task 7: preflight and
// activation). 07b calls check_grantee_code_size itself and keeps the LoadError as a load failure. No other code cap.

// consent.rs
pub fn share_for(max_per_hour: u32, n: u32) -> u32;            // max(1, floor(max_per_hour / n)), §13.7
pub(crate) fn wake_allocation(now_ms: i64 /* the turn's wall time: grants with expiresAt ≤ now_ms are not counted */, existing: &[GrantView] /* wake grants on the entry */, removed: &BTreeSet<String /* grant IDs this decision deletes */>,
    max_per_hour: u32, approving: &[Grantee]) -> BTreeMap<String /* grantee */, u32>;   // Task 3: the whole allocation for the entry over the decision's projected grant set
pub(crate) fn wake_request_compatible(s: &NodeSnapshot, grant: Option<&GrantView>, current_request: &Request) -> bool;  // Task 5: §10.1; 07b's authorize calls it (step 8 exception)
                                                               // with the waker's current request for the entry, resolved from s.requests_of(waker)
pub(crate) enum Coverage { Covered, CoveredNewRevision /* entry narrowing */, Suspend(&'static str /* reason */) }
pub(crate) fn contract_check(grant: &GrantView, current: &ContractRef) -> Coverage;  // 00 "Contracts and versions"

// node.rs: router commands behind OwnerOps (10a). OwnerOps's own names are in 00.
// The Dev* types and Resume are bkbus_proto::owner's (00 "Owner wire types", created in Task 5).
impl Node {
    pub fn identity(&self) -> &NodeIdentity;
    pub fn snapshot(&self) -> Arc<NodeSnapshot>;                                    // no actor turn
    pub async fn open_session(&self, key_spki: Vec<u8>, conn: ConnInfo) -> Result<Session, BusError>; // an actor turn running session::open_in_actor; no row → not-paired
    pub async fn propose(&self, p: ProposeInput) -> Result<ProposeResult, BusError>;
    pub async fn automation_status(&self, id: &str) -> Result<AutomationStatus, BusError>;
    pub async fn automation_export(&self, id: &str) -> Result<(Hash, BTreeMap<String, Vec<u8>>), BusError>;
    pub async fn disable_automation(&self, id: &str) -> Result<(), BusError>;
    pub async fn pause(&self) -> Result<(), BusError>;
    // The one merge point for owner requests: 08b's pairing and conflict rows (at ext(08b)), then consent,
    // automation-group, launch-target and rename requests. OwnerOps::dev_requests passes it through.
    #[cfg(feature = "dev-approval")] pub async fn dev_requests(&self) -> Vec<DevRequest>;
    #[cfg(feature = "dev-approval")] pub async fn dev_decide(&self, d: DevDecision) -> Result<DevDecideResult, BusError>;
    #[cfg(feature = "dev-approval")] pub async fn dev_resume(&self, what: Resume) -> Result<(), BusError>;
    // test-only (no owner-socket method in the slice; the Owner UI plan exposes them):
    #[cfg(any(test, feature = "testing"))] pub async fn revoke_grant(&self, grant_id: &str) -> Result<(), BusError>;
    #[cfg(any(test, feature = "testing"))] pub async fn set_grant_expiry(&self, grant_id: &str, at_ms: i64) -> Result<(), BusError>;
    #[cfg(any(test, feature = "testing"))] pub async fn delete_automation(&self, id: &str) -> Result<(), BusError>;
    #[cfg(any(test, feature = "testing"))] pub async fn suspend_participant(&self, id: &str, suspended: bool) -> Result<(), BusError>;
    #[cfg(any(test, feature = "testing"))] pub async fn stop_actor(&self, graceful: bool);   // Command::Shutdown; 08's Node::shutdown sends the same command
}
```
`ProposeInput { members: Vec<(BTreeMap<String, String> /* path → standard base64, still encoded as received */, Option<Hash> /* replaces */)>, title: Option<String>, origin: Value /* proposer hint, §9.6 */ }`. Nothing decodes the files before 07a's Turn A has charged them (00 "Actor work boundary"); `decode_files` runs in preparation. `DevRequest`, `DevRequestKind`, `DevRow`, `RowState`, `ShownHashes`, `DevDecision`, `DevRowDecision`, `DevDecideResult` and `Resume` are 00's, in `bkbus_proto::owner` behind `bkbus-proto/dev-approval` (Task 5). `pub const DEV_APPROVAL: bool = cfg!(feature = "dev-approval");` is defined in `bkbus-core`'s `lib.rs` by 07a, and `bkbus-core`'s feature is `dev-approval = ["bkbus-proto/dev-approval"]`. A consent request groups one grantee's rows; an automation-group request is one proposal (its rows carry `member`); a launch-target request is one participant's stored `launch`; a rename request is one participant's pending name.

**Test harness (`testing.rs`, feature `testing`):**

```rust
pub struct TestNode { /* TempDir, Node, TestClock, FakeBackend, StubWakes */ }   // in-memory store by default
impl TestNode {
    pub async fn new() -> TestNode;
    pub async fn on_disk(dir: &Path) -> TestNode;            // store file in dir; restart() reopens it from disk without shutdown (a crash)
    pub async fn with_pool(pool: PoolConfig) -> TestNode;   // real WorkerPool, for 10a's dry-run tests
    pub fn node(&self) -> &Node;
    pub fn store(&self) -> &Store;                          // direct reads and seeding in tests
    pub async fn tick(&self);                               // runs one Tick now (with the kept internal reports it re-runs first, Task 1)
    pub async fn hold_ticks(&self);                         // stops the automatic 100 ms Tick until the end of the test, across restart() too; tick() still runs one.
                                                            // Sends Command::HoldTicks and returns when the actor answers it: the actor runs one
                                                            // turn at a time, so any Tick in flight has finished and no automatic Tick starts
                                                            // afterwards (round 4 #11). Tests count on_tick calls from this point.
                                                            // A test that proves a check happens without a Tick calls it first
    pub async fn probe_ended(&self, id: &str);              // sends Command::ProbeEnded { id }, an internal report with no reply, then waits for
                                                            // one Probe round-trip so the report's first turn has run. Its handler: if the
                                                            // window "probe-ended:<id>" already holds 1, a no-op that commits (the duplicate
                                                            // check by ID); else on_action_ended(ctx, id, &EndClass::Ok, None) on every part
                                                            // with `?`, then records 1 in that window
    pub async fn probe(&self, n: u64, refuse: Option<ProbeRefusal /* Keep | Discard */>) -> Result<u64, BusError>;  // Command::Probe: charges 1 to window "probe", queues PublishSnapshot
                                                            // and one Send(GrantsChanged) per open session, then answers the turn counter or refuses as asked
    pub fn clock(&self) -> &TestClock;                      // advance(d) moves both clocks; TestClock::jump_wall(±d) moves only the wall clock
    pub fn fake(&self) -> &FakeBackend;
    pub fn wakes_stub(&self) -> &StubWakes;
    pub fn recording_part(&self) -> &RecordingPart;         // a RouterPart called last; records each hook call and what ctx.sessions showed; fail_serve(e) makes its
                                                            // on_serve return Err(Refusal::Discard(e)); fail_after_write(hook) injects a store failure inside a hook
    pub fn fail_next_commit(&self);                         // the next commit returns Err after its writes (rollback tests); skips a Register or Propose Turn A,
                                                            // so a register or propose call fails in its Turn C and keeps its charge
    pub fn fail_next_begin(&self);                          // the next turn's store.write fails to open (as a BEGIN IMMEDIATE error): the handler
                                                            // never runs and the turn takes the rollback path (round 5)
    // Every failpoint above and on RecordingPart is one-shot and arms the next matching turn, an automatic Tick included.
    // A test that arms one, or counts turns or hook calls, calls hold_ticks().await first (round 4 #11).
    pub async fn participant(&self, manifest_json: &str) -> TestParticipant;  // seeds participant + primary component rows (stub for pairing: replaced by 08b, which pairs over the wire), opens the session, registers
    pub async fn seeded_session(&self, participant_id: &str, primary: bool, key: &[u8]) -> Session;  // seeded binding only, no register; primary: false seeds a
                                                            // non-primary component row for the key (a CLI); the same key opens further connections of that component
    pub async fn seed_grant(&self, grantee: &Grantee, req: &Request) -> String;          // see below; returns the grant ID
    pub async fn seed_pending_subscription(&self, grantee: &Grantee, listener_id: &str, topic: &str, view: &str, fields: Option<Vec<String>>, reason: Option<&str>);   // band: None; reason stored as submitted_reason   // builds the crate-private DerivedRequest::Subscription and stores an undecided consent row through the normal request-key and store path (as registration does) and publishes the new snapshot, so dev_requests lists it; for a Subscription-derived row M1 participants cannot register
    pub async fn automation(&self, bundle_files: BTreeMap<String, Vec<u8>>) -> String;   // base64-encodes the files, proposes; returns the automation ID
    pub async fn proposal_origin(&self, proposal_id: &str) -> Value;                     // the stored origin hint (10a's peer tests)
    #[cfg(feature = "dev-approval")]
    pub async fn approve_all(&self, grantee: &Grantee);     // dev_requests, then dev_decide on every approvable row of the grantee with the shown hashes
    pub async fn hosted_wake(&self, automation: &str, req: WakeRequest) -> Result<WakeAccepted, BusError>;  // wakes.accept in an actor turn; a Keep
                                                            // refusal commits, a Discard rolls back; either is returned as its BusError
    pub async fn restart(&mut self);                        // same store, new actor, without shutdown (crash)
    pub async fn restart_graceful(&mut self);               // stop_actor(true), then restart
    // ext(07b): enqueue_action_work(w: ActionWork), which runs Dispatch::enqueue_action (TurnResult<Enqueued>, called with `?`) in a testing command (07b's action tests before 07c's activation exists)
    // ext(07c): activate_action (and 07c's own test helpers)
    // ext(09): with_wakes, on_disk_with_wakes
}
impl RecordingPart {
    pub fn calls(&self) -> Vec<String>;                     // each hook call in order, as "<hook>(<args>)", e.g. "on_grantee_blocked(owner/a1)"
    pub fn wake_finals(&self) -> Vec<(String, WakeFinal)>;  // every on_wake_final it received, in order (restart turns and rolled-back turns included)
    pub fn closes(&self) -> Vec<(ConnId, Instant /* closed_at */, Instant /* ctx.now */)>;  // every on_conn_closed it received, in order (rolled-back turns included)
    pub fn fail_serve(&self, e: BusError);
    pub fn refuse_admit(&self, r: AdmitRefusal);             // one-shot: the next on_action_admit writes one entry to the rolling window "recording"
                                                            // through ctx.tx (the same-turn commit marker, round 4 #11), then returns Ok(Err(r))
                                                            // (a business refusal that commits). The marker is in the store only if the admit
                                                            // turn itself committed; 07b's test reads it before any Ended turn runs
    pub fn fail_after_write(&self, hook: &'static str);     // one-shot: the next call of that hook (e.g. "on_paused", "on_wake_final") writes one entry to
                                                            // the rolling window "recording" through ctx.tx (the first write), then returns
                                                            // Err(Refusal::from(StoreError::Sqlite(rusqlite::Error::SqliteFailure(SQLITE_IOERR, ..))))
                                                            // where its second write would be, i.e. Discard(Overloaded) through From<StoreError>.
                                                            // Only the failing call writes: after the rollback the window holds 0, and a later
                                                            // call of the hook writes nothing (round 4 #11)
    pub fn keep_after_write(&self, hook: &'static str, e: BusError);  // one-shot: as fail_after_write, but returns Err(Refusal::Keep(e)); the router
                                                            // still rolls the turn back (hooks never keep, round 4 #1) and replies e
    pub fn poison_in(&self, hook: &'static str);            // one-shot: the next call of that hook writes one entry to "recording", calls
                                                            // ctx.poison(StoreError::Sqlite(..)) and returns Ok
}
// Every RecordingPart hook has 00's return type: TurnResult<()>, on_ack TurnResult<bool> (always Ok(false)), on_action_admit
// TurnResult<Result<(), AdmitRefusal>> (always Ok(Ok(()))); without a failpoint it records the call, writes nothing and returns Ok.
// Tests read the "recording" window through TestNode::store().
impl TestParticipant {
    pub fn session(&self) -> &Session;
    pub async fn open_session(&self) -> Session;            // another connection of the same component key
    pub async fn reregister(&self, manifest_json: &str) -> Result<RegisterResult, BusError>;
    pub fn key_pkcs8(&self) -> &[u8];                       // the seeded component key (08b and 11 reuse it)
}
```
`approve_all` exists only with `dev-approval`. A test target built with `testing` alone (07b, 07c, 08b, 09, 10a) uses `seed_grant`, which is enough: in one actor turn it writes the grant `dev_decide` would write for that request approved alone (`build_grant`, `wakeLimitPerHour` from `wake_allocation` with this grantee approving and an empty `removed`, revisions for the existing shares it lowers, audit `grant.approved`, `on_grants_changed(Carried)` if it replaces a suspended grant, `GrantsChanged` and `PublishSnapshot` after commit). The grantee need not have stored the request, and no approval binding is checked. The request's object need not have an active version: a grant on a topic or entry name with none (removed, or never registered) is written as given, for 07b's authorization matrix.

## Limits (exact slice defaults, `limits.rs`)

```rust
pub struct Limits {
    pub payload_bytes: usize,            // 65_536
    pub manifest_bytes: usize,           // 262_144 (256 KiB serialized)
    pub wake_payload_bytes: usize,       // 65_536 (§13.7 "Wake payload", separate from payload_bytes; 09's step 0)
    pub bundle: bkbus_manifest::BundleLimits, // 2 MiB compressed, 4 MiB expanded, 256 entries (§13.7, owner-configurable); every Bundle::from_zip / from_files the node runs uses it
    pub dispatch_default_ms: u32,        // 1_000
    pub dispatch_max_ms: u32,            // 5_000
    pub expires_default_ms: u64,         // 900_000 (15 min)
    pub expires_max_ms: u64,             // 86_400_000 (24 h)
    pub queue_events: usize,             // 1_000 per listener
    pub queue_bytes: usize,              // 4 MiB per listener
    pub node_queue_bytes: usize,         // 64 MiB
    pub slots_node: usize,               // 32
    pub slots_grantee_max: usize,        // 4 (the per-grantee ceiling is derived from its listeners, 07b)
    pub publish_per_participant_s: u32,  // 100 (bucket holds 1_000)
    pub publish_per_topic_s: u32,        // 10 (bucket holds 100)
    pub invocations_per_listener_min: u32, // 600 (bucket holds 600, refills evenly over 60 s)
    pub kv_ops_per_grantee_s: u32,       // 50 (holds 500)
    pub kv_quota: u64,                   // 1 MiB
    pub kv_key_bytes: usize,             // 256
    pub kv_list_default: u32, pub kv_list_max: u32,   // 100, 1_000
    pub register_per_hour: u32,          // 10 (rolling)
    pub register_bytes_per_hour: u64,    // 64 MiB (rolling, weighted)
    pub proposals_per_hour: u32,         // 10 (rolling; one per propose call, whatever the group size)
    pub dry_runs_per_hour: u32,          // 60 (rolling; 07c's charge_dry_run)
    pub proposal_group_max: usize,       // 10
    pub proposal_bytes_per_hour: u64,    // 64 MiB (rolling, weighted; charged before any bundle is built)
    pub prepare_concurrency: usize,      // 2
    pub hop_limit: u32,                  // 16
    pub repetition_limit: usize,         // 4
    pub notify_burst: u32, pub notify_per_hour: u32,  // 5, 30 per notifier
    pub action_record_ttl_ms: i64,       // 86_400_000
    pub action_records_per_notifier: u32, pub action_records_total: u32,  // 50, 1_000
    pub action_ack_ms: u64, pub action_hold_ms: u64,  // 5_000, 60_000
    pub inbox_cap: u32,                  // 1_000
    pub participants: usize, pub automations: usize,  // 200, 200
    pub topics_per_participant: usize, pub entries_per_participant: usize, pub pending_per_grantee: usize,  // 64, 32, 64
    // impl Limits { pub fn manifest(&self) -> ManifestLimits }: { manifest_bytes, topics_per_participant, entries_per_participant },
    // the one value every validate_manifest / validate_automation call passes
    pub removal_suspension_ms: i64,      // 30 days
    pub decline_memory_ms: i64,          // 30 days
    pub token_ttl_ms: i64, pub action_token_ttl_ms: i64, pub token_max_len: usize,   // 24 h, 1 h, 4_096
    pub interruptions_per_cause_ms: i64, pub interruptions_per_hour: u32,             // 600_000, 10
    // ext(08b): session and pairing limits (sessions_per_participant, session_attempts_per_min, pairing windows, pairing_ttl_ms, decline_delay_ms)
}
```
`TokenBucket { rate_per_s: f64, capacity: f64 }`, `fn take(&mut self, now: Instant) -> Result<(), Duration /* retry after */>`, monotonic.

`WindowClock` (gap #18, clock-jump policy): a non-decreasing millisecond clock for rolling windows. While the process runs, `wnow = high_water + (monotonic elapsed since the last reading)`, so a wall-clock jump in either direction is ignored and sleep does not count (§8.5). At start, `wnow = max(wall_ms, high_water)`, where `high_water` is persisted in meta `window_clock_ms`, which 04's `window_add` raises in the same transaction (07a never writes it directly). Time can therefore never run backwards for a window, so an entry is never counted as younger than it is, and a forward jump while running cannot release entries early. The only accepted gap: a forward wall jump while the bus is stopped counts as elapsed time.

`RollingWindow` wraps 04's `window_add`, `window_sum`, `window_free_at`, `window_oldest(bucket, since)` and `window_prune`: `fn check(tx, bucket, limit, weight, wnow) -> Result<(), i64 /* retryAfterMs */>` (`window_sum` over the last 60 min plus `weight` must not exceed `limit`; `retryAfterMs` from `window_free_at`, the time enough weight ages out), `fn record(tx, bucket, weight, wnow)`, `fn admit` = check then record. Count limits use weight 1; the register byte budget uses the submitted bytes. 09 uses `check` on two buckets before recording either. A refusal becomes `BusError { code: RateLimited, data: {"retryAfterMs": n} }`.

---

### Task 0: amendments (before any code)

**Files:** create `docs/amendments/<next free number>-proposal-preflight-compile.md` and `docs/amendments/<next free number>-window-clock.md` (0004 is reserved for 02; 0005 and 0006 exist; 07c, 08a, 09 and 10a also take numbers when their Task 0 runs, so list `docs/amendments/` and take the next free number at the time of writing, never a hard-coded one); modify `docs/spec.md` (the sentences each decision touches, and the status line's applied list); `spec-gaps.md` rows #12 and #18 (status: "amendment NNNN, written in 07a Task 0").

- [ ] **Step 1: proposal preflight compile (gap #12).** In the README format. **Finding:** 07a's plan compiles a proposal's module before it enters the consent queue; §9.6 and Appendix E do not say whether a module that fails to compile can be proposed. **Change** (§9.6 "Proposals", Appendix E `automation.propose`): a proposal whose module fails the preflight compile is rejected with `invalid-bundle` and the reason, and never enters the consent queue; activation recompiles when the compiled artifact is missing or the engine build changed, and binds the artifact to the approved content hash and engine build. **Why:** the owner should never be asked to approve code that cannot load; rejected alternative: accept it and suspend the listener at first use (`load-failed`), which puts a dead version on the consent screen.
- [ ] **Step 2: WindowClock (gap #18).** **Finding:** §8.5 measures time monotonically, while hourly windows must survive restarts. **Change** (§8.5, §13.7 "Limits per hour … are rolling windows"): persisted hourly windows are measured on a non-decreasing clock that advances with monotonic time while the bus runs and starts at `max(wall ms, persisted high-water mark)`; a wall-clock jump while running is ignored; a forward jump while the bus is stopped counts as elapsed time. **Why:** the rule in "Limits" above; rejected alternatives: wall time (a backward jump re-admits), pure monotonic time (resets on restart).
- [ ] **Step 3:** both amendments' **Review** reads "pending Sol: reviewed with unit 07a" (the unit's Sol review below includes them). Commit `07a: amendments for proposal preflight and the window clock`.

### Task 1: actor skeleton, clock, limits, identity, backend trait, pause, effects

**Files:** create `clock.rs`, `limits.rs`, `grantee.rs`, `identity.rs`, `backend.rs`, `node.rs`, `snapshot.rs` (types and accessors, empty tables), `session.rs` (`open_in_actor`, and the `serve`, `ack` and `close` handlers), `testing.rs` (skeleton: `new`, `on_disk`, `node`, `store`, `tick`, `hold_ticks`, `probe`, `probe_ended`, `clock`, `fake`, `wakes_stub`, `fail_next_commit`, `fail_next_begin`, `recording_part`, `seeded_session`, `restart`, `restart_graceful`), `router/mod.rs`, `router/wake_port.rs`, `router/load.rs`. Test: `crates/bkbus-core/tests/actor.rs`.

**Interfaces (produces):** `Node::start`, `Node::start_with`, `Node::identity`, `node_id`, `public_key_der`, `Node::snapshot`, `Node::pause`, `Node::open_session` (`session::open_in_actor`, below), the `serve`, `ack` and `close` handlers behind `Session`, `RouterHostCalls`, `FakeBackend`, `StubWakes`, `RouterCtx`, `TurnResult`, `Refusal`, `RefuseExt`, `Effects`, `Sessions` (staged), `RouterPart`, the wake-port types, `Grantee::to_id`. (`dev_resume` arrives in Task 5 with `Resume`.) `identity.rs`: `pub struct NodeIdentity { pub spki_der: Vec<u8>, pub node_id: String, pkcs8_der: Zeroizing<Vec<u8>> }`, `NodeIdentity::load_or_create(store: &Store) -> Result<NodeIdentity>`, `pub fn pkcs8_der(&self) -> &[u8]`, `pub fn node_id_for(spki_der: &[u8]) -> String`. The node key (P-256 from `p256` and `OsRng`, PKCS#8 DER in sealed meta `node_key_pkcs8` through 04's `sealed_meta_put`/`sealed_meta_get`) and the node ID (`n_` + lowercase unpadded base32 of the first 16 bytes of SHA-256 of the SPKI, §14.2) are created here. 08 adds TLS on top and creates no keys.

`open_session(key_spki, conn)` runs `session::open_in_actor(ctx, key_spki, conn)` in an actor turn: the active component row for the key (04 `component_by_key`) gives the participant and whether the component is primary; no row → `not-paired`, nothing counted. Then `admit_in_actor(ctx, participant, primary, &conn) -> Result<SessionSlot, BusError>` and `open_reserved(ctx, slot) -> Session`, both `pub(crate)` in `session.rs`. In 07a `admit_in_actor` checks no limit and only builds the `SessionSlot { participant, primary, conn }`; 08b adds the connection limits and the attempt bucket inside it (`// ext(08b)`), and its pairing commit calls `admit_in_actor` and `open_reserved` itself. `open_reserved` stages the connection in `Sessions`; it becomes visible when the turn commits. The participant is never taken from params.

`NodeSnapshot` implements 00's accessors (`paused`, `participant`, `participants`, `topic`, `topics`, `entry`, `automation`, `automations`, `grants_of`, `grants_on`, `requests_of`). `ParticipantView` carries `enabled_by_participant`, `suspended_by_owner`, `removed_at_ms`, `approved_name`, `pending_name`, `local_name`, and `shown_name()` (`local_name` if set, else `approved_name`: the one name every owner surface shows and the stored name keys describe, §5.3), `launch: Option<Launch>` with `launch_approved: false`, `active_content_hash`. The router keeps its catalogue in an `Arc<NodeSnapshot>` changed copy-on-write (`Arc::make_mut`) and publishes it through a `tokio::sync::watch` channel by `Effect::PublishSnapshot`.

- [ ] **Step 1: tests** (every test that arms a failpoint, here and in later tasks, calls `hold_ticks().await` first, so no automatic `Tick` takes the one-shot failure):
  - `node_id_derivation` (known SPKI → known `n_…` string; vector computed with `python3 -I` in the test comment);
  - `node_key_persists_across_restart` (`TestNode::on_disk(dir)`, `restart`);
  - `commands_run_in_order` (100 `probe(n, None)`: replies come back strictly increasing in send order);
  - `keep_refusal_commits_bookkeeping` (`probe(1, Some(Keep))`: the reply is the probe's error, the `probe` window holds 1, the snapshot was republished, `recording_part` saw `finish_turn(true)`);
  - `discard_refusal_rolls_back` (`probe(1, Some(Discard))`: the reply is the probe's error, the `probe` window is empty, the snapshot `Arc` is the same pointer, `finish_turn(false)`);
  - `commit_failure_replies_overloaded` (`fail_next_commit`, then `pause()`: `Overloaded` "storage unavailable", not paused, `finish_turn(false)`; spec-gaps #64);
  - `pause_persists` (`pause()` → `snapshot().paused()`; after `restart` still paused; `recording_part` saw `on_paused` once; resuming is Task 5's `dev_resume_bus_clears_pause`);
  - `finish_turn_reports_commit_and_rollback` (`recording_part` sees `finish_turn(true)` after a committed command and `finish_turn(false)` after one run with `fail_next_commit`);
  - `hook_store_failure_between_writes_rolls_back_turn` (round 3 #1, round 4 #11; uses `RecordingPart`'s failpoint, not a store failpoint: `recording_part().fail_after_write("on_paused")`, then `pause()`: the reply is `Overloaded` "storage unavailable"; `snapshot().paused()` is false, also after `restart`; the `recording` window holds 0, so the hook's first write rolled back with the handler's own; `finish_turn(false)`; no `PublishSnapshot` ran (the snapshot `Arc` is the same pointer). Then a second `pause()` succeeds: `snapshot().paused()` is true, also after `restart`; `recording_part` saw `on_paused` a second time, followed by `finish_turn(true)`; the window still holds 0, since the one-shot failpoint is spent and the hook writes nothing without it);
  - `hook_keep_refusal_still_rolls_back` (round 4 #1: `recording_part().keep_after_write("on_paused", e)`, then `pause()`: the reply is `e`; `snapshot().paused()` is false; the `recording` window holds 0; `finish_turn(false)`; the snapshot `Arc` is the same pointer. A hook's `Keep` never commits);
  - `wake_final_drain_refusal_rolls_back_tick` (round 3 #1, round 4 #11: `hold_ticks().await`; `wakes_stub().finish("w1", Acked)`; `recording_part().fail_after_write("on_wake_final")`; `tick()`: `recording_part` saw `on_wake_final(w1)` and then `finish_turn(false)`, and the `recording` window holds 0; the next `tick()` reports `w1` again and commits: `wake_finals()` lists `w1` twice (rolled-back turn included), followed by `finish_turn(true)`; the window still holds 0; a third `tick()` reports nothing, so StubWakes' report was applied once);
  - `poison_checked_on_every_turn_path` (round 4 #1; `hold_ticks().await` first. Each case arms `recording_part().poison_in(hook)` once: (a) a command: `poison_in("on_paused")`, `pause()` → `Overloaded` "storage unavailable" although the handler returned `Ok`; not paused; `recording` window 0; `finish_turn(false)`. (b) `Tick`: `poison_in("on_tick")`, `tick()` → `finish_turn(false)`, window 0; the next `tick()` commits. (c) an internal report: `poison_in("on_action_ended")`, `probe_ended("p0")` → `finish_turn(false)`, `probe-ended:p0` holds 0; `tick()` re-runs it and it commits: `probe-ended:p0` holds 1. (d) the serve path: `poison_in("on_served")`, `serve` on a seeded session → `Overloaded`, and `serves_actions(conn)` stays false);
  - `internal_report_kept_and_retried_until_commit` (round 4 #2: `hold_ticks().await`; `recording_part().fail_after_write("on_action_ended")`; `probe_ended("p1")`: `recording_part` saw `on_action_ended(p1)` then `finish_turn(false)`; the `recording` window and `probe-ended:p1` hold 0. `tick()`: the kept report runs first, in its own turn: `on_action_ended(p1)` a second time, then `finish_turn(true)`; `probe-ended:p1` holds 1, the `recording` window 0. A second `probe_ended("p1")` after the commit adds no `on_action_ended` call and the window still holds 1 (the duplicate is a no-op by ID). A further `tick()` re-runs nothing: `on_action_ended(p1)` appears exactly twice. Commit-failure path: `fail_next_commit`, `probe_ended("p2")` → `probe-ended:p2` holds 0; `tick()` → 1. Begin-failure path (round 5): `fail_next_begin`, `probe_ended("p4")` → no `on_action_ended(p4)` call (the handler never ran), `finish_turn(false)`, `probe-ended:p4` holds 0; `tick()` → `on_action_ended(p4)` once, `finish_turn(true)`, `probe-ended:p4` holds 1. Without a `tick()` the report waits: after `fail_after_write("on_action_ended")` and `probe_ended("p3")`, a real 300 ms sleep runs no retry: `on_action_ended(p3)` appears once);
  - `conn_close_kept_and_retried_until_session_gone` (round 5, round 6: `hold_ticks().await`; a seeded session `S` on connection `c` serves `notificationActions: true`; `recording_part().fail_after_write("on_conn_closed")`; `t0 = clock().now()`; `S.close().await`: `recording_part` saw `on_conn_closed(c)` then `finish_turn(false)`, and the `recording` window holds 0. `clock().advance(100 ms)`. `tick()`: the kept close runs first, in its own turn: `on_conn_closed(c)` a second time, then `finish_turn(true)`; `recording_part().closes()` holds two entries for `c`, both with `closed_at == t0`, the second with `ctx.now == t0 + 100 ms` (the retry passes the first arrival's time, not its own); in the same `tick()`'s `on_tick`, `ctx.sessions.info(c)` is absent. A further `tick()` re-runs nothing: `on_conn_closed(c)` appears exactly twice);
  - `rolled_back_close_conn_not_returned_by_lookups` (round 6: `hold_ticks().await`; participant `P` has two seeded connections, `c` and `c2` (`seeded_session` twice with the same key), each serving entry `e` version 1 and `notificationActions: true`; `recording_part().fail_after_write("on_conn_closed")`; close `c`: the turn rolls back (`finish_turn(false)`, window 0). Before any retry, `pause()`: inside `on_paused`, `ctx.sessions.info(c)` is still present (the cleanup has not committed) and `is_dead(c)` is true, but `conns_of(P) == [c2]`, `serves_entry(c, e, 1)` and `serves_actions(c)` are false, and `serves_entry(c2, e, 1)` and `serves_actions(c2)` are true. `tick()` runs the kept close first and commits it; in the same `tick()`'s `on_tick`, `info(c)` is absent, `is_dead(c)` is false (the mark leaves with the session), and `conns_of(P)` is still `[c2]`);
  - `serve_stops_at_first_part_error` (`recording_part().fail_serve(e)`: the reply is `e`, no part's `on_served` ran, and `Sessions` records no served entry or `notificationActions` flag);
  - `serve_stages_flags_before_on_served` (a seeded session serves `notificationActions: true`: `recording_part` saw `on_served` and, inside it, `ctx.sessions.serves_actions(conn) == true`; the same serve under `fail_next_commit` replies `Overloaded` and leaves `serves_actions(conn) == false` afterwards);
  - `effects_run_only_after_commit` (with a seeded session open, `probe(1, None)`: the session's `grantsChanged` arrives only after the reply; with `fail_next_commit` the same command produces neither, and the snapshot `Arc` is the same pointer as before);
  - `token_bucket_refill` (capacity 1_000 at 100/s: 1_000 takes pass, the next fails with retry ≈ 10 ms; after `clock().advance(10ms)` one more passes);
  - `rolling_window_true_max` (limit 10/h, weight 1: 10 at t=0 pass, the 11th at t=59 min fails with `retryAfterMs` = 60_000, at t=60 min it passes);
  - `rolling_window_weighted` (limit 64 MiB: 60 MiB then 5 MiB → the second is refused; 4 MiB passes);
  - `window_clock_ignores_wall_jumps_while_running` (record 10 at t=0; `jump_wall(+2h)`: the 11th is still refused; `jump_wall(-3h)`: an entry recorded now is not counted as younger than the first ten when they age out at t=60 min of monotonic time);
  - `window_clock_never_runs_backwards_across_restart` (`on_disk`; record at high water H; `jump_wall(-1h)`; `restart`: `wnow_ms` ≥ H);
  - `admit_and_host_call_for_unknown_invocation_refused` (FakeBackend scripted with `Admit` for an invocation ID the router never started → `AdmitRefusal::Ineligible`; a `CallWithTicket` → `not-permitted`; both answered by the actor through `RouterHostCalls`);
  - `seeded_session_primary_flag` (`seeded_session(p, false, k)`: inside the next hook `recording_part` sees `ctx.sessions.info(conn).primary == false`; with `true`, `true`);
  - `hold_ticks_stops_automatic_ticks` (round 4 #11: let automatic ticks run for a real 250 ms, so one may be in flight; `hold_ticks().await`; then `n` = the number of `on_tick` calls in `recording_part().calls()`; a real 300 ms sleep: still `n`; `tick()`: exactly `n + 1`);
  - `grantee_to_id` (`owner/x` → `GranteeId::Automation("x")`, `com.a` → `Participant`);
  - `stub_arms_answer` (`Session::publish` on a seeded session → `not-permitted` "not in this build"; the test is deleted by 07b Task 3).
- [ ] **Step 2:** `cargo test -p bkbus-core --features testing --test actor` → fails.
- [ ] **Step 3:** implement. Actor loop: `select!` over the command channel (which also carries `Admit`, `HostCall` and `Ended` from `RouterHostCalls` and spawned tasks, and `*Prepared` from the preparation pool) and a 100 ms `Tick` interval (skipped while `HoldTicks` is set). Every turn, on every path (commands, `Tick`, `Admit`, `HostCall`, `Ended`, the prepare results, `Probe`, `ProbeEnded`, `Shutdown` and the start turn), runs through **one** function, `run_turn`, so no path commits without the checks below. `run_turn`: read `now`, `now_ms`, `wnow_ms` once; open `store.write` (a failure to open, i.e. `BEGIN IMMEDIATE` returning an error or `fail_next_begin`, is path 5 below: the handler never runs); build `RouterCtx`; run the handler, which returns `TurnResult<T>`. The handler calls every hook through the router's part-calling helpers, with `?` (each returns `TurnResult`, Interfaces), and after each part call drains `wake_finals` into `RouterPart::on_wake_final` of every part, also with `?`. The helpers and the drain pass every hook result through `Refusal::into_discard`, so the first `Refusal` from a hook or from the drain becomes the handler's result as a `Discard`, whatever variant the hook returned (hooks never keep, round 4 #1). Only a `Keep` the handler itself returns (`.keep()?` on a `BusError`, or its own `Err(Refusal::Keep(e))`) stays a `Keep`. Then `run_turn` decides, in this order:
  1. **Poison first.** If `ctx.poison` was called during the turn, the outcome is `Discard(Overloaded "storage unavailable")`, whatever the handler returned (`Ok`, `Keep` or `Discard`).
  2. `Ok(v)` or the handler's own `Err(Refusal::Keep(e))`: the `store.write` closure returns `Ok`, the transaction commits; `Sessions` applies its stage; every part gets `finish_turn(true)`; `Effects` run in order; the reply is `Ok(v)` or `Err(e)`.
  3. `Err(Refusal::Discard(e))`: the closure keeps `e` aside and returns `Err` (any `StoreError`), so the transaction rolls back; the reply is `e`.
  4. A failed commit (`fail_next_commit`, or SQLite): the reply is `Overloaded` "storage unavailable".
  5. The transaction failed to open (`BEGIN IMMEDIATE`, round 5): nothing ran; the reply is `Overloaded` "storage unavailable".
  On every rollback path (1, 3, 4, 5) `Effects` are dropped, the `StateCow` is reset to the pre-turn `Arc`, `Sessions` drops its stage, and every part gets `finish_turn(false)`, so nothing any part staged in the turn survives. A store `Conflict` that means a contract conflict is mapped to its `ErrorCode` by the handler before `?`; any other `StoreError` reaching `?` becomes `Discard(Overloaded)` through `From<StoreError>`.
  - **Internal reports are kept and retried** (00 "Command outcomes", round 4 #2, round 5). A command with `is_internal_report()` (`Ended`, `ProbeEnded`, `Close`, and 07b's `CompileDone`) has no caller waiting on its outcome. Before the first turn of a `Close`, the actor stamps it and marks its connection dead (below). The handler takes it by reference, so after a rollback (any of 1, 3, 4, 5: every failure of `store.write`, opening `BEGIN IMMEDIATE` included) the actor still owns it and appends it to `kept: VecDeque<Command>`. At each `Tick` (automatic or `TestNode::tick`), before the Tick's own turn, the actor runs each kept report again, in arrival order, each in its own `run_turn`; one that commits leaves `kept`, one that rolls back again stays for the next `Tick`. `HoldTicks` stops the retries with the automatic ticks. Duplicate protection is the handler's: a report for an ID whose record is already gone commits as a no-op (07a's `Ended` stub writes nothing; `ProbeEnded` checks its window; `Close` finds no session for its connection ID; 07b's `Ended` finds no invocation record, and its `CompileDone` finds no staged outstanding attempt with its attempt ID). `kept` holds at most one report per invocation, connection or job in flight. It is in memory: a restart drops it with the in-memory invocation records it refers to, and start reconciliation covers the persisted state. A prepare result that answers a waiting caller (`RegisterPrepared`, `ProposePrepared`, `DecidePrepared`) is not kept: its rollback is the caller's reply, and the caller may call again.
  - `serve` runs 00's three steps: `on_serve` on each part in order (the first `Err` is the reply; parts return validation failures with `.discard()`); `ctx.sessions.stage_serve(conn, entries, notification_actions)`; `on_served` on each part in order. `ack` runs the `on_ack` chain until the first `Ok(true)` (an unclaimed ack returns `Ok(())` and does nothing, B.2); `close` (`Command::Close { conn, closed_at: Option<Instant> }`, round 5) is an internal report keyed by connection ID: `Session::close` sends it with `closed_at: None` and returns after its first turn, whatever the outcome. When the actor takes a `Close` off the channel, before its first turn (round 6): it sets `closed_at = Some(clock.now())`, and calls `sessions.mark_dead(conn)`. The dead mark is outside the stage: a rollback does not clear it, and from then on `conns_of`, `serves_entry` and `serves_actions` skip the connection (`info(conn)` still returns its record, and `is_dead(conn)` is true). The kept copy carries the stamped `closed_at`, so every retry passes the first arrival's time. The handler does nothing and commits when `ctx.sessions` no longer holds `conn` (a committed close already removed it); otherwise it stages the connection's removal and calls `on_conn_closed(ctx, conn, closed_at)` with `?`. A rolled-back close restores the session record with the stage but not its routing (the mark stays), so the actor keeps the command and re-runs it at each `Tick` until a turn removes the session; the commit that removes the session drops its dead mark with it. `Tick` runs grant expiry (added in Task 6: `grants_expired(now_ms)`, and `next_grant_expiry` to skip work) and window pruning (`window_prune` before `wnow - 60 min`), then `RouterPart::on_tick`; a `Refusal` there rolls the Tick turn back, and the next Tick tries again. It does not expire notifications or action records: that is 07c's `on_tick` (`expire_notifications`). `load.rs` rebuilds the snapshot from the store at start and, in one start turn, calls `reconcile_at_start` on each part in the part order, draining `wake_finals` into every part's `on_wake_final` after each part's call, so the finals 09 reports at start reach 07c before 07c's own reconciliation runs. A `Refusal` in the start turn rolls it back and `Node::start` fails with that error.
- [ ] **Step 4:** pass, clippy clean. **Step 5:** commit `07a: router actor skeleton, limits, clock, identity`.

### Task 2: requests, request keys, dispositions, Pending view

**Files:** `router/requests.rs`, test `tests/requests.rs` (pure functions over a `NodeSnapshot` built with `snapshot::testing::SnapshotBuilder`, no actor).

**Interfaces (produces):**
```rust
pub(crate) enum DerivedRequest { Subscription { listener_id: String, topic: String, view: String, fields: Option<Vec<String>>, band: Option<Band>, reason: Option<String> }, Explicit(Request) }   // reason stored as the request row's `submitted_reason` (04), which the consent row, both rechecks and the grant read (test `submitted_reason_survives_restart_and_state_change`, in Task 5's `approval.rs`: a subscription seeded with reason "Notice mail"; reopen the store; its target goes missing and comes back; approve: the owner row and the written grant both carry "Notice mail")
pub(crate) enum RequestDisposition { Implicit, Pending, WaitingObject, Forbidden, Declined, AutoApproved /* never in v1 */ }
pub(crate) struct OwnObjects { pub topics: BTreeSet<String>, pub entries: BTreeSet<String> }   // full names, from the ValidatedManifest or ValidatedAutomation being installed
pub(crate) fn derive_requests(s: &NodeSnapshot, grantee: &Grantee, own: &OwnObjects /* the incoming manifest's or draft's own topics and entries, complete: the ownership rule uses these, never the installed ones */, subs: &[(String /* listener ID */, bkbus_proto::Subscription)], explicit: &[Request], declined: &dyn Fn(&str) -> bool) -> Vec<(DerivedRequest, RequestDisposition)>;   // from the submitted subscriptions with their listener IDs (an automation's is its ID), carrying `band` and `reason`, before storage; proposal, `automation check` (10a) and the rechecks all derive this way
pub(crate) fn reevaluate_waiting(ctx: &mut RouterCtx, object: &str) -> TurnResult<()>;   // every grantee's requests naming `object`, in the caller's transaction
pub(crate) fn pending_view(s: &NodeSnapshot, grantee: &Grantee) -> Vec<Pending>;   // what grants() and register return
pub(crate) fn listener_statuses(s: &NodeSnapshot, grantee: &Grantee) -> Vec<ListenerStatus>;
```
Rules:
- A subscription to the grantee's own topic is `Implicit`, and so are an explicit `trigger` request on the grantee's own dispatch topic and an explicit `wake` request on the grantee's own entry, including topics and entries declared in the incoming manifest or draft (§11.1 implicit rights); the ownership rule runs before any counting, at registration as at proposal; registration derives once, against the incoming manifest's own topics and entries, counts that result for the cap (step 7) and stores the same dispositions (step 11) (Task 4's tests `own_wake_request_not_counted`: a participant with 64 foreign requests and a `wake` request on an entry its new manifest declares for the first time registers; `dropped_own_entry_wake_counts`: the same request on an entry the new manifest drops counts as foreign, so 65 are refused).
- Another publisher's topic: the capability comes from its mode (dispatch → `observe`; collect and pipe → `Forbidden`, reason "M4/M5"). `Pending` if the policy permits it, `Forbidden` if not, `WaitingObject` if the topic does not exist.
- `trigger`, `wake` and `notify` requests are judged the same way (`wake` against the entry's `wakeableBy`). `export` and `import` → `invalid-manifest` at register (§11.1).
- `Pending` shows `Pending`, `WaitingObject` and `Forbidden` identically, in the shape the participant wrote (§11.3, Appendix C `Pending`). A declined request (participants) is remembered for 30 days per `request_key` and not re-offered.
- **Target-driven re-evaluation (#3).** When a topic or entry appears, changes version or is removed, `reevaluate_waiting(ctx, object)` recomputes, through `reopen_request`, the disposition of every stored **open, deferred or declined** request naming it (`requests_naming(object)`, which returns `pending`, `waiting-object`, `forbidden`, `deferred` and `declined` rows, never `approved` or `review`: an approved request whose grant still covers it, after a narrowing's revision for instance, keeps `Approved` and no slot; test `narrowing_keeps_approved_request`), for every grantee, in the same transaction (`set_request_state`): `WaitingObject` → `Pending` or `Forbidden` when it appears; back to `WaitingObject` when it is removed. The participant's `Pending` view does not change (it cannot tell them apart); `dev_requests` shows the new state at once.

- [ ] **Step 1: tests:**
  - `own_topic_subscription_is_implicit`;
  - `missing_topic_waits_and_looks_pending`;
  - `forbidden_view_looks_pending_to_participant` (`pending_view` returns the same `Pending::Subscription` for a forbidden request and an open one);
  - `request_key_sorts_fields` (`["b","a"]` and `["a","b"]` → same key);
  - `request_key_differs_by_fields`;
  - `declined_not_reoffered_for_30_days` (advance 30 days + 1 ms and run Tick: offered again; Tick's decline expiry is Task 6's, and its restart case is Task 6's `decline_expiry_across_restart`);
  - `waiting_request_becomes_pending_when_topic_appears` (grantee A waits on B's topic; `reevaluate_waiting` after B's topic is added → `Pending`; if B's policy forbids the view → `Forbidden`);
  - `removed_topic_sends_request_back_to_waiting`;
  - `export_request_rejected` (`InvalidManifest`).
- [ ] **Steps 2–5:** run (fail), implement, run (pass), commit `07a: requests and request keys`.

### Task 3: grant records, contract check, wake shares

**Files:** `router/consent.rs` (grant building, `contract_check`, `share_for`, `wake_allocation`), test `tests/consent.rs` (over `SnapshotBuilder` and an in-memory store transaction).

**Interfaces (produces):**
```rust
pub(crate) fn build_grant(s: &NodeSnapshot, grantee: &Grantee, req: &DerivedRequest, wake_share: Option<u32> /* from wake_allocation */,
    approval_id: &str, approved_for_version: &str, now_ms: i64) -> Result<GrantRow, BusError>;   // `s` is the turn's staged state (ctx.state), so topics installed earlier in the same turn are the ones recorded
pub(crate) fn contract_check(grant: &GrantView, current: &ContractRef) -> Coverage;
pub(crate) fn write_revision(ctx: &mut RouterCtx, grant: &GrantView, current: &ContractRef, wake_share: Option<u32>, reason: &str) -> TurnResult<()>;  // revision + 1, same originalApprovalId
pub fn share_for(max_per_hour: u32, n: u32) -> u32;
pub(crate) fn wake_allocation(now_ms: i64 /* the turn's wall time: grants with expiresAt ≤ now_ms are not counted */, existing: &[GrantView], removed: &BTreeSet<String>, max_per_hour: u32, approving: &[Grantee]) -> BTreeMap<String /* grantee */, u32>;
pub(crate) fn write_allocation(ctx: &mut RouterCtx, participant: &str, entry: &str, alloc: &BTreeMap<String, u32>) -> TurnResult<()>;  // a revision for each surviving grant whose share it lowers
```
`wake_allocation` is the one share computation; it counts only unexpired grants, with the authorization cutoff (`expiresAt` absent or `> now_ms`, the turn's wall time), in the displayed and the committed allocation alike, so a grant past its expiry that Tick has not yet deleted lowers no share (test `approval_at_expiry_before_tick_gets_full_share`: the sole holder expires, the owner approves a new waker before Tick → its share is the entry's whole limit). It (00 "Approval binding", "Wake shares are computed for the whole decision"). It works on the decision's **projected grant set** (round 3 #3): the entry's existing `wake` grants (suspended ones included) minus those whose IDs are in `removed` (the grants this decision deletes: an activating automation member's grants that no row of its new version uses, Task 7), plus the grantees approving a `wake` row on the entry in this decision. It returns the share of every grantee in that set, and no entry for a removed grant's grantee unless it is also approving:
- `n` = the number of distinct grantees in the projected grant set, after removals: the grantees of the surviving grants and the approving ones, each counted once (00 "Row state and missing targets", round 4 #3); `f = share_for(maxPerHour, n)`; when `n` is 0 (the projected set is empty, for instance the only grant has expired before Tick and the entry narrows) the allocation is the empty map and `share_for` is not called (test `narrowing_after_sole_grant_expired`: the narrowing installs and writes no revision);
- a grantee without a surviving grant gets `f`;
- a grantee with a surviving grant gets `min(its current share, f)`: a share is never raised, by a decision, a narrowing, a removal or anything else (§13.7);
- owner-set limits: the slice has no method that sets one; when the Owner UI plan adds them, such a share is kept, capped at `maxPerHour`.
Uses: the `wakeShares` a row shows and the recomputation at decision time (Task 5, Task 7), both with the same `removed` set; the shares `build_grant` and `write_allocation` write (approval and `seed_grant`, which passes an empty `removed`); a narrowing calls it with `approving = []`, an empty `removed` and the new `maxPerHour`, so it lowers a share only where the formula is lower. Revocation, suspension and expiry never call it.
`build_grant` fills every §11.2 field:
- `schemaVersion`; `viewFields` (the effective field set, sorted); `fieldSchemaHashes` (`CompiledSchema::field_hashes` restricted to those fields); `payloadSchemaHash` (trigger); the topic or entry `contract_hash` it was approved against (00, gap #9);
- `entryContract` and `wakeLimitPerHour` (wake: this grantee's value in the decision's `wake_allocation`; the same transaction writes the others' lowered shares with `write_allocation`);
- `policySnapshot`: the fields relevant to the capability (§6.5 list), as declared, defaults kept symbolic;
- `targetStatus` (`{verified:false, provenance:"unverified"}` for slice participants, `{verified:true, provenance:"owner"}` for automations);
- `revision: 1`, `originalApprovalId`, `approvedForVersion`, `approvedAt`, `expiresAt: None`, `suspended: false`.

`contract_check(grant, current)` (one function for participant installs and automation activation, 00 "Contracts and versions"):
- a suspended grant → `Suspend(its existing reason)`: it stays suspended across versions and rollbacks until the owner reviews it (§6.5);
- topics: the same contract hash → `Covered`; any other → `Suspend("schema-version")` (M1: any change suspends, §20);
- entries: `EntryContract::change_from(grant's recorded contract)`: `Same` → `Covered`; `Narrowing` → `CoveredNewRevision` (the revision records the lowered `maxPerHour` or `activates: false`, and the share from `wake_allocation(ctx.now_ms, existing, {}, new maxPerHour, [])`, expired grants not counted; computed once per entry by the installer, and an expired grant still stored before Tick gets no narrowing revision; `contract_check` stays the coverage decision; test `narrowing_at_expiry_before_tick`: three holders of 10 of 30, one expired, the entry narrows to 20 before Tick → the two live grants keep 10 each and the expired one gets no revision); `Changed` → `Suspend("entry-contract")`.

- [ ] **Step 1: tests:**
  - `grant_record_fields_for_observe` (C.1 `task.created` view `summary`: `viewFields == ["attributes","revision","taskId","title"]`, `fieldSchemaHashes` has those 4 keys, the topic contract hash is recorded);
  - `policy_snapshot_observe_has_only_relevant_fields` (keys exactly `grantableViews.observe`, `triggerableBy`);
  - `wake_grant_records_entry_contract_and_share` (`maxPerHour` 20: the first grantee alone → 20; a second approved → both 10, the first as a revision; a third → 6 each);
  - `share_formula` (`share_for(20,2)==10`, `share_for(20,3)==6`, `share_for(2,3)==1`; §13.7);
  - `allocation_two_new_grantees` (no existing grant, approving `[a, b]`, max 20 → `{a: 10, b: 10}`; approving `[b]` alone → `{b: 20}`);
  - `allocation_lowers_existing` (x holds 20; approving `[y]` → `{x: 10, y: 10}`);
  - `allocation_never_raises` (x holds 6 and is the only grant left after two revocations, max 20; approving `[z]` → `{x: 6, z: 10}`; approving `[]` → `{x: 6}`);
  - `allocation_narrowing_lowers_only_where_lower` (x 6, z 10, max 20 → 12: `{x: 6, z: 6}`; max 20 → 18 instead: `{x: 6, z: 9}`);
  - `allocation_uses_projected_set` (round 3 #3: x holds 20, the only grant, max 20; `removed = {x's grant}`, approving `[y]` → `{y: 20}`, no entry for x; x 10 and z 10, `removed = {x's grant}`, approving `[]` → `{z: 10}`, never raised);
  - `contract_check_topic_same_hash_covered`, `contract_check_topic_new_version_suspends`;
  - `contract_check_entry_narrowing_new_revision` (lower `maxPerHour`: revision 2, same `originalApprovalId`, share from the allocation with `approving = []`);
  - `contract_check_entry_doc_change_suspends`;
  - `suspended_grant_stays_suspended_on_covered_version` (suspended for `removed`, re-declared with the same contract → still `Suspend("removed")`).
- [ ] **Steps 2–5**, commit `07a: grant records, contract check, wake shares`.

### Task 4: preparation boundary; register, unregister, setEnabled

**Files:** `router/prepare.rs`, `router/register.rs`, `testing.rs` (`participant`, `seed_grant`), `node.rs` (`open_session`), test `tests/register.rs`.

**Interfaces (produces):** the handlers behind `Session::register/unregister/set_enabled/grants` (00), `pub fn decode_files` (re-exported as `bkbus_core::decode_files`), and `pub(crate) fn install_topics(ctx, publisher: &Grantee, topics: &[ValidatedTopic]) -> TurnResult<()>` and `install_entries(ctx, participant, entries: &[ValidatedEntry]) -> TurnResult<()>`, shared with automation activation (Task 7). `install_topics` also owns example changes (§6.2: examples may change under the same schema version, never affect grants, and appear in the audit log): a topic whose `examples` differ from the stored ones of its previous active version, compared independently of the contract hash, gets them stored and audits `topic.examples-changed {topic, schemaVersion, publisher}` in the install transaction, for participants and automations alike (tests `example_only_edit_audited`: same schema version, new examples → one audit row naming the topic, grants and their revisions untouched; `version_bump_with_new_examples_audited`: schema and examples both change → the examples audit row as well as the version change). Both own the restoration rule for a returning (removed) topic or entry, so registration and activation apply it alike: overdue `removed` grants are deleted before reactivation, timely ones have `suspended_until_ms` cleared and stay suspended for review (tests `automation_restores_topic_in_time`, `automation_restores_topic_late`).

**`register(session, RegisterParams)`** runs in three steps (00 "Actor work boundary"):

*Turn A (actor, `Command::Register`), its own committed transaction (the refusal kind of each step in brackets):*
1. Only the primary component may call it (`NotPermitted`, `.discard()`: nothing written yet). Allowed while paused or inactive (§5.4).
2. Size before decoding: the manifest at most `limits.manifest_bytes` serialized (256 KiB by default, owner-configurable, §13.7; `limits.manifest()` carries it, with the topic and entry counts, to `validate_manifest` and `validate_automation`, so a raised limit is honoured at both checks), the bundle's base64 text at most `ceil(limits.bundle.max_compressed / 3) × 4` (`InvalidBundle`, `.discard()`: B.4 gives `invalid-bundle` for a bundle that is too large, the same code `Bundle::from_zip` returns for an archive that fits the base64 bound but not the decoded one; `TooLarge` is the manifest's).
3. Charge `register-bytes:<participant>` with weight = manifest bytes + bundle text bytes, **committed even if the rest fails**. Over 64 MiB in the window → `RateLimited` (`.keep()`; the refused check records nothing).
4. `manifest.id` must first be present, a string and pass `ParticipantId` (else `InvalidManifest`, `.keep()`: Appendix B.4 assigns a malformed manifest `invalid-manifest`; test `malformed_manifest_id_is_invalid_manifest`: missing, numeric and ungrammatical IDs), and then equal `Session::participant()`, else `IdentityMismatch` (`.keep()`: the step 3 charge commits). Nothing has derived a topic name, namespace or path from it yet.
5. Calls are serialized per participant (§5.4): a second `register` from the same participant waits in a per-participant FIFO until the first's turn C has run.
6. `Effect::Prepare(PrepareJob::Register { participant, manifest, bundle_b64 })`.

*Preparation (outside the actor, `prepare.rs`, at most `prepare_concurrency` = 2 jobs at once, FIFO beyond):* with `bundle_b64` present, base64-decode and `Bundle::from_zip(bytes, &limits.bundle)` (§9.5 limits as configured); with it absent (Appendix B: `register({ manifest })`), `Bundle::default()`, whose hash is §5.4's empty-bundle hash (test `register_without_bundle`: a manifest with inline schemas through `Session::register` → registered, content hash over the empty bundle); `validate_manifest(manifest, bundle, &limits.manifest())` (03, schemas compiled). A non-empty `listeners` → `InvalidManifest` ("hosted participant listeners arrive in M2", gap #5). The result goes back as `Command::RegisterPrepared`.

*Turn C (actor, `Command::RegisterPrepared`), one transaction; re-check everything preparation assumed. Every refusal here (and a preparation error carried in the result) is `.discard()`: Turn C writes nothing, and the Turn A charge is already committed.*
1. The session is still open and the participant still bound and not removed; otherwise drop the result (the caller gets `not-paired`).
2. Label active with the same content hash → no-op: return the current state; no `register:` window charge (§5.4).
3. Apply the 10/h window `register:<participant>` (`RateLimited`).
4. Label already recorded with a different hash → `ImmutableVersion`. A recorded, non-active (label, hash) is a rollback, M2 → `InvalidManifest` (gap #11).
5. Topics, against `topic_versions` (with full contract hashes): the mode never changes (also across removal); the same `schemaVersion` with a **different contract hash** → `SchemaVersionConflict` (04's `put_topic_version` returns `Conflict`, mapped here); every version **transition**, a declared `schemaVersion` other than the active one, needs a `schemaVersion` above the highest ever recorded, even when that version's contract is recorded and identical (so v1 → v2 → the exact v1 under a fresh label is `SchemaVersionConflict`: rollback is M2, gap #11); only the active version may repeat, with the same contract; so does a topic re-declared after removal (no active version, recorded history), **even with an identical contract**, since §6.5's increase holds "also across removal" (rollback is M2, gap #11). This check lives in the one topic-install path that registration and automation activation share. Tests `redeclared_topic_needs_higher_version` (v1 → dropped → the identical v1 under a fresh label → `schema-version-conflict`; v2 → installed) and `live_version_cannot_roll_back` (v1 → v2 active → the identical v1 under a fresh label → `schema-version-conflict`; v2 again under a fresh label → accepted).
6. Entries, against `entry_versions` (with `EntryContract` and contract hash): `change_from` the active (or last removed) contract: `Same` → unchanged; `Narrowing` with the same version → allowed; `Changed` → the version must be above the highest ever recorded, else `SchemaVersionConflict` (B.4 −32025; 00 "Contracts and versions"; `immutable-version` is only for manifest labels).
7. Counts: topics and entries are checked by `validate_manifest` against `limits.manifest()` (configured, default 64 and 32). Requests: `derive_requests` once, here, against the incoming manifest's `OwnObjects` (Task 2); each derived request that needs consent (not `Implicit`) is then resolved against the participant's carried grants (a suspended one included) and stored declines, and the requests that would be **open** after the install, plus those that would be `Deferred`, count: the cap is on pending rows (§13.7, spec-gaps #74), ≤ `limits.pending_per_grantee` (`InvalidManifest`). "Open" is one predicate, `RequestState::is_open()` (04: `Pending`, `WaitingObject`, `Forbidden`, `Review`), used by registration, proposal admission, `reopen_request`, promotion and listing alike (test `reregister_at_cap_counts_review`: 63 pending and one `Review` request, re-registered with one more request → refused). Tests `own_wake_request_not_counted`, `dropped_own_entry_wake_counts` (Task 2's cases) and `carried_grants_not_counted` (64 approved requests kept plus one new request → registers, one pending row) run here, through `Session::register`.
8. Name: a `name` different from the approved display name is stored with `set_pending_name` (rename row, Task 5); `ParticipantView.approved_name` does not change. A `name` equal to the approved one clears any pending name (`set_pending_name(id, None)`), so a reverted rename leaves no row to approve (test `reverted_name_clears_pending_rename`: `Notes`, `Journal`, `Notes` → no rename row).
9. `launch`: stored with `set_launch_target` as an **unapproved** launch target (00 slice rule, #16); a changed `launch` replaces the stored unapproved one. Never refused for being present.
10. Install: `put_manifest_version`, `set_active_manifest`; `put_bundle` (idempotent); `install_topics` (`upsert_topic`, `put_topic_version`) and `install_entries` (`upsert_entry`, `put_entry_contract`, which also records a narrowing under the same version):
    - a new active topic version: for every grant on the topic, `contract_check` (Task 3), and suspend or carry over, with `on_grants_changed(Suspended(reason))` or `on_grants_changed(Carried)` for each; call `on_topic_version`, which 07b uses to discard queued events of the superseded version (recorded as drops);
    - an entry whose contract changed: **first** call `on_contract_change(participant, entry)` (09 finals affected held and re-offer-pending wakes as `ContractChanged` and releases their keys), **then** suspend or revise its `wake` grants per `contract_check` (`on_grants_changed` for each; a narrowing's revision takes its share from `wake_allocation(ctx.now_ms, existing, {}, new maxPerHour, [])`). This order is fixed (00 "Contract changes come first", round 3 #10): the later `on_grants_changed(Suspended("entry-contract"))` finds nothing left to final for those wakes;
    - dropped topics and entries: `active_version = NULL`, `removed_at`; for a dropped entry call `on_contract_change` first, as above; then suspend the grants others hold on them for 30 days (reason `removed`, `on_grants_changed(Suspended)` for each); for a dropped topic call `on_topic_version(topic, None)`. Re-declared within 30 days: restored only as *suspended for owner review*, never active (gap #16), its `suspended_until_ms` cleared so Tick never deletes it while it awaits review. Re-declared after the 30 days: the overdue `removed` grants on it are deleted in the same transaction, **before** the target is reactivated (as Tick would have), and each grantee's surviving request leaves `Approved` through `reopen_request`, which decides the state (`Declined` while a decline is live; else re-resolved against the re-declared target, policy and version; `Deferred` past the cap; test `late_restore_with_live_decline`, in both orders: a request declined while its target was absent stays `Declined`). When Tick deletes the grant first, `reopen_request` decides the request's state (`Declined` while a decline is live, `WaitingObject` while the target is absent, `Deferred` at the cap), and on the target's return `reevaluate_waiting` re-evaluates it through `reopen_request` under the same decline and capacity rules (tests `timely_restore_keeps_grant_for_review`; `late_restore_deletes_overdue_grants`, in both orders, Tick first and re-declaration first: the original grantee sees its grant gone and its request open against the new contract). Mode and highest version are remembered permanently;
    - before release, the old and new bundles' path → file-hash maps are compared and `manifest.installed` (step 12) carries `changedFiles: {added, changed, removed}` (sorted paths; §12.4 "changed files"; test `install_audit_lists_changed_files`); then the previous active bundle is released with `release_bundle(hash)`, which deletes the row only if `bundle_referenced(hash)` is false (no participant's active manifest version and no active or proposed automation version uses it).
11. Replace the participant's request set atomically with step 7's derivation (no second derivation; `Implicit` requests are not stored): request rows whose key the new manifest no longer derives are deleted, but their `request_declines` stay until they expire (§11.3: 30 days whatever the manifest version; test `dropped_and_readded_decline_still_suppressed`: a declined `wake` dropped in one manifest and added back in the next is not offered); revoke the grants the participant holds that no request of the new version uses, with the revocation's "request returns to `Pending`" skipped because no request remains (test `dropped_request_not_reoffered`: an approved `wake` dropped from the manifest leaves no row in `dev_requests`) (Task 6's `revoke`, kind `Revoked`, no decline); store the requests; `reevaluate_waiting` for every topic and entry that appeared, changed or was removed.
12. Audit `manifest.installed {participant, label, contentHash, bundleHash, changedFiles}` (`changedFiles` from step 10). Queue `GrantsChanged` for the participant and for every grantee whose grants changed, and `PublishSnapshot`.

**`unregister`:** remove the participant's topics (mode and highest version kept), entries, KV namespace, requests and the grants it holds; for each of its entries call `on_contract_change` first, then suspend for 30 days the grants others hold on its topics and entries (`on_grants_changed` for each) and call `on_topic_version(_, None)` for each topic; `on_grantee_blocked` and `on_target_inactive`; capture its active bundle hash and, after marking it removed, `release_bundle(hash)` in the same transaction (tests `unregister_releases_last_bundle_reference`, `unregister_keeps_shared_bundle`); then registration steps 11 and 12's effects for every removed topic and entry (`reevaluate_waiting`, `GrantsChanged` queued for every grantee whose grants changed; test `unregister_reevaluates_and_notifies`: another grantee's pending request on a removed topic is stored `WaitingObject`, and a connected holder of a suspended grant receives `grantsChanged` after commit); retire its component keys (`on_key_retired` for each); queue `CloseConn` for its sessions (`not-paired` afterwards); keep the binding 30 days (`removed_at_ms`).

**`setEnabled(false)`:** set `enabled_by_participant = false`; call `on_grantee_blocked` (07b discards the queued events of listeners whose grantee is this participant, none in the slice; 09 discards its held wakes) and `on_target_inactive` (refuses triggers on its topics and wakes to its entries through `authorize` step 3). Grants are kept. `setEnabled(true)` re-enables.

- [ ] **Step 1: tests:**
  - `c1_tasktray_registers_with_bundled_schemas` (fixture `conformance/fixtures/participants/tasktray/`, Appendix C.1 verbatim **with `launch`**: Ok; topics `…/task.created` and `…/task.status-changed` at v1; the entry `task.update` installed with its contract; `snapshot().participant(..).launch` is `Some` and unapproved);
  - `register_other_participant_id_identity_mismatch` (a seeded primary session for `com.bearingkind.gmailtray` registers the TaskTray manifest: `IdentityMismatch`; no topic, entry, KV namespace or request exists under either ID; the `register-bytes:com.bearingkind.gmailtray` window holds the manifest and bundle bytes, also after `restart`, so the `Keep` refusal committed the charge; the stub is replaced by 08, which re-runs it over the wire);
  - `byte_budget_charged_before_decoding` (a 2.5 MiB undecodable base64 bundle, under the 2 796 204-byte text cap: refused in preparation with `InvalidBundle`, and the window holds its bytes plus the manifest's; repeated until the 64 MiB budget refuses with `RateLimited` before preparation runs, which FakeBackend-independent counters on `prepare.rs` show; a bundle text over the cap is `InvalidBundle` and charges nothing);
  - `same_label_same_hash_is_noop_and_free` (11 identical registrations within an hour all succeed);
  - `eleventh_change_in_hour_rate_limited`;
  - `same_label_other_hash_immutable`;
  - `same_topic_version_other_contract_conflict` (only `doc` of `task.created` changes, `schemaVersion` kept → `SchemaVersionConflict`; likewise a changed view or policy);
  - `mode_change_rejected`, `version_must_increase`;
  - `new_version_suspends_all_grants_on_topic` (an observe grant held by `owner/x`, written with `seed_grant` → suspended, reason `schema-version`; `recording_part` saw `on_topic_version`);
  - `entry_same_version_contract_change_conflicts` (`doc` of `task.update` changes with version 1 kept → `ErrorCode::SchemaVersionConflict`, whose `rpc_code()` is −32025; nothing installed);
  - `entry_narrowing_keeps_version_and_revises_grants` (`maxPerHour` 20 → 10, version kept: Ok; a `wake` grant written with `seed_grant` stays unsuspended, with revision 2 and share 10);
  - `entry_new_version_suspends_wake_grants` (`doc` changed with version 2: grant suspended `entry-contract`; `recording_part().calls()` has `on_contract_change(<participant>, task.update)` **before** `on_grants_changed(Suspended("entry-contract"))` for that grant; round 3 #10);
  - `dropped_entry_calls_contract_change_before_suspension` (the entry left out of a new label: `on_contract_change` comes before `on_grants_changed(Suspended("removed"))` for the `wake` grant on it);
  - `dropped_topic_suspends_others_grants_30_days`;
  - `redeclare_keeps_grants_suspended_for_review` (topics and entries; re-declaring a removed entry with a changed contract and its old version → `SchemaVersionConflict`);
  - `approved_name_kept_until_rename_confirmed` (register with a new `name`: `approved_name` unchanged, `pending_name` set);
  - `cli_component_cannot_register` (`NotPermitted`);
  - `listeners_rejected_in_m1`;
  - `register_allowed_while_paused`;
  - `rollback_leaves_nothing_visible` (with `fail_next_commit`, which skips Turn A and fails Turn C, a registration that would suspend a grant: `Overloaded` returned; snapshot `Arc` unchanged; no `grantsChanged` on any session; FakeBackend saw no `retire`/`evict`; store tables equal to before except the committed byte charge);
  - `shared_bundle_survives_other_upgrade` (two participants whose manifests use byte-identical bundles; one upgrades to a new bundle: the shared bundle row remains and the other participant's schemas still load after `restart`);
  - `unregister_closes_sessions_and_keeps_binding` (`recording_part` saw `on_key_retired` for its component key, `on_grantee_blocked`, and `on_grants_changed(Suspended("removed"))` for a grant another grantee holds on its topic);
  - `set_enabled_false_calls_blocking_hooks` (`recording_part` saw `on_grantee_blocked` and `on_target_inactive`; grants kept).
- [ ] **Steps 2–5**, commit `07a: register, unregister, setEnabled with contract checks`.

### Task 5: owner wire types; approval binding: dev_requests, dev_decide, launch and rename rows

**Files:**
- Create: `crates/bkbus-proto/src/owner.rs` (`pub mod owner` in `lib.rs`; the `Dev*` types and `Resume` behind `#[cfg(feature = "dev-approval")]`), the `bkbus-proto` feature `dev-approval = []`, `bkbus-core`'s feature `dev-approval = ["bkbus-proto/dev-approval"]`, `conformance/fixtures/owner/dev-wire.json`, test `crates/bkbus-proto/tests/owner_wire.rs`.
- Modify: `router/consent.rs` (`shown_for`, `wake_request_compatible`, `dev_requests`, `dev_decide`), `node.rs` (`dev_requests`, `dev_decide`, `dev_resume`), `testing.rs` (`approve_all`). Test `crates/bkbus-core/tests/approval.rs` (feature `dev-approval`).

**Owner wire types (00 "Owner wire types").** `owner.rs` holds 07a's part of 00's dev set, exactly as 00 writes it: `DevRequest`, `DevRequestKind`, `DevRow`, `RowState`, `ShownHashes` (`#[serde(transparent)]` over a `Value`), `DevDecision`, `DevRowDecision`, `DevDecideResult` and `Resume` (`#[serde(tag = "what")]`), every struct `#[serde(rename_all = "camelCase", deny_unknown_fields)]`, enums kebab-case. No unit defines a second copy: 07c adds `InboxEntry`, `TraceNodeInfo` and `StaleParent` to this module, 10a the non-dev owner types, 10b the `dev.*` params structs.

`conformance/fixtures/owner/dev-wire.json` is `{ "version": 1, "requests": [DevRequest…], "decision": DevDecision, "decideResult": DevDecideResult }`. `requests` holds one request of each `DevRequestKind`, and their rows together hold every `RowState` (a consent request with `open`, `suspended-for-review` and `incompatible` rows; a group with `member` set, a `version` row per member, and `open`, `waiting-object`, `forbidden` and `declined` rows; `informational` rows in the launch-target and pairing-conflict requests). Each `shown` has 00's shape for its kind, with `kind`, `rowKey` and `state` (grant, rename, launch, pairing, pairing-conflict with only those three; 08b may add fields to its two); the `waiting-object` grant row has `contractHash: null` and no `view`, `entryContract` or `wakeShares`. The values are hand-written examples with placeholder hex hashes: the file pins the wire shape, not computed hashes. 10b's CLI and 11's fixture driver read it.

**Row states.** Every row `dev_requests` lists carries its real `state`, `approvable` and `reason` (the owner channel hides nothing). The row's `approvable` flag is the **one predicate** for "approvable" everywhere below: eligibility, the coupled `wake` rows, the display projection's `approving` set and the commit (00 "Wake shares are computed for the whole decision", round 5). It is true exactly for `Open` and `SuspendedForReview` rows:
- `Open`: a `Pending` disposition (Task 2); a rename row. Approvable.
- `SuspendedForReview`: a suspended grant awaiting review that is still compatible. Approvable; approval writes a new revision (Task 6).
- `Incompatible` (§10.1, 00 "Authorization"): a `wake` request whose target entry is active and for which `wake_request_compatible` is false, whether it has a suspended grant (any suspension reason: `entry-contract`, `removed` with the entry restored, `schema-version`) or none (an explicit `entryVersions` list with no version sharing the active schema hash; test `revoked_incompatible_grant_request_stays_incompatible`: the owner revokes the suspended grant and the unchanged v1-only request is still `Incompatible`, not `Open`) (test `restored_entry_new_schema_incompatible`: the entry is removed, then re-declared with a new payload schema; the row is `Incompatible` in `dev_requests`, approval is refused, and 07b's `authorize` answers step 8). Reason "the entry's schema changed; the waker needs a new revision". Never approvable.
- `WaitingObject`, `Forbidden`: reason names the missing object or the policy. Not approvable.
- `Declined`: rows of a declined group member (Task 7). Consent declines are remembered (30 days) and not listed.
- `Informational`: launch-target rows; 08b's conflict rows. Not approvable.

`wake_request_compatible(s, grant, current_request)` is true when the request's `entryVersions` include an entry version whose schema hash equals the active version's (§10.1). Explicit `entryVersions` are compared with or without a grant; when omitted, the version the grant recorded is used at re-approval, and with no grant (a first request) the active version, which is always compatible (tests `grantless_explicit_v1_request_incompatible_with_v2`, `grantless_omitted_versions_compatible`). `current_request` is the waker's **current** request for the entry: `dev_requests` passes the row's stored request, and 07b's `authorize` (step 8 exception, which takes the turn's `now_ms`; 00 "Authorization") resolves it from `s.requests_of(waker)` before calling this function. 07a owns only this test. When the waker revises its request (re-registers with `entryVersions` naming the new version, or a new automation version), the next `dev_requests` shows the row `SuspendedForReview`.

**`shown_for(row, projection, now_ms)`** builds 00's `ShownHashes` shapes from **current** state. Every shape carries `kind`, `rowKey` and `state` (the row's `RowState` now, kebab-case; round 3 #2), so a row declined, superseded or made `WaitingObject` after display compares unequal. `projection` is the decision's projected grant set (00 "Wake shares are computed for the whole decision"): per entry, the `approving` grantees and the `removed` grant IDs passed to `wake_allocation`.
- grant row (consent and group): `{ kind: "grant", rowKey: <request key>, state, granteeVersion: <grantee's content hash>, capability, object, view?: { name, fields: { <field>: <field schema hash> } }, contractHash: <topic or entry contract hash> | null, entryContract?, policy: <the §6.5 fields relevant to the capability, as declared>, wakeShares? }`. **Missing target:** when the topic or entry has no active version (never registered, or removed), `contractHash` is `null` and `view`, `entryContract` and `wakeShares` are absent; the row's state is `WaitingObject`. Otherwise `wakeShares` = `wake_allocation(now_ms, existing wake grants on the entry, removed, maxPerHour, approving)`, with the turn's wall time, in listing, the decision's comparison and the grant writes alike (test `shown_share_stale_at_expiry`: a screen shown before the sole other holder expires is `stale` once its allocation changes at expiry). `approving` is the grantee of every `wake` row on that entry in the same request whose `approvable` flag is true (`SuspendedForReview` rows included); `removed` is empty for a consent request, and for a group the grants of every member that would activate that no row of its new version uses (Task 7). This is the **display projection**: it assumes the whole request approved (every approvable `wake` row on the entry approving, every pending member activating). `dev_requests` shows it, and `dev_decide` compares the submitted hashes against it, never against a projection of the rows as submitted (round 4 #3). A decision that passes the coupling and completeness checks below approves exactly that set, so its commit projection equals the display projection.
- rename row: `{ kind: "rename", rowKey: sha256(canonical {kind, participant, pendingName}), state, granteeVersion, approvedName, pendingName }`.
- version row: 00's shape (one per member, approvable while the member is pending, `state` as for any row; never in `AutomationStatus.rows`). Approval completeness counts it, so every member, including one that requests no grants, activates only on an approval that compared its content hash (§9.6). Tests `zero_request_member_needs_version_row` (a group of `starred-to-task` and a member with no grant rows: an approval naming every row except that member's version row → `not-permitted`, nothing written; naming every row with a wrong `granteeVersion` on it → `stale`, nothing activated; naming every row as shown → both activate) and `standalone_zero_request_proposal` (one member, no grant rows: the request has its version row only, and approving it activates the member).
- launch-target row: `{ kind: "launch", rowKey: sha256(canonical {kind, participant, launch}), state, granteeVersion, launch }`.
- pairing and conflict rows: 08b's, merged at `ext(08b)`.

**`dev_requests()`** (`Node::dev_requests`, the one merge point) returns, sorted by request ID: 08b's `Pairing` and `PairingConflict` requests (at `ext(08b)`; none before 08b), one `Consent` request per participant grantee and per **active automation** with listed rows (an active automation's rows are the requests of its installed version, stored at activation as registration step 11 stores a participant's, bound by `granteeVersion` to its installed content hash; so a grant suspended for review, for example after a widening topic version, is re-approvable through the same flow; test `active_automation_suspended_grant_reapproved`), one `AutomationGroup` request per open proposal (Task 7), one `LaunchTarget` request per participant with a stored unapproved `launch`, and one `Rename` request per participant with a `pending_name`.

**`dev_decide(DevDecision { request_id, approve, rows })`**, in one actor turn and one transaction (a group approval adds a preparation step, Task 7). **Compare first, then re-check** (00 "Row state and missing targets", round 3 #2): a row whose shown value no longer matches is `stale`, never `not-permitted`.
1. Unknown request → every named row in `stale`, nothing written. A `LaunchTarget` request → `NotPermitted` "launch approval arrives with the launch plan"; a `Pairing` or `PairingConflict` request → `NotPermitted` "decided by dev_confirm_pairing" (approve or decline; `.discard()`). A row index the request does not hold (a superseded member's row, Task 7) is `stale`.
2. For each `(index, shown)`: recompute `shown_for` with the **current display projection** (exactly as `dev_requests` would show it now, `wakeShares` assuming every coupled row approved; round 4 #3) and compare canonical forms. An approval compares the whole object; a decline compares `rowKey` and `state`. A mismatch puts the row in `stale`. Which rows the decision names plays no part in this compare, so an incomplete coupled set on an unchanged snapshot matches here and is refused by step 3, never reported `stale`.
3. Checks for an approval, after the compare and before anything is written (`NotPermitted`, `.discard()`), over the current state and the rows that matched: membership (the row still belongs to this request and, for a group, to a member still pending); eligibility (every named row is approvable; the message names the row and its state; a row's `approvable` is itself computed by resolving the stored request against the **current** target and policy, when listing and again here, first resolving the request against the current version (the named view must still be declared and every requested field must be in it; otherwise the row is `WaitingObject`, as for a missing target, with no projection to show), then with the one view predicate 07b's step 6 uses (the named view or `full` in `grantableViews` for the capability; test `suspended_grant_on_deleted_view_not_reapprovable`: v2 lists `["full"]` and no longer declares `headers` → the row is `WaitingObject`, not approvable), so a suspended `headers` grant stays re-approvable when v2 lists only `["full"]`, and is `Forbidden`, never re-approvable, when the list is empty; tests `suspended_grant_reapproved_when_still_permitted` (`["headers", "full"]` → `["full"]`), `suspended_grant_forbidden_after_policy_narrows` (→ `[]`)); **coupled `wake` rows** (an approval naming a `wake` row on an entry must name every `wake` row on that entry in the request whose `approvable` flag is true, `SuspendedForReview` rows included, else the message names the missing rows; to approve one alone, decline the others first, and the next `dev_requests` shows the new shares); group completeness (Task 7). Only then is the commit projection computed from the decision (the submitted rows are used for nothing before this point); after these checks it equals the display projection, so the shares written are the shares shown.
4. `Consent` requests: matching rows are applied (grant written with `build_grant` and its share from the decision's `wake_allocation`, the lowered existing shares written with `write_allocation`, and the request row set `Approved`; or a decline recorded for 30 days and the row set `Declined`, both with `set_request_state` in the decision's transaction, which then promotes the grantee's oldest deferred requests into the freed slots); mismatches are `stale` and write nothing. A consent request holds at most one `wake` row per entry (request keys are unique per grantee), so a stale row never leaves half an allocation written. Each applied row: audit `grant.approved` or `grant.declined`, `on_grants_changed(Carried)` where a revision replaced a suspended grant; after commit, `GrantsChanged` for the grantee and for every grantee whose share was lowered.
5. `AutomationGroup` requests: Task 7.
6. `Rename` requests: approve checks the pending name first (`NotPermitted`, `.discard()`): `bkbus_manifest::is_reserved_name` → "reserved name"; then, unless the participant has a `local_name` (which stays what is shown), the new name must not collide with another participant's or automation's shown name (`name_key_owners(&name_keys(new))`, the participant itself excluded) → "the name collides with …". Then `confirm_rename`. Decline clears it with `set_pending_name(id, None)`.
Returns `DevDecideResult { applied, stale, activated }` (`activated` is non-empty only for a group approval); the next `dev_requests` shows stale rows with the change.

**`dev_resume(what)`:** `Bus` clears the pause; `Participant` clears `suspendedByOwner` (Task 6); `Automation` enables a disabled automation (Task 7); `Listener` calls `on_resume_listener` (07b's breaker).

- [ ] **Step 1: wire tests** (`crates/bkbus-proto/tests/owner_wire.rs`):
  - `dev_wire_round_trips` (every value in the fixture: `bkbus_json::parse`, deserialize into its type, serialize, and the canonical forms are equal);
  - `dev_wire_covers_every_kind_and_state` (the fixture holds each `DevRequestKind` and each `RowState` at least once, every `shown` has `kind`, `rowKey` and a `state` equal to its row's `state`, and one grant row has `contractHash: null`);
  - `dev_wire_rejects_unknown_member` (`"extra": 1` added to a `DevRow`, a `DevDecision` and a `DevRowDecision` → each fails to deserialize);
  - `resume_tagged_by_what` (`{"what":"listener","grantee":"owner/x","listenerId":"x"}` round-trips; `{"what":"bus"}` is `Resume::Bus`).
- [ ] **Step 2: approval tests** (`crates/bkbus-core/tests/approval.rs`). The stale tests change state between `dev_requests` and `dev_decide`, then check that nothing was written for the stale row and that a second round with fresh hashes applies it:
  - `submitted_reason_survives_restart_and_state_change` (see `DerivedRequest`, Task 2: seeded with `seed_pending_subscription(.., Some("Notice mail"))`);
  - `consent_row_stale_after_entry_doc_change` (Taskflow's `agent.run` registered v1; a participant requests `wake`; `dev_requests`; Taskflow registers `agent.run` v2 with a new `doc`; `dev_decide` with the old hashes → `stale == [i]`, no grant);
  - `consent_row_stale_after_field_schema_change` (the observed topic gets v2 changing a field inside the view);
  - `consent_row_stale_after_policy_change` (`triggerableBy` changes in a new version);
  - `consent_row_stale_after_grantee_manifest_change` (the grantee registers a new label with the same request);
  - `wake_row_stale_after_other_share_change` (a second grantee's `wake` grant is approved in between, so this row's `wakeShares` differ);
  - `wake_row_shows_whole_allocation` (x holds a `wake` grant on `do.it`, `maxPerHour` 20, share 20; participant y requests it: y's row shows `wakeShares == {x: 10, y: 10}`; approving writes y's grant with 10 and x's revision 2 with 10, exactly the shown values; x's session receives `grantsChanged`);
  - `unchanged_rows_apply_alongside_stale_ones` (two rows, one target changed: `applied == [0]`, `stale == [1]`);
  - `decline_compares_row_key_and_state` (target changed in between, row still `Open`: the decline still applies; a row whose target was removed in between, now `WaitingObject`: the decline is `stale`);
  - `target_removed_after_display_is_stale` (round 3 #2: a test participant registers a manifest declaring topic `ping`; y's pending `observe` row on it is written with `seed_pending_subscription` (M1 participants cannot register `observe`); `dev_requests` shows it `Open`; the publisher re-registers under a fresh manifest label without `ping`; `dev_decide` approving with the old hashes → `stale == [i]`, **not** `NotPermitted`, no grant; the next `dev_requests` shows the row `WaitingObject`, `approvable == false`, its `shown` with `contractHash: null` and no `view`);
  - `incompatible_wake_row_listed_not_approvable` (the waker holds a `wake` grant on `do.it` v1; the target registers v2 with a changed schema: the grant is suspended `entry-contract`, its row is `Incompatible`, `approvable == false`, with the reason; approving it → `NotPermitted`, nothing written; the waker re-registers with `entryVersions: [2]`: the row is `SuspendedForReview`, and approving it writes revision 2 against v2);
  - `same_schema_new_version_row_reapprovable` (v2 changes only `doc`: the row is `SuspendedForReview` and approvable);
  - `launch_target_listed_but_not_approvable` (C.1 TaskTray: a `LaunchTarget` request with an `Informational` row; `dev_decide` → `NotPermitted`; it stays listed);
  - `rename_row_applies_only_when_confirmed`;
  - `forbidden_row_not_approvable` (state `Forbidden`, a reason, `approvable == false`; approving it → `NotPermitted`);
  - `dev_requests_match_wire_types` (every `DevRequest` from `dev_requests` serializes and deserializes again through `bkbus_proto::owner` with `deny_unknown_fields`, and every `shown` has `kind`, `rowKey` and `state`);
  - `dev_resume_bus_clears_pause` (`pause()`, then `dev_resume(Resume::Bus)`: not paused, also after `restart`);
  - `approve_all_helper_grants_everything_open`.
- [ ] **Step 3:** `cargo test -p bkbus-proto --features dev-approval --test owner_wire` and `cargo test -p bkbus-core --features testing,dev-approval --test approval` → fail. **Step 4:** implement; both pass, clippy clean. **Step 5:** commit `07a: owner wire types and approval binding`.

### Task 6: grant lifecycle: revocation, expiry, suspension, re-approval

**Files:** `router/consent.rs` (lifecycle functions), `router/mod.rs` (Tick, in one transaction: grant expiry; removal-suspension expiry; decline expiry, `prune_request_declines(now − 30 days)` and re-resolution of each returned (grantee, req_key) the grantee still submits, against the current target and policy, `Deferred` past the cap; then promotion of deferred requests), test `tests/lifecycle.rs` (feature `dev-approval` for the re-approval case; Task 1's Tick runs exactly this list; `decline_expiry_across_restart`: decline, reopen the store, advance 30 days + 1 ms, Tick → the unchanged request is open again).

**Interfaces (produces):** `pub(crate) fn revoke(ctx, grant_id, kind: GrantChangeKind) -> TurnResult<()>`, used by `revoke_grant`, expiry and the register path; `suspend_participant`; `set_grant_expiry`. Every hook these call is called with `?`.

Rules (00 "Identity and consent lifecycle", "Router parts and hooks"):
- **A change to one grant reaches the parts only through `on_grants_changed`**, with that grant and its kind (`Revoked`, `Expired`, `Suspended(reason)`, `Deleted`, `Carried`). It never calls `on_grantee_blocked`, which is reserved for the grantee's own state.
- **Revocation** deletes the grant (`delete_grant`; audit `grant.revoked`) and records **no** decline (spec-gaps #44, decided: preserve the spec; §11.3 suppresses only declines): the request is reopened through `reopen_request` (Task 6's pending-cap rule: a live decline keeps it `Declined`; otherwise it is resolved against the current target, or `Deferred` at the cap). In the same transaction it calls `on_grants_changed(Revoked)`: 07b discards the queued events of the listeners that used the grant, 09 discards the held and re-offer-pending wakes of exactly that (waker, entry), 07c stops action records under a revoked `notify` grant. Other grants keep their shares (never raised, §13.7). Then `GrantsChanged` for the grantee after commit.
- **Expiry** is revocation with kind `Expired`, run by Tick when `expiresAt ≤ now_ms` (wall clock, §8.5), through `on_grants_changed(Expired)` only. The request is reopened through `reopen_request`, as for revocation.
- **The pending cap and returned requests** (spec-gaps #74): `limits.pending_per_grantee` bounds what a grantee's submission (registration, proposal) creates. Every transition that puts a request back in the queue goes through one function, `reopen_request(ctx, grantee, req_key)`. It first checks the stored decline: a request with an unexpired decline stays `Declined` whatever the caller (a suspension, a revocation, an expiry, a returning target), before any target resolution or slot allocation (§11.3; tests `revoked_grant_after_review_decline_stays_declined`, `expired_grant_after_review_decline_stays_declined`, each then offered once the decline expires). Then it resolves the request against the current state (`Pending`, `WaitingObject`, `Forbidden`) and stores `Deferred` instead only when the transition **adds** an open slot (the row was `Approved`, `Declined` or `Deferred`) and the grantee is at the cap; a row already open (`WaitingObject` → `Pending` when its target appears, either restoration order) keeps its slot and is never deferred (test `waiting_row_at_cap_becomes_pending`: 63 `Pending` plus one `WaitingObject`, the topic appears → 64 `Pending`). Its callers: revocation, grant expiry, decline expiry, removal-grant deletion (by Tick or by a late re-declaration), `reevaluate_waiting` and deferred promotion. A grant suspension (any reason: a widening contract, a schema change, a timely restoration) stays immediate for the grant, and in the same transaction its request goes through `reopen_request` with the target state `Review` (04), unless an unexpired decline is stored for the request, in which case it stays `Declined` (§11.3; a second contract change never reopens it early; at the decline's expiry Tick resolves it against the current target and its surviving suspended grant, test `second_suspension_keeps_decline`): an open slot whose listing is `SuspendedForReview` or `Incompatible`, or `Deferred` when the budget is full. Counting, listing and decisions all read this stored state; promotion turns a deferred suspended request into `Review`; re-approval sets `Approved`, revocation reopens it (tests `suspension_review_row_waits_when_budget_full`: an automation with one approved installed request and a draft reserving all 64 slots; the installed target widens → the grant is suspended at once, the request `Deferred` and unlisted until the draft is decided, then `Review`; `schema_change_suspension_at_cap`: the same with a wake entry whose payload schema changes, an `Incompatible` row; `timely_restore_at_cap`). Revocation, expiry, decline expiry and a returning target stay immediate for the grant, but a request they would put back in the queue while the grantee already has `pending_per_grantee` open rows (`RequestState::is_open`: `Pending`, `WaitingObject`, `Forbidden`, `Review`) is stored `Deferred` (spec-gaps #74): kept, not listed. Whenever the grantee's open count drops (a decision, a deletion, a re-registration, and any proposal state change: decline, supersession by a smaller draft, activation; reservations count only pending members), the oldest deferred requests are promoted in the same transaction, re-resolved as at registration (test `declined_draft_frees_slots_for_deferred`). Activation stores the approved capability rows as `Approved` in the installed request set. The queue never holds more than the cap, and `dev_requests` lists every open row, so an approval screen is always complete; an automation's `version` row is never counted or deferred (tests `removal_expiry_at_cap_defers`: 64 open requests and one approved on a removed target; Tick after 30 days → still 64 open, that request `Deferred`; decide one → it is promoted, `WaitingObject`; `revoked_request_deferred_then_promoted`: 64 open plus one revoked grant → 64 open, 1 deferred; decide one → the deferred request is open; `proposal_64_requests_listed_and_activated`: a member with 64 consent requests lists 65 rows, its `version` row included, and approving all activates it).
- **Removal suspensions end** (§5.4 "for 30 days"): Tick deletes a grant suspended `removed` whose `suspended_until_ms ≤ now_ms` (audit `grant.revoked`, kind `Expired`); its surviving request is reopened through `reopen_request` (below), which decides the state: `Declined` while a decline is live, else `WaitingObject` while the target is gone, or `Deferred` past the cap. A late re-declaration deletes such grants itself before reactivating the target (Task 4), and `wake_allocation` does not count them (tests `removal_suspension_expires_after_30_days`, `late_restore_ignores_expired_removal_suspension`: an entry restored on day 31 with a new grantee gives it the full share).
- **Suspension** of a grant (`suspend_grant`, `suspend_grants_on_object`) calls `on_grants_changed(Suspended(reason))` for each grant.
- **Owner suspension** of a participant (`suspendedByOwner`) is a change of the grantee's own state: it behaves like `setEnabled(false)` for hooks (`on_grantee_blocked`, `on_target_inactive`); grants are kept. Removal of a grantee uses `delete_grants_of`.
- **Re-approval** of a suspended grant (Task 5's `dev_decide` on its row) writes a new revision: `revision + 1`, same `originalApprovalId`, new `approvedAt`, current field hashes and contract hash, `suspended: false`; for a `wake` grant the share from the decision's `wake_allocation` (never above its current share).

- [ ] **Step 1: tests:**
  - `owner_revoke_calls_hooks_and_notifies_after_commit` (`recording_part` saw `on_grants_changed(Revoked)` with that grant in the revoking turn, and no `on_grantee_blocked`; the grantee session receives one `grantsChanged`; with `fail_next_commit` neither the hook's effects nor the notification appear);
  - `existing_share_only_falls` (moved from Task 5, round 3 #16: x and y hold `wake` grants on `do.it` at 10 each, approved with `dev_decide` as in Task 5's `wake_row_shows_whole_allocation`; `revoke_grant(y's grant)`: x's share stays 10; a new participant z requests `wake` on `do.it`: z's row shows `{x: 10, z: 10}`);
  - `revoked_request_offered_again` (after `revoke_grant` the request is `Pending` at once, its row is `Open` in `dev_requests`, and no decline is stored for its request key; spec-gaps #44);
  - `grant_expiry_is_revocation` (`set_grant_expiry(now + 1 h)`, `clock().advance(1h + 100ms)`: after the next Tick the grant is gone, the hook saw `Expired`, the request is `Pending` again, the grantee got `grantsChanged`);
  - `expired_wake_grant_reaches_parts_as_grant_change` (the waker holds `wake` grants on two entries; one expires: `recording_part` saw `on_grants_changed(Expired)` naming exactly that grant and no `on_grantee_blocked`; the other grant is untouched; stub: `StubWakes` holds nothing, replaced by 09, whose expiry test asserts that only that (waker, entry)'s held wakes are discarded);
  - `suspension_reaches_parts_as_grant_change` (a new topic version suspends an observe grant: `on_grants_changed(Suspended("schema-version"))`);
  - `reapproval_writes_new_revision` (suspend by a new topic version, approve the row: revision 2, original approval ID kept);
  - `suspend_participant_keeps_grants_and_blocks` (`on_grantee_blocked` and `on_target_inactive` seen; grants kept; `dev_resume(Resume::Participant)` clears it).
- [ ] **Steps 2–5**, commit `07a: grant lifecycle`.

### Task 7: automations: propose, supersession, per-member activation, status, enable, delete

**Files:** `router/automation.rs`, `router/prepare.rs` (proposal and activation jobs), `testing.rs` (`automation`, `hosted_wake`), test `tests/automation.rs` (feature `dev-approval`).

**`propose(ProposeInput)`**, three steps:

*Turn A (actor), committed on its own, before any file is decoded or any `Bundle` exists:* group size between 1 and `min(limits.proposal_group_max, 10)` (an empty group is `InvalidManifest`) (§13.6 caps a group at 10; the setting can only narrow it; `InvalidManifest`, `.discard()`: nothing written); one token from the rolling `proposals` window (`limits.proposals_per_hour`, 10 by default, one per call whatever the group size) and the submitted bytes (the sum of the base64 text lengths of every file of every member, as received) charged to the rolling `proposal-bytes` window (`limits.proposal_bytes_per_hour`, weighted; test `proposal_limits_are_configured`: `proposal_group_max = 2` refuses a group of 3, and `proposal_group_max = 11` still refuses a group of 11; a submission larger than the whole `proposal_bytes_per_hour` budget can never be admitted and is refused with `TooLarge` (no `retryAfterMs`), checked before the window; with the budget at 1.5× a draft, the second draft in the hour is `RateLimited` with `retryAfterMs` and admitted once the first charge leaves the window), both committed even if the proposal later fails (`RateLimited`, `.keep()`); `Effect::Prepare(PrepareJob::Propose)`.

*Preparation:* each member's file map through `decode_files` (a bad value → `InvalidBundle` naming the entry), then `Bundle::from_files(files, &limits.bundle)` (§9.5 limits as configured) and `validate_automation(bundle, &limits.manifest())` (03); then the **export bound**: the complete JSON-RPC response frame of `automation.export` for this member, produced by `bkbus_proto::owner::encode_result` (this task adds it with `AutomationExport` and `RpcId`; 10b's server sends every successful reply through it, and errors through `encode_error`) with a 64-byte id token, the longest `RpcId` accepts (`{"jsonrpc":"2.0","id":…,"result":…}`, with its ID, content hash and every file as base64, exactly as 10a will send it), must fit `bkbus_proto::WS_MESSAGE_BYTES` (8 MiB, fixed in the slice: 00 slice simplifications), else `InvalidBundle` ("too large to export over the owner socket"), so every approvable bundle can be exported (§13.6; test `export_bound_checked_at_proposal`: a member whose export frame is one byte over is refused, one exactly at the bound is accepted; reachable only with a raised `bundle.max_expanded`, since a default bundle exports in about 5.4 MiB); then a **preflight compile** through `backend.compile(CompileRequest { grantee: GranteeId::Automation(id), kind, files, entry, cache_key, wall_timeout })`, `cache_key` = `CacheKey::Js { grantee: "owner/<id>", bundle_hash, entry, engine_build }` or `CacheKey::Component { grantee, module_hash, engine_build }` with `engine_build` from `backend.engine_build().await` (never `PoolStats`). A compile error rejects the proposal, which never enters the consent queue (amendment of Task 0, gap #12): `CompileError::Load(e)` → `InvalidBundle` with `e`'s text; `CpuBackstop`/`WallTimeout` → `InvalidBundle` ("compile limit"); `NoCompileSlot` → `Overloaded`; `Worker(_)` → `InvalidBundle` with the reason. A compile result that `check_grantee_code` refuses (05a's `check_grantee_code_size` returned `LoadError::CodeTooLarge`, §9.2; round 4 #10) rejects the proposal the same way, with `InvalidBundle` and that error's text. The preflight only predicts; activation binds (below).

*Turn C (actor), one transaction, re-checking (every refusal `.discard()`; Turn A's charges are already committed):*
0. Member automation IDs are unique within the group (two drafts of one ID, whatever their names → `InvalidManifest` naming the ID; test `group_duplicate_id_refused`, and `empty_group_refused` for Turn A).
1. Each name is not reserved (`bkbus_manifest::is_reserved_name`, the list 08b's pairing uses) and is unique among the names participants and automations show (a participant's `local_name` when set): `name_key_owners(&name_keys(name))` names nothing but this automation ID, and no two members of the group collide with each other (`NameKeys::collides`) (`InvalidManifest`).
2. Every topic and entry named exists and the policy permits the request (`check_request(snapshot, grantee, request, draft)`, `pub(crate)`: 10a's `check` and the approval rechecks call the same function; for a subscription it also checks that every `fields` entry belongs to the named view of the resolved target, test `subscription_field_outside_view_refused`: `view: "headers", fields: ["snippet"]` on `mail.starred` → `PolicyForbids` from `propose` and from `check`, and that a `band` appears only on a collect or pipe topic (Appendix C), own topics included, test `dispatch_subscription_with_band_refused` → `InvalidManifest`; `DerivedRequest::Subscription` carries `band` so the check sees it); the member's derived requests that need consent (disposition other than `Implicit`: own-topic subscriptions and the `version` row are not counted), **plus** the grantee's own open and deferred consent requests of its installed version (one per-grantee budget, spec-gaps #74), are at most `limits.pending_per_grantee`; an admitted draft's capability rows are thereby reserved, and a later reopen of the installed version's requests that would exceed the budget goes `Deferred`, so group approval always sees the complete set (`InvalidManifest`, as registration step 7; tests `proposal_64_requests_ok_65_refused` and `own_topic_requests_not_counted`: 64 own-topic subscriptions plus one `notify` request → admitted, and 64 foreign requests plus an explicit `trigger` on the draft's own dispatch topic → admitted); otherwise the whole proposal is **rejected at once with the reason** (`PolicyForbids`/`UnknownTopic`/`UnknownEntry`, the message naming the request), since the owner channel hides nothing (§11.3). The draft's **own** topics (`owner/<id>/…`, declared in its `topics`) count as existing: they are installed at activation. **Own-namespace rule** (one rule for proposal validation, 10a's check and dry run, and 07c's `judge`): every name under `owner/<id>/` resolves **only** from the draft's declarations, with the draft as the enabled publisher; the installed topics of the active version under that prefix are never consulted, so a topic the revision dropped is `UnknownTopic` even while it is installed. Names outside the prefix resolve from the snapshot, **except** within a group: a name under another pending member's prefix (`owner/<m>/…`) resolves from that member's pending declarations, as the activation would leave it, while that member is pending; once it is declined or superseded, from the snapshot again. So a member's row cannot be approved against a topic another member's revision removes in the same activation. Admission (this step) is the exception: a request whose target lies under another member's prefix is admitted when **either** the installed target or that member's projected declaration exists and permits it (a sibling's first declaration of `ping`, or a v2 that opens `trigger` where installed v1 is `publisher-only`, are admitted; so is a sibling-dropped `ping` that is installed), and refused at once only when neither does (tests `group_request_on_sibling_first_declaration`, `group_request_permitted_only_by_sibling_v2`). Listing (`shown_for`) and the Turn A and Turn C rechecks use the projection. Test `group_row_on_topic_dropped_by_sibling` (active A declares `owner/a/ping`; a group of an A revision without `ping` and a draft B requesting `trigger` on it: B's request is admitted (`ping` is installed and permits it), then shown with its target missing (the projection drops it) and not approvable; after A's revision is declined, the next listing resolves `ping` from the active A and B's row is approvable). Test `dropped_own_topic_is_unknown` (active `owner/example` declares `ping`; a revision drops the declaration but keeps the subscription → `UnknownTopic`). A subscription to one of them is `Implicit` (Task 2). `trigger` on a collect or pipe topic → `PolicyForbids`.
3. Handler check (Appendix A) from the preflight `HandlerSet`: a subscribed topic whose mode lacks the matching handler makes that subscription inactive, shown so.
4. **Supersession, per member** (spec-gaps #47, decided: preserve the spec with per-member activation). For each member ID of the new proposal that has a pending version in an older proposal: only that member's old version becomes `superseded`; its rows leave the older request (a decision naming them returns them in `stale`); audit `proposal.superseded { old, new, member }`. The older group's other members stay pending, and their rows' eligibility is recomputed (a member whose request relied on the superseded member's projected-only declaration now shows that row `WaitingObject` until the topic is installed; test `supersession_recomputes_sibling_rows`). An older proposal with no pending member left disappears from `dev_requests`.
5. Store each member's bundle (`put_bundle`, idempotent; not for a member stored as declined at once under "Don't show proposals", which never needs it), `automation_versions(state = proposed, rows)` and the proposal, in one transaction, so activation after a restart or a cache miss can recompile it and export returns its exact files (test `proposal_survives_reopen_then_exports`: reopen the store between proposal and approval, approve, export → the proposed files byte for byte). `stale = replaces given && replaces != active_content_hash`. "Don't show proposals" for this ID → stored as declined.
6. Return `ProposeResult` (Appendix E).

**Group decisions (00 "Approval binding", automation groups; §9.6, §13.6).** A group's rows belong to members (`DevRow.member`), and activation is **per member version**.
- **Decline** (`approve: false`, one turn, no preparation): each named row's member is declined as a whole version (its prior version keeps running with its grants; the content hash only is discarded, §11.3): `automation_versions.state = declined` records that, separately from the rows. Only the named rows become `Declined`; the member's other rows keep their own disposition (`pending` for undecided), so status identifies which capability the owner declined (§9.6; test `decline_identifies_row_in_status`: of two capability rows, decline one → `automation status` shows `state: declined`, that row `declined`, the other `pending`, and the prior version still active). The other members stay pending. After the state change, in the same transaction, `release_bundle(hash)` for the declined version's bundle (deleted only when `bundle_referenced` is false, so a bundle another active or proposed version shares stays); supersession releases the superseded version's bundle the same way, and activation releases the previously active version's bundle **after** switching `active_content_hash` to the new version, in the same transaction, so the old reference is gone when `bundle_referenced` runs (test `declined_proposal_bundle_released`: the last reference is deleted, a shared one kept).
- **Approval** is three steps:
  - **Projected grant set** (00 "Wake shares are computed for the whole decision", round 3 #3): the decision's `removed` set is, for every member that activates (in an approval, every pending member, by completeness), the IDs of the grants it holds that no row of its new version uses. The rows' `wakeShares` (the display projection: every approvable `wake` row as `approving`) and the commit (the decided `wake` rows as `approving`, the same set once coupling and completeness passed) call `wake_allocation` with this `removed` set, so the shown allocation is the committed one.
  - *Turn A:* the request exists; Task 5's steps in their order: compare every named row's `ShownHashes` with the current display projection first (any mismatch → `DevDecideResult { applied: [], stale: [those rows], activated: [] }` at once, no preparation, nothing written); then membership, approvable rows and coupled `wake` rows (so their message names the coupled rows); then the row list names **every** not-yet-declined row of every member still pending in the group (the group is one consent screen), else `NotPermitted`. `Effect::Prepare(PrepareJob::Activate)`.
  - *Preparation:* for each pending member, `backend.cached(key)` with the **current** `backend.engine_build().await`; a miss (evicted, restarted, or the engine build changed since the preflight) → `backend.compile` again. A compile failure, or a module `check_grantee_code` refuses, → the decision fails with `InvalidBundle` and nothing is written; the versions stay proposed.
  - *Turn C, one transaction:* the deciding turn. **First** recompute every decided row's `ShownHashes` over the current state with the display projection (`state` included, `wakeShares` assuming every coupled row approved; round 4 #3) and compare. **Any** stale row → nothing written for any member, the group stays inactive, `DevDecideResult { applied: [], stale: [those rows], activated: [] }` (the owner's recorded rule). A member declined or superseded while preparation ran therefore makes its rows stale (their `state` changed), never `not-permitted`. **Then** re-check membership, eligibility, coupling and completeness against the current state, as Turn A did (`NotPermitted`, `.discard()`, nothing written), and re-check the name of every member that would activate as at proposal (Turn C check 1: not reserved, no other participant's or automation's shown name collides, the activating members do not collide with each other), since a pairing or rename may have taken it meanwhile (`NotPermitted` naming the member and the holder, `.discard()`, nothing written; the owner declines it, and a revision with a new name is a new proposal). Otherwise every member whose rows are now all approved activates in this transaction: set the version approved and the previous one superseded; write grants (`approvedForVersion` = content hash; `wake` shares from the decision's allocation, lowered surviving shares with `write_allocation`) and delete the grants in `removed` (`on_grants_changed(Deleted)` for each); `install_topics` for its own topics (`owner/<id>/…`, dispatch only), in Turn C's one order (below); **Turn C order (one transaction, Sol 03 rounds 25 and 26):** (1) stage every activating member's topic changes: added and changed topics through `install_topics`, calling `on_topic_version(topic, Some(new))` for each changed topic so 07b discards its queued events of the old version (recorded as drops), and every topic of a previously active version that the new version no longer declares through registration step 10's dropped-topic path (`active_version = NULL`, `removed_at`, grants others hold suspended for 30 days with reason `removed`, `on_topic_version(topic, None)` so 07b drops its queued events, mode and highest version remembered); (2) write the decided grants with `build_grant` against the turn's staged state, so a grant on a sibling's revised topic records the version the owner was shown; a decided grant replaces the grantee's earlier grant for the same request key (a new revision of it); (3) `contract_check` only the grants that survive and that the decision did not replace, against the final topic set (suspend or carry over, `on_grants_changed` for each); (4) then steps 11 and 12's effects for every own topic that appeared, changed version or was removed (`reevaluate_waiting` for each), and `GrantsChanged` queued for every grantee whose grants changed in this turn, whatever changed them (a lowered wake share from the decision's allocation included, as Task 5's consent approval does; test `group_lowering_share_notifies`). Tests: `group_grant_on_revised_sibling_topic` (B already holds `trigger` on A's v1 `ping`; a group revises `ping` to v2 and B's request on it is approved; in either member order, B's grant is the v2 revision, not suspended, and the snapshot shows `ping` at v2 (the live publish against v2 is 07b's), and 07a's recording part saw `on_topic_version(ping, Some(v2))`; the queued-event drop is 07b's `new_topic_version_drops_old_events`, extended there to a group activation), `revision_dropping_topic_removes_it` (v1 declares `owner/a/ping`, another grantee holds `trigger` on it; v2 drops it; after v2 activates, the snapshot has no `ping` (07b checks that a publish is then `unknown-topic`), the grant is suspended `removed` and its connected session receives `grantsChanged`, and a third grantee's pending `trigger` request on `ping` is re-evaluated to waiting for the object), `waiting_request_approvable_on_first_declaration`, `version_change_sends_grants_changed`; store its listener and subscriptions, and its derived requests as the automation's current requests, replacing the previous version's set by registration step 11's rule (rows the new version no longer derives are deleted, and their grants revoked without re-offer), so the active automation's consent request can list them later; keep KV and placements; call `reset_outcomes_since_approval(grantee)`; write the automation row with this version's name (`upsert_automation`, so a renamed automation frees its old name and holds the new one in the same transaction); set `active_content_hash` and bind the `ModuleRef` (cache key with content hash and `engine_build`) the grantee's `WorkerSpec` will use; call `on_automation_activated(id, old, new)`, in which 07b ends the act authority of in-flight invocations of the old hash (§9.6) and 07c discards the old version's action records; queue `Retire { grantee, keep: Some(new) }`; audit `automation.approved`. `DevDecideResult.activated` lists the activated automation IDs. After a restart the in-memory cache is empty: 07b compiles the active version on first use (`LoadFailed` then suspends the listener, 07b).

**Status ownership.** 07a owns `automation_versions.state` and row states and assembles `AutomationStatus` (Appendix E): `state`, `contentHash`, `rows` (approved, declined, pending), subscriptions and requests with `active`/`reason` from the snapshot, and `refusedDownstream` and `recent` read from 04's `outcome_counts(.., OutcomeKind::RefusedDownstream, now_ms)` and `recent_outcomes`, which 07b writes. A superseded member version is reported `declined` (Appendix E has no other state). 10a only renders it.

`disable_automation` takes effect at once: the automation is inactive (§5.4), `on_grantee_blocked` (07b discards its queue, 09 its held wakes). Enabling is `dev_resume(Resume::Automation)`. Deleting (`Node::delete_automation`, test-only) removes the automation's grants (`on_grants_changed(Deleted)` for each) and KV namespace, calls `on_grantee_blocked`, queues `Forget`, suspends for 30 days the grants others hold on its topics, and remembers each topic name's mode and highest version.

`automation_export(id)` returns the active content hash and its bundle files (`UnknownEntry` without an approved version, gap #29).

- [ ] **Step 1: tests:**
  - `activation_moves_the_name` (an active automation `Notes` approved in a revision named `Journal`: afterwards `name_key_owners(&name_keys("Journal"))` names it and `name_keys("Notes")` names nothing; a participant may then pair as `Notes`);
  - `lupe_mail_js_proposal_needs_wake_and_observe_rows` (fixture `conformance/fixtures/automations/lupe-mail-js/`, §17.1: two rows, `observe gmailtray/mail.received view headers` and `wake dev.taskflow/agent.run`);
  - `proposal_naming_missing_topic_rejected_with_reason`, `proposal_forbidden_view_rejected`, `trigger_on_collect_topic_rejected`;
  - `notify_only_automation_with_own_topic_reaches_proposed` (built inline in the test: `automation.json` declares topic `owner/<id>/ping` (dispatch), `subscribe: []`, requests `[{capability: "notify", reason: "Ping the owner."}]` (a request needs a reason), with an `action` handler: `propose` returns it, status is `proposed`, and its one row is the `notify` row; needs 03's acceptance of an empty `subscribe`);
  - `own_topic_subscription_counts_as_existing` (the same draft subscribing to `owner/<id>/ping`: no `UnknownTopic`; the subscription is implicit and makes no row);
  - `module_without_dispatch_handler_marks_subscription_inactive` (FakeBackend `on_compile` returns `HandlerSet { dispatch: false, .. }`);
  - `group_of_11_rejected`; `eleventh_proposal_in_hour_rate_limited` (the 11th is refused before preparation runs);
  - `proposal_bytes_charged_before_bundle` (a member whose files break the §9.5 limits: refused `InvalidBundle`, and the `proposal-bytes` window already holds its encoded size);
  - `proposal_malformed_base64_refused_after_charge` (one file's value is not base64: `InvalidBundle` naming that file, and the `proposals` window holds 1 and `proposal-bytes` the encoded length of every file, also after `restart`);
  - `preflight_compile_error_rejects_with_invalid_bundle` (and nothing appears in `dev_requests`);
  - `preflight_rejects_code_above_grantee_cap` (round 3 #14, §9.2: `on_compile` returns a `CompiledModule` whose `code` is `MAX_GRANTEE_CODE_BYTES + 1` bytes → `InvalidBundle` whose message is `LoadError::CodeTooLarge(MAX_GRANTEE_CODE_BYTES + 1)`'s `Display` text (round 4 #10), nothing in `dev_requests`; with exactly `MAX_GRANTEE_CODE_BYTES` bytes the proposal is accepted);
  - `activation_rejects_code_above_grantee_cap` (the preflight returns a small module; then `set_engine_build(Ok("fake-2"))` and `on_compile` returns `MAX_GRANTEE_CODE_BYTES + 1` bytes: the approval fails with `InvalidBundle`, nothing is written, the version stays proposed);
  - `approval_names_every_pending_row` (after approval both grants exist and `active_content_hash` is set; a partial row list → `NotPermitted`);
  - `group_two_new_wake_rows_show_and_commit_10_each` (automations `a` and `b` in one group both request `wake dev.taskflow/agent.run`, `maxPerHour` 20, no existing grantee: each `wake` row shows `wakeShares == {owner/a: 10, owner/b: 10}`; approving the group writes 10 and 10; `activated == ["a", "b"]`);
  - `incomplete_coupled_set_names_missing_row_not_stale` (round 4 #3: same group, nothing changes after `dev_requests`; an approval naming only `a`'s `wake` row, with the hashes `dev_requests` showed (`wakeShares == {owner/a: 10, owner/b: 10}`) → `NotPermitted` whose message names `b`'s `wake` row; not `stale`: the result is an error, no `DevDecideResult` with `stale` is returned, and no preparation ran (FakeBackend saw no `Compile` or `Cached` for it); nothing written; the next `dev_requests` still shows both rows `Open` with `{owner/a: 10, owner/b: 10}`);  - `decline_one_coupled_row_then_approve_other_writes_20` (decline `a`'s `wake` row: `a` is declined; the next `dev_requests` shows `b`'s row with `wakeShares == {owner/b: 20}`; approving `b`'s rows writes 20; `activated == ["b"]`);
  - `group_decline_one_member_others_activate` (group of `lupe-mail-js` and `agent-tasks`: decline one row of `lupe-mail-js`, then approve every row of `agent-tasks`: `lupe-mail-js` is declined in status, `agent-tasks` is active, `activated == ["agent-tasks"]`);
  - `group_replacement_uses_projected_shares` (round 3 #3: automation `a` v1 is active and holds the only `wake` grant on `dev.taskflow/agent.run`, `maxPerHour` 20, share 20; one group proposes `a` v2 (built inline: v1's bundle without the `wake` request) and a new automation `b` that requests `wake dev.taskflow/agent.run`: `b`'s row shows `wakeShares == {owner/b: 20}`, with no entry for `owner/a`; approving the group deletes `a`'s grant (`recording_part` saw `on_grants_changed(Deleted)` for it) and writes `b`'s with 20, exactly the shown value; `activated == ["a", "b"]`);
  - `decline_during_group_compile_makes_group_stale` (round 3 #2: group of `lupe-mail-js` and `agent-tasks`; `dev_requests`; `fake().set_engine_build(Ok("fake-2"))` so activation compiles again, and `fake().hold_compiles()`; the approval of every row runs in a spawned task; after `fake().compile_waiting()`, `dev_decide` declines one row of `lupe-mail-js` with its shown hashes (applied); `release_compiles()`: the approval returns `applied == []`, `stale` naming `lupe-mail-js`'s rows (their `state` is now `declined`) and `agent-tasks`' `wake` row on `agent.run` (its shown `wakeShares` were 10 each, the allocation is now 20 for `agent-tasks` alone), all indices looked up by member and capability, `activated == []`, never `NotPermitted`; neither automation is active and no grant exists; the next `dev_requests` shows `lupe-mail-js`'s rows `Declined` and `agent-tasks`' refreshed `wake` row (share 20), and approving every row of `agent-tasks` from that listing, its `version` row included, activates it alone);
  - `stale_row_leaves_whole_group_inactive` (group of `lupe-mail-js` and `agent-tasks`; between `dev_requests` and `dev_decide`, Taskflow registers `agent.run` v2 with a new `doc`; deciding every listed row → `applied == []`, `stale` names both `wake` rows on `agent.run` (both members request it), `activated == []`; neither automation is active, no grant exists for either; approving every pending row of both members from the next `dev_requests` (grant rows and both `version` rows) activates both);
  - `activation_recompiles_when_engine_build_changed` (after the preflight, `fake().set_engine_build(Ok("fake-2"))`: activation calls `compile` again with a key holding `fake-2` and binds it);
  - `activation_compile_failure_writes_nothing`;
  - `decline_one_row_keeps_prior_version` (v1 active, v2 proposed, one row of v2 declined → v1 active with its grants; status rows `[approved, declined]`, or `pending` for undecided);
  - `new_proposal_supersedes_only_named_member` (group {A, B} pending, independent members: B requests nothing A declares; a new proposal of A alone: A's old rows are gone from the old request and a decision naming them returns them `stale`; B's rows stay listed and approvable, and approving them activates B; the audit log has `proposal.superseded` for A);
  - `activation_calls_hooks_and_retires_after_commit` (`recording_part` saw `on_automation_activated(id, Some(v1), v2)`; FakeBackend saw `retire(owner/<id>, Some(v2))` only after the reply);
  - `stale_replaces_reported`;
  - `disable_blocks_and_resume_enables`;
  - `delete_suspends_others_grants_on_its_topics`;
  - `automation_name_collision_refused`;
  - `status_reads_counters_not_recent_list` (seed 60 outcome rows and counters directly through the store: `recent` holds 50, `refusedDownstream` equals the counter values).
- [ ] **Steps 2–5**, commit `07a: automations`.

---

## Section acceptance

```bash
cargo test -p bkbus-proto --features dev-approval --test owner_wire
cargo test -p bkbus-core --features testing --test actor --test requests --test consent --test register
cargo test -p bkbus-core --features testing,dev-approval --test approval --test lifecycle --test automation
cargo test -p bkbus-core --lib
cargo clippy -p bkbus-core --features testing,dev-approval --all-targets -- -D warnings
cargo clippy -p bkbus-proto --features dev-approval --all-targets -- -D warnings
cargo build -p bkbus-core     # without dev-approval: no dev_* method or Dev* type is compiled (checked by a `compile_fail` doctest on Node::dev_decide)
cargo build -p bkbus-proto    # without dev-approval: bkbus_proto::owner has no Dev* type
```
Every test above runs against code that exists at the end of 07a, with the features its command names: the `testing`-only targets use `seed_grant`, never `approve_all`. Behaviour of later units is reached only through the named stubs (`StubWakes`, the `stubs` arms, `Effect::OwnerNotice`).

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-07a.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/07a-router-consent.md (read it) under
docs/plans/m1-core-slice/00-architecture.md ("Command outcomes", "Router parts and hooks", "Owner wire types" and
"Cross-section contracts": approval binding, contracts and versions, identity and consent lifecycle, actor work boundary)
and docs/spec.md §5.4, §6.5, §9.5-9.6, §10.1, §11.1-11.3, §11.6, §13.7. The diff includes the two amendments of Task 0
(proposal preflight compile, window clock): review them as spec changes too.
Work read-only. Look for: a grant written for a row whose shown hashes no longer match, or any member of a group activated
when one row is stale; wake shares written that differ from the shown allocation, or a share raised; work done before the
byte charge or inside the actor that should be prepared outside it; a refusal whose bookkeeping must survive that rolls
back, or a Discard that leaves writes or staged part state behind; effects that run before commit or survive a rollback;
one grant's change routed through on_grantee_blocked; topic or entry contracts that change without the right version rule;
suspended or incompatible grants that become active without review; identity taken from params; bundle rows deleted while
referenced; owner wire types that differ from 00 or the fixture; a hook that writes but cannot return a Refusal, or a
hook or wake_finals drain whose Refusal does not roll the turn back (a hook's Keep included); a turn path that can commit
after ctx.poison; an Ended, a connection close or other internal report lost after its turn rolled back (a failed
BEGIN IMMEDIATE included), or applied twice; a closing connection returned by conns_of, serves_entry or serves_actions
while its close retries, or a retried close passing a closed_at other than its first arrival's; an approvable predicate other than the row's approvable flag; a stale row reported
as not-permitted, or an incomplete coupled set on an unchanged snapshot reported stale; wake shares that count a grant the
same decision deletes; on_contract_change called after the grant suspension it causes; a bound module set whose code exceeds
MAX_GRANTEE_CODE_BYTES, or a code-size check other than check_grantee_code_size; a test whose assertion cannot tell the
claimed behaviour from its absence.
Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```
Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/07a-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the unit's last commit with:
- the commit range;
- any deviation of `WorkerPool` from the `InvocationBackend` method set (there should be none; fix 00 if there is);
- the stubs still in place and the unit that replaces each: the `stubs` arms (07b Tasks 3, 5, 6; 07c Tasks 1–3), `StubWakes` (09), `Effect::OwnerNotice` writing a plain inbox row (07c Task 1), `TestNode::participant` and `seeded_session` seeding a binding instead of pairing (08);
- the `RouterPart` hooks and the `ext(…)` marks later units fill, and the reminder that every part stages its in-memory state;
- that hooks never keep, that `ctx.poison` is reserved for `authorize`'s denial node, that rolled-back internal reports (`Ended`, `Close` keyed by connection ID, `ProbeEnded`) are kept and re-run at the next `Tick` after any `store.write` failure, `BEGIN IMMEDIATE` included, that a closing connection is marked dead before its first turn (lookups skip it, the mark survives a rollback) and that `on_conn_closed` receives `closed_at`, the first arrival's time, on every run (07c, 08b and 09 implement the three-argument hook) (07b adds `CompileDone`, marks it with `is_internal_report` and makes `Ended` a no-op for an unknown invocation ID), and that `hold_ticks` is async (callers write `hold_ticks().await`, and every test that arms a failpoint calls it first);
- the amendment numbers Task 0 took;
- that `bkbus_proto::owner` and `dev-wire.json` exist (07c and 10a add to the module; 10a's `OwnerOps::automation_propose` passes files still encoded and reuses `bkbus_core::decode_files`);
- which `Node` router commands exist for 10a's `OwnerOps`, and any that changed;
- any limit deferred.
