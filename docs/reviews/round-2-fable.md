Section numbers below follow the spec itself. Its worked example is §17 and v1 scope is §20, not §16 and §18 as the review prompt says.

1. **Blocker · §5.1, §13.1, §13.3. Pairing never authenticates the bus to the component.** An unpaired component accepts any key on any of the five ports, and only the bus side gets owner confirmation. Another OS user, or a sandboxed app that can listen on loopback, can take a free port in the range, answer `pair`, send `paired {approved: true}`, get pinned as the bus, and then receive `register` and every publish. The spec also does not say what a component does when two ports answer.
   **Fix:** have the Owner UI display a one-time code that the owner types into the app or CLI, and run it through a PAKE (CPace or SPAKE2) bound to the TLS exporter and both public keys. At minimum, forbid the component from pinning or sending anything after `pair` until the owner confirms on the component side as well.

2. **Blocker · §5.1, §13.3. A relay can grind the 6-digit code.** The TLS 1.3 exporter secret is fixed by the transcript up to the server's Finished, and the server side chooses all of that after seeing ClientHello. A relay completes its session with the bus, learns that code, then tries ServerHello randoms offline against the waiting component until the codes match. That is about 10^6 tries of one ECDSA signature plus a few HMACs, which takes seconds.
   **Fix:** the PAKE from finding 1. Otherwise add commit-then-reveal nonces (component commits, bus sends its nonce, component reveals) and derive the code from the exporter, both nonces and both public keys.

3. **Major · §9.5, §5.4, Appendix C. Code-update rules contradict each other.** For unverified participants "the old version keeps running" until confirmed, yet installation "switches listeners to the new code in one transaction". For verified participants, `transform` and `wake` grants wait "as above" while `observe` grants rebind, which implies two bundle versions live at once. Every Mac App Store app is unverified, so each app update leaves the new binary publishing against the old registered schemas until the owner visits the Owner UI.
   **Fix:**
   - Define an active and a pending manifest version, with exactly one active.
   - Activate the new version atomically, with the grants that need confirmation suspended.
   - Identify a manifest version by the content hash of manifest plus bundle, and make an identical `register` a no-op outside the rate limit.
   - Reconsider bundle confirmation for unverified participants when requests are unchanged. The app's own code changes without confirmation and reads the same data through connected listeners and KV, so the prompt protects nothing and trains the owner to click through.

4. **Major · §5.1, §10.1, §11.3. Approval of a first `register` is undefined.** §5.1 says manifest contents are "approved as consent requests (§11.3)", but §11.3 covers only capability requests and says consent is asked "at pairing", before any manifest exists. §10.1 says wake entry contracts are approved "as part of the manifest", and no such screen is specified. An implementer cannot tell whether topics, hosted listeners on own topics, or an entry with `activates: true` need approval.
   **Fix:** add a manifest approval step that lists what the owner sees, state which parts apply without approval, and correct §11.3.

5. **Major · §12.3, §17. The repetition rule treats fan-out as a loop.** It counts invocations per listener per (`traceId`, `generation`) regardless of depth. In §17, an agent session that creates five tasks, or changes task status five times, gets the fifth `agent-tasks` or `review-ready` invocation refused. The dropped event may be the one that should post the review notification.
   **Fix:** count a listener's repeats along the causal chain. Carry a per-listener counter or ancestor list in the trace context and token, which the hop limit bounds at 16. Notify the owner once per (trace, listener).

6. **Major · §12.2, B.4. An expired trace token fails the operation.** Tokens live 24 hours and travel in `BUS_TRACE_TOKEN`, which persists in shells, tmux servers and long agent sessions. After a day every `tasktray` publish from such a session fails with `invalid-trace-token`.
   **Fix:** accept an authentic but expired token, start a new trace, and record a "stale parent" link. State what a forged token does. Require SDKs never to fail a publish because of a token.

7. **Major · §4.3, §13.2, §13.6. The threat model excludes the product's most likely adversary.** The §17 agents are unsandboxed same-user processes that read untrusted mail. One can drive `busctl` through a pty and approve its own grants, because the CLI it controls is what checks "interactive confirmation". OS authentication is only "where available".
   **Fix:**
   - Name agent sessions in §4 as part of the excluded class.
   - Make OS user authentication a MUST on macOS for every owner-CLI change.
   - On nodes with a GUI, let the CLI only queue proposals for the Owner UI.
   - On headless nodes, require an owner passphrase that the bus verifies.

8. **Major · §9.2. The macOS worker does not deliver the stated isolation.**
   - All worker processes share one bundle ID and so one read/write container. A compromised worker gets persistence across invocations and a channel to other grantees' workers, contrary to "only that grantee's own data".
   - As far as I know, App Sandbox lets a process fork and exec system binaries inside the same sandbox. If so, the M1 test "fail spawning processes" cannot pass with only the app-sandbox entitlement. Verify this before fixing the design.
   - A sandboxed process can still query the login keychain and raise an access prompt for the bus's items.

   **Fix:** have the worker apply a deny-default profile at start with `sandbox_init`, as browser renderers do. It is deprecated but works for notarized apps. The profile should deny file writes, process creation and all but the minimum Mach lookups. Put bus keys in the data protection keychain under an access group the worker lacks. Add cross-worker checks to the acceptance test.

9. **Major · §13.7, §8.5, §9.2. There is no fairness between grantees.** The 64 in-flight slots are global. One participant with 32 listeners that busy-loop for 5 s on its own 100 events/s topic holds half of them and 32 cores indefinitely, and two such participants stall delivery. The spec also leaves open:
   - whether waiting for a slot counts against a deadline;
   - how many worker processes may exist (up to 400 grantees);
   - what stops a worker stuck in a native call that the QuickJS interrupt handler never reaches.

   **Fix:** add a per-grantee concurrency cap and CPU budget, start deadlines at invocation start with a separate bounded wait, define worker idle exit and a maximum count, and kill the process at deadline plus a grace period.

10. **Major · §5.3. A join does not involve the participant being joined.** Any program can ask to join an unverified participant, and one owner approval hands it all of that participant's grants, KV and namespace. A new pairing, by contrast, starts with nothing. The `components` key in the manifest does not help, since any joiner can claim it.
    **Fix:** require the primary component to authorise the join. It can call an API method naming the joiner's key fingerprint, or issue a one-time join code from its settings screen. The owner still approves.

11. **Major · §20, §17, §5.2. Milestones and scope do not line up with the use case.**
    - The milestones never place participant-shipped bundles, connected listeners, KV, views and schema versioning, `bus/` topics or the SDK.
    - §17 uses only automations and dispatch, so M1 could omit bundles and all of §9.5.
    - Two of the §17 participants are sandboxed Mac apps. If they are native, M1 needs a Swift client, which §20 excludes.
    - No example exercises collect or pipe.
    - `transform` is closed to every Mac App Store app without a stated reason, although a hosted step's code is hash-pinned whether or not the participant is verified.

    **Fix:** assign every feature to a milestone and state the M1 participants' language. Add a worked collect example and a worked pipe example, or move pipe out of v1. Justify the `transform` restriction or allow it for hosted steps.

12. **Minor · §11.5, B.4, §11.3. Error codes reveal what is installed.** The procedure checks "actors active" and "object exists" before the grant. A participant with no grant can therefore tell `unknown-topic`, `participant-disabled`, `policy-forbids` and `not-granted` apart, and can see which of its requests stay pending because the topic is missing. §15 calls this information sensitive.
    **Fix:** return `not-granted` for every failure when the caller neither owns the object nor holds a grant on it, and do not separate "object missing" from "awaiting owner" in `pending`.

13. **Minor · §8.3, §8.4. Collect and pipe details are left to guesswork.**
    - "Reserves budget by position" is undefined once more than 16 listeners answer. Fix: buffer answers, then walk them in listener order up to 1 MiB.
    - `index` is stable across calls while the listener set is unchanged, so "for this call only" is false.
    - The spec does not say whether `concat` and `all` values must satisfy array constraints in the result schema.
    - The overall timeout when the caller omits `timeoutMs` is undefined.

14. **Minor · §13.7, §8.2. Rate limits and acknowledgements have gaps.** A topic may carry 1 200 events/min while a listener may be invoked 600 times/min, and the spec does not say whether the excess is delayed or dropped when there is no caller to refuse. It also does not say whether a connected listener's `ack` means "received" or "processed". That decides whether an app can do real work on a dispatch event.
    **Fix:** throttle by delaying within the queue. Define `ack` as receipt.

15. **Minor · §12.4, §10.4. Retention has holes.**
    - Exception messages, `ack.error` and `aborted.reason` can quote payloads, yet they count as "outcomes" kept for 7 days.
    - The notification inbox stores titles, bodies and `data` with no retention rule.
    - A participant with five busy topics can evict the whole trace log in minutes.
    - There is no record of consent changes.

    **Fix:** treat error strings and inbox content like payloads, add a per-participant cap, and keep a separate audit log for pairings, grants and refusals.

16. **Minor · §5.1, §13.1. Pairing and discovery can be denied cheaply.**
    - A local process can hold all five ports before the bus restarts.
    - Any app, or a web page through a link, can open `bearingkind-bus://enroll` and use up the 3 attempts and the 20/hour budget.
    - "Remembered by public key and participant ID" either locks out the real app for 30 days or does nothing, depending on how it is read.
    - The lifetime of a pairing request against the 2-minute window and the connection is undefined.
    - Unpaired connections may send 8 MiB messages.

    **Fix:** alert the owner when the range is occupied. Exempt windows opened from the Owner UI from the budgets. Remember declines by key only. Tie the request to the open connection. Cap messages before pairing at a few KiB.

17. **Minor · §6.4, Appendix C, §10.1. The topic root rule forbids `$ref`, but every example schema is a root `$ref`.**
    **Fix:** say that a root consisting only of a `$ref` into the bundle is resolved first and the rule applies to the result.

18. **Minor · §7.1, §12.1, Appendix A, §14. `generation` is missing from the envelope.** It is absent from the envelope example, the listener types and the export envelope. §14.4 says trace context crosses nodes "unchanged" while §14.2 drops `causedBy`.
    **Fix:** add `generation` wherever trace context is serialised and reword §14.4.

19. **Minor · §9.2, §8.5. Module initialisation is budgeted as if it ran once.** A fresh context per invocation means top-level module code runs on every invocation, but the 200 ms load budget reads as a one-time cost.
    **Fix:** state that the budget applies per invocation and whether it counts against collect and pipe overall deadlines.

20. **Minor · §8.6, §8.4. A refusal can abort a pipe.** Rate-limit and repetition refusals appear as `skipped-error`. Under `pipe.onStepFailure: abort` that stops the pipe for something that is not the step's fault.
    **Fix:** exempt refusals from the abort rule and give them their own step status.

21. **Minor · §5.2, §7.1. "Verified" is underdefined.**
    - On macOS, reading the team ID string is not enough. Define it as satisfying a code requirement anchored at Apple with that team ID and signing identifier.
    - On Linux, `SO_PEERPIDFD` needs kernel 6.5. State that older kernels yield unverified participants.
    - The spec does not say whether automations count as verified, either for `source.verified` or for holding `transform`.

22. **Minor · Appendix C, §10.4, §11.3. Self-declared strings reach consent screens and notifications unchecked.** `name`, `reason` and `doc` have no uniqueness rule, and `reason` and `doc` have no length limit. A participant can call itself "GmailTray" or "System".
    **Fix:** require names unique after case and confusable folding, reserve bus-like names, show the participant ID beside the name, cap lengths, and render as plain text with control and bidi characters stripped.

23. **Minor · Appendix C, §5.4, §6.5, §8.1. Smaller inconsistencies.**
    - `Manifest.component` is redundant now that only the primary may register.
    - A participant's subscription needs a duplicate entry in `requests`, while automations derive it. Derive it in both.
    - The initial value of `enabledByParticipant` is not stated.
    - `unregister` irreversibly deletes other grantees' grants. Keep them suspended for a grace period.
    - Grant carry-over is a MAY. Make it a MUST so consent behaviour is deterministic.

24. **Minor · §14, §11.1, §20. v1 behaviour for bridge fields is not stated.**
    **Fix:** say that v1 rejects `export` and `import` requests and treats `exportable: true` as inert.
