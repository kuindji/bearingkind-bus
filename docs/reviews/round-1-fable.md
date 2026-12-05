**1. [blocker] §5.1, §5.2, §12.2 — "Verified" is not tied to the claimed participant ID.**
A validly signed app with bundle ID `com.evil.x` can register as `com.bearingkind.gmailtray` and appear "verified". Nothing says what happens when a different identity later registers an existing ID, so listeners granted on that topic could silently start receiving an impostor's events.
**Fix:** On macOS require the participant ID to equal the signing identifier (or a manifest-listed identifier under the same team ID). Bind the topic namespace to that identity, reject re-registration from any other identity, and show the team ID on consent screens. State what an unverified ID is bound to, and never let it take over a verified ID.

**2. [blocker] §12.1, §12.2 — The loopback TCP endpoint cannot authenticate clients as written.**
An unprivileged process has no audit-token API for TCP peers. Scanning the process table for the socket owner is racy, defeated by fork-and-exec fd sharing, and cannot inspect other OS users' processes. "Proceed as unverified" therefore admits any process of any user on the machine, which contradicts "not multi-user".
**Fix:** Reject TCP peers that cannot be resolved to a single process of the same UID. Treat that resolution as a hint only, and base TCP identity on an owner-approved pairing (short code shown in both the app and the Owner UI) that issues a per-participant key kept in the app's keychain.

**3. [blocker] §12.1 — Participants cannot find or authenticate the bus over TCP.**
A sandboxed app cannot read a port file in the bus's per-user directory. Bonjour can be advertised by anyone. Any local process can bind the port first and collect everything participants publish, including mail payloads.
**Fix:** Have the pairing in finding 2 pin a bus public key and require the bus to prove it on every connection. Define discovery that works inside the sandbox and with two logged-in users, for example a small fixed port range probed with the authenticated handshake. Drop Bonjour.

**4. [blocker] §8.5 — Automation edits can bypass consent.**
Consent is re-triggered only for added capabilities. Any same-user process that can write the watched directory can therefore rewrite an approved automation's logic inside its existing grants, such as changing the prompt Automation 1 sends to `agent.run`.
**Fix:** Store approved automations in bus-owned storage and bind grants to the content hash. Require owner confirmation, with a diff, for every code change. Make the watched directory a proposal inbox only, or drop it from v1.

**5. [blocker] §4, §10, §12 — No threat model, and the consent machinery itself is unprotected.**
The spec does not say how the Owner UI talks to the bus, what stops a participant from calling grant operations, or what protects the consent store, bundles and automations on disk from same-user processes. On Linux and non-sandboxed macOS every participant is such a process.
**Fix:** Add a threat-model section that says which attackers are in scope. Specify a separate admin channel that is unreachable from the participant API. Specify the integrity mechanism for the store, or state plainly that it is not defended. Consider OS user authentication for wake, transform and export grants.

**6. [major] §5.2, §5.4, §10.3 — Publisher manifest updates can widen existing grants without consent.**
Re-consent covers only new `requests`. A publisher can add fields to the `headers` view, add optional fields that fall into `full`, or loosen policy, and current grantees get the extra data silently.
**Fix:** Have each grant record the field list and policy the owner saw. Any change that enlarges a granted view or raises a ceiling suspends the affected grants until re-approved, and narrowing suspends grants above the new ceiling. Make views immutable within a schema version.

**7. [major] §8.2 — The hosted runtime is too loosely specified to be a security boundary.**
An in-process isolate shares an address space with the grant store, payloads and the node key. The engine is not named, an out-of-memory condition can take down the bus, and concurrency within one isolate is undefined.
**Fix:** Require the runtime to live in a separate OS-sandboxed worker process (or several), with no file system or network access. Name the engine. Define what happens on OOM or crash, whether a listener's invocations may overlap, and a bus-wide concurrency cap.

**8. [major] §5.4, §9.2, §10.3 — Registration is not owner-approved, and launch targets are unconstrained.**
A manifest with no `requests` appears to register silently. Any process can also flood the owner with consent screens. `wake.macos.bundleId`, a systemd unit or a "declared command" can name something that is not the participant.
**Fix:** Require owner approval for every first registration, showing the launch mechanism. Queue requests in the Owner UI without modal prompts, rate-limit them, and never re-prompt for a declined request. Require the launch target to match the verified identity, and show Linux commands and units verbatim.

**9. [major] §5.1, §12.2 — Linux identity is not workable, and multi-binary participants are undefined.**
Path plus hash changes on every update. It identifies the interpreter for scripts, so all Python scripts share one identity. It is racy by PID and trivially bypassed by same-user injection. The `tasktray` CLI in §16 is a different executable from TaskTray, with no rule tying them together.
**Fix:** Let a manifest list several executables or signing identifiers. On Linux use `SO_PEERPIDFD`, treat only Flatpak or Snap app IDs as verified, and label everything else unverified with defined restrictions. Define what an unverified participant may and may not do.

**10. [major] §7.2, §6 — Dispatch queueing, durability and retry are undefined.**
Per-listener ordering implies a queue, but its bound, overflow behaviour, persistence across restart or sleep, and whether a retrying event blocks later ones are all unstated. `expiresAt` of up to 7 days means nothing if queues are in memory and connected listeners get nothing while offline.
**Fix:** Specify the queue bound and drop policy, with drops recorded. State whether the queue is memory-only or persistent. Give the backoff schedule and say whether retries block the head of the queue. Say what `expiresAt` governs locally.

**11. [major] §7.2, §9.2, §12.3 — Connected listeners and wakes have no acknowledgement or routing.**
A dispatch `event` is a notification with no reply, so "previous invocation completed" and `retry` are undefined for connected listeners. A participant may hold several connections (app, CLI runs), and nothing says which one receives a wake or invocation or how delivery is confirmed.
**Fix:** Add `ack(invocationId, ok|error)` for dispatch and wake, and a `cancel` notification at the deadline. Have connections declare which listeners and wake entries they serve. Define behaviour for duplicate connections and for a running but disconnected app.

**12. [major] §9.4, §16 — The worked example cannot be implemented.**
`bus/notification.action` carries `{ notificationId, actionId, from }` and `ctx.notify` returns `void`, so Automation 4 has no way to obtain `taskId`. The topic is also global, so any observer sees every notifier's actions and must filter on `from` to avoid acting on a foreign "approve".
**Fix:** Let `notify` accept a bounded opaque `data` object that is echoed in the action event, and return the notification ID. Deliver actions only to the notifier by default.

**13. [major] §7.1, §7.3 — Listeners can take control of ordered outcomes.**
The band is self-declared, so any `respond` grantee can declare `first` and win every `first` or `firstNonEmpty` collect, or declare `last` and have the final word in a pipe. Under `untilTrue`/`untilFalse` a responder is a veto, which consent never surfaces.
**Fix:** Treat the band as a request shown on the consent screen and overridable by the owner, with a per-topic policy for allowed bands. Have the topic declare its permitted strategies, and label veto-style topics on consent.

**14. [major] §7.3 — Collect leaves several cases open.**
Concurrent invocation with early cancellation runs side effects (`ctx.wake`, `ctx.publish`, KV writes) in listeners whose answers are discarded. Cancelled listeners have no status. Fallback when the first-ordered listener fails is unstated, as is the result for zero listeners. Strategies need result types the schema does not guarantee (`merge` needs objects, `concat` arrays, `until*` booleans), and `value: R` is wrong for `all`.
**Fix:** For `first`, `firstNonEmpty` and `until*`, invoke sequentially, or forbid side-effect APIs in collect handlers. Add a `cancelled` list. Define fallback and empty-set values per strategy. Validate the strategy against the result schema at topic declaration.

**15. [major] §7.4, §5.3 — Pipe abort and view merge are inconsistent.**
With `pipe.onStepFailure: abort`, any transform step can abort by throwing, which makes `transform:abort` and `pipe.allowAbort` meaningless. The view merge does not say whether an omitted field means delete or keep, whether validation runs on the merged payload, or what `value` is after an explicit abort.
**Fix:** State that `onStepFailure: abort` gives every transform grantee abort power, and show that on consent, or restrict it. Define the merge as replacing only the view's fields, with omission meaning unchanged, then validating the merged result. Define `value` on abort as the aborting step's input.

**16. [major] §5.3, §7.3, §7.5, §8.3, §9.2 — Timeout rules contradict each other.**
`maxTimeoutMs` is "the upper bound for listener deadlines" yet also bounds the overall collect `timeoutMs`. Its default, "bus default", could mean 500 ms or 5 000 ms. `ctx.wake` returns a promise while delivery may take 60 s, against a deadline of at most 5 s. It is not stated whether module load counts against the deadline.
**Fix:** Split the policy into per-listener and overall maxima with explicit defaults. Define `ctx.wake` and `ctx.notify` as resolving when the bus accepts the request. Give module initialisation its own limit.

**17. [major] §2.1, §7.3, §7.4, §10.1 — Results leak listener identity, and `trigger` on a collect topic is a read capability.**
`ListenerRef` and raw `error` strings in `CollectResult` and `PipeResult` tell the caller who listens, which contradicts Goal 1. A `trigger` grantee on a shared collect topic receives every responder's data, but consent presents `trigger` as "raise events".
**Fix:** Make `ListenerRef` an opaque per-call index and replace error text with a fixed code, keeping details in the owner's trace log. Describe collect `trigger` on consent as "receives answers from all responders", and tell `respond` grantees who may ask.

**18. [major] §9.1–§9.3, §10.3 — Wake is the highest-impact capability and the least guarded.**
The wake message has no waker identity, so a participant cannot tell its own listener from a third party. URL-scheme delivery can be forged by any process or web page, and schemes can be hijacked. Cross-participant `wake` rows are not among the "distinguished" grants. The default of 30 per minute allows about 43 000 paid agent runs a day. Whether a wake may steal focus is unstated.
**Fix:** Add `source` to the wake. Deliver only over the authenticated connection, with a URL carrying at most an opaque wake ID. Distinguish wake rows on consent. Let each entry declare its own maximum rate and whether it may activate the app, with background launch as the default.

**19. [major] §11 — Trace tokens are forgeable, wakes are not addressable, and the hop limit is too tight.**
`BUS_TRACE` is plain `<traceId>-<causedBy>-<hops>`, so a participant can reset hops or attach events to another trace. Wakes and notifications "count as a hop" but have no ID for `causedBy` to reference. §16 uses 7 of 8 hops, so one more legitimate step raises a false loop alert.
**Fix:** Issue opaque, bus-signed tokens bound to the participant and an expiry. Give every trace node (event, wake, notification, action) an ID. Reset or separately count hops at an owner action, raise the default, and detect loops by a repeated (listener, topic) pair within a trace.

**20. [major] §12.3, §15 — There is no participant lifecycle.**
No method unregisters or disables a participant, though §15 requires an off switch in each app. Hosted listeners "exist whether or not the participant is running", so they keep receiving events after the app is deleted.
**Fix:** Add `unregister` and `setEnabled`. Suspend a participant's listeners and grants when its bundle or executable is gone. Add a per-participant and a global pause in the Owner UI.

**21. [major] §5.2, §8.2, §11.3 — Resource limits and schema safety are missing.**
Publisher-supplied JSON Schema runs in the bus on every event, which opens regex backtracking through `pattern` and remote fetches through `$ref`. Apart from wake, no rate limit has a number. There are no caps on participants, listeners, bundle or manifest size, or total isolate memory.
**Fix:** Define a schema subset with `$ref` resolved inside the bundle only, a linear-time regex engine or no `pattern`, and depth and size limits. Publish default rate limits and caps. Add a circuit breaker that suspends a listener after repeated timeouts and tells the owner.

**22. [major] §5.2, §5.4, §7.1, §10.3 — The grant model has gaps an implementer must guess.**
The `requests` format never appears. The grantee could be the participant or the individual listener. §7.1 says a listener receives "its granted view" while the manifest names a subscribed view. It is not stated whether grants carry across schema versions, what a projected payload validates against, or what happens when the requested topic's publisher is not installed.
**Fix:** Give the `requests` schema. Define a grant as (grantee listener or participant, capability, topic, schema version, view). Deliver the subscribed view only if it is granted. Derive a per-view schema. Hold requests for unknown topics as pending until the topic exists.

**23. [major] §5.4, §8.5, §12.3 — Wire and file formats are absent.**
Method parameters and results, error codes, protocol version negotiation, the bundle format, the declaration of connected listeners, and the automation file format are not defined. §16 shows automation code with no subscriptions anywhere.
**Fix:** Add a protocol appendix with per-method schemas, an error table (not granted, invalid, rate-limited, too large, hop limit, unknown topic) and a version handshake. Define the bundle archive and its size limit. Define an automation manifest header.

**24. [major] §9.4 — Notification feasibility is assumed.**
On macOS all notifications come from the bus's own app bundle, so per-participant attribution is text that a notifier can fake. Action sets must be pre-registered as categories. On Linux, actions are an optional server capability.
**Fix:** Require the bus to be a bundled app. Have the bus render the attribution line itself. Cap the number of actions and their label length. Add an Owner UI inbox as the fallback for actions, and a per-notifier mute.

**25. [major] §8.4, §8.5 — Automations share one KV namespace and have no identity.**
One pasted automation can read or overwrite every other automation's state, which its consent screen never mentions. `source.participant` for an automation's events is undefined, and automations have no namespace for their own topics.
**Fix:** Give each automation its own KV namespace, with sharing as an explicit, displayed opt-in. Define an `owner/<automation-id>` identity and topic prefix.

**26. [minor] §3, §5.3, §8.3 — Terms collide or are undefined.**
`owner-only` means the topic owner, while "Owner" is the human. `ListenerRef`, `WakeTarget`, `Notification`, `KV`, `Result` and "the topic's own capability" are never defined. `AbortSignal` clashes with the standard JavaScript type. `ctx.UNCHANGED` has no wire form for connected listeners. §7.2 omits the `trigger` requirement that §7.3 and §7.4 state.
**Fix:** Rename to `publisher-only` and `PipeAbort`. Add a types appendix. State that a listener may observe its own participant's topics implicitly, or that it may not.

**27. [minor] §8.2, §8.3 — The listener global environment is unspecified.**
`Date` (needed for "do-not-disturb until 18:00"), randomness, in-invocation timers and intra-bundle imports are not addressed. Last-writer-wins KV with concurrent invocations makes counters and dedupe sets unreliable.
**Fix:** List the exact globals. Add a compare-and-set operation, or serialise invocations per listener.

**28. [minor] §10.3 — Revocation covers only "the next trigger".**
Queued dispatch events, pending retries, held wakes and already-posted notification actions are not addressed.
**Fix:** Purge all of these on revocation.

**29. [minor] §11.4, §8.3 — Payload data can enter the trace log by side doors.**
`ctx.log` messages and error strings may contain payload content although payloads are "not retained". A high-frequency topic can evict the whole 100 000-event window. Envelope `trace` fields show listeners upstream event IDs and timing.
**Fix:** Cap log size and give logs the same retention controls as payloads. Add per-topic trace quotas. Give listeners only `traceId`.

**30. [minor] §14 — `bus/` topics have no policy.**
`bus/participant.registered` and `bus/grant.changed` reveal what is installed and granted. `grantsChanged` already exists in the API.
**Fix:** Require grants for `bus/` topics like any other topic, and drop `bus/grant.changed` from v1.

**31. [minor] §5.2, §6 — Publishing "several versions concurrently" does not fit the envelope.**
The envelope holds one `schemaVersion` and one payload. Pipe steps built against an older schema may drop newer optional fields.
**Fix:** Define multi-version publishing as one event with a payload per version, or forbid it in v1. Preserve fields a pipe step did not return.

**32. [minor] §13 — Parts of the bridge design would freeze prematurely.**
Remote collect and pipe have no mechanism, since the bridge interface only sends and receives envelopes. Re-export of imported topics loses the origin's `exportable` ceiling. The signature encoding and key ID are undefined.
**Fix:** Mark §13 non-normative for v1 and remove `collect.allowRemote` and `pipe.allowRemoteSteps` until designed. List the fields v1 must reserve (`source.node`, `signature`, `exportable`). Forbid re-export of imported topics.

**33. [minor] §6, §16 — The example models unsafe and over-broad use.**
Automation 1 puts the attacker-controlled `subject` into an agent prompt and requests `full` while using only `headers` fields. Resolving `threadId` happens outside the bus, so the view grant does not govern what the agent reads.
**Fix:** Pass only `threadId` and request `headers`. Note that reference resolution is the publisher's responsibility to authorise, or model it as a collect topic.

**34. [minor] §2.2, §12.1, §18 — Node lifecycle and headless use are missing.**
Autostart (launchd agent, systemd user unit), participant behaviour when the bus is down, and "per session" versus the per-user `$XDG_RUNTIME_DIR` are not covered. A headless Linux node has no way to give consent. Flatpak apps cannot reach the socket path without an explicit permission.
**Fix:** Specify service installation and reconnect behaviour. Add an owner CLI as a second consent surface. Document the Flatpak permission.

**35. [minor] §18 — v1 is large relative to the motivating case.**
§16 needs only dispatch, automations, wake, notify, consent and tracing. Eight collect strategies, pipe view-merge, bands, retry and multi-version schemas all land in the same release.
**Fix:** Keep the v1 scope but define milestones: first the §16 path on one platform, then collect, then pipe, with the open items above resolved per milestone.

**Not verified:**
- I could not reach the `@kuindji/reactive` source (web and out-of-repo access were denied), so finding 14 judges the collect table on its own terms, not against the library.
- The macOS and Linux API statements are from memory, not checked against current documentation.
- Two things I left out of the findings because I am unsure of them: whether loopback-only Bonjour browsing triggers the Local Network prompt, and whether App Review accepts a Mac App Store app that talks to a separately installed service over loopback. Both are worth a test before relying on §12.1 and §15.
