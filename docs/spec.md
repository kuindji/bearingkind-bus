# bearingkind-bus specification

**Working name.** `bearingkind-bus` is a placeholder; the final name is undecided.
**Status:** Draft 0.1, 2026-12-05. Not yet implemented.

The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are used as in RFC 2119.

---

## 1. Motivation

Applications on a desktop that want to cooperate must, today, know about each other: an app that wants to react to new mail has to integrate with a specific mail app's API, URL scheme, AppleScript dictionary or D-Bus interface. Every integration is point-to-point.

Inside a single program this problem is long solved by an event bus: a component announces what happened, and whoever cares subscribes, without either side naming the other. `@kuindji/reactive` implements such a bus with three interaction modes:

- **dispatch**: announce. Every listener is notified.
- **collect**: ask. Listeners answer, and the caller combines the answers (`first`, `all`, `merge`, …).
- **pipe**: pass data through listeners in order, each one transforming it.

This project brings those three modes to the operating-system level, between independent applications, scripts and agents on one machine, and optionally across machines.

No mainstream OS provides this. Android intents and ordered broadcasts come closest; D-Bus, macOS distributed notifications, XPC, Plan 9's plumber and the Windows hook chain each cover a fragment. The bus is therefore an installable service, not an OS feature.

## 2. Goals and non-goals

### 2.1 Goals

1. **Decoupling.** A publisher announces events about its own domain. It does not know who listens. A listener knows a topic and its schema, never the identity of other listeners.
2. **Three modes.** Dispatch, collect and pipe are first-class, with semantics close to `@kuindji/reactive`.
3. **Consent.** Nothing flows without an explicit, revocable grant by the machine's owner, and within limits set by the topic's publisher.
4. **Hosted listeners.** Listeners are small pieces of code executed by the bus in a sandbox, with strict time limits. An application does not need to be running for its listener to run. The listener decides whether to wake its application.
5. **Agnostic delivery.** The bus does not know or care what a listener does or what kind of program stands behind it (an app, a script, an AI agent). Its job is delivery according to consents.
6. **Traceability.** Every event can be traced back through the chain of events that caused it.
7. **Optional remote transport.** Events may cross machine boundaries through pluggable bridges. The bus core does not know where a bridge sends events.
8. **Transparency.** The bus is a separately installed, opt-in, documented service. Participating applications advertise their bus support; nothing is hidden.

### 2.2 Non-goals

- **Not an agent framework.** The bus has no notion of agents, prompts, tools or models.
- **Not a durable log or message broker.** No replay from offset, no consumer groups, no exactly-once. Events are short-lived notifications with an expiry.
- **Not a workflow engine.** Chains of reactions emerge from independent listeners; the bus does not define flows.
- **Not an RPC system.** Participants do not call each other's methods through the bus. The only directed operation is *wake* (§9), which hands a payload to a participant's declared entry point.
- **Not a replacement for OS IPC.** Apps that already integrate directly keep doing so.
- **Not multi-user.** One bus instance serves one OS user session.

## 3. Terminology

| Term | Meaning |
|---|---|
| **Owner** | The human who owns the user account the bus runs in. The sole source of grants. |
| **Node** | One running bus instance (one per user session per machine). |
| **Participant** | A program registered with the bus via a manifest: an application, a CLI tool, a bridge. Identified by a reverse-DNS **participant ID**. |
| **Topic** | A named, schema-typed event channel owned by one participant (its **topic owner**). |
| **Event** | One message on a topic, wrapped in an **envelope** (§6). |
| **Trigger** | Publishing an event on a topic, in the topic's mode. |
| **Listener** | A unit of code that receives events of one or more topics. Either **hosted** (run by the bus in a sandbox) or **connected** (code inside a running participant, subscribed over the local API). |
| **Automation** | A hosted listener authored by the owner, not shipped by any participant (§8.5). |
| **Grant** | A recorded consent from the owner allowing a specific grantee a specific capability (§10). |
| **Wake** | Delivery of a payload to a participant's declared entry point, launching it if needed (§9). |
| **Bridge** | A participant that moves events between this node and something outside it (§13). |

## 4. Architecture overview

```
 ┌───────────────────────────── node (one per user session) ─────────────────────────────┐
 │                                                                                         │
 │   Local API ◄──────── participants (apps, CLIs, bridges)  ── connected listeners        │
 │      │                                                                                  │
 │   Router ── Consent store ── Topic registry ── Trace log                               │
 │      │                                                                                  │
 │   Listener runtime (sandbox): hosted listeners + automations, per-invocation deadline  │
 │      │                                                                                  │
 │   Wake dispatcher ──► OS launch mechanisms / running participants                      │
 │   Notifier ──► OS notifications, actions back as events                                 │
 │                                                                                         │
 │   Owner UI: consent screens, grants, topics, activity/trace view, automations           │
 └─────────────────────────────────────────────────────────────────────────────────────────┘
```

Components:

- **Local API** (§12): how participants register, publish, trigger, subscribe, and read/write their key-value store.
- **Router**: resolves a trigger to the set of eligible listeners, filtered by grants and topic policy, and applies mode semantics (§7).
- **Topic registry**: topics, schemas and topic policies, sourced from participant manifests.
- **Consent store**: grants (§10).
- **Trace log**: metadata of recent events and listener outcomes (§11).
- **Listener runtime** (§8): executes hosted listeners and automations.
- **Wake dispatcher** (§9) and **Notifier** (§9.4).
- **Owner UI**: the place where the owner reads about, approves, inspects and revokes everything.

## 5. Participants, topics and schemas

### 5.1 Participant identity

A participant has:

- a **participant ID** in reverse-DNS form, e.g. `com.bearingkind.gmailtray`;
- a **manifest** (§5.4);
- a **verified identity** where the platform permits (§12.2): on macOS the code-signing team ID and bundle ID; on Linux the executable path and its content hash.

The bus MUST bind grants to the verified identity recorded at consent time, not merely to the claimed participant ID. A participant whose identity cannot be verified MUST be shown as **unverified** in the Owner UI, and every consent screen concerning it MUST say so.

### 5.2 Topics

A topic name is `<participant-id>/<local-name>`, e.g. `com.bearingkind.gmailtray/mail.received`. Only the participant whose ID prefixes the name may declare the topic. The `bus/` prefix is reserved for topics defined by the bus itself (§14).

Each topic declares:

- **mode**: exactly one of `dispatch`, `collect`, `pipe`. A topic does not change mode.
- **schema**: a JSON Schema (draft 2020-12) for the payload, with an integer **schema version**. A collect topic additionally declares a **result schema**. For a pipe topic the output schema equals the input schema.
- **views** (optional): named projections of the payload, each listing the top-level fields it exposes, e.g. `headers` = `{from, subject, receivedAt}` and `full` = all fields. A view is the unit of field-level consent. A topic without declared views has one implicit view `full`.
- **policy** (§5.3).
- **documentation**: a human-readable description of when the event occurs and what each field means. The Owner UI MUST show it on consent screens.

Schema evolution: within one schema version, changes MUST be backward compatible (new optional fields only). An incompatible change requires a new version; a topic MAY publish several versions concurrently and listeners declare which version they consume. A view always references fields of a specific version.

### 5.3 Topic policy

The topic owner declares the most that may ever happen on its topic. Owner grants (§10) can only narrow it.

| Policy field | Values | Default |
|---|---|---|
| `triggerableBy` | `owner-only` \| `granted` | `owner-only` |
| `listenableViews` | per capability (`observe` / `respond` / `transform`), the views that may be granted | all views for the topic's own capability |
| `exportable` | whether events may be granted to leave the node via a bridge (§13) | `false` |
| `maxTimeoutMs` | upper bound for listener deadlines on this topic | bus default (§7.5) |
| `pipe.onStepFailure` | `skip` \| `abort` | `skip` |
| `pipe.allowAbort` | whether pipe steps may abort the chain | `false` |
| `pipe.allowRemoteSteps` | whether a pipe step may run on another node | `false` |
| `collect.allowRemote` | whether remote listeners may respond | `false` |

`triggerableBy: granted` turns a topic into a shared channel: other participants, once granted `trigger`, may raise events on it. Typical for collect topics ("who can answer this query?").

### 5.4 Manifest

A manifest is a JSON document a participant submits at registration. Example (abridged):

```json
{
  "id": "com.bearingkind.gmailtray",
  "name": "GmailTray",
  "version": "1.4.0",
  "description": "Gmail in the menu bar. Publishes mail events when you enable 'BearingKind Bus' in Settings.",
  "docsUrl": "https://bearingkind.com/gmailtray/bus",
  "topics": [
    {
      "name": "mail.received",
      "mode": "dispatch",
      "schemaVersion": 1,
      "schema": { "$ref": "schemas/mail.received.v1.json" },
      "views": { "headers": ["account", "from", "subject", "receivedAt", "threadId"] },
      "policy": { "listenableViews": { "observe": ["headers", "full"] }, "exportable": true },
      "doc": "Emitted once per new message in an enabled account's inbox."
    }
  ],
  "listeners": [],
  "wakeEntries": [
    {
      "name": "open-thread",
      "schema": { "type": "object", "required": ["threadId"], "properties": { "threadId": { "type": "string" } } },
      "doc": "Opens the given thread in GmailTray."
    }
  ],
  "wake": { "macos": { "bundleId": "com.bearingkind.gmailtray" } }
}
```

Fields: `topics` (§5.2), `listeners` (hosted listeners shipped by this participant, §8), `wakeEntries` (§9), `wake` (platform launch information, §9.2), and `requests`, the capabilities this participant asks the owner to grant (§10.3). Listener code is referenced by path inside a **listener bundle** submitted with the manifest; the bus records each bundle's content hash.

A participant that changes its manifest MUST re-register. If the new manifest requests anything not already granted, the new requests go through consent; everything else continues uninterrupted. Removed requests revoke the corresponding grants automatically.

## 6. Events and the envelope

Every event travels in an envelope:

```json
{
  "id": "01JEXAMPLE7Q4Z9V5W6X7Y8Z9A0",
  "topic": "com.bearingkind.gmailtray/mail.received",
  "schemaVersion": 1,
  "mode": "dispatch",
  "source": { "node": "n_7f3a…", "participant": "com.bearingkind.gmailtray", "verified": true },
  "time": "2026-12-05T11:40:02.113Z",
  "expiresAt": "2026-12-05T12:40:02.113Z",
  "trace": { "traceId": "4bf92f3577b34da6a3ce929d0e0e4736", "causedBy": null, "hops": 0 },
  "payload": { },
  "signature": null
}
```

| Field | Set by | Notes |
|---|---|---|
| `id` | bus | ULID; unique per node; with `source.node` globally unique. |
| `topic`, `schemaVersion`, `mode` | publisher / bus | Bus validates the payload against the schema and rejects invalid events. |
| `source` | bus | Never taken from the publisher's claim. `verified` mirrors §5.1. |
| `time` | bus | Acceptance time. |
| `expiresAt` | publisher, bounded by bus | Default and maximum are configurable (default 1 h, max 7 d). An expired event MUST NOT be delivered. |
| `trace` | bus | See §11. |
| `payload` | publisher | Max 64 KiB serialized by default. Larger content is referenced, e.g. by an ID the listener's own app can resolve. |
| `signature` | bus | Present when the event left or entered the node through a bridge (§13.2). |

The bus never interprets payloads beyond schema validation and view projection.

**Provenance.** A listener always receives the envelope's `source` alongside the payload. Deciding how far to trust payload content (for example, text from an email reaching an AI agent) is the listener's responsibility, not the bus's. The bus's contribution is that `source` is truthful.

## 7. Delivery modes

### 7.1 Listener eligibility and order

For a trigger on topic *T*, the eligible listeners are those subscribed to *T* (in a schema version the event is published in) whose grants allow the topic's capability (`observe` for dispatch, `respond` for collect, `transform` for pipe) in at least one view. Each receives the payload projected to its granted view.

Where order matters (collect strategies that depend on order, and pipe), listeners are ordered by:

1. **band**: `first`, `normal`, `last` (declared by the listener, mirroring `alwaysFirst`/`alwaysLast` in `@kuindji/reactive`);
2. within a band, an **owner-defined order** editable in the Owner UI; new listeners are appended.

### 7.2 Dispatch

- `publish(topic, payload)` returns once the bus has validated and accepted the event. It does not wait for listeners.
- Each eligible listener is invoked independently and concurrently with others.
- Per (topic, listener), invocations happen in acceptance order; a listener is not invoked with a new event of the same topic before its previous invocation completed or timed out.
- A listener invocation that throws or exceeds its deadline is recorded in the trace log and not retried, unless the listener declares `retry: { max: n }` (n ≤ 3), in which case it is retried with backoff until it succeeds, retries are exhausted, or the event expires.
- Delivery is **at most once** per listener locally when `retry` is absent, and **at least once** within the retry budget when present. Listeners that retry MUST be idempotent with respect to `envelope.id`.

### 7.3 Collect

`collect(topic, payload, { strategy, timeoutMs })` returns a **collect result**:

```ts
type CollectResult<R> = {
    value: R | undefined;                      // strategy-derived
    responses: { listener: ListenerRef; value: R }[];  // in listener order
    timedOut: ListenerRef[];
    failed: { listener: ListenerRef; error: string }[];
    complete: boolean;                         // false if anyone timed out or failed
};
```

- The caller MUST hold `trigger` on the topic unless it is the topic owner.
- `timeoutMs` is the overall deadline, bounded by the topic's `maxTimeoutMs`. Listeners run concurrently; any listener still running at the deadline is cancelled and reported in `timedOut`.
- Each response is validated against the result schema; an invalid response counts as `failed`.
- Strategies (from `@kuindji/reactive`):

| Strategy | `value` | Waits for |
|---|---|---|
| `all` | array of responses in listener order | all or deadline |
| `first` | response of the first listener in order | that listener (or deadline) |
| `last` | response of the last listener in order | that listener (or deadline) |
| `firstNonEmpty` | first response in listener order that is not `null`, `undefined`, `""`, `[]` or `{}` | until determinable |
| `merge` | shallow object merge of responses in listener order (later wins) | all or deadline |
| `concat` | concatenation of array responses in listener order | all or deadline |
| `untilTrue` / `untilFalse` | the response that stopped iteration | **sequential** invocation in listener order, stopping when a listener returns `true` / `false` |

Strategies other than `untilTrue`/`untilFalse` invoke listeners concurrently; "first" and "last" are about listener order, not arrival time. `untilTrue`/`untilFalse` invoke listeners one at a time within the single overall deadline.

When a strategy is "determinable" early (e.g. `first` once the first-ordered listener answered), the bus returns immediately and cancels the remaining invocations.

### 7.4 Pipe

`pipe(topic, payload, { timeoutMs })` returns a **pipe result**:

```ts
type PipeResult<P> = {
    value: P;                      // final payload
    aborted: { by: ListenerRef; reason?: string } | null;
    steps: { listener: ListenerRef; outcome: "modified" | "unchanged" | "skipped-timeout" | "skipped-error" | "skipped-invalid" | "aborted" }[];
};
```

- The caller MUST hold `trigger` on the topic unless it is the topic owner.
- Listeners run **sequentially** in listener order. Each receives the current payload projected to its granted view and returns either a new payload (same schema) or a signal that it leaves the payload unchanged.
- A listener granted only a view (not `full`) can modify only the fields in that view; the bus merges its output back into the full payload. Fields outside its view are preserved unchanged.
- Each step has its own deadline (the listener's declared timeout bounded by the topic's `maxTimeoutMs`), and the whole pipe has an overall deadline `timeoutMs`.
- On step timeout, error or schema-invalid output: if `pipe.onStepFailure` is `skip`, the step's input passes through unchanged; if `abort`, the pipe ends with `aborted` set and `value` equal to the input of the failed step.
- A step may abort the chain only if the topic sets `pipe.allowAbort` and its grant includes `transform:abort` (§10.1).
- When the overall deadline passes, remaining steps are skipped (`skipped-timeout`) and the current payload is returned.

### 7.5 Timeouts

Every listener invocation has a hard deadline. Effective deadline = min(listener's declared timeout, topic `maxTimeoutMs`, bus maximum for the mode). At the deadline the invocation is terminated (hosted listeners) or abandoned (connected listeners; their later replies are discarded).

Bus defaults (owner-configurable):

| Mode | Default per-listener | Bus maximum per-listener | Bus maximum overall |
|---|---|---|---|
| dispatch | 1 000 ms | 5 000 ms | n/a |
| collect | 500 ms | 5 000 ms | 10 000 ms |
| pipe | 500 ms per step | 5 000 ms per step | 10 000 ms |

The short defaults are deliberate: a listener's job is to decide quickly, and to wake its application (§9) for anything longer.

## 8. Listeners

### 8.1 Kinds

- **Hosted listener**: code shipped by a participant in its listener bundle, executed by the bus's listener runtime. Exists whether or not the participant is running.
- **Connected listener**: a subscription made by a running participant over the local API (§12). Exists only while the connection is open. Same grants, same deadlines, same semantics.
- **Automation**: a hosted listener written by the owner, not belonging to any participant (§8.5).

The router treats all three identically apart from where the code runs.

### 8.2 Runtime

Version 1 hosted listeners are **JavaScript (ES2023) modules** executed in an isolated JavaScript engine embedded in the bus, one isolate per listener, with:

- no ambient capabilities: no file system, network, process, environment, timers beyond the invocation, or native modules;
- only the host API in §8.3;
- per-invocation CPU-time and wall-clock limits equal to the effective deadline (§7.5);
- a memory limit (default 32 MiB per isolate);
- no state kept between invocations except through `ctx.kv`. The runtime MAY reuse a warm isolate, but listeners MUST NOT rely on global state surviving.

TypeScript listeners are compiled to JavaScript by the participant before bundling. A WebAssembly runtime is a candidate for a later version (§17).

### 8.3 Listener API

```ts
// listener.js
export default {
    // Exactly the handlers matching the subscribed topics' modes are required.
    async dispatch(event: Envelope, ctx: Context): Promise<void> {},
    async collect(event: Envelope, ctx: Context): Promise<Result | undefined> {},
    async pipe(event: Envelope, ctx: Context): Promise<Payload | typeof ctx.UNCHANGED | AbortSignal> {},
};

interface Context {
    readonly deadline: number;                 // epoch ms
    readonly listener: ListenerRef;
    kv: KV;                                    // §8.4
    wake(entry: WakeTarget, payload: unknown): Promise<void>;              // §9
    publish(topic: string, payload: unknown, opts?: { expiresInMs?: number }): Promise<void>;
    notify(n: Notification): Promise<void>;    // §9.4, automations and granted participants only
    log(level: "debug" | "info" | "warn" | "error", message: string): void;
    abort(reason?: string): AbortSignal;       // pipe only, when permitted
    readonly UNCHANGED: unique symbol;         // pipe only
}
```

- `ctx.publish` and `ctx.wake` are subject to the same grants as any other publish or wake by the listener's owner (the participant, or the owner for automations). Events published from a listener automatically carry trace context (§11).
- A listener's subscriptions are declared in the manifest, not at runtime:

```json
{
  "id": "vip-mail",
  "module": "listeners/vip-mail.js",
  "subscribe": [{ "topic": "com.bearingkind.gmailtray/mail.received", "schemaVersion": 1, "view": "headers" }],
  "band": "normal",
  "timeoutMs": 300
}
```

### 8.4 Listener key-value store

Each participant has one key-value namespace shared between its running app (via the local API) and its hosted listeners. Automations share an owner namespace.

- Keys are strings, values are JSON, total quota 1 MiB per namespace by default.
- Writes are last-writer-wins; no transactions.
- The store exists so the app can leave decision data for its listeners ("VIP senders", "do-not-disturb until 18:00") and so listeners can keep small state between invocations.
- No participant can read another participant's namespace.

### 8.5 Automations

Automations are hosted listeners the owner writes in the Owner UI (or drops into a watched directory). They are how the owner wires participants together without any participant knowing about another, much like automations in Home Assistant.

- An automation is a listener with owner identity: it subscribes to topics, may publish on topics granted to it, may wake participants' declared wake entries, and may send notifications.
- Automations require grants like everything else. Creating or editing an automation shows a consent screen listing exactly what it subscribes to and what it may wake, publish and notify. This guards against pasted scripts doing more than the owner expected.
- Automations are stored with their content hash; any edit re-triggers consent for added capabilities.

## 9. Wake and notifications

### 9.1 Wake entries

A participant declares **wake entries** in its manifest: named entry points with a payload schema and documentation (e.g. GmailTray's `open-thread`, Taskflow's `agent.run`). Waking means delivering a payload to one entry, launching the participant if it is not running.

- A participant's own hosted listeners may wake any of that participant's entries without a further grant.
- Other participants' listeners and automations need a `wake` grant for the specific entry (§10.1).
- The bus validates the payload against the entry's schema before delivery.

Wake is the only directed operation the bus offers. It is deliberately narrow: an entry is a documented, owner-approved door, not an arbitrary method call.

### 9.2 Delivery

1. If the participant is connected to the local API, the wake is delivered over that connection.
2. Otherwise the bus launches it using the platform mechanism declared in the manifest (macOS: Launch Services by bundle ID, delivering the wake through a URL scheme or after the app connects; Linux: D-Bus activation, a systemd user unit, or a declared command), and holds the wake until the participant connects, up to 60 s.
3. A wake not delivered within that time is recorded as failed in the trace log.

A wake carries `{ entry, payload, causedBy: <event id>, trace }`. The participant SHOULD propagate the trace context into whatever work the wake starts (§11.2).

Wakes are rate-limited per (waker, entry), default 30 per minute; excess wakes are dropped and recorded.

### 9.3 Waking is the listener's decision

The bus never decides whether to wake a participant. It runs the listener; the listener calls `ctx.wake` or does not. So an expensive consumer, such as an app with a slow start-up or an agent that costs money per run, can put a cheap deterministic filter in front of itself.

### 9.4 Notifications

The bus includes a built-in **Notifier**: `ctx.notify({ title, body, actions?: [{ id, label }], ... })` posts an OS notification attributed to the notifying participant or automation.

- When the owner activates an action, the bus publishes `bus/notification.action` with `{ notificationId, actionId, from }`, causally linked to the event that produced the notification. Automations or participants granted `observe` on that topic react to it, so a notification is not a dead end but a step in a chain.
- Participants need a `notify` grant; automations hold it by default but each automation's consent screen shows it.
- Notifications are rate-limited per notifier.

## 10. Consent

### 10.1 Capabilities

| Capability | Object | Allows |
|---|---|---|
| `observe` | topic + view | receive dispatch events |
| `respond` | topic + view | answer collect triggers |
| `transform` | topic + view | be a pipe step; `transform:abort` additionally allows aborting |
| `trigger` | topic | raise events on a topic one does not own (only if `triggerableBy: granted`) |
| `wake` | participant + entry | wake another participant's entry |
| `notify` | none | post OS notifications |
| `export` | topic + bridge | let a bridge carry the topic's events off the node |
| `import` | bridge + remote topic | accept events from a bridge into the node (§13.3) |

A participant always holds, implicitly: publishing on its own topics, waking its own entries, and its own KV namespace.

### 10.2 Two-sided consent

An action is allowed only if **both** hold:

1. the topic owner's policy (§5.3) permits it (e.g. the requested view is listed for the capability, the topic is exportable);
2. the owner has granted it to the grantee.

Policy is the ceiling; grants select below it. The Owner UI MUST NOT offer a grant the policy forbids.

### 10.3 Requesting and granting

- A participant lists requested capabilities in its manifest under `requests`, each with a human-readable `reason`.
- At registration the Owner UI shows a consent screen: participant name and verified identity (or "unverified"), its own description and docs link, then one row per request: capability, topic, view (with the view's fields), the topic's documentation, and the participant's reason. Each row is individually approvable.
- `transform` and `export` rows MUST be visually distinguished and require a separate confirmation, as they let a grantee alter or remove data in flight, or send it off the machine.
- Default is deny. Nothing is pre-approved.
- To keep prompts rare, consent is asked at registration and on manifest changes that add requests. Never per event.
- Grants MAY carry an expiry. All grants are listed in the Owner UI with last-used time and use count, and can be revoked at any time. Revocation takes effect for the next trigger; an in-flight invocation is allowed to finish within its deadline.

### 10.4 Hosted code integrity

Grants to a participant's hosted listener are bound to the listener bundle's content hash. A bundle whose code changes without a manifest change MUST be rejected. A new bundle with a new manifest version keeps existing grants for unchanged requests; the Owner UI shows that the code changed.

## 11. Tracing and loop protection

### 11.1 Trace context

Each envelope carries `trace = { traceId, causedBy, hops }`:

- An event published with no cause starts a new trace: new `traceId`, `causedBy: null`, `hops: 0`.
- An event published within the handling of another event (from a listener via `ctx.publish`, or by a participant propagating context) gets the same `traceId`, `causedBy` = the causing event's ID, and `hops` = causing event's hops + 1.
- Wakes and notification actions also carry the trace and count as a hop.

### 11.2 Propagation through participants

Inside the listener runtime the bus propagates trace context automatically. Outside, it cannot know that an event a participant publishes was caused by a wake it received earlier. Participants SHOULD therefore pass trace context along through their own work:

- Over the local API, `publish` accepts `trace: <context token>`.
- When a participant starts child processes in response to a wake (for example Taskflow starting an agent session that later runs `tasktray` CLI commands), it SHOULD pass the token in the environment variable `BUS_TRACE` (format: `<traceId>-<causedBy>-<hops>`, modelled on W3C Trace Context). Participants' CLIs SHOULD read `BUS_TRACE` and attach it when publishing.

Trace propagation is cooperative. A participant that drops the token starts a new trace; that loses traceability but does not break delivery.

### 11.3 Loop protection

- **Hop limit**: an event whose `hops` would exceed the node's limit (default 8) is rejected; the bus publishes `bus/loop.detected` with the trace ID and notifies the owner.
- **Rate limits**: per (publisher, topic), per listener invocation rate, and per wake entry (§9.2). Exceeding a limit drops the excess and records it. Defaults are configurable; they are the backstop for loops that escape hop counting because a participant did not propagate context.

### 11.4 Trace log

- The bus keeps envelope metadata (everything except `payload`) and listener outcomes (invoked, duration, result kind, timed out, error, woke, published) for a bounded window (default 7 days or 100 000 events).
- Payloads are not retained by default. The owner MAY enable payload retention per topic for debugging.
- The Owner UI renders traces as chains: from a notification on screen back to the email that started it.

## 12. Local API

### 12.1 Transport

- **Linux**: Unix domain socket at `$XDG_RUNTIME_DIR/bearingkind-bus/api.sock`.
- **macOS**: Unix domain socket in the bus's per-user directory for non-sandboxed participants; a **loopback TCP** endpoint (`127.0.0.1`, port written to a well-known file and also discoverable via Bonjour on loopback) for sandboxed apps, including Mac App Store apps, which can reach it with the standard outgoing-network entitlement.
- Protocol: WebSocket carrying JSON-RPC 2.0 messages. Requests from participant to bus; notifications from bus to participant (events for connected listeners, wakes, collect/pipe invocations awaiting a reply).
- The bus MUST reject WebSocket handshakes that carry a browser `Origin` header, so web pages cannot reach the bus via loopback.

### 12.2 Peer verification

- **Unix sockets**: the bus reads peer credentials (PID, UID) and verifies the executable: on macOS, the code signature via the PID's audit token; on Linux, the executable path and hash.
- **Loopback TCP (macOS)**: the bus resolves the peer's socket to its owning process and verifies that process's code signature. If verification fails, the connection may proceed only as **unverified** (§5.1).
- After first registration the bus issues a participant token, stored by the participant (e.g. in its keychain). The token speeds up reconnection but never replaces verification where verification is possible: grants remain bound to verified identity.

### 12.3 Methods (v1)

| Method | Purpose |
|---|---|
| `register(manifest, bundle?)` | register or update; returns the grant state |
| `publish(topic, payload, opts)` | dispatch trigger (§7.2) |
| `collect(topic, payload, opts)` | collect trigger (§7.3) |
| `pipe(topic, payload, opts)` | pipe trigger (§7.4) |
| `subscribe(listenerId)` / `unsubscribe` | activate a connected listener declared in the manifest |
| `reply(invocationId, result)` | answer a collect/pipe invocation of a connected listener |
| `kv.get / kv.set / kv.delete / kv.list` | the participant's KV namespace (§8.4) |
| `grants()` | the participant's current grants, so its settings screen can show them |

Bus → participant notifications: `event`, `invoke` (collect/pipe, expecting `reply`), `wake`, `grantsChanged`.

### 12.4 Client SDK

The reference TypeScript client mirrors `@kuindji/reactive`'s vocabulary: `bus.on(topic, fn)`, `bus.trigger(topic, payload)`, `bus.collect(topic, payload).all()` / `.merge()` / `.first()`, `bus.pipe(topic, payload)`. Swift and Python clients are expected later.

## 13. Remote transport (bridges)

### 13.1 Model

A bridge is a participant whose job is moving events between this node and something else. The bus core does not know what is on the other side. It may be another node on the owner's laptop over Tailscale, a cloud host running agents, or a NATS cluster. The topology is entirely the owner's choice.

The canonical remote peer is **another node**: a cloud agent wanting bus events runs a node (or a minimal node implementation) and connects as a participant there. All remote communication is therefore node-to-node, and remote listeners live under the same rules on their own node.

### 13.2 Node identity and signing

- Each node has an Ed25519 key pair generated at install, stored in the platform keychain/secret store. The node ID is derived from the public key.
- Events leaving a node through a bridge are signed by the origin node over a canonical serialization of the envelope (RFC 8785 JSON Canonicalization) and keep their origin `source.node`.
- A receiving node MUST verify the signature against a key the owner has paired (§13.3) before accepting the event, and MUST reject unknown or mismatched origins.

### 13.3 Pairing, export and import

- Nodes are paired explicitly by the owner (key exchange through the Owner UI on both sides, e.g. by short code or QR). Pairing alone allows nothing.
- **Export**: a topic's events leave the node only if the topic policy has `exportable: true` and the owner granted `export` for that topic to that bridge, in a specific view. Exported payloads are projected to that view.
- **Import**: imported events arrive under the namespace `@<origin-node-id>/<original-topic>`. They are never confused with local topics. The owner MAY alias an imported topic to a local name in the Owner UI; listeners then subscribe to the alias and still see the true `source`.
- Bridges cannot publish on local topics other than through import.

### 13.4 Semantics across nodes

| Mode | Remote behaviour |
|---|---|
| dispatch | At least once; receiving node de-duplicates by (`source.node`, `id`) for at least the event's lifetime. Expired events are dropped on arrival. |
| collect | Remote responders participate only if `collect.allowRemote`; they count against the same overall deadline. Partial results are normal. |
| pipe | Local only, unless `pipe.allowRemoteSteps`; a remote step's latency counts against its step deadline. |

Trace context crosses nodes unchanged; hops keep counting.

### 13.5 Transport adapters

The bridge interface is small (send envelope, receive envelope, report peer status), so bridges can be built over existing infrastructure. Reference bridges planned: a direct node-to-node WebSocket-over-TLS bridge, and a NATS bridge mapping topics to subjects.

## 14. Reserved `bus/` topics

| Topic | Mode | Meaning |
|---|---|---|
| `bus/notification.action` | dispatch | owner activated a notification action (§9.4) |
| `bus/loop.detected` | dispatch | hop limit exceeded (§11.3) |
| `bus/participant.registered` / `.removed` | dispatch | participant lifecycle |
| `bus/grant.changed` | dispatch | a grant was given or revoked (subject only, no grantee details beyond the participant ID) |

A catalogue of shared, bus-defined topics for common cross-app concepts (e.g. "currently focused document", "search") is future work.

## 15. Transparency and distribution

- The bus is installed separately and does nothing until the owner installs it. Participant applications MUST work fully without it.
- A participant's bus support MUST be off by default and enabled by the owner in that participant's settings, which SHOULD link to the participant's bus documentation and show its current grants (`grants()`).
- A participant MUST document every topic it publishes and every wake entry it exposes. The manifest's `doc` fields are the minimum; `docsUrl` SHOULD point to fuller documentation.
- The Owner UI is the single place to read what the bus does on this machine: participants, topics, grants, automations, recent activity.
- Distribution: the bus runs third-party listener code and is therefore distributed outside the Mac App Store (notarized download, open source). Participants MAY be App Store apps; they connect through the loopback endpoint and do not execute bus code themselves.

## 16. Worked example

The owner wants: when Lupe emails, an agent turns the email into a task; tasks tagged `agent` get worked on in Taskflow; when the work is done and sent to review, the owner gets a notification with actions.

Participants: GmailTray (`com.bearingkind.gmailtray`), TaskTray (`com.bearingkind.tasktray`), Taskflow (`dev.taskflow`). None of them knows the others.

**Declared by participants:**

- GmailTray: topic `mail.received` (dispatch, views `headers` and `full`).
- TaskTray: topics `task.created` and `task.status-changed` (dispatch); wake entry `task.update` (`{ taskId, status }`).
- Taskflow: wake entry `agent.run` (`{ project, prompt, label }`).

**Automation 1, mail from Lupe** (grants: `observe` `mail.received` view `full`; `wake` `dev.taskflow/agent.run`):

```js
export default {
    async dispatch(event, ctx) {
        const { from, subject, threadId } = event.payload;
        if (!from.endsWith("<lupe@example.com>")) return;
        await ctx.wake({ participant: "dev.taskflow", entry: "agent.run" }, {
            project: "inbox",
            prompt: `Read Gmail thread ${threadId} ("${subject}") and create a TaskTray task for it.`,
            label: "Mail from Lupe",
        });
    },
};
```

**Chain:**

1. GmailTray publishes `mail.received`. Trace T starts, hops 0.
2. Automation 1 wakes Taskflow's `agent.run` (hop 1). Taskflow starts an agent session with `BUS_TRACE` set.
3. The agent creates a task with the `tasktray` CLI, which reads `BUS_TRACE`; TaskTray publishes `task.created` in trace T (hop 2).
4. Automation 2 (`observe` `task.created`; `wake` `dev.taskflow/agent.run`) sees the `agent` attribute and wakes `agent.run` again (hop 3).
5. The agent finishes and moves the task to review; TaskTray publishes `task.status-changed` (hop 4).
6. Automation 3 (`observe` `task.status-changed`; `notify`) posts "Task ready for review" with actions *Approve* / *Reopen* (hop 5).
7. The owner clicks *Approve*; the bus publishes `bus/notification.action` (hop 6).
8. Automation 4 (`observe` `bus/notification.action`; `wake` `com.bearingkind.tasktray/task.update`) wakes TaskTray with `{ taskId, status: "done" }` (hop 7).

The Owner UI shows the whole of trace T, from the notification back to Lupe's email. Nothing in the chain required GmailTray, TaskTray or Taskflow to know about each other; the owner's automations did the wiring, under explicit grants. Whether a woken Taskflow session is an agent is invisible to the bus.

## 17. Open questions

1. **Name.** `bearingkind-bus` is a placeholder.
2. **Listener runtime.** v1 proposes embedded JavaScript isolates. Alternatives: WebAssembly components (language-neutral, stronger standard sandbox, heavier authoring), or both.
3. **Schema language.** JSON Schema is proposed for interoperability; TypeScript-first authoring with generated JSON Schema may be friendlier.
4. **Topic catalogue.** Whether and how to define shared `bus/` topics for cross-app concepts without a central authority.
5. **Windows support** and its local transport and launch mechanisms.
6. **Wake delivery on macOS.** URL scheme versus "launch, then deliver over the API after connect": the latter avoids exposing payloads in URLs but needs the app to connect at launch.
7. **Collect over remote** with many nodes: whether nodes should advertise which topics they can respond to, to avoid waiting on silent peers.
8. **Grant templates.** Whether participants may offer pre-filled grant bundles ("recommended") without weakening default-deny.

## 18. v1 scope

In: single node; macOS and Linux; local API; dispatch, collect, pipe; hosted JS listeners, connected listeners, automations; KV; wake entries; notifier; consent with views; tracing, hop limit, rate limits; Owner UI; TypeScript client SDK.

Out (later): bridges and remote transport (§13 is specified now so v1 does not preclude it), Windows, WebAssembly listeners, shared topic catalogue, Swift/Python SDKs.
