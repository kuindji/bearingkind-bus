# 11. TypeScript client SDK and end-to-end fixtures

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:executing-plans to implement this section task by task. Read `handoff.md`, `00-architecture.md` and this file first. Steps use checkboxes (`- [ ]`).

**Goal:** the reference TypeScript client SDK of §13.9 for the slice, and the end-to-end conformance runs:
- SDK: pairing, handshake, register, publish, serve wakes, notification actions, KV, grants and trace tokens, over the Unix socket.
- E2E: the §17.1 mail-to-review path (once with `lupe-mail` in JavaScript, once as the Rust component) and the §17.4 agent-wiring path, against a real `bkbusd` with real workers.

**Architecture:** `sdk/typescript` is an ES-module package, `@bearingkind/bus-client`, written in TypeScript and compiled with `tsc`. It talks to the bus with `node:tls` over the Unix socket, the `ws` package (with `createConnection` set to the TLS socket), a strict JSON scanner, and JSON-RPC. The end-to-end runner `conformance/e2e/run.ts` starts `bkbusd` (built with `dev-approval`) in a temp directory, starts fixture participants written against the SDK, and plays the owner through `bkbus` and `bkbus dev …`.

**Runtime decision:** the SDK supports **Node.js 22 or later**. Tests and E2E run with Node 22: `node --test --experimental-strip-types` for unit tests, `node --experimental-strip-types` for the runner. Bun is not a supported runtime in the slice: the pairing code and the join proof need `TLSSocket.exportKeyingMaterial` and client-certificate TLS 1.3 on a Unix socket path, which are verified for Node only. A later plan may add Bun once a test shows those work.

**Tech stack:** TypeScript 5.x (devDependency), `ws` 8 (the only runtime dependency), `node:crypto` (P-256, SHA-256, HMAC) and `node:tls`. X.509 certificates come from a minimal DER builder in the SDK, so there is no certificate dependency.

**Spec:** §5.1 (pairing over the Unix socket, lost confirmation), §12.2, §13.1, §13.3, §13.8, §13.9, Appendix B (JSON profile, B.1–B.4), §17.1, §17.4. Amendments: none.

## Global constraints

- TLS 1.3 only, with mutual certificate authentication, on every connection, including the Unix socket (§13.1). The bus is accepted only if its SPKI DER equals the pinned key. Before pairing any key is accepted, and pairing pins it (§13.3).
- Pairing code: `E = exportKeyingMaterial(32, "EXPORTER-bearingkind-bus-pairing")` with no context. `H = SHA-256(E ‖ nonceB ‖ nonceC ‖ busSPKI ‖ componentSPKI)`. The code is `(first 4 bytes of H as an unsigned big-endian integer) mod 1 000 000`, as 6 digits (§13.3). Nonces are 32 bytes in standard padded base64; every hash is over raw bytes (§5.1, Appendix B Encodings).
- Key storage: the component's P-256 private key lives in its own `0600` file named by participant ID and component, `<keyDir>/<participantId>.<component>.key` (PKCS#8 PEM). Pinned and tentative bus keys go in `<keyDir>/<participantId>.<component>.json`, also `0600`. Default `keyDir`: macOS `~/Library/Application Support/bearingkind-bus-client/keys`; Linux `$XDG_DATA_HOME/bearingkind-bus-client/keys` (§13.9). The directory is `0700`.
- Default API socket: macOS `~/Library/Application Support/bearingkind-bus-api/api.sock`, or `~/.bearingkind-bus/api/api.sock` when that path is longer than 103 bytes; Linux `$XDG_RUNTIME_DIR/bearingkind-bus-api/api.sock` (§13.1). It can be overridden with the `socketPath` option or `BKBUS_API_SOCKET`.
- JSON in and out follows the Appendix B profile: incoming text is parsed with the SDK's strict scanner, never with `JSON.parse` alone, and outgoing values are checked (finite numbers, safe integers, no lone surrogates) before sending.
- `BUS_TRACE_TOKEN`: `publish`, `wake` and `notify` send `opts.traceToken`, or else `process.env.BUS_TRACE_TOKEN`, read at call time. A token **never** fails a call; `traceWarning` is returned on the result. `hop-limit` is thrown as `HopLimitError`, whose message says a stale `BUS_TRACE_TOKEN` may need to be unset (§12.2).
- The bus not running: calls reject at once with `BusUnavailableError` (`code: "bus-unavailable"`). No queueing (§13.8).

## Review focus

1. **A bus restarted under a different key** (pinned key mismatch). `connect` rejects with `BusError("identity-mismatch")`, never re-pairs silently, and leaves the pinned key file unchanged. Test in Task 3.
2. **The connection drops after the owner approves but before `paired` arrives** (lost confirmation, §5.1). On reconnect the tentative key is accepted, `hello.paired === true` pins it, and `paired === false` restarts pairing. Test in Task 3.
3. **A serve handler that throws, or takes longer than the bus's `timeoutMs`.** A throw acks `outcome: "error"` with the message cut to 1 KiB at a UTF-8 boundary; a late resolve sends no second ack. Test in Task 4.
4. **Large integers or duplicate keys in a payload from the bus.** The scanner rejects them, and the client closes the connection with a protocol error rather than handing a rounded number to the app. Test in Task 1.
5. **A `BUS_TRACE_TOKEN` that is garbage or expired.** Publish succeeds and returns `traceWarning: "invalid-trace-token"` for a forged token, and no warning for an expired one (§12.2). Test in Task 5 (E2E).

---

### Task 1: package skeleton, strict JSON scanner, shared vectors

**Files:**
- Create: `sdk/typescript/package.json` (`"type": "module"`, `"engines": { "node": ">=22" }`, deps `ws@^8`, devDeps `typescript@^5`, `@types/ws`, `@types/node@^22`), `tsconfig.json`, `src/json.ts`, `src/index.ts`
- Test: `sdk/typescript/test/json.test.ts`

**Interfaces:**
- Consumes: `conformance/vectors/json/*.json` (section 01). Assumed format, to be aligned with 01: `{ "name": string, "input": string, "valid": boolean, "canonical"?: string }`.
- Produces: `export function parseStrict(text: string): unknown` (throws `JsonProfileError`); `export function checkValue(v: unknown): void`; `export function canonicalize(v: unknown): string` (RFC 8785, used for idempotency comparisons in tests).

- [ ] **Step 1: failing test**

```ts
import { test } from "node:test"; import assert from "node:assert/strict";
import { parseStrict, canonicalize, JsonProfileError } from "../src/json.ts";
for (const v of loadVectors("../../conformance/vectors/json")) {
  test(`vector ${v.name}`, () => {
    if (!v.valid) assert.throws(() => parseStrict(v.input), JsonProfileError);
    else { const x = parseStrict(v.input); if (v.canonical !== undefined) assert.equal(canonicalize(x), v.canonical); }
  });
}
test("duplicate names rejected", () => assert.throws(() => parseStrict('{"a":1,"a":2}'), JsonProfileError));
test("1e20 rejected like 100000000000000000000", () => { assert.throws(() => parseStrict("1e20")); assert.throws(() => parseStrict("100000000000000000000")); });
test("lone surrogate rejected", () => assert.throws(() => parseStrict('"\\ud800"')));
test("2^53-1 accepted", () => assert.equal(parseStrict("9007199254740991"), 9007199254740991));
```
- [ ] **Step 2: run.** `cd sdk/typescript && npm install && node --test --experimental-strip-types test/json.test.ts`. Expected: FAIL (module missing).
- [ ] **Step 3: implement** `parseStrict` as a hand-written recursive-descent scanner over the string (not `JSON.parse`):
  - It tracks member names per object in a `Set` to catch duplicates.
  - It validates `\u` escapes for paired surrogates, and unescaped strings for lone surrogates.
  - For each number token it computes `Number(token)`, rejects non-finite values, and rejects a value that is an integer (`Number.isInteger`) with `|v| > 2^53 − 1`, however the token is written.
  - Nesting depth is limited to 64, which protects the scanner; schema depth is the bus's job.

  `canonicalize` follows RFC 8785: keys sorted by UTF-16 code units, numbers in ECMAScript `Number.prototype.toString` form, strings with JSON minimal escaping.
- [ ] **Step 4: run.** Expected: PASS (all vectors).
- [ ] **Step 5: commit.** `11: TS SDK skeleton and strict JSON scanner (shared vectors)`

### Task 2: keys, certificate, TLS connection, JSON-RPC channel

**Files:**
- Create: `sdk/typescript/src/keys.ts`, `src/x509.ts`, `src/transport.ts`, `src/rpc.ts`, `src/errors.ts`
- Test: `sdk/typescript/test/transport.test.ts`, which uses a test TLS server in Node with a self-signed P-256 node key, not `bkbusd`.

**Interfaces:**
- Produces:
  - `loadOrCreateKey(keyDir: string, participantId: string, component: string): Promise<{ privateKey: KeyObject; spki: Buffer; certPem: string }>` creates the `0600` file and the `0700` directory, and refuses a key file whose mode is wider than `0600`.
  - `selfSignedCert(privateKey: KeyObject, spki: Buffer): string` (PEM).
  - `connectTls(opts: { socketPath: string; key; cert; pinnedBusKey?: Buffer }): Promise<{ socket: TLSSocket; busSpki: Buffer; exporter: Buffer }>`.
  - `class RpcChannel { call<T>(method: string, params: object): Promise<T>; onNotification(fn: (method: string, params: any) => void): void; close(): void }`.
  - Errors: `class BusError extends Error { code: string; data?: any }`, `class HopLimitError extends BusError`, `class BusUnavailableError extends BusError`, `class JsonProfileError extends Error`.

- [ ] **Step 1: failing tests.**
  - `key file is 0600 and reused`: the second load returns the same SPKI, and `statSync(...).mode & 0o777 === 0o600`.
  - `cert accepted by node:tls and parses with X509Certificate`: `new X509Certificate(pem).publicKey.export({ type: "spki", format: "der" })` equals the SPKI.
  - `TLS 1.3 only`: a server limited to TLS 1.2 fails the connect.
  - `pinned mismatch rejected`: `connectTls({ pinnedBusKey: otherKey })` rejects with `code === "identity-mismatch"` (Review focus 1, transport part).
  - `exporter is 32 bytes and equals the server's`: the test server computes the same exporter.
  - `ENOENT and ECONNREFUSED become BusUnavailableError`.
  - `rpc maps error.data.code`: a server error `{ code: -32032, data: { code: "hop-limit" } }` gives a `HopLimitError`.
  - `rpc rejects a batch or a non-profile frame`: the channel closes, and pending calls reject.
- [ ] **Step 2: run.** Expected: FAIL.
- [ ] **Step 3: implement.**
  - `x509.ts` writes a minimal v3 certificate in DER: serial 1, `ecdsa-with-SHA256`, subject and issuer `CN=bkbus-component`, a validity window of now−1 day to +10 years, the given SPKI, and no extensions. It is signed with `crypto.sign("sha256", tbs, { key, dsaEncoding: "der" })`.
  - `connectTls` calls `tls.connect({ path, key, cert, minVersion: "TLSv1.3", maxVersion: "TLSv1.3", rejectUnauthorized: false, checkServerIdentity: () => undefined, requestCert: true })`. On `secureConnect` it reads `getPeerX509Certificate().publicKey` as SPKI DER and compares it with the pin, then computes `exportKeyingMaterial(32, "EXPORTER-bearingkind-bus-pairing")`.
  - The WebSocket is `new WebSocket("ws://bus/", { createConnection: () => socket, perMessageDeflate: false, maxPayload: 8 * 1024 * 1024 })` with no `Origin` header.
  - `RpcChannel` sends text frames, numbers request IDs sequentially, and parses every incoming frame with `parseStrict`.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `11: TS SDK keys, certificate, TLS, JSON-RPC channel`

### Task 3: hello and pairing

**Files:**
- Create: `sdk/typescript/src/pairing.ts`, `src/state.ts`
- Test: `sdk/typescript/test/pairing.test.ts`, which runs against a real `bkbusd` started by the shared helper `conformance/e2e/lib/bus.ts` (Task 5 creates the helper; this task creates its first version).

**Interfaces:**
- Consumes, from 08: `bkbusd --data-dir <d> --api-socket <p> --owner-socket <p> [--worker <path>]` (assumed flag names, to be aligned with section 08); the B.1/B.2 pairing messages; `paired` notification.
- Consumes, from 10: `bkbus dev requests` (pairing rows with `code`), `bkbus dev confirm-pairing <id> <code>` (the owner types the code the component shows; the test passes the SDK's `onPairingCode` value).
- Produces:
  - `pairingCode(exporter: Buffer, nonceB: Buffer, nonceC: Buffer, busSpki: Buffer, compSpki: Buffer): string`;
  - `runPairing(chan, opts: { participantId; name; component; componentName; onPairingCode: (code: string, pairingId: string) => Promise<boolean> }): Promise<void>`.

- [ ] **Step 1: failing tests.**
  - `pairingCode matches the shared vector`: a fixed E, nonces and keys give a known 6-digit string, the same vector the Rust side (section 08) tests. Assumed path `conformance/vectors/pairing/code.json`; align with 08.
  - `pairs over Unix socket with owner confirmation`: the SDK's `onPairingCode` code equals `bkbus dev requests` `[0].code`. After `dev confirm-pairing` plus `pairConfirm`, `hello` on a new connection returns `paired: true`, and the state file holds the bus SPKI.
  - `declined pairing rejects`: `dev decline` makes `runPairing` reject with `BusError("not-paired")`, and no pin is written.
  - `lost confirmation`: Review focus 2. Kill the socket right after `pairConfirm` is sent and the owner has confirmed; reconnect; the tentative key is accepted, and `hello.paired === true` pins it.
  - `wrong pinned key`: Review focus 1. Start a second bus with a new data dir on the same socket path; `connect` rejects with `identity-mismatch`, and the state file is unchanged.
- [ ] **Step 2: run.** Expected: FAIL.
- [ ] **Step 3: implement** the §5.1 sequence on one connection:
  1. `hello({versions:[1]})`, then `pair({...})`, then `pairCommit({ pairingId, commitment: b64(sha256(nonceC)) })`, then `pairReveal({ pairingId, nonceC: b64(nonceC) })`.
  2. Assert `challengeRequired === false`. The slice uses the Unix socket only, so on `true` reject with `BusError("not-permitted")`; installation binding is a later plan.
  3. Compute the code and await `onPairingCode`. On `true` send `pairConfirm` and store the bus key as tentative.
  4. On `paired({ approved: true })` move tentative to pinned. On `approved: false` delete the tentative key and reject.

  The pairing deadline is 5 minutes (§5.1); a timeout gives `BusError("not-paired")`.
- [ ] **Step 4: run.** `cargo build -p bkbusd -p bkbus-cli --features dev-approval && node --test --experimental-strip-types test/pairing.test.ts`. Expected: PASS.
- [ ] **Step 5: commit.** `11: TS SDK pairing with commit-reveal and lost-confirmation recovery`

### Task 4: `BusClient` API

**Files:**
- Create: `sdk/typescript/src/client.ts`, `src/trace.ts`
- Test: `sdk/typescript/test/client.test.ts` (real `bkbusd`)

**Interfaces:**
- Consumes, from 07/08/09: the B.2/B.3 methods and notifications.
- Produces (`src/index.ts` exports):

```ts
export class BusClient {
  static connect(opts: { participantId: string; component?: string /* default "primary" */; name: string; componentName?: string;
                         socketPath?: string; keyDir?: string;
                         onPairingCode?: (code: string, pairingId: string) => Promise<boolean> }): Promise<BusClient>;
  register(manifest: object, bundle?: Uint8Array /* zip */): Promise<{ grants: Grant[]; pending: Pending[] }>;
  bindTopics(versions: Record<string, number>): void;            // topic → schemaVersion the app was built for (§13.9)
  trigger(topic: string, payload: unknown, opts?: { expiresInMs?: number; traceToken?: string }): Promise<{ eventId: string; traceWarning?: string }>;
  publish(topic: string, schemaVersion: number, payload: unknown, opts?: { expiresInMs?: number; traceToken?: string }): Promise<{ eventId: string; traceWarning?: string }>;
  wake(target: { participant: string; entry: string; entryVersion: number }, payload: unknown, opts?: { idempotencyKey?: string; traceToken?: string }): Promise<{ wakeId: string }>;
  notify(n: Notification, opts?: { traceToken?: string }): Promise<{ notificationId: string }>;
  serve(entry: string, versions: number[], handler: (w: WakeDelivery) => Promise<void> | void): Promise<void>;
  onAction(handler: (a: ActionDelivery) => Promise<void> | void): Promise<void>;
  readonly kv: { get(k: string): Promise<{ found: false } | { found: true; value: unknown }>; set(k: string, v: unknown): Promise<void>;
                 delete(k: string): Promise<void>; list(o?: { prefix?: string; cursor?: string; limit?: number }): Promise<{ keys: string[]; cursor?: string }>;
                 compareAndSet(k: string, expected: { found: false } | { found: true; value: unknown }, v: unknown): Promise<boolean> };
  grants(): Promise<{ grants: Grant[]; pending: Pending[]; listeners: ListenerStatus[] }>;
  setEnabled(enabled: boolean): Promise<void>;
  onGrantsChanged(fn: (g: { grants: Grant[]; pending: Pending[]; listeners: ListenerStatus[] }) => void): void;
  close(): Promise<void>;
}
export type WakeDelivery = { wakeId: string; entry: string; entryVersion: number; payload: unknown;
  source: { participant: string; verified: boolean }; traceToken: string; idempotencyKey?: string; signal: AbortSignal };
export type ActionDelivery = { action: NotificationAction; traceToken: string; signal: AbortSignal };
```

- [ ] **Step 1: failing tests**, against a paired fixture with a manifest that declares `t.ping` (dispatch, v1) and wake entry `do.it` v1:
  - `trigger binds version`: `bindTopics({"x/t.ping":1})` then `trigger` sends `schemaVersion: 1`, and `trigger` on an unbound topic throws a `TypeError` before sending.
  - `serve acks ok and error`: a handler that throws `"boom"` gives an ack with `outcome "error", error "boom"`. A handler error of 2 KiB is cut to at most 1 024 bytes on a UTF-8 boundary (Review focus 3).
  - `serve cumulative set`: two `serve` calls send `wakeEntries` containing both entries.
  - `cancel aborts handler signal`: a bus `cancel` notification aborts the handler's `signal`, and no ack is sent after cancel.
  - `late resolve after timeout sends no ack`.
  - `kv round trip and quota`: a 1 MiB+ value gives `BusError("kv-quota-exceeded")`.
  - `env trace token used`: with `BUS_TRACE_TOKEN` set to a token taken from a received wake, the published event's trace (read with `bkbus dev trace`) has `hops` equal to the wake's hops + 1.
  - `bus stopped → BusUnavailableError immediately`: under 200 ms, with no retry.
- [ ] **Step 2: run.** Expected: FAIL.
- [ ] **Step 3: implement.**
  - `connect`: load the key, `connectTls` with the pin, `hello`; when unpaired and `onPairingCode` is given, run pairing; then the session is open.
  - Notifications are routed by method:
    - `wake` calls the handler for the entry, with an `AbortController` per `wakeDeliveryId`, then `ack({ id: wakeDeliveryId, outcome })`, unless it was cancelled or the deadline (`timeoutMs`) passed.
    - `action` goes to `onAction` with `ack(actionDeliveryId)`.
    - `cancel` aborts.
    - `grantsChanged` goes to its callback.
  - `trace.ts`: `resolveToken(opts) = opts.traceToken ?? process.env.BUS_TRACE_TOKEN ?? undefined`.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `11: BusClient API (publish, wake, serve, actions, kv, grants, trace tokens)`

### Task 5: §17.1 end to end (JavaScript and Rust `lupe-mail`)

**Files:**
- Create:
  - `conformance/e2e/lib/bus.ts`: start and stop `bkbusd`, `bkbus(...args)` returning parsed JSON, auto-confirm pairing;
  - `conformance/e2e/fixtures/gmailtray.ts`, `tasktray.ts`, `tasktray-cli.ts`, `taskflow.ts`;
  - `conformance/e2e/mail-to-review.test.ts`.
- Consumes, from 03: `conformance/fixtures/participants/{gmailtray,tasktray,taskflow}/manifest.json` (+ `schemas/`), and `conformance/fixtures/automations/{lupe-mail-js,lupe-mail-rust,agent-tasks,review-ready}/`. These paths are fixed by 03 Task 6. The Rust component is built by `cargo xtask fixtures` (section 05), which writes `conformance/fixtures/automations/lupe-mail-rust/lupe_mail.wasm` (gitignored).

**The TaskTray CLI in the slice.** §17.1 has the TaskTray CLI join TaskTray as a second component, but the slice can't do that: token joins of unverified participants are M2, and verified joins need macOS signing (a later plan). So `tasktray-cli.ts` is a child process that the Taskflow fixture spawns with `BUS_TRACE_TOKEN` in its environment, as an agent session would. It hands `{ command, args, traceToken: process.env.BUS_TRACE_TOKEN }` to the TaskTray fixture over a fixture-local Unix socket, and the TaskTray **primary** publishes with that token. This keeps the token's path (wake → environment → child process → publish) under test. Joining as a component is tested in M2.

- [ ] **Step 1: failing test** (`describe` run twice, with `LUPE = "lupe-mail-js"` and `"lupe-mail-rust"`, each with a fresh data dir):

```ts
test(`§17.1 mail to review (${LUPE})`, async () => {
  const bus = await startBus();                                   // bkbusd --features dev-approval, temp dir, short /tmp socket paths
  const gm = await startFixture("gmailtray"), tt = await startFixture("tasktray"), tf = await startFixture("taskflow");
  const prop = await bus.cli("automation","propose", fx(LUPE), fx("agent-tasks"), fx("review-ready"), "--title","Mail to review");
  assert.equal(prop.proposals.length, 3);
  const [req] = (await bus.cli("dev","requests")).filter(r => r.kind === "automation-group");
  await bus.cli("dev","approve", req.id);
  // negative: mail from someone else wakes nothing
  await gm.publishMail({ fromAddress: "someone@example.com", domainAuth: "pass", threadId: "t_0" });
  assert.equal(await tf.nextWake(1500), null);
  // 1 → 2: Lupe's mail wakes agent.run
  await gm.publishMail({ fromAddress: "lupe@example.com", domainAuth: "pass", threadId: "t_123" });
  const w1 = await tf.nextWake(5000);
  assert.equal(w1.source.participant, "owner/lupe-mail");
  assert.deepEqual(w1.payload, { project: "inbox", prompt: "Read Gmail thread t_123 and create a TaskTray task for it.", label: "Mail from Lupe" });
  // 3 → 4: the agent session's CLI creates a task tagged "agent" with the inherited token; agent-tasks wakes agent.run again
  const w2 = await tf.nextWake(5000);
  assert.equal(w2.source.participant, "owner/agent-tasks"); assert.match(w2.payload.prompt, /^Work on TaskTray task /);
  // 5 → 6: the second session moves the task to review; review-ready notifies
  const n = await waitFor(async () => (await bus.cli("dev","inbox")).find(e => e.title === "Task ready for review"));
  assert.deepEqual(n.actions.map(a => a.id), ["approve","reopen"]);
  // 7 → 8: the owner approves; TaskTray receives task.update at the reviewed revision
  await bus.cli("dev","activate-action", n.notificationId, "approve");
  const u = await tt.nextWake(5000);
  assert.equal(u.entry, "task.update"); assert.equal(u.source.participant, "owner/review-ready");
  assert.deepEqual(u.payload, { taskId: tt.lastTaskId, status: "done", expectedRevision: 1 });
  // trace (§17.1 table)
  const nodes = await bus.cli("dev","trace", w1.traceId ?? (await tf.traceIdOf(w1)));
  const byHops = nodes.filter(x => x.generation === nodes[0].generation).map(x => [x.kind, x.hops]);
  assert.deepEqual(byHops, [["event",0],["wake",1],["event",2],["wake",3],["event",4],["notification",5]]);
  const action = nodes.find(x => x.kind === "action"), upd = nodes.find(x => x.kind === "wake" && x.target === "com.bearingkind.tasktray/task.update");
  assert.equal(action.hops, 0); assert.notEqual(action.generation, nodes[0].generation);
  assert.equal(upd.hops, 1); assert.equal(upd.generation, action.generation); assert.equal(upd.causedBy, action.id);
});
test(`refused downstream (${LUPE})`, async () => {                // §8.6 conformance: lupe-mail against a disabled target
  await tf.client.setEnabled(false);
  await gm.publishMail({ fromAddress: "lupe@example.com", domainAuth: "pass", threadId: "t_9" });
  const s = await waitFor(async () => { const s = await bus.cli("automation","status","lupe-mail"); return s.refusedDownstream.last24h >= 1 && s; });
  assert.equal(s.recent[0].outcome, "refused-downstream"); assert.equal(s.recent[0].code, "participant-disabled");
});
test("forged and expired tokens never fail a publish", async () => {   // Review focus 5
  const r = await tt.client.trigger("com.bearingkind.tasktray/task.created", task(), { traceToken: "AAAA" + "x".repeat(40) });
  assert.equal(r.traceWarning, "invalid-trace-token");
});
```
`tf.traceIdOf(w)` asks `bkbus dev trace` with the wake ID; 07's `Node::dev_trace(id)` accepts a node ID (event, wake, notification or action ID) as well as a trace ID.

- [ ] **Step 2: run.** `node --test --experimental-strip-types conformance/e2e/mail-to-review.test.ts`. Expected: FAIL.
- [ ] **Step 3: implement the fixtures.**
  - `gmailtray.ts`: pairs, registers its manifest, `bindTopics`, and offers `publishMail(fields)`, which fills the remaining `mail.received` fields with fixed values.
  - `tasktray.ts`: registers the C.1 manifest and bundle (zipped with `node:zlib`, or by shelling out to `zip -X`; pick one and pin it), `serve("task.update", [1])`, and keeps tasks with revisions. On `task.update` it applies the change only at `expectedRevision`, otherwise acks `error "revision conflict"` (§17.1). It listens on the fixture socket for CLI commands `create` and `status` and publishes `task.created`/`task.status-changed` with the received token.
  - `taskflow.ts`: `serve("agent.run", [1])`. For each wake it spawns `tasktray-cli.ts` with `BUS_TRACE_TOKEN = wake.traceToken`: for label "Mail from Lupe", `create "Lupe's mail" --attr agent`; for labels starting "Task ", `status <id> review`.
  - Every fixture exposes `nextWake(ms)`.
  - `startFixture` runs each fixture as a child process and talks to it over stdio JSON lines.
- [ ] **Step 4: run.** Expected: PASS for both `lupe-mail` variants.
- [ ] **Step 5: commit.** `11: §17.1 end to end (JS and Rust lupe-mail), refused downstream, token handling`

### Task 6: §17.4 end to end (agent wiring with only `bkbus`)

**Files:**
- Create: `conformance/e2e/agent-wiring.test.ts`, `conformance/e2e/fixtures/agent.ts` (the scripted "agent"; it may call only `bkbus catalogue|guide|automation …`)
- Consumes, from 03: `conformance/fixtures/participants/{gmailtray-starred,tasktray-create}/manifest.json`, with `mail.starred` (view `headers`: `threadId`, `subject`, `fromAddress`; two examples) and `task.create` (`{ title, notes? }`, `maxPerHour: 30`, one example); `conformance/fixtures/automations/starred-to-task/`, plus `starred-to-task-probe/` (the same manifest, with `notes` set to `Object.keys(event.payload).sort().join(",")`).

- [ ] **Step 1: failing test**

```ts
test("§17.4 an agent connects two apps", async () => {
  const bus = await startBus(); const gm = await startFixture("gmailtray-starred"); const tt = await startFixture("tasktray-create");
  const agent = new ScriptedAgent(bus);                            // wraps bus.cli; throws if a non-allowed subcommand is used
  const sum = await agent.run("catalogue","--summary");
  assert.ok(sum.participants.some(p => p.topics.some(t => t.name === "com.bearingkind.gmailtray/mail.starred")));
  const topic = (await agent.run("catalogue","--topic","com.bearingkind.gmailtray/mail.starred")).participants[0].topics[0];
  const dir = await agent.writeAutomation("starred-to-task");      // copies the fixture into a temp dir, as an agent would write it
  assert.equal((await agent.run("automation","check", dir)).ok, true);
  const ex = await agent.writeFile("example-1.json", { kind: "event", topic: topic.name, payload: topic.examples[0] });
  const dry = await agent.run("automation","test", dir, "--event", ex);
  assert.equal(dry.outcome, "ok"); assert.equal(dry.calls.length, 1);
  assert.equal(dry.calls[0].target, "com.bearingkind.tasktray/task.create"); assert.equal(dry.calls[0].result, "would-accept");
  const p = await agent.run("automation","propose", dir);
  // the owner (not the agent) approves; the rows show fields subject and threadId only
  const [req] = (await bus.cli("dev","requests")).filter(r => r.grantee === "owner/starred-to-task");
  const read = req.rows.find(r => r.request.capability === "observe");
  assert.deepEqual(read.fields, ["subject","threadId"]);
  const wake = req.rows.find(r => r.request.capability === "wake"); assert.equal(wake.shownHashes.wakeLimitPerHour, 30);
  await bus.cli("dev","approve", req.id);
  await gm.publishStarred({ threadId: "t_1", subject: "Re: invoice", fromAddress: "a@example.com" });
  const w = await tt.nextWake(5000);
  assert.deepEqual(w.payload, { title: "Re: invoice", notes: "Gmail thread t_1" });
});
test("§17.4 the handler never receives fromAddress", async () => {   // §7.2 fixture check, on the real path
  // propose starred-to-task-probe the same way, dev approve, publish one starred mail
  assert.equal((await tt.nextWake(5000)).payload.notes, "subject,threadId");
});
test("§17.4 the agent cannot approve", async () => {
  await assert.rejects(new ScriptedAgent(bus).run("dev","approve","x"), /not allowed for the agent/);
});
```
- [ ] **Step 2: run.** Expected: FAIL.
- [ ] **Step 3: implement** `ScriptedAgent` (an allow-list of subcommands: `catalogue`, `guide`, `automation check|test|propose|status|export`) and the two participant fixtures, reusing `lib/bus.ts`.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `11: §17.4 end to end (agent wiring through bkbus only)`

### Task 7: one-command runner

**Files:**
- Create: `conformance/e2e/run.sh`, which:
  1. builds `bkbusd` and `bkbus` with `dev-approval`, `bkbus-worker`, the JS runtime (`cargo xtask jsrt`) and the fixture components (`cargo xtask fixtures`, which builds the Rust `lupe-mail`);
  2. signs the worker with `cargo xtask sign`, which uses the team identity by hash;
  3. runs `npm ci` in `sdk/typescript`;
  4. runs every `conformance/e2e/*.test.ts` with Node 22;
  5. exits non-zero on any failure.

  It sets `BKBUS_TEST_KEEP=1` to keep temp dirs for debugging.
- [ ] **Step 1:** `conformance/e2e/run.sh`. Expected: all tests pass. Note the wall time in `handoff.md`.
- [ ] **Step 2: commit.** `11: e2e runner`

## Section acceptance

- `cd sdk/typescript && node --test --experimental-strip-types test/` passes.
- `conformance/e2e/run.sh` passes on macOS:
  - §17.1 with both `lupe-mail` variants, including the trace-hop assertions and refused downstream;
  - §17.4 through `bkbus` only, including the `fromAddress` check.
- `npm pack` in `sdk/typescript` produces a package whose only runtime dependency is `ws`.

## Sol review

```bash
ART=$(mktemp -d); git diff <section-start>..HEAD > $ART/diff
printf 'Review section 11 of docs/plans/m1-core-slice (TypeScript client SDK and end-to-end fixtures) against docs/spec.md §5.1, §12.2, §13.1, §13.3, §13.8, §13.9, Appendix B, §17.1, §17.4. Diff at %s/diff. Focus: pairing code and pinning, lost confirmation, strict JSON, trace-token handling, ack semantics, whether the e2e assertions really prove the spec claims. Numbered findings with severity and location.\n' $ART > $ART/prompt.md
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o $ART/report.md - < $ART/prompt.md > $ART/log 2>&1
```
Verify every finding and record each disposition in `reviews/11-sol.md`.

## Handoff

Update `handoff.md`: the slice is complete when this section is accepted. Record the E2E wall time, and the TaskTray CLI substitution, which M2 replaces with a real join. Next plans are those under "Later plans" in the index.

Spec gaps found (tracked in `spec-gaps.md`):
1. Without a join path in the slice, the §17.1 CLI step uses a stand-in child process.
2. §13.9 says the TS SDK binds topics to schema versions "from its generated types or manifest". The slice uses an explicit `bindTopics` map, with generated types left to a later SDK plan.
