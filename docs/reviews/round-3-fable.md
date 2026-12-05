Still on the review. I've read the full spec and the earlier rounds, and the report follows.

Section numbers follow the spec, where the worked example is §17 and v1 scope is §20. I found no blockers. I did not test any platform claim on a machine, so findings 2, 15 and 16 rest on my reading of the Apple APIs and need a prototype.

1. **Major · §5.1, §13.1, §13.7. Any loopback peer can detect and use an enrollment window.** The bus closes unpaired connections outside a window, so a process that polls the port learns when one opens. Another OS user or a bystander sandboxed app can then take the 3 attempts, hold the 8 unpaired connections, and put its own request under any name into the queue just when the owner expects one. Step 1 says other OS users cannot reach the queue, and during a window they can.
   **Fix:** the component puts the SHA-256 of its public key in the URL, `bearingkind-bus://enroll?key=…`, and the window admits only that key. Allow several key-bound windows at once, each good for one request. Keep unbound windows only for those the owner opens in the Owner UI, and say whether the 3-attempt cap applies to them.

2. **Major · §5.2, §5.3, §10.2, Appendix C. An unverified TCP participant can claim another installed app's bundle ID.** The bus looks that ID up in Launch Services and shows the victim's installation as the launch target, which makes the request look genuine. Once approved, the squatter owns the victim's topic namespace, so an automation written for `com.bearingkind.gmailtray/mail.received` receives its forged events. Separately, nothing requires approval when a later manifest changes `name`.
   **Fix:** for macOS participants with a launch target, take the display name and icon from the chosen installation, not from `pair`. Tie the connecting key to that installation by opening a one-time challenge URL with `NSWorkspace.open(_:withApplicationAt:)` and requiring it back over the TLS connection. Combined with a static signature check of the bundle, this may also answer §19 item 12. Treat a rename as a consent request.

3. **Major · §8.3, §8.4, §9.2. Compute-only handlers are not a confidentiality boundary.** §9.2 says data seen in a collect or pipe invocation cannot reach a dispatch invocation, and §8.3 calls hosted-only a boundary. But one listener's collect and dispatch contexts may run concurrently in one runtime under a shared 32 MiB limit. One context allocates and the other catches out-of-memory, which is a fast bit channel. Slower channels run through the per-grantee CPU budget with `Date.now()`, and through a deliberate worker crash. The dispatch side can then wake its own entry without a grant.
   **Fix:** drop the claim and describe compute-only as what makes cancellation safe. Have consent rows for `respond` and `transform` say the grantee can read and keep the listed fields. To harden it anyway, never run compute and act contexts of one grantee concurrently, account memory per context, and freeze the clock inside compute contexts.

4. **Major · §13.2, §4.3. The list of authenticated owner actions has gaps.** It omits approving a changed launch target (on Linux, a command line), approving a band or reordering listeners, raising limits and timeouts, resuming a suspended listener, clearing `suspendedByOwner`, enabling an automation and unmuting a notifier. A same-user session driving the Owner UI through Accessibility or X11 can do all of these, which §4.3 promises cannot happen.
   **Fix:** replace the list with a rule that every change widening what any grantee can do needs authentication, and narrowing changes do not. Limit passphrase attempts on headless nodes.

5. **Major · §5.1, §5.3, §5.4, §13.5. The spec does not cover key loss, restore or removal.**
   - **Key loss.** A reinstall, a keychain reset or a move to a new Mac loses component keys, and Secure Enclave keys never migrate while the consent store does. For an unverified participant, which is every Mac App Store app, the only path is removing the participant, which destroys its grants, placements and KV.
   - **Unregister.** `unregister` does not say whether the binding survives. If it does not, a different program can pair under the ID within 30 days and the owner review restores grants to it.
   - **Suspension.** The bus sets `suspendedByOwner` when it cannot resolve the installation, which can happen mid-update, and nothing clears it.

   **Fix:** add an owner-initiated, authenticated "replace key" on an existing participant that keeps its grants. Keep the binding for 30 days after `unregister` and restore only to the same binding identity or through that replace flow. Use a separate `unavailable` state that clears itself. Say what a restored consent store does when the node key is missing.

6. **Major · §6.5, §8.1, Appendix C. A subscription does not name the schema version its code was written for.** After a re-approval or an automatic carry-over, v1 listener code runs on v2 payloads. Carry-over is automatic when a view shrinks, so a removed field silently changes a filter. `if (payload.blocked) return;` passes everything once `blocked` is gone, and the listener wakes a paid agent.
   **Fix:** add `schemaVersions` (a list or range) to `Subscription`. Make the subscription inactive outside that range and show it in the Owner UI. Do not auto-carry a grant whose view lost a field while a subscription still depends on that version.

7. **Major · §6.5, §11.2, §11.5. Step 6 of the authorization procedure does not match what a grant records.**
   - **Hash and version.** Step 6 wants a grant for the exact schema version and view with a matching "view schema hash". `Grant` stores per-field hashes and no view hash. A carried-over grant has an older `schemaVersion` and possibly a longer field list, so it fails step 6 as written.
   - **Policy defaults.** The policy snapshot "with every default written out" contains bus maxima the owner can change (§8.5) and a strategy list a later bus version may extend. Changing a setting would then invalidate every grant.

   **Fix:** have carry-over write a new grant revision with the new version, the current field list and a link to the original approval. Have step 6 check that every current view field is in the grant with the same hash. Store defaults symbolically, for example `bus-max` and `all-compatible`.

8. **Minor · §11.5, §10.1, §5.1, §5.3. Error behaviour still reveals what exists.** Schema validation has no place in the §11.5 procedure. If it runs before step 6, as §10.1 reads, `invalid-payload` versus `not-granted` shows that a topic or entry exists and lets the caller probe its schema. Pairing leaks too, through the ID conflict, the name-uniqueness refusal and the discarded join.
   **Fix:** validate after step 6. Make those three pairing outcomes look like an ordinary decline to the component.

9. **Minor · §12.3, §8.6, §11.3, §9.6, §13.6. Nothing limits how often the bus itself interrupts the owner.** The repetition notice is once per trace and listener, and a participant can start a new looping trace on its own topic many times a minute without a `notify` grant. A declined request comes back with every manifest version, up to 10 an hour. Proposals from the watched directory and the CLI have no limit.
   **Fix:** give bus-originated notifications one budget, per cause and in total, with coalescing. Remember a decline per (grantee, capability, object, view) for 30 days whatever the manifest version. Rate-limit proposals.

10. **Minor · §8.5, §8.6, §7.1. The clock is unspecified and the circuit breaker never recovers on its own.** With a wall clock, laptop sleep fails every in-flight invocation at wake. Under CPU load, five 300 ms timeouts in a row are plausible, and the listener then stays suspended until the owner acts.
    **Fix:** use a monotonic clock that stops during sleep for deadlines and backoff, and the wall clock only for `expiresAt`. Say whether worker start-up counts against a deadline. After a cool-down, let one invocation through, and notify the owner only after repeated trips.

11. **Minor · §6.5, §11.3. Requiring an identical policy suspends grants that are unaffected.** Adding a view to `grantableViews` suspends every grant on the topic. §9.5 argues against exactly this kind of prompt. Related: a grantee holding `full` needs a new approval to subscribe to a narrower named view.
    **Fix:** list which policy fields matter for each capability and compare only those. Let a grant on `full` cover any named view of the same topic.

12. **Minor · §13.1, §4.2. Five fixed ports are easy to deny.** One sandboxed app with the server entitlement, or another OS user, can hold all five. Every Mac App Store participant is then cut off, and the owner cannot kill another user's process. The spec also sets no cap on pre-handshake TCP connections or handshake time.
    **Fix:** treat the range as a hint. When it is taken, bind an ephemeral port and return it to the app through a URL callback, since the handshake authenticates the bus anyway. Cap pending handshakes and time them out at 2 s.

13. **Minor · §10.2, §13.7. Wake limits let one waker starve the others, and launches have no backoff.** An entry's `maxPerHour` is shared, and the default 10 per minute per waker exceeds a typical 20 per hour. An app that crashes before `serve` is relaunched on every wake.
    **Fix:** give each waker a share of `maxPerHour`, or let the owner set a limit per grant. Stop launching after a few failed launch-and-connect waits and tell the owner.

14. **Minor · §8.2, §13.7. One busy topic can push other publishers' events out of a listener's queue.**
    - **Queue.** A listener has one queue for all topics and drops the oldest event. A topic may publish 20 events per second and a listener runs at most 10 per second, so a publisher at its permitted rate overflows the queue within two minutes.
    - **Unmetered work.** KV writes and API calls in general have no rate limit. Schema validation, up to 100 000 steps per event at 100 events per second, is charged to nobody.

    **Fix:** give each (listener, topic) a share of the queue and drop from the heaviest topic first. Align the two default rates. Rate-limit KV operations. Charge validation to the publisher's CPU budget.

15. **Minor · §9.2, §19. The `sandbox_init` claim is stronger than the API.** The documented call takes only Apple's named profiles. A custom deny-default profile uses the undocumented profile-string form, which browsers rely on and Apple does not support. The spec also does not say where JavaScript is parsed. QuickJS does not verify bytecode on load, so that matters.
    **Fix:** state the dependency plainly. Evaluate the named profile `kSBXProfilePureComputation` as a documented fallback, since the worker needs only its inherited channel. Require that parsing and bytecode loading happen only inside the grantee's worker, and that bytecode is never shared across grantees or engine builds.

16. **Minor · §5.2, §13.1, §13.3. The macOS server side needs details the spec leaves out.**
    - **TLS stack.** `LOCAL_PEERTOKEN` needs the raw socket descriptor, which Network.framework does not expose as far as I know. The bus would then need BSD sockets and its own TLS 1.3 stack with exporter support.
    - **Socket path.** The macOS Unix socket path is never given. SDKs need it, and it must fit the 104-byte `sun_path`.
    - **Verification.** The check should also require hardened runtime and library validation. Otherwise a signed binary that accepts injected libraries counts as verified.

    **Fix:** add all three to §5.2 and §13.1.

17. **Minor · §8.4, Appendix A. `PipeAbort` can be confused with a patch.** It is the plain object `{ abort: true, reason? }`, the same shape as a patch on a topic with fields `abort` and `reason`. The outcome of an abort on a topic without `pipe.allowAbort` is not stated.
    **Fix:** make the abort value and `UNCHANGED` opaque branded values. Say the step is `skipped-invalid`.

18. **Minor · §8.3. The size-limit text contradicts itself.** One sentence says a strategy's outcome never depends on size limits, and the next truncates `value` at 1 MiB. For `merge`, truncating in listener order drops the `last` band, whose answers should win.
    **Fix:** reword the first sentence. For `merge`, return no `value` with `complete: false`. Also say whether a `timeoutMs` above the maximum is clamped or rejected, and what happens to a collect or pipe when its caller disconnects.

19. **Minor · §12.2. A notification-action token can be reused for 24 hours.** It carries a new generation and `hops: 0`. A participant can attach it to every publish for a day, and the trace shows those events as caused by the owner's click.
    **Fix:** record the presenting participant on every use and show it in the trace view. Give action tokens a shorter life, for example one hour.

20. **Minor · §5.4, §9.5, B.4. Rollback and bundle retention are undefined.** Reinstalling an older app version registers a used label with its old hash, and its topics carry a `schemaVersion` below the highest seen. The spec does not say whether that works. `immutable-version` has two meanings and B.4 lists one. Nothing says old bundles are deleted, at 10 registers an hour and 4 MiB each.
    **Fix:** allow re-registering a previously recorded (label, hash) when each topic's version and schema hash match what the bus remembers. Split the error code. Keep only the active bundle.

21. **Minor · §5.1, §5.3. Join token entropy is not stated.** A program impersonating the bus receives the join proof and knows `E` and its own key, so it can brute-force a short token offline.
    **Fix:** require at least 128 random bits.

22. **Minor · §20. M1 is nearly the whole system.** The §17.1 path does not need the owner CLI, `bus/` topics, token key rotation, dispatch retries or per-field carry-over.
    **Fix:** move those to a later milestone. M1 can suspend every grant on any schema change. Remove what v1 never uses, namely `Grant.expiresAt` and the `export` and `import` request types.

23. **Minor · Appendix C, §6.4, §7.1, §10.4, §11.5, §15. Smaller gaps.**
    - `TopicPolicy` (with its dotted keys), `JsonSchema`, `Strategy` and `StrategyValue` are never defined.
    - "Conformance suite", "evaluation step" and "destination" (step 5) are used without definition.
    - The §7.1 example shows `verified: true` for GmailTray, which §5.2 makes unverified if it is a Mac App Store app.
    - `bus/loop.detected` names other participants' listeners, against goal 1, and the field's format is not given.
    - Nothing says what a click on a notification body does.
    - Nothing says when the bus rejects a module that lacks the handler for a subscribed topic's mode.
