# 07. Router: registration, consent, dispatch

**Goal:** the router actor in `bkbus-core`. It installs manifests and automations, keeps grants and requests, decides every operation with the §11.5 procedure, accepts `publish`, queues and schedules dispatch invocations on the worker pool (06), and handles listeners' host calls: KV, publish, notify, and wake through the boundary to section 09. It also covers trace context, trace tokens, loop protection, the circuit breaker, rate limits, and the owner operations that section 10 exposes, including the `dev.*` approvals.

**Crate:** `crates/bkbus-core` (depends on `bkbus-json`, `bkbus-schema`, `bkbus-proto`, `bkbus-manifest`, `bkbus-store`, `bkbus-worker-proto`; `tokio`, `chacha20poly1305`, `unicode-segmentation`, `time`).

**Spec passages (read before starting):** §5.3–5.4, §6.2–6.5, §7.1–7.2, §8.1–8.2, §8.5–8.6, §9.1, §9.3–9.6, §10.4 (notify, action records, the action path), §11 (all), §12.1–12.4, §13.7 (the limits listed in 00), §15 does not apply (M2), Appendix A (the handler check), Appendix C (`Grant`, `Pending`, `ListenerStatus`).

**Prerequisites:** sections 03, 04 and 06 merged. This section owns the `InvocationBackend` trait below; 06's `WorkerPool` implements it, and every test in this section uses `FakeBackend` (Task 1).

## Module layout

```
crates/bkbus-core/src/
  clock.rs        Clock trait, SystemClock, TestClock (00)
  limits.rs       Limits (all slice defaults), TokenBucket, RollingWindow
  grantee.rs      Grantee, ChainEntry helpers, Grantee -> GranteeId
  identity.rs     NodeIdentity (node key and node ID), used by 08 for TLS
  backend.rs      InvocationBackend trait, impl for WorkerPool, RouterHostCalls, FakeBackend (tests)
  node.rs         Node, Session, router-command methods behind OwnerOps (10): thin wrappers that send Commands
  testing.rs      TestNode harness (feature "testing"; used by 09, 10)
  router/mod.rs   Router state, Command enum, actor loop, timers, RouterCtx (used by 09)
  router/load.rs      rebuild in-memory state from the store at start
  router/authz.rs     §11.4–11.5
  router/register.rs  register, unregister, setEnabled
  router/requests.rs  request derivation, request keys, Pending view, grant records, dev approvals
  router/automation.rs proposals, activation, status, enable/disable, delete
  router/publish.rs   publish and envelope
  router/queue.rs     per-listener queues, node byte budget
  router/sched.rs     slots, round robin, invocation start
  router/invoke.rs    invocation records, host calls, outcomes, breaker
  router/kv.rs        KV operations
  router/notify.rs    notify, inbox, action records, action activation
  router/trace.rs     TraceContext, TokenCodec, loop protection, owner interruptions
  router/dryrun.rs    Node::compile_draft and Node::dry_run forwarding (10 builds the request; judging is authz::judge)
```

## Interfaces

**Consumed from 06 (`bkbus-core::workers`):** `WorkerPool`, `GranteeId`, `WorkerSpec`, `ModuleRef`, `InvocationRequest`, `InvocationTicket`, `InvocationReport`, `InvocationEnd`, `HostCallRouter`, `CompileRequest`, `CacheKey`, `CompileError`, `DryRunRequest`, `DryRunReport`, `PoolStats`, exactly as 06 defines them. From `bkbus-worker-proto` (06 Task 1): `HostCall { KvGet{key}, KvList{prefix, cursor, limit}, Act(ActCall) }`, `ActCall { KvSet, KvDelete, KvCompareAndSet{key, expected, next}, Wake{participant, entry, payload, idempotency_key}, Publish{topic, schema_version, payload, expires_in_ms}, Notify{notification} }`, `HostReply { KvGet, KvList, Act(ActReply) }`, `ActReply { Unit, Bool, Id }`, `BusErrorWire`, `LogLevel`. Logs never arrive as host calls: they come back in `InvocationReport.logs`. `remaining-ms`, `time-zone` and `utc-offset` are answered inside the worker from the `InvocationRequest` fields. From 05: `Handler { Dispatch, Action, Collect, Pipe }`, `InvocationOutcome { Ok(HandlerResult), Error, Trap, Timeout }`, `HandlerSet`, `ModuleKind`, `CompiledModule`, `engine_build()`.

```rust
// bkbus-core/src/backend.rs — trait owned here, with exactly WorkerPool's method set, so tests can fake it
#[async_trait]
pub trait InvocationBackend: Send + Sync + 'static {
    async fn invoke(&self, req: InvocationRequest) -> InvocationReport;
    async fn compile(&self, req: CompileRequest) -> Result<Arc<CompiledModule>, CompileError>;
    fn cached(&self, key: &CacheKey) -> Option<Arc<CompiledModule>>;
    async fn retire(&self, grantee: &GranteeId, keep_version: Option<Hash>);
    async fn forget(&self, grantee: &GranteeId);
    async fn dry_run(&self, req: DryRunRequest) -> DryRunReport;
    fn stats(&self) -> PoolStats;
}
impl InvocationBackend for WorkerPool { /* each method forwards to the inherent method of the same name */ }

/// The router's side of host calls: the pool (and FakeBackend) call it; it forwards to the actor.
pub(crate) struct RouterHostCalls { cmd: mpsc::Sender<Command> }
#[async_trait] impl HostCallRouter for RouterHostCalls {
    async fn host_call(&self, ticket: &InvocationTicket, call: HostCall) -> Result<HostReply, BusErrorWire> {
        // sends Command::HostCall { ticket: ticket.clone(), call, reply: oneshot::Sender<Result<HostReply, BusErrorWire>> }
        // and awaits the reply; a closed actor → BusErrorWire { code: "not-running", .. }
    }
}
/// Test double: records each InvocationRequest; a test (or a per-module script) decides when and how it ends and
/// which host calls it plays first, through the same Arc<dyn HostCallRouter> the pool would get.
pub struct FakeBackend;   // cfg(any(test, feature = "testing"))
```

Construction order in `Node::start`: create the command channel, build `RouterHostCalls` from its sender, build `WorkerPool::new(pool_cfg, Arc::new(router_host_calls))`, then start the actor with `Arc<dyn InvocationBackend>` = the pool.

Invocation flow: when the scheduler starts an invocation (Task 8), the actor records it (Task 9), builds the `InvocationRequest`, and spawns a task that runs `let report = backend.invoke(req).await;` and then sends `Command::Ended { invocation_id, report }`. A host call arrives as `Command::HostCall` and is answered through its oneshot in that command's turn. The actor itself never awaits the pool.

**Consumed from 09 (wake boundary, implemented in 09 inside the same actor; 09's names are canonical):**

```rust
// crates/bkbus-core/src/wake/mod.rs (09)
pub struct WakeRequest { pub waker: Grantee, pub participant: String, pub entry: String, pub entry_version: Option<u32>,
    pub payload: Value, pub key: KeySpec, pub parent: TraceContext, pub listener: Option<ChainEntry> }
pub enum KeySpec { Explicit(String), Default { cause_id: String, listener_id: String, ordinal: u32 }, None }
pub struct WakeAccepted { pub wake_id: String, pub repeated: bool }
pub enum WakeFinal { Acked, AckedError(String), AckTimeout, HoldExpired, ContractChanged, Revoked, ConnectionLost, LostInRestart }
impl Wakes {   // a field of Router; called with a RouterCtx borrowing the other fields
    pub(crate) fn accept(&mut self, ctx: &mut RouterCtx, req: WakeRequest) -> Result<WakeAccepted, BusError>;
    pub(crate) fn on_serve(&mut self, ctx: &mut RouterCtx, conn: ConnId, participant: &str, entries: &[ServedEntry]);
    pub(crate) fn on_ack(&mut self, ctx: &mut RouterCtx, conn: ConnId, p: &AckParams) -> bool;  // false: not a wake delivery
    pub(crate) fn on_conn_closed(&mut self, ctx: &mut RouterCtx, conn: ConnId);
    pub(crate) fn on_tick(&mut self, ctx: &mut RouterCtx);
    pub(crate) fn on_contract_change(&mut self, ctx: &mut RouterCtx, participant: &str, entry: &str);
    pub(crate) fn on_grantee_blocked(&mut self, ctx: &mut RouterCtx, waker: &Grantee);
    pub(crate) fn on_target_inactive(&mut self, ctx: &mut RouterCtx, participant: &str);
    pub(crate) fn shutdown(&mut self, ctx: &mut RouterCtx);
}
// 09 also provides: fn check_entry_versions(ctx, participant, entries: &[ValidatedEntry]) -> Result<(), BusError> (called from
// register, Task 4), pub fn share_for(max_per_hour: u32, n: u32) -> u32 (called by grant approval, Task 3), fn entry_version_accepted(...)
// (step 8 of authorize for wakes), and fn deliver_action(ctx, record: ActionRecordRow, pending: PendingActionRow) (Task 11).
```
The hosted `act::wake` builds `WakeRequest { waker, entry_version: None, key: KeySpec::Explicit(k) or KeySpec::Default { cause_id, listener_id, ordinal }, parent: the invocation's TraceContext, listener: Some(ChainEntry) }`. 09 stores default keys as `~<cause_id>/<listener_id>/<ordinal>` and reserves the `~` prefix.

**Produced for 08, 09, 10 (beyond 00):**

```rust
pub enum Grantee { Participant(String), Automation(String) }        // as_str(): id or "owner/<id>"; FromStr
impl Grantee { pub fn to_id(&self) -> GranteeId; }                  // Participant → Participant, Automation → Automation
impl From<&Grantee> for GranteeId { /* same */ }                    // GranteeId::DryRun(<ulid>) has no Grantee: dry runs never reach the router's tables
pub struct ChainEntry { pub grantee: String, pub listener_id: String }   // bkbus-proto
pub struct ConnId(pub u64);                                          // allocated by 08's ApiServer, unique per process
pub struct ConnInfo { pub conn_id: ConnId, pub component_key: Vec<u8>, pub transport: Transport /* UnixSocket in the slice */, pub peer_pid: Option<i32> }
pub enum KvOp { Get { key: String }, Set { key: String, value: Value }, Delete { key: String },
                List { prefix: Option<String>, cursor: Option<String>, limit: Option<u32> },
                CompareAndSet { key: String, expected: KvExpected, value: Value } }   // B.2 kv.* params
pub enum ServerNotification { Wake(WakeParams), Cancel { id: String }, GrantsChanged(GrantsResult), Action(ActionParams), Close { reason: String } }
pub enum Op<'a> { Trigger { topic: &'a str, schema_version: u32 }, Deliver { sub: &'a SubscriptionState },
                  Wake { target: &'a str, entry_version: Option<u32> }, Notify }
pub struct Denial { pub real: ErrorCode, pub reported: ErrorCode, pub step: u8 }
impl Router { pub(crate) fn authorize(&self, caller: &Grantee, op: Op<'_>, now: Instant) -> Result<(), Denial>; }
pub fn request_key(grantee: &Grantee, r: &RequestKeyInput) -> String;  // hex SHA-256 of canonical {grantee, capability, object, view?, fields?}

// router/authz.rs: the same step functions without step 7, rate limits or state changes, for dry runs and check (10)
pub struct RequestSet { /* request keys the draft is assumed to hold */ }
impl RequestSet { pub fn from_draft(grantee: &Grantee, draft: &ValidatedAutomation) -> RequestSet; }  // explicit + derived subscription requests
pub fn judge(snapshot: &NodeSnapshot, caller: &Grantee, op: &ActCall, assume_requested: &RequestSet) -> Result<(), BusError>;
// steps 0 (sizes), 3, 4, 6, 8, 9 and the implicit right of 5; an unrequested call → NotGranted (never masked: the owner channel hides nothing)

// router/mod.rs: what 09's Wakes receives
pub(crate) struct RouterCtx<'a> {
    pub tx: &'a mut WriteTx<'a>,
    pub clock: &'a dyn Clock,
    pub limits: &'a Limits,
    pub state: &'a NodeSnapshot,              // the catalogue tables: participants, topics, entries, grants, requests
    pub sessions: &'a mut Sessions,           // fn send(&self, conn: ConnId, n: ServerNotification);
                                              // fn primary_conn(&self, participant: &str) -> Option<ConnId>;
                                              // fn conns(&self, participant: &str) -> impl Iterator<Item = ConnId>  (connection order)
    pub trace: &'a mut TraceState,            // Task 6: derive_child, tokens, log_node
    wake_finals: &'a mut Vec<(String, WakeFinal)>,
}
impl RouterCtx<'_> {
    pub fn authorize(&self, caller: &Grantee, op: Op<'_>) -> Result<(), BusError>;   // Denial.reported as BusError; Denial.real to the trace log
    pub fn on_wake_final(&mut self, wake_id: &str, f: &WakeFinal);  // queued; the router drains it after the Wakes call (Task 11)
}

// The read-only catalogue view: RouterState keeps its catalogue tables in an Arc<NodeSnapshot>, changed copy-on-write
// (Arc::make_mut) and published through a tokio::sync::watch channel at the end of each command that changed it.
pub struct NodeSnapshot { /* participants (active state, provenance), active ValidatedTopics and ValidatedEntries by full name,
    approved automations (manifest, content hash, enabled, topics), grants, requests and their dispositions */ }

// node.rs: router commands behind OwnerOps (10). OwnerOps's own method names are in 00; these are what it calls.
impl Node {
    pub fn identity(&self) -> &NodeIdentity;                                  // Task 1; 08 uses it for TLS
    pub fn snapshot(&self) -> Arc<NodeSnapshot>;                              // no actor turn
    pub async fn propose(&self, p: ProposeInput) -> Result<ProposeResult, BusError>;
    pub async fn automation_status(&self, id: &str) -> Result<AutomationStatus, BusError>;
    pub async fn automation_export(&self, id: &str) -> Result<(Hash, BTreeMap<String, Vec<u8>>), BusError>;
    pub async fn disable_automation(&self, id: &str) -> Result<(), BusError>;
    pub async fn pause(&self) -> Result<(), BusError>;                       // reversible narrowing
    pub async fn compile_draft(&self, kind: ModuleKind, files: BTreeMap<String, Vec<u8>>, entry: String) -> Result<HandlerSet, CompileError>; // GranteeId::DryRun, forgotten after
    pub async fn dry_run(&self, req: DryRunRequest) -> DryRunReport;         // forwards to backend.dry_run; 10 builds the request and its recorder
    #[cfg(feature = "dev-approval")] pub async fn dev_requests(&self) -> Vec<DevRequest>;   // consent and automation-group rows; 08's pairings are merged by OwnerOps
    #[cfg(feature = "dev-approval")] pub async fn dev_decide(&self, request_id: &str, rows: Option<Vec<usize>>, approve: bool) -> Result<(), BusError>; // None = every row
    #[cfg(feature = "dev-approval")] pub async fn dev_activate_action(&self, notification_id: &str, action_id: &str) -> Result<(), BusError>;
    #[cfg(feature = "dev-approval")] pub async fn dev_inbox(&self) -> Vec<InboxEntry>;
    #[cfg(feature = "dev-approval")] pub async fn dev_trace(&self, id: &str) -> Vec<TraceNodeInfo>;     // a trace ID, or any node ID in it (11 uses wake IDs)
    #[cfg(feature = "dev-approval")] pub async fn dev_resume(&self, what: Resume) -> Result<(), BusError>;  // Resume { Bus, Automation(id), Participant(id), Listener { grantee, listener_id } }
    // No owner-socket method in the slice; tests use them, the Owner UI plan exposes them:
    #[cfg(any(test, feature = "testing"))] pub async fn revoke_grant(&self, grant_id: &str) -> Result<(), BusError>;
    #[cfg(any(test, feature = "testing"))] pub async fn delete_automation(&self, id: &str) -> Result<(), BusError>;
    #[cfg(any(test, feature = "testing"))] pub async fn suspend_participant(&self, id: &str) -> Result<(), BusError>;
}
```
`ProposeInput { members: Vec<(Bundle, Option<Hash> /* replaces */)>, title: Option<String>, origin: Value /* proposer hint, §9.6 */ }`. `DevRequest { id, kind: "pairing" | "consent" | "automation-group", grantee, code: Option<String>, rows: Vec<DevRow { index, request: Request, fields: Option<Vec<String>>, shown_hashes: Value }> }`: a consent request groups one grantee's pending rows; an automation-group request is one proposal.

**Test harness (`testing.rs`, feature `testing`, produced for 09 and 10):**

```rust
pub struct TestNode { pub node: Node, pub tmp: TempDir }   // in-memory store, TestClock, FakeBackend by default
impl TestNode {
    pub async fn new() -> TestNode;
    pub async fn with_pool(pool: PoolConfig) -> TestNode;  // real WorkerPool, for 10's dry-run tests
    pub async fn participant(&self, manifest_json: &str) -> TestParticipant;   // pairs a key directly, registers; .session()
    pub async fn automation(&self, bundle_files: BTreeMap<String, Vec<u8>>) -> String;   // proposes; returns the automation ID
    pub async fn approve_all(&self, grantee: &Grantee);    // dev_decide on every open request of the grantee
    pub fn clock(&self) -> &TestClock;                     // .advance(Duration)
    pub fn fake(&self) -> &FakeBackend;
    pub async fn hosted_wake(&self, automation: &str, req: WakeRequest) -> Result<WakeAccepted, BusError>;  // as if from act::wake
    pub async fn restart(&mut self);                       // same store, new actor
}
```

## Limits (exact slice defaults, `limits.rs`)

```rust
pub struct Limits {
    pub payload_bytes: usize,            // 65_536
    pub dispatch_default_ms: u32,        // 1_000
    pub dispatch_max_ms: u32,            // 5_000
    pub expires_default_ms: u64,         // 900_000 (15 min)
    pub expires_max_ms: u64,             // 86_400_000 (24 h)
    pub queue_events: usize,             // 1_000 per listener
    pub queue_bytes: usize,              // 4 MiB per listener
    pub node_queue_bytes: usize,         // 64 MiB
    pub slots_node: usize,               // 32
    pub slots_grantee: usize,            // 4
    pub publish_per_participant_s: u32,  // 100 (bucket holds 1_000)
    pub publish_per_topic_s: u32,        // 10 (bucket holds 100)
    pub invocations_per_listener_min: u32, // 600 (bucket holds 600, refills evenly over 60 s)
    pub kv_ops_per_grantee_s: u32,       // 50 (holds 500)
    pub kv_quota: u64,                   // 1 MiB
    pub kv_key_bytes: usize,             // 256
    pub kv_list_default: u32, pub kv_list_max: u32,   // 100, 1_000
    pub register_per_hour: u32,          // 10 (rolling)
    pub register_bytes_per_hour: u64,    // 64 MiB
    pub proposals_per_hour: u32,         // 10 (rolling; a group counts once)
    pub proposal_group_max: usize,       // 10
    pub hop_limit: u32,                  // 16
    pub repetition_limit: usize,         // 4
    pub notify_burst: u32, pub notify_per_hour: u32,  // 5, 30 per notifier
    pub action_record_ttl_ms: i64,       // 86_400_000
    pub action_records_per_notifier: u32, pub action_records_total: u32,  // 50, 1_000
    pub inbox_cap: u32,                  // 1_000
    pub participants: usize, pub automations: usize,  // 200, 200
    pub topics_per_participant: usize, pub entries_per_participant: usize, pub pending_per_grantee: usize,  // 64, 32, 64
    pub removal_suspension_ms: i64,      // 30 days
    pub decline_memory_ms: i64,          // 30 days
    pub token_ttl_ms: i64, pub action_token_ttl_ms: i64, pub token_max_len: usize,   // 24 h, 1 h, 4_096
    pub interruptions_per_cause_ms: i64, pub interruptions_per_hour: u32,             // 600_000, 10
}
```
`TokenBucket { rate_per_s: f64, capacity: f64 }`, with `fn take(&mut self, now: Instant) -> Result<(), Duration /* retry after */>`. `RollingWindow` wraps the store's `window_*` methods with wall time (persisted windows survive restarts; see spec-gaps.md): `fn check(tx, bucket, limit, now_ms) -> Result<(), i64 /* retryAfterMs */>`, `fn record(tx, bucket, now_ms)`, and `fn admit` = check then record. 09 uses `check` on two buckets before recording either. A refusal becomes `BusError { code: RateLimited, data: {"retryAfterMs": n} }`.

---

### Task 1: actor skeleton, clock, limits, backend trait, pause

**Files:** create the modules `clock.rs`, `limits.rs`, `grantee.rs`, `backend.rs`, `router/mod.rs`, `router/load.rs` and `node.rs`. Test: `crates/bkbus-core/tests/actor.rs`.

**Interfaces (produces):** `Node::start(cfg: NodeConfig) -> Result<Node>` (00), plus the test-only `Node::start_with(cfg, store: Store, backend: Arc<dyn InvocationBackend>, clock: Arc<dyn Clock>) -> Result<Node>`, `RouterHostCalls`, `FakeBackend`, `Grantee::to_id` and the `TestNode` skeleton (later tasks add its helpers). The `Command` enum has one variant per Session method and per `Node` router command, plus `HostCall { ticket, call, reply }`, `Ended { invocation_id, report: InvocationReport }` and `Tick`. `identity.rs`: `pub struct NodeIdentity { pub spki_der: Vec<u8>, pub node_id: String, pkcs8_der: Zeroizing<Vec<u8>> }` with `NodeIdentity::load_or_create(store: &Store) -> Result<NodeIdentity>`, `pub fn pkcs8_der(&self) -> &[u8]`, and `pub fn node_id_for(spki_der: &[u8]) -> String`. The node key (P-256, generated on first start with `p256` and `OsRng`, PKCS#8 DER in the sealed meta key `node_key_pkcs8` through 04's `sealed_meta_put`/`sealed_meta_get`) and the node ID (`n_` + lowercase base32 without padding of the first 16 bytes of SHA-256 of the SPKI, §14.2) are created here; `Node::node_id` and `Node::public_key_der` read `Node::identity()`. 08 adds TLS on top and does not create keys.

- [ ] **Step 1: tests:** `node_id_derivation` (known SPKI → known `n_…` string, vector computed with Python in the test comment), `node_key_persists_across_restart`, `commands_run_in_order` (two publishes from one session get increasing ULIDs and are logged in order), `pause_refuses_with_bus_paused` (after `owner.pause()`, `publish` → `BusPaused`), `token_bucket_refill` (capacity 1_000 at 100/s: 1_000 takes pass, the next one fails with retry ≈ 10 ms; after 10 ms one more passes), `rolling_window_true_max` (limit 10/h: 10 at t=0 pass, the 11th at t=59 min fails with `retryAfterMs` = 60 000 ms (60 s), at t=60 min it passes), `host_call_answered_through_actor` (FakeBackend plays a `KvGet` through `RouterHostCalls`; the reply comes from the actor and the invocation then ends with `Command::Ended`), `grantee_to_id` (`owner/x` → `GranteeId::Automation("x")`).
- [ ] **Step 2:** `cargo test -p bkbus-core --test actor` → fails.
- [ ] **Step 3:** implement. Actor loop: `select!` over the command channel (which also carries `HostCall` and `Ended` from `RouterHostCalls` and the spawned invocation tasks) and a 100 ms `Tick` interval. Each command runs to completion, with all its store writes in one `store.write`. A Tick expires held state: queued events past `expiresAt`, held wakes (09), breaker cool-downs, record expiry, and old window events.
- [ ] **Step 4:** pass. **Step 5:** commit `07: router actor skeleton, limits, clock`.

### Task 2: authorization procedure (§11.4–11.5)

**Files:** `router/authz.rs`, test `tests/authz.rs` (built on a hand-made `RouterState` fixture with no store and no actor).

**Interfaces (produces):** `Router::authorize` and `Denial` as above. The steps are 0 (size and the caller's own rate limit, done by the caller of `authorize`, which receives the already-checked op), 1 (paused → `BusPaused`), 2 (caller active → `ParticipantDisabled`), 3 (target active → `ParticipantDisabled`), 4 (exists → `UnknownTopic`/`UnknownEntry`), 5 (implicit right: own topic, own entry, own KV; skips step 7 but still applies 6's structural checks), 6 (policy ceiling: `triggerableBy`, view or `full` in `grantableViews[cap]`, `wakeableBy`; → `PolicyForbids`), 7 (grant: unexpired, unsuspended, view equal to the subscription's or `full`, every effective field present with an equal field hash, and payload hash, entry contract and return-view hashes where they apply → `NotGranted`), 8 (version: trigger version = active; a wake's `entry_version` per §10.1, which 09 supplies as `fn entry_version_accepted`; → `SchemaVersionConflict`). Steps 9 and 10 (payload validation, idempotency, rate and hop limits) run after `authorize` returns `Ok`, in the calling operation.

**No-leak rule:** if the caller neither owns the object nor holds any grant on it (suspended grants count), a denial from steps 3, 4, 6, 7 or 8 is reported as `NotGranted`. `Denial.real` keeps the true code for the trace log.

- [ ] **Step 1: tests:**
  - `step1_paused_first` (paused and caller disabled → `real == BusPaused`);
  - `step2_caller_state_always_real` (a disabled caller without grants gets `reported == ParticipantDisabled`: "the caller always learns its own state");
  - `step3_target_disabled_hidden_without_grant` (`real == ParticipantDisabled`, `reported == NotGranted`);
  - `step3_target_disabled_visible_with_suspended_grant` (`reported == ParticipantDisabled`);
  - `step4_unknown_topic_hidden` (`reported == NotGranted`, `real == UnknownTopic`);
  - `step5_own_topic_needs_no_grant`;
  - `step6_view_not_grantable` (`observe` on view `headers` when `grantableViews.observe == ["full"]` → `PolicyForbids` for a caller holding some grant on the topic);
  - `step6_full_permits_named_view` (`grantableViews.observe == ["full"]` and the subscription uses `headers`: allowed, because "a named view is never wider than full");
  - `step6_wakeable_by_automations` (`wakeableBy: automations` with a participant waker → `PolicyForbids`, with an automation → ok);
  - `step7_field_hash_mismatch` (grant field hash ≠ current → `NotGranted`);
  - `step7_full_grant_covers_named_view`;
  - `step7_suspended_and_expired_grants_deny`;
  - `step8_wrong_version` (`real == SchemaVersionConflict`, reported as-is when the caller holds a grant).
- [ ] **Steps 2–5:** run (fail), implement as a straight-line function over `&RouterState` (no I/O), run (pass), commit `07: authorization procedure`.

### Task 3: requests, request keys, grant records, Pending view

**Files:** `router/requests.rs`, test `tests/requests.rs`.

**Interfaces (produces):**
```rust
pub(crate) enum DerivedRequest { Subscription { listener_id: String, topic: String, view: String, fields: Option<Vec<String>> }, Explicit(Request) }
pub(crate) enum RequestDisposition { Implicit, Pending, WaitingObject, Forbidden, AutoApproved /* never in v1 */ }
fn derive_requests(&self, grantee: &Grantee, subs: &[SubscriptionRow], explicit: &[Request]) -> Vec<(DerivedRequest, RequestDisposition)>;
fn build_grant(&self, grantee: &Grantee, req: &DerivedRequest, approval_id: &str, approved_for_version: &str, now_ms: i64) -> Result<Grant, BusError>;
fn pending_view(&self, grantee: &Grantee) -> Vec<Pending>;       // what grants()/register return
fn listener_statuses(&self, grantee: &Grantee) -> Vec<ListenerStatus>;
```
Rules:
- A subscription to the grantee's own topic is `Implicit`.
- Another publisher's topic: the capability is derived from its mode (dispatch → `observe`; collect and pipe → refused in the slice as `Forbidden`, reason "M4/M5"). The request is `Pending` if the policy permits it, `Forbidden` if not, and `WaitingObject` if the topic doesn't exist.
- `trigger`, `wake` and `notify` requests are judged the same way. `export` and `import` → `invalid-manifest` at register (§11.1).
- `Pending` shows `Pending`, `WaitingObject` and `Forbidden` identically, in the shape the participant wrote (§11.3, Appendix C `Pending`). A declined request is remembered for 30 days per `request_key` and is not re-offered.
- `build_grant` fills every §11.2 field:
  - `schemaVersion`;
  - `viewFields` (the effective field set, sorted);
  - `fieldSchemaHashes` (from `CompiledSchema::field_hashes` restricted to those fields);
  - `payloadSchemaHash` (trigger);
  - `entryContract` and `wakeLimitPerHour` (wake: `share_for(maxPerHour, n)` from 09, `n` counting grantees with a `wake` grant for the entry, the new one included; approval updates the other grants' shares in the same transaction);
  - `policySnapshot`: the fields relevant to the capability (§6.5 list) as declared, with defaults kept symbolic;
  - `targetStatus` (`{verified:false, provenance:"unverified"}` for slice participants, `{verified:true, provenance:"owner"}` for automations);
  - `revision: 1`, `originalApprovalId`, `approvedForVersion`, `approvedAt`, `suspended:false`.

- [ ] **Step 1: tests:**
  - `own_topic_subscription_is_implicit`;
  - `missing_topic_waits_and_looks_pending`;
  - `forbidden_view_looks_pending_to_participant` (`pending_view` returns the same `Pending::Subscription` for a forbidden request and for an open one);
  - `request_key_sorts_fields` (`fields ["b","a"]` and `["a","b"]` → same key);
  - `request_key_differs_by_fields`;
  - `declined_not_reoffered_for_30_days`;
  - `grant_record_fields_for_observe` (C.1 `task.created` with view `summary`: `viewFields == ["attributes","revision","taskId","title"]` and `fieldSchemaHashes` has those 4 keys);
  - `policy_snapshot_observe_has_only_relevant_fields` (keys exactly `grantableViews.observe`, `triggerableBy`);
  - `export_request_rejected` (`InvalidManifest`).
- [ ] **Steps 2–5**, commit `07: requests and grant records`.

### Task 4: register, unregister, setEnabled

**Files:** `router/register.rs`, test `tests/register.rs`.

**Interfaces (produces):** the handlers behind `Session::register/unregister/set_enabled` (00).

The `register(session, RegisterParams)` algorithm, all inside one `store.write`:
1. Only the primary component may call it, otherwise `NotPermitted`. Size: the manifest is at most 256 KiB serialized (`TooLarge`).
2. Decode the bundle (base64) and call `validate_manifest` (03). A non-empty `listeners` → `InvalidManifest` ("hosted participant listeners arrive in M2"), and so does `launch` (no launch targets in the slice).
3. Budgets: 64 MiB of submitted bytes per hour, counted always (rolling window `register-bytes:<p>`, counting bytes). Then, if the label is active with the same content hash, return the current state as a no-op. Otherwise apply the 10/h window `register:<p>`.
4. Label already recorded with a different hash → `ImmutableVersion`. A recorded (label, hash) that is not active is a rollback, which is M2 → `InvalidManifest`.
5. For each topic, against `topic_versions`: the mode never changes, and `schemaVersion` is above the highest recorded unless the schema hash equals the recorded one for that same version (unchanged topic). Otherwise `SchemaVersionConflict`. Wake entries likewise, through 09's `check_entry_versions`.
6. Counts: topics ≤ 64, entries ≤ 32, pending requests ≤ 64 (`InvalidManifest`).
7. Install: manifest version, bundle (deleting the previous active bundle), topics and topic versions. A new active version **suspends every grant on that topic** (M1 rule, reason `"schema-version"`) and discards queued events of the superseded version, recording the drops in the trace log. Dropped topics and entries: set `active_version = NULL` and `removed_at`, and suspend grants on them for 30 days (reason `"removed"`). Re-declaring within 30 days restores them only to *suspended for owner review*, never to active.
8. Re-derive requests (Task 3). Revoke the grants the participant holds that no request of the new version uses. Store the requests.
9. Audit `manifest.installed {participant, label, contentHash, bundleHash}`. Send `grantsChanged` to the participant's sessions and to grantees whose grants changed.

`unregister`: remove the participant's topics (memory kept), its KV namespace, its requests and its grants. Suspend for 30 days the grants others hold on its topics and entries. Retire its keys and close its sessions (`not-paired` afterwards). Keep the binding 30 days (`removed_at_ms`).

`setEnabled(false)`: discard the queued events of listeners whose grantee is this participant (none in the slice), refuse its triggers, wakes and KV, and refuse triggers on its topics. Grants are kept.

- [ ] **Step 1: tests:**
  - `c1_tasktray_registers_with_bundled_schemas` (fixture `conformance/fixtures/participants/tasktray/`, Appendix C.1: Ok; topics `com.bearingkind.tasktray/task.created` and `com.bearingkind.tasktray/task.status-changed` exist at v1);
  - `same_label_same_hash_is_noop_and_free` (11 registrations within an hour all succeed);
  - `eleventh_change_in_hour_rate_limited`;
  - `same_label_other_hash_immutable`;
  - `mode_change_rejected`;
  - `version_must_increase`;
  - `new_version_suspends_all_grants_on_topic` (an observe grant held by `owner/x` → suspended, reason `schema-version`);
  - `new_version_drops_queued_events_of_old_version`;
  - `dropped_topic_suspends_others_grants_30_days`;
  - `redeclare_keeps_grants_suspended_for_review`;
  - `cli_component_cannot_register` (`NotPermitted`);
  - `listeners_rejected_in_m1`;
  - `unregister_closes_sessions_and_keeps_binding`;
  - `disabled_participant_cannot_publish_and_its_topics_refuse_triggers`.
- [ ] **Steps 2–5**, commit `07: register, unregister, setEnabled`.

### Task 5: automations: propose, status, activation, enable, delete

**Files:** `router/automation.rs`, test `tests/automation.rs`.

The `propose(ProposeInput { members: Vec<(Bundle, Option<Hash> /* replaces */)>, title: Option<String>, origin: Value })` algorithm:
1. Proposals are limited to 10 per hour (rolling window `proposals`; a group counts once), and a group holds at most 10 members.
2. Each member goes through `validate_automation` (03). The name must be unique among participants and automations by skeleton; a collision → `InvalidManifest`.
3. Topics and entries the automation names must exist, and the policy must permit the request. Otherwise the proposal is **rejected at once with the reason** (`PolicyForbids`/`UnknownTopic`/`UnknownEntry`, with the message naming the request), since the owner channel hides nothing (§11.3). `trigger` on a collect or pipe topic → `PolicyForbids`.
4. Compile the module through `backend.compile(CompileRequest { grantee: GranteeId::Automation(id), kind, files, entry, cache_key, wall_timeout })` with `cache_key` = `CacheKey::Js { grantee: "owner/<id>", bundle_hash, entry, engine_build() }` or `CacheKey::Component { grantee, module_hash, engine_build() }`. `CompileError::Load(e)` rejects the proposal with `InvalidBundle` and `e`'s text; `CpuBackstop` and `WallTimeout` with `InvalidBundle` ("compile limit"); `NoCompileSlot` with `Overloaded`; `Worker(_)` with `InvalidBundle` and the reason. The returned `CompiledModule.handlers` feeds step 5.
5. Handler check (Appendix A): each subscribed topic's mode needs the matching handler, otherwise the subscription is inactive and shown so.
6. Store `automation_versions(state = proposed, rows)`, and the proposal with its members. `stale = replaces given && replaces != active_content_hash`. If the owner chose "don't show proposals" for this ID, the proposal is stored as declined.
7. Return `ProposeResult` (Appendix E).

`dev_decide(proposal_id, None | Some(rows), true)` on an automation-group request approves **every** row of every member in one transaction (a partial row list is refused with `NotPermitted`: partial activation never happens, §9.6). For each member:
- set the version to approved and the previous one to superseded;
- write grants (`approvedForVersion` = content hash) and delete the automation's grants no row uses;
- install its own topics (namespace `owner/<id>/…`, dispatch only) and its listener and subscriptions;
- keep KV and placements;
- set `active_content_hash`;
- call `backend.retire(&GranteeId::Automation(id), Some(new_content_hash))`;
- mark every in-flight invocation of the old hash as **lost act authority** (its later `act` calls get `NotGranted`, §9.6);
- discard the old version's action records (§9.6 diff note);
- audit `automation.approved`.

A row declined through `dev_decide(proposal_id, rows, false)` declines the whole version: the prior version keeps running, and the status reports the declined rows. The decline discards that content hash only.

`disable_automation` takes effect immediately: the automation becomes inactive in the sense of §5.4 and its queued events are discarded. Enabling is `dev_resume(Resume::Automation)`. Deleting (`Node::delete_automation`, test-only in the slice) removes the automation's grants and KV namespace, calls `backend.forget(&GranteeId::Automation(id))`, and suspends for 30 days the grants others hold on its topics. Each topic name's mode and highest version stay in memory.

- [ ] **Step 1: tests:**
  - `lupe_mail_js_proposal_needs_wake_and_observe_rows` (fixture `conformance/fixtures/automations/lupe-mail-js/`, §17.1: two rows, `observe gmailtray/mail.received view headers` and `wake dev.taskflow/agent.run`);
  - `proposal_naming_missing_topic_rejected_with_reason`;
  - `proposal_forbidden_view_rejected`;
  - `trigger_on_collect_topic_rejected`;
  - `module_without_dispatch_handler_marks_subscription_inactive`;
  - `group_of_11_rejected`;
  - `eleventh_proposal_in_hour_rate_limited`;
  - `approval_is_all_rows` (after approval both grants exist and `active_content_hash` is set);
  - `decline_one_row_keeps_prior_version` (v1 active, v2 proposed, one row of v2 declined → v1 still active and its grants intact; status row states are `[approved, declined]`, or `pending` for those not decided);
  - `revision_activation_revokes_old_act_authority` (an invocation of v1 in flight when v2 activates: its next `wake` → `NotGranted`);
  - `stale_replaces_reported`;
  - `disable_discards_queue`;
  - `delete_suspends_others_grants_on_its_topics`;
  - `automation_name_collision_refused`.
- [ ] **Steps 2–5**, commit `07: automations`.

### Task 6: trace context, tokens, loop protection, owner interruptions

**Files:** `router/trace.rs`, test `tests/trace.rs`.

**Interfaces (produces):**
```rust
impl TraceContext { pub fn root() -> TraceContext;                                     // new traceId (32 hex), generation g_<ulid>, hops 0
    pub fn child(&self, cause_id: &str, by: Option<&ChainEntry>) -> TraceContext;      // same trace and generation, hops+1, chain + by
    pub fn new_generation(&self, cause_id: &str) -> TraceContext; }                    // action: same traceId, new generation, hops 0, empty chain
pub struct TokenCodec;   // key: 32 bytes, key_id: 8 bytes in clear; stored in sealed meta "trace_key"/"trace_key_id"
pub enum TokenDecode { Valid(TraceContext), Expired { stale: TraceContext }, Forged, Unverifiable, Ignored /* > 4 KiB */ }
impl TokenCodec { pub fn issue(&self, ctx: &TraceContext, ttl_ms: i64, now_ms: i64) -> String;
                  pub fn decode(&self, token: &str, now_ms: i64) -> TokenDecode; }
pub(crate) struct TraceState { pub tokens: TokenCodec, /* repetition notices, interruption budget */ }   // RouterCtx.trace
pub(crate) struct TraceRecord { pub trace_id: String, pub node_id: String, pub kind: &'static str /* event | wake | notification | action */,
    pub topic: Option<String>, pub publisher: Option<String>, pub record: Value /* metadata only */ }
impl TraceState {
fn chain_id(&self, e: &ChainEntry) -> [u8; 8];          // keyed hash (HMAC-SHA-256 under the token key, first 8 bytes)
fn check_hops(&mut self, next: &TraceContext) -> Result<(), BusError>;         // hops > 16 → HopLimit, owner notified
fn check_repetition(&mut self, ctx: &TraceContext, listener: &ChainEntry) -> bool; // ≥ 4 occurrences in chain → skip, notify once per (trace, listener)
pub fn derive_child(&mut self, parent: &TraceContext, cause_id: &str, by: Option<&ChainEntry>) -> Result<TraceContext, BusError>; // child + check_hops (09 uses it)
pub fn issue_token(&self, ctx: &TraceContext, now_ms: i64) -> String;          // tokens.issue with the 24 h TTL (1 h for action tokens)
pub fn log_node(&mut self, tx: &mut WriteTx, rec: TraceRecord, now_ms: i64);   // store.trace_append with the TraceCaps
fn interrupt_owner(&mut self, cause: &str, text: &str);  // budget: 1 per cause per 10 min, 10 per hour; the rest coalesce into one summary inbox entry
}
```
Token format: `base64url(key_id ‖ nonce(24) ‖ XChaCha20-Poly1305(postcard{traceId, generation, causedBy, hops, chain: Vec<[u8;8]>, expiresAtMs}))`. The bus never issues a token longer than 4 KiB: the hop limit keeps the chain at 16 × 8 bytes.

- [ ] **Step 1: tests:**
  - `child_increments_hops_and_appends_chain`;
  - `action_starts_new_generation_hops_zero`;
  - `token_roundtrip`;
  - `expired_token_reports_stale_parent` (decode at `expires + 1` → `Expired`);
  - `tampered_token_is_forged`;
  - `unknown_key_id_is_unverifiable`;
  - `oversize_token_ignored`;
  - `hop_17_refused` (`HopLimit`);
  - `fifth_repetition_skipped_and_one_notification` (a listener already 4 times in the chain → skipped; two such events in one trace → one inbox entry);
  - `interruptions_coalesce_after_10_per_hour`.
- [ ] **Steps 2–5**, commit `07: trace context, tokens, loop protection`.

### Task 7: publish

**Files:** `router/publish.rs`, test `tests/publish.rs`.

**Interfaces (produces):** the `Session::publish` handler, and `fn publish_internal(&mut self, tx, caller: &Grantee, p: PublishParams, origin: TraceOrigin) -> Result<PublishResult, BusError>`, where `TraceOrigin = Root | Token(String) | Invocation { ctx: TraceContext, by: ChainEntry, event_id: String }`, shared by the API path and the hosted `act.publish`.

Order of checks:
1. Payload at most 64 KiB serialized (`TooLarge`). Rate: 100/s per participant and 10/s per (participant, topic) (`RateLimited`, with `retryAfterMs`). Hosted publishes count against the automation's buckets.
2. `authorize(Trigger)`. `publish` to a collect or pipe topic → `PolicyForbids`.
3. Validate against the active version's schema (`StepMeter::new(100_000)`) → `InvalidPayload`.
4. Trace: Root → new; Token → `decode` (Valid → child; Expired → new trace with a `stale-parent` trace-log link; Forged → new trace and `traceWarning: "invalid-trace-token"`; Unverifiable → new trace and an `unverifiable` log); Invocation → `ctx.child(event_id, Some(by))`. Then `check_hops`.
5. Envelope (§7.1): `id` = ULID; `source = { node, participant: caller.as_str(), verified }` (false for slice participants, true for automations); `time` = now (RFC 3339, milliseconds, `Z`); `expiresAt` = now + `expiresInMs`, defaulting to 15 min and clamped to 24 h; `signature: null`.
6. Trace-log `event` (metadata only).
7. Enqueue for each eligible subscription (Task 8). Accepting doesn't wait for listeners.

- [ ] **Step 1: tests:**
  - `publish_returns_event_id_before_delivery` (the backend sees no invoke until the actor's next turn; the result holds a 26-char ULID);
  - `payload_65537_bytes_too_large`;
  - `validation_after_grant_check` (a caller with no grant publishing an invalid payload to a foreign topic → `NotGranted`, not `InvalidPayload`);
  - `wrong_schema_version_conflict`;
  - `expires_default_15_min_and_clamped_to_24h`;
  - `forged_token_warns_and_starts_new_trace`;
  - `token_child_has_hops_plus_one`;
  - `eleventh_publish_per_topic_in_burst_window` (bucket holds 100 at 10/s: 100 pass, the 101st is `RateLimited`);
  - `publish_to_collect_topic_policy_forbids`;
  - `source_participant_is_never_from_caller_claim`.
- [ ] **Steps 2–5**, commit `07: publish`.

### Task 8: queues, eligibility, projection, scheduling

**Files:** `router/queue.rs`, `router/sched.rs`, test `tests/dispatch.rs` (FakeBackend records `InvocationRequest`s and ends them on demand).

**Interfaces (produces):**
```rust
pub(crate) struct ListenerQueue { /* VecDeque<Queued>, per-topic byte and count accounting */ }
pub(crate) struct Queued { pub envelope: DeliveredEnvelope, pub bytes: usize, pub schema_version: u32, pub ctx: TraceContext, pub queued_at: Instant, pub expires_at_ms: i64 }
impl ListenerQueue { pub fn push(&mut self, q: Queued, subscribed_topics: usize, limits: &Limits) -> Vec<Queued> /* dropped */; pub fn pop_live(&mut self, now_ms: i64) -> (Option<Queued>, Vec<Queued> /* expired */); }
fn enqueue_event(&mut self, env: &Envelope, ctx: &TraceContext);
fn schedule(&mut self, now: Instant);                // fills free slots
```
Rules:
- **Eligible:** subscriptions to the topic whose grantee is active and whose subscription is active (the version is in `schemaVersions`, or the view-hash exception of §6.5 applies), and that pass `authorize(Deliver)`.
- **Projection:** the payload is reduced to the effective field set. `trace` is reduced to `{traceId, hops}` and `signature` is dropped (§7.2). `bytes` is the serialized size of the projected payload.
- **Per-listener bound:** 1 000 events and 4 MiB, each subscribed topic getting an equal share (`limit / topics`). On overflow, drop the oldest event of the topic using the most of the queue. Drops go to the trace log.
- **Node bound:** 64 MiB across all queues. Beyond it, drop the oldest events of the largest queues. If that isn't enough, the publish itself fails with `Overloaded` *before* it is accepted (checked in Task 7, step 1).
- **Scheduling:**
  - a listener's dispatch invocations never overlap;
  - 32 slots per node and 4 per grantee;
  - free slots go round-robin across grantees with waiting work, in arrival order within a grantee;
  - a listener whose 600/min bucket is empty stays queued, never dropped;
  - an event that expires while waiting is dropped.
- **Invocation start:**
  - re-authorize (`Deliver`, §11.5 "at the moment the operation would take effect") and check repetition;
  - deadline = start + min(listener `timeoutMs` or 1 000, topic `maxListenerTimeoutMs`, 5 000);
  - `act_allowed = true` for dispatch;
  - `invocation_id` = ULID;
  - record the invocation (Task 9), build `InvocationRequest { invocation_id, spec: the grantee's current Arc<WorkerSpec> (version = active content or manifest hash, modules from `backend.cached`/`compile`, max_in_flight = min(4, slots_grantee)), module_id, handler, deadline, authority_until: deadline, act_allowed, time_zone: cfg.time_zone, utc_offset_minutes: from the wall clock }`, and spawn the task that awaits `backend.invoke` and posts `Command::Ended`.

- [ ] **Step 1: tests:**
  - `listener_never_overlaps` (two events: one invoke until the first ends);
  - `slots_4_per_grantee` (one grantee, 6 listeners → 4 invokes);
  - `slots_32_per_node`;
  - `round_robin_across_grantees` (grantee A has 10 waiting and B has 1 → B is invoked before A's 5th);
  - `queue_1000_drops_oldest_of_busiest_topic` (listener subscribed to T1 and T2; 600 events on T1 and 400 on T2, then 1 more on T2 → the oldest T1 event is dropped);
  - `queue_bytes_4mib_bound`;
  - `node_64mib_overload_refuses_publish`;
  - `expired_while_queued_dropped_not_invoked`;
  - `rate_limited_listener_waits_not_dropped` (601 events in a minute → 600 invoked, 1 left waiting);
  - `projection_hides_unselected_fields` (§17.4 `starred-to-task` with `fields: ["subject","threadId"]` never receives `fromAddress`);
  - `delivered_trace_is_reduced`;
  - `revoked_grant_between_queue_and_start_skips_delivery`;
  - `inactive_subscription_version_not_in_range`;
  - `view_hash_exception_keeps_subscription_active` (v2 changes only a field outside the view: still active, and `schemaVersion` is 2 in the envelope).
- [ ] **Steps 2–5**, commit `07: queues and scheduling`.

### Task 9: invocations, host calls, outcomes, circuit breaker

**Files:** `router/invoke.rs`, test `tests/invoke.rs`.

**Interfaces (produces):**
```rust
pub(crate) struct InvocationRecord { pub id: String, pub grantee: Grantee, pub listener_id: String, pub code_hash: Hash, pub mode: InvocationMode /* Dispatch | Action; dry runs never reach the router */,
    pub ctx: TraceContext, pub cause_id: String, pub deadline: Instant, pub act_authority: bool, pub wake_ordinal: u32,
    pub last_act_refusal: Option<ErrorCode>, pub action_execution: Option<String> }
fn on_host_call(&mut self, ticket: &InvocationTicket, call: HostCall) -> Result<HostReply, BusErrorWire>;  // Command::HostCall; result sent on its oneshot
fn on_ended(&mut self, invocation_id: &str, report: InvocationReport);   // Command::Ended
```
Host call handling:
- Unknown or ended invocation, or past its deadline → `NotPermitted` (§9.2 "the bus does not trust the worker"). The grantee, listener, mode and trace always come from the record, never from the call; a ticket whose `grantee`/`version` disagree with the record is refused the same way.
- `KvGet`/`KvList` → Task 10.
- Logs are not host calls: `InvocationReport.logs` is kept only if retention is on (off in the slice), so `on_ended` drops them and adds their count to status.
- `Act`: refused `NotPermitted` unless `act_allowed`. If `!act_authority` (superseded automation version) → `NotGranted`. Paused → `BusPaused`. Then:
  - `Wake` → `Wakes::accept` (09) with a `WakeRequest` whose `key` is `KeySpec::Explicit(k)` when the call names one, else `KeySpec::Default { cause_id: event ID (or action execution ID), listener_id, ordinal }`, the ordinal incremented per wake call; reply `ActReply::Id(wake_id)`;
  - `Publish` → `publish_internal`, with `TraceOrigin::Invocation`;
  - `Notify` → Task 11;
  - `KvSet`/`KvDelete`/`KvCompareAndSet` → Task 10.

  Each refusal is remembered as `last_act_refusal`.

**Outcomes:** from `report.end`: `InvocationEnd::Outcome(InvocationOutcome::Ok(_))` is success (dispatch and action results are `HandlerResult::None`); `Outcome(Error | Trap | Timeout)`, `Killed` (counted as `timeout`) and `StartFailed` are failures; `WorkerCrashed` is a failure for this invocation (the pool reports it for each one that was running). The outcome table gets the kind and code only. Error texts are payload-like and not kept (§12.4).

**Refused downstream:** a failure whose `last_act_refusal` ∈ {`RateLimited`, `Overloaded`, `ParticipantDisabled`, `NotRunning`, `BusPaused`, `HopLimit`, `NotGranted`} is recorded as `refused-downstream`, not counted by the breaker, and counted for status. The first such event per automation per day calls `interrupt_owner`.

**Breaker** (§8.6, persisted per (grantee, listener)):
- 5 consecutive failures trip it: cool-down 1 min, doubling per further trip up to 1 h.
- After the cool-down, one invocation is let through; success resets the streak and resumes the listener.
- On the 3rd consecutive trip the owner is notified and `owner_hold` is set until `dev_resume(Resume::Listener)`.
- Timeouts count only at the listener's own deadline. A worker crash counts as a failure for each running invocation.

- [ ] **Step 1: tests:**
  - `host_call_after_deadline_refused`;
  - `act_in_unknown_invocation_refused`;
  - `grantee_taken_from_record_not_call`;
  - `default_wake_keys_use_event_listener_ordinal` (two wakes → `KeySpec::Default` with ordinals 0 and 1 and the event ID as `cause_id`; stored by 09 as `~<event>/lupe-mail/0` and `~<event>/lupe-mail/1`);
  - `refused_downstream_not_counted` (target disabled: 10 failures after a refused wake → breaker streak stays 0 and the status count is 10);
  - `breaker_trips_after_5`;
  - `breaker_cooldown_doubles_to_1h`;
  - `breaker_third_trip_holds_and_notifies`;
  - `breaker_state_survives_restart`;
  - `crash_counts_for_each_running_invocation` (FakeBackend ends two in-flight invocations with `InvocationEnd::WorkerCrashed`);
  - `logs_dropped_and_counted`;
  - `outcome_keeps_no_error_text`.
- [ ] **Steps 2–5**, commit `07: invocations, host calls, breaker`.

### Task 10: KV

**Files:** `router/kv.rs`, test `tests/kv.rs`.

**Interfaces (produces):** the `Session::kv(KvOp)` handler, where `KvOp` is the B.2 `kv.*` params enum, plus the host-call paths. Namespaces are the participant ID or `owner/<id>`, and nobody reads another's.

Rules:
- Rate: 50 ops/s per grantee (`RateLimited`).
- Keys: 1–256 bytes, else `InvalidPayload`.
- Values: profile-checked JSON, canonicalized before storing, quota 1 MiB (`KvQuotaExceeded`).
- `list`: `limit` defaults to 100 and is capped at 1 000. The cursor is the opaque `base64url(last key)`; an undecodable cursor → JSON-RPC invalid params (08 maps `BusError { code: InvalidPayload, data: {"invalidParams": true} }`).
- CAS: `expected {found:false}` creates only if absent. A present value is compared by canonical form.
- Over the API: refused while the participant is inactive (`ParticipantDisabled`) or the bus is paused.

- [ ] **Step 1: tests:** `kv_quota_1mib`, `key_257_bytes_refused`, `cas_compares_canonically` (stored `{"b":1,"a":2}`, expected `{"a":2,"b":1}` → true), `list_pagination_cursor_opaque`, `kv_rate_limit_50_per_s`, `automation_and_participant_namespaces_isolated`, `kv_refused_when_paused`.
- [ ] **Steps 2–5**, commit `07: KV`.

### Task 11: notify, inbox, action records, action activation

**Files:** `router/notify.rs`, test `tests/notify.rs`.

**Interfaces (produces):** the `Session::notify` handler, the hosted `Notify` path, and `dev_activate_action`.

Notify rules:
1. `authorize(Notify)`: every notifier needs a `notify` grant, automations included.
2. Rate: per notifier, a burst of 5 and 30/h (rolling window `notify:<grantee>`).
3. Content:
   - `title` is cut to 80 characters and `body` to 300, at a grapheme boundary (`unicode-segmentation`), and ended with "…";
   - after cutting, both are sanitized as display strings (§5.3);
   - at most 3 actions; action labels are at most 32 characters (`InvalidPayload` if over, never cut); action IDs follow the identifier grammar and are unique;
   - `data` is at most 4 KiB serialized.
4. A hosted notifier whose module has no action handler cannot post actions (`NotPermitted`).
5. Write the inbox row (sealed content, cap 1 000).
6. With actions, write an action record: notifier, `listener_id` and `code_hash` for hosted code, or the component key for the API; expiry 24 h; caps 50 per notifier and 1 000 in total.
7. Trace node `notification` = `ctx.child(...)`. The `notificationId` is a ULID.

`dev_activate_action(notification_id, action_id)`:
- Refused without consuming the record if the bus is paused or the notifier is inactive.
- Otherwise, in one transaction: `consume_action_record`, checking that the notifier still holds `notify` and, for hosted code, that the code hash equals the active hash (else the action is stale: record discarded, inbox entry marked and owner told).
- Allocate the action's trace node: `ctx.new_generation(notification_id)`.
- Store the pending action with a fresh `execution_id` (ULID).
- Then invoke the handler: `Handler::Action(NotificationAction { notificationId, actionId, data, trace: {traceId, hops: 0} })`, the dispatch deadline rules, `act_allowed = true`, and default wake keys `KeySpec::Default { cause_id: execution_id, listener_id, ordinal }`.
- The pending action ends when the handler finishes and every wake it started is final. 09 reports finality through `RouterCtx::on_wake_final(wake_id, &WakeFinal)`, which queues it; after each `Wakes` call the router drains the queue into `fn on_wake_final(&mut self, wake_id: &str, f: &WakeFinal)` here. A failed handler or a final other than `Acked` marks the inbox entry `failed-action`.
- API-posted actions are delivered by this task, not by 09: `ServerNotification::Action(ActionParams)` to the notifier's primary connection (§10.4). Its `ack` reaches this task when `Wakes::on_ack` returns `false`.
- Revoking `notify` discards the notifier's action records (`discard_action_records_of`).

- [ ] **Step 1: tests:**
  - `notify_needs_grant_for_automations`;
  - `title_500_chars_cut_to_80_with_ellipsis` (the §10.4 M1 fixture: a 500-character task title → 80 characters ending in "…");
  - `cut_respects_grapheme_clusters` (an emoji ZWJ sequence at the boundary is not split);
  - `label_33_chars_refused`;
  - `four_actions_refused`;
  - `duplicate_action_ids_refused`;
  - `actions_without_handler_not_permitted`;
  - `notify_burst_5_then_rate_limited`;
  - `action_consumed_once` (a second activation is refused);
  - `action_starts_new_generation` (the handler's wake has hops 1 and a new generation);
  - `action_refused_while_paused_keeps_record`;
  - `superseded_code_makes_action_stale`;
  - `revoke_notify_discards_records`;
  - `review_ready_approve_wakes_task_update` (the §17.1 `review-ready` fixture: notify, activate `approve` → one wake `com.bearingkind.tasktray/task.update` with `{taskId, status:"done", expectedRevision}`).
- [ ] **Steps 2–5**, commit `07: notify and actions`.

### Task 12: dry-run judging and the owner snapshot

**Files:** extend `router/authz.rs` (`judge`, `RequestSet`), `router/dryrun.rs`, `node.rs` (`snapshot`, `compile_draft`, `dry_run`, `automation_status`, `automation_export`), test `tests/dryrun.rs`.

**Interfaces (produces):** `authz::judge`, `RequestSet`, `NodeSnapshot`, `Node::snapshot`, `Node::compile_draft`, `Node::dry_run`, `Node::automation_status` and `Node::automation_export`, as listed under Interfaces. Section 10 builds `OwnerOps::automation_check` and `OwnerOps::automation_test` on them (the envelope synthesis, the recorder, the KV map, the 60/hour window and the one-at-a-time rule are 10's).

The dry-run path: `OwnerOps::automation_test` (10) validates the draft, builds a `DryRunRequest` whose `recorder` is 10's `DryRunRecorder` (an `Arc<dyn HostCallRouter>` that judges `act` calls with `judge` and records them), and calls `Node::dry_run`, which forwards it to `backend.dry_run` unchanged. 06 runs it under a fresh `GranteeId::DryRun(<ulid>)`, never cached past the run. The router actor records nothing for a dry run: it doesn't see its host calls, and nothing is stored.

`judge` (§13.6, Appendix E): the target exists, the payload validates against the entry or topic schema, the call is within static limits, and the policy permits it (`wakeableBy`, `triggerableBy`). Implicit rights apply first, for the draft's own topics. A call outside `assume_requested` → `NotGranted`; one the policy forbids → `PolicyForbids`; otherwise `Ok`. The step functions are the ones `authorize` uses (Task 2), over `&NodeSnapshot`, so both paths stay identical.

`compile_draft` compiles with `GranteeId::DryRun(<ulid>)` and calls `backend.forget` on it afterwards; 10's `check` uses it for the handler check. `snapshot` reads the last published `Arc<NodeSnapshot>` (no actor turn).

- [ ] **Step 1: tests:**
  - `unrequested_wake_judged_not_granted`;
  - `wakeable_by_self_judged_policy_forbids`;
  - `own_topic_publish_needs_no_request`;
  - `judge_invalid_payload` (a wake payload missing a required field → `InvalidPayload`);
  - `judge_uses_authorize_steps` (for each Task 2 case that has a `judge` counterpart, both return the same real code);
  - `snapshot_published_after_change` (after a register, `node.snapshot()` holds the new topic without awaiting the actor);
  - `dry_run_forwards_unchanged` (FakeBackend receives the `DryRunRequest` with the same recorder; the actor's state and the store are unchanged afterwards);
  - `compile_draft_forgets_grantee` (FakeBackend sees `compile` then `forget` for the same `DryRun` grantee).
- [ ] **Steps 2–5**, commit `07: dry-run judging, owner snapshot`.

### Task 13: router integration (§17.1 path inside the core)

**Files:** test `crates/bkbus-core/tests/flow_17_1.rs` (FakeBackend scripted per module: on invoke, it plays the host calls the fixture's JS would make).

- [ ] **Step 1: test** `mail_to_review_path` (§17.1 table):
  - GmailTray, TaskTray and Taskflow register (`conformance/fixtures/participants/{gmailtray,tasktray,taskflow}/`). Three automations (`conformance/fixtures/automations/{lupe-mail-js,agent-tasks,review-ready}/`) are proposed and dev-approved.
  - Until 09 lands, the `Wakes` stub records each `WakeRequest` and returns a fresh `WakeAccepted`; the wake assertions below check the recorded requests (target, payload, the trace hops of `parent`). After 09 lands, the same test runs against the real `Wakes` with a serving test session.
  - GmailTray publishes `mail.received` from `lupe@example.com` with `domainAuth: "pass"` → `lupe-mail` wakes `dev.taskflow/agent.run` (hops 1).
  - TaskTray publishes `task.created` with the delivered token (hops 2) → `agent-tasks` wakes again (hops 3).
  - `task.status-changed` to `review` (hops 4) → `review-ready` notifies (hops 5).
  - `dev_activate_action(approve)` → a wake of `task.update` with hops 1 in a new generation.
  - The trace log holds one `traceId` throughout.
- [ ] **Step 2: test** `lupe_mail_ignores_spoofed_source` (an event raised on a topic with `triggerableBy: granted` by another grantee holding `trigger` reaches the listener with `source.participant` set to that grantee → the fixture returns without waking).
- [ ] **Steps 3–5:** run, fix what fails (in this section's code only), run, commit `07: §17.1 flow inside the router`.

---

## Section acceptance

- `cargo test -p bkbus-core` is green, `cargo clippy -p bkbus-core --all-features -- -D warnings` is clean, and `cargo build -p bkbus-core` (without `dev-approval`) builds no `dev_*` method.
- Every §11.5 step and the no-leak rule have a dedicated test (Task 2). The §17.1 flow runs against FakeBackend (Task 13).
- Grep check: no `ErrorCode::*` returned to a participant from steps 3, 4, 6, 7 or 8 bypasses `Denial.reported`.

## Sol review

```bash
ART=$(mktemp -d); { echo "Review section 07 (router) of the M1 core slice. Brief: docs/plans/m1-core-slice/07-router.md; architecture: docs/plans/m1-core-slice/00-architecture.md; spec: docs/spec.md (§5.3-5.4, §6.5, §7, §8.1-8.2, §8.5-8.6, §9.2-9.6, §10.4, §11, §12, §13.7). Focus: authorization order and the no-leak rule, atomicity of installs and activations, act authority of superseded automations, queue and slot fairness, refused-downstream accounting. Diff: git diff <section-start>..HEAD -- crates/bkbus-core. Report numbered findings with severity, file:line, problem, fix."; } > $ART/p.md
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o $ART/report.md - < $ART/p.md
```
Verify each finding, then fix it or decline it in `m1-core-slice/reviews/07-sol.md`.

## Handoff

Update `m1-core-slice/handoff.md` with:
- the commit range;
- any deviation of `WorkerPool` from the `InvocationBackend` method set (there should be none; fix 00 if there is);
- the 09 hooks this section calls but stubs (`Wakes::accept` recording requests as in Task 13, the other `Wakes` methods doing nothing, `check_entry_versions` accepting, `share_for` as `max(1, m / n)`, `entry_version_accepted` requiring the active version) until 09 lands;
- which `Node` router commands exist for 10's `OwnerOps` (the list under Interfaces) and any that changed;
- any limits deferred.
