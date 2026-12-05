Writing up the review now. I read Draft 1.7 in full and checked rounds 1 to 5 to avoid repeats. No blockers; six majors, three of them on the owner-wiring path.

1. **Major · §4.3, §13.5, §9.4, §10.4, §12.4, §13.6. On macOS the bus keeps sandboxed apps' data in plaintext where any unsandboxed process can read it.**
   - Problem: §4.3 says unsandboxed same-user code "can already read the user's files, attach to processes and replace the bus binary". On macOS 13 and later that is false for the data at stake: other apps' containers sit behind the App Data prompt that §9.2 itself cites, hardened-runtime processes refuse debugger attachment, and App Management guards installed bundles. GmailTray's mail is in a protected container, but its KV subject index (§17.2), notification bodies and `data`, and retained payloads lie unencrypted in `~/Library/Application Support/bearingkind-bus`, and §13.6 lets `bkbus` read traces with no owner presence.
   - Fix: Encrypt KV, the inbox, action records and retained payload-like content at rest on macOS, as §13.5 already does on Linux, with a key in the bus's keychain access group. Require owner presence for any `bkbus` read that returns payload-like content. Rewrite the §4.3 premise per platform.

2. **Major · §5.2, §5.3, §10.1. A sandboxed app skips installation binding by declaring no launch target.**
   - Problem: Installation binding runs only for a participant that declares a macOS launch target, and an unverified participant "MAY use any participant ID not already bound". A Store app can pair over TCP as `com.bearingkind.gmailtray`, with the name "GmailTray" from its own `pair`, before the real app is paired. The real app's later pairing then looks like a decline, and automations that check only `source.participant`, as §17.1 does, trust the impostor.
   - Fix: Require installation binding for every primary component that pairs over macOS loopback TCP, with bundle ID equal to participant ID, whether or not it wants to be woken. `launch` then only decides whether the bus may start it. Components without a bundle keep pairing as joins or over the Unix socket.

3. **Major · §11.3, §9.6, §17.4. The 30-day decline memory breaks the propose, decline, fix, propose loop.**
   - Problem: A declined request is remembered per (grantee, capability, object, view) "whatever the manifest version", and automations are grantees. If the owner declines `starred-to-task` because the code was wrong, the corrected revision asks for the same rows and the bus will not offer them for 30 days. Nothing says what `bkbus automation status` reports then.
   - Fix: Apply the memory to participant manifests only. For automations, a decline discards that content hash, and a proposal with a different hash is shown again under the existing 10-per-hour limit. Add an explicit "don't show proposals for this ID" choice.

4. **Major · §8.6, D.1, §17.1, §20. "Refused downstream" is defined only for JavaScript.**
   - Problem: The rule is "an uncaught refusal of one of its own calls". A component returns `result<_, string>`, so the bus sees an error string and cannot tell a refusal from a bug. The Rust `lupe-mail` returns `e.code` as that string, which nothing says the bus parses, so the two M1 fixtures trip the breaker differently when Taskflow is switched off.
   - Fix: Decide it on the host side for both bindings. A failed invocation whose last `act` call was refused with one of the listed codes is refused downstream. Add a conformance case that runs both fixtures against a disabled target.

5. **Major · §10.1, §17.4 step 5, Appendix C. Wake entries have no version, so re-approval puts old code on a new contract.**
   - Problem: §17.4 says an app may move an "entry to a new schema version", but `WakeEntry` has none. After a contract change the grant is suspended; once the owner re-approves it, the unchanged automation sends old-shape payloads, each wake fails with `invalid-payload`, and that counts towards the breaker. Subscriptions got `schemaVersions` to prevent exactly this.
   - Fix: Let a `wake` request name the contract it was written for, by entry schema hash or an entry version number, and put that value in the catalogue. A request that does not match the active contract is inactive and needs a revision, not a re-approval. Correct the wording in §17.4.

6. **Major · §4.3, §13.2. The headless passphrase stops proving owner presence after its first use.**
   - Problem: §4.3 promises that a manipulated same-user agent session cannot drive the owner channel. On a headless node the owner types a static passphrase into a terminal that such a session can observe, through a `bkbus` shim on `PATH`, the pty, or ptrace. After one capture it can approve its own proposals. §13.2 admits this for X11 and not here.
   - Fix: State that owner presence on headless nodes is best effort against same-UID code. Describe the setup that does hold: agents run under a different UID, and the bus offers them a second socket limited to catalogue, dry run and propose, so §17.4 still works.

7. **Minor · §13.7, §9.2, §8.2. The CPU budget contradicts the invocation rate, and running out kills handlers mid-run.**
   - Problem: M1 allows 20 ms at p95 before a handler's first instruction. At the permitted 10 events per second that overhead alone is 2 s per 10 s, the whole grantee budget, and all of a participant's listeners share it. When it runs out "running invocations end", possibly between two `act` calls, and the spec does not say whether that dispatch event is retried or lost; how validation in the bus process is metered is also undefined.
   - Fix: Exhaustion should only stop new invocations from starting; running ones finish within their own deadline. Set the default from the M1 measurement so it fits the invocation limit. Meter validation by evaluation steps.

8. **Minor · §10.1 to §10.3, §13.7, §17.4. Entry owners cannot limit who may be granted a wake, and `maxPerHour` has no ceiling.**
   - Problem: Topics have `triggerableBy`, but any entry can be granted to anyone, including `agent.run`, which amounts to running code as the owner. `maxPerHour` is self-declared with no maximum and self-wakes need no grant, so an app can have the bus relaunch it with `activates: true` on every event it observes, and a self-wake loop that drops its trace token runs at the publish rate indefinitely with no notice to the owner.
   - Fix: Add `wakeableBy: "self" | "automations" | "granted"` to `WakeEntry`. Set a bus maximum for `maxPerHour` and a per-participant cap on launches per hour. Show "may start itself, may come to the front" at pairing. Describe `activates: false` as a request on macOS too, since §17.4's consent row promises "without taking focus" and a launched app can still activate itself.

9. **Minor · §1, §10.2, §13.9, Appendix C `Launch`. Scripts and non-bundle programs on macOS have no way in.**
   - Problem: The spec names scripts as participants throughout, but v1 ships only Swift and TypeScript SDKs, and a macOS participant without an app bundle "cannot be woken while not running". Linux has `command` and `systemdUnit` targets. If Taskflow is a Node daemon and not a bundle named `dev.taskflow`, the M1 path fails whenever it is not already running.
   - Fix: Add macOS `launchdLabel` and `command` targets under the same "runs on the host" approval as Linux. Ship a small generic client with the bus, for example `bkbus-client publish` and `bkbus-client serve <entry> -- <command>`, with its own pairing.

10. **Minor · §13.2, §5.4, §9.6, §13.6. What the owner CLI may do without the Owner UI is stated two ways.**
    - Problem: §13.2 says every CLI change takes effect only after Owner UI approval. §5.4, §9.6 and §13.6 let the CLI suspend participants, switch automations off and pause. If narrowing is direct, a manipulated session can delete automations with their KV and revoke grants.
    - Fix: List the CLI verbs. Reversible narrowing such as pause, disable and mute applies at once. Destructive narrowing such as delete, revoke and unregister is a proposal.

11. **Minor · §13.6, Appendix E. The catalogue is all-or-nothing and can run to megabytes.**
    - Problem: It returns every participant with schemas fully resolved, examples, all grants and all automation manifests in one document. On a node with a dozen apps that will not fit an agent's context, and every `doc` and example in it is text another app wrote.
    - Fix: Add a summary form with IDs, names, modes and `doc` only, plus `--participant`, `--topic` and `--entry` selectors. Cap example size, for example at 4 KiB. Strip control and bidi characters from catalogue strings as §5.3 does for screens.

12. **Minor · §6.2, §9.6, §17. An automation cannot ask for fewer fields than a publisher's view.**
    - Problem: Views are declared by publishers who know nothing about consumers, and many will declare none. `starred-to-task` uses two fields and also gets `fromAddress`; `review-ready` takes `full`. Agent-written glue will routinely show "reads all fields" on consent screens.
    - Fix: Let a subscription carry `fields`, a subset of its view. The bus projects to it and records it in the grant. A subset is never wider than the view, so policy needs no change.

13. **Minor · §9.6, §8.3. Owner glue cannot ask another app anything.**
    - Problem: A provider can already expose a query as a collect topic with `triggerableBy: granted` and answer it from its own hosted listener. Hosted code may only `publish`, so an automation's inputs are the event and its own KV. "When mail arrives, look the sender up in Contacts, then create a task" cannot be written.
    - Fix: After M4, consider `collect` in the `act` interface for dispatch and action handlers, bounded by `remaining-ms`. Responders are compute-only, so it cannot recurse. If the answer is no, say so in §2.2 so apps know to put lookup data in their events.

14. **Minor · §5.2, §5.3, B.4. A failed re-check of an installation has two specified outcomes.**
    - Problem: On each TCP connection the bus re-checks the installation. A failure could be `identity-mismatch`, which refuses one connection, or a "change of verification status", which suspends every grant of and on the participant. A bundle caught mid-update can fail once.
    - Fix: Refuse the connection with `identity-mismatch` and mark the participant unavailable. Treat it as a status change only when the installation validates with a different identity, or still fails after a retry period.

15. **Minor · §8.2, §10.2, D.1. A retried invocation repeats its `publish` and `notify` calls.**
    - Problem: Wakes have default idempotency keys. A retry of a timed-out dispatch handler publishes its events and posts its notifications again, with new IDs.
    - Fix: Give `publish` and `notify` the same default key (causing node, listener, call ordinal) for the event's retry sequence.

16. **Minor · §8.6, §10.2, §13.7. Wiring that hits a limit loses work quietly, and limit state may not survive a restart.**
    - Problem: Star 40 mails against a 30-per-hour share and ten tasks never exist; the only sign is a counter in the Owner UI. The spec persists the passphrase lockout but says nothing about hourly windows, idempotency keys or held wakes, so the "true maximum" on a consent screen may reset when the bus restarts.
    - Fix: Notify the owner, inside the interruption budget, the first time each day an automation is refused downstream. Persist hourly windows and idempotency keys, and say that held wakes are lost on restart.

17. **Minor · §10.4, §12.3, §13.7. Participant notifications have no node-wide budget.**
    - Problem: 10 per minute per notifier is 600 an hour from one automation, and the shared interruption budget covers only the bus's own notifications. Nothing says what happens if the owner denies the bus notification permission on macOS.
    - Fix: Lower the default to a small burst plus an hourly figure, add a node-wide cap that coalesces into the inbox, and name the inbox as the fallback when permission is denied.

18. **Minor · §6.5, §7.1. The view-hash exception is visible to the listener.**
    - Problem: §6.5 says the listener "cannot tell the difference", but `envelope.schemaVersion` carries the new number, and code that checks it breaks.
    - Fix: Say that `schemaVersion` may be any version whose view schema matches a declared one, and have `bkbus guide` and the SDK docs warn against branching on it.

19. **Minor · §9.3, D.2. Listeners cannot know the owner's local time.**
    - Problem: With no environment and no time-zone interface, `Date` runs in UTC. §9.4's own example, "do not disturb until 18:00", cannot be evaluated by the listener it is written for.
    - Fix: Add `local-utc-offset-minutes` and the IANA zone name to `compute`, or state that listener clocks are UTC and apps must store instants.

20. **Minor · §5.1, §13.7. Later enroll URLs can evict the real nonce.**
    - Problem: A key-bound window keeps "the 3 most recent" nonces. A port squatter learns the component's key from the probe and can open three more URLs before `pair`, so no proof matches. The fallback, an unbound window, has no proof at all, even for an app that can open URLs.
    - Fix: Freeze a window's nonces when the bound key's connection is accepted. Let an enroll URL with a nonce attach to an open unbound window.

21. **Minor · §20 M3. Linux desktop pieces are in no milestone.**
    - Problem: M3 lists transport, Flatpak identity, launch targets, the worker sandbox and the headless CLI. The Linux Owner UI, polkit, the notification service, Secret Service storage encryption and cgroup limits appear nowhere, though "every v1 feature belongs to exactly one".
    - Fix: Add them to M3, or state that v1 Linux is headless only.

22. **Minor · small contradictions and gaps.**
    - Appendix C says `launch` "must equal the launch target approved at pairing"; §10.1 installs a differing manifest and refuses wakes, and names no error code for those wakes. Fix: align the comment with §10.1 and name the code.
    - §6.5 lets a `full` grant cover any named view; §11.5 step 6 requires the subscription's view in `grantableViews`. A publisher that lists only `full` makes the two disagree. Fix: say which rule wins.
    - §8.1's "a subscription that is new … needs owner approval of its placement" does not say it covers collect and pipe only, while §9.5 lets new dispatch subscriptions under an existing grant through. Fix: scope the sentence.
    - `AutomationManifest` has no format version, yet unknown fields are rejected and `bkbus automation export` writes files meant to outlive a bus version. Fix: add `manifestVersion`.
    - C.1's `task.update` "reports a conflict", but a wake has no return path. In §17.1 an Approve on a stale revision fails with nothing shown to the owner. Fix: show a wake's `ack(outcome: "error")` as a failed action in the inbox.
    - §13.3 leaves certificate contents open, and §13.9 does not say how the TypeScript SDK reaches the keychain or Secret Service. Fix: state that peers ignore names and validity dates and compare only the key, and specify the TypeScript key store.
