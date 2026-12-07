# 05a. Shared types and the component runtime

**Goal:** the plain host-boundary types every later crate shares (`bkbus-types`), and the production version of the spike's component runtime. `bkbus-runtime` compiles, loads and invokes listener **components** on Wasmtime/Pulley with the limits and imports of §9.2 and Appendix D. JavaScript (the `bkbus-jsrt` component and `compile_js`) is 05b.

**Crates:** `crates/bkbus-types` (Task 1), `wit/bearingkind-bus`, `wit/deps`, `crates/bkbus-runtime`, `xtask` (the `fixtures` command), the Rust fixture crates `conformance/fixtures/automations/{lupe-mail-rust,noop-dispatch-rust,probe-rust}`.

**Spec:** §8.5 (deadlines, time counted), §9.2 (Engine, Instances, Loading code: components, compute-only, "the bus does not trust the worker"), §9.3 (`log` limits), Appendix D.1, D.2, §17.1 (`lupe-mail` in Rust). Evidence and pitfalls: `docs/spikes/worker-runtime.md` F5, F8, F10, F12. Start from the spike's code in `spikes/worker-runtime/`, but do not copy its shortcuts (per-memory limit, sleep-based ticker, generic WASI linker).

**Prerequisites:** section 01 (`bkbus-json`, for strict parsing of values crossing the interface). Toolchain per 00. Note the unit's base commit with `git rev-parse HEAD`, for the review diff. **Task 1 is small and is done first**, before 03 and the rest of this unit, so 02–04 and 05a–06 can proceed in parallel after it.

## Global constraints (from the spec, verbatim values)

- "An instance's linear memories are limited to 16 MiB in total (default). An instance may have at most 4 linear memories, 16 core instances and 20 000 table elements, and a Wasm stack of 512 KiB." "An instance that exceeds its limit traps and the invocation fails." The total counts initial allocation and growth across every memory of the store.
- "The worker advances the engine's epoch every millisecond of monotonic time, and an instance that reaches its deadline traps. A call that would block (`wasi:io/poll`) traps at once." Fuel is not used for invocations.
- "A fresh instance per invocation": a new `Store` and instance each time, from the compiled code kept in memory.
- A component fails to load if it "is not a valid component, imports anything outside the permitted set (Appendix D.2), exports no handler interface, has more than 10 000 functions or a function body larger than 256 KiB, or compiles to more than 16 MiB of code. Exports other than the handler interfaces (for example `wasi:cli/run`) are ignored."
- "In collect and pipe invocations the worker links the `act` interface to an implementation that refuses every call with `not-permitted`". The runtime decides this from the handler's mode, never from the host.
- `log` messages: at most 1 KiB each and 100 per invocation (§9.3). stdout and stderr lines become `log` at `info` and `error` (D.2).
- `exit` traps, even with success (D.2).

## Review focus

1. **The memory total.** The limiter must count every memory of the store, refuse initial allocation and growth past 16 MiB in total, and make the refusal a **trap** (not a `-1` from `memory.grow`). Tests: `memory_growth_past_total_traps`, `memory_initial_total_traps`.
2. **Epoch from elapsed time**, not from sleeps (F12). Test: `epoch_catches_up_after_stall`.
3. **Import check by name and semver**, with the offending import named exactly. Tests: `forbidden_import_named`, `bus_package_semver`.
4. **Compute-only refusal in the runtime**, whatever the host would answer. Tests: `collect_act_refused_in_runtime`, `pipe_act_refused_in_runtime`.
5. **Deserialization only from bytes the bus produced, for this engine build.** `load` checks `engine_build` before `Component::deserialize`, and nothing in the crate reads compiled code from a file. Tests: `load_rejects_other_engine_build`, `no_file_deserialization`.

## Interfaces

- Consumes: `bkbus_json::parse` (01).
- Produces: every type of 00's **bkbus-types** block (Task 1), and the `bkbus-runtime` API of 00 except `compile_js` and `JS_COMPILE_FUEL`, which 05b adds. In this unit, `load` of a `ModuleKind::JavaScript` module returns `LoadError::Engine("JavaScript runtime not built")` (`// stub: replaced by 05b Task 4`).
- Additions owned by this unit (no change to 00's signatures):
  - `bkbus-runtime` cargo feature `test-entropy`: `EntropySource::Script` (00), implemented in Task 4.
  - `bkbus-runtime` cargo feature `entry-marker` (used only by 06's signed-worker measurement): at the first `remaining-ms` call of each invocation the runtime calls `host.log(LogLevel::Debug, "bkbus-entry-marker <ns>")`, where `<ns>` is `clock_gettime_nsec_np(CLOCK_UPTIME_RAW)`, a system-wide monotonic clock the bus side can compare against. This is the spike's corrected marker (handler entry = first `remaining-ms`). Never enabled in a production worker.
  - `limits::check_code_size(len: u64) -> Result<(), LoadError>` (`pub(crate)`): `CodeTooLarge(len)` when `len > MAX_CODE_BYTES` (16 MiB, the §9.2 component limit). Only `compile_component` calls it.
  - `bkbus_types::check_grantee_code_size(total: u64) -> Result<(), LoadError>` (`pub`, in `bkbus-types`, Task 1): `Err(LoadError::CodeTooLarge(total))` when `total > MAX_GRANTEE_CODE_BYTES` (32 MiB, §9.2 "a grantee's compiled code is limited to 32 MiB in total"), `Ok(())` otherwise. It is **the one grantee code-size check** (00 "Worker channel", round 4 #10), and it lives in `bkbus-types` because `bkbus-core` never depends on `bkbus-runtime` (00 crate graph). Its callers: 05b's `compile_js` on the encoded bytecode map (§9.2 sets no per-module JavaScript cap, so a single JavaScript module is refused only when it alone exceeds the grantee total; 00, spec-gaps #67); 07a's `check_grantee_code` on the sum of a grantee's modules, mapping the `Err` to `InvalidBundle` with its text; 07b on the sum of a `WorkerSpec`'s modules, keeping the typed `LoadError::CodeTooLarge` as a load failure. None of them compares against `MAX_GRANTEE_CODE_BYTES` itself.
  - `engine_build()` (00): `"<wasmtime version>/<config digest>/<jsrt part>"`. The config digest is the first 16 hex digits of the SHA-256 of the run engine's settings written as sorted `key=value` lines (`engine_config.rs`, Task 3). The jsrt part is `"nojsrt"` in this unit; 05b Task 1 replaces it with the first 16 hex digits of the jsrt artifact's SHA-256.

`Host` is as in 00. `remaining_ms`, `time_zone` and `utc_offset_minutes` are answered from `InvokeOptions` inside the runtime, so the worker's `Host` implementation receives only KV, log and act calls. Those three methods stay on the trait for dry runs.

## Task 1: `bkbus-types`

**Files:** create `crates/bkbus-types/{Cargo.toml,src/lib.rs}` and `crates/bkbus-types/tests/types.rs`; add the crate to the workspace.

The crate holds exactly the types and constants of 00's **bkbus-types** block (including `MAX_CODE_BYTES`, `MAX_GRANTEE_CODE_BYTES` and `FRAME_OVERHEAD`; 06's `MAX_FRAME` is `MAX_GRANTEE_CODE_BYTES + FRAME_OVERHEAD`), with `serde` derives, `Debug, Clone, PartialEq, Eq`, and `thiserror::Error` on `LoadError`. Dependencies: `serde` and `thiserror` only (`postcard` as a dev-dependency). Rules, so every type stays postcard-compatible: no `serde_json::Value` (JSON crosses as text), no `#[serde(untagged)]`, `flatten` or `skip_serializing_if` (postcard is not self-describing and cannot skip fields). `CompiledModule.entry` is `Option<u32>`: `None` for a component; for JavaScript, the entry path's index among the bytecode map's keys in sorted order, which 05b's `compile_js` sets and its `load` resolves back to the path. No path travels outside `code`, so a frame needs no path-length limit (00 "Worker channel"). Methods: `HandlerMode::may_act` (`Dispatch` and `Action` true, `Collect` and `Pipe` false) and `Handler::mode`. Function: `check_grantee_code_size(total: u64) -> Result<(), LoadError>` (Interfaces above).

`LoadError`'s `Display` is the reason text that `register` and proposals report (§9.2: "naming the module and the reason"). Pinned texts:

| Variant | Display |
|---|---|
| `InvalidComponent(m)` | `not a valid component: {m}` |
| `ForbiddenImport(n)` | `imports {n}, which is not permitted` |
| `NoHandler` | `exports no handler interface` |
| `TooManyFunctions(n)` | `has {n} functions (limit 10000)` |
| `FunctionTooLarge { index, bytes }` | `function {index} has a body of {bytes} bytes (limit 262144)` |
| `CodeTooLarge(n)` | `compiles to {n} bytes of code (limit {MAX_CODE_BYTES} for a component, {MAX_GRANTEE_CODE_BYTES} for a grantee's code in total)`, that is `… (limit 16777216 for a component, 33554432 for a grantee's code in total)`. One text for both limits, since `CodeTooLarge` carries only the size. |
| `JsSyntax(m)` | `syntax error: {m}` |
| `JsImport(m)` | `import error: {m}` |
| `JsEvaluation(m)` | `top-level evaluation failed: {m}` (variant requested for 00 by 05b Task 4: a module that throws while its top level is evaluated) |
| `FuelExhausted` | `compile fuel budget exhausted` |
| `Engine(m)` | `engine error: {m}` |

- [x] **Step 1: tests** `postcard_roundtrip_every_type` (one value of every type and every enum variant, `postcard::to_stdvec` then `from_bytes`, equal); `may_act_by_mode`; `handler_mode_matches_variant` (each `Handler` variant gives its `HandlerMode`); `load_error_display` (the table above, one assertion per row); `code_limits` (`MAX_CODE_BYTES == 16 << 20`, `MAX_GRANTEE_CODE_BYTES == 32 << 20`, `FRAME_OVERHEAD == 1 << 20`); `grantee_code_too_large` (`check_grantee_code_size(MAX_GRANTEE_CODE_BYTES + 1)` → `Err(LoadError::CodeTooLarge(MAX_GRANTEE_CODE_BYTES + 1))`; `MAX_GRANTEE_CODE_BYTES` → `Ok(())`; `MAX_CODE_BYTES + 1` → `Ok(())`, since the component limit does not apply here).
- [x] **Step 2:** `cargo test -p bkbus-types` → FAIL (crate missing).
- [x] **Step 3:** implement.
- [x] **Step 4:** PASS, and `cargo clippy -p bkbus-types -- -D warnings` clean. **Step 5:** commit `05a: bkbus-types`.

## Task 2: WIT packages

**Files:** create `wit/bearingkind-bus/bus.wit` (Appendix D.1 verbatim), `wit/deps/wasi-0.2.6/` (copied from the `wasmtime-wasi` 51.0.1 crate's `wit/deps`), `crates/bkbus-runtime/{Cargo.toml,src/lib.rs}` (empty library for now) and `crates/bkbus-runtime/tests/wit.rs`. The internal package `wit/internal/js-load.wit` is 05b's.

- [ ] **Step 1: tests** `wit_package_parses`: parses `wit/bearingkind-bus` with `wit_parser::Resolve::push_dir` and asserts the package name `bearingkind:bus@1.0.0` and that world `listener` exports exactly the four handler interfaces. `wit_matches_spec`: extracts the ```` ```wit ```` block of Appendix D.1 from `docs/spec.md` and asserts it is byte-identical to `bus.wit`.
- [ ] **Step 2:** `cargo test -p bkbus-runtime --test wit` → FAIL (files missing).
- [ ] **Step 3:** add the files.
- [ ] **Step 4:** PASS. **Step 5:** commit `05a: WIT package`.

## Task 3: Engine, limits and deadlines

**Files:** create `crates/bkbus-runtime/src/{engine.rs,engine_config.rs,limits.rs,epoch.rs}`, `tests/limits.rs`, and component text fixtures under `tests/wat/`.

- [ ] **Step 1: tests** (component fixtures are WAT text, loaded with `Component::new` through the `wat` feature; each test gives every other limit headroom):
  - `memory_growth_past_total_traps`: a component with 2 memories of 1 page each. The handler grows the first by 10 MiB, then the second by 10 MiB → `InvocationOutcome::Trap(msg)` with `msg` containing "memory limit". Control in the same test: growing the second by 5 MiB instead → `Ok` (the total stays under 16 MiB).
  - `memory_initial_total_traps`: a component whose 2 memories each declare 9 MiB initial → `Trap` containing "memory limit", and the handler's first statement (a stdout write) never produced a log line.
  - `single_memory_boundary`: one memory grown to exactly 16 MiB → `Ok`; one page more → `Trap`.
  - `fifth_memory_traps`: 5 memories of 1 page → `Trap` naming the memory count.
  - `seventeenth_core_instance_traps`: a component instantiating a trivial core module 17 times → `Trap`; 16 times → `Ok`.
  - `table_elements_capped`: two tables whose elements (initial plus growth) total 20 001 → `Trap`; 20 000 → `Ok`.
  - `five_small_tables_instantiate`: a component with 5 tables of 10 elements each (50 in total, within the 20 000 budget) → `Ok`. §9.2 caps table elements, not the number of tables.
  - `stack_limit_traps`: unbounded recursion → `Trap(msg)` with `msg` containing "stack".
  - `deadline_traps_busy_loop`: `loop br 0` with a 50 ms deadline → `Timeout`, wall time in [50, 70) ms.
  - `deadline_already_passed`: a deadline in the past → `Timeout` without instantiating (the handler's stdout write never logged).
  - `epoch_catches_up_after_stall` (unit test on `epoch::Ticker`): `ticker.advance_to(Duration::from_millis(10))` from 0 sets the epoch to 10, and `advance_to(10ms)` again leaves it unchanged.
  - `fresh_instance_per_invocation`: a component that increments a global and returns it reports 1 on each of 3 invocations.
- [ ] **Step 2:** run → FAIL.
- [ ] **Step 3: implement**
  - `engine_config.rs` depends only on `wasmtime` (05b's `xtask jsrt` includes this one file with `#[path]` to precompile the JS runtime with the same settings, so there is one source of truth). It provides `run_config()`, `compile_config()` and `config_digest()`. Both configs: `target("pulley64")`, `epoch_interruption(true)`, `max_wasm_stack(512 KiB)`, `memory_init_cow(false)`. The **run engine** has `consume_fuel(false)`; the **compile engine** has `consume_fuel(true)` and is used only by 05b's `compile_js`.
  - `limits::Limiter` implements `wasmtime::ResourceLimiter`. It keeps a running total of linear-memory bytes across all memories of the store, including each memory's initial size (Wasmtime calls `memory_growing(0, initial, _)` at instantiation). Past 16 MiB it returns `Err` ("memory limit: linear memories exceed 16 MiB in total"), which traps the growing instruction or fails the instantiation; both end the invocation as `Trap`. It allows at most 4 memories, 16 instances and 20 000 table elements in total (initial size and growth, across every table of the store), and refuses more the same way (`Err`, so a trap). It sets no ceiling on the number of tables: §9.2 has none, only the element total.
  - `epoch::Ticker` is one thread per `Runtime`. Every 1 ms it computes `elapsed = Instant::now() - start` and calls `engine.increment_epoch()` until the epoch equals `elapsed.as_millis()`. A store's deadline is `set_epoch_deadline(ms_until(deadline))` with `epoch_deadline_trap()`.
  - An instantiation error caused by the limiter maps to `Trap(message)`; a trap caused by the epoch maps to `Timeout`; other traps map to `Trap(message)`.
- [ ] **Step 4:** PASS. **Step 5:** commit `05a: engine, limiter, epoch deadlines`.

## Task 4: Permitted imports (Appendix D.2)

**Files:** create `crates/bkbus-runtime/src/wasi/{mod.rs,random.rs,clocks.rs,io.rs,cli.rs,filesystem.rs}`, `src/imports.rs`, `tests/imports.rs`.

The worker implements every D.2 interface itself, through `wasmtime::component::bindgen!` over `wit/deps/wasi-0.2.6`. It does **not** use `wasmtime-wasi`'s implementations, which also bring sockets and real streams. Pollables are resources holding an optional monotonic deadline.

`wasi/random.rs` serves `wasi:random/random`, `insecure` and `insecure-seed` from `RuntimeConfig.entropy`: `EntropySource::Os` reads the OS secure source (`getentropy`); `EntropySource::Script` (feature `test-entropy`) pops bytes from the shared queue and **traps** with "test entropy exhausted" when it runs out. This is the only entropy path of the runtime; 05b's amendment 0001 checks run through it.

- [ ] **Step 1: tests**
  - `forbidden_import_named`: components importing `wasi:sockets/tcp@0.2.6`, `wasi:http/outgoing-handler@0.2.6` and `wasi:sockets/tcp@0.2.0` each fail `compile_component` with `LoadError::ForbiddenImport(name)`, where `name` is exactly the import's name.
  - `wasi_semver_compatible`: components importing `wasi:random/random@0.2.0` and `@0.2.6` both load.
  - `bus_package_semver`: a component importing `bearingkind:bus/compute@1.0.0` loads. One importing `@2.0.0` fails with `ForbiddenImport`.
  - `blocking_wait_traps_at_once`: `monotonic-clock.subscribe-duration(1s)` followed by `pollable.block()` → `Trap` within 5 ms of the call. `poll([p])` on a pollable that isn't ready traps likewise. `poll` on a ready pollable returns `[0]`.
  - `exit_traps`: `exit(ok)` → `Trap` (§D.2: success still traps).
  - `stdout_lines_become_logs`: writing `"a\nb\n"` to stdout and `"c"` to stderr gives host logs `[(Info,"a"),(Info,"b"),(Error,"c")]`, the unterminated line flushed at invocation end.
  - `log_limits`: a 2 000-byte line is cut to 1 024 bytes at a UTF-8 boundary. Lines after the 100th produce one final `(Warn, "log limit reached")` and nothing more (§9.3). The same limits apply to `compute.log`.
  - `no_files_no_env`: `get-directories()` returns `[]`, `get-environment()` returns `[]`, `get-arguments()` returns `[]`, `initial-cwd()` returns `none`, stdin `read` returns `closed`.
  - `random_from_entropy_source` (feature `test-entropy`): with `Script` bytes `[1,2,3,4,5]`, `get-random-bytes(4)` returns `[1,2,3,4]`, and `insecure.get-insecure-random-bytes(1)` returns `[5]`.
  - `entropy_exhausted_traps` (feature `test-entropy`): a 2-byte stream and `get-random-bytes(4)` → `Trap` containing "test entropy exhausted".
- [ ] **Step 2:** `cargo test -p bkbus-runtime --features test-entropy --test imports` → FAIL.
- [ ] **Step 3: implement** `imports::check(component: &Component, engine: &Engine) -> Result<(), LoadError>`. It walks `component.component_type().imports()` and allows `bearingkind:bus/{types,compute,act}@1.x` and the D.2 interface names at `@0.2.x` (any patch). Everything else is the first `ForbiddenImport` in import order. `wasi::add_to_linker(&mut Linker<Store>)` links the D.2 set once, at version 0.2.6. Wasmtime's linker matches semver-compatible `0.2.x` imports.
- [ ] **Step 4:** PASS. **Step 5:** commit `05a: Appendix D.2 imports`.

## Task 5: Components: load limits, handlers and fixture crates

**Files:** create `crates/bkbus-runtime/src/component.rs` and `tests/component_load.rs`; `xtask/src/fixtures.rs` (the `fixtures` subcommand); the fixture crates below. Each fixture crate has its own empty `[workspace]` table, so the root workspace doesn't include it, and uses `wit_bindgen::generate!({ world: …, path: "../../../../wit/bearingkind-bus" })`.

- `conformance/fixtures/automations/lupe-mail-rust/{Cargo.toml,src/lib.rs}`: the §17.1 Rust code, with `remaining_ms()` as its first statement, world `dispatch-listener`. Section 03 adds `automation.json` in the same directory.
- `conformance/fixtures/automations/noop-dispatch-rust/`: world `dispatch-listener`; the handler calls `remaining_ms()` and returns `Ok(())`. It is the "trivial handler" of the §9.2 measurement (06 Task 9).
- `conformance/fixtures/automations/probe-rust/`: world `listener` (all four handlers), a test component driven by its input. The dispatch, collect and pipe handlers read the payload, the action handler reads `data`; each is a JSON object `{"ops":[…]}` run in order. Ops: `{"remaining":true}` logs `remaining=<n>`; `{"act":"kv-set"}` calls `act.kv-set("probe","1")` and logs `act=ok` or `act=<error code>`; `{"kvGet":"k"}` calls `compute.kv-get`; `{"spinMs":n}` busy-loops on `monotonic-clock.now`; `{"touchMib":n}` allocates and writes n MiB; `{"counter":true}` increments a static and logs it; `{"fail":"m"}` returns `Err(m)`. The result: dispatch and action return `Ok`; collect answers `value("<last logged line>")`; pipe returns `abort(some("<last logged line>"))`. 06 uses the same component for its worker tests.

`cargo xtask fixtures` builds every crate under `conformance/fixtures/automations/*-rust/` for `wasm32-wasip2` in release mode and writes the component next to its sources as `<crate name with underscores, without -rust>.wasm` (`lupe-mail-rust/lupe_mail.wasm`, `noop-dispatch-rust/noop_dispatch.wasm`, `probe-rust/probe.wasm`), gitignored. Tests load the `.wasm` files from those paths and fail with "run `cargo xtask fixtures` first" when one is missing.

- [ ] **Step 1: tests**
  - `too_many_functions`: a generated core module with 10 001 functions wrapped as a component → `TooManyFunctions(10001)`. With 10 000 it loads.
  - `function_body_too_large`: one function whose body is 262 145 bytes → `FunctionTooLarge { index: 0, bytes: 262145 }`.
  - `no_handler`: a component exporting only `wasi:cli/run` → `NoHandler`.
  - `handlers_detected`: `lupe-mail-rust` → `HandlerSet { dispatch: true, collect: false, pipe: false, action: false }`. `probe-rust` → all four true. A WAT component that exports all four plus `wasi:cli/run` → all four true, and `run` is ignored.
  - `code_too_large`: covered by a unit test of `limits::check_code_size`, because a real 16 MiB fixture is impractical: `MAX_CODE_BYTES + 1` → `CodeTooLarge(MAX_CODE_BYTES + 1)`, `MAX_CODE_BYTES` → `Ok`.
  - `compiled_module_fields`: `compile_component(lupe)` gives `kind == Component`, `entry == None` and `engine_build == engine_build()`.
  - `load_rejects_other_engine_build`: the same `CompiledModule` with `engine_build` changed → `load` returns `LoadError::Engine("compiled for engine build …")` without calling `Component::deserialize`.
  - `no_file_deserialization`: reads every file under `crates/bkbus-runtime/src/` and asserts none contains `deserialize_file` or `std::fs` (compiled code reaches the runtime only as bytes from the bus channel, 06; there is no cache directory in the slice).
- [ ] **Step 2:** `cargo xtask fixtures && cargo test -p bkbus-runtime --test component_load` → FAIL.
- [ ] **Step 3: implement** `compile_component`: parse with `wasmparser` (Wasmtime's re-export). Count defined functions across every core module, check body sizes, then run `imports::check`, then `engine.precompile_component`, then `check_code_size(code.len())`, then detect handlers from `component_type().exports()` (`bearingkind:bus/{dispatch,collect,pipe,action}-handler@1.x`). `load`: check `engine_build`, then `unsafe { Component::deserialize(&engine, &m.code) }` (bytes only; the safety comment names the trust chain: produced by a compile worker of the same grantee and engine build, held in the pool's memory, 06), then build the `InstancePre` and handler indices.
- [ ] **Step 4:** PASS. **Step 5:** commit `05a: component load limits, handler detection, fixture components`.

## Task 6: Invoking components

**Files:** create `crates/bkbus-runtime/src/invoke.rs`, `src/host_glue.rs` (bus `compute`/`act` imports → `Host`), and `tests/invoke_component.rs` with a `RecordingHost` test helper. `RecordingHost` accepts every call (it answers `act` with `Ok`), so a refusal in a test can only come from the runtime.

- [ ] **Step 1: tests** (with `lupe-mail-rust` and `probe-rust`):
  - `lupe_wakes_agent`: the payload `{fromAddress:"lupe@example.com", domainAuth:"pass", threadId:"t1", …}` from source `com.bearingkind.gmailtray` → `Ok(None)`, and the host recorded exactly one `ActCall::Wake { participant: "dev.taskflow", entry: "agent.run", payload, idempotency_key: None }`. Its payload parses to `{"project":"inbox","prompt":"Read Gmail thread t1 and create a TaskTray task for it.","label":"Mail from Lupe"}`.
  - `other_sender_no_wake`: `fromAddress` `"x@example.com"` → `Ok(None)` with zero act calls.
  - `collect_act_refused_in_runtime`: `probe-rust`, `Handler::Collect` with ops `[{"act":"kv-set"}]` → the outcome is `Ok(Answer(Some("\"act=not-permitted\"")))` and `RecordingHost` saw no act call.
  - `pipe_act_refused_in_runtime`: the same through `Handler::Pipe` → `Ok(Step(Abort(Some("act=not-permitted"))))`, no act call.
  - `dispatch_act_reaches_host` and `action_act_reaches_host` (controls): the same ops through `Dispatch` and `Action` → `RecordingHost` saw one `KvSet`, and the log has `act=ok`.
  - `handler_error_is_error`: ops `[{"fail":"boom"}]` → `Error("boom")`.
  - `remaining_ms_from_options`: a 300 ms deadline, ops `[{"remaining":true}]` → the logged value is in [290, 300].
  - `invalid_json_payload_from_guest_refused`: a guest that wakes with payload `"{"` → the host is not called, and the guest receives `invalid-payload` (strict parse with `bkbus_json::parse` in `host_glue`).
  - `entry_marker` (feature `entry-marker`): `noop-dispatch-rust` → exactly one `(Debug, "bkbus-entry-marker <ns>")` log, with `<ns>` between `CLOCK_UPTIME_RAW` readings taken before and after `invoke`.
- [ ] **Step 2:** `cargo test -p bkbus-runtime --features entry-marker --test invoke_component` → FAIL.
- [ ] **Step 3: implement** `Runtime::invoke`: a fresh `Store` with `Limiter` and deadline, an instance, the call to the handler that matches `Handler`, then the mapping to `InvocationOutcome`. In `host_glue`, every `act` import first checks `handler.mode().may_act()` and returns `bus-error { code: "not-permitted" }` without calling `Host::act` when it is false. `remaining-ms`, `time-zone` and `utc-offset-minutes` are answered from `InvokeOptions`.
- [ ] **Step 4:** PASS. **Step 5:** commit `05a: component invocation, compute-only refusal`.

## Unit acceptance

```bash
cargo xtask fixtures
cargo test -p bkbus-types
cargo test -p bkbus-runtime --features test-entropy,entry-marker
cargo clippy -p bkbus-types -p bkbus-runtime --features test-entropy,entry-marker -- -D warnings
```

All pass. Nothing here needs the JavaScript runtime artifact; 05b adds it.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-05a.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/05a-component-runtime.md (read it and
00-architecture.md) against docs/spec.md §8.5, §9.2 (Engine, Instances, Loading code for components), §9.3 log
limits and Appendix D.1-D.2. Work read-only. Look for: limits enforced per memory instead of in total, or refused
without a trap; deadlines that drift or that a blocking WASI call can escape; imports accepted outside D.2 or
named wrongly; act reachable from collect or pipe; compiled code deserialized from anything but bus-produced bytes
of the same engine build; bkbus-types that postcard cannot round-trip. Report numbered findings with severity,
file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/05a-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the last commit: the commit range; that `bkbus-types` landed (03, 06 and 07a import it); the exact `LoadError` texts if they changed; the fixture components and their ops (`probe-rust` is the test component for 06); the features `test-entropy` and `entry-marker`; that `load` of JavaScript is a stub until 05b Task 4; that `bkbus_types::check_grantee_code_size` is the one grantee code-size check, which 05b's `compile_js` (on its encoded map, not `check_code_size`), 07a's `check_grantee_code` and 07b's `WorkerSpec` sum must call.
