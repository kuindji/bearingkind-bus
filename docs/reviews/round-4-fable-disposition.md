# Round 4, Fable: disposition

Reviewed Draft 1.1 (the first draft with the language-neutral listener runtime). 22 findings: 20 accepted, 2 accepted in part. Result: Draft 1.2.

- **1 (App Sandbox residuals).** Accepted. A sandboxed process can still open URLs, use the pasteboard and post Darwin notifications. §9.2 now lists these, the M1 test records them, the M1 prototype evaluates dropping the bootstrap port, and §19 item 3 tracks the open problem. The spec now says plainly that on macOS the OS layer does not stop exfiltration through these channels.
- **2 (WASI 0.3).** Accepted, verified: WASI 0.3 replaces `wasi:io` with component-model async types, so D.2 could not apply "in its 0.3 version". v1 hosts WASI 0.2.x components only, and 0.3 moved to §19. Extra exports such as `wasi:cli/run` are ignored.
- **3 (cold starts).** Accepted in part. The compiled-code cache is now a MUST and is filled at `register` or approval, so a cold start only starts a worker and loads cached code. The M1 measurement now includes a cold start (150 ms p95). The preparation phase that would pause the collect/pipe clock was not adopted: it would let caller latency exceed `timeoutMs`.
- **4 (worker memory).** Accepted. Per-worker footprint limits are 128 MiB, or 512 MiB for compile workers, with a 1 GiB total. Enforcement is a cgroup `memory.max` on Linux and `ri_phys_footprint` polling on macOS. Compiled code is capped at 16 MiB per module and 32 MiB per grantee.
- **5 (sleeping slot holders, CPU budget).** Accepted. A wait that would block traps at once. An exhausted CPU budget ends running invocations as timeouts. Slots are handed out round-robin across grantees.
- **6 (challenge not bound to TLS).** Accepted. `pairChallenge` now carries `HMAC-SHA-256(challenge, "challenge" ‖ E ‖ componentPublicKey)`, and apps ignore challenge URLs for pairings they did not start.
- **7 (machine-dependent compile limits).** Accepted. Components get structural limits. JavaScript compile and handler discovery run under a fixed fuel budget, which M1 calibrates and the conformance suite fixes. A 30 s CPU backstop kills the compile worker, `register` gives up after 60 s, and compile CPU is charged outside the invocation budget.
- **8 (failed static check).** Accepted. Such builds pair as unverified, with the reason shown. Static check results may be reused while path, cdhash and modification time are unchanged. Connection attempts are limited to 60/min per participant.
- **9 (cache persistence).** Accepted. Only fresh compile workers, which never see event data, produce cache entries.
- **10 (worker trusted for compute-only and trace).** Accepted. The bus tags host calls with invocation IDs, refuses `act` for compute invocations itself, and keeps trace context on its side. The residual case, where an exploited worker mis-attributes calls among its own concurrent invocations, is documented.
- **11 (zip hash).** Accepted. The bundle hash is now defined over sorted `[path, file hash]` pairs, and is used for both participants and automations.
- **12 (epoch deadline).** Accepted. Handlers see `remaining-ms` / `ctx.remainingMs()`, and B.3 notifications carry `timeoutMs`.
- **13 (KV in M1).** Accepted. The KV store moved to M1.
- **14 (handler discovery).** Accepted. The compile worker evaluates a JavaScript module once, with host calls refused, to record its handlers. `notify` with actions is refused for modules without an action handler. Each binding keeps its own compute-only behaviour: WIT calls fail with `not-permitted`, and in the JavaScript binding the methods are absent. The spec now states this explicitly.
- **15 (instance limits, stderr).** Accepted. Numbers are given for memories, core instances, table elements and stack. stdout and stderr go to `log`.
- **16 (grantableViews default).** Accepted. The default is now `full` plus every declared view.
- **17 (validation cost).** Accepted. Steps are weighted by work, with registration limits on `enum`/`const`. Validation is charged to the caller whose payload it is.
- **18 (handshake slots).** Accepted in part. TCP and Unix-socket handshake tables are separate. TCP handshakes time out after 500 ms, with random eviction when the table is full. Complete resistance to a local flood is not claimed.
- **19 (Flatpak directory).** Accepted. The directory is created by user `systemd-tmpfiles` and never removed. Apps started before installation must restart, and M3 tests it.
- **20 (provenance display).** Accepted. The organization name is shown for Developer ID builds and "Mac App Store, team <ID>" for Store builds, with a trust-on-first-use statement.
- **21 (listener failures invisible).** Accepted. Debug retention can be set per listener or automation, and `grants()`/`grantsChanged` report `ListenerStatus` for the participant's own listeners.
- **22 (editorial).** All seven applied.

Also fixed: `docs/reviews/review-prompt.md` pointed at §16 and §18 for the use case and v1 scope; they are §17 and §20.
