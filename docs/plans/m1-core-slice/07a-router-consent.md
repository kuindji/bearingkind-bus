# 07a. Router: actor and durable consent

**Goal:** the router actor in `bkbus-core` and everything that decides what is installed and granted: the actor loop with its post-commit effects queue, the clock, limits and rolling windows, the backend trait and a programmable `FakeBackend`, pause, the node identity, the `NodeSnapshot`, requests and request keys, grant records and their lifecycle, approval binding (`dev_requests`/`dev_decide`), `register`/`unregister`/`setEnabled` with real topic and entry installation, automations (propose, status, activation, enable, delete), and the `TestNode` harness. Dispatch, authorization and host calls are 07b's; notifications, trace tokens and actions are 07c's.

**Crate:** `crates/bkbus-core` (depends on `bkbus-json`, `bkbus-types`, `bkbus-schema`, `bkbus-proto`, `bkbus-manifest`, `bkbus-store`, `bkbus-worker-proto`; `tokio`, `async-trait`, `p256`, `zeroize`, `time`).

**Spec passages (read before starting):** §5.3 (names, skeletons), §5.4, §6.2–6.5, §9.5–9.6, §10.1 (entry contract, launch target), §11.1–11.3, §11.6, §13.7 (the limits listed in 00, rolling windows), §14.2 (node ID), Appendix C (`Grant`, `Pending`, `ListenerStatus`, `Request`), Appendix E (`AutomationStatus`, `ProposeResult`).

**Prerequisites:** 03, 04 and 06 merged. Read `handoff.md` and `00-architecture.md` (in full: "Cross-section contracts" is normative here: approval binding, contracts and versions, identity and consent lifecycle, actor work boundary). Note the unit's base commit with `git rev-parse HEAD` for the review diff.

## Global constraints

- One actor owns all mutable node state. Every command runs to completion, with its store writes in one `store.write` transaction. The actor never awaits the pool or the preparation pool (00, "Actor work boundary").
- Effects that leave the node (snapshot publication, notifications to sessions, worker retirement, cache eviction, invocation spawns, owner notices) are queued during the transaction and run only after it commits. A rolled-back transaction produces none.
- Owner approvals are bound to the hashes the client was shown (00, "Approval binding"). A grant is never written for a row whose recomputed `ShownHashes` differ.
- A session's participant comes only from its authenticated key. `register` with another `manifest.id` is `identity-mismatch` before anything derives a name from that ID.
- `dev-approval` and `testing` code compiles only behind those features (00, "Feature policy"). Never run `--all-features`.

## Review focus

1. **Stale approvals.** A target change between `dev_requests` and `dev_decide` (entry `doc`, field schema, policy, grantee version, wake share) writes nothing for that row; in an automation group, nothing at all. Tests in Tasks 5 and 7.
2. **Actor boundary.** Byte charge before decoding, preparation outside the actor, recheck in the commit turn, effects only after commit. Tests in Task 4 (rollback leaves nothing visible).
3. **Contract immutability.** Same topic version with another contract hash is `schema-version-conflict`; an entry change other than narrowing without a new version is `invalid-manifest`; suspended grants stay suspended across versions. Tests in Task 4.
4. **Identity and names.** Mismatched `manifest.id`, the approved name kept until a rename is confirmed. Tests in Tasks 4 and 5.
5. **Group activation.** All rows or none; supersession of a pending group; act authority of the old version ends in the activation transaction. Tests in Task 7.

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
  session.rs          session::open_in_actor(ctx, key_spki, conn): active component row → participant, registers the connection in Sessions (08b adds to it)
  router/mod.rs       Router, Command, actor loop, Tick, RouterCtx, Effects, Sessions, RouterPart hooks, stub arms
  router/wake_port.rs WakeRequest, KeySpec, WakeAccepted, WakeFinal, WakePort trait, StubWakes (09 implements WakePort; see "Requests for 00")
  router/load.rs      rebuild in-memory state from the store at start
  router/prepare.rs   bounded preparation pool (2 concurrent): bundle expansion, validation, schema and code compilation
  router/requests.rs  request derivation, request keys, dispositions, Pending view, re-evaluation when targets appear
  router/consent.rs   grant records, contract_check, share_for, approval binding (ShownHashes), dev_requests, dev_decide, grant lifecycle
  router/register.rs  register, unregister, setEnabled; topic and entry installation shared with automation activation
  router/automation.rs proposals, supersession, status, activation, enable/disable, delete
```

## Interfaces

**Consumed from 06 (`bkbus-core::workers`), exactly as 00 lists them:** `WorkerPool`, `GranteeId`, `WorkerSpec`, `ModuleRef`, `InvocationRequest`, `InvocationTicket`, `AdmitRefusal`, `InvocationReport`, `InvocationEnd`, `HostCallRouter`, `CompileRequest`, `CacheKey`, `CompileError`, `DryRunRequest`, `DryRunReport`, `PoolStats`. From `bkbus-types`: `HostCall`, `HostReply`, `ActCall`, `ActReply`, `BusErrorWire`, `HandlerSet`, `HandlerMode`, `ModuleKind`, `CompiledModule`. From 03: `validate_manifest`, `validate_automation`, `ValidatedTopic`, `ValidatedEntry`, `EntryContract::change_from`, `ContractChange`, `Bundle`, `name_skeleton`, `check_identifier`, `split_topic`. From 04: the repositories (00 "bkbus-store"), with weighted `window_*` methods.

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
    pub fn on_compile(&self, f: impl Fn(&CompileRequest) -> Result<CompiledModule, CompileError> + Send + Sync + 'static);
    pub fn set_engine_build(&self, build: Result<String, CompileError>);   // what engine_build() returns next (default Ok("fake-1"))
    pub fn requests(&self) -> Vec<InvocationRequest>;
    pub fn replies(&self, invocation_id: &str) -> Vec<Result<HostReply, BusErrorWire>>;
    pub fn calls(&self) -> Vec<FakeCall>;        // Compile, Cached, Evict, Retire, Forget, DryRun, in order
    pub async fn end(&self, invocation_id: &str, end: InvocationEnd);
}
```
`Node::start` construction order: create the command channel, build `RouterHostCalls` from its sender, build `WorkerPool::new(pool_cfg, Arc::new(router_host_calls))`, start the actor with `Arc<dyn InvocationBackend>` = the pool. `Node::start_with` (tests) takes the store, backend and clock.

**Produced (beyond 00):**

```rust
// router/mod.rs
pub(crate) struct RouterCtx<'a> {          // what every part receives; built per command turn
    pub tx: &'a mut WriteTx<'a>,
    pub clock: &'a dyn Clock,
    pub now: Instant,                      // read once per turn
    pub now_ms: i64,                       // wall ms, read once per turn (expiry, records)
    pub wnow_ms: i64,                      // WindowClock reading for rolling windows (gap #18)
    pub limits: &'a Limits,
    pub state: &'a mut StateCow,           // Arc<NodeSnapshot> + make_mut; the new snapshot is published by Effect::PublishSnapshot
    pub sessions: &'a Sessions,            // lookups only: conns_of(participant), info(conn), serves_entry(conn, entry, version), serves_actions(conn)
    pub effects: &'a mut Effects,          // post-commit queue
    pub wake_finals: &'a mut Vec<(String, WakeFinal)>,   // through on_wake_final; drained after each part call
    // ext(07b): pub trace: &'a mut TraceState,
}
impl RouterCtx<'_> {
    pub fn on_wake_final(&mut self, wake_id: &str, f: &WakeFinal);  // queued; Router drains it into RouterPart::on_wake_final
    pub fn grants_changed(&mut self, grantee: &Grantee);              // queues one grantsChanged per grantee per turn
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
    Prepare(PrepareJob),                       // hand work to the preparation pool: Register, Propose, Activate (07a), Compile (07b, after a restart)
    OwnerNotice { cause: String, text: String }, // 07a writes an inbox row; replaced by 07c Task 1 (interruption budget)
}
pub(crate) struct Effects { /* Vec<Effect>; cleared on rollback, run in order after commit */ }

/// Lifecycle hooks. Every method has a no-op default. Router calls the parts in a fixed order:
/// 08b Pairings, 07b Dispatch, 09 Wakes, 07c Actions; on_ack tries Wakes, then Actions, and stops at the first `true`;
/// on_serve stops at the first Err. After each command every part gets finish_turn(committed).
pub(crate) trait RouterPart: Send {
    fn on_serve(&mut self, ctx: &mut RouterCtx, conn: ConnId, participant: &str, p: &ServeParams) -> Result<(), BusError> { Ok(()) }  // parts in order; the first Err stops the chain
    fn on_ack(&mut self, ctx: &mut RouterCtx, conn: ConnId, p: &AckParams) -> bool { false }
    fn on_conn_closed(&mut self, ctx: &mut RouterCtx, conn: ConnId) {}
    fn on_tick(&mut self, ctx: &mut RouterCtx) {}
    fn on_paused(&mut self, ctx: &mut RouterCtx) {}                                   // §5.4, §11.6
    fn on_grantee_blocked(&mut self, ctx: &mut RouterCtx, g: &Grantee) {}             // disabled, suspended, removed, deleted
    fn on_target_inactive(&mut self, ctx: &mut RouterCtx, participant: &str) {}
    fn on_grants_changed(&mut self, ctx: &mut RouterCtx, ch: &GrantChange) {}         // revoked, expired, suspended, deleted, carried
    fn on_topic_version(&mut self, ctx: &mut RouterCtx, topic: &str, active: Option<u32>) {}  // new active version or removal
    fn on_contract_change(&mut self, ctx: &mut RouterCtx, participant: &str, entry: &str) {}
    fn on_automation_activated(&mut self, ctx: &mut RouterCtx, id: &str, old: Option<Hash>, new: Hash) {}
    fn on_resume_listener(&mut self, ctx: &mut RouterCtx, g: &Grantee, listener_id: &str) {}
    fn on_wake_started(&mut self, ctx: &mut RouterCtx, invocation_id: &str, req: &WakeRequest, acc: &WakeAccepted) {} // 07c records per-wake intent
    fn on_wake_final(&mut self, ctx: &mut RouterCtx, wake_id: &str, f: &WakeFinal) {}
    fn on_action_ended(&mut self, ctx: &mut RouterCtx, execution_id: &str, outcome: &OutcomeKind) {}  // 07b calls it when an action invocation ends; 07c closes the execution
    fn reconcile_at_start(&mut self, ctx: &mut RouterCtx) {}
    fn shutdown(&mut self, ctx: &mut RouterCtx) {}
    fn finish_turn(&mut self, committed: bool) {}   // after every command's commit (true) or rollback (false): drop or keep staged in-memory changes (09 stages wake state)
}
pub(crate) enum OutcomeKind { Ok, Error, Trap, Timeout, RefusedDownstream, NotAdmitted, StartFailed, LoadFailed, Crashed }  // 07b classifies
pub(crate) struct GrantChange { pub grant: GrantView, pub kind: GrantChangeKind /* Revoked | Expired | Suspended(reason) | Deleted | Carried */ }

// router/wake_port.rs: the types of 00's Wakes block, owned here so 07b and 07c compile before 09
pub struct WakeRequest { pub waker: Grantee, pub participant: String, pub entry: String, pub entry_version: Option<u32>,
    pub payload: Value, pub key: KeySpec, pub origin: TraceParent, pub listener: Option<ChainEntry> }        // 00's fields
pub enum KeySpec { Explicit(String), Default { cause_id: String, listener_id: String, ordinal: u32 }, None }
pub struct WakeAccepted { pub wake_id: String, pub repeated: bool, pub trace_warning: Option<TraceWarning> }
pub enum WakeFinal { Acked, AckedError(String), AckTimeout, HoldExpired, ContractChanged, Revoked, ConnectionLost, LostInRestart, NotRunning }
// Trace parents are data here so WakeRequest compiles; 07b gives them meaning (derive_child) and 07c produces Token/Stale.
pub enum TraceParent { Root, Stale(TokenOrigin), Token(TokenOrigin), Node { node_id: String, ctx: TraceContext, names: Vec<ChainEntry> } }
pub struct TokenOrigin { pub origin_node_id: String, pub trace_id: String, pub generation: String, pub hops: u32,
    pub chain: Vec<ChainKey>, pub presenter: String }
pub(crate) trait WakePort: RouterPart { fn accept(&mut self, ctx: &mut RouterCtx, req: WakeRequest) -> Result<WakeAccepted, BusError>; }
pub struct StubWakes;   // records each WakeRequest; returns scripted results in order, then a fresh WakeAccepted; feature "testing"
impl StubWakes { pub fn script(&self, results: Vec<Result<WakeAccepted, BusError>>); pub fn requests(&self) -> Vec<WakeRequest>;
                 pub fn finish(&self, wake_id: &str, f: WakeFinal); /* reports through ctx.on_wake_final in the next Tick */ }
```

**Extension points.** Later units add to 07a's files only at marked lines: `// ext(07b)`, `// ext(07c)`, `// ext(09)`. They are: the `RouterCtx` field above; one field per part in `Router` (`dispatch: Dispatch` 07b, `actions: Actions` 07c; `wakes: Box<dyn WakePort>` exists from 07a with `StubWakes`, and 09 sets the real `Wakes` in `Node::start`); the `Command` match arms; `testing.rs` helpers (07c adds `stub_wake_token`, `activate_action`); and for 08b (`// ext(08b)`): the variant `Command::Pairing(pairing::PairingCmd)`, the part `pairing: Pairings` in `Router` (a `RouterPart` using `on_tick` and `on_conn_closed`), the merge of its rows in `dev_requests`, and the `StoreReader` the `Node` keeps for `is_paired`. 07a defines **every** `Command` variant 00 implies (one per `Session` method, per `Node` router command, plus `Admit`, `HostCall`, `Ended`, `Tick`, `RegisterPrepared`, `ProposePrepared`, `DecidePrepared`, `Shutdown`). An arm whose handler belongs to a later unit calls a named stub in `router/mod.rs`'s `stubs` section, which the later unit deletes when it routes the arm to its own file:

| Arm | Stub behaviour in 07a | Replaced by |
|---|---|---|
| `Publish`, `Kv` | `not-permitted` "not in this build" | 07b Tasks 3, 6 |
| `Admit` | unknown invocation → `Ineligible("unknown invocation")` | 07b Task 5 |
| `HostCall` | unknown invocation → `not-permitted` | 07b Task 5 |
| `Ended` | dropped | 07b Task 5 |
| `Notify` | `not-permitted` | 07c Task 2 |
| `DevActivateAction`, `DevInbox`, `DevTrace` | `not-permitted` / empty | 07c Tasks 3, 1 |
| `Wake` | `wakes.accept` (StubWakes in 07a) | 09 (real `Wakes`) |

```rust
// grantee.rs
pub enum Grantee { Participant(String), Automation(String) }   // as_str(): id or "owner/<id>"; FromStr
impl Grantee { pub fn to_id(&self) -> GranteeId; }             // also From<&Grantee> for GranteeId; DryRun has no Grantee

// requests.rs
pub fn request_key(grantee: &Grantee, r: &RequestKeyInput) -> String; // hex SHA-256 of canonical {grantee, capability, object, view?, fields? (sorted)}

// consent.rs
pub fn share_for(max_per_hour: u32, n: u32) -> u32;            // max(1, max_per_hour / n), §13.7; 09 uses it at wake time
pub(crate) enum Coverage { Covered, CoveredNewRevision /* entry narrowing */, Suspend(&'static str /* reason */) }
pub(crate) fn contract_check(grant: &GrantView, current: &ContractRef) -> Coverage;  // 00 "Contracts and versions"

// node.rs: router commands behind OwnerOps (10a). OwnerOps's own names are in 00.
impl Node {
    pub fn identity(&self) -> &NodeIdentity;
    pub fn snapshot(&self) -> Arc<NodeSnapshot>;                                    // no actor turn
    pub async fn open_session(&self, key_spki: Vec<u8>, conn: ConnInfo) -> Result<Session, BusError>; // an actor turn running session::open_in_actor; no row → not-paired
    pub async fn propose(&self, p: ProposeInput) -> Result<ProposeResult, BusError>;
    pub async fn automation_status(&self, id: &str) -> Result<AutomationStatus, BusError>;
    pub async fn automation_export(&self, id: &str) -> Result<(Hash, BTreeMap<String, Vec<u8>>), BusError>;
    pub async fn disable_automation(&self, id: &str) -> Result<(), BusError>;
    pub async fn pause(&self) -> Result<(), BusError>;
    #[cfg(feature = "dev-approval")] pub async fn dev_requests(&self) -> Vec<DevRequest>;    // pairing and conflict rows (08b), consent, automation-group, launch-target, rename rows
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
`ProposeInput { members: Vec<(BTreeMap<String, Vec<u8>> /* decoded files */, Option<Hash> /* replaces */)>, title: Option<String>, origin: Value /* proposer hint, §9.6 */ }`. `DevRequest`, `DevRow`, `ShownHashes`, `DevDecision`, `DevDecideResult` are 00's; `DevRequestKind` is `Pairing | PairingConflict | Consent | AutomationGroup | LaunchTarget | Rename`. `pub const DEV_APPROVAL: bool = cfg!(feature = "dev-approval");` is defined in `bkbus-core`'s `lib.rs` by 07a. A consent request groups one grantee's open rows; an automation-group request is one proposal; a launch-target request is one participant's stored `launch`; a rename request is one participant's pending name.

**Test harness (`testing.rs`, feature `testing`):**

```rust
pub struct TestNode { /* TempDir, Node, TestClock, FakeBackend, StubWakes */ }   // in-memory store by default
impl TestNode {
    pub async fn new() -> TestNode;
    pub async fn on_disk(dir: &Path) -> TestNode;            // store file in dir; restart() reopens it from disk without shutdown (a crash)
    pub async fn with_pool(pool: PoolConfig) -> TestNode;   // real WorkerPool, for 10a's dry-run tests
    pub fn node(&self) -> &Node;
    pub fn store(&self) -> &Store;                          // direct reads and seeding in tests
    pub async fn tick(&self);                               // runs one Tick turn now
    pub fn clock(&self) -> &TestClock;                      // advance(d) moves both clocks; TestClock::jump_wall(±d) moves only the wall clock
    pub fn fake(&self) -> &FakeBackend;
    pub fn wakes_stub(&self) -> &StubWakes;
    pub fn recording_part(&self) -> &RecordingPart;         // a RouterPart appended last that records each hook call
    pub fn fail_next_commit(&self);                         // the next store.write returns Err after its writes (rollback tests)
    pub async fn participant(&self, manifest_json: &str) -> TestParticipant;  // seeds participant + primary component rows (stub for pairing: replaced by 08b, which pairs over the wire), opens the session, registers
    pub async fn seeded_session(&self, participant_id: &str, primary: bool, key: &[u8]) -> Session;  // seeded binding only, no register; the same key opens further connections of that component
    pub async fn seed_grant(&self, grantee: &Grantee, req: &Request) -> String;          // build_grant in an actor turn without approval; returns the grant ID
    pub async fn automation(&self, bundle_files: BTreeMap<String, Vec<u8>>) -> String;   // proposes; returns the automation ID
    pub async fn proposal_origin(&self, proposal_id: &str) -> Value;                     // the stored origin hint (10a's peer tests)
    pub async fn approve_all(&self, grantee: &Grantee);     // feature dev-approval: dev_requests, then dev_decide on every open row with the shown hashes
    pub async fn hosted_wake(&self, automation: &str, req: WakeRequest) -> Result<WakeAccepted, BusError>;  // wakes.accept in an actor turn
    pub async fn restart(&mut self);                        // same store, new actor, without shutdown (crash)
    pub async fn restart_graceful(&mut self);               // stop_actor(true), then restart
    // ext(07c): activate_action, stub_wake_token
}
impl TestParticipant {
    pub fn session(&self) -> &Session;
    pub async fn open_session(&self) -> Session;            // another connection of the same component key
    pub async fn reregister(&self, manifest_json: &str) -> Result<RegisterResult, BusError>;
    pub fn key_pkcs8(&self) -> &[u8];                       // the seeded component key (08b and 11 reuse it)
}
```

## Limits (exact slice defaults, `limits.rs`)

```rust
pub struct Limits {
    pub payload_bytes: usize,            // 65_536
    pub manifest_bytes: usize,           // 262_144 (256 KiB serialized)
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
    pub removal_suspension_ms: i64,      // 30 days
    pub decline_memory_ms: i64,          // 30 days
    pub token_ttl_ms: i64, pub action_token_ttl_ms: i64, pub token_max_len: usize,   // 24 h, 1 h, 4_096
    pub interruptions_per_cause_ms: i64, pub interruptions_per_hour: u32,             // 600_000, 10
}
```
`TokenBucket { rate_per_s: f64, capacity: f64 }`, `fn take(&mut self, now: Instant) -> Result<(), Duration /* retry after */>`, monotonic.

`WindowClock` (gap #18, clock-jump policy): a non-decreasing millisecond clock for rolling windows. While the process runs, `wnow = high_water + (monotonic elapsed since the last reading)`, so a wall-clock jump in either direction is ignored and sleep does not count (§8.5). At start, `wnow = max(wall_ms, high_water)`, where `high_water` is persisted in meta `window_clock_ms`, which 04's `window_add` raises in the same transaction (07a never writes it directly). Time can therefore never run backwards for a window, so an entry is never counted as younger than it is, and a forward jump while running cannot release entries early. The only accepted gap: a forward wall jump while the bus is stopped counts as elapsed time.

`RollingWindow` wraps 04's `window_add`, `window_sum`, `window_free_at`, `window_oldest(bucket, since)` and `window_prune`: `fn check(tx, bucket, limit, weight, wnow) -> Result<(), i64 /* retryAfterMs */>` (`window_sum` over the last 60 min plus `weight` must not exceed `limit`; `retryAfterMs` from `window_free_at`, the time enough weight ages out), `fn record(tx, bucket, weight, wnow)`, `fn admit` = check then record. Count limits use weight 1; the register byte budget uses the submitted bytes. 09 uses `check` on two buckets before recording either. A refusal becomes `BusError { code: RateLimited, data: {"retryAfterMs": n} }`.

---

### Task 1: actor skeleton, clock, limits, identity, backend trait, pause, effects

**Files:** create `clock.rs`, `limits.rs`, `grantee.rs`, `identity.rs`, `backend.rs`, `node.rs`, `snapshot.rs` (types and accessors, empty tables), `testing.rs` (skeleton: `new`, `on_disk`, `node`, `store`, `tick`, `clock`, `fake`, `wakes_stub`, `fail_next_commit`, `recording_part`, `restart`, `restart_graceful`), `router/mod.rs`, `router/wake_port.rs`, `router/load.rs`. Test: `crates/bkbus-core/tests/actor.rs`.

**Interfaces (produces):** `Node::start`, `Node::start_with`, `Node::identity`, `node_id`, `public_key_der`, `Node::snapshot`, `Node::pause`, `dev_resume(Resume::Bus)`, `RouterHostCalls`, `FakeBackend`, `StubWakes`, `RouterCtx`, `Effects`, `RouterPart`, `Grantee::to_id`. `identity.rs`: `pub struct NodeIdentity { pub spki_der: Vec<u8>, pub node_id: String, pkcs8_der: Zeroizing<Vec<u8>> }`, `NodeIdentity::load_or_create(store: &Store) -> Result<NodeIdentity>`, `pub fn pkcs8_der(&self) -> &[u8]`, `pub fn node_id_for(spki_der: &[u8]) -> String`. The node key (P-256 from `p256` and `OsRng`, PKCS#8 DER in sealed meta `node_key_pkcs8` through 04's `sealed_meta_put`/`sealed_meta_get`) and the node ID (`n_` + lowercase unpadded base32 of the first 16 bytes of SHA-256 of the SPKI, §14.2) are created here. 08 adds TLS on top and creates no keys.

`NodeSnapshot` implements 00's accessors (`paused`, `participant`, `participants`, `topic`, `topics`, `entry`, `automation`, `automations`, `grants_of`, `grants_on`, `requests_of`). `ParticipantView` carries `enabled_by_participant`, `suspended_by_owner`, `removed_at_ms`, `approved_name`, `pending_name`, `launch: Option<Launch>` with `launch_approved: false`, `active_content_hash`. The router keeps its catalogue in an `Arc<NodeSnapshot>` changed copy-on-write (`Arc::make_mut`) and publishes it through a `tokio::sync::watch` channel by `Effect::PublishSnapshot`.

- [ ] **Step 1: tests:**
  - `node_id_derivation` (known SPKI → known `n_…` string; vector computed with `python3 -I` in the test comment);
  - `node_key_persists_across_restart` (`TestNode::on_disk(dir)`, `restart`);
  - `commands_run_in_order` (100 `Command::Probe { n }`, a `testing`-only variant that returns the actor's turn counter: replies come back strictly increasing in send order);
  - `pause_persists_and_resumes` (`pause()` → `snapshot().paused()`; after `restart` still paused; `dev_resume(Resume::Bus)` clears it; `recording_part` saw `on_paused` once);
  - `finish_turn_reports_commit_and_rollback` (`recording_part` sees `finish_turn(true)` after a committed command and `finish_turn(false)` after one run with `fail_next_commit`);
  - `serve_stops_at_first_part_error` (a `testing` part returning `Err` from `on_serve`: the reply is that error and `Sessions` records no `notificationActions` flag);
  - `effects_run_only_after_commit` (a `testing` command that queues `Effect::Send` and `PublishSnapshot` then commits: the session receives the notification after the reply; with `fail_next_commit` the same command produces neither, and the snapshot `Arc` is the same pointer as before);
  - `token_bucket_refill` (capacity 1_000 at 100/s: 1_000 takes pass, the next fails with retry ≈ 10 ms; after `clock().advance(10ms)` one more passes);
  - `rolling_window_true_max` (limit 10/h, weight 1: 10 at t=0 pass, the 11th at t=59 min fails with `retryAfterMs` = 60_000, at t=60 min it passes);
  - `rolling_window_weighted` (limit 64 MiB: 60 MiB then 5 MiB → the second is refused; 4 MiB passes);
  - `window_clock_ignores_wall_jumps_while_running` (record 10 at t=0; `jump_wall(+2h)`: the 11th is still refused; `jump_wall(-3h)`: an entry recorded now is not counted as younger than the first ten when they age out at t=60 min of monotonic time);
  - `window_clock_never_runs_backwards_across_restart` (`on_disk`; record at high water H; `jump_wall(-1h)`; `restart`: `wnow_ms` ≥ H);
  - `admit_and_host_call_for_unknown_invocation_refused` (FakeBackend scripted with `Admit` for an invocation ID the router never started → `AdmitRefusal::Ineligible`; a `CallWithTicket` → `not-permitted`; both answered by the actor through `RouterHostCalls`);
  - `grantee_to_id` (`owner/x` → `GranteeId::Automation("x")`, `com.a` → `Participant`);
  - `stub_arms_answer` (`Session::publish` on a seeded session → `not-permitted` "not in this build"; the test is deleted by 07b Task 3).
- [ ] **Step 2:** `cargo test -p bkbus-core --features testing --test actor` → fails.
- [ ] **Step 3:** implement. Actor loop: `select!` over the command channel (which also carries `Admit`, `HostCall` and `Ended` from `RouterHostCalls` and spawned tasks, and `*Prepared` from the preparation pool) and a 100 ms `Tick` interval. Each command: read `now`, `now_ms`, `wnow_ms` once; open `store.write`; build `RouterCtx`; run the handler; after each part call drain `wake_finals` into `RouterPart::on_wake_final` of every part; commit; call `finish_turn(true)` on every part; then run `Effects` in order. On `Err` the transaction rolls back, `Effects` are dropped, the `StateCow` is reset to the pre-turn `Arc`, and every part gets `finish_turn(false)`, so parts that stage in-memory changes during a turn (09's wake state) drop them. `Tick` runs grant expiry (added in Task 6: `grants_expired(now_ms)`, and `next_grant_expiry` to skip work), record expiry and window pruning (`window_prune` before `wnow - 60 min`), then `RouterPart::on_tick`. `load.rs` rebuilds the snapshot from the store at start and calls `reconcile_at_start` on each part.
- [ ] **Step 4:** pass, clippy clean. **Step 5:** commit `07a: router actor skeleton, limits, clock, identity`.

### Task 2: requests, request keys, dispositions, Pending view

**Files:** `router/requests.rs`, test `tests/requests.rs` (pure functions over a `NodeSnapshot` built with `snapshot::testing::SnapshotBuilder`, no actor).

**Interfaces (produces):**
```rust
pub(crate) enum DerivedRequest { Subscription { listener_id: String, topic: String, view: String, fields: Option<Vec<String>> }, Explicit(Request) }
pub(crate) enum RequestDisposition { Implicit, Pending, WaitingObject, Forbidden, Declined, AutoApproved /* never in v1 */ }
pub(crate) fn derive_requests(s: &NodeSnapshot, grantee: &Grantee, subs: &[SubscriptionRow], explicit: &[Request], declined: &dyn Fn(&str) -> bool) -> Vec<(DerivedRequest, RequestDisposition)>;
pub(crate) fn reevaluate_waiting(ctx: &mut RouterCtx, object: &str);   // every grantee's requests naming `object`, in the caller's transaction
pub(crate) fn pending_view(s: &NodeSnapshot, grantee: &Grantee) -> Vec<Pending>;   // what grants() and register return
pub(crate) fn listener_statuses(s: &NodeSnapshot, grantee: &Grantee) -> Vec<ListenerStatus>;
```
Rules:
- A subscription to the grantee's own topic is `Implicit`.
- Another publisher's topic: the capability comes from its mode (dispatch → `observe`; collect and pipe → `Forbidden`, reason "M4/M5"). `Pending` if the policy permits it, `Forbidden` if not, `WaitingObject` if the topic does not exist.
- `trigger`, `wake` and `notify` requests are judged the same way (`wake` against the entry's `wakeableBy`). `export` and `import` → `invalid-manifest` at register (§11.1).
- `Pending` shows `Pending`, `WaitingObject` and `Forbidden` identically, in the shape the participant wrote (§11.3, Appendix C `Pending`). A declined request (participants) is remembered for 30 days per `request_key` and not re-offered.
- **Target-driven re-evaluation (#3).** When a topic or entry appears, changes version or is removed, `reevaluate_waiting(ctx, object)` recomputes the disposition of every stored request naming it (`requests_naming(object)`), for every grantee, in the same transaction (`set_request_state`): `WaitingObject` → `Pending` or `Forbidden` when it appears; back to `WaitingObject` when it is removed. The participant's `Pending` view does not change (it cannot tell them apart); `dev_requests` shows the new state at once.

- [ ] **Step 1: tests:**
  - `own_topic_subscription_is_implicit`;
  - `missing_topic_waits_and_looks_pending`;
  - `forbidden_view_looks_pending_to_participant` (`pending_view` returns the same `Pending::Subscription` for a forbidden request and an open one);
  - `request_key_sorts_fields` (`["b","a"]` and `["a","b"]` → same key);
  - `request_key_differs_by_fields`;
  - `declined_not_reoffered_for_30_days` (advance 30 days + 1 ms: offered again);
  - `waiting_request_becomes_pending_when_topic_appears` (grantee A waits on B's topic; `reevaluate_waiting` after B's topic is added → `Pending`; if B's policy forbids the view → `Forbidden`);
  - `removed_topic_sends_request_back_to_waiting`;
  - `export_request_rejected` (`InvalidManifest`).
- [ ] **Steps 2–5:** run (fail), implement, run (pass), commit `07a: requests and request keys`.

### Task 3: grant records, contract check, wake shares

**Files:** `router/consent.rs` (grant building, `contract_check`, `share_for`), test `tests/consent.rs` (over `SnapshotBuilder` and an in-memory store transaction).

**Interfaces (produces):**
```rust
pub(crate) fn build_grant(s: &NodeSnapshot, grantee: &Grantee, req: &DerivedRequest, approval_id: &str, approved_for_version: &str, now_ms: i64) -> Result<GrantRow, BusError>;
pub(crate) fn contract_check(grant: &GrantView, current: &ContractRef) -> Coverage;
pub(crate) fn write_revision(ctx: &mut RouterCtx, grant: &GrantView, current: &ContractRef, reason: &str);  // revision + 1, same originalApprovalId
pub fn share_for(max_per_hour: u32, n: u32) -> u32;
pub(crate) fn shares_after_approval(s: &NodeSnapshot, entry: &str, new_grantee: &Grantee) -> BTreeMap<String /* grantee */, u32>;
```
`build_grant` fills every §11.2 field:
- `schemaVersion`; `viewFields` (the effective field set, sorted); `fieldSchemaHashes` (`CompiledSchema::field_hashes` restricted to those fields); `payloadSchemaHash` (trigger); the topic or entry `contract_hash` it was approved against (00, gap #9);
- `entryContract` and `wakeLimitPerHour` (wake: `share_for(maxPerHour, n)`, `n` counting grantees with a `wake` grant for the entry, the new one included; approval updates the others' shares in the same transaction and writes a revision for each);
- `policySnapshot`: the fields relevant to the capability (§6.5 list), as declared, defaults kept symbolic;
- `targetStatus` (`{verified:false, provenance:"unverified"}` for slice participants, `{verified:true, provenance:"owner"}` for automations);
- `revision: 1`, `originalApprovalId`, `approvedForVersion`, `approvedAt`, `expiresAt: None`, `suspended: false`.

`contract_check(grant, current)` (one function for participant installs and automation activation, 00 "Contracts and versions"):
- a suspended grant → `Suspend(its existing reason)`: it stays suspended across versions and rollbacks until the owner reviews it (§6.5);
- topics: the same contract hash → `Covered`; any other → `Suspend("schema-version")` (M1: any change suspends, §20);
- entries: `EntryContract::change_from(grant's recorded contract)`: `Same` → `Covered`; `Narrowing` → `CoveredNewRevision` (the revision records the lowered `maxPerHour` or `activates: false` and the share recomputed from the new `maxPerHour`); `Changed` → `Suspend("entry-contract")`.

- [ ] **Step 1: tests:**
  - `grant_record_fields_for_observe` (C.1 `task.created` view `summary`: `viewFields == ["attributes","revision","taskId","title"]`, `fieldSchemaHashes` has those 4 keys, the topic contract hash is recorded);
  - `policy_snapshot_observe_has_only_relevant_fields` (keys exactly `grantableViews.observe`, `triggerableBy`);
  - `wake_grant_records_entry_contract_and_share` (`maxPerHour` 20, second grantee → both shares 10; third → 6);
  - `share_formula` (`share_for(20,2)==10`, `share_for(20,3)==6`, `share_for(2,3)==1`; §13.7);
  - `contract_check_topic_same_hash_covered`, `contract_check_topic_new_version_suspends`;
  - `contract_check_entry_narrowing_new_revision` (lower `maxPerHour`: revision 2, same `originalApprovalId`, share recomputed);
  - `contract_check_entry_doc_change_suspends`;
  - `suspended_grant_stays_suspended_on_covered_version` (suspended for `removed`, re-declared with the same contract → still `Suspend("removed")`).
- [ ] **Steps 2–5**, commit `07a: grant records, contract check, wake shares`.

### Task 4: preparation boundary; register, unregister, setEnabled

**Files:** `router/prepare.rs`, `router/register.rs`, `session.rs`, `testing.rs` (`participant`, `seeded_session`, `seed_grant`), `node.rs` (`open_session`), test `tests/register.rs`.

**Interfaces (produces):** the handlers behind `Session::register/unregister/set_enabled/grants/serve/ack/close` (00), `Node::open_session`, and `pub(crate) fn install_topics(ctx, publisher: &Grantee, topics: &[ValidatedTopic]) -> Result<(), BusError>` and `install_entries(ctx, participant, entries: &[ValidatedEntry])`, shared with automation activation (Task 7). `serve` calls `RouterPart::on_serve` on each part in order and stops at the first `Err`, which is the reply; only if every part returned `Ok` does it record the connection's served entries and `notificationActions` flag in `Sessions`; `ack` runs the `on_ack` chain (an unclaimed ack returns `Ok(())` and does nothing, B.2); `close` removes the connection and calls `on_conn_closed`.

`open_session(key_spki, conn)` runs `session::open_in_actor(ctx, key_spki, conn)` in an actor turn: the active component row for the key (04 `component_by_key`) gives the participant and whether the component is primary; no row → `not-paired`. The participant is never taken from params. 08b's pairing commit calls the same function.

**`register(session, RegisterParams)`** runs in three steps (00 "Actor work boundary"):

*Turn A (actor, `Command::Register`), its own committed transaction:*
1. Only the primary component may call it (`NotPermitted`). Allowed while paused or inactive (§5.4).
2. Size before decoding: the manifest at most 256 KiB serialized, the bundle's base64 text at most `ceil(2 MiB / 3) × 4` (`TooLarge`).
3. Charge `register-bytes:<participant>` with weight = manifest bytes + bundle text bytes, **committed even if the rest fails**. Over 64 MiB in the window → `RateLimited`.
4. `manifest.id` (a string field of the already-parsed params) must equal `Session::participant()`, else `IdentityMismatch`. Nothing has derived a topic name, namespace or path from it yet.
5. Calls are serialized per participant (§5.4): a second `register` from the same participant waits in a per-participant FIFO until the first's turn C has run.
6. `Effect::Prepare(PrepareJob::Register { participant, manifest, bundle_b64 })`.

*Preparation (outside the actor, `prepare.rs`, at most `prepare_concurrency` = 2 jobs at once, FIFO beyond):* base64-decode, `Bundle::from_zip` (§9.5 limits), `validate_manifest` (03, schemas compiled). A non-empty `listeners` → `InvalidManifest` ("hosted participant listeners arrive in M2", gap #5). The result goes back as `Command::RegisterPrepared`.

*Turn C (actor, `Command::RegisterPrepared`), one transaction; re-check everything preparation assumed:*
1. The session is still open and the participant still bound and not removed; otherwise drop the result (the caller gets `not-paired`).
2. Label active with the same content hash → no-op: return the current state; no `register:` window charge (§5.4).
3. Apply the 10/h window `register:<participant>` (`RateLimited`).
4. Label already recorded with a different hash → `ImmutableVersion`. A recorded, non-active (label, hash) is a rollback, M2 → `InvalidManifest` (gap #11).
5. Topics, against `topic_versions` (with full contract hashes): the mode never changes (also across removal); the same `schemaVersion` with a **different contract hash** → `SchemaVersionConflict` (04's `put_topic_version` returns `Conflict`, mapped here); a new contract needs a `schemaVersion` above the highest ever recorded → else `SchemaVersionConflict`.
6. Entries, against `entry_versions` (with `EntryContract` and contract hash): `change_from` the active (or last removed) contract: `Same` → unchanged; `Narrowing` with the same version → allowed; `Changed` → the version must be above the highest ever recorded, else `InvalidManifest`.
7. Counts: topics ≤ 64, entries ≤ 32, pending requests ≤ 64 (`InvalidManifest`).
8. Name: a `name` different from the approved display name is stored with `set_pending_name` (rename row, Task 5); `ParticipantView.approved_name` does not change.
9. `launch`: stored with `set_launch_target` as an **unapproved** launch target (00 slice rule, #16); a changed `launch` replaces the stored unapproved one. Never refused for being present.
10. Install: `put_manifest_version`, `set_active_manifest`; `put_bundle` (idempotent); `install_topics` (`upsert_topic`, `put_topic_version`) and `install_entries` (`upsert_entry`, `put_entry_contract`, which also records a narrowing under the same version):
    - a new active topic version: for every grant on the topic, `contract_check` (Task 3), and suspend or carry over; call `on_topic_version`, which 07b uses to discard queued events of the superseded version (recorded as drops);
    - an entry whose contract changed: suspend or revise its `wake` grants per `contract_check`; call `on_contract_change` (09 fails or discards held and in-flight wakes);
    - dropped topics and entries: `active_version = NULL`, `removed_at`; suspend the grants others hold on them for 30 days (reason `removed`); call `on_topic_version(topic, None)` or `on_contract_change`. Re-declared within 30 days: restored only as *suspended for owner review*, never active (gap #16). Mode and highest version are remembered permanently;
    - the previous active bundle is released with `release_bundle(hash)`, which deletes the row only if `bundle_referenced(hash)` is false (no participant's active manifest version and no active or proposed automation version uses it).
11. Re-derive requests (Task 2); revoke the grants the participant holds that no request of the new version uses; store the requests; `reevaluate_waiting` for every topic and entry that appeared, changed or was removed.
12. Audit `manifest.installed {participant, label, contentHash, bundleHash}`. Queue `GrantsChanged` for the participant and for every grantee whose grants changed, and `PublishSnapshot`.

**`unregister`:** remove the participant's topics (mode and highest version kept), entries, KV namespace, requests and the grants it holds; suspend for 30 days the grants others hold on its topics and entries (`on_grants_changed` for each, `on_topic_version(_, None)`, `on_contract_change`); `on_grantee_blocked` and `on_target_inactive`; retire its component keys; queue `CloseConn` for its sessions (`not-paired` afterwards); keep the binding 30 days (`removed_at_ms`).

**`setEnabled(false)`:** set `enabled_by_participant = false`; call `on_grantee_blocked` (07b discards the queued events of listeners whose grantee is this participant, none in the slice; 09 discards its held wakes) and `on_target_inactive` (refuses triggers on its topics and wakes to its entries through `authorize` step 3). Grants are kept. `setEnabled(true)` re-enables.

- [ ] **Step 1: tests:**
  - `c1_tasktray_registers_with_bundled_schemas` (fixture `conformance/fixtures/participants/tasktray/`, Appendix C.1 verbatim **with `launch`**: Ok; topics `…/task.created` and `…/task.status-changed` at v1; the entry `task.update` installed with its contract; `snapshot().participant(..).launch` is `Some` and unapproved);
  - `register_other_participant_id_identity_mismatch` (a seeded primary session for `com.bearingkind.gmailtray` registers the TaskTray manifest: `IdentityMismatch`; no topic, entry, KV namespace or request exists under either ID; the gmailtray byte window holds the charge; the stub is replaced by 08, which re-runs it over the wire);
  - `byte_budget_charged_before_decoding` (a 3 MiB undecodable base64 bundle: refused, and the window holds 3 MiB; repeated until the 64 MiB budget refuses with `RateLimited` before preparation runs, which FakeBackend-independent counters on `prepare.rs` show);
  - `same_label_same_hash_is_noop_and_free` (11 identical registrations within an hour all succeed);
  - `eleventh_change_in_hour_rate_limited`;
  - `same_label_other_hash_immutable`;
  - `same_topic_version_other_contract_conflict` (only `doc` of `task.created` changes, `schemaVersion` kept → `SchemaVersionConflict`; likewise a changed view or policy);
  - `mode_change_rejected`, `version_must_increase`;
  - `new_version_suspends_all_grants_on_topic` (an observe grant held by `owner/x`, written with `seed_grant` → suspended, reason `schema-version`; `recording_part` saw `on_topic_version`);
  - `entry_same_version_contract_change_invalid` (`doc` of `task.update` changes with version 1 kept → `InvalidManifest`);
  - `entry_narrowing_keeps_version_and_revises_grants` (`maxPerHour` 20 → 10, version kept: Ok; a `wake` grant written with `seed_grant` stays unsuspended, with revision 2 and share 10);
  - `entry_new_version_suspends_wake_grants` (`doc` changed with version 2: grant suspended `entry-contract`; `on_contract_change` called);
  - `dropped_topic_suspends_others_grants_30_days`;
  - `redeclare_keeps_grants_suspended_for_review` (topics and entries; re-declaring a removed entry with a changed contract and its old version → `InvalidManifest`);
  - `approved_name_kept_until_rename_confirmed` (register with a new `name`: `approved_name` unchanged, `pending_name` set);
  - `cli_component_cannot_register` (`NotPermitted`);
  - `listeners_rejected_in_m1`;
  - `register_allowed_while_paused`;
  - `rollback_leaves_nothing_visible` (with `fail_next_commit`, a registration that would suspend a grant: error returned; snapshot `Arc` unchanged; no `grantsChanged` on any session; FakeBackend saw no `retire`/`evict`; store tables equal to before except the committed byte charge);
  - `shared_bundle_survives_other_upgrade` (two participants whose manifests use byte-identical bundles; one upgrades to a new bundle: the shared bundle row remains and the other participant's schemas still load after `restart`);
  - `unregister_closes_sessions_and_keeps_binding`;
  - `set_enabled_false_calls_blocking_hooks` (`recording_part` saw `on_grantee_blocked` and `on_target_inactive`; grants kept).
- [ ] **Steps 2–5**, commit `07a: register, unregister, setEnabled with contract checks`.

### Task 5: approval binding: dev_requests, dev_decide, launch and rename rows

**Files:** `router/consent.rs` (`shown_for`, `dev_requests`, `dev_decide`), `node.rs`, `testing.rs` (`approve_all`), test `tests/approval.rs` (feature `dev-approval`).

`shown_for(row) -> ShownHashes` builds the canonical object of 00 "Approval binding" from **current** state: `{ granteeVersion, requestKey, view?: { fields, fieldHashes }, entryContract?, policy: <relevant fields as declared>, wakeShare?: { this, others: {grantee: share} }, target: { contractHash } }`. For a rename row: `{ granteeVersion, approvedName, pendingName }`. For a launch-target row: `{ granteeVersion, launch }`.

`dev_requests()` returns, sorted by request ID: the `Pairing` and `PairingConflict` rows of 08b's pairing part (merged here at an `ext(08b)` line; none before 08b), one `Consent` request per participant grantee with open rows (`Pending` dispositions, suspended grants awaiting review), one `AutomationGroup` request per open proposal (Task 7), one `LaunchTarget` request per participant with a stored unapproved `launch`, and one `Rename` request per participant with a `pending_name`. `Forbidden` and `WaitingObject` rows are listed with their real state (the owner channel hides nothing) but cannot be approved.

`dev_decide(DevDecision { request_id, approve, rows })`, in one actor turn and one transaction:
1. Unknown or superseded request → every row in `stale`, nothing written.
2. For each `(index, shown)`: recompute `shown_for` from current state and compare canonical forms. Declining compares only `requestKey`.
3. Consent requests: rows that match are applied (grant written, or decline recorded for 30 days); mismatches are `stale` and write nothing. Wake rows also write the other grants' new shares (revisions). Each applied row: audit `grant.approved` or `grant.declined`, `on_grants_changed(Carried)` where a revision replaced a suspended grant, `GrantsChanged` after commit.
4. `AutomationGroup` requests: Task 7 (all rows or none).
5. `LaunchTarget` requests: `NotPermitted` ("launch approval arrives with the launch plan"); nothing changes.
6. `Rename` requests: approve runs `confirm_rename` (after `name_skeleton` uniqueness is re-checked); decline clears it with `set_pending_name(id, None)`.
Returns `DevDecideResult { applied, stale }`; the next `dev_requests` shows stale rows with the change.

- [ ] **Step 1: tests (each changes state between `dev_requests` and `dev_decide`, then checks that nothing was written for the stale row and that a second round with fresh hashes applies it):**
  - `consent_row_stale_after_entry_doc_change` (Taskflow's `agent.run` registered v1; a participant requests `wake`; `dev_requests`; Taskflow registers `agent.run` v2 with a new `doc`; `dev_decide` with the old hashes → `stale == [i]`, no grant);
  - `consent_row_stale_after_field_schema_change` (the observed topic gets v2 changing a field inside the view);
  - `consent_row_stale_after_policy_change` (`triggerableBy` changes in a new version);
  - `consent_row_stale_after_grantee_manifest_change` (the grantee registers a new label with the same request);
  - `wake_row_stale_after_other_share_change` (a second grantee's `wake` grant is approved in between, so this row's share differs);
  - `unchanged_rows_apply_alongside_stale_ones` (two rows, one target changed: `applied == [0]`, `stale == [1]`);
  - `decline_needs_only_request_key` (target changed in between: the decline still applies);
  - `launch_target_listed_but_not_approvable` (C.1 TaskTray: a `LaunchTarget` request exists; `dev_decide` → `NotPermitted`; it stays listed);
  - `rename_row_applies_only_when_confirmed`;
  - `forbidden_row_not_approvable`;
  - `approve_all_helper_grants_everything_open`.
- [ ] **Steps 2–5**, commit `07a: approval binding`.

### Task 6: grant lifecycle: revocation, expiry, suspension, re-approval

**Files:** `router/consent.rs` (lifecycle functions), `router/mod.rs` (Tick calls expiry), test `tests/lifecycle.rs` (feature `dev-approval` for the re-approval case).

**Interfaces (produces):** `pub(crate) fn revoke(ctx, grant_id, kind: GrantChangeKind)`, used by `revoke_grant`, expiry and the register path; `suspend_participant`; `set_grant_expiry`.

Rules (00 "Identity and consent lifecycle"):
- **Revocation** deletes the grant (`delete_grant`; audit `grant.revoked`) and, for an owner revocation, records a decline of its request key for 30 days (spec-gaps #36). In the same transaction it calls `on_grants_changed(Revoked)`: 07b discards the affected listeners' queued events, 09 (through `on_grantee_blocked` for a `wake` grant) discards held wakes, 07c stops action records under a revoked `notify` grant. Then `GrantsChanged` for the grantee after commit.
- **Expiry** is revocation with kind `Expired`, run by Tick when `expiresAt ≤ now_ms` (wall clock, §8.5). The request returns to `Pending` and is offered again (no decline recorded).
- **Owner suspension** of a participant (`suspendedByOwner`) behaves like `setEnabled(false)` for hooks; grants are kept.
- Suspensions use `suspend_grant` or `suspend_grants_on_object`; removal of a grantee uses `delete_grants_of`; owner suspension of a participant updates its flags.
- **Re-approval** of a suspended grant (Task 5's `dev_decide` on its row) writes a new revision: `revision + 1`, same `originalApprovalId`, new `approvedAt`, current field hashes and contract hash, `suspended: false`.

- [ ] **Step 1: tests:**
  - `owner_revoke_calls_hooks_and_notifies_after_commit` (`recording_part` saw `on_grants_changed(Revoked)` in the revoking turn; the grantee session receives one `grantsChanged`; with `fail_next_commit` neither the hook's effects nor the notification appear);
  - `revoked_request_not_reoffered_30_days`;
  - `grant_expiry_is_revocation` (`set_grant_expiry(now + 1 h)`, `clock().advance(1h + 100ms)`: after the next Tick the grant is gone, the hook saw `Expired`, the request is `Pending` again, the grantee got `grantsChanged`);
  - `expired_wake_grant_blocks_waker` (a `wake` grant expires: `on_grantee_blocked` reached the wake part, which is `StubWakes`; stub: replaced by 09, whose revocation test asserts the held wakes are discarded);
  - `reapproval_writes_new_revision` (suspend by a new topic version, approve the row: revision 2, original approval ID kept);
  - `suspend_participant_keeps_grants_and_blocks`.
- [ ] **Steps 2–5**, commit `07a: grant lifecycle`.

### Task 7: automations: propose, supersession, activation, status, enable, delete

**Files:** `router/automation.rs`, `router/prepare.rs` (proposal and activation jobs), `testing.rs` (`automation`, `hosted_wake`), test `tests/automation.rs` (feature `dev-approval`).

**`propose(ProposeInput)`**, three steps:

*Turn A (actor), committed on its own, before any `Bundle` exists:* group size ≤ 10 (`InvalidManifest`); one token from the rolling `proposals` window (10/h, one per call whatever the group size) and the submitted bytes (sum of all file sizes) charged to the rolling `proposal-bytes` window (64 MiB/h, weighted), both committed even if the proposal later fails (`RateLimited`); `Effect::Prepare(PrepareJob::Propose)`.

*Preparation:* each member's file map through `Bundle::from_files` (§9.5 limits) and `validate_automation` (03); then a **preflight compile** through `backend.compile(CompileRequest { grantee: GranteeId::Automation(id), kind, files, entry, cache_key, wall_timeout })`, `cache_key` = `CacheKey::Js { grantee: "owner/<id>", bundle_hash, entry, engine_build }` or `CacheKey::Component { grantee, module_hash, engine_build }` with `engine_build` from `backend.engine_build().await` (never `PoolStats`); an error there fails the proposal like the matching `CompileError`. `CompileError::Load(e)` → `InvalidBundle` with `e`'s text; `CpuBackstop`/`WallTimeout` → `InvalidBundle` ("compile limit"); `NoCompileSlot` → `Overloaded`; `Worker(_)` → `InvalidBundle` with the reason. The preflight only predicts; activation binds (below).

*Turn C (actor), one transaction, re-checking:*
1. Each name unique among participants and automations by skeleton (`InvalidManifest`).
2. Every topic and entry named exists and the policy permits the request; otherwise the whole proposal is **rejected at once with the reason** (`PolicyForbids`/`UnknownTopic`/`UnknownEntry`, the message naming the request), since the owner channel hides nothing (§11.3). `trigger` on a collect or pipe topic → `PolicyForbids`.
3. Handler check (Appendix A) from the preflight `HandlerSet`: a subscribed topic whose mode lacks the matching handler makes that subscription inactive, shown so.
4. **Supersession.** For each member ID with a pending proposal: that whole older proposal becomes `superseded` (its rows can no longer be approved; `dev_decide` on it returns every row `stale`). The older proposal's other members are **not** activated and not kept pending: a group is approved as a unit, so its members leave the queue with it; `automation status` reports them `declined` (Appendix E has no other state) and the audit log records `proposal.superseded { old, new }`. The proposer re-proposes them, usually inside the new group.
5. Store `automation_versions(state = proposed, rows)` and the proposal. `stale = replaces given && replaces != active_content_hash`. "Don't show proposals" for this ID → stored as declined.
6. Return `ProposeResult` (Appendix E).

**Activation** is `dev_decide` approving an `AutomationGroup` request, three steps:
- *Turn A:* the request exists and is not superseded; the row list covers **every** row of every member, else `NotPermitted` (partial activation never happens, §9.6). `Effect::Prepare(PrepareJob::Activate)`.
- *Preparation:* for each member, `backend.cached(key)` with the **current** `backend.engine_build().await`; a miss (evicted, restarted, or the engine build changed since the preflight) → `backend.compile` again. A compile failure → the decision fails with `InvalidBundle` and nothing is written; the version stays proposed.
- *Turn C, one transaction:* recompute every row's `ShownHashes`. **Any** stale row → nothing written for any member, the group stays inactive, `DevDecideResult { applied: [], stale: [those rows] }`. Otherwise, for each member: set the version approved and the previous one superseded; write grants (`approvedForVersion` = content hash) and delete the automation's grants no row uses; `install_topics` for its own topics (`owner/<id>/…`, dispatch only, `contract_check` for grants others hold on them); store its listener and subscriptions; keep KV and placements; call `reset_outcomes_since_approval(grantee)`; set `active_content_hash` and bind the `ModuleRef` (cache key with content hash and `engine_build`) the grantee's `WorkerSpec` will use; call `on_automation_activated(id, old, new)`, in which 07b ends the act authority of in-flight invocations of the old hash (§9.6) and 07c discards the old version's action records; queue `Retire { grantee, keep: Some(new) }`; audit `automation.approved`. After a restart the in-memory cache is empty: 07b compiles the active version on first use (`LoadFailed` then suspends the listener, 07b).

**Decline** (`dev_decide(approve: false)` on any row of a group) declines that member's whole version: the prior version keeps running with its grants, status reports the declined rows, the content hash only is discarded (§11.3).

**Status ownership.** 07a owns `automation_versions.state` and row states and assembles `AutomationStatus` (Appendix E): `state`, `contentHash`, `rows` (approved, declined, pending), subscriptions and requests with `active`/`reason` from the snapshot, and `refusedDownstream` and `recent` read from 04's `outcome_counts(.., OutcomeKind::RefusedDownstream, now_ms)` and `recent_outcomes`, which 07b writes. 10a only renders it.

`disable_automation` takes effect at once: the automation is inactive (§5.4), `on_grantee_blocked` (07b discards its queue, 09 its held wakes). Enabling is `dev_resume(Resume::Automation)`. `dev_resume(Resume::Participant)` clears `suspendedByOwner`; `dev_resume(Resume::Listener)` calls `on_resume_listener` (07b's breaker). Deleting (`Node::delete_automation`, test-only) removes the automation's grants and KV namespace, queues `Forget`, suspends for 30 days the grants others hold on its topics, and remembers each topic name's mode and highest version.

`automation_export(id)` returns the active content hash and its bundle files (`UnknownEntry` without an approved version, gap #29).

- [ ] **Step 1: tests:**
  - `lupe_mail_js_proposal_needs_wake_and_observe_rows` (fixture `conformance/fixtures/automations/lupe-mail-js/`, §17.1: two rows, `observe gmailtray/mail.received view headers` and `wake dev.taskflow/agent.run`);
  - `proposal_naming_missing_topic_rejected_with_reason`, `proposal_forbidden_view_rejected`, `trigger_on_collect_topic_rejected`;
  - `module_without_dispatch_handler_marks_subscription_inactive` (FakeBackend `on_compile` returns `HandlerSet { dispatch: false, .. }`);
  - `group_of_11_rejected`; `eleventh_proposal_in_hour_rate_limited` (the 11th is refused before preparation runs);
  - `proposal_bytes_charged_before_bundle` (a member whose files break the §9.5 limits: refused `InvalidBundle`, and the `proposal-bytes` window already holds its size);
  - `preflight_compile_error_rejects_with_invalid_bundle`;
  - `approval_is_all_rows` (after approval both grants exist and `active_content_hash` is set; a partial row list → `NotPermitted`);
  - `stale_row_leaves_whole_group_inactive` (group of `lupe-mail-js` and `agent-tasks`; between `dev_requests` and `dev_decide`, Taskflow registers `agent.run` v2 with a new `doc`: `applied == []`, `stale` names the row; neither automation is active, no grant exists for either; the next `dev_requests` shows the refreshed row and approving it activates both);
  - `activation_recompiles_when_engine_build_changed` (after the preflight, `fake().set_engine_build(Ok("fake-2"))`: activation calls `compile` again with a key holding `fake-2` and binds it);
  - `activation_compile_failure_writes_nothing`;
  - `decline_one_row_keeps_prior_version` (v1 active, v2 proposed, one row of v2 declined → v1 active with its grants; status rows `[approved, declined]`, or `pending` for undecided);
  - `new_proposal_supersedes_whole_pending_group` (group {A, B} pending; a new proposal of A alone: the old group's rows are stale for `dev_decide`; status of B reports `declined`; the audit log has `proposal.superseded`);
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
cargo test -p bkbus-core --features testing --test actor --test requests --test consent --test register
cargo test -p bkbus-core --features testing,dev-approval --test approval --test lifecycle --test automation
cargo test -p bkbus-core --lib
cargo clippy -p bkbus-core --features testing,dev-approval --all-targets -- -D warnings
cargo build -p bkbus-core     # without dev-approval: no dev_* method is compiled (checked by a `compile_fail` doctest on Node::dev_decide)
```
Every test above runs against code that exists at the end of 07a. Behaviour of later units is reached only through the named stubs (`StubWakes`, the `stubs` arms, `Effect::OwnerNotice`).

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-07a.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/07a-router-consent.md (read it) under
docs/plans/m1-core-slice/00-architecture.md ("Cross-section contracts": approval binding, contracts and versions,
identity and consent lifecycle, actor work boundary) and docs/spec.md §5.4, §6.5, §9.5-9.6, §10.1, §11.1-11.3, §11.6, §13.7.
Work read-only. Look for: a grant written for a row whose shown hashes no longer match, or any member of a group activated
when one row is stale; work done before the byte charge or inside the actor that should be prepared outside it; effects
that run before commit or survive a rollback; topic or entry contracts that change without the right version rule;
suspended grants that become active without review; identity taken from params; bundle rows deleted while referenced.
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
- the `RouterPart` hooks and the `ext(…)` marks later units fill;
- which `Node` router commands exist for 10a's `OwnerOps`, and any that changed;
- any limit deferred.
