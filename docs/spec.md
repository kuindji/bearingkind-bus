# bearingkind-bus specification

**Working name.** `bearingkind-bus` is a placeholder; the final name is undecided.
**Status:** Draft 0.3, 2026-12-05. Not yet implemented. Review history is in `docs/reviews/`.

The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are used as in RFC 2119.

---

## 1. Motivation

Desktop applications that want to cooperate must, today, know about each other. An app that wants to react to new mail has to integrate with one specific mail app's API, URL scheme, AppleScript dictionary or D-Bus interface. Every integration is point-to-point.

Inside one program this problem was solved long ago by the event bus. A component announces what happened, and whoever cares subscribes, without either side naming the other. `@kuindji/reactive` implements such a bus with three interaction modes:

- **dispatch**: announce. Every listener is notified.
- **collect**: ask. Listeners answer, and the caller combines the answers (`first`, `all`, `merge`, …).
- **pipe**: pass data through listeners in order, each one transforming it.

This project brings those modes to the operating-system level: between independent applications, scripts and agents on one machine, and optionally across machines.

No mainstream OS provides this. Android intents and ordered broadcasts come closest. D-Bus, macOS distributed notifications, XPC, Plan 9's plumber and the Windows hook chain each cover a fragment. The bus is therefore an installable service, not an OS feature.

## 2. Goals and non-goals

### 2.1 Goals

1. **Decoupling.** A publisher announces events about its own domain and does not learn who listens. A listener knows a topic and its schema, never the identity of other listeners.
2. **Three modes.** Dispatch, collect and pipe are first-class, with semantics close to `@kuindji/reactive`.
3. **Consent.** Nothing flows without an explicit, revocable grant by the machine's owner, within limits the topic's publisher sets.
4. **Hosted listeners.** Listeners are small pieces of code the bus executes in a sandbox, under strict time limits. An application does not need to be running for its listener to run. The listener decides whether to wake its application.
5. **Agnostic delivery.** The bus does not know or care what a listener does, or what kind of program stands behind it (an app, a script, an AI agent). Its job is delivery according to consents.
6. **Traceability.** Every event can be traced back through the chain of events that caused it.
7. **Optional remote transport.** Events may cross machine boundaries through pluggable bridges. The bus core does not know where a bridge sends events.
8. **Transparency.** The bus is a separately installed, opt-in, documented service. Participating applications advertise their bus support. Nothing is hidden.

### 2.2 Non-goals

- **Not an agent framework.** The bus has no notion of agents, prompts, tools or models.
- **Not a durable log or message broker.** No replay from offset, no consumer groups, no exactly-once. Events are short-lived notifications with an expiry.
- **Not a workflow engine.** Chains of reactions emerge from independent listeners. The bus does not define flows.
- **Not an RPC system.** Participants do not call each other's methods through the bus. The only directed operation is *wake* (§10), which hands a payload to a participant's declared entry point.
- **Not a replacement for OS IPC.** Apps that already integrate directly keep doing so.
- **Not multi-user.** One bus instance serves one OS user on one machine. Other OS users on the same machine run their own instances and cannot reach this one (§13.1).

## 3. Terminology

| Term | Meaning |
|---|---|
| **Owner** | The human who owns the OS user account the bus runs in. The only source of grants. |
| **Node** | One running bus instance: one per OS user per machine. |
| **Participant** | A program registered with the bus through a manifest: an application, a CLI tool, a bridge. Identified by a reverse-DNS **participant ID**. A participant may consist of several **components** (e.g. an app and its CLI), §5.3. |
| **Publisher** | The participant that declares a topic. Only the publisher may declare a topic in its namespace. |
| **Topic** | A named, schema-typed event channel declared by one publisher. |
| **Event** | One message on a topic, wrapped in an **envelope** (§7). |
| **Trigger** | Raising an event on a topic, in the topic's mode. |
| **Listener** | A unit of code that receives events of one or more topics. **Hosted** listeners run in the bus's sandboxed runtime. **Connected** listeners are code inside a running participant, subscribed over the local API. |
| **Automation** | A hosted listener the owner writes, not shipped by any participant (§9.6). |
| **Grantee** | A participant or an automation. Grants are held by grantees, never by individual listeners. |
| **Grant** | A recorded consent from the owner allowing a grantee one capability on one object (§11). |
| **Wake** | Delivery of a payload to a participant's declared wake entry, launching the participant if needed (§10). |
| **Bridge** | A participant that moves events between this node and something outside it (§14). |
| **Trace node** | Anything that can cause something else: an event, a wake, a notification, a notification action. Each has an ID (§12). |

Note the distinction between the **owner** (the human) and the **publisher** (the participant that declares a topic). Policy values use `publisher-only`, never "owner", for the latter.

## 4. Threat model

### 4.1 Assets

Event payloads (which can include mail and other personal data); grants and their integrity; wake entries (which can start costly or consequential work); the owner's attention (consent and notification flooding); the node key.

### 4.2 In scope

The bus MUST defend against:

1. **Sandboxed apps** of the same user (including Mac App Store apps) that try to read events, impersonate another participant, or exceed their grants.
2. **Registered participants** exceeding their grants: reading fields outside their granted views, waking entries they were not granted, flooding.
3. **Hosted listener code** trying to escape the listener sandbox or to exhaust the bus.
4. **Web pages** in the owner's browser trying to reach the bus over loopback.
5. **Other OS users** on the same machine.
6. **Remote nodes and bridges** sending forged, replayed or unauthorised events (§14).
7. **Hostile payload content** reaching the bus itself (oversized payloads, schema bombs). Payload content reaching *listeners* is the listeners' concern (§7.3).

### 4.3 Out of scope

Unsandboxed native code running as the same OS user with no restrictions. Such code can already read the user's files, attach to processes and replace the bus binary. The bus SHOULD make tampering detectable where the platform makes it cheap (§13.5), but does not claim to resist it. On Linux, where most applications run unsandboxed, this limits what "verified" can mean (§5.2).

## 5. Participants and identity

### 5.1 Component keys and pairing

Every component of a participant holds an Ed25519 **component key pair**, generated on first use and stored in the platform secret store (macOS keychain; Linux Secret Service, or a `0600` file when none is available). Identity on every connection is proven by this key (§13.3), on every transport.

A component becomes known to the bus through **pairing**:

1. **Enrollment window.** Over loopback TCP (§13.1), the bus accepts an unpaired connection only during an **enrollment window** the owner opens. A participant asks for one by opening the URL `bearingkind-bus://enroll` (which only processes in the owner's own GUI session can do), or the owner opens one in the Owner UI. A window lasts 2 minutes and admits one pairing. Outside a window, unpaired TCP connections are closed without a prompt or notification, so other OS users cannot reach the request queue. Over a Unix socket, which only the owner's UID can reach, no window is needed.
2. The component connects. The channel is established as in §13.3, with the component's key not yet pinned. The component sends `pair` with its manifest.
3. The bus places a pairing request in the Owner UI's request queue (non-modal) and posts one notification.
4. Both sides **independently** derive the same 6-digit **pairing code** from the channel's TLS exporter (§13.3); neither side sends the code to the other. Apps show it in their bus settings; CLIs print it to the terminal. A process relaying the connection would cause the two sides to compute different codes.
5. The owner confirms in the Owner UI that the codes match and approves the registration. The consent screen shows the participant's verified attributes (§5.2), its launch target (§10.2) and its wake entries.
6. The component pins the bus's public key; the bus records the component's public key.

Before pairing completes, an unpaired connection may send only `hello` and `pair`. Anything else fails with `not-paired`.

Pairing proves that the program on the other end of the connection is the program the owner is looking at, independently of the transport. Pairing alone grants nothing beyond registration. Capabilities still need grants (§11).

Pairing requests are rate-limited (default 5 per hour per connecting process, 20 per hour in total). A declined pairing is remembered by public key and participant ID and not re-prompted for 30 days.

### 5.2 Verified attributes

Where the platform can tell the bus which program is connecting, the bus records **verified attributes** and checks them again on every connection:

- **macOS**: code-signing team ID and signing identifier, read from the peer's audit token on Unix sockets (`LOCAL_PEERTOKEN`). For loopback TCP, the bus MAY resolve the peer socket to a process of the same UID and check its signature; this resolution is racy and is used only as a hint that is shown to the owner, never as the sole basis of identity.
- **Linux**: an application ID from a sandbox the bus can query reliably for the peer (Flatpak or Snap), using the peer's pidfd (`SO_PEERPIDFD`). Executable paths and hashes are not verified attributes: they change on every update, identify the interpreter rather than the script, and are trivially spoofed by same-user code.

A participant is **verified** when all its components have verified attributes consistent with each other (§5.3). Otherwise it is **unverified**. The Owner UI MUST label unverified participants on every screen that mentions them. Unverified participants MUST NOT be granted `transform` or `export`.

### 5.3 Participant IDs and components

- The **primary component** of a verified macOS participant MUST have a signing identifier equal to the participant ID. Additional components (a CLI, a helper) MUST share the primary component's team ID and MUST be listed in the manifest's `components` by signing identifier.
- On Linux, a verified participant's ID MUST equal its Flatpak/Snap application ID; additional components follow the same rule within that sandbox.
- An unverified participant MAY use any participant ID not already bound (below).
- **Binding.** The first approved pairing binds the participant ID, and therefore its topic namespace, to a **binding identity**:
  - macOS, verified: the code-signing team ID;
  - Linux, verified: the Flatpak/Snap application ID;
  - unverified (any platform): the set of component public keys the owner has approved for the participant.

  A later registration under the same ID that does not match the binding identity MUST be rejected and shown to the owner as a conflict. An unverified binding is never replaced automatically by a verified one. The owner must remove the old participant first.
- **Joining.** A further component (a CLI, a helper) joins an existing participant through its own pairing, which the owner approves as a join: the consent screen says "TaskTray CLI wants to join TaskTray", not "new participant". For an unverified participant, approving the join adds the component's key to the binding identity. For a verified one, the component must match the binding identity (same team ID, signing identifier listed in `components`). This is how a sandboxed Mac App Store app, which is unverified over TCP when its signature cannot be read reliably, and its separately distributed CLI become one participant.
- **Change of verification status.** If a participant's verification status changes (for example, a component that was verified no longer is), the bus suspends all of the participant's grants and asks the owner to review them. `transform` and `export` grants cannot be restored while it is unverified (§5.2).

### 5.4 Lifecycle

- `unregister` removes a participant: its topics, listeners, KV namespace and all grants it holds or that refer to its topics or wake entries.
- A participant has two independent switches, and is **active** only when both allow it:
  - `enabledByParticipant`, set by the participant with `setEnabled`. This is the API behind each app's own "BearingKind Bus" switch (§16).
  - `suspendedByOwner`, set by the owner in the Owner UI or the owner CLI, or by the bus itself (below). Participants cannot change it.
- While a participant is not active: it cannot publish, trigger on any topic (including shared topics of other publishers), wake, notify or use KV over the API; its topics accept no triggers from anyone; its listeners receive nothing and its queued events are discarded; its wake entries refuse wakes. Grants are kept.
- The bus MUST set `suspendedByOwner` on a participant whose primary component can no longer be found (macOS: the approved installation cannot be resolved, §10.2; Linux: the sandboxed application is uninstalled) and show this in the Owner UI.
- The Owner UI also offers a global pause. While globally paused, the bus accepts no triggers and runs no listeners.

## 6. Topics and schemas

### 6.1 Topic names

A topic name is `<participant-id>/<local-name>`, e.g. `com.bearingkind.gmailtray/mail.received`. Only the participant bound to the ID prefix (§5.3) may declare a topic under it. Automations have their own namespace, `owner/<automation-id>/…` (§9.6). The `bus/` prefix is reserved for the bus (§15).

### 6.2 Topic declaration

Each topic declares:

- **mode**: exactly one of `dispatch`, `collect`, `pipe`. A topic never changes mode.
- **schemaVersion** and **schema**: the payload schema (§6.4). A collect topic also declares a **result schema**. For a pipe topic, steps produce payloads of the same schema.
- **views** (optional): named projections of the payload, each a list of top-level fields, e.g. `headers` = `["account", "from", "subject", "receivedAt", "threadId"]`. A view is the unit of field-level consent. A topic always has the implicit view `full`.
- **policy** (§6.3).
- **doc**: a human-readable description of when the event occurs and what each field means. Consent screens show it.

### 6.3 Topic policy

The publisher declares the most that may ever happen on its topic. Grants can only narrow it.

| Policy field | Applies to | Values | Default |
|---|---|---|---|
| `triggerableBy` | all | `publisher-only` \| `granted` | `publisher-only` |
| `grantableViews` | all | per capability (`observe`, `respond`, `transform`), the views that may be granted | `["full"]` for the topic's own capability |
| `bands` | collect, pipe | the bands listeners may be placed in (§8.1) | `["normal"]` |
| `strategies` | collect | permitted collect strategies (§8.3) | all strategies compatible with the result schema |
| `maxListenerTimeoutMs` | all | upper bound for one listener invocation | the bus maximum for the mode (§8.5) |
| `maxTotalTimeoutMs` | collect, pipe | upper bound for a whole collect or pipe | the bus maximum for the mode (§8.5) |
| `pipe.onStepFailure` | pipe | `skip` \| `abort` | `skip` |
| `pipe.allowAbort` | pipe | whether steps may stop the pipe (§8.4) | `false` |
| `pipe.returnView` | pipe | the view of the final payload returned to a caller that is not the publisher | `full` |
| `collect.hostedOnly`, `pipe.hostedOnly` | collect, pipe | only hosted listeners are eligible (§8.3) | `false` |
| `exportable` | all | whether the topic's events may be granted to a bridge (§14) | `false` |

`triggerableBy: granted` makes a topic a shared channel: other grantees holding `trigger` may raise events on it. This is typical for collect topics ("who can answer this query?").

`pipe.onStepFailure: abort` requires `pipe.allowAbort: true`, because a failing step then stops the pipe.

### 6.4 Schemas

Schemas use a restricted subset of JSON Schema 2020-12 so that validating untrusted payloads cannot hurt the bus:

- `$ref` resolves only within the manifest and its bundle. Remote references are rejected at registration. A reference cycle that does not consume input (a `$ref` reachable from itself without passing through `properties`, `items` or `prefixItems`) is rejected at registration.
- `pattern` and `patternProperties` use a linear-time regular expression engine (RE2 syntax). Expressions RE2 cannot compile are rejected at registration.
- `$dynamicRef`, `$dynamicAnchor`, `unevaluatedProperties` and `unevaluatedItems` are not supported in v1.
- Schemas are limited to 64 KiB serialized and 32 levels of nesting.
- Validation of one instance is bounded: instances nested deeper than 32 levels are rejected, and the validator stops with `invalid-payload` after 100 000 evaluation steps.

**Topic root.** The root of every payload schema (and of a collect topic's result schema when `merge` is permitted) MUST be `type: object` with its top-level fields declared in `properties`. At the root, only `type`, `properties`, `required`, `additionalProperties: false`, `title` and `description` are allowed. Root-level combinators and object-count constraints (`allOf`, `anyOf`, `oneOf`, `not`, `if`/`then`/`else`, `dependentRequired`, `dependentSchemas`, `minProperties`, `maxProperties`, `propertyNames`) are rejected at registration. Any constraint inside a field's own subschema is allowed. This makes projection well defined.

**View schema.** For each view the bus derives a view schema: `type: object`, the view's fields with their subschemas unchanged, `required` = the topic's `required` ∩ the view's fields, `additionalProperties: false`. A projected payload validates against its view schema whenever the full payload validates against the topic schema.

### 6.5 Versions and immutability

- In v1 a topic has one active schema version at a time.
- Within a version, the schema, the views and the policy are **immutable**. Any change, including adding an optional field or widening a view, requires a new version.
- A new version suspends every grant referring to the topic until the owner re-approves it. The consent screen shows what changed. A grant MAY be carried over to the new version automatically only if the new version is **no wider** for that grant: the view's field list is unchanged or smaller, the resolved subschema of every field in the view (including everything it references, compared after RFC 8785 canonicalization) is byte-identical, and every policy ceiling is unchanged or lower.
- Each grant records the field list of its view, a hash of those fields' resolved subschemas, and the policy values the owner saw at approval (§11.2).

## 7. Events and the envelope

### 7.1 Envelope

```json
{
  "id": "01JEXAMPLE7Q4Z9V5W6X7Y8Z9A0",
  "topic": "com.bearingkind.gmailtray/mail.received",
  "schemaVersion": 1,
  "mode": "dispatch",
  "source": { "node": "n_7f3a…", "participant": "com.bearingkind.gmailtray", "verified": true },
  "time": "2026-12-05T11:40:02.113Z",
  "expiresAt": "2026-12-05T11:55:02.113Z",
  "trace": { "traceId": "4bf92f3577b34da6a3ce929d0e0e4736", "causedBy": null, "hops": 0 },
  "payload": { },
  "signature": null
}
```

| Field | Set by | Notes |
|---|---|---|
| `id` | bus | ULID, unique per node. With `source.node`, globally unique. |
| `topic`, `schemaVersion`, `mode` | publisher / bus | The bus validates the payload against the schema and rejects invalid events. |
| `source` | bus | Never taken from the publisher's claim. `participant` is a participant ID or `owner/<automation-id>`. `verified` reflects §5.2. |
| `time` | bus | Acceptance time. |
| `expiresAt` | publisher, bounded by bus | Default 15 minutes, maximum 24 hours. The bus MUST NOT deliver an expired event, including from queues (§8.2) and retries. |
| `trace` | bus | §12. |
| `payload` | publisher | At most 64 KiB serialized. Larger content is referenced by an ID that the publisher resolves (§7.4). |
| `signature` | bus | Present only on events that crossed a bridge (§14.2). |

### 7.2 What listeners receive

A listener receives the envelope with `payload` projected to the view granted to its grantee, and with `trace` reduced to `{ traceId, hops }`. Listeners do not see upstream event IDs; the full trace is the owner's (§12.4).

### 7.3 Provenance

`source` is always truthful: the bus sets it and checks it. Deciding how far to trust payload *content* (for example, text from an email that ends up in an AI agent's prompt) is the listener's responsibility, not the bus's.

### 7.4 References in payloads

A payload may carry references (a thread ID, a file ID) that the receiving program resolves elsewhere, for example through the publisher's own API. The bus's view grants govern only the payload itself. Whoever serves the referenced data is responsible for authorising access to it.

## 8. Delivery modes

### 8.1 Eligibility and order

For a trigger on topic *T*, the eligible listeners are those subscribed to *T* whose grantee holds the topic's capability (`observe` for dispatch, `respond` for collect, `transform` for pipe) on *T* for the view named in the subscription. A subscription to a view its grantee does not hold is inactive and shown as such in the Owner UI.

Where order matters (collect results and pipe), listeners are ordered by:

1. **band**: `first`, `normal` or `last`, mirroring `alwaysFirst`/`alwaysLast` in `@kuindji/reactive`. A listener *requests* a band in its manifest. The request is shown on the consent screen and must be in the topic's `bands` policy. The owner may move the listener to another permitted band at any time.
2. within a band, an **owner-defined order**, editable in the Owner UI. New listeners are appended.

### 8.2 Dispatch

- `publish(topic, payload)` returns once the bus has validated and accepted the event. It does not wait for listeners.
- The publisher must be the topic's publisher, or hold `trigger` on a topic with `triggerableBy: granted`.
- Each eligible listener has a **delivery queue**. Queues are held in memory, bounded per listener at 1 000 events and 4 MiB of payload by default, and by the node-wide budgets in §13.7. On overflow the oldest event is dropped and the drop recorded in the trace log.
- A listener's invocations never overlap: the next event is delivered after the previous invocation completed, failed or timed out. Different listeners run concurrently, within the node-wide limit on in-flight invocations (§13.7).
- Each attempt to deliver an event to a listener is a **delivery** with its own `deliveryId`, bound to the listener and, for connected listeners, to the receiving connection. A connected listener acknowledges a delivery once with `ack(deliveryId, outcome)`. Acknowledgements for an unknown, timed-out or already acknowledged delivery are ignored. `envelope.id` stays the same across deliveries of one event, for de-duplication.
- A failed or timed-out delivery is recorded and not retried, unless the listener declares `retry: { max: n }` with n ≤ 3. Then it is retried after 1 s, 5 s and 25 s. Retries block the listener's queue, which preserves per-listener order. An event that expires while waiting is dropped.
- Dispatch is **best effort**. Accepting an event does not guarantee that any delivery is attempted: queue overflow, expiry, revocation and restarts can discard it first. Once delivery is attempted, the listener gets at most 1 + `retry.max` attempts. A timed-out attempt may already have had side effects, so listeners that declare `retry` MUST be idempotent with respect to `envelope.id`.
- Connected listeners receive events only while connected. Events published while a connected listener is disconnected are not queued for it.
- Queues do not survive a bus restart. On a graceful shutdown the bus records the number of undelivered events per listener in the trace log.

### 8.3 Collect

`collect(topic, payload, { strategy, timeoutMs })` returns:

```ts
type CollectResult<R> = {
    value?: StrategyValue<R>;          // see the table below; absent when the strategy yields nothing
    responses: { index: number; value: R }[];   // index = opaque position in listener order
    responders: number;                // eligible listeners invoked
    abstained: number;                 // listeners that chose not to answer
    timedOut: number;
    failed: number;
    cancelled: number;                 // stopped early because the value was already determined
    complete: boolean;                 // true if every invoked listener answered or abstained
};
```

A listener **answers** by returning a value, or **abstains** by returning `undefined` (hosted) or replying `{ abstain: true }` (connected). Abstaining is not a failure. Answers are JSON values; `null` is an answer.

- The caller must be the topic's publisher, or hold `trigger`. Consent screens describe `trigger` on a collect topic as **"can ask, and receives the answers of every responder"**. Consent screens for `respond` say who may ask: the publisher only, or any grantee holding `trigger`.
- Collect handlers **compute, they do not act**. In a collect handler `ctx.wake`, `ctx.publish`, `ctx.notify` and KV writes are unavailable (§9.3). This makes concurrent invocation and early cancellation safe.
- All eligible listeners are invoked concurrently. `timeoutMs` is the overall deadline, bounded by the topic's `maxTotalTimeoutMs`. Each invocation also has its own per-listener deadline (§8.5). Listeners still running when the overall deadline passes are cancelled and counted in `timedOut`.
- Each answer is validated against the result schema. Invalid answers count as `failed`.
- The caller does not learn which listener gave which answer. `index` is the listener's position in the order for this call only. The owner can see the mapping in the trace log.

Strategies, evaluated over the successful answers in listener order:

| Strategy | `value` | Requires result schema | No answers |
|---|---|---|---|
| `all` | array of answers | any | `[]` |
| `first` | first successful answer | any | absent |
| `last` | last successful answer | any | absent |
| `firstNonEmpty` | first answer that is not `null`, `""`, `[]` or `{}` | any | absent |
| `merge` | shallow merge of object answers, later wins | `type: object` | `{}` |
| `concat` | concatenation of array answers | `type: array` | `[]` |

`first` and `firstNonEmpty` wait only for the listeners ahead of the deciding answer: once every listener earlier in the order has finished, failed or timed out, the bus returns and cancels the rest. `last` likewise for listeners later in the order.

The bus rejects a topic declaration whose `strategies` include a strategy incompatible with its result schema, and rejects a collect call using a strategy not in `strategies`.

Each answer is limited to 64 KiB, and the answers of one collect together to 1 MiB. Answers beyond the total are counted as `failed`.

**Connected handlers.** For hosted listeners, the bus enforces that collect handlers compute and do not act, and terminates them at the deadline. A connected listener runs inside its participant, where the bus can enforce neither. For connected listeners these are a **participant contract**: a connected collect handler MUST NOT cause side effects and SHOULD stop work on `cancel`. The bus enforces only the reply deadline. A publisher that needs the guarantee enforced can set `collect.hostedOnly: true` in its topic policy, which makes connected listeners ineligible. The same applies to pipe (`pipe.hostedOnly`).

### 8.4 Pipe

`pipe(topic, payload, { timeoutMs })` returns:

```ts
type PipeResult<P> = {
    value: P;
    aborted: { atIndex: number; reason?: string } | null;
    steps: ("modified" | "unchanged" | "skipped-timeout" | "skipped-error" | "skipped-invalid" | "aborted" | "not-run")[];  // in listener order
};
```

- The caller must be the topic's publisher, or hold `trigger`. A caller that is not the publisher receives `value` projected to the topic's `pipe.returnView`.
- Consent screens make the return path explicit. For `trigger` on a pipe topic: **"can send data through this pipe and receives the result (view: …)"**. For `transform`: **"your changes go to the publisher, and to any app allowed to trigger this pipe"** (or "only to the publisher" when `triggerableBy` is `publisher-only`).
- Pipe handlers, like collect handlers, compute and do not act (§9.3).
- Listeners run **sequentially** in listener order. Each receives the current payload projected to its grantee's view and returns one of:
  - an object containing some or all of the view's fields. Fields present replace the current values; fields omitted are unchanged; fields outside the view are ignored and always preserved. A field is cleared by setting it to `null` where the schema allows it.
  - `ctx.UNCHANGED`.
  - `ctx.abort(reason)`, only if the topic's `pipe.allowAbort` is `true`.
- After merging a step's output into the full payload, the bus validates the result against the topic schema. Invalid output is a step failure.
- On a step failure (error, timeout, invalid output): with `pipe.onStepFailure: skip`, the step's input passes on unchanged. With `abort`, the pipe stops as if the step had aborted.
- On abort, `value` is the input of the aborting step, and the steps after it are `not-run`.
- **The overall deadline takes precedence** over `pipe.onStepFailure`. When it passes, the active step is cancelled and marked `skipped-timeout`, steps not yet started are `not-run`, `aborted` is `null`, and `value` is the current payload (the active step's input). A step's own deadline expiring before the overall deadline is a step failure and follows `pipe.onStepFailure`.
- On topics with `pipe.allowAbort: true`, consent screens for `transform` state **"can stop this data from going through"**. All `transform` rows are visually distinguished and need a separate confirmation (§11.3).

### 8.5 Timeouts

Every listener invocation has a hard deadline: the smallest of the listener's declared `timeoutMs`, the topic's `maxListenerTimeoutMs`, and the bus maximum for the mode. Hosted invocations are terminated at the deadline. Connected listeners receive `cancel` and their later replies are discarded.

| Mode | Default per listener | Bus maximum per listener | Bus maximum overall |
|---|---|---|---|
| dispatch | 1 000 ms | 5 000 ms | n/a |
| collect | 500 ms | 5 000 ms | 10 000 ms |
| pipe | 500 ms per step | 5 000 ms per step | 10 000 ms |

The owner may change these values. The short defaults are deliberate: a listener's job is to decide quickly and wake its application (§10) for anything longer.

Loading and initialising a hosted listener's module does not count against invocation deadlines. It has its own limit of 200 ms CPU time. A module that exceeds it fails to load and the listener is suspended.

### 8.6 Circuit breaker

A listener that fails or times out 5 times in a row is suspended. The bus notifies the owner, and the Owner UI offers to resume it. Connected listeners are suspended for the rest of their connection.

## 9. Listeners

### 9.1 Kinds

- **Hosted listener**: code a participant ships in its listener bundle (§9.5), executed by the bus. It runs whether or not the participant's app is running.
- **Connected listener**: declared in the manifest like a hosted listener, but without a module. A running component activates it with `subscribe` over the local API. It exists only while that connection is open. Each connected listener can be served by one connection at a time; a second `subscribe` is refused until the first connection closes.
- **Automation**: a hosted listener the owner writes (§9.6).

The router treats all three the same, apart from where the code runs.

### 9.2 Runtime

v1 hosted listeners are **JavaScript (ES2023) modules**, executed by **QuickJS-ng**:

- Listeners run in **worker processes** separate from the bus process. Workers receive listener code and events only over an inherited channel to the bus; they never read bundles or bus storage from disk.
- **macOS worker.** The worker is a separately signed helper executable with its own bundle identifier and exactly one entitlement, `com.apple.security.app-sandbox`. App Sandbox gives it read/write access to its own container only, which is separate from the bus's container where grants, bundles and keys live (§13.5). It has no network, file-access, Apple-event or keychain-sharing entitlements, does not use `com.apple.security.inherit`, and the bus closes every inherited descriptor except the channel before exec. The worker's container holds nothing.
- **Linux worker.** The worker runs in empty user, mount, network and IPC namespaces with no mounted file systems beyond what the runtime needs read-only, under a seccomp filter that allows only the system calls the runtime needs, and with Landlock denying all file access where available.
- The OS sandbox is the security boundary. QuickJS adds capability restriction (no host API beyond §9.3) and resource limits, but is not relied upon alone.
- **Acceptance test.** M1 (§20) is complete only when a packaged worker has been shown, on a release build, to fail reading the bus's consent store, bundles and keychain items, to fail opening network connections, and to fail spawning processes.
- Each listener gets its own QuickJS runtime with a memory limit (default 32 MiB) and an interrupt handler enforcing the deadline. A worker hosts several runtimes. Total worker memory is capped (default 512 MiB).
- If a runtime exceeds its memory limit, the invocation fails. If a worker crashes, every invocation running in it fails, the bus restarts the worker, and each failure counts towards the circuit breaker of its listener (§8.6).
- No state survives between invocations except through `ctx.kv`. A runtime may be reused warm, but listeners MUST NOT rely on global state persisting.
- Modules may import other modules from the same bundle by relative path. Nothing else can be imported.
- Available globals: ECMAScript built-ins (including `Date` and `Math.random`), `crypto.getRandomValues`, `crypto.randomUUID`, `structuredClone`, `TextEncoder`, `TextDecoder`, `URL`, `URLSearchParams`. There is no `setTimeout`, `setInterval`, `fetch`, file access or environment.

TypeScript listeners are compiled to JavaScript before bundling. WebAssembly listeners are a candidate for a later version (§19).

### 9.3 Listener API

```ts
// listener module
export default {
    // A listener implements the handlers for the modes of the topics it subscribes to.
    async dispatch(event: Envelope, ctx: ActContext): Promise<void> {},
    async collect(event: Envelope, ctx: ComputeContext): Promise<Result | undefined> {},
    async pipe(event: Envelope, ctx: PipeContext): Promise<Partial<Payload> | Unchanged | PipeAbort> {},
    async notificationAction(action: NotificationAction, ctx: ActContext): Promise<void> {},  // §10.4
};

interface ComputeContext {
    readonly deadline: number;                     // epoch milliseconds
    readonly kv: { get(key: string): Promise<unknown>; list(prefix?: string): Promise<string[]> };
    log(level: "debug" | "info" | "warn" | "error", message: string): void;
}

interface PipeContext extends ComputeContext {
    readonly UNCHANGED: Unchanged;
    abort(reason?: string): PipeAbort;            // only on topics with pipe.allowAbort
}

interface ActContext extends ComputeContext {
    readonly kv: ComputeContext["kv"] & {
        set(key: string, value: unknown): Promise<void>;
        delete(key: string): Promise<void>;
        compareAndSet(key: string, expected: unknown, next: unknown): Promise<boolean>;
    };
    wake(target: { participant: string; entry: string }, payload: unknown): Promise<{ wakeId: string }>;
    publish(topic: string, payload: unknown, opts?: { expiresInMs?: number }): Promise<{ eventId: string }>;
    notify(n: Notification): Promise<{ notificationId: string }>;
}
```

- `wake`, `publish` and `notify` resolve when the bus has **accepted** the request, not when it is delivered. They are subject to the same grants as any wake, publish or notify by the listener's grantee.
- Everything a listener publishes, wakes or notifies carries the trace context of the event being handled (§12).
- `ctx.log` messages are limited to 1 KiB each and 100 per invocation. They are kept with the same retention as payloads (§12.4), because they may quote payload content.
- Types `Envelope`, `Notification`, `NotificationAction`, `Unchanged` and `PipeAbort` are defined in Appendix A.

### 9.4 Key-value store

- Each participant has one KV namespace, shared by its app (over the local API) and its hosted listeners. Each automation has its own namespace. No grantee can read another's namespace.
- Keys are strings up to 256 bytes; values are JSON; the default quota is 1 MiB per namespace.
- `set` is last-writer-wins. `compareAndSet` lets listeners and apps implement counters and de-duplication safely.
- The store exists so the app can leave decision data for its listeners ("VIP senders", "do not disturb until 18:00") and listeners can keep small state between invocations.

### 9.5 Listener bundles and integrity

- A **bundle** is a zip archive containing the listener modules and any schemas they reference. It is submitted with `register`. Limits: 2 MiB compressed, 4 MiB expanded, 256 entries. The bus checks the expanded size and entry count from the archive directory before extracting, and stops extracting if the actual output exceeds them.
- Every entry path and every resolved import MUST stay inside the bundle: absolute paths, `..` segments, symlinks and duplicate entries are rejected.
- The bus records the bundle's SHA-256 hash with the manifest version. Every grant to the participant is approved against that hash.
- A bundle whose content differs from the recorded hash without a manifest version change is rejected.
- A new manifest version with a new bundle keeps existing grants for unchanged requests, but the Owner UI shows that the code changed. Installing the new version is **atomic**: the bus stores the new manifest and bundle, rebinds every retained grant to the new bundle hash, suspends grants that need re-approval, and switches listeners to the new code in one transaction. Until then, the old version keeps running.
- Bundles are stored in bus-owned storage (§13.5) and loaded from there, never from the participant's own files at run time.

### 9.6 Automations

Automations are hosted listeners written by the owner, in the Owner UI or with the owner CLI (§13.6). They let the owner wire participants together without any participant knowing about another, similar to automations in Home Assistant.

- An automation is a module that exports `meta` alongside its handlers:

  ```js
  export const meta = {
      id: "lupe-mail",
      name: "Mail from Lupe starts an agent",
      subscribe: [{ topic: "com.bearingkind.gmailtray/mail.received", view: "headers" }],
      requests: [
          { capability: "observe", topic: "com.bearingkind.gmailtray/mail.received", view: "headers" },
          { capability: "wake", target: "dev.taskflow/agent.run" },
      ],
      timeoutMs: 300,
  };
  ```
- An automation's identity is `owner/<id>`. It may declare its own topics under `owner/<id>/…`.
- Automations are stored in bus-owned storage and bound by content hash to their grants, like bundles. **Every** change to an automation's code requires owner confirmation, with a diff shown, even if the requested capabilities do not change. This stops another process from silently rewriting an approved automation's logic.
- The bus MAY watch a directory for automation files, but files there are only **proposals**: they appear in the Owner UI's request queue and take effect only after approval.
- Automations need grants like any other grantee. The approval screen lists exactly what an automation subscribes to and what it may wake, publish and notify.

## 10. Wake and notifications

### 10.1 Wake entries

A participant declares **wake entries** in its manifest: named entry points with a payload schema, documentation, a rate limit and an activation policy:

```json
{
  "name": "agent.run",
  "schema": { "$ref": "schemas/agent.run.json" },
  "doc": "Starts an agent session in the given project with the given prompt.",
  "maxPerHour": 20,
  "activates": false
}
```

- A participant's own hosted listeners may wake its own entries without a further grant.
- Other grantees need a `wake` grant for the specific entry (§11.1). Consent screens visually distinguish `wake` rows for entries of other participants and show the entry's documentation and limits.
- The bus validates the payload against the entry's schema before accepting the wake.
- Wake is the only directed operation the bus offers. An entry is a documented, owner-approved door, not an arbitrary method call.
- **Approved contract.** The owner approves the participant's launch target (§10.2) at pairing, and each wake entry's contract (schema, `maxPerHour`, `activates`) as part of the manifest. A manifest version that changes the launch target in any way, or widens an entry's contract (a schema that accepts more, a higher `maxPerHour`, `activates` becoming `true`), suspends wakes to the participant, or to that entry, until the owner re-approves it. Grants to wake an entry record the entry contract they were approved against.

### 10.2 Delivery

A wake carries `{ wakeId, entry, payload, source, trace }`, where `source` is the waking grantee: the participant itself, another participant, or `owner/<automation-id>`. The participant decides what to do knowing who woke it.

1. If a component serving the entry is connected, the bus delivers the wake over that connection, which acknowledges it (`ack`).
2. Otherwise the bus launches the participant's primary component through its **launch target** and holds the wake for up to 60 s until a component connects and claims it:
   - **macOS**: the launch target is a specific installation: the application's URL, recorded at pairing from the connecting app, together with its bundle ID (which MUST equal the participant ID) and its signing identity where it could be read. Before each launch the bus checks that the installation still exists and, for verified participants, that its signature still matches. If it has moved, or if Launch Services reports several installations with the bundle ID and none is the recorded one, the bus does not launch and asks the owner to choose. With `activates: false` (the default) the app launches without taking focus.
   - **Linux**: for verified participants, the sandbox's own activation (`flatpak run <app-id>`, or the snap's launcher), so that the woken program stays confined. For unverified participants, a D-Bus activatable name, a systemd user unit, or a command line, shown verbatim to the owner at pairing.
3. Wake payloads are delivered only over the authenticated connection. They never travel through URL schemes or command-line arguments, which other processes could forge or observe.
4. A wake not acknowledged within 60 s is recorded as failed.

A participant MAY register its components to serve only some entries (`serve` in §13.4). The bus delivers a wake to the connection that serves the entry. If several do, it picks the primary component if connected, otherwise the earliest connection.

Wakes are rate-limited per (waker, entry) at a default of 10 per minute, and per entry by the entry's own `maxPerHour`. Excess wakes are refused and recorded.

### 10.3 Waking is the listener's decision

The bus never decides whether to wake a participant. It runs the listener; the listener calls `ctx.wake` or does not. So an expensive consumer, such as an app with a slow start-up or an agent that costs money per run, can put a cheap deterministic filter in front of itself. The entry's `maxPerHour` is the consumer's own cap on top of that.

### 10.4 Notifications

The bus includes a **Notifier**. `ctx.notify(n)` posts an OS notification on behalf of the notifying grantee.

```ts
type Notification = {
    title: string;                 // ≤ 80 characters
    body?: string;                 // ≤ 300 characters
    actions?: { id: string; label: string }[];  // ≤ 3 actions, labels ≤ 32 characters
    data?: unknown;                // ≤ 4 KiB JSON, returned with the action
};
```

- The bus renders the attribution itself (e.g. subtitle "from GmailTray", or "from automation 'Review ready'"). Notifiers cannot set it.
- On macOS, all notifications come from the bus's own app bundle. The bus registers notification categories for action sets as needed. On Linux, the bus uses the desktop notification service; where it does not support actions, the actions are available in the Owner UI's notification inbox.
- When the owner activates an action, the bus delivers a `NotificationAction` `{ notificationId, actionId, data, trace }` **only to the notifier**: to its `notificationAction` handler (hosted listeners, automations) or as an `invoke` to a connected component. Nobody else sees notification actions.
- **Action records.** For each notification with actions, the bus stores the notifier's identity, the content hash of the code that posted it (bundle or automation), the permitted action IDs, and an expiry (24 hours by default). An action is delivered only if the record has not expired, the notifier still holds `notify`, and the notifier's code has the same hash. Otherwise the bus discards the action and tells the owner it is stale. Each notification accepts **one** action: the first activation consumes the record atomically. Whatever the handler then does (wake, publish) is authorised against the notifier's grants at that moment.
- Participants need a `notify` grant. Automations need one too; it appears on their approval screen.
- The Owner UI keeps an inbox of recent notifications and their actions, and lets the owner mute any notifier.
- Notifications are rate-limited per notifier (default 10 per minute).

## 11. Consent

### 11.1 Capabilities

| Capability | Object | Allows |
|---|---|---|
| `observe` | topic + view | receive dispatch events |
| `respond` | topic + view | answer collect triggers |
| `transform` | topic + view | be a pipe step |
| `trigger` | topic | raise events on a topic one did not declare (only if `triggerableBy: granted`). On collect topics this includes receiving all answers. |
| `wake` | participant + entry | wake another participant's entry |
| `notify` | none | post OS notifications |
| `export` | topic + view + bridge | let a bridge carry the topic's events off the node (§14) |
| `import` | bridge + remote topic | accept a remote topic's events into the node (§14) |

Every participant holds, without a grant: triggering its own topics, listening to its own topics, waking its own entries, and its own KV namespace. The same applies to automations within `owner/<id>/…`.

### 11.2 Grants

A grant is `{ grantee, capability, object, schemaVersion, view, viewFields, policySnapshot, bundleHash, approvedAt, expiresAt? }`. `viewFields` and `policySnapshot` record what the owner saw, so that the bus can detect a publisher change that would widen the grant (§6.5). `bundleHash` (or the automation's content hash) binds the grant to the code it was approved for (§9.5).

Grants are held by grantees, not by individual listeners. A listener uses a grant through its subscription (§8.1).

### 11.3 Requests and approval

A participant lists requested capabilities in its manifest:

```json
"requests": [
  { "capability": "observe", "topic": "com.bearingkind.gmailtray/mail.received", "view": "headers",
    "reason": "Show unread counts for VIP senders." },
  { "capability": "wake", "target": "dev.taskflow/agent.run",
    "reason": "Start agent sessions from mail." }
]
```

- Each request has a `reason` shown to the owner.
- A request naming a topic or entry that does not exist yet is held as **pending** and offered to the owner when the topic or entry appears.
- The consent screen shows: the grantee's name, verified attributes or "unverified", description and docs link; then one row per request with the capability, object, view and the view's fields, the topic's or entry's documentation, the requested band, and the reason. Rows are approved individually.
- `transform`, `export`, and `wake` on other participants' entries are visually distinguished and need a separate confirmation.
- Default is deny. Nothing is pre-approved.
- Consent is asked at pairing and when a manifest or automation change adds requests or widens what an existing grant covers (§6.5). It is never asked per event.
- Requests appear in the Owner UI's request queue, not as modal dialogs. Requests a participant submits are rate-limited; a declined request is not offered again until the manifest version changes.

### 11.4 Two-sided evaluation

An operation that needs a grant is allowed only if both hold:

1. the topic's policy permits it (the view is in `grantableViews` for the capability, the band is in `bands`, the topic is `exportable`, and so on);
2. the owner granted it to the grantee, and the grant is not suspended or expired.

Policy is the ceiling; grants select below it. The Owner UI MUST NOT offer a grant that the policy forbids.

### 11.5 Authorization procedure

The bus decides every operation (trigger, delivery to a listener, wake, notify, export, import) with one procedure, evaluated at the moment the operation would take effect:

1. **Node state.** If the bus is globally paused, deny (`bus-paused`).
2. **Actors active.** The acting grantee (caller, or the listener's grantee) and, where there is one, the publisher of the topic or the owner of the wake entry, must be active (§5.4). Otherwise deny (`participant-disabled`).
3. **Object exists.** The topic or entry exists in the version referenced. Otherwise deny (`unknown-topic` / `unknown-entry`).
4. **Implicit right.** If the operation is covered by an implicit right (§11.1: the grantee's own topics, own entries, own KV), allow, subject to step 7.
5. **Policy ceiling.** The topic's policy permits the capability, view, band and destination. Otherwise deny (`policy-forbids`).
6. **Grant.** An unexpired, unsuspended grant exists for (grantee, capability, object, schema version, view), and its recorded `bundleHash`, view fields hash and entry contract match the current ones. Verification restrictions apply: an unverified grantee never passes for `transform` or `export`. Otherwise deny (`not-granted`).
7. **Limits.** Rate limits, size limits, hop and repetition limits, and node budgets (§12.3, §13.7). Otherwise deny with the matching code.

Policy and grants change only through the owner channel and through manifest installation (§9.5), both of which are atomic, so a decision never sees a half-applied change.

### 11.6 Revocation

Revoking a grant, suspending a participant or pausing the bus takes effect immediately for anything not yet started:

- queued dispatch events and pending retries for the affected listeners are discarded;
- held wakes from the affected grantee are discarded;
- actions on notifications posted under a revoked `notify` grant are no longer delivered.

Invocations already running may finish within their deadline.

## 12. Tracing and loop protection

### 12.1 Trace context

Every trace node (event, wake, notification, notification action) has an ID and a trace context `{ traceId, causedBy, hops }`:

- A trace node created with no cause starts a new trace: a new `traceId`, `causedBy: null`, `hops: 0`.
- A trace node created while handling another (a listener publishing, waking or notifying; a participant publishing with a trace token, §12.2) has the same `traceId`, `causedBy` set to the causing node's ID, and `hops` one more than the cause.
- A notification action is caused by the notification, but because a human chose it, it **resets `hops` to 0** while keeping the `traceId`. A human in the loop ends any automatic loop.

### 12.2 Trace tokens

Inside the listener runtime, the bus propagates trace context itself. Outside, it cannot know that an event a participant publishes was caused by a wake it received. Participants therefore pass a **trace token** along:

- Every wake and every event delivered to a connected component carries a `traceToken`. `publish`, `collect`, `pipe` and `wake` accept `traceToken`.
- When a participant starts child processes because of a wake (for example, Taskflow starting an agent session that later runs `tasktray` commands), it SHOULD put the token in the environment variable `BUS_TRACE_TOKEN`. Components SHOULD read `BUS_TRACE_TOKEN` and pass it on when publishing.
- A token is opaque to participants: the bus encrypts and authenticates `{ traceId, causedBy, hops, expiresAt }` with a node-local key (XChaCha20-Poly1305), so programs that see the token cannot read upstream IDs (§7.2). The bus rejects forged and expired tokens. Tokens expire after 24 hours by default.
- Tokens are not bound to a participant, because they are meant to pass from one participant to another (Taskflow to the TaskTray CLI in §17).

Trace propagation is cooperative. A participant that drops the token starts a new trace. That loses traceability and resets hop counting, which is why rate limits (§12.3) remain the backstop.

### 12.3 Loop protection

- **Hop limit**: a trace node whose `hops` would exceed 16 (owner-configurable) is refused, and the owner is notified.
- **Repetition**: if one listener is invoked more than 4 times within one trace without a notification action in between, further invocations in that trace are refused and the owner is notified.
- **Rate limits**: see §13.7. They also catch loops that escape tracing because a participant dropped the token.

### 12.4 Trace log

- The bus keeps envelope metadata (everything except `payload`) and listener outcomes (invoked, duration, outcome, woke, published, notified) for a bounded window: 7 days, at most 100 000 entries in total, and at most 20 000 entries per topic so that one busy topic cannot evict all others.
- Payloads and `ctx.log` messages are **not** retained by default. The owner MAY enable retention per topic for debugging.
- The Owner UI shows traces as chains, so the owner can follow a notification back to the event that started it.

## 13. Local API and node

### 13.1 Transport

- **Linux**: a Unix domain socket at `$XDG_RUNTIME_DIR/bearingkind-bus-api/api.sock`, mode `0600`, in a directory that contains nothing else. The owner socket (§13.2) and all bus storage live elsewhere. Flatpak participants need `--filesystem=xdg-run/bearingkind-bus-api:ro`; participants' documentation SHOULD say so. The read-only grant lets them connect but not remove or replace the socket. M2 (§20) includes a test on a packaged Flatpak that a participant can connect and cannot unlink or replace the endpoint.
- **macOS**: a Unix domain socket in the bus's per-user directory, for non-sandboxed participants. For sandboxed participants, including Mac App Store apps, a **loopback TCP** endpoint on `127.0.0.1`, reached with the standard outgoing-network entitlement.
- **Discovery on macOS loopback.** Sandboxed apps cannot read the bus's files, and Bonjour can be spoofed, so the bus listens on a fixed default port, **47823**, falling back to the next free port in 47823–47827. Participants probe that range and identify the bus by the authenticated handshake (§13.3). Any other process that occupies a port in the range fails the handshake and is ignored. A participant MAY let the user set a different port.
- **Other OS users.** Each OS user's bus binds its own port. The handshake makes a participant connect only to the bus whose key it paired with, and the bus accepts only components paired with it, so two users' buses cannot be confused.
- **Protocol**: WebSocket over mutually authenticated TLS 1.3 (§13.3), carrying JSON-RPC 2.0, on every transport including Unix sockets. Requests go from component to bus; the bus sends notifications (`event`, `invoke`, `cancel`, `wake`, `grantsChanged`) and the component answers invocations with `reply` and acknowledges deliveries, wakes and notification actions with `ack`.
- The bus MUST reject WebSocket handshakes that carry an `Origin` header, so web pages cannot reach it.

### 13.2 Owner channel

The Owner UI is part of the bus application and talks to the bus core in-process. The participant API has no method that creates, changes or revokes grants, approves pairings, or edits automations. The owner CLI (§13.6) uses a separate socket, and every change it makes requires OS user authentication (macOS LocalAuthentication; Linux polkit). Participants cannot reach the owner channel.

### 13.3 Handshake

Every connection is TLS 1.3 with mutual authentication, using self-signed certificates whose keys are the node key (bus side) and the component key (component side), both Ed25519. Certificate chains are not used; each side checks the peer's public key directly:

1. The component accepts the bus only if the bus's public key is the one it pinned at pairing. Before pairing, it accepts any key and proceeds to pairing (§5.1).
2. The bus accepts the component only if its public key is paired with this node, or, for an unpaired key, only during an enrollment window or over a Unix socket (§5.1). It then re-checks verified attributes where available (§5.2).
3. Both sides agree on a protocol version with `hello` (Appendix B).

The pairing code is derived on each side from the TLS exporter (RFC 8446 §7.5, label `EXPORTER-bearingkind-bus-pairing`, 32 bytes, reduced to 6 decimal digits). A process that relays the connection terminates two TLS sessions with different exporter values, so the codes differ and the owner sees the mismatch. After pairing, a relay cannot complete the handshake at all, because it holds neither pinned key.

Because the channel is encrypted and bound to both keys, a process that occupies a port in the discovery range can neither read traffic nor impersonate either side.

### 13.4 Methods

| Method | Purpose |
|---|---|
| `hello` | protocol version negotiation |
| `pair` | start pairing (§5.1) |
| `register(manifest, bundle?)` | submit a new manifest version; returns grant and pending-request state |
| `unregister` / `setEnabled(enabled)` | lifecycle (§5.4) |
| `serve({ listeners?, wakeEntries? })` | declare which connected listeners and wake entries this connection serves |
| `subscribe(listenerId)` / `unsubscribe(listenerId)` | activate or deactivate a connected listener |
| `publish(topic, payload, opts)` | dispatch trigger (§8.2) |
| `collect(topic, payload, opts)` | collect trigger (§8.3) |
| `pipe(topic, payload, opts)` | pipe trigger (§8.4) |
| `wake(target, payload, opts)` | wake an entry (own entries, or others' with a `wake` grant, §10) |
| `reply(invocationId, result)` | answer a collect or pipe invocation |
| `ack(id, outcome)` | acknowledge one delivery, wake or notification action by its ID |
| `kv.get` / `kv.set` / `kv.delete` / `kv.list` / `kv.compareAndSet` | the participant's KV namespace (§9.4) |
| `grants()` | the participant's grants and pending requests, so the app's settings screen can show them |

Parameter and result schemas and error codes are in Appendix B.

### 13.5 Node installation and storage

- **macOS**: the bus is a bundled, notarized application. It runs at login through a login item (`SMAppService`). Its storage (consent store, bundles, automations, trace log, node key) is in its own container. The node key and the store's integrity key are in the keychain, and the bus authenticates the consent store with the integrity key so that tampering is detected at start-up.
- **Linux**: a systemd user unit. Storage is under `$XDG_DATA_HOME/bearingkind-bus`, mode `0700`. The node key is in the Secret Service where available.
- Within the threat model (§4.3), these measures detect tampering but do not prevent it.

### 13.6 Owner CLI

`busctl` (working name) gives headless and terminal access to the owner channel: listing and approving pairing and grant requests, managing automations, pausing, and reading traces. On a headless Linux node, it is the only consent surface.

### 13.7 Limits and rate limits

Default limits, all owner-configurable:

| Item | Default |
|---|---|
| Participants | 200 |
| Listeners per participant | 32 |
| Automations | 200 |
| Manifest size | 256 KiB |
| Bundle size | 2 MiB compressed, 4 MiB expanded, 256 entries |
| Payload size | 64 KiB |
| KV namespace | 1 MiB |
| Publish rate per participant | 100 events/s |
| Publish rate per (participant, topic) | 20 events/s |
| Invocations per listener | 600/min |
| Collect and pipe triggers per caller | 10/s |
| Wakes per (waker, entry) | 10/min, plus the entry's `maxPerHour` |
| Notifications per notifier | 10/min |
| Pairing requests | 5/hour per process, 20/hour total |

Excess is refused, recorded, and reported to the caller with the `rate-limited` error.

**Node-wide budgets.** Per-item limits do not bound the bus as a whole, so the router also enforces:

| Budget | Default |
|---|---|
| Queued payload bytes, all listeners | 64 MiB |
| Queued payload bytes per listener | 4 MiB |
| In-flight invocations, all listeners | 64 |
| In-flight collect and pipe triggers | 32 |
| Buffered reply bytes, all in-flight collects and pipes | 16 MiB |

When a budget is exhausted, the bus sheds load in this order: it first drops the oldest queued dispatch events of the listeners with the largest queues (recorded as drops), then refuses new collect and pipe triggers with `overloaded`, then refuses new publishes with `overloaded`. Callers see `overloaded` only for work the bus did not accept; work already accepted is never silently lost without a trace-log entry.

### 13.8 When the bus is not running

Calls fail fast with `bus-unavailable`. Client SDKs MAY reconnect with backoff, but MUST NOT queue events indefinitely; an event that cannot be published within its intended expiry is discarded by the publisher. Participant apps MUST work fully without the bus (§16).

### 13.9 Client SDK

The reference TypeScript client mirrors `@kuindji/reactive`'s vocabulary: `bus.on(listenerId, handler)`, `bus.trigger(topic, payload)`, `bus.collect(topic, payload).all()` / `.merge()` / `.first()`, `bus.pipe(topic, payload)`. It handles pairing, the handshake, reconnection and trace tokens. Swift and Python clients are expected later.

## 14. Remote transport (bridges)

This section fixes the model and the envelope fields remote transport needs, so v1 does not preclude it. Bridges are not part of v1 (§20). Remote collect and remote pipe are not specified yet.

### 14.1 Model

A bridge is a participant whose job is moving events between this node and something else. The bus core does not know what is on the other side. It may be the owner's other machine over Tailscale, a cloud host running agents, or a NATS cluster. The topology is the owner's choice.

The canonical remote peer is **another node**. A cloud agent that wants bus events runs a node (or a minimal node implementation) and is a participant there. Remote communication is therefore node to node, and remote listeners follow the same rules on their own node.

### 14.2 Node identity and signing

- Each node has an Ed25519 key pair generated at install and stored as in §13.5. The node ID is derived from the public key.
- An event leaving the node is first turned into an immutable **export envelope**: `{ id, topic, schemaVersion, mode, source, time, expiresAt, trace: { traceId, hops }, payload }`, where `topic` is the origin topic name, `payload` is already projected to the exported view, and `trace` omits `causedBy`. The origin node signs exactly this representation: `signature = { keyId, alg: "ed25519", value }`, over its RFC 8785 (JCS) canonical serialization.
- No later step changes the export envelope. The receiving node keeps it as received, verifies it, and applies its local namespace and any alias (§14.3) outside the signed data.
- A receiving node MUST verify the signature against a node key the owner has paired (§14.3) and reject events from unknown or mismatched origins.

### 14.3 Pairing, export and import

- The owner pairs nodes explicitly, on both sides, with the same numeric-comparison scheme as §5.1. Pairing alone allows nothing.
- **Export**: events of a topic leave the node only if the topic's policy has `exportable: true` and the owner granted `export` for that topic and view to that bridge. Exported payloads are projected to the granted view.
- **Import**: an imported event is delivered locally only if the owner has granted `import` for that remote topic to the bridge that carried it, and the grant is active. Imported events appear under `@<origin-node-id>/<original-topic>` and cannot be mistaken for local topics. The owner MAY alias an imported topic to a local name; listeners then subscribe to the alias and still see the true `source`.
- Imported topics are never exportable, so an event cannot be re-exported past the origin's ceiling.
- Bridges cannot publish on local topics except through import.

### 14.4 Dispatch across nodes

Remote dispatch is at least once. The receiving node de-duplicates by (`source.node`, `id`) for at least the event's lifetime, and drops events that are already expired on arrival. Trace context crosses nodes unchanged and hops keep counting.

### 14.5 Transport adapters

The bridge interface is small (send an envelope, receive an envelope, report peer status), so bridges can be built over existing infrastructure. Planned reference bridges: a direct node-to-node WebSocket-over-TLS bridge, and a NATS bridge that maps topics to subjects.

## 15. Reserved `bus/` topics

| Topic | Mode | Meaning |
|---|---|---|
| `bus/participant.registered` | dispatch | a participant was paired and approved |
| `bus/participant.removed` | dispatch | a participant was removed |
| `bus/loop.detected` | dispatch | a hop or repetition limit was hit (§12.3) |

`bus/` topics need grants like any other topic: the information about what is installed is itself sensitive. Participants learn about their own grant changes through `grantsChanged`, not through a topic.

A catalogue of shared, bus-defined topics for common cross-app concepts is future work (§19).

## 16. Transparency and distribution

- The bus is installed separately and does nothing until the owner installs it. Participant apps MUST work fully without it.
- A participant's bus support MUST be off by default and enabled by the owner in that participant's own settings. That screen SHOULD show the pairing code when pairing, link to the participant's bus documentation, and list its current grants (`grants()`).
- A participant MUST document every topic it publishes and every wake entry it exposes. The manifest's `doc` fields are the minimum; `docsUrl` SHOULD point to fuller documentation.
- The Owner UI is the one place to see what the bus does on this machine: participants, topics, grants, automations, recent activity.
- The bus runs third-party listener code and is therefore distributed outside the Mac App Store (notarized download, open source). Participants MAY be App Store apps. They connect over the loopback endpoint and do not execute bus code.

## 17. Worked example

The owner wants this: when Lupe emails, an agent turns the email into a task. Tasks tagged `agent` get worked on in Taskflow. When the work is done and moved to review, the owner gets a notification and can approve from it.

Participants: GmailTray (`com.bearingkind.gmailtray`), TaskTray (`com.bearingkind.tasktray`, with its CLI as a second component), Taskflow (`dev.taskflow`). None of them knows about the others.

**Declared by participants:**

- GmailTray: dispatch topic `mail.received` with views `headers` and `full`.
- TaskTray: dispatch topics `task.created` and `task.status-changed`; wake entry `task.update` (`{ taskId, status }`).
- Taskflow: wake entry `agent.run` (`{ project, prompt, label }`, `maxPerHour: 20`).

**Automation `lupe-mail`** (grants: `observe` `mail.received` view `headers`; `wake` `dev.taskflow/agent.run`):

```js
export const meta = { /* as in §9.6 */ };

export default {
    async dispatch(event, ctx) {
        const { from, threadId } = event.payload;
        if (!from.toLowerCase().endsWith("<lupe@example.com>")) return;
        await ctx.wake({ participant: "dev.taskflow", entry: "agent.run" }, {
            project: "inbox",
            prompt: `Read Gmail thread ${threadId} and create a TaskTray task for it.`,
            label: "Mail from Lupe",
        });
    },
};
```

The automation passes only the thread ID, not the subject. The agent then reads the thread through GmailTray's own access controls (§7.4), and the bus never pastes untrusted text into a prompt on the agent's behalf.

**Automation `agent-tasks`** (grants: `observe` `task.created`; `wake` `dev.taskflow/agent.run`) wakes `agent.run` for tasks carrying the `agent` attribute.

**Automation `review-ready`** (grants: `observe` `task.status-changed`; `notify`; `wake` `com.bearingkind.tasktray/task.update`):

```js
export default {
    async dispatch(event, ctx) {
        const { taskId, title, status } = event.payload;
        if (status !== "review") return;
        await ctx.notify({
            title: "Task ready for review",
            body: title,
            actions: [{ id: "approve", label: "Approve" }, { id: "reopen", label: "Reopen" }],
            data: { taskId },
        });
    },
    async notificationAction(action, ctx) {
        const status = action.actionId === "approve" ? "done" : "todo";
        await ctx.wake({ participant: "com.bearingkind.tasktray", entry: "task.update" },
            { taskId: action.data.taskId, status });
    },
};
```

**Chain** (trace T):

| Step | Trace node | hops |
|---|---|---|
| 1 | GmailTray publishes `mail.received` | 0 |
| 2 | `lupe-mail` wakes `dev.taskflow/agent.run`; Taskflow starts an agent session with `BUS_TRACE_TOKEN` set | 1 |
| 3 | The agent runs the `tasktray` CLI, which passes the token on; TaskTray publishes `task.created` | 2 |
| 4 | `agent-tasks` wakes `agent.run` again | 3 |
| 5 | The agent finishes and moves the task to review; TaskTray publishes `task.status-changed` | 4 |
| 6 | `review-ready` posts the notification | 5 |
| 7 | The owner clicks *Approve* (notification action, hops reset) | 0 |
| 8 | `review-ready` wakes `com.bearingkind.tasktray/task.update` | 1 |

The Owner UI shows all of trace T, from the notification back to Lupe's email. No participant had to know about another; the owner's automations did the wiring, under explicit grants. Whether a woken Taskflow session runs an agent is invisible to the bus.

## 18. Relation to `@kuindji/reactive`

| reactive | bus |
|---|---|
| `trigger` / `emit` | `publish` (dispatch) |
| `first`, `last`, `all`, `merge`, `concat`, `firstNonEmpty` | collect strategies (§8.3) |
| `pipe` | pipe (§8.4) |
| `alwaysFirst` / `alwaysLast` | bands (§8.1) |
| `limit`, `start`, `tags`, `filter` | not carried over; listeners filter in code |
| `untilTrue` / `untilFalse` | not in v1 (§19) |
| `async` | all bus invocations are asynchronous |

## 19. Open questions

1. **Name.** `bearingkind-bus` is a placeholder.
2. **Listener runtime.** v1 uses QuickJS-ng in sandboxed worker processes. Alternatives: V8 isolates (faster, larger), WebAssembly components (language-neutral, heavier to author), or both.
3. **Schema language.** JSON Schema (restricted) is proposed for interoperability. TypeScript-first authoring with generated JSON Schema may be friendlier.
4. **Stop-propagation dispatch.** reactive's `untilTrue`/`untilFalse` invoke listeners in order and stop at a result. Across processes this means sequential dispatch with veto power. Whether to add it, and how to present that power on consent screens, is open.
5. **Topic catalogue.** Whether and how to define shared `bus/` topics for cross-app concepts without a central authority.
6. **Windows support**: local transport, identity and launch mechanisms.
7. **Remote collect and pipe**: how a bridge carries invocations and replies, and how nodes advertise what they can answer.
8. **Grant templates.** Whether participants may offer pre-filled grant bundles without weakening default-deny.
9. **Multiple schema versions.** Whether a topic should publish several versions concurrently, and how an envelope would carry them.
10. **Persistent queues.** Whether dispatch queues should survive bus restarts.

## 20. v1 scope and milestones

v1 is single-node, on macOS and Linux, with: the local API, pairing, dispatch, collect and pipe, hosted and connected listeners, automations, KV, wake entries, the Notifier, consent with views, tracing and loop protection, limits, the Owner UI, the owner CLI and the TypeScript client SDK.

Not in v1: bridges and remote transport (§14 fixes the model only), Windows, WebAssembly listeners, the shared topic catalogue, Swift and Python SDKs.

Milestones:

1. **M1, the §17 path on macOS**: pairing and handshake, dispatch, automations, wake, Notifier, consent, tracing, limits, Owner UI.
2. **M2, Linux**: transport, identity, launch, owner CLI as the consent surface on headless nodes.
3. **M3, collect.**
4. **M4, pipe.**
5. **M5, bridges** (after a revision of §14).

---

## Appendix A. Types

```ts
type Envelope = {
    id: string;
    topic: string;
    schemaVersion: number;
    mode: "dispatch" | "collect" | "pipe";
    source: { node: string; participant: string; verified: boolean };
    time: string;          // RFC 3339
    expiresAt: string;     // RFC 3339
    trace: { traceId: string; hops: number };   // as delivered to listeners (§7.2)
    payload: unknown;      // projected to the grantee's view
};

type Notification = {
    title: string;
    body?: string;
    actions?: { id: string; label: string }[];
    data?: unknown;
};

type NotificationAction = {
    notificationId: string;
    actionId: string;
    data?: unknown;
    trace: { traceId: string; hops: number };
};

declare const unchanged: unique symbol;
type Unchanged = typeof unchanged;

type PipeAbort = { readonly abort: true; readonly reason?: string };
```

## Appendix B. Wire protocol

All messages are JSON-RPC 2.0 over WebSocket over mutually authenticated TLS 1.3 (§13.3).

### B.1 Version negotiation

```ts
// component → bus
hello({ versions: number[] }) → { version: number }
```

The current protocol version is 1. The bus picks the highest version both support, or fails with `unsupported-version`.

### B.2 Component → bus

```ts
pair({ manifest: Manifest }) → { pairingId: string }   // key comes from the TLS session; each side derives the code itself (§5.1)
// pairing outcome arrives as the notification paired({ pairingId, approved: boolean })
register({ manifest: Manifest; bundle?: string /* base64 zip */ }) → { grants: Grant[]; pending: Request[] }
unregister({}) → {}
setEnabled({ enabled: boolean }) → {}
serve({ listeners?: string[]; wakeEntries?: string[] }) → {}
subscribe({ listenerId: string }) → {}
unsubscribe({ listenerId: string }) → {}
publish({ topic: string; payload: unknown; expiresInMs?: number; traceToken?: string }) → { eventId: string }
collect({ topic: string; payload: unknown; strategy: Strategy; timeoutMs?: number; traceToken?: string }) → CollectResult
pipe({ topic: string; payload: unknown; timeoutMs?: number; traceToken?: string }) → PipeResult
wake({ participant: string; entry: string; payload: unknown; traceToken?: string }) → { wakeId: string }
reply(
    | { invocationId: string; answer: unknown }            // collect
    | { invocationId: string; abstain: true }              // collect
    | { invocationId: string; patch: object }              // pipe: fields of the view to replace
    | { invocationId: string; unchanged: true }            // pipe
    | { invocationId: string; abort: { reason?: string } } // pipe, only with pipe.allowAbort
    | { invocationId: string; error: string }
) → {}
ack({ id: string /* deliveryId, wakeId or actionDeliveryId */; outcome: "ok" | "error"; error?: string }) → {}
kv.get({ key: string }) → { value: unknown | null }
kv.set({ key: string; value: unknown }) → {}
kv.delete({ key: string }) → {}
kv.list({ prefix?: string }) → { keys: string[] }
kv.compareAndSet({ key: string; expected: unknown; value: unknown }) → { ok: boolean }
grants({}) → { grants: Grant[]; pending: Request[] }
```

### B.3 Bus → component (notifications)

```ts
event({ deliveryId: string; listenerId: string; envelope: Envelope; traceToken: string })   // answer with ack(deliveryId)
invoke({ invocationId: string; listenerId: string; mode: "collect" | "pipe"; envelope: Envelope; deadline: number; traceToken: string })  // answer with reply
action({ actionDeliveryId: string; action: NotificationAction; traceToken: string })  // answer with ack(actionDeliveryId)
cancel({ invocationId: string })
wake({ wakeId: string; entry: string; payload: unknown; source: string; traceToken: string })  // answer with ack(wakeId)
paired({ pairingId: string; approved: boolean })
grantsChanged({ grants: Grant[]; pending: Request[] })
```

### B.4 Error codes

| Code | Meaning |
|---|---|
| `unsupported-version` | no common protocol version |
| `not-paired` | the component key is not paired with this bus |
| `identity-mismatch` | verified attributes do not match the binding (§5.3) |
| `not-granted` | the operation needs a grant the caller does not hold |
| `policy-forbids` | the topic's policy does not allow the operation |
| `invalid-payload` | schema validation failed |
| `too-large` | a size limit was exceeded |
| `rate-limited` | a rate limit was exceeded |
| `overloaded` | a node-wide budget is exhausted (§13.7) |
| `hop-limit` | the trace's hop or repetition limit was hit |
| `unknown-topic` / `unknown-entry` | no such topic or wake entry |
| `participant-disabled` | the participant is disabled or suspended |
| `bus-paused` | the bus is globally paused |
| `bus-unavailable` | client-side: the bus cannot be reached |
| `invalid-trace-token` | forged or expired trace token |

## Appendix C. Manifest

The manifest is normative in this form. Unknown fields are rejected, so that a manifest means the same thing to every bus version that accepts it.

```ts
type Manifest = {
    manifestVersion: 1;                    // format version of this document
    id: string;                            // participant ID (§5.3)
    name: string;                          // ≤ 64 characters, shown to the owner
    version: string;                       // the participant's own version; a new value = a new manifest version
    description: string;                   // ≤ 500 characters
    docsUrl?: string;
    component: string;                     // which component submits this manifest: "primary" or a key of `components`
    components?: Record<string, {          // additional components (§5.3)
        name: string;                      // e.g. "TaskTray CLI"
        macosSigningIdentifier?: string;   // required for verified macOS participants
    }>;
    launch?: {                             // launch target (§10.2); without it, the participant cannot be woken while not running
        macos?: { bundleId: string };      // the installation URL is recorded by the bus at pairing
        linux?: { flatpak: string } | { snap: string } | { dbusName: string } | { systemdUnit: string } | { command: string[] };
    };
    topics?: TopicDeclaration[];
    listeners?: ListenerDeclaration[];
    wakeEntries?: WakeEntry[];
    requests?: Request[];
};

type TopicDeclaration = {
    name: string;                          // local name; the full name is `${id}/${name}`
    mode: "dispatch" | "collect" | "pipe";
    schemaVersion: number;
    schema: JsonSchema;                    // §6.4; `$ref` into the bundle allowed
    resultSchema?: JsonSchema;             // collect only
    views?: Record<string, string[]>;      // view name → top-level fields
    policy?: Partial<TopicPolicy>;         // §6.3
    doc: string;
};

type ListenerDeclaration = {
    id: string;
    module?: string;                       // path inside the bundle; absent = connected listener (§9.1)
    subscribe: { topic: string; view: string }[];
    band?: "first" | "normal" | "last";    // a request (§8.1)
    timeoutMs?: number;
    retry?: { max: 1 | 2 | 3 };            // dispatch only
};

type WakeEntry = {
    name: string;
    schema: JsonSchema;
    doc: string;
    maxPerHour: number;
    activates?: boolean;                   // default false
};

type Request =
    | { capability: "observe" | "respond" | "transform"; topic: string; view: string; reason: string }
    | { capability: "trigger"; topic: string; reason: string }
    | { capability: "wake"; target: string /* "<participant>/<entry>" */; reason: string }
    | { capability: "notify"; reason: string }
    | { capability: "export"; topic: string; view: string; bridge: string; reason: string }
    | { capability: "import"; bridge: string; remoteTopic: string; reason: string };

type Grant = Request & {
    grantee: string;
    schemaVersion?: number;
    viewFields?: string[];
    viewSchemaHash?: string;
    entryContractHash?: string;
    policySnapshot?: Partial<TopicPolicy>;
    bundleHash?: string;
    approvedAt: string;
    expiresAt?: string;
    suspended: boolean;
};
```

### C.1 Example: TaskTray app and CLI (§17)

The app submits:

```json
{
  "manifestVersion": 1,
  "id": "com.bearingkind.tasktray",
  "name": "TaskTray",
  "version": "2.3.0",
  "description": "Tasks in the menu bar. Publishes task events when 'BearingKind Bus' is enabled in Settings.",
  "docsUrl": "https://bearingkind.com/tasktray/bus",
  "component": "primary",
  "components": { "cli": { "name": "TaskTray CLI", "macosSigningIdentifier": "com.bearingkind.tasktray.cli" } },
  "launch": { "macos": { "bundleId": "com.bearingkind.tasktray" } },
  "topics": [
    {
      "name": "task.created", "mode": "dispatch", "schemaVersion": 1,
      "schema": { "$ref": "schemas/task.json" },
      "views": { "summary": ["taskId", "title", "attributes"] },
      "policy": { "grantableViews": { "observe": ["summary", "full"] } },
      "doc": "Emitted once when a task is created, from the app or the CLI."
    },
    {
      "name": "task.status-changed", "mode": "dispatch", "schemaVersion": 1,
      "schema": { "$ref": "schemas/task-status.json" },
      "doc": "Emitted when a task's status changes."
    }
  ],
  "wakeEntries": [
    {
      "name": "task.update", "maxPerHour": 60,
      "schema": { "type": "object", "required": ["taskId", "status"], "additionalProperties": false,
                  "properties": { "taskId": { "type": "string" }, "status": { "enum": ["todo", "review", "done"] } } },
      "doc": "Sets a task's status. Does not open a window."
    }
  ]
}
```

The CLI submits the same manifest with `"component": "cli"` and no bundle. Its pairing is presented to the owner as a join (§5.3). When the CLI publishes `task.created`, it passes the `BUS_TRACE_TOKEN` it inherited, if any (§12.2).
