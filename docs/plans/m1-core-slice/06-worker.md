# 06. Worker process and supervisor

**Goal:** listener code runs in per-grantee, App-Sandboxed worker processes that the bus starts, feeds, watches and stops. This unit covers the channel protocol, the `bkbus-worker` binary in run and compile modes, the `WorkerPool` supervisor in `bkbus-core` (which 07b and dry runs in 10a call), the supervisor's half of the "Worker authority" contract, and the **signed-worker measurement that decides design A or B** for the JavaScript runtime (05b).

**Crates:** `crates/bkbus-worker-proto`, `crates/bkbus-worker`, `crates/bkbus-core` (created here with module `workers` only; 07a adds the rest), `xtask` (the `sign` command).

**Spec:** §9.2 (worker processes and OS sandbox; Instances: memory, deadline, "the bus does not trust the worker", compute-only, worker memory; Loading code: compile workers, cache, backstops, cold starts; the M1 latency measurement), §8.5 (time counted; cold start outside the deadline), §8.6 (a crash counts as a failure; the router applies the breaker), §13.6 (dry run), §13.7 (in-flight limits are the router's; this unit enforces the per-worker `max_in_flight` it is given). Amendments 0002 and 0003 (what this unit does **not** claim, below). Evidence: `docs/spikes/worker-runtime.md` F1, F6, F7, F12.

**Prerequisites:** 05a and 05b merged (05b Task 6, design B, is not a prerequisite: it runs only if Task 9 here fails the gate). Note the unit's base commit with `git rev-parse HEAD`. This unit is macOS only: the Linux worker sandbox, packaging and memory controls are M3, and on other targets `spawn` fails closed (below).

## Global constraints (from the spec, verbatim values)

- "One worker process per grantee"; workers "receive listener code and events only over that channel; they never read bundles or bus storage from disk." "The bus closes every inherited descriptor except the channel before exec."
- The worker is "a separately signed helper executable, with the hardened runtime …, its own bundle identifier and exactly one entitlement, `com.apple.security.app-sandbox`".
- "If any part of the sandbox cannot be set up, the worker does not start … (fail closed)."
- "If an invocation is still running 500 ms after its deadline (for example, stuck in a host call), the bus kills the worker process." "If a worker crashes, every invocation running in it fails."
- "The bus expires an invocation ID at the earlier of its deadline and the overall deadline … and checks it in the same transaction that accepts each side effect … takes the grantee, listener, invocation mode and trace context from its own record of the invocation, never from the worker."
- "Starting a worker and loading code do not count against the invocation's deadline. They do count against the event's expiry."
- Worker ceiling: "16 MiB, plus the size of its compiled code, plus 20 MiB for each invocation its grantee can have in flight at once", at most 4, "enforced for the worker's whole life and never lowered"; on macOS sampled from `ri_phys_footprint` every 100 ms.
- Compile workers: "receives only module bytes (never events, KV or host calls) and exits when done"; at most 2 at once and 1 per grantee; "more than 30 s of CPU time is killed". "Only compile workers produce cache entries. A worker that runs invocations never writes to the cache." Compiled code "is never shared between grantees".
- Dry runs: "one at a time, and never displace production workers".
- Workers "exit after 60 s without invocations"; a new version starts "a fresh worker … while the old worker finishes its invocations and exits".
- Latency (M1): handler entry p95 ≤ 20 ms with a running worker, ≤ 150 ms from a cold start with cached compiled code. The slice's gate for the A/B decision is stricter (Task 9).

## Not in this unit

- **The §9.2 packaged acceptance test** (release build, Developer ID, the Data Protection keychain test, container cleanup without an App Data prompt) and **amendment 0002's execution probe** on the packaged helper belong to the later worker packaging plan. This unit verifies the development signing configuration and that the signed helper starts and runs through the production spawn path.
- **Amendment 0003.** The slice does not drop the bootstrap port and claims nothing about the channels App Sandbox leaves open. The spike's bootstrap-port results are evidence about the tested set-up only.
- **Cache persistence.** The compiled-code cache is in memory only (00 decision). Nothing compiled is written to or read from disk, so no unauthenticated code reaches a deserializer. Persistence and its integrity key come with the macOS storage plan.
- **Breaker, suspension and slot derivation.** 07b derives `WorkerSpec.max_in_flight` from the grantee's listeners (§9.2, at most 4), classifies each `InvocationEnd` by 00's `EndClass` table, which alone decides what counts toward the breaker and how each `NotAdmitted` reaches the inbox, and suspends a listener on any load failure, first or later (00 "Worker authority"). This unit enforces the `max_in_flight` it is given, passes the router's ticket through unchanged, and reports what happened (`InvocationEnd`), with the kill reason per invocation.
- **Expiry arithmetic.** The pool samples `ready_at` and passes it to `admit`; it never sees an event's or action record's expiry. The router uses `ready_at` only for the listener deadline (`ready_at + timeout`) and converts the remaining wall time of the expiry at its own turn's `ctx.now` (00 "Worker authority", round 3 #5). 07b tests an admit delayed in the actor.

## Review focus

1. **Admission at the ready boundary.** No `Invoke` is sent before `admit` succeeds, none is sent once the ticket has expired (the end is `NotAdmitted(Expired(ticket.cutoff))`, naming the bound that had passed), and the guest's budget starts at admission, not at `invoke()`. Every `AdmitRefusal` passes through unchanged as `NotAdmitted(r)`, `Unavailable` included. Tests: `refused_at_admit_never_reaches_worker`, `expired_ticket_never_sent`, `slow_cold_start_keeps_budget`.
2. **Authority after admission.** The guest's deadline is the ticket's absolute `authority_until`, so a frame that arrives late shortens the budget and never extends it. Host calls are forwarded only while `now < authority_until`, only for an invocation in flight on that worker, and the kill comes at `authority_until + kill_grace`. Tests: `delayed_invoke_keeps_deadline`, `call_after_authority_refused`, `stalled_host_call_killed_at_backstop`.
3. **One report per cause** (pool step 9's table, 00 "Pool report per cause"). A backstop kill ends each invocation whose own `authority_until + kill_grace` has passed `Killed(OwnDeadline)` and every other one on the worker `Killed(Collateral)`; `forget` or retire ends them `Killed(Collateral)`; a memory-ceiling kill ends all of them `Killed(MemoryCeiling)`; a protocol violation, and any exit the pool did not cause, ends all of them `WorkerCrashed`. Two invocations both past their own backstop at the kill both end `Killed(OwnDeadline)`. An invocation past readiness whose worker dies before its `Invoke` frame is handed to the worker's writer (its `admit` reply pending, or its ticket received and the frame not yet handed off) ends once and gets no `Invoke`: `NotAdmitted(r)` if the reply refused, else `Killed(Collateral)`. Tests: `backstop_kill_reasons_per_invocation`, `backstop_kills_every_overdue_invocation_own_deadline`, `admit_pending_when_worker_dies`, `ticket_received_when_worker_dies`, `forget_stops_and_drops`, `over_ceiling_killed`, `protocol_violation_crashes_in_flight`, `crash_fails_all_in_flight`.
4. **Spawn.** Exactly fds 0–3 as specified, an empty environment, the production spawn path starting the signed helper. Tests: `spawn_fd_layout`, `spawn_env_empty`, `signed_worker_starts_via_spawn`.
5. **No compiled code from disk or from run workers.** Tests: `cache_is_memory_only`, `run_worker_cannot_supply_cache_entries`.
6. **Compute-only refusal end to end** through the real worker. Tests: `collect_act_refused_through_worker`, `pipe_act_refused_through_worker`.
7. **Frames fit the code limit.** The full serialized `LoadModule` and `Compiled` frames for a module of exactly `MAX_GRANTEE_CODE_BYTES` (32 MiB: a JavaScript bytecode map may be that large, §9.2, spec-gaps #67) fit `MAX_FRAME` and cross the channel (the JS `entry` is a `u32` index into the map, so no path travels outside `code`, 00 "Worker channel"); a larger frame is refused before allocation. Tests: `module_at_code_limit_roundtrips`, `oversize_frame_rejected_before_alloc`.

## Interfaces

- Consumes: `bkbus_types::*` (05a Task 1); `bkbus_runtime::{Runtime, RuntimeConfig, EntropySource, JS_COMPILE_FUEL, LoadedModule, InvokeOptions, Host}` (05a, 05b), in `bkbus-worker` only. `bkbus-core` never depends on `bkbus-runtime` (00 crate graph).
- Produces: `bkbus-worker-proto` exactly as in 00 (`ToWorker`, `FromWorker`, `MAX_FRAME`, `write_frame`, `read_frame`, `uptime_ns`, `instant_from_uptime`), depending on `bkbus-types`, `serde`, `postcard` and `libc` (for `clock_gettime_nsec_np`) only. There are no `*Wire` mirror types: `CompiledModule`, `Handler`, `InvocationOutcome`, `HostCall`, `HostReply`, `LoadError` and `BusErrorWire` cross the channel as the `bkbus-types` values themselves, so a `LoadError` stays typed end to end.
- Produces `bkbus-core::workers` exactly as in 00's "Worker pool" block (`GranteeId`, `ModuleRef`, `WorkerSpec`, `InvocationRequest`, `InvocationTicket`, `Cutoff`, `AdmitRefusal`, `InvocationEnd`, `KillReason`, `InvocationReport`, `HostCallRouter`, `DryRunRecorder`, `CompileRequest`, `CacheKey`, `CompileError`, `DryRunRequest`, `DryRunReport`, `PoolConfig` without any cache path, `WorkerPool` with `evict(&CacheKey)`, `worker_ceiling`), plus:

```rust
pub struct PoolStats { pub workers: Vec<WorkerStat>, pub spawns: u64, pub compile_spawns: u64,
    pub invokes_sent: u64, pub cache_entries: usize, pub engine_build: Option<String> }
pub struct WorkerStat { pub grantee: GranteeId, pub version: Hash, pub pid: i32, pub in_flight: u8, pub retiring: bool }
impl WorkerPool {
    /// Requested for 00 (and 07a's InvocationBackend): the engine build that cache keys must use. bkbus-core cannot
    /// call bkbus_runtime::engine_build(), so the pool learns it from the first worker's Ready frame (spawning a
    /// compile-mode worker that is shut down at once if none has started) and keeps it.
    pub async fn engine_build(&self) -> Result<String, CompileError>;
}
#[cfg(feature = "testing")] pub mod testing {
    pub fn worker_exe(hooks: bool) -> PathBuf;          // target/worker[-test]/bkbus-worker (debug profile), checked signed
    pub fn worker_exe_release(hooks: bool) -> PathBuf;  // target/worker-release[-test]/bkbus-worker (release profile), checked signed
}
```

07a's `InvocationBackend` has exactly `WorkerPool`'s methods (all but `new`) and is implemented for `WorkerPool` by forwarding (00). The router's `HostCallRouter` is 07a's `RouterHostCalls` (`backend.rs`, 00 "Invocation backend"), whose `admit` and host-call commands 07b fills; the `DryRunRecorder` is 10a's. Tests here use `TestRouter` (Task 4), a stub of both that 07a/07b and 10a replace.

### The pool's half of "Worker authority" (00 contract)

For each `invoke(req)`:

1. Check `req.spec.max_in_flight` is in 1..=4, else end `StartFailed("max_in_flight out of range")`.
2. Get the live, non-retiring worker for `(spec.grantee, spec.version)`, or start one (Task 4): spawn, wait for `Ready`, send `Hello`, send `LoadModule` for every module of the spec, wait for every `Loaded`. Starting and loading are **not** charged to the invocation.
3. If `req.module_id` failed to load, end `LoadFailed(err)` with the worker's typed `LoadError`. The router is not asked to admit it. Other modules of the same worker keep working; the failure is remembered for the worker's life.
4. Wait in the worker's FIFO until fewer than `spec.max_in_flight` invocations are in flight on it.
5. The invocation enters the worker's **pre-send** set, where it stays until its `Invoke` frame is handed to the worker's writer in step 6 or it ends without one (round 6). The hand-off is the one boundary between pre-send and in flight (round 7): a frame handed to the writer counts as sent (`stats().invokes_sent` counts hand-offs), and if the write then fails or the worker dies, the invocation is in flight and step 9's in-flight rows end it once. `ready_at = Instant::now()`, sampled **before** the call; `router.admit(&req.invocation_id, ready_at)`. The router counts the listener deadline from `ready_at` and converts any event or record expiry at its own turn's `ctx.now`, so the time the call waits for the actor is charged to the listener deadline once and never subtracted from the expiry again (00 "Worker authority", round 3 #5). On `Err(r)` end `NotAdmitted(r)` with `r` unchanged, for every variant (`Expired(cutoff)`, `Ineligible(_)`, and `Unavailable`, the router's admit turn rolled back; 00 `EndClass` maps each): no `Invoke` frame is sent. If the worker dies while the invocation is pre-send, the pool still waits for the `admit` reply and ends the invocation through step 6's check (step 9's last row). On `Ok(ticket)` the pool keeps the ticket exactly as returned, `cutoff` included. It never changes `cutoff` and reads it only to name the expired bound in step 6: 07b recorded it in the invocation record at admission and classifies `Timeout` and `Killed(OwnDeadline)` from it.
6. Step 6 runs in one critical section of the worker's state lock, the lock step 9's causes take to record a cause. First the worker: if a stop cause is recorded, the worker is lost, so end `Killed(Collateral)` and send nothing. Then, just before the frame, read `u = uptime_ns()`, then `now = Instant::now()`, in that order. If `now >= ticket.authority_until`, end `NotAdmitted(AdmitRefusal::Expired(ticket.cutoff))` and send nothing (admission took the whole remaining authority). `authority_until` is the earlier of the two bounds and `cutoff` names which one it is, so this reports the bound that had passed: `ListenerDeadline` (the record or event may still have time) or `EventExpiry` (00 `EndClass` table, round 4 #4). Otherwise build `Invoke` with `deadline_uptime_ns = u + (ticket.authority_until − now).as_nanos()`, move the invocation from pre-send to in flight and hand the frame to the worker's writer, all in that critical section, so a stop cause sees the invocation in exactly one of the two sets; from then on step 9's in-flight rows apply to it. Reading `u` first can only make that deadline earlier, never later. The worker converts it back with `instant_from_uptime` when it acts on the frame, so the time the frame spends in transit comes out of the guest's budget, and the guest's deadline is never after `authority_until`. Arm the kill at `ticket.authority_until + kill_grace`.
7. Each `HostCall` frame: if its `invocation_id` is in flight **on this worker** and `Instant::now() < ticket.authority_until`, forward `router.host_call(&ticket, call)` with the ticket from step 5, unchanged; otherwise reply `not-permitted` without calling the router, and record the refusal in the report's logs (`Warn`). The ticket comes from the router, never from the worker. The pool does not judge the call's mode: the runtime refuses `act` from collect and pipe (05a) and the actor refuses it again from `ticket.mode` (07b).
8. `Done` ends the invocation with `Outcome(outcome)`. The report carries `ready: Some(ready_at)`.
9. When a run worker stops with invocations in flight, each of them ends once, by the **cause** (00 "Pool report per cause", round 4 #5). This one table drives both the reports and the tests:

   | Cause | Invocations in flight end | Task |
   |---|---|---|
   | Deadline backstop: an invocation's `authority_until + kill_grace` passed (SIGKILL) | `Killed(OwnDeadline)` for each invocation whose own `authority_until + kill_grace` has passed at the kill; `Killed(Collateral)` for every other one | 5 |
   | `forget(grantee)`, or retire: the pool stops a worker it no longer wants (`Shutdown`, SIGKILL after `kill_grace`) | `Killed(Collateral)` for all | 4 |
   | Memory ceiling: the sampler saw the footprint above the worker's ceiling (SIGKILL) | `Killed(MemoryCeiling)` for all, whatever their deadlines | 6 |
   | Protocol violation by the worker: a frame the pool does not expect in the worker's state (SIGKILL) | `WorkerCrashed` for all | 4 |
   | Any exit the pool did not cause: EOF on the channel, or the child exited or was killed by someone else | `WorkerCrashed` for all | 5 |
   | Any of the above while an invocation is pre-send: past readiness, its `Invoke` frame not yet handed to the writer (its `admit` reply pending, or its ticket received and the frame not handed off; steps 5–6) | That invocation is not in flight and is not ended by the cause; the pre-send state stays tied to the lost worker. It ends once, at step 6: `NotAdmitted(r)` if the reply refused, else `Killed(Collateral)`, and no `Invoke` is sent (07c then finishes a `Running` execution as `failed-action`, `interrupted`) | 5 |

   The first cause decides. A pre-send invocation is never moved to another worker: it ends with its own. A kill the pool sent is recorded with its cause before the signal, so the child's exit and the EOF that follow it are not a second cause; after a protocol-violation kill they still end everything `WorkerCrashed`, as the table says. `OwnDeadline` is decided per invocation, from that invocation's own `authority_until + kill_grace`. The pool reports causes only; which ends count toward the breaker is decided by 00's `EndClass` table alone (07b). An invocation still waiting for its worker to start (steps 2–4, not yet admitted) is not in flight: if the worker dies during start, for any cause, it ends `StartFailed(<reason>)` (the cause in words, for example "worker protocol violation during start").

## Task 1: `bkbus-worker-proto`

**Files:** create `crates/bkbus-worker-proto/{Cargo.toml,src/lib.rs}` and `tests/frames.rs`.

`MAX_FRAME` is `MAX_GRANTEE_CODE_BYTES + FRAME_OVERHEAD` from `bkbus-types` (00), never a separate number: a component is at most 16 MiB of code, but a JavaScript bytecode map is capped only by the grantee's 32 MiB total (§9.2, spec-gaps #67), so the frame is sized for that. `write_frame` encodes with `postcard::to_stdvec`, checks the length against `MAX_FRAME`, and only then writes the header and body. `read_frame` reads the 4-byte header and checks it against `MAX_FRAME` before allocating the body buffer. `uptime_ns()` is `clock_gettime_nsec_np(CLOCK_UPTIME_RAW)` (the clock behind std's `Instant` on macOS, the same in every process); `instant_from_uptime(d)` is `Instant::now() + (d − uptime_ns())`, or `Instant::now()` when `d` has passed.

- [ ] **Step 1: tests**
  - `roundtrip_all_messages`: every `ToWorker`/`FromWorker` variant through `write_frame`/`read_frame` over a `Vec<u8>` cursor is equal after the round trip.
  - `load_error_stays_typed`: `Loaded { result: Err(LoadError::FunctionTooLarge { index: 3, bytes: 300_000 }) }` and `Compiled { result: Err(LoadError::JsSyntax("x".into())) }` come back as the same variants.
  - `module_at_code_limit_roundtrips`: the largest module the plan allows: a `CompiledModule` of kind `JavaScript` whose `code` is exactly `MAX_GRANTEE_CODE_BYTES` bytes, whose `entry` is `Some(u32::MAX)` (the longest postcard encoding of the index), with all four handlers set and a 256-byte `engine_build` (longer than any real build string). Two full frames are built from it: `ToWorker::LoadModule { module_id: u32::MAX, compiled }` and `FromWorker::Compiled { result: Ok(compiled) }`. For each, `postcard::to_stdvec(&msg)` (the whole body, enum tags and length prefixes included) is at most `MAX_FRAME` bytes, and the frame goes through `write_frame`/`read_frame` and comes back equal. This is the test that `FRAME_OVERHEAD` covers the non-code fields (00 "Worker channel").
  - `write_refuses_oversize`: a `LoadModule` whose `code` is `MAX_FRAME` bytes → `write_frame` returns `InvalidInput` and the writer received 0 bytes.
  - `oversize_frame_rejected_before_alloc`: a header claiming `MAX_FRAME + 1` → `read_frame` returns `InvalidData`, and a counting reader shows only the 4 header bytes were consumed. A header claiming exactly `MAX_FRAME` with a short body → `UnexpectedEof`, not `InvalidData` (the limit is inclusive).
  - `truncated_frame_is_eof`: `UnexpectedEof`.
  - `uptime_tracks_instant`: across a 20 ms sleep, the difference of two `uptime_ns()` readings and the `Instant` elapsed time agree within 1 ms.
  - `instant_from_uptime_converts`: `instant_from_uptime(uptime_ns() + 50_000_000)` lies 49–50 ms after an `Instant::now()` taken just after; a deadline 10 ms in the past gives an instant not after `Instant::now()` taken just after.
  - `depends_on_types_only`: reads the crate's `Cargo.toml` and asserts its `[dependencies]` are exactly `bkbus-types`, `serde`, `postcard` and `libc`.
- [ ] **Step 2:** FAIL. **Step 3:** implement with `postcard` (`use-std`). **Step 4:** PASS. **Step 5:** commit `06: worker channel protocol`.

## Task 2: Spawning and signing: the worker skeleton, `cargo xtask sign`, `workers::spawn`

**Files:** create `crates/bkbus-worker/{Cargo.toml,build.rs,Info.plist,worker.entitlements,src/main.rs,src/sandbox.rs}`; `xtask/src/sign.rs` and `xtask/tests/sign.rs`; `crates/bkbus-core/{Cargo.toml,src/lib.rs,src/workers/mod.rs,src/workers/spawn.rs,src/workers/testing.rs}` and `crates/bkbus-core/tests/workers_spawn.rs`. `bkbus-core` starts with dependencies `bkbus-json`, `bkbus-types`, `bkbus-worker-proto`, `tokio`, `libc`, `async-trait`; 07a adds the rest.

**Worker start (skeleton).** `build.rs` embeds `Info.plist` (`CFBundleIdentifier` `com.bearingkind.bus.worker`) as in the spike. `main` takes argument `run` or `compile` (anything else: exit 64). Before reading fd 3 it runs the **sandbox self-check**: `sandbox_check(getpid(), NULL, SANDBOX_FILTER_NONE) == 1` through `libsystem_sandbox`. The check uses **no environment variable**: the parent passes an empty environment, and App Sandbox initialization may add variables such as `APP_SANDBOX_CONTAINER_ID` and `HOME` to the process's own environment after exec, which the worker ignores. If the check fails, the worker writes no frame and exits with code 78. Otherwise it sends `Ready { pid, engine_build }` on fd 3 and, in this task, waits for frames: `Shutdown` → exit 0; EOF → exit at once. Run and compile modes come in Task 3. The worker never opens files, sockets or processes.

**Spawn** (`workers/spawn.rs`, the only way the pool starts a worker): `socketpair(AF_UNIX, SOCK_STREAM)`, then `fcntl(F_SETFD, FD_CLOEXEC)` on both ends (macOS has no `SOCK_CLOEXEC`); the child end is first moved with `fcntl(F_DUPFD_CLOEXEC, 10)` to a descriptor ≥ 10, so it can never already be 3. Then `posix_spawn` with attribute flag `POSIX_SPAWN_CLOEXEC_DEFAULT` and these file actions, in order:

| fd in the worker | What | File action |
|---|---|---|
| 0 | `/dev/null`, read only | `addopen(0, "/dev/null", O_RDONLY)` |
| 1 | `/dev/null`, write only | `addopen(1, "/dev/null", O_WRONLY)` |
| 2 | `/dev/null`, write only | `addopen(2, "/dev/null", O_WRONLY)` |
| 3 | the child end of the channel (Unix stream socket) | `adddup2(child_end, 3)` |

Every other descriptor is closed by `POSIX_SPAWN_CLOEXEC_DEFAULT` (§9.2: "closes every inherited descriptor except the channel"). `envp` is empty, argv is `[exe, "run"|"compile"]`. The parent closes its copy of the child end after spawning and hands the bus end, non-blocking, to a tokio `UnixStream`. On a target other than macOS, `spawn` returns an error without starting anything, and the pool ends the invocation with `StartFailed("worker sandbox not available on this OS (M3)")`.

**Signing.** `cargo xtask sign [--release] [--test-hooks] [--path <file>]`. Without `--path` it builds `bkbus-worker` (`cargo build -p bkbus-worker`, plus `--release` with `--release` and `--features test-hooks` with `--test-hooks`), copies the binary from `target/debug/` or `target/release/` at once (the next build overwrites it) to `bkbus-worker-unsigned` and `bkbus-worker` in its output directory, and signs the latter. The four output directories:

| Command | Profile | Output directory |
|---|---|---|
| `cargo xtask sign` | debug | `target/worker/` |
| `cargo xtask sign --test-hooks` | debug | `target/worker-test/` |
| `cargo xtask sign --release` | release | `target/worker-release/` |
| `cargo xtask sign --release --test-hooks` | release | `target/worker-release-test/` |

The signing command:

```
codesign --force --timestamp=none -o runtime -i com.bearingkind.bus.worker \
  --entitlements crates/bkbus-worker/worker.entitlements \
  -s "${BKBUS_SIGN_IDENTITY:-DDB307A988C42AE8C2F53C3E3FFD32E712F68AE5}" <path>
```

Then it verifies the result and exits non-zero on any difference: `codesign --verify --strict` passes; `codesign -d --entitlements :- <path>` lists exactly one key, `com.apple.security.app-sandbox = true`; `codesign -dv --verbose=4` shows `Identifier=com.bearingkind.bus.worker`, `flags=0x10000(runtime)`, `TeamIdentifier=9SX8S58CA8`, and an embedded `Info.plist`. After verifying a built worker it writes `sign.json` next to it: `{"profile": "debug"|"release", "testHooks": bool, "path": <absolute path>, "identity": <the SHA-1 identity hash passed to -s>, "teamIdentifier": <TeamIdentifier from codesign -dv>}`. `--path` signs and verifies a given file (10b uses it) and writes no `sign.json`; `--release` and `--test-hooks` are refused with `--path`. Developer ID is only for the later packaging plan. `workers::testing::worker_exe(hooks)` returns `target/worker[-test]/bkbus-worker` and `worker_exe_release(hooks)` returns `target/worker-release[-test]/bkbus-worker`, each after `codesign --verify --strict` passes on it, and panics with "run `cargo xtask sign [--release] [--test-hooks]` first" otherwise.

- [ ] **Step 1: tests**
  - `signing_configuration` (`xtask/tests/sign.rs`): for each of the four signed workers, the verification above passes, the entitlement plists are identical, and `sign.json` names the profile and hooks its directory says, its own path, and `teamIdentifier == "9SX8S58CA8"`.
  - `signed_worker_starts_via_spawn` (`workers_spawn.rs`): `spawn::spawn(worker_exe(false), Mode::Run)` → a `Ready` frame whose `pid` is the spawned pid and whose `engine_build` is non-empty; from the bus side `sandbox_check(pid, NULL, SANDBOX_FILTER_NONE) == 1`; after `Shutdown` the process exits 0.
  - `unsigned_worker_refuses`: the same spawn of `bkbus-worker-unsigned` → exit code 78 and no bytes on the channel.
  - `spawn_fd_layout`: the bus side lists the worker's descriptors with `proc_pidinfo(PROC_PIDLISTFDS)` while it waits for frames: exactly {0, 1, 2, 3}. `proc_pidfdinfo(PROC_PIDFDVNODEPATHINFO)` gives `/dev/null` for 0, 1 and 2, with open mode read for 0 and write for 1 and 2; `PROC_PIDFDSOCKETINFO` for 3 gives `AF_UNIX`, `SOCK_STREAM`. Before spawning, the test opens a file and a pipe **without** `O_CLOEXEC` in the parent; neither appears in the worker.
  - `spawn_env_empty`: `sysctl(KERN_PROCARGS2)` on the worker's pid reports an argument count of 2 and no environment strings.
  - `child_end_moved_high` (unit test of `spawn::plan`): the source descriptor of the `adddup2` action is ≥ 10.
- [ ] **Step 2:** `cargo xtask sign && cargo xtask sign --test-hooks && cargo xtask sign --release && cargo xtask sign --release --test-hooks && cargo test -p xtask --test sign && cargo test -p bkbus-core --features testing --test workers_spawn` → FAIL.
- [ ] **Step 3:** implement. **Step 4:** PASS. **Step 5:** commit `06: worker skeleton, spawn, xtask sign`.

## Task 3: Worker run and compile modes

**Files:** create `crates/bkbus-worker/src/{run.rs,compile.rs,hooks.rs}` and `crates/bkbus-core/tests/workers_modes.rs`. The tests start the signed worker through `workers::spawn` and drive frames by hand.

- **Run mode:** after `Ready`, it expects `Hello` and creates `Runtime` with the 05a/05b defaults (`max_memory_bytes` 16 MiB, `max_stack_bytes` 512 KiB, `js_compile_fuel = JS_COMPILE_FUEL`, `entropy: Os`). If `Hello.engine_build` differs from its own, it exits with code 79. On `LoadModule` it calls `Runtime::load` and sends `Loaded` with the typed result. Each `Invoke` runs on its own thread with `InvokeOptions { deadline: instant_from_uptime(deadline_uptime_ns), time_zone, utc_offset_minutes }`, converted on that thread just before `Runtime::invoke`; the worker never computes a deadline from the time it received the frame. Its `Host` implementation sends `HostCall` with an increasing `seq` and blocks on a per-invocation reply slot, which the reader thread fills from `HostReply`. `log` goes one way as `Log`. When the invocation ends the worker sends `Done`. More than 4 concurrent invocations (the §9.2 maximum) is a protocol error: exit 70. `Shutdown` → finish in-flight invocations, then exit 0. EOF on fd 3 → exit at once.
- **Compile mode:** sets `RLIMIT_CPU` to 30 s (soft and hard) before reading anything. Reads one `Compile`, calls `compile_component` or `compile_js`, sends `Compiled` (the `HandlerSet` and, for JavaScript, the entry index inside the `CompiledModule`), exits 0. `Shutdown` before `Compile` → exit 0 (used by `engine_build()`).
- **Test hooks** (`hooks.rs`, feature `test-hooks`, also enables `bkbus-runtime/entry-marker`; never in `target/worker/` or `target/worker-release/`): run mode with `Hello.grantee == "__slow_load_300ms"` sleeps 300 ms in each `LoadModule`; `"__late_deadline_100ms"` adds 100 ms to every invocation's deadline (models a worker that ignores its deadline); `"__forge_compiled"` sends an unsolicited `Compiled { result: Ok(<a module>) }` after `Hello`; `"__forge_on_second_invoke"` sends a `Log` for an invocation ID the bus never sent, right after it reads the second `Invoke` frame (both invocations are then in flight); `"__delay_invoke_ms_<n>"` (for example `__delay_invoke_ms_100`) makes each invocation's thread sleep `n` ms after the `Invoke` frame is read and before its deadline is converted, which models a frame that arrives `n` ms late; every `Invoke` logs `bkbus-invoke-marker <CLOCK_UPTIME_RAW ns>` at receipt. Compile mode: entry `"__sleep_500ms"` sleeps, `"__spin"` spins, `"__compiled_twice"` sends `Compiled` twice.

- [ ] **Step 1: tests**
  - `run_mode_invokes_component`: `Hello` → `LoadModule(lupe-mail-rust)` → `Invoke(lupe payload)` → one `HostCall::Act(Wake…)`. The test replies `Ok(Act(Id("w1")))` and receives `Done(Ok(None))`.
  - `concurrent_invocations_isolated`: 4 concurrent invokes of `probe-rust` with ops `[{"counter":true}]` → each logs `1`.
  - `load_error_typed`: `LoadModule` of a component `CompiledModule` whose `engine_build` was changed → `Loaded { result: Err(LoadError::Engine(_)) }`.
  - `compile_mode_returns_module`: `Compile(JavaScript, {index.js}, "index.js")` → `Compiled(Ok)` with handlers `{dispatch}` and `entry == Some(0)` (`index.js` is the map's only key). The process exits 0.
  - `compile_mode_reports_load_error`: a JS syntax error → `Compiled(Err(LoadError::JsSyntax(_)))`.
  - `engine_build_mismatch_exits`: `Hello` with another engine build → exit 79.
  - `eof_exits`: closing the bus end makes the worker exit within 200 ms.
- [ ] **Step 2:** FAIL. **Step 3:** implement. **Step 4:** PASS. **Step 5:** commit `06: worker run and compile modes`.

## Task 4: `WorkerPool`: lifecycle

**Files:** create `crates/bkbus-core/src/workers/{worker.rs,pool.rs}` and `crates/bkbus-core/tests/workers_lifecycle.rs`; add `TestRouter` to `workers/testing.rs` (feature `testing`). `TestRouter` implements `HostCallRouter` with a scripted `admit` (a ticket with `authority_until = ready_at + timeout`, `cutoff: ListenerDeadline` and the mode registered per invocation ID; or a scripted `authority_until`, relative to `ready_at` or an absolute `Instant`, and `cutoff`; or a scripted refusal), scripted host-call replies, optional delays (of `admit` and of each reply), a manual hold of one invocation's `admit` (`hold_admit(id)`; `admit_reached(id).await` resolves once that call is waiting; `release_admit(id)` lets it return its scripted result), and one ordered log of every `admit`, `compiled` and host call. It also implements `DryRunRecorder`: `compiled(&handlers)` is logged. `// stub: replaced by 07b's RouterHostCalls, which runs the real admission and authority checks (event expiry, eligibility, the actor's own now < authority_until check), and by 10a's dry-run recorder.`

- **One worker per (grantee, version)**, started on demand by the first `invoke` for that pair, with the `Hello` engine build the pool learned from its first `Ready`. It loads every module of the spec before taking invocations (pool steps 2–3 above), and has at most `spec.max_in_flight` in flight (more wait in a per-worker FIFO). When idle for `idle_timeout` it gets `Shutdown`. `retire(grantee, keep)` stops sending work to other versions; they finish in-flight invocations, then shut down (§9.2: "the old worker finishes its invocations and exits"). `forget(grantee)` sends `Shutdown` to every worker of the grantee, kills any still running after `kill_grace` (their in-flight invocations end `Killed(Collateral)`), and drops the grantee's cache entries. A retiring worker draining its in-flight invocations keeps its backstop (Task 5), with the same kill reasons.
- This task implements pool steps 1–8 ("The pool's half of Worker authority") and step 9's table with its `forget`/retire row (`Collateral`) and protocol-violation row (`WorkerCrashed`), plus the start rule (`StartFailed`). Task 5 adds the backstop row (`OwnDeadline`/`Collateral`), the row for an exit the pool did not cause, the pre-send row (an `admit` reply pending or a ticket received, frame unsent), and log limits, and tests the authority edges; Task 6 adds the memory-ceiling row (`MemoryCeiling`).
- **Protocol violations:** a frame the pool doesn't expect in the worker's state (a second `Ready`, `Compiled` from a run worker, `Done` or `Log` for an unknown invocation, a `Loaded` for an unknown module) kills the worker. Step 9's table: its in-flight invocations end `WorkerCrashed`, never `Killed`; invocations waiting for it to start end `StartFailed`.
- [ ] **Step 1: tests** (with `PoolConfig { idle_timeout: 300ms, .. }` and a `TestRouter` admitting everything):
  - `starts_on_demand_and_reuses`: two sequential invokes → `stats().spawns == 1`, the same pid.
  - `idle_worker_exits`: after 300 ms + 200 ms, `stats().workers` is empty and the pid has exited.
  - `new_version_new_worker`: an invoke with version B while A has one in-flight invocation (`probe-rust` with `[{"kvGet":"k"}]`, the test router holding the reply for 200 ms) → two pids. After `retire(g, Some(B))`, A's invocation completes `Ok` and A's process exits.
  - `per_grantee_isolation`: grantees G1 and G2 → two workers, never one shared.
  - `max_in_flight_enforced`: a spec with `max_in_flight = 2` and 3 concurrent invokes of `[{"kvGet":"k"}]` with replies held 200 ms → the router never sees more than 2 concurrent `KvGet` calls, and the third invocation's `ready` is not before the first one's `ended`.
  - `max_in_flight_out_of_range`: 0 and 5 → `StartFailed`, nothing spawned.
  - `load_failure_per_module`: a spec of `[probe (valid), lupe with a changed engine build]` → invoking the second ends `LoadFailed(LoadError::Engine(_))` and the router's `admit` was not called for it; invoking the first then returns `Ok` on the same pid.
  - `forged_frame_kills_worker`: grantee `"__forge_compiled"` → the worker is killed during start, the invoke that started it ends `StartFailed(_)` with no `admit` call, `stats().cache_entries` is unchanged, and the next invoke starts a new pid.
  - `protocol_violation_crashes_in_flight`: grantee `"__forge_on_second_invoke"`, `max_in_flight = 2`, A and B both `[{"kvGet":"k"}]` with the replies held 2 s and timeout 5 s → after B's `Invoke`, the worker is killed, A and B both end `WorkerCrashed` (neither `Killed(_)`) well before any deadline (`ended − B.ready` < 500 ms), and the next invoke starts a new pid.
  - `forget_stops_and_drops`: with one invocation of `g` in flight (`[{"kvGet":"k"}]`, the reply held 2 s, timeout 5 s), `forget(g)` → that invocation ends `Killed(Collateral)` about `kill_grace` later, not `WorkerCrashed` (the exit after the pool's kill is not a second cause), and the grantee has no workers. (Dropping its cache entries is tested in Task 7, which adds the cache.)
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: worker pool lifecycle`.

## Task 5: `WorkerPool`: admission, invocations, host calls, failures

**Files:** create `crates/bkbus-core/src/workers/invoke.rs` and `tests/workers_invoke.rs`, using Task 4's `TestRouter`; add to `workers/testing.rs` (feature `testing`) `pub fn send_gate(pool: &WorkerPool) -> SendGate`, a free function, so `WorkerPool`'s method set stays 00's. `SendGate::hold(id)` makes that invocation wait after its `admit` returned a ticket and before step 6 (ticket received, frame unsent); `reached(id).await` resolves once it waits there; `release(id)` lets it go on to step 6. Other invocations pass.

- **Backstop:** if `Done` hasn't arrived by `authority_until + kill_grace`, the worker gets SIGKILL. That invocation ends `Killed(OwnDeadline)`, as does any other whose own `authority_until + kill_grace` has also passed; every other in-flight invocation on the worker ends `Killed(Collateral)` (pool step 9, backstop row). The next invoke spawns a fresh worker.
- **Crash:** EOF or a child exit the pool did not cause, with invocations in flight → each ends `WorkerCrashed` (pool step 9, last row; §9.2: "every invocation running in it fails"). The breaker accounting is 07b's (§8.6).
- **Logs:** `Log` frames are appended to the report. The pool applies the §9.3 limits again (a worker is not trusted): at most 100 entries of at most 1 KiB each, then one `(Warn, "log limit reached")`.
- [ ] **Step 1: tests**
  - `host_call_carries_ticket`: the router sees `ticket.grantee == GranteeId::Automation("lupe-mail")`, the version and the invocation ID from the request, whatever the worker sends, and the `cutoff` its `admit` returned (scripted `EventExpiry`, with `authority_until = ready_at + 150ms` under a 200 ms timeout).
  - `refused_at_admit_never_reaches_worker`: `TestRouter` refuses `admit` with `Expired(EventExpiry)` → `NotAdmitted(Expired(EventExpiry))`, passed through unchanged, `stats().invokes_sent` unchanged, and the router saw no host call for that ID (the probe's first op is `kvGet`). The same with the refusal `Unavailable` → `NotAdmitted(Unavailable)`, and with `Ineligible("revoked")` → `NotAdmitted(Ineligible("revoked"))`, each with nothing sent.
  - `expired_ticket_never_sent`: `timeout = 50ms` and `TestRouter` holds `admit` for 100 ms, so the ticket it returns (`authority_until = ready_at + 50ms`, `cutoff: ListenerDeadline`) has passed → `NotAdmitted(Expired(ListenerDeadline))`, `stats().invokes_sent` unchanged, and no host call for that ID (ops `[{"kvGet":"k"}]`). The same with `timeout = 200ms` and a scripted ticket `authority_until = ready_at + 30ms`, `cutoff: EventExpiry` (the expiry is the earlier bound), `admit` held 100 ms → `NotAdmitted(Expired(EventExpiry))`, nothing sent. A control with `admit` held 10 ms → `Ok`.
  - `delayed_invoke_keeps_deadline` (worker side only: `TestRouter`'s ticket is `ready_at + timeout`, `ListenerDeadline`; the router's expiry conversion is 07b's test): grantee `"__delay_invoke_ms_100"`, `timeout = 200ms`, ops `[{"remaining":true}]` → `Ok`, and the logged `remaining` is in [75, 100] (a deadline computed as "now + remaining time" when the worker acts on the frame would give about 200). With grantee `"__delay_invoke_ms_250"` and the same timeout → `Outcome(Timeout)` with no `remaining=` log (the deadline had passed before the guest ran), not `Killed`, and `ended − ready` < 700 ms.
  - `slow_cold_start_keeps_budget`: grantee `"__slow_load_300ms"`, `timeout = 200ms`, ops `[{"remaining":true}]` → `Ok`; the logged `remaining` is in [180, 200]; `report.ready − invoke_called ≥ 300 ms`; `admit` was called once, with that `ready_at`.
  - `call_after_authority_refused`: grantee `"__late_deadline_100ms"`, `timeout = 50ms`, ops `[{"spinMs":80},{"act":"kv-set"}]` through `Dispatch` → the router never sees the `KvSet`, the probe logs `act=not-permitted`, and the report's logs contain the pool's refusal.
  - `stalled_host_call_killed_at_backstop`: the router holds the reply for 2 s, timeout 100 ms → `Killed(OwnDeadline)`, with `ended − ready` in [600, 700) ms. The worker process is gone, and the next invoke works on a new pid.
  - `backstop_kill_reasons_per_invocation`: one worker (`max_in_flight = 2`) runs A (`[{"kvGet":"k"}]`, reply held 2 s, timeout 100 ms) and B (`[{"kvGet":"k"}]`, reply held 2 s, timeout 3 s), both admitted → A ends `Killed(OwnDeadline)` and B ends `Killed(Collateral)`, both with `ended − A.ready` in [600, 700) ms, and neither is `WorkerCrashed`.
  - `backstop_kills_every_overdue_invocation_own_deadline` (round 6; round 7: warmed first): one worker (`max_in_flight = 3`), started and loaded by a first invoke of the same spec (`[]` → `Ok`) before anything below, so no start or load time falls inside the window; then `t0 = Instant::now()`; A and B (`[{"kvGet":"k"}]`, replies held 2 s, timeout 3 s) get scripted tickets with the same absolute `authority_until = t0 + 300 ms`, `cutoff: ListenerDeadline`, so both backstops fall at `t0 + 800 ms`; C (`[{"kvGet":"k"}]`, reply held 2 s, timeout 3 s) gets the default ticket. All three are admitted and their `Invoke` frames sent before `t0 + 300 ms` → A and B both end `Killed(OwnDeadline)` and C ends `Killed(Collateral)`, all with `ended − t0` in [800, 900) ms, none `WorkerCrashed`; the test waits for the three reports under one outer 5 s timeout.
  - `admit_pending_when_worker_dies` (gated on the reply boundary): one worker (`max_in_flight = 2`) runs A (`[{"kvGet":"k"}]`, reply held 2 s, timeout 100 ms), admitted at once. `TestRouter.hold_admit(B)`; after A's `Invoke` is sent, B (`[{"kvGet":"k"}]`, timeout 3 s) is invoked on the same worker; the test awaits `admit_reached(B)`, so B's reply is pending, then awaits A's report: A ends `Killed(OwnDeadline)` (A's backstop killed the worker about 600 ms after A's ready). Only then `release_admit(B)` with a ticket: B ends `Killed(Collateral)`, not before the release; `invoke` returned one report for B; `stats().invokes_sent` grew by exactly 1 (A's); the router logged `admit` once for B and no host call for B. Run again with B's held `admit` refusing `Ineligible("revoked")` → B ends `NotAdmitted(Ineligible("revoked"))`, also only after the release, nothing sent for B. In both runs the next invoke starts a new pid.
  - `ticket_received_when_worker_dies` (round 6, gated on the send boundary): as above, but `TestRouter` admits B at once with a 3 s ticket and `send_gate(&pool).hold(B)`; the test awaits `gate.reached(B)` (B holds its ticket and its frame is unsent), then awaits A's report (`Killed(OwnDeadline)`, the worker is gone), then `gate.release(B)`: B ends `Killed(Collateral)` once, with `ready` set; `stats().invokes_sent` grew by exactly 1 (A's); no host call for B; the router logged `admit` once for B. A control with the gate released before A's backstop: B's `Invoke` is sent, B is in flight and ends `Killed(Collateral)` by the backstop row, with `invokes_sent` grown by 2.
  - `crash_fails_all_in_flight`: 3 in-flight invokes (`[{"kvGet":"k"}]`, replies held 2 s, timeout 5 s), then the test, not the pool, kills the pid (`stats()`) with SIGKILL → three `WorkerCrashed`, none `Killed(_)`.
  - `collect_act_refused_through_worker` and `pipe_act_refused_through_worker`: `probe-rust` with `[{"act":"kv-set"}]` through `Collect` and `Pipe`, with a `TestRouter` whose ticket says `Dispatch` and which would accept the call → the router sees no host call, and the outcomes are `Ok(Answer(Some("\"act=not-permitted\"")))` and `Ok(Step(Abort(Some("act=not-permitted"))))`. The refusal is the runtime's, regardless of the host.
  - `logs_collected`: a JS handler `ctx.log("info","x")` → the report's `logs == [(Info,"x")]`.
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: admission, authority, backstop, crashes`.

## Task 6: Memory ceiling sampling

**Files:** create `crates/bkbus-core/src/workers/memory.rs` and `tests/workers_memory.rs`.

`worker_ceiling(code, n) = 16 MiB + code + 20 MiB × n`, where `code` is the sum of the spec's compiled module sizes and `n` is `spec.max_in_flight` as given. Per worker, a sampler task runs every `sample_every` and reads the physical footprint with `proc_pid_rusage(pid, RUSAGE_INFO_V2).ri_phys_footprint`. Over the ceiling → SIGKILL, and every in-flight invocation on the worker ends `Killed(MemoryCeiling)`, whatever its deadline (pool step 9). The ceiling is fixed at start and never lowered (§9.2). Linux cgroups and RSS sampling are M3; the node-wide 2 GiB reservation accounting is a later plan (gap #21).

- [ ] **Step 1: tests** `ceiling_formula` (unit: `worker_ceiling(1 << 20, 4) == (16 + 1 + 80) << 20`); `over_ceiling_killed` (`ceiling_override = Some(8 MiB)`, `max_in_flight = 2`; `probe-rust` with `[{"touchMib":12},{"spinMs":1000}]` and, admitted first on the same worker, `[{"spinMs":1000}]` → both end `Killed(MemoryCeiling)` within 300 ms of the touch, neither `WorkerCrashed` nor `Killed(OwnDeadline)`); `under_ceiling_survives` (same ops with the default ceiling → `Ok`; the 12 MiB stay under the 16 MiB instance limit, so only the ceiling differs).
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: worker memory ceiling`.

## Task 7: Compile workers and the in-memory code cache

**Files:** create `crates/bkbus-core/src/workers/{compile.rs,cache.rs}` and `tests/workers_compile.rs`.

- `compile(req)`: on a cache hit for `req.cache_key` it returns the hit without spawning. Otherwise it takes a node slot (a semaphore of `compile_slots` = 2) and a per-grantee slot (1); if neither frees within `wall_timeout` it returns `NoCompileSlot`. It spawns a `compile`-mode worker, sends `Compile`, and waits up to `wall_timeout` for the **first** `Compiled` frame (any further frame kills the worker; the first result stands). While waiting it samples CPU time (`ri_user_time + ri_system_time`, converted with `mach_timebase_info`: on Apple silicon the unit is not nanoseconds) every `sample_every` and kills the worker at `compile_cpu_limit` → `CpuBackstop`. `RLIMIT_CPU` in the worker backs this up. A `Compiled(Err(e))` → `CompileError::Load(e)`, typed.
- **Cache** (`cache.rs`): a `HashMap<CacheKey, Arc<CompiledModule>>` inside the pool, in memory only. It is filled only by `compile`, from a compile worker's output, under the request's `cache_key` (never a key the worker names). Run workers never produce entries: a `Compiled` frame from a run worker is a protocol violation (Task 4). `evict(key)` removes one entry (a removed bundle version or automation); `forget(grantee)` removes every entry whose key names the grantee. Entries go to workers only inside `LoadModule` frames for a spec of the same grantee; the router builds those specs from `cached` and `compile` results.
- **Cache key** (§9.2): components → (grantee, module content hash, engine build); JavaScript → (grantee, bundle hash, entry path, engine build). The engine build is `engine_build()` (above).
- [ ] **Step 1: tests**
  - `cache_hit_skips_worker`: compiling the same key twice → `stats().compile_spawns == 1`, and the modules are equal.
  - `cache_not_shared_between_grantees`: the same module for G1 and G2 → two entries and two spawns.
  - `bundle_change_in_imported_file_new_key`: a JS bundle whose only change is `lib/a.js` gets a different `bundle_hash`, and therefore a cache miss and new code. This is the §9.2 conformance case at pool level.
  - `cache_is_memory_only`: the test runs the pool with `HOME`, `TMPDIR` and the current directory set to fresh empty temp directories; after compile, invoke, `evict` and `forget`, all three are still empty. A second `WorkerPool` created in the same process has `cached(key) == None` and compiles again (`compile_spawns == 1` on the new pool). A source check asserts no file under `crates/bkbus-core/src/workers/` contains `std::fs` or `File::`.
  - `run_worker_cannot_supply_cache_entries`: covered by Task 4's `forged_frame_kills_worker`; here, the compile hook `"__compiled_twice"` → the first result is cached under the request's key, the worker is killed, and `cache_entries == 1`.
  - `evict_removes_entry`: after `evict(key)`, `cached(key)` is `None`, and the next `compile` spawns.
  - `forget_drops_cache_entries`: after compiling two keys of `g` and one of `g2`, `forget(g)` → `cached(key)` is `None` for both keys of `g`, and `g2`'s entry stays.
  - `compile_slots_bounded`: 3 concurrent compiles for 3 grantees with the hook `"__sleep_500ms"` → at most 2 compile workers alive at any sample.
  - `one_compile_per_grantee`: 2 concurrent compiles for one grantee → they run sequentially.
  - `cpu_backstop`: `compile_cpu_limit = 1s` with the hook `"__spin"` → `CpuBackstop` within 1.5 s.
  - `engine_build_mismatch_misses`: a key with another engine build misses the cache (§9.2: missing compiled code after an engine update triggers a compile).
  - `engine_build_learned`: on a fresh pool, `engine_build()` spawns one compile-mode worker, returns its `Ready.engine_build`, and a second call spawns nothing.
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: compile workers and in-memory code cache`.

## Task 8: Dry-run lane

**Files:** create `crates/bkbus-core/src/workers/dry_run.rs` and `tests/workers_dry_run.rs`.

`dry_run(req)` takes the single dry-run permit (a semaphore of 1, separate from the compile slots, §9.2: "one at a time … never displace production workers"). It creates the grantee `DryRun(<ulid>)`, compiles in a compile-mode worker (no cache read or write), then starts a run-mode worker for that grantee with `max_in_flight = 1`, and invokes once through the same admission path, with `req.recorder` (an `Arc<dyn DryRunRecorder>`) as the `HostCallRouter` (trait upcasting; its `admit` returns the ticket; its host calls answer act calls). **After a successful compile and before the run worker is admitted, the lane calls `req.recorder.compiled(&handlers)`** with the compile's `HandlerSet`, so the recorder can judge `notify` against the draft's own handlers (00). A compile error skips `compiled`, the run worker and `admit`. It kills both workers afterwards. The recorder is 10a's; tests use `TestRouter` as the recorder (`// stub: replaced by 10a's dry-run recorder`).

- [ ] **Step 1: tests** `dry_run_records_calls` (an inline JS module whose dispatch handler wakes `com.bearingkind.tasktray` entry `task.create` → `invocation.end == Outcome(Ok(None))`, the recorder saw `admit` once and exactly one `Act(Wake{participant:"com.bearingkind.tasktray", entry:"task.create", …})`, and `stats().cache_entries` is unchanged); `dry_run_compiled_before_admit` (a JS module exporting `dispatch` and `notificationAction` → the recorder's log starts with exactly one `compiled(HandlerSet { dispatch: true, action: true, collect: false, pipe: false })`, followed by `admit`, and the report's `compile` is `Ok` with the same `HandlerSet`); `dry_runs_serialized` (two concurrent dry runs, each with a recorder that holds 200 ms → their invocation windows don't overlap); `dry_run_compile_error_reported` (a syntax error → `compile: Err(Load(JsSyntax(_)))`, `invocation: None`, and the recorder logged neither `compiled` nor `admit`). 10a runs the §17.4 `starred-to-task` fixture through the real recorder.
- [ ] **Steps 2–5:** FAIL → implement → PASS → commit `06: dry-run lane`.

## Task 9: Signed-worker measurement and the A/B decision

**Files:** create `crates/bkbus-core/examples/worker_latency.rs` (feature `testing`); update `docs/spikes/worker-runtime.md` ("M1 follow-up") and `handoff.md`.

The example drives a real `WorkerPool` with the signed **release-profile** worker `target/worker-release-test/bkbus-worker` (`testing::worker_exe_release(true)`; the only differences from `target/worker-release/` are the test hooks and the entry marker), so the driver and the worker are both release builds. Before measuring it reads that directory's `sign.json` and refuses to run unless `profile == "release"` and `testHooks == true`, and re-reads `TeamIdentifier` with `codesign -dv --verbose=4`, which must match `sign.json`. It uses a `HostCallRouter` that admits at once, and modules compiled through `pool.compile` (compile workers, memory cache). Modules: `noop-dispatch-rust` (05a) and an inline JavaScript module `export default { dispatch(e, ctx) { ctx.remainingMs(); } }`, the "trivial handler" of §9.2, both with `remainingMs` as the first statement. Handler entry is the runtime's `bkbus-entry-marker` (first `remaining-ms`, 05a); every timestamp is `CLOCK_UPTIME_RAW`.

- **Warm**, n = 1 000 per module: one running worker; from just before `pool.invoke` to the marker. This includes admission, the channel, instantiation, initialization (design A creates the QuickJS runtime and context here), bytecode load and module evaluation. The in-worker part (`bkbus-invoke-marker` to the entry marker) is reported as well.
- **Cold**, n = 50 per module: 50 grantees compiled beforehand (so the code is cached); for each, from just before `pool.invoke` with no worker (spawn, sandbox start, `Ready`, `Hello`, `LoadModule`, admission) to the marker.
- The example reads `getloadavg` before and after each series, and refuses to report a gate result if either reading is above 10.

- [ ] **Step 1:** `cargo xtask sign --release --test-hooks && cargo run -p bkbus-core --features testing --example worker_latency --release`. It prints p50 and p95 for each series, the load averages, and the worker's profile, path, signing identity hash and team (from `sign.json`).
- [ ] **Step 2: decide.** Gate (00 decision): JavaScript warm p95 ≤ 8 ms and cold p95 ≤ 60 ms through the pool. If both hold, design A stays, and the handoff says "05b Task 6 not needed". If either fails, the handoff names 05b Task 6 (design B) as the next session, after which this task is re-run against the snapshot image. Rust numbers are recorded for comparison; they don't gate.
- [ ] **Step 3:** record the numbers, the load averages, the machine, the worker's profile, path, signing identity hash and team, and the decision in `docs/spikes/worker-runtime.md` under "M1 follow-up", and commit `06: signed-worker measurement, A/B decision`. These numbers are from the development machine; the §9.2 measurement on the slowest supported hardware stays with the later packaging plan.

## Unit acceptance

```bash
cargo xtask jsrt && cargo xtask fixtures
cargo xtask sign && cargo xtask sign --test-hooks
cargo xtask sign --release && cargo xtask sign --release --test-hooks
cargo test -p xtask --test sign
cargo test -p bkbus-worker-proto -p bkbus-worker
cargo test -p bkbus-core --features testing --test 'workers_*'
cargo clippy -p bkbus-worker-proto -p bkbus-worker -p bkbus-core --features bkbus-core/testing -- -D warnings
```

All pass on macOS with the signed worker, and Task 9's numbers and the A/B decision are recorded.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-06.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/06-worker.md (read it and
00-architecture.md, especially the "Worker authority" contract) against docs/spec.md §8.5, §8.6, §9.2 and §13.6.
Work read-only. Look for: an Invoke sent before admit succeeds or after the ticket expired, a guest budget that
starts before the ready boundary, or a guest deadline counted from frame receipt instead of deadline_uptime_ns;
frames that cannot carry a module of exactly MAX_GRANTEE_CODE_BYTES (the JS entry is a u32 index); host calls forwarded after authority_until or for an invocation not in flight on that worker; kill paths
that miss the backstop, a crash or the memory ceiling, or an end that differs from pool step 9's cause table (OwnDeadline only for
each invocation past its own authority_until + kill_grace, Collateral for the others and for forget/retire, MemoryCeiling for all on a ceiling kill, WorkerCrashed for
all on a protocol violation or an exit the pool did not cause; a waiter whose admit reply is pending when its worker dies ends
once, at the reply, NotAdmitted(r) or Killed(Collateral), with no Invoke sent, and so does one that holds its ticket but whose
frame was not yet handed to the writer; an invocation that is in both or neither of the pre-send and in-flight sets when a cause is recorded;
two invocations past their own backstop at one kill reported other than both OwnDeadline); an AdmitRefusal not passed through unchanged; an expired ticket reported without its cutoff; descriptors other than 0-3 reaching the worker, a non-empty
environment, or a sandbox self-check that trusts the environment; compiled code written to or read from disk, or
cache entries a run worker can create; compile slots, CPU backstop, dry-run serialization and the recorder's
compiled call before admit; whether the measurement in Task 9 measures a signed release worker and what the A/B
gate needs. Report numbered findings with severity, file:line, the
problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/06-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the last commit: the commit range; the `WorkerPool` API as built if it differs from 00 (in particular `engine_build()`); the A/B decision with its numbers, and whether 05b Task 6 is next; the `PoolConfig` values 07a must pass (`idle_timeout` 60 s, `kill_grace` 500 ms, `sample_every` 100 ms, `compile_slots` 2, `compile_cpu_limit` 30 s); that tests and daemons need `cargo xtask sign` (production worker at `target/worker/bkbus-worker`; release-profile workers from `cargo xtask sign --release [--test-hooks]` in `target/worker-release[-test]/`); that `TestRouter` is a stub 07b replaces with `RouterHostCalls`; that the pool reports per invocation by step 9's cause table (00 "Pool report per cause") and `NotAdmitted(r)` with each `AdmitRefusal` unchanged (`Expired(cutoff)` with the ticket's cutoff, `Ineligible`, `Unavailable`), as 00's `EndClass` table expects; a waiter whose worker dies before its `Invoke` frame is handed to the writer (its `admit` reply pending, or its ticket received and the frame not handed off) ends once with no `Invoke` (`NotAdmitted(r)` or `Killed(Collateral)`), which 07c handles; `TestRouter`'s `hold_admit` and `workers::testing::send_gate` are test-only.
