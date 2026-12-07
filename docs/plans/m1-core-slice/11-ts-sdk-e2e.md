# 11. TypeScript client SDK and end-to-end fixtures

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:executing-plans to implement this section task by task. Read `handoff.md`, `00-architecture.md` and this file first. Steps use checkboxes (`- [ ]`).

**Goal:** the reference TypeScript client SDK of §13.9 for the slice, and the end-to-end conformance runs:
- SDK: strict JSON, pairing, handshake, register, publish, wake, notify, serve wakes, notification actions, KV, grants and trace tokens, over the Unix socket.
- E2E: the §17.1 mail-to-review path (once with `lupe-mail` in JavaScript, once as the Rust component) and the §17.4 agent-wiring path, against the fixture daemon `bkbusd-fixture` (10b) with real signed workers.

**Packages:** `sdk/typescript` (npm package `@bearingkind/bus-client`), `conformance/e2e` (private package: shared helpers, fixture participants, end-to-end tests, the runner).

**Architecture:** `sdk/typescript` is an ES-module package written in TypeScript and compiled with `tsc`. It talks to the bus with `node:tls` over the Unix socket, the `ws` package (with `createConnection` returning the TLS socket), a strict JSON scanner and JSON-RPC 2.0. The end-to-end tests start `bkbusd-fixture` in a temp directory, start fixture participants written against the **packed** SDK, and play the owner through `bkbus` and `bkbus dev …`.

**Runtime decision:** the SDK supports **Node.js 22.6 or later**. Tests and E2E run with Node 22: `node --test --experimental-strip-types` for tests, `node --experimental-strip-types` for fixture processes. Bun is not a supported runtime in the slice: pairing needs `TLSSocket.exportKeyingMaterial` and client-certificate TLS 1.3 on a Unix socket path, which are verified for Node only. A later plan may add Bun once a test shows those work.

**Tech stack:** TypeScript `~5.8` (devDependency; `erasableSyntaxOnly` so every source file runs under type stripping, and `rewriteRelativeImportExtensions` so sources import `./x.ts` and `dist/` imports `./x.js`), `ws` 8 (the only runtime dependency), `node:crypto` (P-256, SHA-256) and `node:tls`. X.509 certificates come from a minimal DER builder in the SDK, so there is no certificate dependency.

**Spec:** §5.1 (pairing over the Unix socket, lost confirmation), §5.3 (identifier grammar), §10.2, §10.4 (failed actions), §12.1, §12.2, §12.4 (inbox entry removal), §13.1, §13.3, §13.8, §13.9, Appendix B (JSON profile, Encodings, B.1–B.4), Appendix C.1, §17.1, §17.4. Amendments: none.

**Prerequisites:** 08a, 08b, 09 and 10b are merged (index). Read `00-architecture.md` ("Processes", "Pairing", "Trace codec", "Owner wire types", "Trace contexts and tokens", "Wake keys and the wake journal", "Action delivery"), 01's vector format, 08b Task 6's transcript format, and the handoff notes of 08a, 08b, 09 and 10b. Note the section's base commit with `git rev-parse HEAD`, for the review diff.

## What 11 consumes, and which unit provides it

11 adds no daemon code. Every capability it uses comes from an earlier unit; a failure traced to one of them is fixed in that unit's code, in this section, with a note in `handoff.md`.

| Capability | Unit |
|---|---|
| JSON vectors `conformance/vectors/json/{profile,profile-bytes,jcs}.json`, `MAX_DEPTH = 128` | 01 |
| Shared fixtures `conformance/fixtures/participants/*`, `automations/*` (created in 03 Task 1; C.1 verbatim, with `launch`) | 03 |
| Fixture crate `lupe-mail-rust`, built into `lupe_mail.wasm` by `cargo xtask fixtures` | 05a |
| JS runtime component built by `cargo xtask jsrt` | 05b |
| Production worker `target/worker/bkbus-worker`, built and signed by `cargo xtask sign` | 06 |
| `register`, `grants`, `grantsChanged`, `setEnabled`, consent requests, `dev_decide`, inert launch targets, `ShownHashes` | 07a |
| `publish`, KV, scheduler, invocation outcomes, refused-downstream classification; `TokenState` and the token-use log `log_token_use` (records of kind `token`, and `token`/`presentedBy`/`staleParent` on the created node) | 07b |
| `notify`, inbox, action records and delivery, trace-token codec and `resolve_token`, `traceWarning`, `dev_trace` | 07c |
| Unix-socket TLS, peer admission, WebSocket, JSON-RPC framing | 08a |
| `hello`, pairing state machine and commit point, `paired`, sessions, method routing, `bkbusd`, `conformance/vectors/pairing/transcript.json` (format in 08b Task 6) | 08b |
| `wake`, `serve`, `ack`, `cancel`, holds, wake tokens (`causedBy` = wake ID), the wake node's `outcome` (kebab-case `WakeFinal`: `acked`, `acked-error`, `ack-timeout`, `hold-expired`, `contract-changed`, `revoked`, `connection-lost`, `lost-in-restart`, `not-running`) | 09 |
| `bkbus_proto::owner` `Dev*` types (`DevRequest`, `DevRow` with `state`/`approvable`/`reason`, `DevRowDecision { index, shown }`, `DevDecideResult`) and `conformance/fixtures/owner/dev-wire.json` | 07a Task 5 |
| `InboxEntry`, `TraceNodeInfo`, `StaleParent` (00 "Owner wire types"), token-use record `result` shapes in `dev trace` (`{ nodeId }`, `{ repeatOf }`, `{ refused: <code> }`) | 07c (records written by 07b's `log_token_use`) |
| `OwnerOps` (catalogue, guide, check, test, propose, status, export, `dev_*` pass-throughs) | 10a |
| Socket path tiers and directory policy (`bkbus_proto::paths`), `conformance/vectors/paths/socket-paths.json` | 08a |
| Owner socket, `bkbus` CLI (`BKBUS_OWNER_SOCKET`, JSON on stdout), `dev.decide` behind `bkbus dev approve/decline`, `bkbusd-fixture` with `--token-ttl-ms`, `cargo xtask fixture-daemon` (writes `target/fixture/bin/` and prints the paths as JSON) | 10b |
| Daemon flags `--home --data-dir --api-socket --owner-socket --worker-exe --time-zone` (00 "Processes") | 08b, 10b |

## Global constraints

- TLS 1.3 only, with mutual certificate authentication, on every connection, including the Unix socket (§13.1). The bus is accepted only if its SPKI DER equals the pinned key, or, while a pairing is unconfirmed, the tentative key. Before the first pairing any key is accepted, and pairing pins it (§13.3).
- Pairing code: `E = exportKeyingMaterial(32, "EXPORTER-bearingkind-bus-pairing")` with no context (in TLS 1.3 an absent and an empty context give the same value; Rust passes `Some(&[])`). `H = SHA-256(E ‖ nonceB ‖ nonceC ‖ busSPKI ‖ componentSPKI)`. The code is `(first 4 bytes of H as an unsigned big-endian integer) mod 1 000 000`, as 6 digits (§13.3). Nonces are 32 bytes in standard padded base64; every hash is over raw bytes (§5.1, Appendix B Encodings). Every base64 or base64url value the SDK reads goes through Task 1's `b64` decoders, which accept only the canonical form (amendment 0006).
- **Identifiers are validated before any path is formed.** `participantId` must match the §5.3 participant-ID grammar (`[A-Za-z0-9]+(\.[A-Za-z0-9_-]+)+`, at most 128) and `component` must be `primary` or match `[a-z0-9][a-z0-9._-]*` (at most 64). Anything else throws `TypeError` before a file is touched.
- Key storage: the component's P-256 private key lives in its own `0600` file `<keyDir>/<participantId>@<component>.key` (PKCS#8 PEM). The pinned and tentative bus keys live in `<keyDir>/<participantId>@<component>.json`, also `0600`, written atomically (temp file, `fsync`, `rename`). `@` never occurs in an identifier (§5.3), so two (participant, component) pairs never share a file name; a `.` separator would let `a.b`+`c.d` collide with `a.b.c`+`d`. Files are created with `O_EXCL`, and a key or state path that is a symlink is refused. Default `keyDir`: macOS `~/Library/Application Support/bearingkind-bus-client/keys`; Linux `$XDG_DATA_HOME/bearingkind-bus-client/keys` (§13.9). The directory is `0700`.
- Default API socket: the three tiers of 00 "Processes", chosen by length only (a path fits when its UTF-8 byte length + 1 ≤ 104): (1) `<home>/Library/Application Support/bearingkind-bus-api/api.sock`; (2) `<home>/.bearingkind-bus/api/api.sock`; (3) `/tmp/bkbus-<uid>/api/api.sock` (spec-gaps #48). Linux `$XDG_RUNTIME_DIR/bearingkind-bus-api/api.sock` is M3: written, not tested. The `socketPath` option, then `BKBUS_API_SOCKET`, override the default. The shared vector `conformance/vectors/paths/socket-paths.json` (08a) pins the tier choice for the SDK and for Rust.
- **Before connecting, the SDK checks the socket's directories** with the `Verify` policy of 00 "Processes" (the same rule as `bkbus_proto::paths::check_socket_dirs(.., Verify)`). The tier's own directories (tier 1 `bearingkind-bus-api/`; tier 2 `.bearingkind-bus/` and `api/`; tier 3 `bkbus-<uid>/` and `api/`; for an override, the socket's parent directory) must each be a real directory by `lstat`, owned by the process's UID, mode exactly `0700`, and the socket's directory holds nothing but the socket. Ancestors above them: every component of the path is examined with `lstat`, from `/` down; a directory owned by the UID must not be writable by group or others; a directory owned by another UID must be root-owned and, if group or others may write it, sticky; a symlink is accepted only if it is one of the system aliases `/tmp`, `/var`, `/etc` (to `private/tmp`, `private/var`, `private/etc`), is owned by root and sits in a root-owned directory not writable by group or others, and its target is then checked by the same rules. Any other symlink is refused, whatever it points to (00 "Directory policy", round 3 #13). The SDK never creates a directory. A missing own directory or socket is `BusUnavailableError`; any other failure rejects with `BusError("unsafe-socket-path")` (client-side only, like `bus-unavailable`), whose message names the failing path, and no connection is attempted.
- JSON in and out follows the Appendix B profile with the shared vectors of 01: incoming frames are parsed from their bytes with the SDK's strict scanner (`MAX_DEPTH = 128`, the same constant as Rust), never with `JSON.parse`, and outgoing values are checked (finite numbers, safe integers, no lone surrogates) before sending.
- Trace tokens: `publish`, `wake` and `notify` send `opts.traceToken`, or else `process.env.BUS_TRACE_TOKEN`, read at call time. A token **never** fails a call; `traceWarning` is returned on the **publish, wake and notify** results. `hop-limit` is thrown as `HopLimitError`, whose message says a stale `BUS_TRACE_TOKEN` may need to be unset (§12.2).
- The bus not running: calls reject at once with `BusUnavailableError` (`code: "bus-unavailable"`). No queueing (§13.8).
- Topic versions are bound at build time (§13.9, gap #34). The SDK never takes a schema version from the bus (not from `grants`, `grantsChanged` or anything else).

## Review focus

1. **A bus restarted under a different key** (pinned key mismatch). `connect` rejects with `BusError("identity-mismatch")`, never re-pairs silently, and leaves the state file byte-for-byte unchanged. Test in Task 3.
2. **The reply is lost after the bus commits the pairing** (lost confirmation, §5.1; 00 "Pairing"). The SDK writes the tentative key **before** it sends `pairConfirm`. The test drops the `paired` notification after the bus committed, reconnects without a pairing callback, and is paired. A drop before the commit leaves the key unpaired, and the next `hello` (`paired: false`) clears the tentative key. An explicit `paired({ approved: false })` clears it at once. Test in Task 3.
3. **A serve handler that throws, or outlives `timeoutMs`.** A throw acks `outcome: "error"` with the message cut to 1 KiB at a UTF-8 boundary; a resolve after `cancel` or after `timeoutMs` sends no ack. Test in Task 4.
4. **Large integers, duplicate keys, invalid UTF-8 or deep nesting in a frame from the bus.** The scanner rejects them, and the client closes the connection with a protocol error rather than handing a rounded number to the app. Test in Task 1 (vectors) and Task 2 (channel).
5. **Trace tokens.** A real token tampered in one byte gives `traceWarning: "invalid-trace-token"` on publish, wake and notify; a malformed token gives no warning (`unverifiable`); a real token past its TTL (time really passes) gives no warning and a stale-parent link; a valid token presented by another participant links with the exact parent ID, hops and generation; every presentation, including an idempotent repeat and a refused call, has one token-use record. Test in Task 4; the §17.1 chain in Task 5.
6. **The default socket path.** Tier 3 is used when both home paths are too long, and a squatted or loosened socket directory, or a path through a symlink other than the root-owned system aliases, is refused before any byte is sent. Test in Task 2.

---

### Task 1: package skeleton, strict JSON scanner, shared vectors

**Files:**
- Create: `sdk/typescript/package.json` (`"type": "module"`, `"engines": { "node": ">=22.6" }`, `"exports": { ".": { "types": "./dist/index.d.ts", "default": "./dist/index.js" } }`, `"files": ["dist"]`, deps `ws@^8`, devDeps `typescript@~5.8`, `@types/ws`, `@types/node@^22`; scripts `build` = `tsc -p .`, `test` = `node --test --experimental-strip-types "test/**/*.test.ts"`), `tsconfig.json` (`module`/`moduleResolution` `nodenext`, `strict`, `erasableSyntaxOnly`, `verbatimModuleSyntax`, `rewriteRelativeImportExtensions`, `declaration`, `outDir: dist`, `rootDir: src`), `src/json.ts`, `src/index.ts`
- Test: `sdk/typescript/test/json.test.ts`

**Interfaces:**
- Consumes: `conformance/vectors/json/profile.json`, `profile-bytes.json`, `jcs.json` (01), in the format of 00 "Vector format": `{ "version": 1, "cases": [ { "name", "text" | "hex", "accept", "canonical"? } ] }`. Case names are normative for both suites.
- Produces: `export const MAX_DEPTH = 128`; `export function parseStrict(text: string): unknown`; `export function parseStrictBytes(bytes: Uint8Array): unknown` (the entry point the RPC channel uses for every frame); `export function checkValue(v: unknown): void`; `export function canonicalize(v: unknown): string` (RFC 8785); `export class JsonProfileError extends Error { kind: "syntax" | "duplicate-key" | "lone-surrogate" | "noncharacter" | "invalid-utf8" | "number-range" | "too-deep" | "base64"; path: string }`; `export const MAX_KV_DEPTH = 64` and `export function depth(v: unknown): number` (amendment 0005: outermost container = 1, a scalar = 0); `export const b64: { stdEncode, stdDecode, urlEncode, urlDecode }` (amendment 0006: decoders accept only the canonical form, so never `Buffer.from(s, "base64")` alone` (kinds mirror 01's `JsonErrorKind`; `path` is the RFC 6901 pointer).

- [ ] **Step 1: failing test**

```ts
import { test } from "node:test"; import assert from "node:assert/strict"; import { readFileSync } from "node:fs";
import { parseStrict, parseStrictBytes, canonicalize, JsonProfileError, MAX_DEPTH, MAX_KV_DEPTH, depth, b64 } from "../src/json.ts";
const dir = new URL("../../../conformance/vectors/json/", import.meta.url);
const load = (f: string) => { const v = parseStrict(readFileSync(new URL(f, dir), "utf8")) as any; assert.equal(v.version, 1); return v.cases; };
// every nonchar-* case (literal and escaped, keys and values, U+FDD0–U+FDEF and U+xFFFE/xFFFF) expects "noncharacter" (01, RFC 7493 §2.1)
const KIND: Record<string, string> = { "dup-escaped": "duplicate-key", "lone-high": "lone-surrogate", "lone-low": "lone-surrogate",
  "depth-129": "too-deep", "depth-129-object": "too-deep" };
for (const [file, parse] of [["profile.json", (c: any) => parseStrict(c.text)],
                             ["profile-bytes.json", (c: any) => parseStrictBytes(Buffer.from(c.hex, "hex"))]] as const)
  for (const c of load(file)) test(`${file} ${c.name}`, () => {
    const want = c.name.startsWith("nonchar-") ? "noncharacter" : KIND[c.name];
    if (!c.accept) assert.throws(() => parse(c), (e: any) => e instanceof JsonProfileError && (!want || e.kind === want));
    else { const v = parse(c); if (c.canonical !== undefined) assert.equal(canonicalize(v), c.canonical);
           assert.deepEqual(parseStrict(canonicalize(v)), v); }            // round trip (Appendix B)
  });
for (const c of load("jcs.json")) test(`jcs.json ${c.name}`, () => assert.equal(canonicalize(parseStrict(c.text)), c.canonical));
test("MAX_DEPTH matches Rust", () => assert.equal(MAX_DEPTH, 128));
test("MAX_KV_DEPTH and depth()", () => { assert.equal(MAX_KV_DEPTH, 64); assert.equal(depth(1), 0); assert.equal(depth([]), 1); assert.equal(depth({ a: [1] }), 2); });
test("base64 decoders accept only the canonical form", () => {        // amendment 0006; Node's Buffer.from accepts all of these
  for (const s of ["+/8", "+/9="]) assert.throws(() => b64.stdDecode(s), (e: any) => e.kind === "base64");   // missing padding; non-zero unused bits
  assert.throws(() => b64.urlDecode("-_8="), (e: any) => e.kind === "base64");                             // padding in base64url
  assert.deepEqual(b64.stdDecode("+/8="), Uint8Array.from([0xfb, 0xff])); assert.deepEqual(b64.urlDecode("-_8"), Uint8Array.from([0xfb, 0xff]));
  for (const n of [0, 1, 2, 3, 31, 32]) { const x = crypto.getRandomValues(new Uint8Array(n));
    assert.deepEqual(b64.stdDecode(b64.stdEncode(x)), x); assert.deepEqual(b64.urlDecode(b64.urlEncode(x)), x); } });
test("__proto__ is an own member", () => {                                 // TS-only hazard: assignment would set the prototype
  const v = parseStrict('{"__proto__":{"x":1}}') as any;
  assert.ok(Object.hasOwn(v, "__proto__")); assert.equal(Object.getPrototypeOf(v), Object.prototype); assert.equal(v.x, undefined);
  assert.equal(canonicalize(v), '{"__proto__":{"x":1}}'); });
```
- [ ] **Step 2: run.** `cd sdk/typescript && npm install && npm test`. Expected: FAIL (module missing).
- [ ] **Step 3: implement** `parseStrict` as a hand-written recursive-descent scanner over the string (not `JSON.parse`):
  - It tracks decoded member names per object in a `Set` to catch duplicates (so `"a"` duplicates `"a"`), and defines members with `Object.defineProperty` so `__proto__` stays an own property.
  - It validates `\u` escapes for paired surrogates, and unescaped strings for lone surrogates.
  - For each number token it first checks the RFC 8259 grammar on the exact token (so `01` fails), computes `Number(token)`, rejects non-finite values, and rejects an integer value (`Number.isInteger`) with `|v| > 2^53 − 1`, however the token is written. `-0` becomes `0`.
  - Nesting depth above `MAX_DEPTH` throws `too-deep`. Errors carry the pointer of the value being parsed.

  `parseStrictBytes` decodes with `new TextDecoder("utf-8", { fatal: true, ignoreBOM: true })` (invalid UTF-8 → `invalid-utf8`; a BOM stays in the text and the scanner rejects it), then calls `parseStrict`. `canonicalize` follows RFC 8785: keys sorted by UTF-16 code units, numbers with `String(n)` (ECMAScript `Number.prototype.toString`), strings with JSON minimal escaping and lowercase `\u00xx` for other controls.
- [ ] **Step 4: run.** Expected: PASS (every case of the three files).
- [ ] **Step 5: commit.** `11: TS SDK skeleton and strict JSON scanner (shared vectors)`

### Task 2: identifiers, keys, certificate, socket path, TLS connection, JSON-RPC channel

**Files:**
- Create: `sdk/typescript/src/ids.ts`, `src/keys.ts`, `src/x509.ts`, `src/paths.ts`, `src/transport.ts`, `src/rpc.ts`, `src/errors.ts`
- Test: `sdk/typescript/test/paths.test.ts`; `test/transport.test.ts` and `test/rpc.test.ts`, which use a test TLS server in Node (`test/lib/fake-bus.ts`, a self-signed P-256 node key and a scripted JSON-RPC peer, listening on `<tmp>/s/bus.sock` in a `0700` directory of its own), not the daemon.

**Interfaces:**
- Consumes: `conformance/vectors/paths/socket-paths.json` (08a), in 08a's format: `{ "version": 1, "cases": [ { "name", "socket": "api" | "owner", "home", "uid", "path", "tier": 1 | 2 | 3, "ownDirs": [ … ] } ], "dirCases": [ { "name", "socket", "setup": [ … ], "check", "expect": "ok" | { "refused": <path> } } ] }`, `ownDirs` outermost first; `dirCases` paths are relative to a fresh `0700` case root made under the literal `/tmp`, with the `setup` steps (`mkdir` with an octal-string `mode` such as `"0755"`, `symlink` with `to`, `bind`) and the `{root}`/`{rootName}` placeholders of 08a Task 1. Runners as 08a's vector format states them: the SDK reads only the `"api"` tier cases (10b appends `"owner"` ones) and is the TS runner of **every** `dirCases` entry, owner entries included (08a's test is the Rust one).
- Produces:
  - `apiSocketPathIn(home: string, shortRoot: string): { path: string; tier: 1 | 2 | 3; ownFrom: string }` (the three tiers of Global constraints; `ownFrom` is the tier's top own directory) and `defaultApiSocketPath(): { path; tier; ownFrom }` (`apiSocketPathIn(os.homedir(), "/tmp/bkbus-" + process.getuid())` on macOS; the XDG path on Linux).
  - `resolveSocketPath(opt?: string): { path: string; ownFrom: string }`: `opt`, then `process.env.BKBUS_API_SOCKET` (both with `ownFrom` = the socket's parent), then the default.
  - `checkSocketDirs(path: string, ownFrom: string): Promise<void>`: the `Verify` policy of Global constraints. Every directory from `ownFrom` down to the socket's parent is own; those above are ancestors. Never creates anything.
  - `checkParticipantId(s: string): void`, `checkComponent(s: string): void` (§5.3 grammar and lengths; throw `TypeError`).
  - `loadOrCreateKey(keyDir: string, participantId: string, component: string): Promise<{ privateKey: KeyObject; spki: Buffer; certPem: string }>`: validates both identifiers first, creates the `0700` directory and the `0600` key file (`O_EXCL`), refuses a key file whose mode is wider than `0600` or that is a symlink.
  - `readState(keyDir, participantId, component): Promise<{ pinned?: Buffer; tentative?: Buffer }>`, `writeState(…, s): Promise<void>` (atomic, `0600`, JSON `{ "version": 1, "pinned"?: <b64 SPKI>, "tentative"?: <b64 SPKI> }`).
  - `selfSignedCert(privateKey: KeyObject, spki: Buffer): string` (PEM).
  - `connectTls(opts: { socketPath: string; key: KeyObject; cert: string; pin?: Buffer }): Promise<{ socket: TLSSocket; busSpki: Buffer; exporter: Buffer }>`.
  - `class RpcChannel { call<T>(method: string, params: object): Promise<T>; onNotification(fn: (method: string, params: any) => void): void; onClose(fn: (err?: Error) => void): void; close(): void }`.
  - Errors: `class BusError extends Error { code: string; data?: any }`, `class HopLimitError extends BusError`, `class BusUnavailableError extends BusError`, `JsonProfileError` (Task 1).

- [ ] **Step 1: failing tests.**
  - `socket paths match the shared vector` (`paths.test.ts`): every case of `socket-paths.json` with `socket === "api"`, read with `parseStrict`, gives from `apiSocketPathIn(c.home, "/tmp/bkbus-" + c.uid)` exactly `c.path` and `c.tier`, and `ownFrom === c.ownDirs[0]`, including the tier-3 cases where both home paths are too long. The same file is checked by `bkbus-proto`'s test, so a divergence fails one suite.
  - `override precedence`: `resolveSocketPath("/x/a.sock")` wins over `BKBUS_API_SOCKET`, which wins over the default.
  - `verify accepts the bus's layout`: in a temp home (mode `0755`), tier 2's `.bearingkind-bus/` and `api/` created `0700` with a socket bound inside: `checkSocketDirs` resolves. The same with a short root inside the temp dir for tier 3 (the test never touches the real `/tmp/bkbus-<uid>`).
  - `verify refuses` (Review focus 6), each with `BusError("unsafe-socket-path")` naming the path, and no connect attempt (the fake bus sees no connection): an own directory with mode `0755`; an own directory that is a symlink to a `0700` directory; a UID-owned ancestor with mode `0775`; a socket directory holding a second file.
  - `directory policy matches the shared vector` (round 3 #13): for every `dirCases` entry, whatever its `socket`, the setup runs in a fresh `mkdtemp("/tmp/bk")` root (`mkdir`, then `chmod` to `parseInt(mode, 8)`), and `checkSocketDirs(check, dirname(check))` resolves for `"ok"` and otherwise rejects with `BusError("unsafe-socket-path")` whose message names the case's `refused` path as written (under `/tmp`). This covers the `/tmp` alias accepted, a user-owned symlink to the root-owned sticky `/private/tmp` refused, and a symlink inside the home refused. The same cases run in `bkbus-proto`'s test, so a divergence fails one suite.
  - `verify never creates`: a missing own directory gives `BusUnavailableError`, and the directory still does not exist afterwards.
  - `identifiers checked before any file`: `loadOrCreateKey(dir, "../x", "primary")`, `("a/b.c", …)`, `("com.example.app", "../../k")`, `("com.example.app", "Primary")`, `("bus", …)` and a 129-character ID each throw `TypeError`, and `dir` is still empty afterwards.
  - `file names do not collide`: keys for (`a.b`, `c.d`) and (`a.b.c`, `d`) are two different files with different SPKIs.
  - `key file is 0600 and reused`: the second load returns the same SPKI, and `(statSync(...).mode & 0o777) === 0o600` (round 5: `===` binds tighter than `&`, so the grouping is required); a key file chmodded to `0644` or replaced by a symlink is refused.
  - `state write is atomic`: `writeState` leaves no temp file, and the file parses with `parseStrict`.
  - `cert accepted by node:tls and parses with X509Certificate`: `new X509Certificate(pem).publicKey.export({ type: "spki", format: "der" })` equals the SPKI.
  - `TLS 1.3 only`: a server limited to TLS 1.2 fails the connect.
  - `pinned mismatch rejected`: `connectTls({ pin: otherKey })` rejects with `code === "identity-mismatch"` (Review focus 1, transport part).
  - `exporter is 32 bytes and equals the server's`: the fake bus computes the same exporter.
  - `ENOENT and ECONNREFUSED become BusUnavailableError`, within 200 ms.
  - `rpc maps error.data.code`: an error `{ code: -32032, data: { code: "hop-limit" } }` gives a `HopLimitError` whose message mentions `BUS_TRACE_TOKEN`; `{ code: -32030, data: { code: "rate-limited", retryAfterMs: 250 } }` gives `BusError` with `code "rate-limited"` and `data.retryAfterMs === 250`.
  - `rpc closes on a bad frame` (Review focus 4): a batch, a binary frame, a frame with a duplicate key, one with `2^53`, one with invalid UTF-8 bytes, and one 129 levels deep each close the channel, and every pending call rejects with `JsonProfileError` or `BusError("protocol")`; no notification handler sees the frame.
  - `outgoing values checked`: `call("publish", { payload: { n: 2 ** 53 } })` throws `JsonProfileError` and sends nothing.
- [ ] **Step 2: run.** `npm test`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - `paths.ts`: tier choice by `Buffer.byteLength(path) + 1 ≤ 104`. `checkSocketDirs` walks the path from `/` down with `fs.lstat`, never `stat` or `realpath`. Above `ownFrom`: one mask, `0o022` (group or others may write), as in 08a's Rust (round 4 #8). A directory with `uid === process.getuid()` needs `(mode & 0o022) === 0`; any other directory needs `uid === 0` and, if `(mode & 0o022) !== 0`, the sticky bit (`0o1000`); a symlink is accepted only if its path is one of `TRUSTED_ALIASES` (`/tmp`, `/var`, `/etc`, each to `private/<name>`), its `lstat` has `uid === 0`, and its parent has `uid === 0` and `(mode & 0o022) === 0`; the walk then continues through `readlink`'s target (relative to the parent) with the same rules, and the remaining components after it. Any other symlink, or any other file type, rejects naming the component as written in `path`. Own directories (from `ownFrom` down to the socket's parent) need `isDirectory()` (not a symlink), `uid === process.getuid()` and `(mode & 0o777) === 0o700` (the parentheses are required: `===` binds tighter than `&`, round 5); the socket's directory is read with `readdir` and may hold only the socket's name.
  - `x509.ts` writes a minimal v3 certificate in DER: serial 1, `ecdsa-with-SHA256`, subject and issuer `CN=bkbus-component`, a validity window of now − 1 day to + 10 years, the given SPKI, no extensions, signed with `crypto.sign("sha256", tbs, { key, dsaEncoding: "der" })`.
  - `connectTls` calls `tls.connect({ path, key, cert, minVersion: "TLSv1.3", maxVersion: "TLSv1.3", rejectUnauthorized: false, checkServerIdentity: () => undefined })`. On `secureConnect` it reads `getPeerX509Certificate().publicKey.export({ type: "spki", format: "der" })`, compares it with `pin` when given (mismatch: destroy, reject `identity-mismatch`), then computes `exportKeyingMaterial(32, "EXPORTER-bearingkind-bus-pairing")`.
  - The WebSocket is `new WebSocket("ws://bus/", { createConnection: () => socket, perMessageDeflate: false, maxPayload: 8 * 1024 * 1024 })`, with no `Origin` header.
  - `RpcChannel` sends text frames (after `checkValue`), numbers request IDs sequentially, and parses every incoming text frame with `parseStrictBytes(data)`. A binary frame or a parse failure closes the channel.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `11: TS SDK identifiers, keys, certificate, socket path tiers and directory check, TLS, JSON-RPC channel`

### Task 3: hello and pairing

**Files:**
- Create: `sdk/typescript/src/pairing.ts`, `src/connect.ts`; `conformance/e2e/package.json` (private, `"type": "module"`), `conformance/e2e/lib/bus.ts` (first version; Task 5 extends it)
- Test: `sdk/typescript/test/pairing-vector.test.ts`, `test/pairing-order.test.ts` (fake bus), `test/pairing.test.ts` and `test/pairing-decline.test.ts` (real `bkbusd-fixture`; the decline test is a file of its own so its 20–60 s delay runs in parallel with the rest)

**Interfaces:**
- Consumes, from 08b: `conformance/vectors/pairing/transcript.json` in 08b Task 6's format (`{ version: 1, cases: [ { name, busSpkiHex, componentSpkiHex, exporterHex, nonceB, nonceC, commitment, code, messages: [ { dir: "c2b" | "b2c", json } ] } ] }`, cases `basic` and `leading-zeros`; 11 does not read the scalars); the B.1/B.2 pairing messages; the `paired` notification, which the bus sends only after its commit point (00 "Pairing").
- Consumes, from 10b: `bkbusd-fixture` with the 00 "Processes" flags; `bkbus dev requests` (pairing rows `{ id, kind: "pairing", grantee, code }`), `bkbus dev confirm-pairing <id> <code>` and `bkbus dev confirm-pairing <id> <code> --decline`.
- Produces:
  - `pairingCode(exporter: Buffer, nonceB: Buffer, nonceC: Buffer, busSpki: Buffer, compSpki: Buffer): string`, `commitment(nonceC: Buffer): Buffer`.
  - `connect(opts: { participantId: string; component?: string; name: string; componentName?: string; socketPath?: string; keyDir?: string; onPairingCode?: (code: string, pairingId: string) => Promise<boolean> }): Promise<{ chan: RpcChannel; hello: { version: number; paired: boolean } }>` (`src/connect.ts`, internal; Task 4's `BusClient.connect` wraps it): resolves with the open, paired channel.
  - `runPairing(chan: RpcChannel, conn: { busSpki: Buffer; exporter: Buffer; compSpki: Buffer }, opts: PairingOptions, state: StateStore, hooks?: PairingTestHooks): Promise<void>`, where `PairingOptions = { participantId; name; component; componentName; onPairingCode: (code: string, pairingId: string) => Promise<boolean> }`. `PairingTestHooks = { onPairedNotification?: () => "process" | "drop"; nonceC?: Buffer /* transcript replay only */ }` is exported from `src/pairing.ts` only, never from `src/index.ts`.
  - `conformance/e2e/lib/bus.ts`: `startBus(opts?: { tokenTtlMs?: number; socketsOf?: Bus /* same socket paths, new data dir */ }): Promise<Bus>` with `Bus { dir; apiSocket; ownerSocket; cli(...args: string[]): Promise<any>; stop(): Promise<void> }`, and `autoConfirm(bus): (code, pairingId) => Promise<boolean>`. `startBus` spawns `$BKBUS_BIN_DIR/bkbusd-fixture --home <d>/home --data-dir <d>/data --api-socket <d>/api/a.sock --owner-socket <d>/owner/o.sock --worker-exe $BKBUS_WORKER_EXE --time-zone UTC [--token-ttl-ms N]`, where `d = mkdtemp("/tmp/bke-")` keeps both socket paths short, and waits up to 10 s for both sockets. `startBus` creates `<d>/api` and `<d>/owner` with mode `0700` first, so each socket sits alone in a `0700` directory and passes the SDK's directory check (`/tmp` is a trusted root-owned alias, and its target `/private/tmp` is root-owned and sticky); a `socketsOf` bus reuses the first bus's directories. `cli` runs `$BKBUS_BIN_DIR/bkbus` with `BKBUS_OWNER_SOCKET`, parses stdout with `parseStrict`, and throws `CliError { code, message }` on exit 1 (so a stale row in `dev approve` fails the test). `stop` sends SIGTERM and asserts exit 0. `BKBUS_BIN_DIR` and `BKBUS_WORKER_EXE` come from the runner (the JSON paths printed by `cargo xtask fixture-daemon`; the worker is `target/worker/bkbus-worker`), and default to `<repo>/target/fixture/bin` and `<repo>/target/worker/bkbus-worker`.

- [ ] **Step 1: failing tests.**
  - `pairing code and commitment match the 08b transcript` (vector): for each case the SDK computes `code` from `exporterHex`, the nonces and both SPKIs, and `commitment` from `nonceC`. The same file is checked by 08b's Rust test, so a divergence fails one suite.
  - `pairing messages match the 08b transcript`: a fake bus replays the case's `b2c` messages; `runPairing` with `hooks.nonceC` set to the case's `nonceC` sends exactly the case's `c2b` messages (compared after `canonicalize`), in order.
  - `tentative written before pairConfirm` (fake bus, Review focus 2): the fake bus's `pairConfirm` handler reads the state file **when the request arrives** and finds `tentative` equal to the bus SPKI and no `pinned`.
  - `explicit decline clears, ambiguous close keeps` (fake bus): after `pairConfirm`, one fake bus sends `paired({ approved: false })`: `runPairing` rejects `not-paired` and the state holds neither key. Another closes the connection without `paired`: `runPairing` rejects `not-paired` and the state still has `tentative` = bus SPKI.
  - `pairs over Unix socket, codes agree across Rust and Node` (real daemon): the SDK's `onPairingCode` code equals the code in the bus's `dev requests` row, so the Node and Rust exporters, nonces and SPKIs produce one code on a live connection. After `dev confirm-pairing` and `pairConfirm`: `paired` arrives, the state has `pinned` = bus SPKI and no `tentative`, `chan.call("grants", {})` resolves on the same connection (the `chan` that `connect` returned), and a new connection's `hello` returns `paired: true`.
  - `component-side mismatch` (`onPairingCode` returns `false`): no `pairConfirm` is sent, the connection closes, `connect` rejects with `BusError("not-paired")`, and the state file holds neither key.
  - `declined pairing rejects` (`pairing-decline.test.ts`): the callback notes `t0 = Date.now()`, runs `bkbus dev confirm-pairing <id> <code> --decline` (the owner's decision, which 08b's delay counts from) and returns `true`. `connect` rejects with `BusError("not-paired")` at least 20 s after `t0` and at most 62 s after the decline call returned (§5.3 delay of 20–60 s, plus tick slack; test timeout 75 s). The bus sent `paired({ approved: false })`, so the SDK cleared the tentative key: the state file holds neither `tentative` nor `pinned`.
  - `lost confirmation after commit` (Review focus 2): drive `connectTls` + `RpcChannel` + `runPairing` with `autoConfirm` and `hooks.onPairedNotification = () => "drop"`, which destroys the socket when `paired` arrives and before the SDK reads it. The bus sends `paired` only after its commit, so the drop happens after the commit. Afterwards the state has `tentative` = bus SPKI and no `pinned`. Then `connect` (this task's, `src/connect.ts`) **without** `onPairingCode` resolves: `hello.paired === true`, the state now has `pinned` = bus SPKI and no `tentative`, and `chan.call("grants", {})` resolves. `BusClient` is Task 4's and is not used here.
  - `drop before the owner confirms`: pair until the code, send `pairConfirm`, destroy the socket before any owner confirmation. No `paired` arrived, so the disconnect is ambiguous and the state still has `tentative` = bus SPKI. `bkbus dev confirm-pairing` on that ID now fails (the request was withdrawn, 08b). `connect` (this task's) without a callback gets `hello.paired === false`, clears the tentative key, and rejects with `BusError("not-paired")`; the state file then holds neither key.
  - `unpaired without a callback`: a fresh key and no `onPairingCode`: `connect` sends `hello`, gets `paired: false`, sends no `pair`, closes, and rejects with `BusError("not-paired")`; `bkbus dev requests` shows no pairing row.
  - `paired key with no pin`: pair, then delete the state file. `connect` rejects with `BusError("identity-mismatch")` (a paired key never trusts an unpinned bus) and writes no state.
  - `wrong pinned key` (Review focus 1): pair, stop the bus, start a second bus with a new data dir on the same socket paths (`startBus({ socketsOf: first })`). `connect` rejects with `identity-mismatch`, and the state file is byte-for-byte unchanged.
- [ ] **Step 2: run.** `cargo xtask jsrt && cargo xtask fixtures && cargo xtask sign && cargo xtask fixture-daemon && cd sdk/typescript && npm test` (the build order of 00 and of Task 7's runner). Expected: FAIL.
- [ ] **Step 3: implement.** `runPairing` follows §5.1 on one connection:
  1. `pair({ participantId, name, component, componentName })`, then `pairCommit({ pairingId, commitment: b64(sha256(nonceC)) })`, then `pairReveal({ pairingId, nonceC: b64(nonceC) })`.
  2. Require `challengeRequired === false`. The slice uses the Unix socket only, so on `true` close and reject with `BusError("not-permitted")`; installation binding is a later plan.
  3. Compute the code and await `onPairingCode`. On `false`, close and reject `not-paired`. On `true`, **write the state with `tentative` = bus SPKI (fsync and rename complete), then send `pairConfirm`**.
  4. On `paired({ approved: true })`, write `pinned` = bus SPKI and drop `tentative`. On `paired({ approved: false })`, write the state without `tentative` (atomically, as above), then reject `not-paired`: the bus said no, so nothing is ambiguous. On a closed connection with no `paired`, reject `not-paired` and keep `tentative`: the bus may have committed, and the next `hello` says whether the key is paired.

  `connect` (`src/connect.ts`): validate identifiers, load the key and state, `resolveSocketPath(opts.socketPath)` and `checkSocketDirs` (Task 2; a refusal rejects before any connection), `connectTls` with `pin = pinned ?? tentative`, then `hello({ versions: [1] })`.
  - `paired: true`: with `pinned`, open the session; with only `tentative`, promote it to `pinned`; with neither, reject `identity-mismatch`.
  - `paired: false`: clear `tentative`. With `onPairingCode`, run pairing on this connection. Without it, close and reject `not-paired`. The SDK never pairs without the callback.

  The pairing deadline is 5 minutes (§5.1); a timeout gives `BusError("not-paired")`.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `11: TS SDK pairing, tentative pin before pairConfirm, lost-confirmation recovery`

### Task 4: `BusClient` API and trace tokens

**Files:**
- Create: `sdk/typescript/src/client.ts`, `src/trace.ts`, `src/manifest.ts`; `conformance/e2e/fixtures/sdk/{x.alpha,x.beta}/manifest.json` (11's own manifests, not shared fixtures); `conformance/e2e/lib/bus.ts` additions: the owner decision driver below and `waitFor(fn, ms)` (polls `fn` until it returns a truthy value, which it returns; throws on timeout)
- Test: `sdk/typescript/test/serve.test.ts` (fake bus), `test/client.test.ts` and `test/tokens.test.ts` (real `bkbusd-fixture`), `conformance/e2e/dev-wire.test.ts` (wire shapes)

**Interfaces:**
- Consumes: the B.2/B.3 methods and notifications (07a, 07b, 07c, 09); `bkbus dev requests` and `bkbus dev approve <id> --rows …` (10b, over `dev.decide`, which sends each named row as `DevRowDecision { index, shown }` with `shown` exactly as fetched, prints the `DevDecideResult`, and exits 1 when a row is stale); `conformance/fixtures/owner/dev-wire.json` (07a Task 5); `dev trace` (07c, 10a, 10b). `dev trace <id>` (a trace ID, or any node or token-use record ID in it) returns `TraceNodeInfo[]` as 00 "Owner wire types" defines it: `id` for every node, `kind` (`event | delivery | wake | notification | action | denial | drop | token`), `traceId`, `generation`, `causedBy`, `hops`, `chain` (`{ grantee, listenerId }[]`), `topic`, `target`, `presentedBy`, `token` (`"valid" | "stale" | "forged" | "unverifiable"`), `staleParent` (`{ traceId, nodeId }`), and for wakes `outcome`, written onto the wake's own node when the wake is final (04's `trace_set_outcome`: one node per ID, never a second node). A token-use record (kind `token`, one per presenting operation, 00 "Trace codec") also has `operation` (`publish | wake | notify`) and `result` (`{ nodeId }`, `{ repeatOf }` or `{ refused }`); it sits under the origin's trace for `valid` and `stale`, otherwise under the created node's trace.
- Produces, in `conformance/e2e/lib/bus.ts` (the fixture driver; every test that approves uses it): `approvableRows(req: DevRequest): DevRowDecision[]` (the rows with `approvable: true`, as `{ index, shown }` with `shown` unchanged) and `approve(bus, req): Promise<DevDecideResult>`, which asserts that every row of a member not declined is either `approvable: true` or `state: "informational"` (a declined member's rows are skipped), runs `bkbus dev approve <id> --rows <indexes of approvableRows(req)>`, and asserts `stale` is empty and `applied` equals those indexes.
- Produces (`src/index.ts` exports):

```ts
export class BusClient {
  static connect(opts: { participantId: string; component?: string /* default "primary" */; name: string; componentName?: string;
                         socketPath?: string; keyDir?: string;
                         onPairingCode?: (code: string, pairingId: string) => Promise<boolean> /* absent: an unpaired key rejects with not-paired */ }): Promise<BusClient>;
  register(manifest: object, bundle?: Uint8Array /* zip */): Promise<{ grants: Grant[]; pending: Pending[] }>;
  bindTopics(versions: Record<string, number>): void;             // full topic name → schema version the app was built against (§13.9)
  trigger(topic: string, payload: unknown, opts?: { expiresInMs?: number; traceToken?: string }): Promise<{ eventId: string; traceWarning?: "invalid-trace-token" }>;
  publish(topic: string, schemaVersion: number, payload: unknown, opts?: { expiresInMs?: number; traceToken?: string }): Promise<{ eventId: string; traceWarning?: "invalid-trace-token" }>;
  wake(target: { participant: string; entry: string; entryVersion: number }, payload: unknown,
       opts?: { idempotencyKey?: string; traceToken?: string }): Promise<{ wakeId: string; traceWarning?: "invalid-trace-token" }>;
  notify(n: Notification, opts?: { traceToken?: string }): Promise<{ notificationId: string; traceWarning?: "invalid-trace-token" }>;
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
export function topicVersionsOf(manifest: { id: string; topics?: { name: string; schemaVersion: number }[] }): Record<string, number>;
export type WakeDelivery = { wakeId: string; entry: string; entryVersion: number; payload: unknown;
  source: { participant: string; verified: boolean }; traceToken: string; idempotencyKey?: string; signal: AbortSignal };
export type ActionDelivery = { action: NotificationAction; traceToken: string; signal: AbortSignal };
```
`WakeDelivery.idempotencyKey` is passed through unchanged. An explicit key is at most 128 characters (§10.2); a default key is delivered as `"default:" + hex(SHA-512(..))`, 136 characters (00 "Wake keys"), so no explicit key equals it. The SDK checks only that an incoming key is a string and applies no length limit to it; the SDK and the fixtures never parse it.

**Topic binding (gap #34).** `bindTopics` is the only way a version is bound, and its input is a build-time constant: an app binds its own topics with `bindTopics(topicVersionsOf(manifest))`, using the manifest it ships, and foreign topics (`trigger` grants) with literals. Rebinding a topic to a different version throws `TypeError`. `register(manifest)` throws `TypeError` before sending when a declared topic is bound to a version other than the manifest's `schemaVersion`, which catches drift between the shipped manifest and the code. Nothing received from the bus changes a binding.

- [ ] **Step 1: failing tests.**

  `serve.test.ts` (fake bus, so frames are observed exactly and timers are short):
  - `serve sends the cumulative set`: two `serve` calls send `wakeEntries` with both entries, since each `serve` replaces the connection's set (B.2).
  - `default idempotency key passed through`: a `wake` notification carrying a 136-character `"default:" + 128 hex` key reaches the handler with `idempotencyKey` unchanged, and the ack is sent.
  - `ack ok and error`: a handler that resolves acks `{ id: wakeDeliveryId, outcome: "ok" }`; one that throws `"boom"` acks `outcome "error", error "boom"`; a 2 KiB error of multi-byte characters is cut to at most 1 024 bytes on a UTF-8 boundary (Review focus 3).
  - `cancel aborts and suppresses the ack`: the fake sends `cancel { id: wakeDeliveryId }`; the handler's `signal` aborts; when the handler later resolves, no `ack` frame is sent.
  - `no ack after timeoutMs`: with `timeoutMs: 200` and a handler resolving at 300 ms, no `ack` frame is sent.
  - `action ack uses actionDeliveryId` and `cancel` aborts an action handler the same way.
  - `bindings are build-time only`: `bindTopics({"x.alpha/t.ping": 1})`; a `grantsChanged` notification naming version 2 of that topic arrives; `trigger` still sends `schemaVersion: 1`. `bindTopics({"x.alpha/t.ping": 2})` throws `TypeError`. `trigger` on an unbound topic throws `TypeError` and sends nothing. `register` of a manifest declaring `t.ping` at version 2 throws `TypeError` and sends nothing.

  `client.test.ts` (real daemon; `x.alpha` declares dispatch topic `t.ping` v1 and requests `wake` on `x.beta/do.it` and `notify`; `x.beta` declares wake entry `do.it` v1 (`{ n: integer }`, `maxPerHour: 60`); both pair with `autoConfirm`, register, and the test approves their requests with the driver's `approve`):
  - `register and trigger`: `trigger("x.alpha/t.ping", …)` returns an `eventId`, and `dev trace <eventId>` shows an event node with `hops: 0`.
  - `wake delivered and acked`: `x.beta` serves `do.it` with a handler that resolves an `entered` promise and then awaits a `release` promise the test holds, so the SDK cannot ack until the test lets it (round 4 #11). `alpha.wake(...)` returns `{ wakeId }` with no `traceWarning`. After `entered`: the handler saw the payload, `source.participant === "x.alpha"`, `verified === false`, and a non-empty `traceToken`; `dev trace <wakeId>` holds **exactly one** node with `id === wakeId`, and that node has no `outcome` member; the test keeps it as `before`. Then it resolves `release`. The node reaches `outcome: "acked"` (polled with `waitFor`, since the ack is asynchronous); `dev trace <wakeId>` still holds exactly one node with that ID, and it deep-equals `{ ...before, outcome: "acked" }` (finality updates the node in place, 00 "Trace codec", round 3 #11). A second wake whose handler throws reaches `outcome: "acked-error"` on its one node.
  - `kv value depth` (amendment 0005): `kv.set` with a value of depth 64 succeeds and `kv.get` returns it unchanged; depth 65 is refused by the SDK before sending (`BusError("invalid-payload")`, no frame sent) and, sent raw past the SDK, by the bus with the same code; `compareAndSet` with an `expected.value` of depth 65 (and a valid `value`) resolves `false`.
  - `kv round trip and quota`: `set`, `get`, `list`, `compareAndSet` (both outcomes), `delete`. Then values of 60 KiB each (under the payload limit, at a pace within the KV rate limit) until the first write that brings the namespace over 1 MiB (07b's accounting) fails with `BusError("kv-quota-exceeded")`; every earlier write succeeded.
  - `bus stopped → BusUnavailableError immediately`: after `bus.stop()`, a call on the open client and a new `connect` each reject with `BusUnavailableError` in under 200 ms, with no retry.

  `tokens.test.ts` (real daemon started with `--token-ttl-ms 3000`; same participants; `T1` is the `traceToken` beta's handler receives for alpha's untokened wake `W1`, and `W1` below is that wake's `TraceNodeInfo`, the node with `id === wakeId` in `dev trace <wakeId>`). `node(N)` is the one node with `id === N` in `dev trace N` (it asserts there is exactly one); `uses(T, N)` are the nodes of kind `token` in `dev trace T` whose `result` names `N`:
  - `valid token links across participants` (#9): alpha presents beta's `T1`. `publish(…, { traceToken: T1 })`, `wake(…, { traceToken: T1 })` and `notify({ title: "t" }, { traceToken: T1 })` each return no `traceWarning`. For each new node ID `N`, `node(N)` has `causedBy === W1.id`, `hops === W1.hops + 1`, `generation === W1.generation`, `traceId === W1.traceId`, `token === "valid"`, `presentedBy === "x.alpha"` and no `staleParent`. `uses(W1.traceId, N)` is exactly one record with `result: { nodeId: N }`, `operation` = `"publish"`, `"wake"` or `"notify"`, `token: "valid"` and `presentedBy: "x.alpha"`.
  - `BUS_TRACE_TOKEN is read at call time`: with `process.env.BUS_TRACE_TOKEN = T1` and no option, `publish` links to `W1` as above; an explicit `opts.traceToken` takes precedence over the variable.
  - `every presentation is logged once` (§12.2 per-use log): alpha wakes `do.it` twice with `{ idempotencyKey: "k1", traceToken: T1 }`; both return the same `wakeId` `W`, and `dev trace W1.traceId` has exactly two token records with `operation: "wake"`, results `{ nodeId: W }` and `{ repeatOf: W }`. Then alpha wakes `do.it` with `entryVersion: 2` (not declared) and `T1`; the call rejects with a `BusError` `e`, and `dev trace W1.traceId` has one more token record with `result: { refused: e.code }`.
  - `tampered real token warns and starts a new trace` (#9, Review focus 5): `T1x` = `T1` decoded from base64url, last byte (inside the Poly1305 tag) XORed with `0x01`, re-encoded. The key ID and length are unchanged, so only authentication fails. `publish`, `wake` and `notify` with `T1x` each **succeed** with `traceWarning: "invalid-trace-token"`; each new node `node(N)` has `causedBy: null`, `hops: 0`, a `traceId` different from `W1.traceId`, `token: "forged"` and `presentedBy: "x.alpha"`, and `uses(node(N).traceId, N)` is one record with `token: "forged"`.
  - `malformed token: no warning` (00 "Trace codec"): `publish` with `"!!"` (not base64url) succeeds with **no** `traceWarning`; `node(N)` has `causedBy: null`, `hops: 0`, `token: "unverifiable"` and `presentedBy: "x.alpha"`.
  - `expired token: no warning, stale parent` (#9): wait until 3.5 s after `T1` was received (time really passes; the daemon's TTL is 3 s). `publish` with `T1` succeeds with **no** `traceWarning`; `node(N)` starts a new trace (`hops: 0`, `causedBy: null`, `traceId !== W1.traceId`) with `token: "stale"` and `staleParent` deep-equal to `{ traceId: W1.traceId, nodeId: W1.id }`. `uses(W1.traceId, N)` is one record with `token: "stale"` (a stale use is logged under the origin's trace).

  `conformance/e2e/dev-wire.test.ts` (no daemon; reads `conformance/fixtures/owner/dev-wire.json` with `parseStrict`):
  - `dev wire shapes`: every `DevRequest` has `id`, `kind` (one of `pairing`, `pairing-conflict`, `consent`, `automation-group`, `launch-target`, `rename`), `grantee` and `rows`; every row has `index`, `state` (one of `open`, `suspended-for-review`, `waiting-object`, `forbidden`, `incompatible`, `declined`, `informational`), a boolean `approvable`, and `shown` with `kind` and `rowKey`. The fixture's `DevDecision` has exactly the keys `requestId`, `approve`, `rows`, and each of its rows exactly `index` and `shown`.
  - `driver picks approvable rows`: for each fixture request, `approvableRows(req)` returns `{ index, shown }` for exactly the rows with `approvable: true`, each `shown` deep-equal to the row's, and no row with `approvable: false`.
- [ ] **Step 2: run.** `npm test` in `sdk/typescript`, and `node --test --experimental-strip-types dev-wire.test.ts` in `conformance/e2e`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - `connect` as in Task 3, then the session is open.
  - Notifications are routed by method:
    - `wake` calls the entry's handler with an `AbortController` per `wakeDeliveryId`, then `ack({ id: wakeDeliveryId, outcome })`, unless it was cancelled or `timeoutMs` passed.
    - `action` goes to `onAction` with `ack({ id: actionDeliveryId, … })` under the same rules. The SDK sends `serve({ notificationActions: true })` with the current entry set once `onAction` is called.
    - `cancel` aborts the matching handler. `grantsChanged` goes to its callback.
  - `trace.ts`: `resolveToken(opts) = opts?.traceToken ?? process.env.BUS_TRACE_TOKEN ?? undefined`; results pass `traceWarning` through unchanged.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `11: BusClient API (publish, wake, notify, serve, actions, kv, grants, trace tokens)`

### Task 5: §17.1 end to end (JavaScript and Rust `lupe-mail`)

**Files:**
- Create:
  - `conformance/e2e/lib/bus.ts` additions: `startFixture(name, bus)` (each fixture is a child process speaking stdio JSON lines), `expectedHash(name)` (the `contentHash` of the fixture's `expected.json`), `fx(name)` (stages a shared automation fixture by the README's bundle rule, the same files `automation_fixture` selects: everything except `expected.json`, `Cargo.toml`, `Cargo.lock`, `src/` and `target/`, so the Rust fixture contributes `automation.json` and its built `.wasm`, into a fresh temporary directory, and returns that path; the CLI's directory walk then sees exactly the bundle; where the fixture has `expected.json`, the test asserts the proposal's returned `contentHash` equals it);
  - `conformance/e2e/lib/zip.ts`: a deterministic stored-only (no compression) zip writer (`zlib.crc32`, fixed timestamps, sorted entries), for bundles;
  - `conformance/e2e/fixtures/gmailtray.ts`, `tasktray.ts`, `tasktray-cli.ts`, `taskflow.ts`;
  - `conformance/e2e/mail-to-review.test.ts`.
- Consumes, from 03: `conformance/fixtures/participants/{gmailtray,tasktray,taskflow}/` (`tasktray` is Appendix C.1 **verbatim, `launch` included**) and `conformance/fixtures/automations/{lupe-mail-js,lupe-mail-rust,agent-tasks,review-ready}/`. The Rust component is built by `cargo xtask fixtures` (05a) into `automations/lupe-mail-rust/lupe_mail.wasm` (gitignored). Fixtures import `@bearingkind/bus-client` from the packed tarball (Task 7), never from `sdk/typescript/src`.

**C.1 and `launch` in the slice.** TaskTray registers C.1 as is. Its `launch` is validated and stored as an unapproved launch target (00 "Slice simplifications"); `dev requests` shows it as a `launch-target` row that nothing approves, and wakes go to TaskTray's serving connection as if it had no launch target.

**The TaskTray CLI in the slice.** §17.1 has the TaskTray CLI join TaskTray as a second component, but the slice can't: token joins of unverified participants are M2, and verified joins need macOS signing (a later plan). So `tasktray-cli.ts` is a child process that the Taskflow fixture spawns with `BUS_TRACE_TOKEN` in its environment, as an agent session would. It hands `{ command, args, traceToken: process.env.BUS_TRACE_TOKEN }` to the TaskTray fixture over a fixture-local Unix socket, and the TaskTray **primary** publishes with that token as `opts.traceToken`. This keeps the token's path (wake → environment → child process → publish) under test. Joining as a component is tested in M2 (gap #33).

**TaskTray fixture state.** Tasks have revisions: creation gives revision 1, and each change (status or a local edit) adds 1. `task.status-changed` carries the revision after the change. On `task.update` the fixture applies the change only when `expectedRevision` equals the current revision, then acks `ok`; otherwise it changes nothing and acks `outcome: "error", error: "revision conflict"` (§17.1). It records every ack it sends and the `eventId` of every publish. Control commands over stdio: `createTask(title, attrs)`, `setStatus(id, status)` (publishes `task.status-changed` with no token), `edit(id)` (revision + 1, no publish), `task(id)`, `acks()`, `events()`.

- [ ] **Step 1: failing test** (`describe` runs twice, with `LUPE = "lupe-mail-js"` and `"lupe-mail-rust"`; `setup()` gives each test a fresh bus, the three fixtures paired with `autoConfirm`, and the three automations proposed and approved):

```ts
async function wakeNode(bus, wid) {                                       // the one node with that ID (round 3 #11)
  const m = (await bus.cli("dev","trace", wid)).filter(x => x.id === wid);
  assert.equal(m.length, 1, wid); return m[0];
}
async function setup() {
  const bus = await startBus();
  const gm = await startFixture("gmailtray", bus), tt = await startFixture("tasktray", bus), tf = await startFixture("taskflow", bus);
  const prop = await bus.cli("automation","propose", fx(LUPE), fx("agent-tasks"), fx("review-ready"), "--title","Mail to review");
  assert.equal(prop.proposals.length, 3);
  const source = { "lupe-mail": LUPE, "agent-tasks": "agent-tasks", "review-ready": "review-ready" };   // proposal ID → fixture
  assert.deepEqual(prop.proposals.map(p => p.id).sort(), Object.keys(source).sort());   // exactly these three IDs
  for (const [id, name] of Object.entries(source)) {
    const p = prop.proposals.find(p => p.id === id);
    if (name !== "lupe-mail-rust") assert.equal(p.contentHash, expectedHash(name));   // only the Rust build has no expected.json
  }   // lupe-mail-rust has no expected.json (its .wasm is built)
  const [req] = (await bus.cli("dev","requests")).filter(r => r.kind === "automation-group");
  assert.ok(req.rows.every(r => r.state === "open" && r.approvable));
  await approve(bus, req);                                                // DevRowDecision { index, shown } per row; throws on a stale row
  return { bus, gm, tt, tf };
}
test(`§17.1 mail to review (${LUPE})`, async () => {
  const { bus, gm, tt, tf } = await setup();
  // C.1 registered verbatim: launch stored inertly, never approved
  assert.ok((await bus.cli("dev","requests")).some(r => r.kind === "launch-target" && r.grantee === "com.bearingkind.tasktray"));
  // negative: mail from someone else wakes nothing
  await gm.publishMail({ fromAddress: "someone@example.com", domainAuth: "pass", threadId: "t_0" });
  assert.equal(await tf.nextWake(1500), null);
  // 1 → 2: Lupe's mail wakes agent.run
  const e1 = await gm.publishMail({ fromAddress: "lupe@example.com", domainAuth: "pass", threadId: "t_123" });
  const w1 = await tf.nextWake(5000);
  assert.equal(w1.source.participant, "owner/lupe-mail");
  assert.deepEqual(w1.payload, { project: "inbox", prompt: "Read Gmail thread t_123 and create a TaskTray task for it.", label: "Mail from Lupe" });
  // 3 → 4: the stand-in CLI creates a task tagged "agent" with the inherited token; agent-tasks wakes agent.run again
  const w2 = await tf.nextWake(5000);
  assert.equal(w2.source.participant, "owner/agent-tasks"); assert.match(w2.payload.prompt, /^Work on TaskTray task /);
  // 5 → 6: the second session moves the task to review; review-ready notifies
  const n = await waitFor(async () => (await bus.cli("dev","inbox")).find(e => e.title === "Task ready for review"), 5000);
  assert.deepEqual(n.actions.map(a => a.id), ["approve","reopen"]);
  const id = tt.lastTaskId;
  assert.deepEqual(await tt.task(id), { status: "review", revision: 2 });   // created at 1, moved to review at 2
  // 7 → 8: the owner approves; TaskTray applies task.update at the reviewed revision and acks ok
  await bus.cli("dev","activate-action", n.notificationId, "approve");
  const u = await tt.nextWake(5000);
  assert.equal(u.entry, "task.update"); assert.equal(u.source.participant, "owner/review-ready");
  assert.deepEqual(u.payload, { taskId: id, status: "done", expectedRevision: 2 });
  await waitFor(async () => (await wakeNode(bus, u.wakeId)).outcome === "acked", 5000);   // the bus accepted the ack
  assert.equal((await tt.acks()).find(a => a.wakeId === u.wakeId).outcome, "ok");
  assert.deepEqual(await tt.task(id), { status: "done", revision: 3 });     // the wake was applied
  // trace (§17.1 table, §12.1): exact parents, hops and generations
  const [e2, e3] = await tt.events();                                       // task.created, task.status-changed
  const nodes = await bus.cli("dev","trace", e1.eventId);
  const at = (id) => { const m = nodes.filter(x => x.id === id); assert.equal(m.length, 1, id); return m[0]; };   // one node per ID
  const G = at(e1.eventId).generation;
  const chainOf = (x) => [x.id, x.causedBy, x.hops, x.generation === G];
  assert.deepEqual(chainOf(at(e1.eventId)),  [e1.eventId, null, 0, true]);
  assert.deepEqual(chainOf(at(w1.wakeId)),   [w1.wakeId, e1.eventId, 1, true]);
  assert.ok(at(w1.wakeId).token == null && at(w1.wakeId).presentedBy == null);   // a hosted wake presents no token
  assert.deepEqual(chainOf(at(e2.eventId)),  [e2.eventId, w1.wakeId, 2, true]);
  assert.equal(at(e2.eventId).presentedBy, "com.bearingkind.tasktray"); assert.equal(at(e2.eventId).token, "valid");
  const use = (nid) => nodes.filter(x => x.kind === "token" && x.result?.nodeId === nid);   // §12.2 per-use records
  for (const e of [e2, e3]) assert.deepEqual(use(e.eventId).map(r => [r.operation, r.token, r.presentedBy]),
                                             [["publish", "valid", "com.bearingkind.tasktray"]]);
  assert.deepEqual(chainOf(at(w2.wakeId)),   [w2.wakeId, e2.eventId, 3, true]);
  assert.deepEqual(chainOf(at(e3.eventId)),  [e3.eventId, w2.wakeId, 4, true]);
  assert.deepEqual(chainOf(at(n.notificationId)), [n.notificationId, e3.eventId, 5, true]);
  assert.deepEqual(at(n.notificationId).chain.map(c => c.grantee), ["owner/lupe-mail","owner/agent-tasks","owner/review-ready"]);
  const action = nodes.find(x => x.kind === "action");
  assert.equal(action.causedBy, n.notificationId); assert.equal(action.hops, 0); assert.notEqual(action.generation, G);
  assert.deepEqual(action.chain, []);
  assert.deepEqual([at(u.wakeId).causedBy, at(u.wakeId).hops, at(u.wakeId).generation], [action.id, 1, action.generation]);
  assert.equal(at(u.wakeId).outcome, "acked");                              // the outcome sits on the node with its original metadata
  assert.ok(new Set(nodes.map(x => x.traceId)).size === 1);                 // one trace T (token records of valid uses included)
  const after = (await bus.cli("dev","inbox")).find(e => e.notificationId === n.notificationId);
  assert.ok(after === undefined || after.state !== "failed-action");        // §12.4: the entry may already be removed
});
test(`Approve while TaskTray is disabled (${LUPE})`, async () => {          // §10.4: "the M1 fixture covers Approve … while TaskTray is disabled"
  const { bus, tt } = await setup();
  const id = await tt.createTask("Disabled case", []); await tt.setStatus(id, "review");
  const n = await waitFor(async () => (await bus.cli("dev","inbox")).find(e => e.title === "Task ready for review"), 5000);
  await tt.client.setEnabled(false);
  await bus.cli("dev","activate-action", n.notificationId, "approve");
  const entry = await waitFor(async () => (await bus.cli("dev","inbox")).find(e => e.notificationId === n.notificationId && e.state === "failed-action"), 5000);
  assert.match(entry.error, /participant-disabled/);
  const s = await bus.cli("automation","status","review-ready");
  assert.equal(s.recent[0].outcome, "refused-downstream"); assert.equal(s.recent[0].code, "participant-disabled");
  await tt.client.setEnabled(true);
  assert.equal(await tt.nextWake(1500), null);                             // nothing was accepted, so nothing arrives later
  assert.deepEqual(await tt.task(id), { status: "review", revision: 2 });
});
test(`revision conflict is acknowledged as an error (${LUPE})`, async () => {
  const { bus, tt } = await setup();
  const id = await tt.createTask("Conflict case", []); await tt.setStatus(id, "review");   // revision 2, notified with revision 2
  const n = await waitFor(async () => (await bus.cli("dev","inbox")).find(e => e.title === "Task ready for review"), 5000);
  await tt.edit(id);                                                        // revision 3: the reviewed revision is stale
  await bus.cli("dev","activate-action", n.notificationId, "approve");
  const u = await tt.nextWake(5000); assert.equal(u.payload.expectedRevision, 2);
  await waitFor(async () => (await wakeNode(bus, u.wakeId)).outcome === "acked-error", 5000);
  const ack = (await tt.acks()).find(a => a.wakeId === u.wakeId);
  assert.deepEqual([ack.outcome, ack.error], ["error", "revision conflict"]);
  assert.deepEqual(await tt.task(id), { status: "review", revision: 3 });   // unchanged
  const entry = await waitFor(async () => (await bus.cli("dev","inbox")).find(e => e.notificationId === n.notificationId && e.state === "failed-action"), 5000);
  assert.match(entry.error, /revision conflict/);                          // §10.4: the inbox shows the recipient's error text
});
test(`refused downstream (${LUPE})`, async () => {                          // §8.6: lupe-mail against a disabled target
  const { bus, gm, tf } = await setup();
  await tf.client.setEnabled(false);
  await gm.publishMail({ fromAddress: "lupe@example.com", domainAuth: "pass", threadId: "t_9" });
  const s = await waitFor(async () => { const s = await bus.cli("automation","status","lupe-mail"); return s.refusedDownstream.last24h >= 1 && s; }, 5000);
  assert.equal(s.recent[0].outcome, "refused-downstream"); assert.equal(s.recent[0].code, "participant-disabled");
});
```

- [ ] **Step 2: run.** `cd conformance/e2e && node --test --experimental-strip-types mail-to-review.test.ts` (after Task 7's build steps, or with `BKBUS_BIN_DIR` and `BKBUS_WORKER_EXE` set). Expected: FAIL.
- [ ] **Step 3: implement the fixtures.**
  - `gmailtray.ts`: pairs, registers its manifest, `bindTopics(topicVersionsOf(manifest))`, and offers `publishMail(fields)`, which fills the remaining `mail.received` fields with fixed values and returns `{ eventId }`.
  - `tasktray.ts`: registers the C.1 manifest and bundle (`lib/zip.ts`), `bindTopics(topicVersionsOf(manifest))`, `serve("task.update", [1])`, and keeps the task state above. It listens on the fixture socket for CLI commands `create` and `status` and publishes `task.created` / `task.status-changed` with the received token.
  - `taskflow.ts`: `serve("agent.run", [1])`. For each wake it spawns `tasktray-cli.ts` with `BUS_TRACE_TOKEN = wake.traceToken`: for label "Mail from Lupe", `create "Lupe's mail" --attr agent`; for labels starting "Task ", `status <id> review`.
  - Every fixture exposes `nextWake(ms)` (wake deliveries in order, `null` on timeout) and `client` (a proxy for `setEnabled`).
- [ ] **Step 4: run.** Expected: PASS for both `lupe-mail` variants.
- [ ] **Step 5: commit.** `11: §17.1 end to end (JS and Rust lupe-mail), applied update, disabled Approve, revision conflict`

### Task 6: §17.4 end to end (agent wiring with only `bkbus`)

**Files:**
- Create: `conformance/e2e/agent-wiring.test.ts`, `conformance/e2e/fixtures/agent.ts` (the scripted agent), `fixtures/gmailtray-starred.ts`, `fixtures/tasktray-create.ts`
- Consumes, from 03: `conformance/fixtures/participants/{gmailtray-starred,tasktray-create}/`, with `mail.starred` (view `headers`: `threadId`, `subject`, `fromAddress`; two examples) and `task.create` (`{ title, notes? }`, `maxPerHour: 30`, one example); `conformance/fixtures/automations/starred-to-task/`, plus `starred-to-task-probe/` (the same manifest, with `notes` set to `Object.keys(event.payload).sort().join(",")`).

**Scope.** This runs on `bkbusd-fixture` like every other E2E test. `ScriptedAgent` keeps the test honest about what the agent part of the flow uses (an allow-list: `catalogue`, `guide`, `automation check|test|propose|status|export`), but it is a harness, not a security check: a refusal inside it never reaches the daemon. The check that a production daemon has no approval path is 10b's release check (production `bkbusd`, raw owner-socket client); 11 does not repeat it.

- [ ] **Step 1: failing test**

```ts
test("§17.4 an agent connects two apps", async () => {
  const bus = await startBus(); const gm = await startFixture("gmailtray-starred", bus); const tt = await startFixture("tasktray-create", bus);
  const agent = new ScriptedAgent(bus);
  const sum = await agent.run("catalogue","--summary");
  assert.ok(sum.participants.some(p => p.topics.some(t => t.name === "com.bearingkind.gmailtray/mail.starred")));
  const topic = (await agent.run("catalogue","--topic","com.bearingkind.gmailtray/mail.starred")).participants[0].topics[0];
  const dir = await agent.writeAutomation("starred-to-task");      // fx(): the bundle-rule files only, into a temp dir, as an agent would write it; the proposal's contentHash is asserted against expected.json
  assert.equal((await agent.run("automation","check", dir)).ok, true);
  const ex = await agent.writeFile("example-1.json", { kind: "event", topic: topic.name, payload: topic.examples[0] });
  const dry = await agent.run("automation","test", dir, "--event", ex);
  assert.equal(dry.outcome, "ok"); assert.equal(dry.calls.length, 1);
  assert.equal(dry.calls[0].target, "com.bearingkind.tasktray/task.create"); assert.equal(dry.calls[0].result, "would-accept");
  assert.equal(await tt.nextWake(1000), null);                       // the dry run performed nothing
  const prop1 = await agent.run("automation","propose", dir);
  assert.equal(prop1.proposals[0].contentHash, expectedHash("starred-to-task"));   // expected.json of the source fixture
  // the test, as the owner, approves; the rows show fields subject and threadId only, and the whole wake limit
  const reqs = (await bus.cli("dev","requests")).filter(r => r.kind === "automation-group" && r.rows.some(row => row.member === "starred-to-task"));
  assert.equal(reqs.length, 1); const [req] = reqs;                // the group request naming this member (00: DevRow.member)
  const row = (cap) => req.rows.find(r => r.shown.kind === "grant" && r.shown.capability === cap);
  assert.deepEqual(Object.keys(row("observe").shown.view.fields).sort(), ["subject","threadId"]);
  assert.deepEqual(row("wake").shown.wakeShares, { "owner/starred-to-task": 30 });   // the whole allocation for task.create
  assert.ok(req.rows.every(r => r.state === "open" && r.approvable));
  await approve(bus, req);                                         // the fixture driver: DevRowDecision { index, shown }
  await gm.publishStarred({ threadId: "t_1", subject: "Re: invoice", fromAddress: "a@example.com" });
  const w = await tt.nextWake(5000);
  assert.equal(w.source.participant, "owner/starred-to-task");
  assert.deepEqual(w.payload, { title: "Re: invoice", notes: "Gmail thread t_1" });
});
test("§17.4 the handler never receives fromAddress", async () => {   // §7.2 field subset, on the real path
  const bus = await startBus(); const gm = await startFixture("gmailtray-starred", bus); const tt = await startFixture("tasktray-create", bus);
  const agent = new ScriptedAgent(bus);                              // fresh setup: nothing shared with the test above
  const dir = await agent.writeAutomation("starred-to-task-probe");
  const prop = await agent.run("automation","propose", dir);
  assert.equal(prop.proposals[0].contentHash, expectedHash("starred-to-task-probe"));
  const reqs = (await bus.cli("dev","requests")).filter(r => r.kind === "automation-group" && r.rows.some(row => row.member === "starred-to-task-probe"));
  assert.equal(reqs.length, 1); const [req] = reqs;                // the group request naming this member (00: DevRow.member)
  await approve(bus, req);
  await gm.publishStarred({ threadId: "t_2", subject: "Probe", fromAddress: "a@example.com" });
  assert.equal((await tt.nextWake(5000)).payload.notes, "subject,threadId");
});
```
- [ ] **Step 2: run.** Expected: FAIL.
- [ ] **Step 3: implement** `ScriptedAgent` and the two participant fixtures, reusing `lib/bus.ts`.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `11: §17.4 end to end (agent wiring through bkbus only)`

### Task 7: one-command runner and packed SDK

**Files:**
- Create: `conformance/e2e/run.sh`, `conformance/e2e/packed-entry.test.ts`

`run.sh` works from a clean checkout. It builds each embedded artifact before its consumer, checks that each artifact exists after its step (failing with the step's name otherwise), and stops at the first failure:
  1. `cargo xtask jsrt` (05b): the JS runtime component, which the worker embeds.
  2. `cargo xtask fixtures` (05a): the fixture components, including `lupe_mail.wasm`.
  3. `cargo xtask sign` (06): builds and signs the production worker `target/worker/bkbus-worker` with the team identity by hash.
  4. `cargo xtask fixture-daemon` (10b): `bkbusd-fixture` and the fixture `bkbus` in `target/fixture/bin/`; the runner reads the JSON paths it prints and exports `BKBUS_BIN_DIR`, and exports `BKBUS_WORKER_EXE=target/worker/bkbus-worker`.
  5. `cargo xtask vectors` (01).
  6. `sdk/typescript`: `npm ci`, `npm run build`, `npm test`, then `npm pack --pack-destination "$ART"`.
  7. `conformance/e2e`: `npm ci`, `npm install --no-save "$ART"/bearingkind-bus-client-*.tgz`, then `node --test --experimental-strip-types "*.test.ts"`.
  8. Exit non-zero on any failure. `BKBUS_TEST_KEEP=1` keeps temp dirs for debugging.

`packed-entry.test.ts` checks the installed tarball, which the fixtures also import: `import("@bearingkind/bus-client")` exposes `BusClient`, `topicVersionsOf`, `parseStrict`, `canonicalize`, `BusError`, `HopLimitError`, `BusUnavailableError`, `JsonProfileError` and `MAX_DEPTH`, and no `PairingTestHooks`; the installed `package.json` has exactly one runtime dependency (`ws`); the package contains `dist/` and no `src/` or `test/`.

- [ ] **Step 1:** from a fresh clone (`git clone . "$ART/clean" && "$ART/clean/conformance/e2e/run.sh"`). Expected: all tests pass. Note the wall time in `handoff.md`.
- [ ] **Step 2: commit.** `11: e2e runner and packed SDK check`

## Section acceptance

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/acc-11.XXXXXX")
git clone . "$ART/clean" && "$ART/clean/conformance/e2e/run.sh"    # exit 0 from a clean checkout
```

It covers:
- the SDK suite (`npm test`): all 01 JSON vectors including `profile-bytes.json`, the 08a socket-path vector with its directory-policy cases and the directory check, the 08b pairing transcript (values and messages), pairing against the fixture daemon (tentative pin, explicit decline clearing it, lost confirmation, no callback, wrong pin), serve and ack semantics (including a 136-character default key), KV, and the token cases (valid, forged, unverifiable, stale, and the per-use records);
- the `dev-wire.json` shape check and the fixture driver's row choice;
- §17.1 with both `lupe-mail` variants: exact trace parents, hops and generations, token-use records, the applied update and its bus-side `acked` outcome, *Approve* while TaskTray is disabled, the revision conflict, and refused downstream;
- §17.4 through `bkbus` only, including the `fromAddress` check;
- the packed SDK entry point, with `ws` as its only runtime dependency.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-11.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/11-ts-sdk-e2e.md (read it, and
00-architecture.md "Pairing" and "Trace contexts and tokens") against docs/spec.md §5.1, §5.3, §10.4, §12.1,
§12.2, §13.1, §13.3, §13.8, §13.9, Appendix B, §17.1 and §17.4. Work read-only. Look for: pairing code and
pinning errors (tentative key written before pairConfirm, lost confirmation, explicit decline clearing the tentative
key, no callback), identifier checks before file names, the socket path tiers and the Verify directory check
against 00 "Processes" (a symlink judged by its target instead of refused unless it is a root-owned system alias), strict JSON gaps against the shared vectors, trace-token handling (warnings on publish,
wake and notify; tampered and expired tokens), ack semantics, and end-to-end assertions that would pass with the
wrong behaviour (trace parents, applied update, failed actions). Report numbered findings with severity,
file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/11-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md`: the slice is complete when this section is accepted. Record the E2E wall time and the TaskTray CLI substitution, which M2 replaces with a real join. Next plans are those under "Later plans" in the index.

Contracts this section relies on (all in 00; if one is missing from the owning unit's code when 11 starts, add it there in this section and note it here):
- 07c: `TraceNodeInfo` and `InboxEntry` as 00 "Owner wire types" defines them; 07b: token-use records (kind `token`, `result` `{ nodeId }`, `{ repeatOf }` or `{ refused: <code> }`) for every presentation, including idempotent repeats and refusals (00 "Trace codec"); 09: the wake node's `outcome`, set on the one node with the wake's ID (04's `trace_set_outcome`), the kebab-case `WakeFinal` (`acked`, `acked-error`, `ack-timeout`, `hold-expired`, `contract-changed`, `revoked`, `connection-lost`, `lost-in-restart`, `not-running`).
- 07a Task 5: `conformance/fixtures/owner/dev-wire.json`; `DevRow.state` and `approvable`.
- 08a: `conformance/vectors/paths/socket-paths.json` in 08a's format (`cases`: `name`, `socket`, `home`, `uid`, `path`, `tier`, `ownDirs`; `dirCases`: `name`, `socket`, `setup`, `check`, `expect`).

Spec gaps (tracked in `spec-gaps.md`):
1. #33: without a join path in the slice, the §17.1 CLI step uses a stand-in child process.
2. #34: topic binding is an explicit `bindTopics` map filled from build-time constants (`topicVersionsOf(manifest)` for the app's own topics); generated types come in a later SDK plan.
3. SDK key and state file names use `@` between participant ID and component; an unpaired key without a pairing callback rejects with `not-paired`; a paired key with no pinned or tentative bus key rejects with `identity-mismatch`.
4. #48: the SDK's default socket path includes tier 3 (`/tmp/bkbus-<uid>/api/api.sock`), and a failed directory check is the client-side code `unsafe-socket-path`.
