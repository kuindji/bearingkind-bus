# 05b. The JavaScript runtime component

**Goal:** `bkbus-jsrt`, the built-in JavaScript runtime component, implements §9.3, Appendix D.3 and amendment 0001 (design A), and `bkbus-runtime` compiles, loads and invokes JavaScript modules through it. Design B (placeholder snapshot plus re-key) is a separately gated task that runs only if 06's signed-worker measurement fails the gate.

**Crates:** `wit/internal/js-load.wit`, `crates/bkbus-jsrt` (a guest crate outside the workspace), `crates/bkbus-runtime` (build script, `jsrt.rs`, `js.rs`), `xtask` (the `jsrt` command), `conformance/fixtures/jsrt-imports.txt`, `conformance/runtime-limits.json`.

**Spec:** §8.5 (time counted), §9.2 (Loading code: JavaScript modules, the pre-initialization bullet with amendment 0001), §9.3 (API, JS binding), Appendix D.2, D.3, §17.1. Amendment `docs/amendments/0001-snapshot-secrets.md`. Evidence and pitfalls: `docs/spikes/worker-runtime.md` F1–F5, F10, F11. The spike shows feasibility only; its timings decide nothing here.

**Prerequisites:** 05a merged (types, `wit/bearingkind-bus`, engine configs, limiter, D.2 imports with `EntropySource`, component invocation). Toolchain per 00, wasi-sdk 34 at `WASI_SDK` (the xtask fetches it into `.tools/` if unset). Note the unit's base commit with `git rev-parse HEAD`.

## Global constraints (from the spec, verbatim values)

- "JavaScript modules are compiled to QuickJS bytecode inside an instance of the JavaScript runtime, under a fixed Wasmtime fuel budget … A module and the modules it imports are compiled together; the result is a map from module path to bytecode … The compile worker **then evaluates the module once in a fresh instance, under the same fuel budget**, with every bus host call (`compute`, `act`) refused but the WASI clocks and randomness available, and records which handlers its default export provides."
- "If at run time the export lacks the handler for an invocation's mode, that invocation fails."
- Amendment 0001: the image holds no entropy-derived or secret engine state; "Each fresh instance MUST initialize its random state and hash keys before it compiles source or decodes or evaluates module bytecode"; the secure bytes come from `wasi:random/random`; "If entropy is unavailable, initialization fails"; initialization counts against the compile fuel or the invocation's deadline; "Snapshot generation must also succeed with access to the build machine's environment, clocks and real entropy disabled."
- Conformance (amendment 0001): "two fresh instances of the same image in one worker, with distinct known byte streams from a test-only host provider", running "the release initialization path"; effective seeds and keys, hash and bucket invariants of every retained keyed structure, lookups of entries created before the snapshot, `Math.random()` and both `crypto` functions against the streams, and an entropy failure that prevents module evaluation.
- The runtime component "imports exactly the set above" (D.2) and exports all four handler interfaces plus the bus-internal load interface (D.3).

## Review focus

1. **Initialization before anything else**, through the same code in every artifact. Tests: `entropy_failure_blocks_evaluation`, `selftest_matches_release`, `init_has_no_selftest_code`.
2. **Two phases, two instances, one budget.** Compilation never evaluates module code; evaluation happens in a fresh instance with what is left of the same fuel budget. Tests: `compile_uses_two_instances`, `compile_phase_does_not_evaluate`, `phases_share_one_budget`.
3. **The prelude build is hermetic.** Tests: `prelude_build_hermetic`, `prelude_build_trap_wiring` (xtask).
4. **The import list of our own artifact** (F5). Test: `jsrt_import_list_exact`.
5. **Invocation end and rejection tracking** (F11). Tests: `unawaited_refusal_fails`, `detached_job_after_settle_not_run`, `stranded_promise_fails`.

## Decision: pre-initialization (amendment 0001)

QuickJS-NG seeds its hash parameters inside `JS_NewRuntime`, before it creates the built-in atoms. Hashes are cached in string headers and on shapes, and `prop_hash_seed` is copied into every shape, so re-seeding a restored runtime and resizing its tables does **not** re-key it. Two designs comply:

- **(A) No engine state in the image (default).** The image holds no QuickJS runtime or context, only static data plus the binding's prelude as **bytecode** compiled at build time (Task 1). Each fresh instance creates the runtime and context, which draws fresh keys through QuickJS's default `js__random_bytes` → wasi-libc → `wasi:random/random`, then installs the binding from the prelude bytecode. No Wizer step, and nothing seeded is ever snapshotted. Cost: runtime and context creation in Pulley on every invocation.
- **(B) Placeholder snapshot plus full re-key (contingency, Task 6).** A vendored QuickJS-NG patch adds `JS_RekeyRuntime(JSRuntime*, const uint8_t *fresh, size_t len)`. It recomputes every atom's hash and the cached hash in its string header, rebuilds the atom buckets, sets `prop_hash_seed` on every shape and rebuilds its property table, recomputes every shape hash with the new `shape_hash_mul` and rebuilds the shape buckets, and sets the context's `random_state`. Wizer then snapshots a runtime built with public placeholder seeds.

**Decision rule.** This unit implements (A). The A/B decision is made by **06 Task 9**, from handler-entry p95 measured through the pool in the **signed sandboxed** worker at load average ≤ 10, with initialization included: warm p95 ≤ 8 ms (a 2.5× margin against the 20 ms budget for slower hardware) and cold p95 ≤ 60 ms keep (A). Otherwise Task 6 (B) runs as its own session after 06, and 06 Task 9 is re-run. Spike timings and unsandboxed numbers never decide it.

Both designs need a small vendored patch to rquickjs-sys. It lives in `crates/bkbus-jsrt/vendor/rquickjs-sys/` (a copy of the 0.15.0 crate, applied with `[patch.crates-io]` in the guest's own `Cargo.toml`), with the diff in `crates/bkbus-jsrt/vendor/quickjs-bkbus.patch` and a `README.md` naming the upstream version. It adds:

```c
// cfg BKBUS_PRELUDE_BUILD only (Task 1): QuickJS's seeding calls this hook instead of js__random_bytes.
// The hook fills `out` with the byte the build passed in, or calls js__random_bytes when told to (trap-wiring check).
void bkbus_build_entropy(uint8_t *out, size_t len);
// cfg BKBUS_SELFTEST only (Task 5): read-only accessors.
// returns hash_key (WYHASH_KEY_WORDS u64), shape_hash_mul[2], prop_hash_seed, ctx->random_state, little-endian
size_t JS_SelftestSeeds(JSContext *ctx, uint8_t *out, size_t cap);
int JS_SelftestCheckHashInvariants(JSRuntime *rt);  // 0 if every atom/shape hash and bucket matches the current keys
```

Neither cfg is set in the release artifact.

## Decision: the extra globals (F4)

All of them are implemented inside `bkbus-jsrt` and installed by the prelude:

- `crypto.getRandomValues(typedArray)` and `crypto.randomUUID()`: Rust functions that call `wasi:random/random.get-random-bytes` **at call time**. `getRandomValues` accepts integer typed arrays up to 65 536 bytes, otherwise it throws `TypeError`. `randomUUID` is version 4 per RFC 9562.
- `TextEncoder` and `TextDecoder`: UTF-8 only, in Rust. `TextDecoder` accepts `fatal`; any label other than `utf-8`/`utf8` throws `RangeError`.
- `URL` and `URLSearchParams`: a JS class in the prelude backed by Rust functions over the `url` crate (WHATWG URL Standard). Only getters, setters, `toString`/`toJSON` and `searchParams` are in scope.
- `structuredClone`: in the prelude, in JS. It handles primitives, plain objects, arrays, `Date`, `RegExp`, `Map`, `Set`, `ArrayBuffer` and typed arrays, and cycles (through a `Map` created per call). It throws `TypeError` (with `name` `"DataCloneError"`) for functions, symbols and other host objects.

## Interfaces

- Consumes: 05a's `bkbus-runtime` (engine configs, `Limiter`, `wasi::add_to_linker`, `EntropySource`, `host_glue`, `invoke`), `bkbus_types::{CompiledModule, ModuleKind, HandlerSet, LoadError, Handler, InvocationOutcome, check_grantee_code_size}`.
- Produces: `Runtime::compile_js` and `JS_COMPILE_FUEL` (00), JavaScript support in `load` and `invoke`, the jsrt part of `engine_build()`, and the cargo feature `test-jsrt-selftest` of `bkbus-runtime` (embeds the selftest artifact; tests only).
- `CompiledModule` for JavaScript: `kind: JavaScript`, `code` = postcard encoding of `BTreeMap<String, Vec<u8>>` (module path → bytecode), `entry: Some(i)`, where `i` is the entry path's index among the map's keys in sorted order (the `BTreeMap` iteration order; 00 bkbus-types), `handlers` from the evaluation phase, `engine_build`. The path itself is not stored outside `code`, so a frame carries no unbounded path (00 "Worker channel"). The entry is required: `load` refuses a JavaScript module whose `entry` is `None` or not below the map's length (`LoadError::Engine("JavaScript module without entry")`), and otherwise resolves `i` back to the path, which it keeps in the `LoadedModule` for `js-load.load`. The pool's in-memory cache (06) holds this struct as is.
- **Requested change to 00:** `LoadError::JsEvaluation(String)` for a module that throws while its top level is evaluated (Task 4). 05a's `Display` table already lists it.

`wit/internal/js-load.wit` (Task 1):

```wit
package bearingkind:bus-internal@0.1.0;
interface js-load {
    variant js-error { syntax(string), import(string), evaluation(string), no-entry, no-handler }
    /// Phase 1, compile worker: initialize (amendment 0001), then compile `entry` and every module it imports
    /// (relative specifiers resolved inside `files`) without evaluating any of them. Returns path -> bytecode.
    compile: func(files: list<tuple<string, list<u8>>>, entry: string) -> result<list<tuple<string, list<u8>>>, js-error>;
    /// Phase 2, compile worker, a fresh instance: initialize, load the bytecode map, evaluate `entry` once,
    /// and return the handler names its default export provides.
    inspect: func(modules: list<tuple<string, list<u8>>>, entry: string) -> result<list<string>, js-error>;
    /// Run worker: initialize, load the bytecode map, evaluate `entry`. The handler export is called next.
    load: func(modules: list<tuple<string, list<u8>>>, entry: string) -> result<_, js-error>;
}
world js-runtime {
    include bearingkind:bus/listener-base@1.0.0;
    export js-load;
    export bearingkind:bus/dispatch-handler@1.0.0;
    export bearingkind:bus/collect-handler@1.0.0;
    export bearingkind:bus/pipe-handler@1.0.0;
    export bearingkind:bus/action-handler@1.0.0;
}
/// Build only (Task 1): never in a shipped artifact.
interface prelude-build {
    /// fill: some(b) = QuickJS seeds come from the placeholder hook filled with b; none = the real js__random_bytes path.
    compile-prelude: func(source: string, fill: option<u8>) -> result<list<u8>, string>;
}
world js-prelude-build { export prelude-build; }
```

## Task 1: The jsrt crate, `cargo xtask jsrt`, the embedded artifact and the import list (F5)

**Files:** create `wit/internal/js-load.wit`; `crates/bkbus-jsrt/{Cargo.toml,build.rs,src/lib.rs,src/init.rs,src/prelude_build.rs,prelude/prelude.js,vendor/…}`; `xtask/src/jsrt.rs`, `xtask/adapters/wasi_snapshot_preview1.reactor.wasm` (pinned file from the Wasmtime 51.0.1 release, with its SHA-256 checked) and `xtask/tests/jsrt.rs`; `crates/bkbus-runtime/build.rs`, `src/jsrt.rs` and `tests/jsrt_artifact.rs`; `conformance/fixtures/jsrt-imports.txt`.

The crate targets `wasm32-wasip1` and is componentized with Wasmtime 51's `wasi_snapshot_preview1.reactor.wasm` adapter (decided for F5: the p1 adapter imports only the WASI interfaces the core module uses, so no `wasi:sockets`). In this task `src/init.rs` holds the whole initialization (create the runtime with a 12 MiB memory limit inside the 16 MiB instance limit, create the context, install the binding from the prelude bytecode), and the prelude is a placeholder that returns `{}`; Task 2 fills it. Every export (`compile`, `inspect`, `load`, each handler) calls `init::ensure_initialized()` first, which initializes once per instance.

`cargo xtask jsrt [--selftest]` runs these steps, each failing the command on error:

1. **Prelude build (hermetic).** Build `bkbus-jsrt` for `wasm32-wasip1` in release mode with cfg `BKBUS_PRELUDE_BUILD` (feature `prelude-build`), componentize it into the `js-prelude-build` world, and run it in Wasmtime with **every import linked to a function that records the import's name and traps**: `wasi:random/*`, `wasi:clocks/*`, `wasi:cli/environment` and the rest. Call `compile-prelude(prelude.js, some(0x00))` and `compile-prelude(prelude.js, some(0xFF))`, each in a fresh instance. Both must succeed, no trap import may have been hit, and the two outputs must be byte-identical (the bytecode does not depend on the seeds: QuickJS writes atoms as strings). Write `target/jsrt/prelude.qbc`.
2. **Release build.** Build `bkbus-jsrt` without `prelude-build`, with `BKBUS_PRELUDE_BYTECODE=target/jsrt/prelude.qbc`; its `build.rs` copies the file to `OUT_DIR`, and `init.rs` embeds it with `include_bytes!`. Componentize with `wit-component` and the reactor adapter into the `js-runtime` world: `target/jsrt/jsrt.wasm`.
3. **Precompile** `jsrt.wasm` twice, with `run_config()` and `compile_config()` from 05a's `crates/bkbus-runtime/src/engine_config.rs`, which `xtask/src/jsrt.rs` includes with `#[path = "../../crates/bkbus-runtime/src/engine_config.rs"] mod engine_config;` (one source for the engine settings, and no dependency of `xtask` on `bkbus-runtime`, whose build script needs these artifacts). Write `target/jsrt/{jsrt-run.cwasm, jsrt-compile.cwasm, jsrt.sha256}`.
4. With `--selftest`, repeat steps 2–3 with feature `selftest` (cfg `BKBUS_SELFTEST`) into `target/jsrt-selftest/`. The selftest build only **adds** the `selftest` export (Task 5); it uses the same `prelude.qbc` and the same `init.rs`.

`bkbus-runtime/build.rs` embeds `target/jsrt/*` with `include_bytes!` (and `target/jsrt-selftest/*` under feature `test-jsrt-selftest`). If they are missing, it fails with "run `cargo xtask jsrt` first". From this task on, every build of `bkbus-runtime` needs the artifact; later units' acceptance commands start with `cargo xtask jsrt`. `engine_build()` now ends with the first 16 hex digits of `jsrt.sha256`.

- [ ] **Step 1: tests**
  - `jsrt_import_list_exact`: the sorted imports of `target/jsrt/jsrt.wasm` equal the lines of `conformance/fixtures/jsrt-imports.txt`, which the first run writes and a human reviews in the commit. The list contains nothing outside the D.2 set and no `wasi:sockets` or `wasi:http`.
  - `jsrt_exports_all_handlers`: the four handler interfaces and `bearingkind:bus-internal/js-load@0.1.0` are exported, and `prelude-build` is not.
  - `jsrt_precompiled_loads`: `Runtime::new` deserializes both embedded `.cwasm` files (Wasmtime rejects a config mismatch here) and instantiates the run image once.
  - `engine_build_includes_jsrt_hash`: `engine_build()` ends with the first 16 hex digits of `jsrt.sha256`.
  - `prelude_build_hermetic` (`xtask/tests/jsrt.rs`): the xtask's prelude step, run as a library function, reports zero trap hits and two identical outputs.
  - `prelude_build_trap_wiring` (same file): `compile-prelude(prelude.js, none)` (the real `js__random_bytes` path) fails, and the step reports a hit on `wasi:random/random#get-random-bytes`. This proves the trap wiring would catch a build that reads entropy.
- [ ] **Step 2:** `cargo xtask jsrt` and `cargo test -p xtask --test jsrt -p bkbus-runtime --test jsrt_artifact` → FAIL.
- [ ] **Step 3:** implement. **Step 4:** PASS. **Step 5:** commit `05b: jsrt crate, xtask jsrt, embedded runtime, import list`.

## Task 2: `bkbus-jsrt` (design A): binding and invocation semantics

**Files:** `crates/bkbus-jsrt/src/{binding.rs,serialize.rs,loader.rs}`, `prelude/prelude.js`; `crates/bkbus-runtime/src/js.rs` (JavaScript `load` and `invoke`); tests in `crates/bkbus-runtime/tests/js_binding.rs` with modules in `tests/js/`. Until Task 4, the tests build their `CompiledModule` through a test helper that calls `js-load.compile` directly and sets `entry` to the entry path's index among the map's sorted keys (`// stub: replaced by compile_js in 05b Task 4`).

Behaviour (§9.3, D.3), each pinned by a test:

- **Initialization:** `load`, `inspect` and `compile` first create the runtime and the context, which draws fresh keys from `wasi:random` through QuickJS's default path. Then they install the binding from the prelude bytecode embedded at build time. Only after that do they compile source, or decode or evaluate module bytecode.
- **Load and invoke (host side):** `load` for JavaScript decodes the map and resolves `entry` (an index into the map's sorted keys) back to the entry path. `invoke` instantiates the run-engine jsrt in a fresh `Store` (the 05a limiter and deadline apply), calls `js-load.load(map, <entry path>)`, then the handler export that matches `Handler`. Both calls count against the invocation's deadline.
- **Private references:** the prelude is a function that receives the host functions and returns `{ makeCtx, unchanged, remove, abort }`. The binding keeps these and the default export as `rquickjs::Persistent` values in Rust, never as globals. Test `binding_not_reachable_from_module`: a module that reads `globalThis.__host`, `globalThis.__makeCtx` and `globalThis.__default` sees `undefined` for all three.
- **ctx by mode:** `dispatch` and `notificationAction` get `ActContext`. `collect` gets `ComputeContext`. `pipe` gets `PipeContext`. Test `ctx_shape_by_mode`: `typeof ctx.wake` is `"function"` in dispatch and `"undefined"` in collect and pipe; `ctx.UNCHANGED` exists only in pipe.
- **Missing handler:** a default export without the property for the invocation's mode → `Error` naming the mode (test `missing_handler_fails`).
- **Strict serializer** (`serialize.rs`): in Rust, walking JS values. `undefined` properties are omitted. Functions, symbols, BigInt, non-finite numbers and cycles make the value invalid (`TypeError` thrown to the caller for `ctx` calls; `skipped-invalid` or failure for results). `toJSON` is honoured. Test `strict_serializer`: `ctx.kv.set("k", {f(){}})` throws `TypeError`, while `{a: undefined, b: 1}` is stored as `{"b":1}`.
- **`publish` options:** `expiresInMs`, when given, must be a positive integer (`Number.isSafeInteger`, ≥ 1), else the call rejects with `invalid-payload` naming `expiresInMs`; it is lowered to D.1's `option<u32>` as `min(expiresInMs, 86_400_000)`, the 24-hour maximum the bus applies anyway (§7.1), so a valid large value is never truncated or refused. Test `publish_large_expiry_clamped` (`expiresInMs: 4294967296` → the recorded host call carries `Some(86_400_000)`; `0`, `-1`, `1.5` and `"60"` reject).
- **Synchronous host calls:** `ctx` methods call the host at once and return settled promises. Test `unawaited_call_issued_once`: an un-awaited `ctx.publish(...)` followed by `return` → exactly one publish recorded.
- **Rejection tracking and end of invocation:** use `set_host_promise_rejection_tracker`. Jobs run one at a time (`JS_ExecutePendingJob`, F10). After each job, if the handler's promise has settled, the invocation **ends**: remaining jobs are discarded with the instance. It fails if the promise rejected, or if a rejection was recorded as unhandled and not handled before settlement. If the queue empties while the promise is pending, it fails with `"handler promise can no longer settle"`. Tests:
  - `unawaited_refusal_fails`: `ctx.wake(...)` not awaited, refused by the host with `not-granted`, handler returns → `Error` containing `not-granted`.
  - `caught_rejection_ok`: `ctx.wake(...).catch(() => {})` → `Ok`.
  - `stranded_promise_fails`: `return new Promise(() => {})` → `Error("handler promise can no longer settle")`.
  - `detached_job_after_settle_not_run`: `Promise.resolve().then(() => ctx.publish(...))` scheduled after the handler's promise resolves → zero publishes.
  - `sync_handler_ok`: a non-async handler returning `undefined` → `Ok`.
- **Results:** collect returns `undefined` → `Answer(None)`, anything else → serialized `Answer(Some)`. Pipe returns `ctx.UNCHANGED`, `ctx.abort(r)` or an object, whose properties equal to `ctx.REMOVE` go into `remove`. `REMOVE` below the top level, or set and removed at once, makes the result invalid → `Error("skipped-invalid: …")`. Tests: `collect_abstain`, `pipe_patch_remove`, `pipe_remove_nested_invalid`, `pipe_abort_reason`.
- **BusError:** a refused call throws a `BusError` with `.code` (test `bus_error_code`).
- **`ctx.kv.compareAndSet(key, expected, next)`:** `expected` is `{found:false}` or `{found:true, value}` → `ActCall::KvCompareAndSet`. Test `kv_cas_maps_lookup`.
- **Module loader** (`loader.rs`): relative specifiers only, resolved against the importing module's path inside the map. `..` beyond the root, absolute paths, bare specifiers and anything missing throw at load. Test `import_outside_bundle_rejected`.
- [ ] **Steps:** write the tests above (FAIL), implement, PASS, commit `05b: jsrt binding and invocation semantics (design A)`.

## Task 3: The extra globals

**Files:** `crates/bkbus-jsrt/src/globals.rs`, the prelude's `URL` and `structuredClone` parts; tests in `crates/bkbus-runtime/tests/js_globals.rs`.

- [ ] **Step 1: tests** `crypto_random_values_live` (two calls return different bytes; a 65 537-byte array throws), `random_uuid_v4` (matches `/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/`), `text_codec_roundtrip` ("héllo" → bytes `[104,195,169,108,108,111]` → "héllo"; `fatal` decoder throws on `[0xff]`), `url_parse` (`new URL("../b?x=1#h","https://e.com/a/c").href === "https://e.com/b?x=1#h"` and `searchParams.get("x") === "1"`), `structured_clone` (Map with a cycle is cloned and is not identical; a function throws with `name === "DataCloneError"`), `no_timers` (`typeof setTimeout === "undefined"`, `typeof fetch === "undefined"`).
- [ ] **Steps 2–5:** FAIL → implement (per "Decision: the extra globals") → PASS → commit `05b: jsrt globals`. Re-run `cargo xtask jsrt`; `jsrt_import_list_exact` must still pass (the `url` crate must not add imports).

## Task 4: JavaScript compile path and fuel budget

**Files:** extend `crates/bkbus-runtime/src/js.rs`; create `tests/js_compile.rs` and `conformance/runtime-limits.json`.

`compile_js(files, entry)` runs two phases on the **compile engine** (fuel on, no epoch deadline: `set_epoch_deadline(u64::MAX)`; fuel and the compile worker's 30 s CPU backstop bound it), with one budget of `cfg.js_compile_fuel` for the whole call:

1. **Compile phase.** A fresh `Store` with fuel `budget` and a jsrt instance. Call `js-load.compile(files, entry)`. Inside, after initialization, the jsrt compiles the entry with `JS_EVAL_TYPE_MODULE | JS_EVAL_FLAG_COMPILE_ONLY` and calls `JS_ResolveModule`, whose loader (`loader.rs`) compiles each imported module compile-only (the same sequence `qjsc` uses to emit bytecode without running anything). It writes each module's bytecode with `JS_WriteObject` and returns the map. No module code runs. `left = store.get_fuel()`.
2. **Evaluation phase.** A **new** `Store` with fuel `left` and a new jsrt instance (nothing is carried over but the map). Bus host calls are refused: `kv-*` and `act` return `not-permitted`, `remaining-ms` returns 0, `log` is dropped; WASI clocks and randomness work. Call `js-load.inspect(map, entry)`, which initializes, loads the map, evaluates the entry and returns the default export's own enumerable function-valued properties among `dispatch`, `collect`, `pipe` and `notificationAction`.

Errors: running out of fuel in either phase → `FuelExhausted`; `js-error.syntax` → `JsSyntax`; `import` → `JsImport`; `evaluation` (the top level threw) → `JsEvaluation` (requested for 00); `no-handler` or no default export → `NoHandler`; a trap, including entropy failure, → `Engine(message)`. The result is built by `js::package(map, entry, handlers) -> Result<CompiledModule, LoadError>`: `CompiledModule { kind: JavaScript, code: postcard(map), entry: Some(i), handlers, engine_build }`, where `i` is the position of `entry` among `map`'s keys in sorted order (`package` refuses an `entry` that is not a key with `Engine("JavaScript module without entry")`; the jsrt always returns it), after the encoded map's length goes through `bkbus_types::check_grantee_code_size` (05a Task 1, the one grantee code-size check that 07a and 07b also call; `package` does no comparison of its own). More than `MAX_GRANTEE_CODE_BYTES` (32 MiB) → its `Err(LoadError::CodeTooLarge(len))`, returned unchanged. §9.2 caps a component at 16 MiB but sets no per-module JavaScript cap, only the grantee's 32 MiB total, so `compile_js` refuses a bytecode map only above that total (00, spec-gaps #67). 06's `MAX_FRAME` is sized for it, and `entry` is a `u32` index, so a compiled JavaScript module always fits the worker frame with no limit on path length (00 "Worker channel"; 06 tests the full frame).

The test helpers `js::compile_phase(files, entry, fuel) -> Result<(map, fuel_left), LoadError>` and `js::inspect_phase(map, entry, fuel) -> Result<(HandlerSet, fuel_left), LoadError>` are `#[doc(hidden)] pub`, used by tests only; `compile_js` is exactly `compile_phase`, then `inspect_phase`, then `package` (`pub(crate)`).

- [ ] **Step 1: tests**
  - `compile_records_graph`: `index.js` imports `./lib/a.js` → the map's keys are `["index.js","lib/a.js"]`, handlers are `{dispatch}`, and `entry == Some(0)`.
  - `imported_file_change_changes_code`: changing only `lib/a.js` changes `map["lib/a.js"]`, and the invocation's result reflects the new code. This is the §9.2 conformance case at the runtime level; the cache key part is 06's.
  - `compile_phase_does_not_evaluate`: a module whose top level is `while(true){}` passes `compile_phase` with fuel left; `compile_js` on it → `FuelExhausted`.
  - `compile_uses_two_instances` (feature `test-entropy`): with a `Script` source, `compile_js` draws exactly 2 × K entropy bytes, where K is the bytes one initialization draws (measured by `load` + one invocation of an empty handler with no `Math.random` or `crypto` use). Two initializations mean two instances.
  - `phases_share_one_budget`: with `f1` = fuel used by `compile_phase` and `f2` = fuel used by `inspect_phase` for one module, `compile_js` with `js_compile_fuel = f1 + f2` → `Ok`, and with `f1 + f2 - 1` → `FuelExhausted`.
  - `top_level_randomness_allowed`: a module calling `crypto.randomUUID()` and `Date.now()` at top level compiles.
  - `js_code_size_checked` (unit test in `js.rs`, since a real 32 MiB bytecode map is impractical to compile): `package` with a one-entry map whose bytes are sized so the postcard-encoded map is exactly `MAX_GRANTEE_CODE_BYTES + 1` bytes → `CodeTooLarge(MAX_GRANTEE_CODE_BYTES + 1)`; exactly `MAX_GRANTEE_CODE_BYTES` → `Ok`; exactly `MAX_CODE_BYTES + 1` → `Ok` (the 16 MiB component limit does not apply to JavaScript).
  - `syntax_error_reported`: → `JsSyntax(msg)` with the line number in `msg`.
  - `import_error_reported`: an import of `./missing.js` and one of `lodash` → `JsImport` naming the specifier.
  - `top_level_throw_reported`: `throw new Error("x")` at top level → `JsEvaluation` containing `x`.
  - `no_handler_js`: a default export with none of the four properties, and a module without a default export → `NoHandler`.
  - `load_requires_entry`: a JavaScript `CompiledModule` with `entry: None`, or `Some(n)` where `n` is the map's length → `LoadError::Engine("JavaScript module without entry")`.
  - `entry_index_resolves_to_path`: `lib/a.js` has a default export whose `dispatch` logs `"a"`; `main.js` imports `./lib/a.js` and has a default export whose `dispatch` logs `"main"`. Compiled through `compile_js` with entry `main.js` → `entry == Some(1)`, and `load` plus one `dispatch` logs exactly `["main"]`: the index resolved to `main.js`, not to the first key. The same `CompiledModule` with `entry` changed to `Some(0)` logs exactly `["a"]`.
  - `largest_module_compiles`: a generated 4 MiB module (§9.5 expanded limit; repeated small functions) compiles within `JS_COMPILE_FUEL`.
- [ ] **Step 2:** FAIL. **Step 3: implement.** Pin `JS_COMPILE_FUEL` as twice the fuel the largest-module test consumed (both phases), rounded up to a multiple of 10⁸. Record it in `conformance/runtime-limits.json` as `{"jsCompileFuel": N}`, and assert the constant equals the file's value. Remove the Task 2 stub helper; Task 2's tests now compile through `compile_js`. **Step 4:** PASS. **Step 5:** commit `05b: JS compile path (two phases, one fuel budget)`.

## Task 5: Amendment 0001 conformance through the release initialization path

**Files:** create `crates/bkbus-runtime/tests/amendment_0001.rs` (feature `test-entropy`; the selftest cases also need `test-jsrt-selftest`), `crates/bkbus-jsrt/src/selftest.rs` (cfg `BKBUS_SELFTEST`), the `selftest` interface in a `js-runtime-selftest` world (`selftest-seeds: func() -> list<u8>`, `selftest-invariants: func() -> s32`), `crates/bkbus-runtime/tests/js/{spin-top.js,seeds.js}`.

Every check uses `Runtime::load` and `Runtime::invoke` (or `compile_js`), the same calls the worker makes, with the host's `wasi:random` fed by `EntropySource::Script` (the test-only host provider amendment 0001 names). Streams: A = bytes `0x01, 0x02, …`, B = bytes `0xA5, 0xA6, …`, 4 096 bytes each; two fresh instances of the same image in one `Runtime`.

**On the release artifact** (`target/jsrt/`, the one the worker ships):

- [ ] **Step 1: tests**
  - `math_random_follows_stream`: the first `Math.random()` equals the xorshift64* value computed in the test from the stream's `random_state` bytes (the 8 bytes after those the runtime's hash keys consume, zero → 1). A ≠ B.
  - `crypto_follows_stream`: after initialization has consumed its bytes, `crypto.getRandomValues(new Uint8Array(16))` returns the next 16 stream bytes, and `crypto.randomUUID()` is built from the following 16 with the version and variant bits set.
  - `entropy_failure_blocks_evaluation`: `spin-top.js` (top level `for(;;){}`) with a 500 ms deadline. With a 3-byte stream → `Trap` containing "test entropy exhausted" in under 50 ms: initialization failed before the top level ran, since evaluation would have spun to the deadline. Control with stream A → `Timeout`.
  - `entropy_failure_fails_compile`: `compile_js` with a 3-byte stream → `LoadError::Engine` containing "test entropy exhausted".
  - `live_entropy_differs`: two invocations with `EntropySource::Os` return different first `Math.random()` values (amendment 0001's live-entropy check).
  - `builtin_lookups_after_init`: for every global built-in, `Object.getOwnPropertyNames` and a read of each property succeed, and none is `undefined` where QuickJS-NG defines a value.

**On the selftest artifact** (`target/jsrt-selftest/`, same `init.rs`, plus read-only accessors):

  - `seeds_follow_stream`: through `selftest-seeds` (`JS_SelftestSeeds`), each instance's `hash_key`, `shape_hash_mul`, `prop_hash_seed` and `random_state` equal the values derived from the first bytes of its own stream, using QuickJS-NG's formulas (`shape_hash_mul[i] = (r[i] ^ C_i) | 1`, `prop_hash_seed = r[2] & 0x7FFFFFFF`, `hash_key = r[3..]`; `random_state` from the next 8 bytes, zero → 1). A ≠ B.
  - `hash_invariants_hold`: `selftest-invariants` (`JS_SelftestCheckHashInvariants`) returns 0 in both instances after the module is evaluated.
  - `selftest_matches_release`: for streams A and B, the first `Math.random()`, the `getRandomValues` bytes and the `randomUUID` string are identical between the release and the selftest artifacts. The two artifacts consume entropy the same way, so the seed checks above speak for the release path.
  - `init_has_no_selftest_code`: `crates/bkbus-jsrt/src/init.rs` contains neither `selftest` nor `BKBUS_SELFTEST` (the selftest build may add exports, never change initialization).
- [ ] **Step 2:** `cargo xtask jsrt --selftest && cargo test -p bkbus-runtime --features test-entropy,test-jsrt-selftest --test amendment_0001` → FAIL.
- [ ] **Step 3: implement** the selftest export. **Step 4:** PASS.
- [ ] **Step 5:** commit `05b: amendment 0001 conformance`.

## Task 6 (contingent, separately gated): design B, placeholder snapshot plus re-key

**Run this task only if 06 Task 9 records that design A failed the gate.** It is its own session, after 06, with its own Sol review. If it is not needed, the handoff says "05b Task 6 not needed" with 06's numbers.

**Files:** add `JS_RekeyRuntime`, `JS_SelftestKeyedStructures` and `JS_SelftestAtomBucket` to `crates/bkbus-jsrt/vendor/quickjs-bkbus.patch`, the build-only entropy hook of Task 1 reused under cfg `BKBUS_SNAPSHOT` (placeholder seeds of all zeros), a `wizer-initialize` export in a `js-runtime-snapshot` world, Wizer in `xtask jsrt --snapshot` (`wasmtime-wizer` 51, `keep_init_func(true)`, spike F10), `crates/bkbus-runtime/tests/design_b.rs`.

Snapshot generation runs with every WASI import of the build instance trapping, like Task 1's prelude step, and must succeed twice with byte-identical output. Initialization in each fresh instance calls `JS_RekeyRuntime` with fresh bytes from `wasi:random` before anything else touches the engine. The binding retains no keyed collections in the image (Map, Set, WeakMap, WeakRef registries, JSON-parse records); initialization checks `JS_SelftestKeyedStructures` and fails with "keyed collection in image" otherwise.

- [ ] **Acceptance checks, all required before design B is accepted:**
  - Every Task 5 test passes against the snapshot image.
  - `retained_structures_enumerated`: `JS_SelftestKeyedStructures` lists every keyed structure in the restored image by kind (atom table, shape table, per-shape property tables, keyed collections) with counts. The test asserts the kinds are exactly those `JS_RekeyRuntime` handles and that keyed collections number 0.
  - `hash_invariants_hold` after re-keying, for each kind listed.
  - `placeholder_seeds_not_effective`: after restore and re-key with stream A, every seed equals the stream-derived value and none equals the placeholder.
  - `prebuilt_atoms_lookup_after_rekey`: `Object.getOwnPropertyNames` on every global built-in, a read of each property, none `undefined` where the unpatched engine has a value.
  - `retained_keyed_collection_rejected`: a selftest build whose prelude keeps a `Map` in the image fails initialization with "keyed collection in image".
  - `collision_set_disperses`: 64 strings chosen (by brute force in the test, using `JS_SelftestAtomBucket`) to share an atom bucket under the placeholder keys no longer all share a bucket after re-keying with stream A.
- [ ] Re-run 06 Task 9's measurement with the snapshot image and record it. If (B) also fails the gate, stop: the spec's fallback (QuickJS natively in the worker) needs an owner decision. Commit `05b: design B snapshot and re-key`.
- [ ] Acceptance command: `cargo xtask jsrt --snapshot --selftest && cargo test -p bkbus-runtime --features test-entropy,test-jsrt-selftest --test amendment_0001 --test design_b`. Sol review as below, with the brief extended to `JS_RekeyRuntime` and the retained-structure list; dispositions in `reviews/05b-design-b-sol.md`.

## Unit acceptance

```bash
cargo xtask jsrt && cargo xtask jsrt --selftest && cargo xtask fixtures
cargo test -p xtask --test jsrt
cargo test -p bkbus-runtime --features test-entropy,test-jsrt-selftest,entry-marker
cargo clippy -p bkbus-runtime --features test-entropy,test-jsrt-selftest,entry-marker -- -D warnings
```

All pass, and `conformance/fixtures/jsrt-imports.txt` is reviewed and contains no `wasi:sockets` or `wasi:http`. No latency number is recorded here; 06 Task 9 measures and decides.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-05b.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/05b-js-runtime.md (read it and
00-architecture.md) against docs/spec.md §9.2 (Loading code, JavaScript and pre-initialization), §9.3, Appendix
D.2-D.3 and docs/amendments/0001-snapshot-secrets.md. Work read-only. Look for: engine work before fresh keys are
drawn; any seed-derived or build-environment state in the artifact or the prelude bytecode; a compile path that
evaluates module code before the evaluation phase, or reuses an instance between phases, or gives the second phase
a fresh budget; conformance checks that bypass the release initialization path; JS binding semantics that differ
from §9.3 (invocation end, rejection tracking, strict serialization, private references); imports of the artifact
outside D.2; a bytecode-map size check other than the grantee's 32 MiB total (MAX_GRANTEE_CODE_BYTES, no 16 MiB JS cap). Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/05b-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the last commit: the commit range; the exact `jsrt-imports.txt`; `JS_COMPILE_FUEL`; K (entropy bytes per initialization); that every build of `bkbus-runtime` now needs `cargo xtask jsrt` first; that design A is implemented and the A/B decision is pending 06 Task 9 (Task 6 runs only if that gate fails); any interface added to `bkbus-runtime` that 06 must call.
