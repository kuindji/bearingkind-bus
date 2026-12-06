# Sol round 3: dispositions

Review: `plan-sol-round3.md` (gpt-6.2-sol, on the delta at `9ed5bba`). Claude checked every finding against the plan files and the spec. All 17 are accepted. The shared decisions are in 00 (marked "round 3 #n"), and the units follow them. Status of round-2 items Sol marked "partly resolved" is covered by the finding each one points to.

| # | Verdict | Decision (00 is normative) | Units |
|---|---|---|---|
| 1 | Real: `on_served`, `on_wake_final`, `reconcile_at_start` and others write but return `()`; 07a declared `WakePort::accept` as `Result<_, BusError>`. | Every hook that can write returns `TurnResult` (`on_ack`: `TurnResult<bool>`; `on_action_admit`: `TurnResult<Result<(), AdmitRefusal>>`). The first `Refusal`, including one from the `wake_finals` drain, aborts the turn. Test: a store failure injected between two writes of one hook rolls the turn back. | 07a, 07b, 07c, 08b, 09 |
| 2 | Real: `ShownHashes` omitted row state, and a missing target had no shape. | `ShownHashes` carry `state`; a missing target has `contractHash: null` and no view, contract or shares. The deciding turn compares hashes first (a mismatch is `stale`, never `not-permitted`), then re-checks membership, eligibility, coupling and completeness. Tests: a decline while group activation is compiling; a target removed after display. | 07a, 10b |
| 3 | Real: the allocation ignored grants that the same approval removes. | `wakeShares` and the commit both use the projected grant set: existing grants, plus approved rows, minus the grants the decision removes. Test: the replacement case (A's grant dropped, B added). | 07a |
| 4 | Real: `authorize` had no turn time, and the wake exception lacked the current request. | `Router::authorize(snapshot, caller, op, now_ms)`; `authorize` resolves the waker's current request before calling `wake_request_compatible(snapshot, grant, current_request)`. 09's API test re-approves the waker on v2 before its v1 call. `RouterCtx::authorize` returns `Denial` (`real`, `public`, `step`). | 07a, 07b, 09 |
| 5 | Real: actor queue time was subtracted twice. | `authority_until = min(ready_at + timeout, ctx.now + (expires_at_ms − ctx.now_ms))`. Test: an admit delayed in the actor still runs when enough real time is left. | 07b, 06 |
| 6 | Real: `Killed` lumped together different causes for every invocation in flight. | `Killed(KillReason::{OwnDeadline, Collateral, MemoryCeiling})`, reported per invocation by the pool; 00's `EndClass` table settles breaker counting. The third-trip test enqueues fresh work after the hold. | 06, 07b |
| 7 | Real: `ActionWork` missed `record_expires_at_ms` in 07c, and ending codes were missing for ordinary failures. | `ActionWork` takes `record_expires_at_ms` from the persisted record. One `EndClass` table in 00 fixes the class, breaker effect, outcome row, code and inbox column for every `InvocationEnd`. | 07b, 07c |
| 8 | Real: a repeat produced a fresh intent that never got a final. | `on_wake_started` is called only for a new wake (`!acc.repeated`). Tests: a repeat before and after the original's ack leaves one intent, and the execution ends. | 07b, 07c, 09 |
| 9 | Real: `on_served` did not check the hold, and restart granted a fresh 60 s. | `hold_until_ms` is persisted with the pending action and checked in the one offer path and at start; restart keeps the original boundary. Test: a late `serve` with ticks held fails. | 04, 07c |
| 10 | Real: hook order lost `ContractChanged`, and close re-offered a delivery already past its deadline. | 07a calls `on_contract_change` before the grant suspension it causes. On close, a delivery past its 5 s deadline finals `AckTimeout` and is not re-offered; a late ack is a no-op (B.2). Journal and key assertions on both paths. | 07a, 09 |
| 11 | Real: the final outcome appended a second node with the same ID. | 04's `trace_set_outcome(node_id, outcome)` updates the original node in place, at final and at reconciliation. Test: one node with its original metadata and the final outcome. | 04, 07b, 09, 11 |
| 12 | Real: the token TTL never reached `TraceState`, and the real denial code was masked before the log. | `TraceState::load_or_create(store, limits)` keeps both TTLs; `Denial.real` feeds `TokenUseResult::Refused`. Tests: a short-TTL token goes stale; a masked publish records the real code. | 07b, 07c, 10b |
| 13 | Real: the ancestor rule judged a symlink by its target. | Every component is checked by `lstat` from `/`, before `Create` makes anything; the only symlinks accepted are root-owned system aliases (`/tmp`, `/var`, `/etc`) in a root-owned directory not writable by others. The vector gains a negative case (a user-owned symlink to a root-owned sticky directory). 08a's amendment also edits §13.6. | 08a, 10b, 11 |
| 14 | Real: three slips. 02's applied list would drop 0005/0006; 03's amendment did not edit the spec, and its "nothing frozen" gate conflicts with 02's fixtures; a 16 MiB JS cap is not in the spec. | 02 adds 0004 to the existing list. 03 Task 0 edits Appendix B and the status line, and its gate covers 03's own fixtures. The code cap follows §9.2 exactly (`MAX_GRANTEE_CODE_BYTES`, spec-gaps #67), and `MAX_FRAME` is sized from it. Gap #38 now states the one-minute inclusive approximation. | 02, 03, 05a, 05b, 06, 07a |
| 15 | Real: decoding before the charge; the recorder ticket's cutoff was not stated. | `automation_test(&FilesParam, ..)` charges first, then calls `draft_bundle`. Recorder tickets use `Cutoff::ListenerDeadline`. | 10a, 10b |
| 16 | Real: six tests depend on later tasks. | Each check moves to the task that provides what it needs, or is reduced to what exists, as Sol proposed. | 07a, 07b, 08b, 09, 10b, 11 |
| 17 | Real: 09's acceptance missed `cargo xtask jsrt`; a restart assertion passes on an empty list; 10b gives a relative daemon path and a home without the binder's ancestor. | As Sol proposed. | 09, 10b |

## Round 4 (re-review of c450b09): dispositions

Review: `plan-sol-round4.md`. Findings 2, 4, 5, 8, 15 and 17 of round 3 are resolved; the rest are narrowed to the eleven findings below. Claude checked each against the files. All are accepted. 00 carries the shared decisions, marked "round 4 #n" where new.

| # | Decision | Units |
|---|---|---|
| 1 | Hooks never keep: any hook `Refusal` rolls back; only a command handler's own `Keep` commits. The router checks poison before every commit on every turn path. `log_node`, `set_outcome` and `log_token_use` return `Result` and are called with `?`; poison remains only for `authorize`'s denial node. | 07a, 07b, 07c, 09 |
| 2 | An `Ended` (or other pool or prepare report) whose turn rolls back is kept and re-run on the next tick until it commits; a repeat after the commit is a no-op by invocation ID. Test: a one-shot failure, then one outcome, a terminal action, and the freed slot taken. | 07a, 07b |
| 3 | The deciding turn compares against the current display value (all coupled rows approved), then refuses an incomplete coupled set by naming the missing rows. `n` counts distinct grantees after removals. | 07a |
| 4 | `AdmitRefusal::Expired(Cutoff)`. A record expiry goes to inbox `stale`; a listener-deadline expiry before sending goes to `failed-action` with `not-started`. For `StartFailed`, 07b queues the one owner notice and 07c adds none. | 06, 07b, 07c |
| 5 | One pool cause table: a protocol violation or an unexpected exit → `WorkerCrashed` for every invocation in flight; the others as 00 lists them. | 06 |
| 6 | The primary hold is monotonic while running; the persisted `hold_until_ms` is used only at restart, clamped to [0, 60 s]. Test: `jump_wall` backwards, then a late `serve` with ticks held. | 07c |
| 7 | `refused_real` removed everywhere. 07b owns the denial slot (`last_denial`) and 09's API `Wake` arm uses it. The test covers a step-10 refusal and a masked authorization refusal. | 09 |
| 8 | Same mode mask (`0o022`) in Rust and TS; `mkdir.mode` is an octal string; tier cases are filtered by socket, and every `dirCases` entry runs once in each language (no owner-only rerun). | 08a, 10b, 11 |
| 9 | 09's replaced-key tests move to the tasks that provide ack and hold. Re-offer tests close inside the 5 s ack window (as Sol's timings). 10b's `peer_info_is_own_process` asserts at the Task 1 connection boundary. | 09, 10b |
| 10 | The entry path is bounded at 65 535 bytes (03 refuses longer); frame tests serialize full frames at 32 MiB of code with a maximal entry; one typed code-size check. | 03, 05a, 06, 07a, 07b |
| 11 | The test assertions are fixed as Sol proposed (`fail_after_write` counts, a same-turn commit marker for `refuse_admit`, tick counts from an acknowledged hold, 07c's slot occupation, 11's pre-ack trace read, 07b's `Ok(())` comment). | 07a, 07b, 07c, 11 |

## Round 5 (re-review of 0a144d2): dispositions

Review: `plan-sol-round5.md`. Of round 4's findings, #4, #6, #7 and #9 are resolved; #1, #2, #3, #5, #8, #10 and #11 are narrowed; and there are six new items. Claude checked each one. All are accepted except the handoff item, which is covered by this session's final handoff commit.

| Item | Decision | Units |
|---|---|---|
| R4-1 | `Dispatch::enqueue_action` returns `TurnResult<()>`, called with `?` at activation and restart. 00 no longer says `on_tick` timers are infallible. | 07a, 07b, 07c |
| R4-2 | Every failed `Store::write`, including `BEGIN IMMEDIATE`, goes through the retention path. 07b defines the compile report (job identity grantee, version, code hash) and applies it only if that version is still active. | 07a, 07b |
| R4-3 | 00 says the deciding turn compares the **display** value. One predicate, `approvable`, covers coupled rows, including `SuspendedForReview`. | 07a |
| R4-5 | The pool summary in 00 now matches 06's table: `OwnDeadline` for each invocation past its own cutoff plus grace. The breaker effect comes only from the `EndClass` table. | 06 |
| R4-8 | TS precedence: `(mode & 0o777) === 0o700`, also in the key-file test. | 11 |
| R4-10 | The JS `entry` becomes an index into the bytecode map (`Option<u32>`). 03's 65 535-byte path rule is withdrawn: framing needs no new input limit, and no amendment is needed. | 03, 05a, 05b, 06 |
| R4-11 | `hold_ticks().await` in every recipe. Pre-send expiry tests use `admit_at`, read `Running`, then call `fake.end`. | 07b, 07c |
| New 1 | A connection close is kept and re-run until the session is gone, keyed by connection ID. Test: a one-shot failure in the close hook, then the session is removed and the delivery re-offered. | 07a, 09 |
| New 2 | Load-failure suspension finishes every queued `ActionWork` of the listener through `on_action_ended(LoadFailed, "load-failed")`, including a scheduler-side `CodeTooLarge`. Test: a cold-start code-cap failure with a persisted action. | 07b, 07c |
| New 3 | `AdmitRefusal::Unavailable` for a rolled-back admit turn: `failed-action` with `storage-unavailable`, not stale. | 06, 07b, 07c |
| New 4 | A waiter past readiness whose worker dies before `Invoke` ends once, when its admit reply arrives: `NotAdmitted(r)` or `Killed(Collateral)`. | 06, 07c |
| New 5 | 09's token-log test puts the masked denial first, then checks that the next step-10 refusal logs `invalid-payload`. | 09 |
| New 6 | Handoff: updated in this session's final commit. | — |

## Round 6 (re-review of 04a154b): dispositions

Review: `plan-sol-round6.md`. Of the round-5 items, R4-8, R4-10, R4-11 and New 3 are resolved; the others are narrowed to the eleven findings below. Claude checked each one, and all are accepted.

| # | Decision | Units |
|---|---|---|
| 1 | Activation and restart match `Enqueued`. `ListenerSuspended(code)` finishes the execution, pending action and inbox through one finalizer. Tests for activation and for restart. | 07c |
| 2 | A close marks the connection dead in memory before its turn runs, and the mark survives a rollback. Lookups skip dead connections. 09's test sends a fresh wake between the rollback and the retry, and it reaches the surviving connection. | 07a, 09 |
| 3 | The close report keeps the time it first arrived, and retries judge ack deadlines at that time; the 60 s window is checked at the re-offer. Test: a retry that crosses the 5 s boundary. | 07a, 09 |
| 4 | A load failure suspends the listener only if the reporting version is the active one. The reporting invocation's own execution is finished either way. | 07b, 04 (if a version-checked update is needed) |
| 5 | Compile reports carry a per-attempt ID that matches the staged outstanding job; the mark is consumed on commit. Test: replay of a failed report. The superseded-version test waits until the report has been handled. | 07b |
| 6 | `fail_load` takes `LoadFailure::{Load(LoadError), Compile(CompileError)}`. Test: a compile error that is not a `Load` error. | 07b |
| 7 | 06 ties the pre-send state to the selected worker until the `Invoke` frame is written. If the worker dies before that, the invocation ends `Killed(Collateral)` with no `Invoke`. The tests are gated on both boundaries. | 06, 07c |
| 8 | `n` counts distinct grantees in both paragraphs of 00. | — (00 only) |
| 9 | 00's breaker summary refers to the cause table. 06 adds a case with two overdue invocations. | 06 |
| 10 | `publish_replies_before_delivery` holds the listener at admission and asserts that the reply arrives while it is blocked. | 07b |
| 11 | 09's token-log test adds a masked denial, then a token-bearing oversized payload logged `too-large`. | 09 |

## Round 7 (re-review of b8b9872): dispositions

Review: `plan-sol-round7.md`. Round-6 items 1, 2, 8 and 11 are resolved. The others narrowed to the seven findings below. Claude checked each one, and all are accepted.

| # | Decision | Units |
|---|---|---|
| 1 | The version guard is stated wherever 00 describes load failures: the `EndClass` `LoadFailed` row and "Worker authority". 07b's classification summary names it too. In the stale-version test, A is held before admission, because the real pool reports a load failure there (06 step 3). | 00, 07b |
| 2 | There is one boundary between pre-send and in flight: the hand-off to the worker's writer, inside step 6's critical section. A frame handed off counts as sent, and `invokes_sent` counts hand-offs. If the write fails or the worker dies after the hand-off, the in-flight rows end the invocation once. "Written" was replaced by "handed to the writer" in 00 and in every 06 passage. The existing send gate sits before the hand-off, so it tests that boundary. | 00, 06 |
| 3 | 09's ack sweep skips deliveries on a dead connection (`is_dead(conn)`). The kept close owns those deliveries and judges their deadline at `closed_at`. 00 and 09 state that `info(conn)` still returns the record. The boundary test now also fails the first retry: no `AckTimeout` and no re-offer follow, then the next retry re-offers. | 00, 09 |
| 4 | `failed_compile_report_replay_is_noop` holds the compile until the event and `w` have both committed. Then it releases the compile and waits for the report. | 07b |
| 5 | Integration tests compare the stored reason with the inner error's `Display`. A unit test inside `router/invoke.rs` (`load_failure_display_is_inner`) checks the `LoadFailure` wrapper. | 07b |
| 6 | `publish_replies_before_delivery` wraps `publish` in a 2 s timeout. It uses FakeBackend's request and the absence of `fake.end` as its observables, not the Task 5 invocation record. | 07b |
| 7 | `backstop_kills_every_overdue_invocation_own_deadline` warms the worker before `t0` and waits for the three reports under one 5 s outer timeout. | 06 |
