# Spike: worker runtime latency and the macOS worker sandbox

Date: 2026-12-06. Code: `spikes/worker-runtime/` (throwaway). Spec baseline: Draft 2.2 (frozen).

The spike answers two M1 risks before any product code is written:

1. Can listeners run as WebAssembly components on Wasmtime's Pulley interpreter, with JavaScript through QuickJS-NG compiled to a component, within the §9.2 budgets? Those budgets are 20 ms (p95) from invocation start to the handler's first instruction in a running worker, and 150 ms from a cold start with cached compiled code. The answer settles the open owner question about running QuickJS natively.
2. Does a worker signed as the spec describes (hardened runtime, only `com.apple.security.app-sandbox`) hold the §9.2 acceptance properties? And does dropping the bootstrap port (§19 item 3) close the channels App Sandbox leaves open?

## Setup

- Apple M2 Max, macOS 27.2.1. The machine was under heavy load from other agents (load average 9–41 during the runs), so the absolute numbers vary between runs, and loaded runs are slower. This is not the "slowest supported hardware" that §9.2 asks for.
- Wasmtime 51.0.1 with `Config::target("pulley64")`, epoch interruption with a 1 ms ticker, a 512 KiB Wasm stack, a fresh `Store` and instance per invocation from an `InstancePre`, and store limits of 16 MiB memory, 4 memories, 16 instances and 20 000 table elements. Linked imports: the `bearingkind:bus` host (in-memory stubs) and `wasmtime-wasi` p2 with an empty `WasiCtx`.
- Guests: the §17.1 `lupe-mail` automation (1) as a Rust component (`wasm32-wasip2`, wit-bindgen 0.64; 97 KB, 239 KB of Pulley code), and (2) as JavaScript run by a QuickJS-NG runtime component (rquickjs 0.15, wasi-sdk 34; 1.4 MB, 3.1 MB of Pulley code, 3.8 MB after pre-initialization). The handler's first statement is a host call (`remaining-ms`), which the host timestamps as "first instruction".
- Worker binary: signed with the hardened runtime and exactly one entitlement, `com.apple.security.app-sandbox`, and an embedded Info.plist (`com.bearingkind.bus.spike.worker`). The signing identity was Developer ID first, then Apple Development for team 9SX8S58CA8, with identical results.
- Toolchain: Wasmtime 51 needs rustc 1.97, pinned in the spike's `rust-toolchain.toml`.

## Results: latency

Times are in ms. **Handler entry** runs from invocation start (before `Store` creation) to the handler's first statement, a `remaining-ms` call. No other host call sets the marker: neither the JS binding's set-up nor module evaluation calls `remaining-ms`. The interval therefore covers instantiation, bytecode load and module evaluation (JS), building `ctx`, decoding the envelope and calling into the handler. (The first version of this report stopped the JS timer at the first call of *any* import, which the binding makes while building `ctx`. Sol caught that, and the numbers below were re-measured.) **Cold** runs from just before the parent spawns the worker process to the same point, using a system-wide monotonic clock (`CLOCK_UPTIME_RAW`). Code comes from a file (`deserialize_file`) or, for the sandboxed worker, over stdin, which stands in for the bus channel. In the cold JS runs the whole 3.8 MB runtime travels over the pipe each time; in production it ships inside the signed worker. That makes these runs slower than production. On the other side, the spike skips the bus's cache lookup and integrity check, which makes them faster.

| Case | Handler entry p50 | p95 | Budget (p95) |
|---|---|---|---|
| Rust component, warm, sandboxed (n=1000) | 0.02 | 0.03–0.04 | 20 |
| JS, pre-initialized (Wizer), warm, sandboxed (2 runs, n=500) | 1.21–1.22 | 1.35–1.61 | 20 |
| JS, **no pre-initialization**, warm, unsandboxed, load average about 9 (2 runs, n=300) | 9.0–9.1 | 11.0–11.7 | 20 |
| JS, no pre-initialization, warm, load average 30–40, early marker (3 runs) | 9.0–9.3 | 18.7–39.5 | 20 |
| Rust component, cold, sandboxed (n=50) | 14.5 | 15.5 | 150 |
| JS, pre-initialized, cold, sandboxed (n=50) | 18.4 | 20.1 | 150 |

Earlier runs under heavier load (load average 30–40) gave a cold sandboxed p95 of 26 ms (Rust) and 35 ms (JS, early marker). Process start up to `main` takes 14–17 ms when sandboxed and 5–6 ms unsandboxed, so App Sandbox initialization costs about 10 ms.

Memory: the worker's physical footprint after a run of small sequential invocations stays flat across 1 000 of them (Rust: 2.0 → 2.7 MiB; JS: 2.3 → 3.0 MiB with code mapped from a file, 12.5 → 13.2 MiB with code copied in from stdin). Wasmtime returns each instance's linear memory when the store is dropped, as §9.2 assumes (`memory_init_cow(false)`).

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
| **Execute** code from a page it wrote (forked child: mmap RW, write `ret`, mprotect RX and icache flush all checked on the same page) | runs | **killed (SIGKILL)** | killed |
| `mmap` with `MAP_JIT` | allowed | **denied** (EINVAL) | denied |
| Spawned child (`/bin/cat`) reads bus storage | allowed | **denied** (child inherits sandbox) | denied |
| Open a URL through Launch Services (unregistered scheme; delivery to a receiver not tested) | reached LS | **reached LS** (-10814, no handler) | **reached LS** |
| General pasteboard: item count | allowed | **allowed** | **allowed** |
| Named pasteboard: one worker writes a sentinel, a **separate** worker reads it back | allowed | **allowed** (sentinel matched) | **allowed** (sentinel matched) |
| Darwin notification: unique name, readiness handshake, observed by another worker; no-post control observes nothing | allowed | **allowed** | **allowed** |
| Bootstrap port after dropping (`task_get_special_port` read-back) | n/a | n/a | cleared (2059 → 0) |
| Worker spawned with no bootstrap port at all | n/a | **dies at start (SIGABRT)** | n/a |
| Keychain | not established (below) | | |

A Pulley invocation of the Rust and the pre-initialized JS components completes inside the sandboxed, hardened worker. Pulley needs no executable memory.

## Findings

**F1. QuickJS-in-Wasm on Pulley looks feasible within the budgets, with a wide margin, when it is pre-initialized.** With the corrected marker, the sandboxed worker reached handler entry at 1.6 ms p95 warm (budget 20) and 20 ms p95 cold (budget 150). Sol's verdict, which I accept: this shows feasibility, not compliance. The §9.2 measurement on the slowest supported hardware, through the packaged worker and the real bus channel, decides it in M1. The native-QuickJS fallback stays in the spec until then, but there is no reason to plan for it.

**F2. Pre-initialization buys most of the margin, but this spike doesn't show it is mandatory.** Without it, warm handler entry was 11–12 ms p95 at moderate load and 19–40 ms under heavy load (the latter with the early marker). Plan pre-initialization for M1. The SHOULD stays a SHOULD until the M1 measurement compares both paths at the corrected endpoint. *Not an amendment now.*

**F3. A pre-initialized snapshot freezes QuickJS's secrets, not only `Math.random`.** With Wizer, every invocation returns the same `Math.random()` sequence (three invocations, three identical values). QuickJS-NG seeds `ctx->random_state` at context creation, and at runtime creation it also seeds the string hash key (`hash_key`, wyhash), the shape hash multipliers and the property hash seed (`quickjs.c` lines 2405–2411). A snapshot freezes all of them, together with every hash table built with them, for every invocation and every user of a bus release. A payload author who knows the release could then craft hash collisions, bounded by the invocation deadline and the grantee's CPU budget. Overwriting the keys after restore would corrupt existing tables. *Amendment candidate (§9.2 / D.3): a pre-initialized runtime MUST NOT carry secret or entropy-derived state in the snapshot. Either the snapshot is taken before the runtime is seeded, and seeding plus any hash-dependent set-up happens at restore time before module evaluation, or the restore step rebuilds the affected structures. `Math.random` and `crypto` draw from live `wasi:random`. The conformance suite checks, with controlled entropy, that the restore path ran.* The restore cost must then be included in the F1 measurement.

**F4. QuickJS-NG has none of the extra globals §9.3 promises.** `crypto` (`getRandomValues`, `randomUUID`), `structuredClone`, `TextEncoder`/`TextDecoder`, `URL` and `URLSearchParams` must be supplied by the runtime, ideally pre-initialized as far as F3 allows. This is implementation work, not a spec change.

**F5. The QuickJS runtime component imports `wasi:sockets`, which Appendix D.2 forbids.** Built through Rust std and wasi-libc, it imports `wasi:sockets/tcp` and `wasi:sockets/udp`; the Rust `lupe-mail` component doesn't. The spike's generic WASI linker accepted them, so the spike says nothing about a deny-all implementation. First fix our own artifact: remove or virtualize the unused imports in the shipped runtime, then record its exact import list. Whether third-party components need D.2 widened is a separate question. If they do, the amendment must name the exact interfaces and versions, link refusal implementations on both the compile and invocation paths, trap where a signature cannot express refusal, and test that no socket, network handle, DNS lookup or blocking poll can be obtained. *Not an amendment yet. Resolve for our own artifact in M1, and decide on widening D.2 only if real third-party components need it.*

**F6. Unsigned code is blocked when it runs, not when it is mapped.** Under the hardened runtime and App Sandbox, `mprotect(RX)` on anonymous memory succeeds. Executing that same page (after a checked mmap, write, mprotect and icache flush) kills the process with SIGKILL, consistent with code-signing enforcement. The unhardened baseline executes it. RWX mappings fail even in the baseline, and `MAP_JIT` fails with EINVAL; that error doesn't identify which policy refused it. *Amendment candidate (§9.2 acceptance test, macOS only): "fail to execute code from memory it wrote", in place of "fail creating executable memory". Linux keeps its stricter rule that the seccomp filter refuses executable mappings. The M1 test should also record the termination reason.*

**F7. Dropping the bootstrap port doesn't close the channels App Sandbox leaves open.** Once dropped and confirmed cleared (`task_get_special_port` reads back 0), a sandboxed worker can still write a sentinel to a named pasteboard that a separate worker reads back, post a Darwin notification another worker observes (a no-post control observes nothing), and reach Launch Services. Delivery of a URL to a receiving app was not tested. A worker spawned with no bootstrap port aborts at launch. That is consistent with App Sandbox initialization needing the port, but the crash report wasn't collected, so it isn't proof. *Amendment candidate (§9.2, §19 item 3): record that dropping the port after start was tested and doesn't close these channels, and keep the v1 residual risk as written. Distinct signing identities per worker pool would need their own evidence for each channel.*

**F8. Memory release looks right, but the spike's limit isn't the spec's.** The footprint stays flat across sequential invocations of a small fixture. That doesn't show the peak, the ceiling, or release after a large allocation. Sol found a real mismatch: Wasmtime's `StoreLimits::memory_size` applies to *each* linear memory, so with 4 memories allowed one invocation could reach 64 MiB, where §9.2 caps the *sum* at 16 MiB. M1 needs a custom `ResourceLimiter` that enforces the total on initial allocation and growth, and a measurement with touched pages and concurrent invocations.

**F9. Keychain isolation is inconclusive. The test is moved to M1 inside the provisioned bus.** A sandboxed worker read a login-keychain item created by the `security` tool, whose access list doesn't name the worker. It got the correct bytes with status 0 and authentication UI disabled, and did so twice, under both signing identities. But the owner saw a keychain prompt around both runs, so these terminal tests can't separate the sandbox's behaviour from item access lists and prompts. Terminal keychain probes are stopped for good, because they prompt the owner. What M1 must still show:
- The bus's own keys live in the Data Protection keychain in the bus's access group (§13.5). Test: the provisioned bus creates a unique item; check that the bus reads it, that the worker reads its own control item, and that the worker can't read the bus item with UI disabled. Each status is recorded, and a missing fixture counts as inconclusive.
- Until that test passes, assume App Sandbox does not protect legacy login-keychain items. Participant SDKs therefore don't keep component keys there with permissive access lists. The Swift SDK uses the Data Protection keychain (or the Secure Enclave); the TypeScript SDK uses `0600` files (§13.9).

**F10. Tooling notes for M1.** Wasmtime 51 needs rustc 1.97. Wasmtime 51 errors are `wasmtime::Error`, not `anyhow`. Component pre-initialization (`wasmtime-wizer` 51, `run_component`) needs `keep_init_func(true)`; otherwise the output references the removed `wizer-initialize` export and fails to load. rquickjs 0.15 has no public job runner, so the binding calls `JS_ExecutePendingJob` directly.

**F11. The spike's JS binding is a subset of §9.3, and its invocation end differs from the spec.** It has no rejection tracker, so a refused `ctx.wake` that is never awaited does not fail the invocation, which §9.3 requires. It drains the whole job queue before checking the handler's promise, so detached jobs can still run after the handler settles. `JSON.stringify` silently drops values §9.3 calls invalid (function-valued properties). `__makeCtx` is a global that module code can call or replace. There is no bundle-local import resolver and no `kv.compareAndSet`. M1's binding needs a defined end-of-invocation checkpoint, rejection tracking, private handler and factory references, and a strict serializer, each with a test.

**F12. The epoch ticker drifts under load.** It sleeps 1 ms and adds one tick, so a late wake-up stretches deadlines. Stock synchronous WASI `poll` can also block in the host, outside epoch checks. M1: advance the epoch from elapsed monotonic time, link fail-fast waits (§9.2), test a busy guest and a stalled host call against the absolute deadline and the 500 ms kill backstop, and record per-invocation CPU time for the §13.7 budget.

## Review

Sol (gpt-6.2-sol) reviewed the spike code and the first version of this report (14 findings). Every finding was checked and accepted. Changes made in response:

- The timing marker now fires only on `remaining-ms`, and the JS numbers were re-measured (Sol 1).
- F1 is reworded as feasibility, with the decision left to M1 on the slowest hardware (Sol 1, 2; verdict).
- F2 is no longer an amendment (Sol 3).
- F3 now covers QuickJS-NG's hash secrets (Sol 6, checked in `quickjs.c`).
- F5 is narrowed: fix our own artifact first (Sol 7).
- F6: the exec probe checks every setup step on the same page and flushes the icache (Sol 8).
- F7: bootstrap read-back, a cross-worker pasteboard sentinel, a unique notification name with a handshake and a no-post control (Sol 9, 10).
- F8: the memory-limit mismatch is added (Sol 13).
- F9 stays inconclusive (Sol 11). A re-run reproduced the read, but the owner again saw a keychain prompt, so the test moves to the provisioned bus in M1.
- F11 and F12 are new (Sol 4, 5, 14).
- Sol 12's point that a setup failure can look like a denial is now covered: the baseline column proves the loopback listener accepts connections and the fixture file can be read. File and TCP probes still don't separate error kinds beyond the OS error text.

## Not covered (still M1 items)

- The latency measurement on the slowest supported hardware, and the cost of the bus↔worker channel (this spike measured inside the worker).
- The JavaScript compile fuel budget and the 30 s CPU backstop for compile workers.
- Whether the bus, signed by the same team, can clean the shared worker container without an App Data prompt. This needs the signed bus app, because the spike's harness runs from a terminal.
- The Data Protection keychain test (F9), and the time to deliver one event to 50 automations from cold.
- Installation binding (the challenge URL reaching a sandboxed app). This is the other macOS risk, outside this spike's scope.
