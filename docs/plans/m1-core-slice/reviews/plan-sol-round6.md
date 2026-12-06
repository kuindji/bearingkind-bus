**Changes required.** A rolled-back close can still route work to a dead connection, and a late load failure from an old version can suspend its replacement. The enqueue contract also leaves two paths where a hosted action can stay `Pending`.

I reviewed `0a144d2..04a154b` read-only and verified that it matches the supplied diff. I checked the TypeScript mode expressions in Node. No implementation suites ran.

## Round 5 dispositions

| Item | Status |
|---|---|
| R4-1 | Partly resolved. Storage errors propagate, but 07c’s activation and restart steps omit the `ListenerSuspended` result. See finding 1. |
| R4-2 | Partly resolved. `BEGIN IMMEDIATE` failures enter the retry path. `CompileDone` still lacks a guard for the outstanding attempt. See finding 5. |
| R4-3 | Partly resolved. The display comparison and `approvable` predicate agree. The normative allocation still gives two rules for counting grantees. See finding 8. |
| R4-5 | Partly resolved. The pool table is consistent, but the architecture’s breaker summary still contradicts it. See finding 9. |
| R4-8 | Resolved. |
| R4-10 | Resolved. |
| R4-11 | Resolved. |
| New 1 | Partly resolved. The actor retains closes, but the dead connection stays eligible until the retry commits. See findings 2–3. |
| New 2 | Partly resolved. The suspension path finalizes queued actions, but a late failure can apply it to the replacement version. See finding 4. |
| New 3 | Resolved. |
| New 4 | Partly resolved. The pending-reply case and the 07c transition are specified. The window after the reply is still uncovered. See finding 7. |
| New 5 | Partly resolved. The reordered test catches a slot that always leaks. It misses a slot cleared only when authorization runs. See finding 11. |

## Findings

1. **High. Activation and restart can strand a hosted action.** Activation still declares `TurnResult<()>`. Restart uses `enqueue_action(..)?` and discards the returned value. Both can commit a `Pending` execution when `ListenerSuspended(code)` means no work was queued. Match `Enqueued` in both paths and reuse one finalizer for the execution, pending action, and inbox. The global constraints name an activation test that Task 3 never lists. Add it and cover the restart branch too. [00:491](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/00-architecture.md:491), [07c:16](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07c-router-notify.md:16), [07c:193](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07c-router-notify.md:193), [07c:224](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07c-router-notify.md:224)

2. **High. A failed close leaves a dead session eligible for new delivery.** After rollback, 07a explicitly restores the connection’s serve flags and accepts other commands before the next tick. A wake in that interval can select the dead primary and commit a `Delivered` journal row for a send that cannot reach it. Mark the connection unavailable for routing as soon as its close reaches the actor. Keep the transactional cleanup retryable. Extend the 09 test with a fresh wake between the rollback and retry and assert that it reaches the surviving connection. [07a:457](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07a-router-consent.md:457), [07a:479](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07a-router-consent.md:479), [09:499](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/09-wake.md:499), [09:556](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/09-wake.md:556)

3. **Medium. A close retry can change a re-offer into an ack timeout.** A wake whose connection closes at 4.95 seconds qualifies for re-offer. If that close rolls back and retries at 5.05 seconds, 09 uses the retry time and finalizes it as `AckTimeout`. Keep the first close turn’s monotonic timestamp with the report and use it for the ack-deadline comparison. Check the 60-second window at the actual re-offer. Add a test that crosses the five-second boundary during the retry. [09:500](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/09-wake.md:500), [09:505](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/09-wake.md:505)

4. **High. An old worker’s `LoadFailed` can suspend the active replacement.** A v1 load can finish after v2 activates, including when v1’s `Ended` is retried after rollback. `fail_load` takes only the grantee and listener ID, and the store updates that key without a version check. If v2 reuses the listener ID, the old report suspends v2 and can fail its queued actions. Carry `InvocationRecord.version` into the suspension path and check it against the active version. Always finalize the reporting invocation’s own execution. [07b:138](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07b-router-dispatch.md:138), [07b:344](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07b-router-dispatch.md:344), [04:374](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/04-store.md:374)

5. **Medium. A failed `CompileDone` is still actionable after it commits.** The guard checks only whether the version is active or already bound. A failed compile leaves the active version unbound, so replaying its report runs `fail_load` again and can send another owner notice. Match a per-attempt ID against the staged outstanding job and consume that mark only on commit. Test replay of a failed report. In the superseded-version test, wait for v1’s report to be handled before asserting the absence of suspension and notices. Releasing the fake compile does not establish that the actor has processed its reply. [07b:132](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07b-router-dispatch.md:132), [07b:286](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07b-router-dispatch.md:286), [07b:386](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07b-router-dispatch.md:386)

6. **Medium. The compile report cannot pass every declared error to `fail_load`.** `CompileDone` carries `CompileError`, while `fail_load` requires `&LoadError`. `CpuBackstop`, `WallTimeout`, `NoCompileSlot`, and `Worker` have no `LoadError` to borrow. Define the conversion at the completion boundary or give `fail_load` a reason type that accepts both. Keep the typed `CodeTooLarge` reason and test a non-`Load` compile error. [00:377](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/00-architecture.md:377), [07b:135](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07b-router-dispatch.md:135), [07b:147](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07b-router-dispatch.md:147)

7. **Medium. Worker death after the admit reply still falls between states.** Once B has its ticket, the pending-reply row no longer applies. Until B’s `Invoke` is sent, the in-flight rows do not apply either. If A’s backstop fires there, the router already holds B’s execution as `Running`, but the pool has no specified result for B. Keep the pre-send state tied to the selected worker through the send boundary and define one terminal report if that worker is lost. Gate the worker tests on the admission and send boundaries so they exercise both cases. [06:75](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/06-worker.md:75), [06:88](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/06-worker.md:88), [06:210](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/06-worker.md:210), [07c:240](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07c-router-notify.md:240)

8. **Medium. The architecture can count a reapproving grantee twice.** One paragraph says `n` counts distinct grantees after removals. The next says to add existing grantees and approved rows. If a grantee reapproves its existing wake grant on a 20/hour entry, the second formula lowers its share to 10 even though it remains the only grantee. Use 07a’s distinct-grantee rule in both paragraphs. [00:599](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/00-architecture.md:599), [00:600](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/00-architecture.md:600), [07a:530](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07a-router-consent.md:530)

9. **Medium. The breaker summary can undercount simultaneous deadline failures.** The pool contract gives `OwnDeadline` to every invocation past its own cutoff plus grace. The worker-authority summary says invocations killed alongside an overdue one are collateral. If both are overdue at the kill, both should count when their cutoff was `ListenerDeadline`. Refer directly to the cause table and add a case with two overdue invocations. [00:354](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/00-architecture.md:354), [00:617](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/00-architecture.md:617), [06:209](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/06-worker.md:209)

10. **Medium. The moved Task 4 publish test asserts an ordering the actor does not guarantee.** `run_turn` runs post-commit effects before replying, and `Effect::Spawn` can start the fake invocation as soon as it runs. `publish_replies_before_delivery` can fail on a correct implementation because it asserts that the fake sees no invocation before the reply. Hold the listener at admission and assert that `publish` returns its event ID while the listener is still blocked. That tests the stated contract that publishing does not wait for listeners. [07a:158](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07a-router-consent.md:158), [07a:474](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07a-router-consent.md:474), [07b:241](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07b-router-dispatch.md:241), [07b:313](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/07b-router-dispatch.md:313)

11. **Low. The token-log test misses a denial slot cleared only by `authorize`.** The second wake passes authorization before reaching the key mismatch, so that implementation would pass the test. A subsequent step-0 refusal skips authorization and could still log the previous caller’s `unknown-entry`. Add a fresh masked denial followed by a token-bearing oversized payload and assert that its use record says `too-large`. [09:68](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/09-wake.md:68), [09:195](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/09-wake.md:195), [09:458](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/09-wake.md:458)

## Verdict per touched unit

“Can start now” means the brief is ready once its indexed prerequisites are merged. [Plan index:15](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice.md:15)

| Unit | Verdict |
|---|---|
| 00 Architecture | Needs changes first |
| 03 Manifest | Can start now |
| 05a Component runtime | Can start now |
| 05b JavaScript runtime | Can start now |
| 06 Worker | Needs changes first |
| 07a Router consent | Needs changes first |
| 07b Router dispatch | Needs changes first |
| 07c Router notifications | Needs changes first |
| 09 Wake | Needs changes first |
| 11 TypeScript SDK and E2E | Can start now |