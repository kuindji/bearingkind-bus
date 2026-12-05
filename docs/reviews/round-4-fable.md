1. **Major · §9.2. App Sandbox is not "no ambient capabilities", and the acceptance test misses what it still allows.** A worker whose engine has been exploited can still open any URL through Launch Services with no entitlement. That covers `https://attacker/?d=…` in the default browser, `bearingkind-bus://enroll`, and other apps' URL schemes. It can also read and write the general pasteboard and post or observe Darwin notifications, which gives a cross-grantee channel that does not need the shared container. The test only checks sockets, files, the keychain and executable memory.
   *Fix:* list these residual capabilities in §9.2 and §19 item 3, and add to the M1 test that the worker cannot open a URL, reach the pasteboard, or signal another worker. Have the M1 prototype evaluate dropping the worker's bootstrap port after sandbox initialisation and before any listener code loads; I have not verified that this works. If nothing closes them, say plainly that on macOS the OS layer protects bus storage and keys but not against exfiltration.

2. **Major · §9.2, D.2, §19 item 2. The WASI 0.3 claim is wrong and contradicts §19.** WASI 0.3 has no `wasi:io` package. Streams and polling become component-model `stream`/`future` types and async functions, so the D.2 table cannot be read "in its 0.3 version". A component built against 0.3 also needs the host to implement the async ABI, which §19 item 2(b) lists as open.
   *Fix:* make v1 accept `bearingkind:bus@1` plus the listed WASI 0.2.x interfaces only, linked semver-compatibly, with the minimum patch version stated. Move 0.3 entirely to §19. Also say whether extra exports such as `wasi:cli/run` are ignored or rejected.

3. **Major · §8.5, §9.2, §17.2, §17.3. Cold starts eat the collect and pipe deadline, and they are the common case.** Workers exit after 60 s idle, the compiled-code cache is only a MAY, and worker start plus module load (up to 2 s CPU) count against the overall deadline. The §17.2 collect with `timeoutMs: 500` will often return `timedOut`. The §17.3 pipe will skip the tracking-stripping step on the first mail after a pause, with no warning.
   *Fix:* split acceptance into a bounded preparation phase (start workers and load modules for all positions, for example at most 2 s, reported as `overloaded` or a new status if it is exceeded) and start the overall clock after it. Make the compiled-code cache a MUST. Add cold worker start to the M1 latency measurement, which today covers only the time from invocation start to first instruction.

4. **Major · §9.2, §13.7, §4.2 item 3. Nothing bounds a worker process's memory.** The 16 MiB limit covers linear memory of running instances only. Compilation of a hostile 4 MiB module, compiled code held in memory, tables, per-instance engine overhead and load-time instances are all unbounded. 32 workers can therefore exhaust the machine, which the threat model puts in scope.
   *Fix:* add a per-worker footprint limit and a node-wide one. On Linux use a cgroup `memory.max` or `RLIMIT_AS` with small Wasmtime reservations. On macOS have the bus poll the worker's physical footprint and kill it past the limit. Count the kill as a load failure for the module being compiled. Cap compiled-code size per module and in total, including what a worker may hand to the cache.

5. **Major · §13.7, D.2, §8.2. A listener can hold a slot for its whole deadline at zero CPU cost.** D.2 lets a component block on a clock pollable until the deadline, so the CPU budget never bites. Eight grantees with four slots each can keep all 32 node slots asleep and still return success, so the circuit breaker never trips. Two further gaps: the spec does not say whether the CPU budget stops invocations that are already running or only delays new ones, and it does not say which waiter gets a freed slot.
   *Fix:* make any blocking wait trap at once, since a listener has no I/O to wait for; `monotonic-clock` reads stay allowed. Charge CPU continuously and, when a grantee's budget runs out, end its running invocations as timeouts. Hand out free slots round-robin across grantees.

6. **Major · §5.2 step 4, §5.1. The installation challenge is not bound to the TLS session.** A relay sitting between a genuinely pairing app and the bus can forward the echoed challenge. Installation binding then passes for the relay's key, and the "verified" label rests only on the owner comparing six digits in two windows.
   *Fix:* have the app return `HMAC-SHA-256(challenge, "challenge" ‖ E ‖ componentPublicKey)` in `pairChallenge` rather than the challenge itself, as the join proof already does. The relay never sees the challenge, so the bus rejects it without the owner's help. Also state that an app MUST ignore challenge URLs whose `pairingId` it did not start.

7. **Major · §9.2, §13.7, §5.4. Compile limits in CPU seconds make `register` machine-dependent.** The same bundle can register on a fast Mac and fail with `invalid-bundle` on a slow or throttled one, or pass at `register` and be suspended later. The 200 ms JavaScript limit applies to QuickJS running inside Pulley, which may cap module size far below the 4 MiB bundle limit; I have not measured this. The spec does not say how long `register` may block for a bundle of many modules, or whose CPU budget compilation uses.
   *Fix:* use deterministic limits. For components, limit module bytes, function count and function body size. For JavaScript, use Wasmtime fuel for the compile instance. Keep CPU time only as a backstop that kills the worker. State a maximum `register` duration, and that compilation is charged to the registering grantee outside the 2 s per 10 s invocation budget.

8. **Minor · §5.2. A failed static signature check has no defined outcome, and running it "on every later TCP connection" is costly.** The spec does not say whether an Apple Development, TestFlight, ad hoc or library-validation-disabled build that answers the challenge pairs as unverified or is refused. Every developer hits this on day one. A full `SecStaticCode` validation of a large bundle on each connection also takes seconds, and there is no reconnect rate limit.
   *Fix:* say that a build which answers the challenge but fails the requirement pairs as unverified, with the reason shown. Cache the static result keyed by bundle path and the main executable's cdhash and modification time. Add a per-participant connection-attempt rate limit to §13.7.

9. **Minor · §9.2. The compiled-code cache turns a transient worker compromise into a persistent one.** A payload-driven exploit of an automation's worker ends when the worker exits, unless the worker has handed poisoned compiled code to the bus. That code then runs on every later start under the automation's grants, although the owner approved a different content hash.
   *Fix:* compile in a separate, fresh worker process that receives only module bytes and never event data, and accept cache entries only from it.

10. **Minor · §9.2, §12.1. The worker enforces compute-only and trace attribution, and the worker is the less trusted side.** An exploited worker can issue `act` calls during a collect, or attribute a call to another in-flight invocation with a fresher trace context, such as a notification action with `hops: 0`.
    *Fix:* tag every host call with its invocation ID on the bus–worker channel. Have the bus refuse `act` for collect and pipe invocations and take trace context from its own record of the invocation.

11. **Minor · §5.4, §9.5, §9.6. `SHA-256(bundle)` over zip bytes is not a content hash.** Re-zipping identical files changes it, which gives `immutable-version` for an unchanged label. The directory-watched and UI-edited automations have no zip at all. For automations the formula also hashes `automation.json` twice, since it sits inside the bundle.
    *Fix:* define the bundle hash as SHA-256 over the JCS array of `[path, SHA-256(file)]` pairs sorted by path, and use it everywhere. That also gives the "changed files" list the audit log promises.

12. **Minor · §8.5, §9.3, B.3, D.1. Deadlines are exposed as Unix-epoch milliseconds but enforced on a monotonic clock that stops during sleep.** After a sleep or a clock change the value a handler reads is wrong. B.3 never gives the unit or clock of its `deadline: number` fields.
    *Fix:* expose remaining milliseconds: `remaining-ms: func() -> u32`, `ctx.remainingMs()`, and `timeoutMs` in B.3 notifications.

13. **Minor · §20, D.1. M1 ships the listener interface, which includes KV, but the KV store is in M2.** An implementer cannot tell what `kv-get` and `kv-set` do in M1, and M1 automations have no way to de-duplicate.
    *Fix:* move automation KV to M1, or state that in M1 every KV call returns a named error.

14. **Minor · Appendix A, §9.2, D.3, §10.4. Handler discovery is underspecified at three points.**
    - Reporting a JavaScript module's handlers needs its top-level code to run at load, which §9.2 describes as compile only, and the export shape can differ between runs.
    - `notify` with `actions` from a module that has no action handler is accepted, and the owner's click then fails.
    - D.3 says `act` methods are "absent" in compute contexts, while §9.3 says they fail with `not-permitted`.

    *Fix:* evaluate the module once at load under invocation limits with `act` refused, and record the handler set. Refuse `notify` with actions when the module has no action handler. Pick one behaviour for compute contexts; a thrown `BusError` is the more useful.

15. **Minor · §9.2, D.2. Several instance limits have no numbers, and discarding stderr hides every panic.** "Tables and nested instances are bounded" gives no values, and Wasm stack depth is not mentioned. A Rust panic message or Go runtime error goes to stderr and vanishes.
    *Fix:* give defaults for table elements, core instances, memories and stack. Route stderr, capped at the `log` limits, into `log` at level `error`.

16. **Minor · §6.3. The `grantableViews` default pushes grantees to ask for everything.** A publisher that declares views but omits `grantableViews` makes only `full` requestable, so the narrower view it defined is refused with `policy-forbids`.
    *Fix:* default to every declared view plus `full`, or reject a topic that declares views without an explicit `grantableViews`.

17. **Minor · §6.4, §13.7. The 100 000-step bound does not bound validation cost.** One step of `uniqueItems`, or of `enum` or `const` with large values, can cost far more than one step of `type`. An `items: { enum: [thousands of values] }` schema over a long array stays under the step limit and still burns CPU in the bus process. "Charged to the publisher" is also undefined for wake payloads and for `trigger` grantees on shared topics, where one party writes the schema and another the payload.
    *Fix:* weight steps by work done (enum members compared, items hashed, pattern bytes scanned). Charge validation to the caller, and bound the schema author's share with registration-time limits on enum size.

18. **Minor · §13.7, §4.2 item 5. Another OS user can hold all 32 pending-handshake slots.** Opening a fresh TCP connection every 2 s locks sandboxed participants out for as long as the attacker keeps it up.
    *Fix:* when the table is full, drop the oldest pending handshake and admit the new one. Cut the loopback handshake timeout to about 250 ms.

19. **Minor · §13.1. The Flatpak socket grant only works if the directory exists when the app starts.** Flatpak skips `--filesystem=xdg-run/bearingkind-bus-api` when the path is missing. If the bus ever recreates the directory, running sandboxes keep the old mount.
    *Fix:* create the directory at login before the graphical session, never remove it while running, and document that an app started before the bus was installed needs a restart. Add both cases to the M3 Flatpak test.

20. **Minor · §5.2, §5.3. "Vendor provenance" does not say what the owner sees.** A Developer ID signature carries the organisation name. A Mac App Store signature carries only a team ID, which means nothing to a person. Anyone with a Developer ID can sign an app with another vendor's identifier and be "verified" on first use.
    *Fix:* show the certificate's organisation name next to the team ID for Developer ID builds, and show "Mac App Store, team <ID>" for Store builds. Say in §5.2 that verification is trust on first use of a team, and does not prove the team is the expected vendor.

21. **Minor · §12.4, §13.4. Listener failures are invisible to the people who must fix them.** `log` output and error messages are dropped unless the owner enables per-topic retention, which does not cover notification-action handlers. A participant has no API for its own listeners' state (suspended, breaker tripped, module failed to load).
    *Fix:* make debug retention selectable per listener or automation. Add listener status to `grants()` and `grantsChanged`, limited to the participant's own listeners.

22. **Minor · editorial and small gaps.**
    - Appendix A cites "§11.5 step 5" for destination; it is step 6.
    - The §13.4 method table omits `schemaVersion` from `publish`, `collect` and `pipe`, which B.2 requires.
    - An automation's listener ID, used in `chain` (§12.1) and action records (§10.4), is never defined; say it is the automation ID.
    - §9.6 does not name the error a hosted `publish` to a collect or pipe topic returns.
    - §10.2 does not say whether a 60 s wait for an already-running app that never serves the entry counts towards the three-launch back-off.
    - §11.3 consent rows for `wake` should show `activates`, which is already part of the entry contract.
    - §8.5 repeats the sentence about worker start and module load inside the "Clocks" paragraph.
