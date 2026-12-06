# 05. Listener runtime and the JavaScript runtime component

**Goal:** the production version of the spike's runtime. `bkbus-runtime` compiles, loads and invokes listener components and JavaScript modules on Wasmtime/Pulley with the limits and imports of §9.2 and Appendix D. `bkbus-jsrt` is the built-in JavaScript runtime component and implements §9.3, Appendix D.3 and amendment 0001.

**Crates:** `wit/`, `crates/bkbus-runtime`, `crates/bkbus-jsrt` (a guest crate outside the workspace), `xtask` (the `jsrt` command), `conformance/fixtures/automations/` (JS and Rust test modules).

**Spec:** §8.5 (deadlines, time counted), §9.2 (Engine, Instances, Loading code, including amendment 0001), §9.3 (API, JS binding), Appendix D.1–D.3, §17.1 (`lupe-mail` in both languages). Evidence and pitfalls: `docs/spikes/worker-runtime.md` F2–F5, F8, F10–F12. Start from the spike's code in `spikes/worker-runtime/`, but do not copy its shortcuts.

**Prerequisites:** section 01 (`bkbus-json`, for strict parsing of values crossing the interface) and the `BusErrorWire`, `ActCall`, `ActReply` and `LogLevel` types from 06 Task 1. Do 06 Task 1 first if 06 hasn't started. Toolchain per 00.

## Decision: pre-initialization (amendment 0001)

QuickJS-NG seeds its hash parameters inside `JS_NewRuntime`, before it creates the built-in atoms. Hashes are cached in string headers and on shapes, and `prop_hash_seed` is copied into every shape, so re-seeding a restored runtime and resizing its tables does **not** re-key it. Two designs comply:

- **(A) No engine state in the image (default).** The image holds no QuickJS runtime or context, only static data plus the binding's prelude as **bytecode** compiled at build time. Each fresh instance creates the runtime and context, which draws fresh keys through QuickJS's default `js__random_bytes` → wasi-libc → `wasi:random/random`, then installs the binding from the prelude bytecode. No Wizer step, and nothing seeded is ever snapshotted. Cost: runtime and context creation in Pulley on every invocation.
- **(B) Placeholder snapshot plus full re-key (contingency).** A vendored QuickJS-NG patch adds `JS_RekeyRuntime(JSRuntime*, const uint8_t *fresh, size_t len)`. It recomputes every atom's hash and the cached hash in its string header, rebuilds the atom buckets, sets `prop_hash_seed` on every shape and rebuilds its property table, recomputes every shape hash with the new `shape_hash_mul` and rebuilds the shape buckets, and sets the context's `random_state`. The binding retains no keyed collections in the image (Map/Set/WeakMap, JSON-parse records); the patch asserts that, and initialization fails otherwise. Wizer then snapshots a runtime built with public placeholder seeds (all-zero bytes from a build-only entropy hook).

**Decision rule:** implement (A) in Task 6. In Task 9, measure handler-entry p95 in the **signed sandboxed** worker on the development machine at load average ≤ 10, with the spike's corrected marker and initialization included. If warm p95 ≤ 8 ms (a 2.5× margin against the 20 ms budget for slower hardware) and cold p95 ≤ 60 ms, keep (A) and mark Task 10 "not needed" in the handoff. Otherwise do Task 10 (B). Record the numbers in `docs/spikes/worker-runtime.md` under "M1 follow-up" either way.

Both designs need a small vendored patch to rquickjs-sys for test-only accessors. It lives in `crates/bkbus-jsrt/vendor/rquickjs-sys/` (a copy of the 0.15.0 crate, applied with `[patch.crates-io]` in the guest's own `Cargo.toml`), with the diff in `crates/bkbus-jsrt/vendor/quickjs-bkbus.patch` and a `README.md` naming the upstream version. Under the `selftest` feature (cfg `BKBUS_SELFTEST`) it adds:

```c
// returns hash_key (WYHASH_KEY_WORDS u64), shape_hash_mul[2], prop_hash_seed, ctx->random_state, little-endian
size_t JS_SelftestSeeds(JSContext *ctx, uint8_t *out, size_t cap);
int JS_SelftestCheckHashInvariants(JSRuntime *rt);  // 0 if every atom/shape hash and bucket matches the current keys
```

## Decision: the extra globals (F4)

All of them are implemented inside `bkbus-jsrt` and installed by the prelude:

- `crypto.getRandomValues(typedArray)` and `crypto.randomUUID()`: Rust functions that call `wasi:random/random.get-random-bytes` **at call time**. `getRandomValues` accepts integer typed arrays up to 65 536 bytes, otherwise it throws `TypeError`. `randomUUID` is version 4 per RFC 9562.
- `TextEncoder` and `TextDecoder`: UTF-8 only, in Rust. `TextDecoder` accepts `fatal`; any label other than `utf-8`/`utf8` throws `RangeError`.
- `URL` and `URLSearchParams`: a JS class in the prelude backed by Rust functions over the `url` crate (WHATWG URL Standard). Only getters, setters, `toString`/`toJSON` and `searchParams` are in scope.
- `structuredClone`: in the prelude, in JS. It handles primitives, plain objects, arrays, `Date`, `RegExp`, `Map`, `Set`, `ArrayBuffer` and typed arrays, and cycles (through a `Map` created per call). It throws `TypeError` (with `name` `"DataCloneError"`) for functions, symbols and other host objects.

## Interfaces

- Consumes: `bkbus_json::{parse, check_value}` (01); `bkbus_worker_proto::{BusErrorWire, ActCall, ActReply, LogLevel}` (06 Task 1).
- Produces: exactly the `bkbus-runtime` API in `00-architecture.md`, plus these additions:

```rust
pub enum LoadError { InvalidComponent(String), ForbiddenImport(String), NoHandler, TooManyFunctions(u32),
    FunctionTooLarge { index: u32, bytes: u32 }, CodeTooLarge(u64), JsSyntax(String), JsImport(String),
    FuelExhausted, Engine(String) }                       // Display gives the reason shown in register errors (§9.2)
pub const JS_COMPILE_FUEL: u64;                            // pinned in Task 8, mirrored in conformance/runtime-limits.json
pub enum Handler { Dispatch(DeliveredEnvelope), Action(NotificationAction), Collect(DeliveredEnvelope), Pipe(DeliveredEnvelope) }
pub enum HandlerResult { None, Answer(Option<String> /* None = abstain */), Step(StepOutput) }  // collect and pipe for M4/M5
pub enum StepOutput { Patch { set: String, remove: Vec<String> }, Unchanged, Abort(Option<String>) }
pub enum InvocationOutcome { Ok(HandlerResult), Error(String), Trap(String), Timeout }   // replaces the 00 variant `Ok` with `Ok(HandlerResult)`
pub struct InvokeOptions { pub deadline: Instant, pub act_allowed: bool, pub time_zone: String, pub utc_offset_minutes: i32 }
impl Runtime { pub fn invoke(&self, m: &LoadedModule, h: Handler, o: &InvokeOptions, host: &mut dyn Host) -> InvocationOutcome; }  // replaces the 00 signature
pub enum EntropySource { Os, #[cfg(feature = "test-entropy")] Script(Arc<Mutex<VecDeque<u8>>>) /* traps when empty */ }
pub struct RuntimeConfig { pub max_memory_bytes: u64, pub max_stack_bytes: usize, pub js_compile_fuel: u64, pub entropy: EntropySource }
pub fn engine_build() -> String;                           // "<wasmtime version>/<config digest>/<jsrt artifact sha256 prefix>"; cache key part (§9.2)
```

`Host` stays as in 00. `remaining_ms`, `time_zone` and `utc_offset_minutes` are answered from `InvokeOptions` inside the runtime, so the worker's `Host` implementation receives only KV, log and act calls. Those three methods stay on the trait for dry runs.

## Task 1: WIT packages

**Files:** create `wit/bearingkind-bus/bus.wit` (Appendix D.1 verbatim), `wit/internal/js-load.wit`, `wit/deps/wasi-0.2.6/` (copied from the `wasmtime-wasi` 51.0.1 crate's `wit/deps`), `crates/bkbus-runtime/tests/wit.rs`.

`wit/internal/js-load.wit`:

```wit
package bearingkind:bus-internal@0.1.0;
interface js-load {
    record compiled { modules: list<tuple<string, list<u8>>>, handlers: list<string> }
    /// Compile worker: evaluate `entry` once with every bus host call refused, loading imports from `files`;
    /// return the bytecode of every module loaded and the handler names its default export provides.
    compile: func(files: list<tuple<string, list<u8>>>, entry: string) -> result<compiled, string>;
    /// Run worker: initialize (amendment 0001), load the bytecode map, evaluate `entry`.
    load: func(modules: list<tuple<string, list<u8>>>, entry: string) -> result<_, string>;
}
world js-runtime {
    include bearingkind:bus/listener-base@1.0.0;
    export js-load;
    export bearingkind:bus/dispatch-handler@1.0.0;
    export bearingkind:bus/collect-handler@1.0.0;
    export bearingkind:bus/pipe-handler@1.0.0;
    export bearingkind:bus/action-handler@1.0.0;
}
```

- [ ] **Step 1: test** `wit_packages_parse`: parses `wit/bearingkind-bus` and `wit/internal` with `wit_parser::Resolve::push_dir` and asserts that the package names are `bearingkind:bus@1.0.0` and `bearingkind:bus-internal@0.1.0`, and that world `listener` exports exactly the four handler interfaces. Add a second test, `wit_matches_spec`, which extracts the ```` ```wit ```` block from `docs/spec.md` and asserts it is byte-identical to `bus.wit`.
- [ ] **Step 2:** `cargo test -p bkbus-runtime --test wit` → FAIL (files missing).
- [ ] **Step 3:** add the files.
- [ ] **Step 4:** PASS. **Step 5:** commit `05: WIT packages`.

## Task 2: Engine, limits and deadlines

**Files:** create `crates/bkbus-runtime/src/{lib.rs,engine.rs,limits.rs,epoch.rs}`, `tests/limits.rs`, and component text fixtures under `tests/wat/`.

- [ ] **Step 1: tests** (component fixtures are WAT text, loaded with `Component::new` through the `wat` feature):
  - `memory_total_capped_across_memories`: a component with 2 memories, each growing by 10 MiB → the second `memory.grow` returns -1 (trap on grow failure is off) and the guest reports it. Assert that the outcome is `Ok` and that the reported second grow is `-1`.
  - `fifth_memory_refused`: 5 memories → `load` or instantiate fails with `LoadError::Engine` naming the memory limit.
  - `table_elements_capped`: growing a table to 20 001 elements fails.
  - `stack_limit_traps`: unbounded recursion → `InvocationOutcome::Trap(msg)` with `msg` containing "stack".
  - `deadline_traps_busy_loop`: `loop br 0` with a 50 ms deadline → `Timeout`, wall time in [50, 70) ms.
  - `epoch_catches_up_after_stall` (unit test on `epoch::Ticker`): `ticker.advance_to(Duration::from_millis(10))` from 0 sets the epoch to 10, and `advance_to(10ms)` again leaves it unchanged.
  - `fresh_instance_per_invocation`: a component that increments a global and returns it reports 1 on each of 3 invocations.
- [ ] **Step 2:** run → FAIL.
- [ ] **Step 3: implement**
  - `Runtime::new(cfg)` creates two engines from one base `Config`: `target("pulley64")`, `epoch_interruption(true)`, `max_wasm_stack(cfg.max_stack_bytes)` (512 KiB) and `memory_init_cow(false)`. The **run engine** has `consume_fuel(false)`; the **compile engine** has `consume_fuel(true)` and is used only by `compile_js`.
  - `limits::Limiter` implements `wasmtime::ResourceLimiter`. It keeps a running total of linear-memory bytes across all memories of the store and refuses growth past 16 MiB (`memory_growing` returns `Ok(false)`). It allows at most 4 memories, 16 instances and 20 000 table elements in total, and at most 4 tables.
  - `epoch::Ticker` is one thread per `Runtime`. Every 1 ms it computes `elapsed = Instant::now() - start` and calls `engine.increment_epoch()` until the epoch equals `elapsed.as_millis()`. A store's deadline is `set_epoch_deadline(ms_until(deadline))` with `epoch_deadline_trap()`.
- [ ] **Step 4:** PASS. **Step 5:** commit `05: engine, limiter, epoch deadlines`.

## Task 3: Permitted imports (Appendix D.2)

**Files:** create `crates/bkbus-runtime/src/wasi/{mod.rs,random.rs,clocks.rs,io.rs,cli.rs,filesystem.rs}`, `src/imports.rs`, `tests/imports.rs`.

The worker implements every D.2 interface itself, through `wasmtime::component::bindgen!` over `wit/deps/wasi-0.2.6`. It does **not** use `wasmtime-wasi`'s implementations, which also bring sockets and real streams. Pollables are resources holding an optional monotonic deadline.

- [ ] **Step 1: tests**
  - `forbidden_import_named`: components importing `wasi:sockets/tcp@0.2.6`, `wasi:http/outgoing-handler@0.2.6` and `wasi:sockets/tcp@0.2.0` each fail `compile_component` with `LoadError::ForbiddenImport(name)`, where `name` is exactly the import's name.
  - `wasi_semver_compatible`: components importing `wasi:random/random@0.2.0` and `@0.2.6` both load.
  - `bus_package_semver`: a component importing `bearingkind:bus/compute@1.0.0` loads. One importing `@2.0.0` fails with `ForbiddenImport`.
  - `blocking_wait_traps_at_once`: `monotonic-clock.subscribe-duration(1s)` followed by `pollable.block()` → `Trap` within 5 ms of the call. `poll([p])` on a pollable that isn't ready traps likewise. `poll` on a ready pollable returns `[0]`.
  - `exit_traps`: `exit(ok)` → `Trap` (§D.2: success still traps).
  - `stdout_lines_become_logs`: writing `"a\nb\n"` to stdout and `"c"` to stderr gives host logs `[(Info,"a"),(Info,"b"),(Error,"c")]`, the unterminated line flushed at invocation end.
  - `log_limits`: a 2 000-byte line is cut to 1 024 bytes at a UTF-8 boundary. Lines after the 100th produce one final `(Warn, "log limit reached")` and nothing more (§9.3).
  - `no_files_no_env`: `get-directories()` returns `[]`, `get-environment()` returns `[]`, `get-arguments()` returns `[]`, `initial-cwd()` returns `none`, stdin `read` returns `closed`.
- [ ] **Step 2:** FAIL.
- [ ] **Step 3: implement** `imports::check(component: &Component, engine: &Engine) -> Result<(), LoadError>`. It walks `component.component_type().imports()` and allows `bearingkind:bus/{types,compute,act}@1.x` and the D.2 interface names at `@0.2.x` (any patch). Everything else is the first `ForbiddenImport` in import order. `wasi::add_to_linker(&mut Linker<Store>)` links the D.2 set once, at version 0.2.6. Wasmtime's linker matches semver-compatible `0.2.x` imports.
- [ ] **Step 4:** PASS. **Step 5:** commit `05: Appendix D.2 imports`.

## Task 4: Components: load limits and handlers

**Files:** create `crates/bkbus-runtime/src/component.rs` and `tests/component_load.rs`. Add the fixture crates `conformance/fixtures/automations/lupe-mail-rust/{Cargo.toml,src/lib.rs}` (the §17.1 Rust code, with `remaining_ms()` as its first statement; `wit_bindgen::generate!({ world: "dispatch-listener", path: "../../../../wit/bearingkind-bus" })`; its own empty `[workspace]` table so the root workspace doesn't include it) and `.../noop-dispatch-rust/`, and the `xtask fixtures` command, which builds each for `wasm32-wasip2` in release mode and writes the component next to its sources as `<crate name with underscores, without -rust>.wasm` (`lupe-mail-rust/lupe_mail.wasm`, `noop-dispatch-rust/noop_dispatch.wasm`), gitignored. Section 03 adds `lupe-mail-rust/automation.json`; tests here load the `.wasm` files from those paths.

- [ ] **Step 1: tests**
  - `too_many_functions`: a generated core module with 10 001 functions wrapped as a component → `TooManyFunctions(10001)`. With 10 000 it loads.
  - `function_body_too_large`: one function whose body is 262 145 bytes → `FunctionTooLarge { index: 0, bytes: 262145 }`.
  - `no_handler`: a component exporting only `wasi:cli/run` → `NoHandler`.
  - `handlers_detected`: `lupe-mail-rust` → `HandlerSet { dispatch: true, collect: false, pipe: false, action: false }`. A component that exports all four plus `wasi:cli/run` → all four true, and `run` is ignored.
  - `code_too_large`: covered by a unit test of `check_code_size(len)` with 16 MiB + 1 → `CodeTooLarge`, because a real 16 MiB fixture is impractical.
- [ ] **Step 2:** FAIL.
- [ ] **Step 3: implement** `compile_component`: parse with `wasmparser` (Wasmtime's re-export). Count defined functions across every core module, check body sizes, then run `imports::check`, then `engine.precompile_component`, then check the size, then detect handlers from `component_type().exports()` (`bearingkind:bus/{dispatch,collect,pipe,action}-handler@1.x`).
- [ ] **Step 4:** PASS. **Step 5:** commit `05: component load limits and handler detection`.

## Task 5: Invoking components

**Files:** create `crates/bkbus-runtime/src/invoke.rs`, `src/host_glue.rs` (bus `compute`/`act` imports → `Host`), and `tests/invoke_component.rs` with a `RecordingHost` test helper.

- [ ] **Step 1: tests** (with `lupe-mail-rust`):
  - `lupe_wakes_agent`: the payload `{fromAddress:"lupe@example.com", domainAuth:"pass", threadId:"t1", …}` from source `com.bearingkind.gmailtray` → `Ok(None)`, and the host recorded exactly one `ActCall::Wake { participant: "dev.taskflow", entry: "agent.run", payload, idempotency_key: None }`. Its payload parses to `{"project":"inbox","prompt":"Read Gmail thread t1 and create a TaskTray task for it.","label":"Mail from Lupe"}`.
  - `other_sender_no_wake`: `fromAddress` `"x@example.com"` → `Ok(None)` with zero act calls.
  - `compute_only_refuses_act`: `act_allowed: false` → the wake returns `not-permitted` without reaching `Host::act`, and the outcome is `Error("not-permitted")`. The Rust code maps the error code to its `Err`.
  - `handler_error_is_error`: a fixture returning `Err("boom")` → `Error("boom")`.
  - `remaining_ms_from_options`: a 300 ms deadline → the handler's first `remaining-ms` is in [290, 300].
  - `invalid_json_payload_from_guest_refused`: a guest that wakes with payload `"{"` → the host is not called, and the guest receives `invalid-payload` (strict parse with `bkbus_json::parse` in `host_glue`).
- [ ] **Step 2:** FAIL. **Step 3: implement** `Runtime::load` (an `InstancePre` plus handler indices) and `Runtime::invoke`: a fresh `Store` with `Limiter` and deadline, an instance, the call to the handler that matches `Handler`, then the mapping to `InvocationOutcome`. A trap caused by the epoch maps to `Timeout`; other traps map to `Trap(message)`. **Step 4:** PASS. **Step 5:** commit `05: component invocation`.

## Task 6: `bkbus-jsrt` (design A): initialization, binding and invocation semantics

**Files:** create `crates/bkbus-jsrt/{Cargo.toml,src/lib.rs,src/binding.rs,src/globals.rs,src/serialize.rs,src/loader.rs,prelude/prelude.js,build.rs,vendor/…}`. The crate targets `wasm32-wasip1` and is componentized with Wasmtime 51's `wasi_snapshot_preview1.reactor.wasm` adapter (decided for F5: the p1 adapter imports only the WASI interfaces the core module uses, so no `wasi:sockets`). Tests in this task run through `bkbus-runtime` with a jsrt artifact built by Task 7's xtask. Write Task 7's build step first in this task if that's easier, and commit it here.

Behaviour (§9.3, D.3), each pinned by a test in `crates/bkbus-runtime/tests/js_binding.rs` with modules in `tests/js/`:

- **Initialization:** `load` and `compile` first create the runtime (memory limit 12 MiB inside the 16 MiB instance limit) and the context, which draws fresh keys from `wasi:random` through QuickJS's default path. Then they install the binding from the prelude bytecode embedded at build time. Only after that do they decode or evaluate module bytecode. The prelude is compiled at build time inside a jsrt build instance (`xtask`), so the image holds bytecode, not a runtime.
- **Private references:** the prelude is a function that receives the host functions and returns `{ makeCtx, unchanged, remove, abort }`. The binding keeps these and the default export as `rquickjs::Persistent` values in Rust, never as globals. Test `binding_not_reachable_from_module`: a module that reads `globalThis.__host`, `globalThis.__makeCtx` and `globalThis.__default` sees `undefined` for all three.
- **ctx by mode:** `dispatch` and `notificationAction` get `ActContext`. `collect` gets `ComputeContext`. `pipe` gets `PipeContext`. Test `ctx_shape_by_mode`: `typeof ctx.wake` is `"function"` in dispatch and `"undefined"` in collect and pipe; `ctx.UNCHANGED` exists only in pipe.
- **Strict serializer** (`serialize.rs`): in Rust, walking JS values. `undefined` properties are omitted. Functions, symbols, BigInt, non-finite numbers and cycles make the value invalid (`TypeError` thrown to the caller for `ctx` calls; `skipped-invalid` or failure for results). `toJSON` is honoured. Test `strict_serializer`: `ctx.kv.set("k", {f(){}})` throws `TypeError`, while `{a: undefined, b: 1}` is stored as `{"b":1}`.
- **Synchronous host calls:** `ctx` methods call the host at once and return settled promises. Test `unawaited_call_issued_once`: an un-awaited `ctx.publish(...)` followed by `return` → exactly one publish recorded.
- **Rejection tracking and end of invocation:** use `set_host_promise_rejection_tracker`. Jobs run one at a time. After each job, if the handler's promise has settled, the invocation **ends**: remaining jobs are discarded with the instance. It fails if the promise rejected, or if a rejection was recorded as unhandled and not handled before settlement. If the queue empties while the promise is pending, it fails with `"handler promise can no longer settle"`. Tests:
  - `unawaited_refusal_fails`: `ctx.wake(...)` not awaited, refused by the host with `not-granted`, handler returns → `Error` containing `not-granted`.
  - `caught_rejection_ok`: `ctx.wake(...).catch(() => {})` → `Ok`.
  - `stranded_promise_fails`: `return new Promise(() => {})` → `Error("handler promise can no longer settle")`.
  - `detached_job_after_settle_not_run`: `Promise.resolve().then(() => ctx.publish(...))` scheduled after the handler's promise resolves → zero publishes.
  - `sync_handler_ok`: a non-async handler returning `undefined` → `Ok`.
- **Results:** collect returns `undefined` → `Answer(None)`, anything else → serialized `Answer(Some)`. Pipe returns `ctx.UNCHANGED`, `ctx.abort(r)` or an object, whose properties equal to `ctx.REMOVE` go into `remove`. `REMOVE` below the top level, or set and removed at once, makes the result invalid → `Error("skipped-invalid: …")`. Tests: `collect_abstain`, `pipe_patch_remove`, `pipe_remove_nested_invalid`, `pipe_abort_reason`.
- **BusError:** a refused call throws a `BusError` with `.code` (test `bus_error_code`).
- **`ctx.kv.compareAndSet(key, expected, next)`:** `expected` is `{found:false}` or `{found:true, value}` → `ActCall::KvCompareAndSet`. Test `kv_cas_maps_lookup`.
- **Globals:** tests `crypto_random_values_live` (two calls return different bytes; a 65 537-byte array throws), `random_uuid_v4` (matches `/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/`), `text_codec_roundtrip` ("héllo" → bytes `[104,195,169,108,108,111]` → "héllo"; `fatal` decoder throws on `[0xff]`), `url_parse` (`new URL("../b?x=1#h","https://e.com/a/c").href === "https://e.com/b?x=1#h"` and `searchParams.get("x") === "1"`), `structured_clone` (Map with a cycle is cloned and is not identical; a function throws with `name === "DataCloneError"`), `no_timers` (`typeof setTimeout === "undefined"`, `typeof fetch === "undefined"`).
- **Module loader** (`loader.rs`): relative specifiers only, resolved against the importing module's path inside the map. `..` beyond the root, absolute paths, bare specifiers and anything missing throw at load. Test `import_outside_bundle_rejected`.
- [ ] **Steps:** write the tests above (FAIL), implement, PASS, commit `05: bkbus-jsrt binding (design A)`.

## Task 7: `cargo xtask jsrt`, the embedded artifact and the import list (F5)

**Files:** create `xtask/src/jsrt.rs`, `crates/bkbus-runtime/build.rs` and `crates/bkbus-runtime/tests/jsrt_artifact.rs`, plus `conformance/fixtures/jsrt-imports.txt`.

`cargo xtask jsrt [--selftest]`:
1. Build `bkbus-jsrt` for `wasm32-wasip1` in release mode, with `WASI_SDK` from env or `.tools/`.
2. Componentize with `wit-component` and the reactor adapter (pinned file `xtask/adapters/wasi_snapshot_preview1.reactor.wasm` from the Wasmtime 51.0.1 release, with its SHA-256 checked).
3. Compile the prelude to bytecode in a jsrt build instance running with **traps** for `wasi:random`, the clocks and the environment. This proves the build reads none of them (amendment 0001, last sentence). Then rebuild with the bytecode embedded (`include_bytes!` from `OUT_DIR`).
4. Precompile the result twice, for the run engine and the fuel-enabled compile engine. Write `target/jsrt/{jsrt.wasm, jsrt-run.cwasm, jsrt-compile.cwasm, jsrt.sha256}`.

`bkbus-runtime/build.rs` embeds `target/jsrt/*` with `include_bytes!`. If they are missing, it fails with "run `cargo xtask jsrt` first". `--selftest` builds a separate artifact with the `selftest` feature into `target/jsrt-selftest/`, which tests use through the `test-jsrt-selftest` feature of `bkbus-runtime`.

- [ ] **Step 1: tests**
  - `jsrt_import_list_exact`: the sorted imports of `target/jsrt/jsrt.wasm` equal the lines of `conformance/fixtures/jsrt-imports.txt`, which the first run writes and a human reviews in the commit. The list contains nothing outside the D.2 set and no `wasi:sockets` or `wasi:http`.
  - `jsrt_exports_all_handlers`: the four handler interfaces and `bearingkind:bus-internal/js-load@0.1.0` are exported.
  - `build_reads_no_entropy`: covered by step 3 of the xtask. The xtask exits non-zero if the build instance hit a trap import, and CI runs it.
- [ ] **Steps:** FAIL → implement → PASS → commit `05: xtask jsrt and embedded runtime`.

## Task 8: JavaScript compile path and fuel budget

**Files:** create `crates/bkbus-runtime/src/js.rs` and `tests/js_compile.rs`, plus `conformance/runtime-limits.json`.

`compile_js(files, entry)` instantiates the compile-engine jsrt with fuel `cfg.js_compile_fuel` and bus host calls refused (`not-permitted`; WASI clocks and randomness available), then calls `js-load.compile`. Its `loader.rs` records the bytecode of every module the evaluation loads, and the handler names are taken from the default export's own enumerable function-valued properties `dispatch`, `collect`, `pipe` and `notificationAction`. `CompiledModule.code` is the postcard encoding of `BTreeMap<String, Vec<u8>>`. `load` for JavaScript keeps that map, and `invoke` instantiates the run-engine jsrt, calls `js-load.load(map, entry)`, then the handler.

- [ ] **Step 1: tests**
  - `compile_records_graph`: `index.js` imports `./lib/a.js` → the map's keys are `["index.js","lib/a.js"]`, and handlers are `{dispatch}`.
  - `imported_file_change_changes_code`: changing only `lib/a.js` changes `map["lib/a.js"]`, and the invocation's result reflects the new code. This is the §9.2 conformance case at the runtime level; the cache key part is in 06.
  - `top_level_loop_exhausts_fuel`: `while(true){}` at top level → `FuelExhausted`.
  - `top_level_host_call_refused`: a module calling `crypto.randomUUID()` at top level compiles (randomness is allowed). A module whose top level calls a function obtained from a handler's ctx can't exist; skip that.
  - `syntax_error_reported`: → `JsSyntax(msg)` with the line number in `msg`.
  - `largest_module_compiles`: a generated 4 MiB module (§9.5 expanded limit; repeated small functions) compiles within `JS_COMPILE_FUEL`.
- [ ] **Step 2:** FAIL. **Step 3: implement.** Pin `JS_COMPILE_FUEL` as twice the fuel the largest-module test consumed, rounded up to a multiple of 10⁸. Record it in `conformance/runtime-limits.json` as `{"jsCompileFuel": N}`, and assert the constant equals the file's value. **Step 4:** PASS. **Step 5:** commit `05: JS compile path and fuel budget`.

## Task 9: Amendment 0001 conformance and the latency gate

**Files:** create `crates/bkbus-runtime/tests/amendment_0001.rs` (feature `test-entropy` + `test-jsrt-selftest`) and `crates/bkbus-runtime/examples/latency.rs`.

- [ ] **Step 1: tests** (two fresh instances of the same image in one `Runtime`, each with its own `EntropySource::Script` stream, A = bytes `0x01…`, B = bytes `0xA5…`, 4 096 bytes each):
  - `seeds_follow_stream`: through the selftest export (a `selftest-seeds` function in the selftest world, calling `JS_SelftestSeeds`), each instance's `hash_key`, `shape_hash_mul`, `prop_hash_seed` and `random_state` equal the values derived from the first bytes of its own stream, using QuickJS-NG's formulas (`shape_hash_mul[i] = (r[i] ^ C_i) | 1`, `prop_hash_seed = r[2] & 0x7FFFFFFF`, `hash_key = r[3..]`; `random_state` from the next 8 bytes, zero → 1). A ≠ B.
  - `math_random_follows_stream`: the first `Math.random()` equals the xorshift64* value computed in the test from the stream's `random_state`.
  - `crypto_follows_stream`: after initialization has consumed its bytes, `crypto.getRandomValues(new Uint8Array(16))` returns the next 16 stream bytes, and `crypto.randomUUID()` is built from the following 16 with the version and variant bits set.
  - `hash_invariants_hold`: `JS_SelftestCheckHashInvariants` returns 0 in both instances after the module is evaluated.
  - `entropy_failure_blocks_evaluation`: a stream of 3 bytes → the instance traps during initialization, and the module's top-level marker (a selftest global `__mark()`, which writes `mark` to stdout and thus to the log) was never logged.
- [ ] **Step 2:** FAIL. **Step 3: implement** the selftest world (`bkbus-jsrt` feature `selftest`) and `EntropySource::Script` in `bkbus-runtime`'s `wasi::random`. **Step 4:** PASS.
- [ ] **Step 5: latency gate.** `cargo run -p bkbus-runtime --example latency --release`, run inside the signed sandboxed worker through 06's test harness once 06 Task 3 exists; otherwise unsandboxed now and sandboxed again in 06. It measures handler entry (first `remaining-ms`, timed from before `Store` creation) for `lupe-mail` JS and Rust: warm, n = 1 000, and cold, n = 50. Apply the decision rule above, and record the numbers and the load average.
- [ ] **Step 6:** commit `05: amendment 0001 conformance, latency gate`.

## Task 10 (contingent, design B): placeholder snapshot plus re-key

Do this only if Task 9's gate fails. **Files:** add `JS_RekeyRuntime` to `crates/bkbus-jsrt/vendor/quickjs-bkbus.patch`, plus a build-only entropy hook returning zeros under cfg `BKBUS_SNAPSHOT`. Add the `wizer-initialize` export to a `js-runtime-snapshot` world, and Wizer to the xtask (`keep_init_func(true)`, spike F10) with every WASI import of the build instance trapping except the zero-entropy hook.

- [ ] Tests: all of Task 9's tests pass against the snapshot image. In addition, `prebuilt_atoms_lookup_after_rekey` runs `Object.getOwnPropertyNames` on every global built-in, reads each property, and asserts none is `undefined` where the unpatched engine has a value. `retained_keyed_collection_rejected`: a selftest build whose prelude keeps a `Map` in the image fails initialization with "keyed collection in image". `collision_set_disperses`: 64 strings chosen (by brute force in the test, using `JS_SelftestAtomBucket`) to share an atom bucket under the placeholder keys no longer all share a bucket after re-keying with stream A.
- [ ] Re-run the latency gate, record it, commit `05: design B snapshot and re-key`.

## Section acceptance

- `cargo xtask jsrt && cargo xtask fixtures && cargo test -p bkbus-runtime --all-features` passes.
- `jsrt-imports.txt` is reviewed and contains no `wasi:sockets` or `wasi:http`.
- The latency gate numbers and the A/B decision are recorded.

## Sol review

```bash
ART=$(mktemp -d); git diff <section-start>..HEAD > $ART/diff
# prompt: "Review section 05 of docs/plans/m1-core-slice (read 05-runtime.md and 00-architecture.md) against
# docs/spec.md §9.2, §9.3, Appendix D and amendment 0001; the diff is $ART/diff. Focus: limits, deadlines,
# imports, amendment 0001 (image contents, keys, conformance), JS binding semantics. Numbered findings with severity."
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o $ART/report.md - < $ART/prompt.md
```

Verify each finding, then fix it or decline it with a reason in `docs/plans/m1-core-slice/reviews/05-sol.md`.

## Handoff

Update `handoff.md`: the commit range; the A/B decision with its numbers; the exact `jsrt-imports.txt`; `JS_COMPILE_FUEL`; and any interface added to `bkbus-runtime` that section 06 must call.
