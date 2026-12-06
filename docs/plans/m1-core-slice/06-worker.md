# 06. Worker process and supervisor

**Goal:** listener code runs in per-grantee, App-Sandboxed worker processes that the bus starts, feeds, watches and stops. This section covers the channel protocol, the `bkbus-worker` binary in run and compile modes, and the `WorkerPool` supervisor in `bkbus-core`, which the router (07) and dry runs (10) call.

**Crates:** `crates/bkbus-worker-proto`, `crates/bkbus-worker`, `crates/bkbus-core` (module `workers`), `xtask` (the `sign` command).

**Spec:** §9.2 (worker processes and OS sandbox, Instances (memory, deadline, "the bus does not trust the worker", worker memory), Loading code (compile workers, cache, backstops, cold starts)), §8.6 (a crash counts as a failure; the router applies the breaker), §13.6 (dry run), §13.7 (in-flight limits are the router's; this section only enforces per-worker `max_in_flight`).

**Prerequisites:** section 05, at least Task 5 for components; JavaScript after 05 Task 8. 06 Task 1 has no prerequisites and may be done before 05.

## Interfaces

- Consumes: `bkbus_runtime::{Runtime, RuntimeConfig, CompiledModule, LoadedModule, Handler, InvokeOptions, InvocationOutcome, HandlerResult, LoadError, HandlerSet, ModuleKind, engine_build}` (05).
- Produces, in `bkbus-worker-proto`:

```rust
pub struct BusErrorWire { pub code: String, pub message: Option<String> }
pub enum LogLevel { Debug, Info, Warn, Error }
pub enum ActCall { KvSet { key: String, value: String }, KvDelete { key: String },
    KvCompareAndSet { key: String, expected: Option<String>, next: String },
    Wake { participant: String, entry: String, payload: String, idempotency_key: Option<String> },
    Publish { topic: String, schema_version: u32, payload: String, expires_in_ms: Option<u32> },
    Notify { notification: String /* JSON text of Notification */ } }
pub enum ActReply { Unit, Bool(bool), Id(String) }
pub enum HostCall { KvGet { key: String }, KvList { prefix: Option<String>, cursor: Option<String>, limit: Option<u32> }, Act(ActCall) }
pub enum HostReply { KvGet(Option<String>), KvList { keys: Vec<String>, cursor: Option<String> }, Act(ActReply) }
pub enum ToWorker { Hello { grantee: String, engine_build: String }, LoadModule { module_id: u32, compiled: CompiledModuleWire },
    Invoke { invocation_id: String, module_id: u32, handler: HandlerWire, remaining_ms: u32, act_allowed: bool,
             time_zone: String, utc_offset_minutes: i32 },
    HostReply { invocation_id: String, seq: u32, reply: Result<HostReply, BusErrorWire> },
    Compile { kind: ModuleKindWire, files: Vec<(String, Vec<u8>)>, entry: String }, Shutdown }
pub enum FromWorker { Ready { pid: u32, engine_build: String }, Loaded { module_id: u32, result: Result<(), String> },
    HostCall { invocation_id: String, seq: u32, call: HostCall }, Log { invocation_id: String, level: LogLevel, message: String },
    Done { invocation_id: String, outcome: OutcomeWire }, Compiled { result: Result<CompiledModuleWire, String> } }
pub fn write_frame<W: Write>(w: &mut W, msg: &impl Serialize) -> io::Result<()>;   // u32 LE length + postcard; ≤ 16 MiB
pub fn read_frame<R: Read, T: DeserializeOwned>(r: &mut R) -> io::Result<T>;      // errors on > 16 MiB before allocating
```

`*Wire` types mirror the 05 types with serde derives. Converting each way is `From` impls in `bkbus-worker-proto`, which depends on `bkbus-runtime`'s plain data types only.

- Produces, in `bkbus-core::workers` (addition to 00, used by 07 and 10):

```rust
pub enum GranteeId { Participant(String), Automation(String), DryRun(String) }   // Display: id, "owner/<id>", "dryrun/<ulid>"
pub struct ModuleRef { pub module_id: u32, pub cache_key: CacheKey, pub compiled: Arc<CompiledModule> }
pub struct WorkerSpec { pub grantee: GranteeId, pub version: Hash /* manifest or automation content hash */,
    pub modules: Vec<ModuleRef>, pub max_in_flight: u8 /* §9.2: ≤ 4 */ }
pub struct InvocationRequest { pub invocation_id: String /* ULID */, pub spec: Arc<WorkerSpec>, pub module_id: u32,
    pub handler: Handler, pub deadline: Instant /* listener deadline, §8.5 */, pub authority_until: Instant /* min(deadline, overall) */,
    pub act_allowed: bool, pub time_zone: String, pub utc_offset_minutes: i32 }
pub struct InvocationTicket { pub invocation_id: String, pub grantee: GranteeId, pub version: Hash, pub act_allowed: bool, pub authority_until: Instant }
pub enum InvocationEnd { Outcome(InvocationOutcome), WorkerCrashed, Killed /* 500 ms backstop or memory ceiling */, StartFailed(String) }
pub struct InvocationReport { pub end: InvocationEnd, pub started: Instant, pub ended: Instant, pub logs: Vec<(LogLevel, String)> }
#[async_trait] pub trait HostCallRouter: Send + Sync {
    async fn host_call(&self, ticket: &InvocationTicket, call: HostCall) -> Result<HostReply, BusErrorWire>;
}
pub struct CompileRequest { pub grantee: GranteeId, pub kind: ModuleKind, pub files: BTreeMap<String, Vec<u8>>, pub entry: String,
    pub cache_key: CacheKey, pub wall_timeout: Duration }
pub enum CacheKey { Component { grantee: String, module_hash: Hash, engine_build: String },
    Js { grantee: String, bundle_hash: Hash, entry: String, engine_build: String } }
pub enum CompileError { Load(LoadError), CpuBackstop, WallTimeout, NoCompileSlot, Worker(String) }
pub struct DryRunRequest { pub kind: ModuleKind, pub files: BTreeMap<String, Vec<u8>>, pub entry: String, pub handler: Handler,
    pub timeout: Duration, pub recorder: Arc<dyn HostCallRouter>, pub time_zone: String, pub utc_offset_minutes: i32 }
pub struct DryRunReport { pub compile: Result<HandlerSet, CompileError>, pub invocation: Option<InvocationReport> }
pub struct PoolConfig { pub worker_exe: PathBuf, pub cache_dir: PathBuf, pub idle_timeout: Duration /* 60 s */,
    pub kill_grace: Duration /* 500 ms */, pub sample_every: Duration /* 100 ms */, pub compile_slots: usize /* 2 */,
    pub compile_cpu_limit: Duration /* 30 s */, pub ceiling_override: Option<u64> /* tests only */ }
pub struct WorkerPool;                                           // Clone
impl WorkerPool {
    pub fn new(cfg: PoolConfig, router: Arc<dyn HostCallRouter>) -> WorkerPool;
    pub async fn invoke(&self, req: InvocationRequest) -> InvocationReport;
    pub async fn compile(&self, req: CompileRequest) -> Result<Arc<CompiledModule>, CompileError>;  // cache hit or compile worker
    pub fn cached(&self, key: &CacheKey) -> Option<Arc<CompiledModule>>;
    pub async fn retire(&self, grantee: &GranteeId, keep_version: Option<Hash>); // other versions stop taking work, finish and exit
    pub async fn forget(&self, grantee: &GranteeId);              // stop workers, delete cache entries (grantee removed)
    pub async fn dry_run(&self, req: DryRunRequest) -> DryRunReport;
    pub fn stats(&self) -> PoolStats;                             // workers by grantee/version, pids, in-flight, spawns, compile spawns
}
pub fn worker_ceiling(code_bytes: u64, max_in_flight: u8) -> u64; // 16 MiB + code + 20 MiB × max_in_flight (§9.2)
```

Section 07 defines the `InvocationBackend` trait (`bkbus-core/src/backend.rs`) with exactly the async and sync methods of `WorkerPool` above (all but `new`) and implements it for `WorkerPool` by forwarding, so the router's tests can use a fake. Changing a `WorkerPool` method signature therefore means updating 00 and 07 in the same commit. The router reaches the pool only through that trait; its `HostCallRouter` is 07's `RouterHostCalls`, which forwards each host call to the router actor.

The router keeps the authoritative invocation record (§9.2 "the bus does not trust the worker"). The pool forwards a host call only while it knows the invocation is in flight on **that** worker and `Instant::now() < authority_until`. Otherwise it answers `not-permitted` itself. The router checks again in the transaction that accepts the side effect. The pool never chooses a grantee, listener or trace context: the ticket comes from the request, never from the worker.

## Task 1: `bkbus-worker-proto`

**Files:** create `crates/bkbus-worker-proto/{Cargo.toml,src/lib.rs}` and `tests/frames.rs`.

- [ ] **Step 1: tests** `roundtrip_all_messages` (every `ToWorker`/`FromWorker` variant through `write_frame`/`read_frame` over a `Vec<u8>` cursor is equal after the round trip); `oversize_frame_rejected_before_alloc` (a header claiming 16 MiB + 1 → `read_frame` returns `InvalidData` without reading the body); `truncated_frame_is_eof` (`UnexpectedEof`).
- [ ] **Step 2:** FAIL. **Step 3:** implement with `postcard` (`use-std`), and `serde` derives on all types. **Step 4:** PASS. **Step 5:** commit `06: worker channel protocol`.

## Task 2: `bkbus-worker` binary

**Files:** create `crates/bkbus-worker/{Cargo.toml,build.rs,Info.plist,worker.entitlements,src/main.rs,src/run.rs,src/compile.rs,src/sandbox.rs}`. `build.rs` embeds `Info.plist` (`CFBundleIdentifier` `com.bearingkind.bus.worker`) as in the spike.

Behaviour:

- **Start:** fd 3 is the channel (a Unix stream `socketpair` end). The environment is empty. Argument `run` or `compile`. **Sandbox self-check (macOS):** the process must be in the sandbox (`APP_SANDBOX_CONTAINER_ID` set **and** `sandbox_check(getpid(), NULL, 0) == 1` via `libsystem_sandbox`). Otherwise it writes no frames and exits with code 78 (fail closed, as §9.2 does on Linux).
- **Run mode:** sends `Ready`. On `Hello` it creates `Runtime` with the 05 defaults and checks that `engine_build` matches (otherwise exit 79). On `LoadModule` it calls `Runtime::load` and sends `Loaded`. Each `Invoke` runs on its own thread, at most `max_in_flight` (the bus never sends more), with `InvokeOptions` built from `remaining_ms` measured from receipt. Its `Host` implementation sends `HostCall` with an increasing `seq` and blocks on a per-invocation reply slot, which the reader thread fills from `HostReply`. `log` goes one-way as `Log`. When the invocation ends the worker sends `Done`. `Shutdown` → finish in-flight invocations, then exit 0. EOF on fd 3 → exit at once.
- **Compile mode:** sets `RLIMIT_CPU` to 30 s (soft and hard) before reading anything. Reads one `Compile`, calls `compile_component` or `compile_js`, sends `Compiled` (the `HandlerSet` included in the wire module), exits 0.
- The worker never opens files, sockets or processes.

- [ ] **Step 1: tests** (`crates/bkbus-worker/tests/worker.rs`; they spawn the **signed** binary via the helper `bkbus_worker::testing::signed_worker()`, which runs `cargo xtask sign` on the test binary path when its code hash changed):
  - `refuses_to_run_unsandboxed` (macOS): the unsigned build exits with 78 and writes no frame.
  - `run_mode_invokes_component`: `Hello` → `LoadModule(lupe-mail-rust)` → `Invoke(lupe payload)` → one `HostCall::Act(Wake…)`. The test replies `Ok(Act(Id("w1")))` and receives `Done(Ok)`.
  - `concurrent_invocations_isolated`: 4 concurrent invokes of a component whose global counter starts at 0 → each reports 1.
  - `compile_mode_returns_module`: `Compile(Js, {index.js}, "index.js")` → `Compiled(Ok)` with handlers `{dispatch}`. The process exits 0.
  - `eof_exits`: closing the bus end makes the worker exit within 200 ms.
- [ ] **Step 2:** FAIL. **Step 3:** implement. **Step 4:** PASS. **Step 5:** commit `06: worker binary`.

## Task 3: `cargo xtask sign`

**Files:** create `xtask/src/sign.rs`.

`cargo xtask sign [<path>]` (default `target/{debug,release}/bkbus-worker`, whichever is newer) runs:

```
codesign --force --timestamp=none -o runtime -i com.bearingkind.bus.worker \
  --entitlements crates/bkbus-worker/worker.entitlements \
  -s "${BKBUS_SIGN_IDENTITY:-DDB307A988C42AE8C2F53C3E3FFD32E712F68AE5}" <path>
```

It then checks that `codesign -d --entitlements :- <path>` lists exactly `com.apple.security.app-sandbox = true`, and that the flags include `runtime`. Developer ID is only for the later packaging plan.

- [ ] **Step 1: test** `xtask/tests/sign.rs::signed_worker_has_one_entitlement` (macOS): after signing, the parsed entitlements plist has exactly one key, and `codesign -dv` shows `flags=0x10000(runtime)` and `TeamIdentifier=9SX8S58CA8`.
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: xtask sign`.

## Task 4: `WorkerPool`: lifecycle

**Files:** create `crates/bkbus-core/src/workers/{mod.rs,spawn.rs,worker.rs,pool.rs}` and `crates/bkbus-core/tests/workers_lifecycle.rs`.

- **Spawning** (`spawn.rs`): `socketpair(AF_UNIX, SOCK_STREAM)`, then `posix_spawn` with `POSIX_SPAWN_CLOEXEC_DEFAULT`, a file action `adddup2(child_end, 3)`, an empty `envp`, and argv `[exe, "run"|"compile"]`. Every other descriptor is closed (§9.2: "closes every inherited descriptor except the channel"). The bus end is set non-blocking and handed to a tokio `UnixStream`.
- **One worker per (grantee, version)**, started on demand by the first `invoke` for that pair. It loads every module of the spec before taking invocations, and has at most `spec.max_in_flight` in flight (more wait in a per-worker FIFO; the router normally doesn't send more). When idle for `idle_timeout` it gets `Shutdown`. `retire(grantee, keep)` stops sending work to other versions; they finish in-flight invocations, then shut down (§9.2: "the old worker finishes its invocations and exits").
- [ ] **Step 1: tests** (with `PoolConfig { idle_timeout: 300ms, .. }`):
  - `starts_on_demand_and_reuses`: two sequential invokes → `stats().spawns == 1`, the same pid.
  - `idle_worker_exits`: after 300 ms + 200 ms, `stats().workers` is empty and the pid has exited.
  - `new_version_new_worker`: an invoke with version B while A has one in-flight invocation (a component blocking on a host call the test router holds for 200 ms) → two pids. After `retire(g, Some(B))`, A's invocation completes `Ok` and A's process exits.
  - `per_grantee_isolation`: grantees G1 and G2 → two workers, never one shared.
  - `only_channel_fd_inherited` (macOS): a selftest component can't see this, so the test lists the worker's open fds with `proc_pidinfo(PROC_PIDLISTFDS)` from the bus side and asserts {0,1,2,3}, where 0–2 are `/dev/null`.
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: worker pool lifecycle`.

## Task 5: `WorkerPool`: invocations, host calls, failures

**Files:** create `crates/bkbus-core/src/workers/invoke.rs` and `tests/workers_invoke.rs`, with a `TestRouter` implementing `HostCallRouter` (scripted replies, optional delays, a call log).

- **Host calls:** the reader task receives `HostCall`, looks up the invocation in the worker's in-flight table, and forwards it with the request's `InvocationTicket` only if `now < authority_until`. Otherwise it replies `not-permitted` and logs it. Calls for unknown or ended IDs get `not-permitted` without reaching the router. `Log` messages are appended to the report.
- **Backstop:** if `Done` hasn't arrived by `deadline + kill_grace`, the worker gets SIGKILL. Every in-flight invocation on it ends with `Killed`, and the next invoke spawns a fresh worker.
- **Crash:** EOF or child exit with invocations in flight → each ends `WorkerCrashed` (§9.2: "every invocation running in it fails"). The breaker accounting is the router's (§8.6).
- [ ] **Step 1: tests**
  - `host_call_carries_ticket`: the router sees `ticket.grantee == GranteeId::Automation("lupe-mail")`, the version and the invocation ID from the request, whatever the worker sends.
  - `call_after_authority_refused`: `authority_until = now + 50ms`, while the component sleeps by busy-looping until 80 ms and then calls `kv-set` → the router is never called, the guest gets `not-permitted`, and the outcome is `Error("not-permitted")` or `Timeout` depending on the deadline. Set `deadline` to 200 ms so the result is `Error`.
  - `stalled_host_call_killed_at_backstop`: the router holds the reply for 2 s, deadline 100 ms → `Killed`, with `ended - started` in [600, 700) ms. The worker process is gone, and the next invoke works on a new pid.
  - `crash_fails_all_in_flight`: 3 in-flight invokes, then the test kills the pid (`stats()`) with SIGKILL → three `WorkerCrashed`.
  - `logs_collected`: a JS handler `ctx.log("info","x")` → the report's `logs == [(Info,"x")]`.
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: invocations, authority, backstop, crashes`.

## Task 6: Memory ceiling sampling

**Files:** create `crates/bkbus-core/src/workers/memory.rs` and `tests/workers_memory.rs`.

`worker_ceiling(code, n) = 16 MiB + code + 20 MiB × n`, where `code` is the sum of the spec's compiled module sizes. Per worker, a sampler task runs every `sample_every` and reads the physical footprint with `proc_pid_rusage(pid, RUSAGE_INFO_V2).ri_phys_footprint`. On Linux it reads `/proc/<pid>/statm` RSS until M3 adds cgroups. Over the ceiling → SIGKILL, and the in-flight invocations end `Killed`. Only one per-worker ceiling is enforced, fixed at start and never lowered (§9.2). The node-wide 2 GiB reservation accounting is a later plan.

- [ ] **Step 1: tests** `ceiling_formula` (unit: `worker_ceiling(1 << 20, 4) == (16 + 1 + 80) << 20`); `over_ceiling_killed` (`ceiling_override = Some(8 MiB)`, a component that touches 12 MiB of linear memory and then spins → `Killed` within 300 ms of the touch); `under_ceiling_survives` (same component with the default ceiling → `Ok`).
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: worker memory ceiling`.

## Task 7: Compile workers and the code cache

**Files:** create `crates/bkbus-core/src/workers/{compile.rs,cache.rs}` and `tests/workers_compile.rs`.

- `compile(req)`: on a cache hit for `req.cache_key` it returns the hit without spawning. Otherwise it takes a node slot (a semaphore of `compile_slots` = 2) and a per-grantee slot (1); if neither frees within `wall_timeout` it returns `NoCompileSlot`. It spawns a `compile`-mode worker, sends `Compile`, and waits up to `wall_timeout`. While waiting it samples CPU time (`ri_user_time + ri_system_time`) every `sample_every` and kills the worker at `compile_cpu_limit` → `CpuBackstop`. `RLIMIT_CPU` in the worker backs this up.
- **Cache** (`cache.rs`): files `cache_dir/<sha256(grantee)>/<sha256(postcard(cache_key))>.bin`, containing the postcard `CompiledModuleWire` with its handler set, written atomically (temp file + rename) by the **supervisor**, from compile-worker output only. Run workers never write the cache (§9.2); they don't have the path. `forget(grantee)` deletes the grantee's directory. Entries for a removed bundle version or automation are deleted by the router through `forget` or a `remove(key)` call. **Integrity** (an HMAC with the store's integrity key, §9.2 "authenticated") is deferred to the macOS storage plan. Until then a same-user process could alter cached code, which §4.3 puts out of scope, so the slice lacks only tamper detection. Record this in the handoff.
- **Cache key** (§9.2): components → (grantee, module content hash, `engine_build()`); JavaScript → (grantee, bundle hash, entry path, `engine_build()`).
- [ ] **Step 1: tests**
  - `cache_hit_skips_worker`: compiling the same key twice → `stats().compile_spawns == 1`, and the bytes are equal.
  - `cache_not_shared_between_grantees`: the same module for G1 and G2 → two entries and two spawns.
  - `bundle_change_in_imported_file_new_key`: a JS bundle whose only change is `lib/a.js` gets a different `bundle_hash`, and therefore a cache miss and new code. This is the §9.2 conformance case at pool level.
  - `compile_slots_bounded`: 3 concurrent compiles for 3 grantees, with a test-hook worker that sleeps (feature `test-hooks`: compile mode honours `entry == "__sleep_500ms"`) → at most 2 workers alive at any sample.
  - `one_compile_per_grantee`: 2 concurrent compiles for one grantee → they run sequentially.
  - `cpu_backstop`: `compile_cpu_limit = 1s` with the hook `entry == "__spin"` → `CpuBackstop` within 1.5 s.
  - `engine_build_mismatch_misses`: changing `engine_build` misses the cache (§9.2: missing compiled code after an engine update triggers a compile).
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: compile workers and code cache`.

## Task 8: Dry-run lane

**Files:** create `crates/bkbus-core/src/workers/dry_run.rs` and `tests/workers_dry_run.rs`.

`dry_run(req)` takes the single dry-run permit (a semaphore of 1, separate from the compile slots, §9.2: "one at a time … never displace production workers"). It creates the grantee `DryRun(<ulid>)`, compiles in a compile-mode worker (no cache read or write), then starts a run-mode worker for that grantee with `max_in_flight = 1`, and invokes once with `req.recorder` as the host-call router and `act_allowed = true`. It kills both workers afterwards. The recorder (built in 10) answers act calls with "would-accept" IDs and validates them against the catalogue; the pool doesn't care.

- [ ] **Step 1: tests** `dry_run_records_calls` (the §17.4 `starred-to-task` fixture with a recorder → `invocation.end == Outcome(Ok(None))`, the recorder saw exactly one `Act(Wake{participant:"com.bearingkind.tasktray", entry:"task.create", …})`, and no cache file was created); `dry_runs_serialized` (two concurrent dry runs, each with a recorder that holds 200 ms → their invocation windows don't overlap); `dry_run_compile_error_reported` (a syntax error → `compile: Err(Load(JsSyntax(_)))`, `invocation: None`).
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: dry-run lane`.

## Section acceptance

- `cargo xtask sign && cargo test -p bkbus-worker-proto -p bkbus-worker -p bkbus-core --test 'workers_*'` passes on macOS with the signed worker.
- 05's latency gate is re-run through the pool, sandboxed and cold, and the numbers are recorded.

## Sol review

As in 05: `git diff <section-start>..HEAD` plus a prompt naming `06-worker.md`, `00-architecture.md` and spec §9.2. Focus: fd inheritance, the authority and expiry checks, the kill paths, cache write paths, the sandbox self-check. `codex exec -m gpt-6.2-sol -s read-only …`. Dispositions go in `reviews/06-sol.md`.

## Handoff

Update `handoff.md`: the commit range; the `WorkerPool` API as built, if it differs from above; the cache-integrity gap, which the storage plan must close; the measured cold and warm numbers through the pool; and the `PoolConfig` values 07 must pass (`idle_timeout` 60 s, `kill_grace` 500 ms, `sample_every` 100 ms, `compile_slots` 2, `compile_cpu_limit` 30 s).
