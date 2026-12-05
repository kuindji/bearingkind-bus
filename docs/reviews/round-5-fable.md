Review of Draft 1.4, read in full, with the round 1–4 reports checked to avoid repeats. No blockers; six majors, four of them on the owner-wiring path.

1. **Major · §5.1 step 7, §13.1. A sandboxed app can pose as the bus at first pairing.**
   - Problem: Before pairing, a component accepts any key on ports 47823–47827, and its only protection is the owner noticing that the real Owner UI shows no matching request. A Store app that registers `bearingkind-bus://`, listens in the range and draws a look-alike window gets its key pinned, most easily on a Mac where the bus is not installed yet. It then receives everything the victim publishes and can drive the victim's wake entries.
   - Fix: Mirror installation binding in the other direction.
     - The SDK resolves the handler of `bearingkind-bus://` with `NSWorkspace.urlForApplication(toOpen:)` and checks it statically against the bus's code requirement, shipped in the SDK and overridable by the developer.
     - It opens the enroll URL in that installation with a fresh 32-byte secret.
     - It shows a pairing code only after the bus returns `HMAC(secret, "bus" ‖ E ‖ busPublicKey)` over TLS.
     - Add a sandboxed Store build doing this to the M1 acceptance cases.

2. **Major · §6.5, §9.6, §17.4 step 5. Any publisher version bump silently stops owner automations.**
   - Problem: Every change needs a new `schemaVersion`, including a `doc` typo or a new optional field. A subscription pinned to `schemaVersions: [1]` then goes inactive, and un-pinning it is an automation change that needs a diff and OS authentication. With several automations per app, each app update costs a round of re-approvals and the wiring stops with no notification. §9.5 warns against exactly this click-through habit.
   - Fix:
     - Keep a subscription active while the derived view schema hash of its view is unchanged between a declared version and the active one. The listener cannot observe any difference in that case.
     - When the hash did change, let the grant re-approval row extend the automation's `schemaVersions` on the same screen.
     - Post one owner notification per publisher update listing the automations that stopped.

3. **Major · §8.6, §9.3, §10.4, §17. A refused `wake` inside a handler counts as the listener's failure.**
   - Problem: Every example awaits `ctx.wake` without catching. If the target is switched off, over its hourly limit, not running, or its grant is suspended, the handler throws and the invocation "ended in error". Five such events trip the breaker, and three trips suspend the automation until the owner authenticates. In `review-ready`, a refused wake in `notificationAction` consumes the owner's click with no retry and no feedback.
   - Fix:
     - Classify an invocation whose error is an uncaught `bus-error` with code `rate-limited`, `overloaded`, `participant-disabled`, `not-running`, `bus-paused`, `hop-limit` or `not-granted` as "refused downstream". Record it and do not count it towards the breaker.
     - Keep a failed hosted action visible in the inbox as failed, and let the owner run it again until the record expires.
     - Show a per-automation count of refused calls in the Owner UI and in `busctl`.

4. **Major · §9.2, §13.7. The worker memory model fits about 13 active grantees, and each automation is a grantee.**
   - Problem: A worker reserves 32 MiB + code + 4 × 20 MiB, about 112 MiB, so the 1.5 GiB cap holds 13 workers, or 4 while two compile workers run. The stated limit of 32 workers cannot be reached. One `mail.received` fanning out to 20 automations queues behind worker eviction and cold starts. An agent looping on dry runs takes a 512 MiB compile reservation each time and evicts production workers.
   - Fix:
     - Size the reservation by the slots a grantee can use. A dispatch-only automation needs one, plus one for actions.
     - Give dry runs their own small budget outside the production reservation.
     - Make the limits agree with each other.
     - Add an M1 measurement of one event delivered to 50 automations.

5. **Major · §13.6, §20 M1. The catalogue and dry-run interfaces are named but not defined.**
   - Problem: M1 ships them with §17.4 as a fixture, yet no catalogue schema or `--event` file format exists. It is unclear whether the event file is a payload or an envelope, which topic it belongs to when an automation has several subscriptions, and what `source` is. "Must validate against the schema and the subscription's view" is ambiguous, because a full example payload fails a view schema that has `additionalProperties: false`.
   - Fix: Add an appendix with a versioned `Catalogue` type and a `DryRunInput` of `{ topic, payload, source? }`. The bus validates the payload against the topic schema, projects it to the view and synthesizes the envelope, with `source` defaulting to the publisher. Add three commands:
     - `busctl automation check <dir>` lints a manifest against the catalogue: topic exists, view grantable, entry exists.
     - `busctl automation status <id>` reports proposal state and recent outcomes.
     - `busctl guide --json` returns the manifest format, binding types and limits, so an agent with no prior knowledge can write an automation.
   - Also list inactive participants, flagged as such, and show the proposing process on the approval screen.

6. **Major · §13.7, §10.2, §17.1, §17.4. A waker's share of `maxPerHour` shrinks silently and contradicts the examples.**
   - Problem: The share is `floor(maxPerHour / n)` with the participant counted in `n`. §17.4's row "at most 30 per hour" is really 15, and each §17.1 automation gets 6 runs per hour of `agent.run`, not 20. Approving one more automation on the same entry lowers every existing share without telling the owner.
   - Fix: Record the per-grant limit in the grant at approval and show it on the row. When a new grant would change existing shares, show the new numbers on that consent screen. Count the participant in `n` only if it has listeners that wake the entry. Put the effective limit in the catalogue and correct §17.

7. **Minor · §9.6. The state of an automation while a revision waits for approval is undefined.**
   - Problem: The spec does not say whether the approved version keeps running, or what happens to KV, placement and pending action records when the revision is approved or declined.
   - Fix: State that the approved version keeps running until the owner decides, and that KV and placement are kept. §10.4 already makes pending actions of the old hash stale, so say that on the diff screen.

8. **Minor · §13.7. Rate limits have no algorithm.**
   - Problem: "10 events/s" and `maxPerHour` do not say fixed window, sliding window or token bucket, or what burst is allowed. A mail client syncing 200 messages at launch gets `rate-limited`, and §13.8 forbids queueing indefinitely.
   - Fix: Specify token buckets with a burst size per limit, and return `retryAfterMs` in `error.data`.

9. **Minor · §8.2, §10.2, B.3. Wakes have no stable identity across retries, and the wake message disagrees with itself.**
   - Problem: A retried dispatch invocation repeats its `wake` with a new `wakeId`, so the recipient cannot de-duplicate. §10.2 says a wake carries `trace`, but B.3 `wake` has only `traceToken`.
   - Fix: Add an optional `idempotencyKey` to `wake`, defaulting to the causing event ID plus the entry. The bus drops repeats for the event's lifetime and passes the key to the recipient. Make §10.2 and B.3 agree.

10. **Minor · §11.2, §11.4. Grant expiry exists as a field only.**
    - Problem: `expiresAt` is checked in §11.4 and §11.5, but nothing says who sets it or what happens when it passes.
    - Fix: State that the owner may set an expiry on a consent row, that expiry behaves like revocation under §11.6, and that the Owner UI lists upcoming expiries. Otherwise drop the field from v1.

11. **Minor · §20, §5.2, §16. M1 depends on App Review, and its split with M2 contradicts itself.**
    - Problem: M1 lists "catalogue, dry run and proposals" while M2 lists "the rest of the owner CLI (proposal mode)". M1 acceptance needs a released Store build, because the spec treats TestFlight builds as unverified, so App Review can block the milestone. Whether Apple accepts a Store app that hands a code bundle to an outside runtime, which M2 needs, is untested.
    - Fix: Name the M2 CLI items exactly. Submit the Store test app at the start of M1, with a listener bundle inside, and record the review outcome. Consider moving component (`.wasm`) automations, the Rust crate and token-based joins to M2 so that M1 is only the §17.1 and §17.4 paths in JavaScript.

12. **Minor · §12.2, §12.3, B.4. "A token never makes an operation fail" conflicts with `hop-limit`.**
    - Problem: A valid token at the hop limit makes a publish fail, so a shell holding a deep `BUS_TRACE_TOKEN` fails every `tasktray` command for up to 24 hours.
    - Fix: Reword to "an invalid, expired or unverifiable token never fails an operation". Have SDKs report `hop-limit` as a distinct, documented error telling the user to unset the variable.

13. **Minor · §5.3, §9.6, §10.4. Automation names escape the display-name rules.**
    - Problem: Uniqueness, confusable folding and the refused system names apply to participant names only. An agent-proposed automation can be named "GmailTray" or "System", and the name appears in notification attribution.
    - Fix: Apply the same rules to automation names, checked against both participants and other automations.

14. **Minor · §6.2, §6.5, §10.1. `examples` sit outside every hash that consent relies on.**
    - Problem: They are not listed as immutable within a version and are not in `docHash` or the entry contract. Whether a participant can change them without a new version is undefined, and they are the text an owner's agent reads most closely.
    - Fix: Make them immutable per version and part of the manifest content hash only. Say explicitly that changing them never suspends a grant. Show changed examples in the audit log.

15. **Minor · §13.6. `busctl` is already systemd's D-Bus tool on every Linux system M3 targets.**
    - Problem: The working name collides with `/usr/bin/busctl`.
    - Fix: Pick another working name now, since §17.4 and the M1 fixtures use it.

16. **Minor · §8.4. A pipe step cannot remove an optional field.**
    - Problem: A patch can only replace a field, or set it to `null` where the schema allows null. An optional field of type string therefore stays in the payload once present.
    - Fix: Add an explicit removal form, for example `remove(list<string>)` beside `patch` in `step-output`, valid only for fields of the view that are not `required`.
