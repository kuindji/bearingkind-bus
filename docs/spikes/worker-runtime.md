# Spike: worker runtime latency and the macOS worker sandbox

Date: 2026-12-06. Code: `spikes/worker-runtime/` (throwaway). Spec baseline: Draft 2.2 (frozen).

The spike answers two M1 risks before any product code is written:

1. Can listeners run as WebAssembly components on Wasmtime's Pulley interpreter, with JavaScript through QuickJS-NG compiled to a component, within the §9.2 budgets? Those budgets are 20 ms (p95) from invocation start to the handler's first instruction in a running worker, and 150 ms from a cold start with cached compiled code. The answer settles the open owner question about running QuickJS natively.
2. Does a worker signed as the spec describes (hardened runtime, only `com.apple.security.app-sandbox`) hold the §9.2 acceptance properties? And does dropping the bootstrap port (§19 item 3) close the channels App Sandbox leaves open?

## Setup

- Apple M2 Max, macOS 27.2.1. The machine was under heavy load from other agents (load average 16–41 during the runs), so the latencies are pessimistic. This is not the "slowest supported hardware" that §9.2 asks for.
- Wasmtime 51.0.1 with `Config::target("pulley64")`, epoch interruption with a 1 ms ticker, a 512 KiB Wasm stack, a fresh `Store` and instance per invocation from an `InstancePre`, and store limits of 16 MiB memory, 4 memories, 16 instances and 20 000 table elements. Linked imports: the `bearingkind:bus` host (in-memory stubs) and `wasmtime-wasi` p2 with an empty `WasiCtx`.
- Guests: the §17.1 `lupe-mail` automation (1) as a Rust component (`wasm32-wasip2`, wit-bindgen 0.64; 97 KB, 239 KB of Pulley code), and (2) as JavaScript run by a QuickJS-NG runtime component (rquickjs 0.15, wasi-sdk 34; 1.4 MB, 3.1 MB of Pulley code, 3.8 MB after pre-initialization). The handler's first statement is a host call (`remaining-ms`), which the host timestamps as "first instruction".
- Worker binary: signed with the hardened runtime and exactly one entitlement, `com.apple.security.app-sandbox`, and an embedded Info.plist (`com.bearingkind.bus.spike.worker`). The signing identity was Developer ID first, then Apple Development for team 9SX8S58CA8, with identical results.
- Toolchain: Wasmtime 51 needs rustc 1.97, pinned in the spike's `rust-toolchain.toml`.

## Results: latency

Times are in ms. "First instr." runs from invocation start (before `Store` creation) to the handler's first host call. "Cold" runs from just before the parent spawns the worker process to the same point, using a system-wide monotonic clock (`CLOCK_UPTIME_RAW`). Code is either loaded from a file (`deserialize_file`) or, for the sandboxed worker, read from stdin, which stands in for the bus channel.

| Case | First instr. p50 | p95 | Budget (p95) |
|---|---|---|---|
| Rust component, warm, unsandboxed (n=1000) | 0.02 | 0.04 | 20 |
| Rust component, warm, sandboxed (n=1000) | 0.02 | 0.04 | 20 |
| JS, **no pre-initialization**, warm (3 runs, n=200–500) | 9.0–9.3 | **18.7–39.5** | 20 |
| JS, pre-initialized (Wizer), warm, unsandboxed (3 runs, n=500) | 0.91–1.05 | 1.57–2.58 | 20 |
| JS, pre-initialized, warm, sandboxed (n=500) | 0.77 | 1.20 | 20 |
| Rust component, cold, unsandboxed (n=50) | 5.6 | 10.1 | 150 |
| JS, pre-initialized, cold, unsandboxed (n=50) | 8.7–11.3 | 12.6–15.2 | 150 |
| JS, no pre-initialization, cold, unsandboxed (n=30) | 18.4 | 31.0 | 150 |
| Rust component, cold, **sandboxed** (n=50) | 18.4 | 25.8 | 150 |
| JS, pre-initialized, cold, **sandboxed** (n=50) | 20.4 | 35.3 | 150 |

In the cold sandboxed runs, about 10–17 ms of the total is process start up to `main`, mostly App Sandbox initialization.

Memory: the worker's physical footprint stays flat across 1 000 invocations (Rust: 2.0 → 2.7 MiB; JS: 2.3 → 3.0 MiB with code mapped from a file, 12.5 → 13.2 MiB with code copied in from stdin). Wasmtime returns each instance's linear memory when the store is dropped, as §9.2 assumes (`memory_init_cow(false)`).

## Results: sandbox probes

`run-probes.sh` runs each probe in an unsigned, unsandboxed baseline, in the signed sandboxed worker, and in the sandboxed worker after it drops its bootstrap port.

| Probe (§9.2 acceptance) | Baseline | Sandboxed | Sandboxed, bootstrap dropped |
|---|---|---|---|
| Read bus storage (`~/Library/Application Support/…`, 0700) | allowed | **denied** | denied |
| Write outside container (`~/Documents`, `/private/tmp`, bus storage dir) | allowed | **denied** | denied |
| Write inside own container | allowed | allowed | allowed |
| TCP to the internet / to loopback | allowed | **denied** / **denied** | denied / denied |
| `mmap` RWX anonymous | denied | denied | denied |
| `mprotect` RW→RX anonymous | allowed | *allowed* | *allowed* |
| **Execute** that RX page (in a forked child) | runs | **killed (SIGKILL)** | killed |
| `mmap` with `MAP_JIT` | allowed | **denied** (EINVAL) | denied |
| Spawned child (`/bin/cat`) reads bus storage | allowed | **denied** (child inherits sandbox) | denied |
| Open a URL through Launch Services | reached LS | **reached LS** (-10814, no handler) | **reached LS** |
| General pasteboard: item count | allowed | **allowed** | **allowed** |
| Named pasteboard: write | allowed | **allowed** | **allowed** |
| Darwin notification post / observed by another sandboxed worker | allowed | **allowed** | **allowed** |
| Worker spawned with no bootstrap port at all | n/a | **dies at start (SIGABRT)** | n/a |
| Keychain | not established (below) | | |

A Pulley invocation of the Rust and the pre-initialized JS components completes inside the sandboxed, hardened worker. Pulley needs no executable memory.

## Findings

**F1. QuickJS-in-Wasm on Pulley meets the budgets with a wide margin, provided it is pre-initialized.** The worst p95 measured, under heavy machine load, was 2.6 ms warm (budget 20) and 35 ms cold in the sandbox (budget 150). The fallback of running QuickJS-NG natively (§9.2) is not needed, so the open owner question can be closed in favour of the current design. Caveat: this machine is fast, and §9.2 requires a measurement on the slowest supported hardware during M1. The margin (more than 7× warm, more than 4× cold) leaves room for that.

**F2. Without pre-initialization, JS misses the warm budget.** Creating the QuickJS runtime and context in Pulley on every invocation costs about 9 ms p50, with a p95 of 19–40 ms under load. §9.2 says the runtime SHOULD be pre-initialized. The spike shows it is required. *Amendment candidate: SHOULD → MUST.*

**F3. A pre-initialized snapshot freezes QuickJS's `Math.random` seed.** With Wizer, every invocation of every grantee returns the same `Math.random()` sequence (seen: three invocations, three identical values). QuickJS-NG seeds `ctx->random_state` once, at context creation, and has no public API to reseed. The runtime must draw fresh entropy at the start of every invocation, for example by replacing `Math.random` with a generator seeded from `wasi:random` in the binding, or with a small patch to QuickJS-NG. Anything else the snapshot captures that should differ per invocation needs the same treatment. *Amendment candidate (§9.2 / D.3): a pre-initialized runtime MUST reseed every source of randomness per invocation. The conformance suite checks that two invocations differ.*

**F4. QuickJS-NG has none of the extra globals §9.3 promises.** `crypto` (`getRandomValues`, `randomUUID`), `structuredClone`, `TextEncoder`/`TextDecoder`, `URL` and `URLSearchParams` are all `undefined`. The runtime has to provide them, ideally inside the pre-initialized snapshot so they cost nothing per invocation. This is implementation work, not a spec change.

**F5. A component built by a standard toolchain can import `wasi:sockets`.** The QuickJS runtime component, built through Rust std and wasi-libc, imports `wasi:sockets/tcp` and `wasi:sockets/udp`, which Appendix D.2 does not permit, so under the spec it would fail to load. The Rust `lupe-mail` component did not import them. Appendix D.2 already admits `wasi:filesystem` "so that components built by standard toolchains load", with nothing behind it. *Amendment candidate (D.2): also admit `wasi:sockets/*` (including `network`, `instance-network` and `ip-name-lookup`), with no network instance and every operation refused. Without it, authors must run `wasi-virt` or strip imports. The worker's OS sandbox denies networking in any case (probe above).* This is security-relevant and needs Sol's review.

**F6. "Fail to create executable memory" is enforced at execution, not at mapping.** Under the hardened runtime and App Sandbox, `mprotect(RX)` on anonymous memory succeeds, but executing the page kills the process with SIGKILL (code-signing enforcement). RWX mappings and `MAP_JIT` (without `allow-jit`) are refused outright. The spec's security property holds, but §9.2's acceptance test should say "fail to *execute* code from memory it wrote". A test that only checks `mprotect` would wrongly report a failure. *Amendment candidate: wording of the §9.2 acceptance test.*

**F7. Dropping the bootstrap port does not close URL opening, the pasteboard or Darwin notifications.** Dropped after `main` (`task_set_special_port` plus clearing `bootstrap_port`), all three channels still work, probably because libxpc and notifyd keep connections made before `main`. A worker spawned with no bootstrap port at all dies at start, because App Sandbox initialization needs it. So neither form of the §19 item 3 mitigation works, and the residual risk the spec already accepts for v1 stays as written. *Amendment candidate (§9.2, §19 item 3): record that dropping the bootstrap port was evaluated in the M1 prototype and does not work; the remaining options are distinct signing identities per worker pool, or a supported per-process profile if Apple provides one.*

**F8. Worker memory fits the §9.2 ceiling model.** A worker's base footprint with code loaded is 2–13 MiB, depending on whether code is mapped or copied, and it doesn't grow across invocations.

**F9. Keychain isolation is not established by this spike.** A sandboxed worker read a legacy login-keychain item whose access list didn't name it (status 0, correct secret). This may be because the owner approved a macOS keychain prompt during the run (the Developer ID signing step was prompting at the time), so the result is not trusted. In any case, the spec's real case is different: bus keys live in the Data Protection keychain in an access group the worker isn't entitled to, and that needs the bus's provisioning profile. It stays an M1 acceptance item. The keychain probe is disabled in `run-probes.sh` so it can't trigger prompts.

**F10. Tooling notes for M1.** Wasmtime 51 needs rustc 1.97. Wasmtime 51 errors are `wasmtime::Error`, not `anyhow`. Component pre-initialization (`wasmtime-wizer` 51, `run_component`) needs `keep_init_func(true)`; otherwise the output references the removed `wizer-initialize` export and fails to load. rquickjs 0.15 has no public job runner, so the binding calls `JS_ExecutePendingJob` directly.

## Not covered (still M1 items)

- The latency measurement on the slowest supported hardware, and the cost of the bus↔worker channel (this spike measured inside the worker).
- The JavaScript compile fuel budget and the 30 s CPU backstop for compile workers.
- Whether the bus, signed by the same team, can clean the shared worker container without an App Data prompt. This needs the signed bus app, because the spike's harness runs from a terminal.
- The Data Protection keychain test (F9), and the time to deliver one event to 50 automations from cold.
- Installation binding (the challenge URL reaching a sandboxed app). This is the other macOS risk, outside this spike's scope.
