# 00. Architecture and conventions

Every other section of this plan relies on this file. A section may add private items, but it must not change a name or signature defined here without updating this file in the same commit. The **cross-section contracts** below (approval binding, authorization, worker authority, trace tokens, wake keys, action delivery, pairing, the actor's work boundary) are normative for every section that touches them: a section implements its part and must not re-implement another section's part.

## Decisions

| Decision | Choice | Why |
|---|---|---|
| Implementation language | Rust for the core, the worker and the CLI. The macOS app shell (later plan) is SwiftUI and links the core through a C ABI. | Wasmtime is a Rust library. One core for macOS and Linux (M3). |
| Toolchain | Rust 1.97, pinned in `/rust-toolchain.toml` with targets `wasm32-wasip1` (`bkbus-jsrt`, componentized with the preview1 reactor adapter, spike F5) and `wasm32-wasip2` (fixture components); wasi-sdk 34 for `bkbus-jsrt`, at the path in `WASI_SDK` (the `xtask` fetches it into `.tools/` if unset) | Wasmtime 51 needs 1.97 (spike F10) |
| Crate layering | Shared data crosses crate boundaries only through lower crates: `bkbus-json` → `bkbus-types` (plain host-boundary data, no logic) → everything else. `bkbus-worker-proto` depends on `bkbus-types`, never on `bkbus-runtime`. See "Crate dependency graph". | Sections 05, 06 and 03 can then be built in any order after 01 and 05a Task 1. |
| Async runtime | tokio 1 (multi-thread) | |
| Router concurrency | One **router actor** task owns all mutable node state and handles commands from an `mpsc` channel in order. Storage writes happen inside the command's handling, in one SQLite transaction. Expensive work (bundle expansion, schema compilation, code compilation) is prepared outside the actor and committed in a later actor turn that re-checks (contract "Actor work boundary"). | The spec's atomicity rules (§9.5, §9.6, §11.5 "never sees a half-applied change") then hold by construction. |
| Storage | SQLite through `rusqlite` (bundled), WAL. One writer connection owned by the router actor, plus a read-only connection for reads outside the actor; the owner catalogue reads 07a's in-memory `NodeSnapshot`. Payload-like columns pass through a `Sealer` trait; the slice ships `PlainSealer`, and the later macOS storage plan adds encryption and integrity. **Every table is created by 04's migration `0001`**; no other section adds a table (it asks 04's owner to amend the migration before 04 is merged, or adds migration `0002` in its own section with a row in "Table ownership"). | |
| Wasm engine | Wasmtime 51 with `pulley64`, epoch interruption, and component pre-initialization with `wasmtime-wizer` 51 | spike |
| JavaScript engine | QuickJS-NG through rquickjs 0.15, built as the component `bkbus-jsrt`. Amendment 0001: design A (no engine state in the image; runtime and context created per instance from prelude bytecode) by default. Design B (placeholder snapshot plus a vendored re-key patch, 05b Task 6, a separately gated task) only if the **signed-worker measurement in 06 Task 9** fails the gate (warm p95 > 8 ms or cold p95 > 60 ms). Spike timings never decide it. | spike F1–F4, amendment 0001 |
| Compiled-code cache | **In memory only** in the slice (per pool, keyed by `CacheKey`). Nothing compiled is written to disk, so nothing unauthenticated is ever deserialized. Persistence and its integrity key come with the macOS storage plan. | §9.2 "authenticated"; Sol round 1 #7 |
| TLS | rustls 0.23 with the `aws-lc-rs` provider, TLS 1.3 only, ECDSA P-256 self-signed certificates made with `rcgen`, custom verifiers that pin the peer's SubjectPublicKeyInfo, and the exporter from `export_keying_material` | §13.3 |
| WebSocket and JSON-RPC | `tokio-tungstenite` 0.30. JSON-RPC 2.0 is hand-rolled in `bkbus-api`: text frames, no batches. | §13.1 |
| Strict JSON | Own scanner in `bkbus-json` producing `serde_json::Value`; own RFC 8785 serializer. Parser nesting limit `MAX_DEPTH = 128`, the same in Rust and in the TypeScript SDK. | Appendix B JSON profile |
| Schema validation | Own validator for the §6.4 subset, with step metering; regexes with the `regex` crate (linear time); `multipleOf` with exact decimal semantics on the number's shortest decimal form (02) | §6.4 |
| Worker channel | `socketpair`, frames of a 4-byte little-endian length followed by a `postcard`-encoded message. A frame is at most `MAX_FRAME = MAX_GRANTEE_CODE_BYTES + FRAME_OVERHEAD` (32 MiB + 1 MiB), so any module the spec allows (a component up to 16 MiB, a JavaScript module up to the grantee's 32 MiB total) fits in both directions. The non-code fields of a frame are fixed-size or short: the JS `entry` is an index into the bytecode map (whose keys are inside `code` and counted by the 32 MiB check), so `FRAME_OVERHEAD` (1 MiB) covers them with the postcard tags and lengths and no new input limit is needed (round 5); 06 tests the full serialized `LoadModule` and `Compiled` frames at 32 MiB of code. The grantee check (`check_grantee_code_size`, 05a) returns a typed `LoadError::CodeTooLarge`, which 07a maps to `InvalidBundle` at registration and 07b keeps as a load failure. JSON values cross the channel as JSON text (postcard cannot carry `serde_json::Value`). | §9.2 |
| Zip | `zip` 9, reading only: entries checked from the central directory before extracting | §9.5 |
| Trace tokens | XChaCha20-Poly1305 (`chacha20poly1305`). The key lives in the store for now; the macOS storage plan moves it to the keychain. Key rotation is M2. | §12.2 |
| IDs | ULIDs (`ulid` 3) for event, wake, notification, invocation, delivery-attempt and action-execution IDs; node ID as §14.2 | |
| Feature policy | `dev-approval`, `testing` and the test-only features (`bkbus-runtime`: `test-entropy`, `entry-marker`, `test-jsrt-selftest`; `bkbus-worker`: `test-hooks`) are never enabled by a production binary. `bkbus_core::DEV_APPROVAL` is defined in 07a, where the feature first appears. Never run `--all-features` on the workspace; run feature-enabled tests per crate (`cargo test -p bkbus-core --features testing,dev-approval`). | finding #5 |

### Slice simplifications (each replaced by a later plan, never shipped in a release)

- **Owner approval.** The slice has no Owner UI. Approvals and test-only reads go through owner-socket methods named `dev.*`, compiled only with the cargo feature `dev-approval`, which **only the fixture daemon `bkbusd-fixture` enables** (10b). `bkbusd-fixture` lives in its own Cargo workspace (`crates/bkbusd-fixture/`, excluded from the main workspace like `bkbus-jsrt`), so a `cargo build --workspace` never unifies the feature into production crates. Production `bkbusd` refuses to compile if any linked crate has the feature on: `bkbus_core::DEV_APPROVAL` and `bkbus_owner::DEV_APPROVAL` are `cfg!(feature = "dev-approval")` constants, and `bkbusd/src/main.rs` has `const _: () = assert!(!bkbus_core::DEV_APPROVAL && !bkbus_owner::DEV_APPROVAL, "dev-approval in a production daemon");`. The release check (10b) runs the production `bkbusd` and a **raw same-UID owner-socket client** (not `bkbus`, which might refuse locally): every `dev.*` method returns JSON-RPC "method not found", and a pending approval stays pending. `dev.inbox` and `dev.trace` expose payload-like data and exist only in the fixture build. Each approval writes the same records the Owner UI will write, bound to the hashes the client was shown (contract "Approval binding"). The macOS app plan replaces these with the consent screens of §11.3. The `dev.*` names are fixture contract, never added to Appendix E (gap #28 covers only the other owner methods).
- **Participants pair over the Unix socket only** (§5.1: no enrollment window there) and are all **unverified**. Only `primary` components pair; a non-primary pairing needs a join token (M2) and is declined like a conflict. The code comparison is confirmed on the owner side by `dev.confirmPairing` (fixture build) or `Node::confirm_pairing` (tests). Loopback TCP, enrollment windows, bus proof, installation binding and verified attributes come in a later plan.
- **Launch targets are accepted inertly.** A manifest or `pair` may carry `launch` (Appendix C.1 does): it is validated, stored as an **unapproved** launch target, and shown in `dev.requests`, but nothing can approve it in the slice. Wakes behave as if the participant had no launch target: delivered to a serving connection, held for 60 s while the primary is connected but not serving, otherwise `not-running` (§10.2 step 2, last bullet). This deviates from §10.1, which refuses wakes while a declared target is unapproved; the slice cannot approve targets and §17.1 needs `task.update` to reach TaskTray. An API-posted notification action for a primary component with no connection fails `not-running` at once for the same reason (§10.4 would launch it; spec-gaps #45). Launching and the §10.1 refusal come with the launch plan.
- **Notifications** go to the inbox table only, with no OS notification. An action can be activated with `dev.activateAction`, which runs the real §10.4 path (action record consumed, new generation, handler invoked or action delivered to the posting component).
- **Storage** is unencrypted (`PlainSealer`), the trace-token key is stored in the database, and the compiled-code cache is in memory only. The TypeScript SDK keeps the component key in a `0600` file, not the keychain (spec-gaps #65).
- **Limits:** the slice implements payload, message, queue, slot (32 per node, per grantee as §9.2 derives from its listeners, at most 4), rate (publish, invocations, KV, wakes with `maxPerHour` and shares, collect/pipe n/a), hop and repetition limits. The CPU-time budget, the per-caller schema-validation step budget (#14), worker memory reservations (#21), worker container cleanup (#22) and audit-log caps come later.
- **Schema versions:** as in M1, any schema change suspends every grant on the topic (no per-field carry-over, §20).
- Collect and pipe are M4/M5. In the slice the router refuses `collect` and `pipe` with `policy-forbids`, and the runtime still exports their handlers and refuses `act` from them (compute-only). Retries, rollback, key replacement, `bus/` topics, token-based joins and trace-key rotation are M2. Linux packaging is M3; placement machinery is M4/M5.
- **The WebSocket message size is fixed at 8 MiB** (`bkbus_proto::WS_MESSAGE_BYTES`; §13.7 lists it as owner-configurable): the owner socket's server and client, 08's API socket, 07a's export bound and `guide`'s `ownerMessageBytes` all use the constant. Replaced by the Owner UI plan, which adds the setting with a negotiated cap.
- **Linear memory per invocation is fixed at 16 MiB** (§13.7 lists it as owner-configurable): 06's worker passes 16 MiB to the runtime and `bkbus guide` reports it as fixed. Replaced by the Owner UI plan, which adds the setting and plumbs it through `WorkerSpec`.

## Sections, units and their acceptance commands

The index (`../m1-core-slice.md`) lists the units and their dependencies. Each unit is one session and ends green: its **acceptance command** (named at the bottom of its file) runs only code that exists at that unit's end. A test that needs a later unit's behaviour uses a typed stub or a seeded session that the test names, with the unit that replaces it (`// stub: replaced by 09 Task 4`), and that later unit runs the real check.

## Workspace layout

```
Cargo.toml                    workspace; members = crates/* except bkbus-jsrt and bkbusd-fixture, plus xtask
.cargo/config.toml            [alias] xtask = "run --package xtask --"
rust-toolchain.toml           1.97, targets = ["wasm32-wasip1", "wasm32-wasip2"]
wit/bearingkind-bus/bus.wit   Appendix D.1, verbatim
wit/internal/js-load.wit      05b: package bearingkind:bus-internal@0.1.0 (Appendix D.3 load interface, plus inspect, a js-error variant and a build-only prelude-build world)
crates/
  bkbus-json/        01   strict I-JSON, RFC 8785, hashes, encodings, ULID, Hash type
  bkbus-types/       05a  plain host-boundary data shared by runtime, worker protocol, proto and core (no logic beyond serde)
  bkbus-schema/      02   resource map, registration checks, metered validator, schema hashes, view schemas
  bkbus-proto/       03   serde types of Appendices A, B, C, E; ErrorCode; BusError (re-exports the bkbus-types it shares)
  bkbus-manifest/    03   manifest and automation-manifest validation, bundles, content and contract hashes, display strings
  bkbus-store/       04   SQLite store and repositories; owns every table
  bkbus-runtime/     05a, 05b  Wasmtime host: compile, load, invoke; permitted imports; limits; deadlines; JS compile path (05b)
  bkbus-jsrt/        05b  wasm32-wasip1 guest, componentized: the JavaScript runtime component (own workspace)
  bkbus-worker-proto/06   channel frames (ToWorker, FromWorker)
  bkbus-worker/      06   worker binary (run and compile modes)
  bkbus-core/        06, 07a–c, 08b, 09, 10a  (module ownership below)
  bkbus-api/         08a, 08b  Unix-socket listener, peer admission, TLS, WebSocket, JSON-RPC (08a); pairing states and session routing (08b)
  bkbus-owner/       10b  owner socket server (uses bkbus-api's peer admission)
  bkbusd/            08b, 10b  production daemon binary (08b creates it; 10b adds the owner socket and a `lib.rs` with `bkbusd::run`, the guard staying in `main.rs`)
  bkbusd-fixture/    10b  fixture daemon with dev-approval (own workspace)
  bkbus-cli/         10b  `bkbus` binary
xtask/               `cargo xtask vectors` (01), `fixtures` (05a: build the fixture components), `jsrt` (05b), `sign [--release] [--test-hooks] [--path <bin>]` (06: signed workers in `target/worker[-test]/` (debug) and `target/worker-release[-test]/` (release), each with a `sign.json`), `fixture-daemon` and `release-check` (10b). Build order for anything that runs a worker: `jsrt`, then `fixtures`, then `sign`.
sdk/typescript/      11   client SDK (npm package `@bearingkind/bus-client`; tests with Node 22 `node --test`, `ws` the only dependency)
conformance/
  vectors/json/      01   profile.json, profile-bytes.json, jcs.json (shared with the TS SDK)
  vectors/schema/    02   bundle-uri/ (resource map and hash fixture, §6.4, hashes after amendment 0004) and c1/ (C.1 schemas and task.created payloads; 03's C.1 fixture copies task.json byte for byte)
  vectors/pairing/   08b  transcript.json (format and `gen.py --check` in 08b Task 6): one full pairing transcript (keys, nonces, exporter, code), shared with the TS SDK
  fixtures/          03   shared fixtures (03 creates the inputs each later consumer needs, before its first test); 05a owns the Rust crates in them
    participants/    gmailtray, tasktray (Appendix C.1 verbatim, with launch), taskflow, gmailtray-starred, tasktray-create
    automations/     lupe-mail-js, lupe-mail-rust (+ lupe_mail.wasm, built), agent-tasks, review-ready,
                     starred-to-task, starred-to-task-probe, spin, noop-dispatch-rust, probe-rust (05a: collect and pipe handlers that try act)
    jsrt-imports.txt 05b  the pinned import list of the JS runtime component
  e2e/               11   end-to-end scripts
```

### Crate dependency graph

```
bkbus-json
  └─ bkbus-types
       ├─ bkbus-schema (json only) ─┐
       ├─ bkbus-proto ──────────────┼─ bkbus-manifest ─ bkbus-store
       ├─ bkbus-runtime             │
       └─ bkbus-worker-proto        │
            bkbus-worker = runtime + worker-proto
bkbus-core = json, types, schema, proto, manifest, store, worker-proto   (never bkbus-runtime: the pool talks to workers only through frames)
bkbus-api  = core            bkbus-owner = core + api (peer admission)
bkbusd, bkbusd-fixture = core + api + owner          bkbus-cli = proto + manifest (+ json)   (manifest: `BundleLimits` for the directory reader and `Bundle` for export verification)
```

### Module and table ownership

`bkbus-core` modules: `workers/` (06); `clock.rs`, `limits.rs`, `grantee.rs`, `identity.rs`, `backend.rs`, `node.rs`, `testing.rs`, `snapshot.rs`, `router/{mod,load,prepare,requests,register,automation,consent,wake_port}.rs` (07a); `router/{authz,trace,publish,queue,sched,invoke,kv}.rs` (07b); `router/{tokens,notify,actions,interrupt,dryrun}.rs` (07c); `session.rs` with `session::{open_in_actor, admit_in_actor, open_reserved}` and `Node::open_session` (07a; `admit_in_actor` has no limits until 08b); `Node::is_paired` (08a); the session limits inside `admit_in_actor` (shared by `open_session` and the pairing commit), `pairing/{mod,crypto,machine}.rs`, `Node::shutdown` (08b); `wake/` (09); `owner/` incl. `PeerInfo` (10a). A later unit adds a method to an earlier unit's file only through a hook that file declares (for example `Router::on_ack` dispatches to 09's `Wakes::on_ack`, then 07c's `Actions::on_ack`).

All tables are in 04's migration `0001`, including `wake_keys` and `wake_journal` (contract "Wake keys and the wake journal"), `window_events` (rolling windows: rows with a weight column, so byte budgets work), `entry_versions` (with history), `outcomes`, `outcome_counters` and `outcome_minutes`, `action_records`, `action_executions`, `action_wakes`, `pending_actions` and `audit_refusals`. 08b, 09 and 07c add no tables.

## Cross-section interfaces

Signatures are Rust. `Value` is `serde_json::Value` (without `preserve_order`; order is irrelevant because canonical forms sort).

### bkbus-json (01)

```rust
pub struct Hash(pub [u8; 32]);                 // Display/FromStr: lowercase hex; Serialize as hex string
pub fn parse(text: &str) -> Result<Value, JsonError>;          // I-JSON profile of Appendix B, strict
pub fn parse_bytes(bytes: &[u8]) -> Result<Value, JsonError>;  // UTF-8 check, then parse
pub fn check_value(v: &Value) -> Result<(), JsonError>;        // profile check for values built in memory
pub fn canonical(v: &Value) -> String;                         // RFC 8785
pub fn sha256(bytes: &[u8]) -> Hash;
pub fn canonical_hash(v: &Value) -> Hash;                      // sha256(canonical(v))
pub mod b64 { pub fn std_encode(&[u8]) -> String; pub fn std_decode(&str) -> Result<Vec<u8>, JsonError>;
              pub fn url_encode(&[u8]) -> String; pub fn url_decode(&str) -> Result<Vec<u8>, JsonError>; } // url = unpadded
pub fn new_ulid() -> String;
pub fn serialized_len(v: &Value) -> usize;                     // bytes of canonical(v), for size limits
pub const MAX_DEPTH: usize = 128;                              // parser nesting limit, amendment 0005 (TS SDK: same value)
pub const MAX_KV_DEPTH: usize = 64;                            // a KV value's own nesting cap, amendment 0005 (deeper → invalid-payload)
pub fn depth(v: &Value) -> usize;                              // outermost container = 1, a scalar = 0
impl Hash { pub fn as_bytes(&self) -> &[u8; 32]; }
pub struct JsonError { pub kind: JsonErrorKind, pub path: String /* RFC 6901 pointer, "" at the root */ }
pub enum JsonErrorKind { Syntax { offset: usize, msg: &'static str }, DuplicateKey { key: String }, LoneSurrogate { offset: usize }, Noncharacter { offset: usize },
    InvalidUtf8, NumberRange { offset: usize }, TooDeep, Base64 }
```

**Vector format** (normative for 01 and 11): `{ "version": 1, "cases": [ { "name", "text" | "hex", "accept": bool, "canonical"?: string } ] }`. `text` holds the JSON text under test; where a case is about escapes, the escapes are in the text itself: the vector file stores `\\u0061`, so decoding the file leaves the six characters `\u0061` in `text`, and the scanner under test decodes them to `a`. `hex` (only in `profile-bytes.json`) is the lowercase hex of raw bytes. Case names are normative for both suites.

### bkbus-types (05a Task 1)

Plain data with serde derives (`rename_all = "camelCase"`, and `postcard`-compatible: no `Value`, JSON as text). `bkbus-proto` re-exports `DeliveredEnvelope`, `NotificationAction`, `TraceInfo`, `EventSource`, `EnvelopeSource` and `BusErrorWire`; where a JSON-text field must be a JSON value on the wire it adds a wire form (`WireNotificationAction`).

```rust
pub struct BusErrorWire { pub code: String, pub message: Option<String> }
pub enum LogLevel { Debug, Info, Warn, Error }
pub enum ModuleKind { Component, JavaScript }
pub struct HandlerSet { pub dispatch: bool, pub collect: bool, pub pipe: bool, pub action: bool }
pub enum HandlerMode { Dispatch, Action, Collect, Pipe }
impl HandlerMode { pub fn may_act(self) -> bool; }            // Dispatch | Action; Collect and Pipe are compute-only (§9.3)
pub struct TraceInfo { pub trace_id: String, pub hops: u32 }
pub enum TopicMode { Dispatch, Collect, Pipe }   // "dispatch" | "collect" | "pipe" (§6.2, A); bkbus-proto::manifest re-exports it
pub struct EventSource { pub participant: String, pub verified: bool }          // B.3 wake source (no node)
pub struct EnvelopeSource { pub node: String, pub participant: String, pub verified: bool }   // an event's source (§7.1, A, D.1 event-source)
pub type RequestedVersion = i64;  // a version a caller names in publish/collect/pipe/wake: any JSON-profile integer, so a version no topic or entry can have decodes and fails at step 8 with schema-version-conflict after the grant check (§8.2), never -32602
pub type ContractVersion = u32;   // a topic schema version or wake-entry contract version, 1..=u32::MAX: Appendix D.1's WIT types `schema-version` u32, so manifests refuse larger (spec-gaps #72); every crate, store row, router hook and wire type uses this name
pub struct DeliveredEnvelope { pub id: String, pub topic: String, pub schema_version: ContractVersion, pub mode: TopicMode, pub source: EnvelopeSource,
    pub time: String, pub expires_at: String, pub trace: TraceInfo, pub payload: String /* JSON text, projected */ }
pub struct NotificationAction { pub notification_id: String, pub action_id: String, pub data: Option<String /* JSON text */>, pub trace: TraceInfo }
pub enum Handler { Dispatch(DeliveredEnvelope), Action(NotificationAction), Collect(DeliveredEnvelope), Pipe(DeliveredEnvelope) }
impl Handler { pub fn mode(&self) -> HandlerMode; }
pub enum HandlerResult { None, Answer(Option<String>), Step(StepOutput) }
pub enum StepOutput { Patch { set: String, remove: Vec<String> }, Unchanged, Abort(Option<String>) }
pub enum InvocationOutcome { Ok(HandlerResult), Error(String), Trap(String), Timeout }
pub enum LoadError { InvalidComponent(String), ForbiddenImport(String), NoHandler, TooManyFunctions(u32), FunctionTooLarge { index: u32, bytes: u32 },
    CodeTooLarge(u64), JsSyntax(String), JsImport(String), JsEvaluation(String) /* top-level throw */, FuelExhausted, Engine(String) }   // typed end to end; Display is the §9.2 reason text
pub struct CompiledModule { pub kind: ModuleKind, pub code: Vec<u8> /* cwasm, or postcard map path->bytecode */, pub entry: Option<u32> /* JS entry: index into the bytecode map's sorted keys, so a frame carries no unbounded path outside `code` */,
    pub handlers: HandlerSet, pub engine_build: String }
pub const MAX_CODE_BYTES: u64 = 16 << 20;                      // a component's compiled code (§9.2); compile_component refuses more with CodeTooLarge
pub const MAX_GRANTEE_CODE_BYTES: u64 = 32 << 20;              // a grantee's compiled code in total (§9.2); compile_js refuses a module above it (CodeTooLarge),
                                                               // and 07a/07b refuse a WorkerSpec whose modules sum above it; no JS-only cap beyond the spec
pub fn check_grantee_code_size(total: u64) -> Result<(), LoadError>;   // CodeTooLarge(total) above MAX_GRANTEE_CODE_BYTES; the one grantee check (05b compile_js, 07a check_grantee_code, 07b WorkerSpec sum)
pub const FRAME_OVERHEAD: u64 = 1 << 20;                       // worker-channel framing allowance (06)
pub enum ActCall { KvSet { key: String, value: String }, KvDelete { key: String }, KvCompareAndSet { key: String, expected: Option<String>, next: String },
    Wake { participant: String, entry: String, payload: String, idempotency_key: Option<String> },
    Publish { topic: String, schema_version: ContractVersion, payload: String, expires_in_ms: Option<u64> },
    Notify { notification: String /* JSON text of Notification */ } }
pub enum ActReply { Unit, Bool(bool), Id(String) }
pub enum HostCall { KvGet { key: String }, KvList { prefix: Option<String>, cursor: Option<String>, limit: Option<u32> }, Act(ActCall) }   // logs are FromWorker::Log
pub enum HostReply { KvGet(Option<String>), KvList { keys: Vec<String>, cursor: Option<String> }, Act(ActReply) }
```

### bkbus-schema (02)

Amendment 0004 (written and Sol-reviewed at the start of 02, before any vector is frozen) settles: the §6.5 hash array order, unknown keywords, view-schema identity and the wake-entry root rule. The signatures below hold whatever it decides; 02 records any change here.

```rust
pub struct ResourceMap { /* bundle: URI -> schema Value */ }
impl ResourceMap {
    pub fn new() -> Self;
    pub fn insert(&mut self, uri: &str, schema: Value) -> Result<(), SchemaError>; // uri = "bundle:/" + the raw (not percent-encoded) path, or "bundle:/.manifest/topic/<n>/schema"
}
pub enum RootKind { Payload, Result, WakeEntry }               // Payload: the topic-root rule of §6.4; Result and WakeEntry: exempt (amendment 0004)
pub struct CompiledSchema;                                     // Clone + Send + Sync, cheap to share (Arc inside)
pub fn compile(map: &ResourceMap, root_uri: &str, kind: RootKind) -> Result<CompiledSchema, SchemaError>;
impl CompiledSchema {
    pub fn validate(&self, instance: &Value, meter: &mut StepMeter) -> Result<(), ValidationError>;
    pub fn hash(&self) -> Hash;                                // whole-schema hash, §6.5
    pub fn field_names(&self) -> Vec<String>;                  // top-level properties (Payload/WakeEntry roots)
    pub fn required(&self) -> Vec<String>;
    pub fn field_hashes(&self) -> BTreeMap<String, Hash>;      // §6.5 per-field hashes
    pub fn view(&self, fields: &[String]) -> Result<CompiledSchema, SchemaError>; // derived view schema, §6.4; keyed "view:" + the resolved root key (amendment 0004)
    pub fn root_type(&self) -> Option<&str>;                   // after resolving a root $ref (collect strategy compatibility)
    pub fn resolved_root(&self) -> &Value;                     // the resolved root's value (03: a root combinator makes merge/concat incompatible, §8.3)
    pub fn export(&self) -> (String, BTreeMap<String, Value>); // Appendix E { root, resources }: root = the resolved root key; for a view, the "view:" key, the view value and the original resources it references
}
pub struct StepMeter { pub remaining: u64 }                    // StepMeter::new(steps: u64); 100_000 per instance (§6.4)
// SchemaError { BadUri, RemoteRef, UnresolvedRef { reference, path /* raw bundle path */ }, BadRefTarget, Unsupported, UnknownKeyword, BadKeywordShape, TooLarge, TooDeep, EnumTooLarge, BadRegex, RefCycle, BadRoot, UnknownField }: 02.
// ValidationError { Invalid, StepLimit, TooDeep }: §11.5 step 9 only; its input has already passed the JSON-profile check (parse or check_value).
```

### bkbus-proto (03)

serde types, `#[serde(rename_all = "camelCase", deny_unknown_fields)]` where the spec rejects unknown fields: `Envelope` (with `EnvelopeTrace`, the full §7.1 trace, and `signature: Option<EventSignature>`, both `causedBy` and `signature` required and nullable), `DeliveredEnvelope` (re-exported from `bkbus-types`; trace `{traceId, hops}`), `TraceContext` (below), `Notification`, `NotificationAction`, `Manifest`, `AutomationManifest`, `TopicDeclaration`, `TopicPolicy` (with symbolic defaults), `ListenerDeclaration`, `Subscription`, `WakeEntry`, `Launch`, `Request`, `Pending`, `ListenerStatus`, `Grant`, every B.2 params and result struct (named `<Method>Params` / `<Method>Result`, for example `PublishParams`, `WakeParams` = the **request** a waker sends), the B.3 notification params (`WakeDeliveryParams` = the delivered `wake(...)` notification with `wakeDeliveryId`; `ActionDeliveryParams` = the delivered `action(...)` notification with its attempt ID; `PairedParams`, `GrantsChangedParams`), and the Appendix E types (`Catalogue`, `DryRunInput`, `DryRunResult`, `AutomationStatus`, `CheckResult`, `ProposeResult`).

**Decoding from outside goes through `bkbus_proto::decode::<T: Inbound>(&Value) -> Result<T, DecodeError { path, message }>`** (Sol 03 round 3 #6). Serde reads a struct, or an internally tagged enum, from an array of its fields in order, so `serde_json::from_value` would accept `[["task.update",[1]]]` as wake entries. `Inbound::OBJECTS` lists the JSON pointers (`*` for any element; a leading `?` also allows `null`) where the spec has an object; `decode` checks them, then deserializes with the failing path. 03 implements `Inbound` for the manifests, every B.2 params type, `Notification` (07b decodes hosted `notify` with it), `Envelope` (bridges, M2) and the dry-run types; types added later (07a's `Dev*` params, 10a's owner params) implement it too and are decoded the same way. Payloads, schemas, examples and `data` are not searched.

```rust
pub enum ErrorCode { UnsupportedVersion, NotPaired, IdentityMismatch, NotPermitted, NotGranted, PolicyForbids,
    InvalidPayload, InvalidManifest, InvalidBundle, ImmutableVersion, SchemaVersionConflict, TooLarge, RateLimited,
    Overloaded, HopLimit, KvQuotaExceeded, UnknownTopic, UnknownEntry, NotRunning, ParticipantDisabled, BusPaused }
impl ErrorCode { pub fn as_str(&self) -> &'static str; pub fn rpc_code(&self) -> i32; } // B.4 strings and integers
pub struct BusError { pub code: ErrorCode, pub message: Option<String>, pub data: Option<Value> } // data carries retryAfterMs etc.
pub const WS_MESSAGE_BYTES: usize = 8 * 1024 * 1024;   // §13.7 WebSocket message, fixed in the slice (slice simplifications)
impl BusError { pub fn new(code: ErrorCode, msg: impl Into<String>) -> Self; pub fn masked() -> Self; /* not-granted, fixed message, no data */ }
impl From<BusError> for (i32, String, Value);                  // JSON-RPC error triple; data gets "code": <string>
pub struct ChainKey(pub [u8; 8]);                              // keyed hash of (grantee, listener ID), §12.2
pub struct TraceContext { pub trace_id: String, pub generation: String, pub caused_by: Option<String>, pub hops: u32, pub chain: Vec<ChainKey> }
pub struct ChainEntry { pub grantee: String, pub listener_id: String }   // names, for the trace log and for computing a ChainKey
pub enum TraceWarning { InvalidTraceToken }                    // the only wire value, "invalid-trace-token" (§12.2)
```
Owner-socket types live in `bkbus_proto::owner`: 07a Task 5 creates the module with the `dev-approval`-gated `Dev*` types and `Resume`, 07c adds `InboxEntry` and `TraceNodeInfo`, 07a Task 7 adds `AutomationExport` and the owner socket's JSON-RPC encoders, `owner::encode_result(id: &RpcId, result: &impl Serialize) -> String` for every successful reply and `owner::encode_error(id: Option<&RpcId>, err: &RpcError) -> String` for every error, where `RpcError` is `Protocol { code: ProtocolCode /* ParseError -32700, InvalidRequest -32600, MethodNotFound -32601, InvalidParams -32602 */, message: String }` or `Bus(BusError)` (B.4's code and `data`); `id` is the request's when it was read and valid (method, params and bus errors keep it) and `None`, written `"id": null`, only for a parse error or an unreadable or refused id, as JSON-RPC 2.0 requires, with `RpcId` (number or string; `RpcId::decode` refuses a token over `MAX_ID_TOKEN_BYTES = 64` serialized); 07a's export bound uses `encode_result`, 10b's server both, and 10a adds `FilesParam`, `CatalogueParams`, `CatalogueSummary`, `CheckParams`, `TestParams`, `ProposeParams`, `IdParams`, `Guide` (see "Owner wire types" below).

### bkbus-manifest (03)

```rust
pub struct Bundle { /* path -> bytes */ }
impl Bundle {
    pub fn from_zip(bytes: &[u8], limits: &BundleLimits) -> Result<Bundle, BusError>;     // §9.5 limits and path rules
    pub fn from_files(files: BTreeMap<String, Vec<u8>>, limits: &BundleLimits) -> Result<Bundle, BusError>;
    pub fn hash(&self) -> Hash;                                // §9.5 bundle hash
    pub fn get(&self, path: &str) -> Option<&[u8]>;
    pub fn files(&self) -> &BTreeMap<String, Vec<u8>>;
}
pub struct ValidatedTopic { pub decl: TopicDeclaration, pub full_name: String, pub schema: CompiledSchema,
    pub result_schema: Option<CompiledSchema>, pub views: BTreeMap<String, Vec<String>> /* includes "full" */,
    pub policy: EffectivePolicy, pub contract_hash: Hash /* gap #9: the whole immutable contract of the version */ }
pub struct ValidatedEntry { pub decl: WakeEntry, pub schema: CompiledSchema, pub contract: EntryContract, pub contract_hash: Hash }
pub struct ValidatedManifest { pub manifest: Manifest, pub bundle: Bundle, pub content_hash: Hash,
    pub topics: Vec<ValidatedTopic>, pub entries: Vec<ValidatedEntry>, pub launch: Option<Launch> /* stored inertly */ }
pub struct ValidatedAutomation { pub manifest: AutomationManifest, pub bundle: Bundle /* includes automation.json */,
    pub content_hash: Hash, pub topics: Vec<ValidatedTopic> }
pub struct ManifestLimits { pub max_manifest_bytes: usize, pub max_topics: usize, pub max_wake_entries: usize }  // §13.7, owner-configurable; Default = the spec's table (256 KiB, 64, 32)
pub fn validate_manifest(manifest_json: &Value, bundle: Bundle, limits: &ManifestLimits) -> Result<ValidatedManifest, BusError>;   // the node's Limits::manifest()
pub fn validate_launch(participant_id: &str, launch: &Launch) -> Result<(), BusError>;   // §10.1 target rules; registration and 08b's pair
pub fn validate_automation(bundle: Bundle, limits: &ManifestLimits) -> Result<ValidatedAutomation, BusError>;           // the same limits for automation.json (size, topics)
pub fn sanitize_display(s: &str, max_chars: usize) -> String;  // §5.3: strip control and bidi formatting chars, cut
pub fn check_identifier(kind: IdKind, s: &str) -> Result<(), BusError>;  // §5.3 grammar; callers check before forming any path or filename
pub enum IdKind { ParticipantId, LocalName, TopicName, WakeTarget }
pub fn split_topic(name: &str) -> Option<TopicOwner<'_>>;      // TopicOwner { Participant { id, local }, Automation { id, local }, Bus { local } }
pub fn check_display(field: &'static str, s: &str, max_chars: usize) -> Result<(), BusError>;  // over-long → invalid-manifest
pub struct NameKeys { /* spec-gaps #73: per mapped-starter unit, the pieces over its case-form combinations; over-long units fail closed */ }   // collides: some per-unit choice of case forms gives both names the same string; 03 round 2
pub fn name_keys(s: &str) -> NameKeys;                        // §5.3 uniqueness: prepared from sanitize_display(s); pairwise test NameKeys::collides (04's name_key_owners applies it to every shown name)
pub fn is_reserved_name(s: &str) -> bool;                     // §5.3 reserved names (RESERVED_NAMES), shared by 07a and 08b
pub struct BundleLimits { pub max_compressed: u64, pub max_expanded: u64, pub max_entries: usize }  // Default: 2 MiB, 4 MiB, 256
pub fn empty_bundle_hash() -> Hash;
pub fn content_hash(manifest: &Value, bundle_hash: &Hash) -> Hash;
pub enum Sym<T> { Declared(T), BusMax, AllCompatible }        // symbolic policy defaults; EffectivePolicy::declared_form() -> Value
pub use bkbus_proto::{EntryContract, ContractChange};          // defined in bkbus-proto, because Grant.entryContract holds it (03)
// pub struct EntryContract { pub version: ContractVersion, pub schema_hash: Hash, pub doc_hash: Hash, pub max_per_hour: u32,
//     pub activates: bool, pub wakeable_by: WakeableBy }
// impl EntryContract { pub fn change_from(&self, old: &EntryContract) -> ContractChange;  // Same | Narrowing (lower maxPerHour, activates off) | Changed (§10.1)
//                      pub fn contract_hash(&self) -> Hash; }
```
`TopicPolicy` as written in a manifest is `PartialTopicPolicy` (every field optional, dotted keys renamed). `TopicPolicy` is the catalogue form with defaults filled in (Appendix E); `Grant.policySnapshot` is the JSON value of `EffectivePolicy::declared_form()` restricted to the relevant fields, since symbolic defaults (`"bus-max"`) do not fit the typed policy.

### bkbus-store (04)

```rust
pub trait Sealer: Send + Sync { fn seal(&self, table: &str, plain: &[u8]) -> Vec<u8>; fn open(&self, table: &str, sealed: &[u8]) -> Result<Vec<u8>, StoreError>; }
pub struct PlainSealer;                                         // identity; the slice's only sealer
impl Store {
    pub fn open(path: &Path, sealer: Box<dyn Sealer>) -> Result<Store, StoreError>;  // dir 0700, WAL, migrations
    pub fn open_in_memory(sealer: Box<dyn Sealer>) -> Result<Store, StoreError>;      // tests
    pub fn write<T>(&self, f: impl FnOnce(&mut WriteTx) -> Result<T, StoreError>) -> Result<T, StoreError>;  // one transaction
    pub fn read<T>(&self, f: impl FnOnce(&ReadTx) -> Result<T, StoreError>) -> Result<T, StoreError>;
    pub fn reader(&self) -> Result<StoreReader, StoreError>;   // separate read-only connection
}
// WriteTx: Deref<Target = ReadTx>. Repository methods are defined in 04. Among them, used across sections:
//   topic and entry versions store the full contract hash (and schema hash, doc hash) per version, with history;
//   grants store the contract hash they were approved against (topic contract or entry contract);
//   wake keys and journal (WakeScope, KeyName, JournalState in bkbus-store; contract "Wake keys and the wake journal"):
//              put_wake_key(scope, key, wake_id, payload_hash, now_ms), wake_key(scope, key, now_ms) -> live row or None,
//              release_wake_key(scope, key, wake_id) -> bool (false, nothing changed, unless the row still names wake_id), prune_wake_keys(before_ms);
//              journal_accept(wake_id, scope_key: Option<(&WakeScope, &KeyName)>, state, now_ms), journal_set(wake_id, state) -> bool,
//              journal_final(wake_id, kind: WakeFinalKind, ever_delivered) -> bool, journal_row(wake_id) -> Option<JournalRow>,
//              (finals are typed `WakeFinalKind`, a store type)
//              reconcile_wakes_at_start() -> Vec<JournalRow /* before the change */> (finals every outstanding row and releases the keys of never-delivered ones, in one call), prune_journal(before_ms);
//   rolling windows: window_add(bucket, weight, now_ms), window_sum(bucket, since_ms), window_oldest(bucket, since_ms),
//              window_free_at(bucket, since_ms, need) (when `need` units have left the window), window_prune(before_ms);
//   actions: put_pending_action, mark_action_delivered(id, attempt, conn, at_ms), ack_pending_action(id, attempt, conn, at_ms), withdraw_action_delivery(id, attempt, at_ms),
//              action executions (states Pending, Running, Succeeded, Failed, Unknown; run_action_execution, record_action_handler_end(execution_id, outcome: Option<OutcomeKind>, code, at_ms),
//              end_action_execution) and action_wakes (inserted with `delivered`),
//              discard_action_records_of_version, discard_actions_of_component_key, expire_notifications, reconcile_actions_at_start();
//              one `Poster { Hosted { listener_id, code_hash }, Component { component_key } }` and one `InboxState` (incl. Stale, FailedAction, OutcomeUnknown), used by 07c as is;
//   outcomes: add_outcome(.., delivery_id), outcome_counts(grantee, listener, kind, now_ms) -> { total, last24h, since_approval }, recent_outcomes;
//   outcome counters are kept apart from the bounded recent list;
//   breaker, inbox, action records and executions, pending actions, trace and audit logs (trace_set_token(node_id, presenter, state, stale_parent) for log_token_use; trace_set_outcome(node_id, outcome) for wake finals,
//   at normal finality and at reconciliation; a node is never appended twice); pending_actions carry hold_until_ms (primary hold, round 3 #9).
```
Section 07a is the only writer through `Store::write`; 07b, 07c and 09 write through `RouterCtx.tx` inside the actor.

### bkbus-runtime (05a, 05b)

```rust
pub struct Runtime;                                            // Clone; wraps a wasmtime::Engine (pulley64)
pub struct RuntimeConfig { pub max_memory_bytes: u64 /* 16 MiB total, initial + growth */, pub max_stack_bytes: usize, pub js_compile_fuel: u64, pub entropy: EntropySource }
pub enum EntropySource { Os, #[cfg(feature = "test-entropy")] Script(Arc<Mutex<VecDeque<u8>>>) /* traps when empty */ }
pub const JS_COMPILE_FUEL: u64;                                // pinned in 05b, mirrored in conformance/runtime-limits.json
pub fn engine_build() -> String;                               // "<wasmtime version>/<config digest>/<jsrt sha256 prefix>", part of cache keys
pub struct LoadedModule;                                       // InstancePre + indices, Send + Sync
pub struct InvokeOptions { pub deadline: Instant /* derived from the ticket's absolute authority deadline */, pub time_zone: String, pub utc_offset_minutes: i32 }
pub trait Host: Send {                                         // implemented by the worker; forwards to the bus
    fn remaining_ms(&mut self) -> u32;
    fn time_zone(&mut self) -> String;
    fn utc_offset_minutes(&mut self) -> i32;
    fn kv_get(&mut self, key: &str) -> Result<Option<String>, BusErrorWire>;
    fn kv_list(&mut self, prefix: Option<&str>, cursor: Option<&str>, limit: Option<u32>) -> Result<(Vec<String>, Option<String>), BusErrorWire>;
    fn log(&mut self, level: LogLevel, message: &str);
    fn act(&mut self, call: ActCall) -> Result<ActReply, BusErrorWire>;   // kv-set/delete/cas, wake, publish, notify
}
impl Runtime {
    pub fn new(cfg: RuntimeConfig) -> Result<Runtime>;
    pub fn compile_component(&self, wasm: &[u8]) -> Result<CompiledModule, LoadError>;       // 05a: §9.2 limits, D.2 import check
    pub fn compile_js(&self, files: &BTreeMap<String, Vec<u8>>, entry: &str) -> Result<CompiledModule, LoadError>;  // 05b: compile, then evaluate in a fresh instance under the same fuel budget
    pub fn load(&self, m: &CompiledModule) -> Result<LoadedModule, LoadError>;
    pub fn invoke(&self, m: &LoadedModule, h: Handler, o: &InvokeOptions, host: &mut dyn Host) -> InvocationOutcome;
}
```
`remaining_ms`, `time_zone` and `utc_offset_minutes` are answered from `InvokeOptions` inside the runtime; the worker's `Host` sees only KV, log and act calls. **The runtime refuses `act` itself when `h.mode().may_act()` is false** (`not-permitted`), whatever the host would say; the router refuses it again from the ticket's mode (contract "Worker authority").

### bkbus-worker-proto (06)

```rust
pub enum ToWorker { Hello { grantee: String, engine_build: String }, LoadModule { module_id: u32, compiled: CompiledModule },
    Invoke { invocation_id: String, module_id: u32, handler: Handler, deadline_uptime_ns: u64, time_zone: String, utc_offset_minutes: i32 },
    HostReply { invocation_id: String, seq: u32, reply: Result<HostReply, BusErrorWire> },
    Compile { kind: ModuleKind, files: Vec<(String, Vec<u8>)>, entry: String }, Shutdown }
pub enum FromWorker { Ready { pid: u32, engine_build: String }, Loaded { module_id: u32, result: Result<(), LoadError> },
    HostCall { invocation_id: String, seq: u32, call: HostCall }, Log { invocation_id: String, level: LogLevel, message: String },
    Done { invocation_id: String, outcome: InvocationOutcome }, Compiled { result: Result<CompiledModule, LoadError> } }
pub const MAX_FRAME: u64 = MAX_GRANTEE_CODE_BYTES + FRAME_OVERHEAD;
pub fn write_frame<W: Write>(w: &mut W, msg: &impl Serialize) -> io::Result<()>;   // u32 LE length + postcard; refuses > MAX_FRAME before writing
pub fn read_frame<R: Read, T: DeserializeOwned>(r: &mut R) -> io::Result<T>;      // errors on > MAX_FRAME before allocating
pub fn uptime_ns() -> u64;                                                         // clock_gettime_nsec_np(CLOCK_UPTIME_RAW): one clock for both processes
pub fn instant_from_uptime(deadline_uptime_ns: u64) -> Instant;                    // Instant::now() + (deadline − uptime_ns()), saturating at now
```
`Invoke.deadline_uptime_ns` is the ticket's absolute `authority_until` converted once by the supervisor to `CLOCK_UPTIME_RAW` nanoseconds (the clock std's `Instant` uses on macOS, shared by every process on the machine and not advancing during sleep). The worker converts it back with `instant_from_uptime`; transmission delay therefore shortens the guest's budget and never extends it. The supervisor does not send an `Invoke` whose ticket has already expired: the invocation ends `NotAdmitted(Expired(ticket.cutoff))`.

### bkbus-core (06, 07a–c, 08b, 09, 10a)

**Worker pool (06, `bkbus-core::workers`).** One worker process per (grantee, version); compile workers; the in-memory code cache; a single dry-run lane.

```rust
pub enum GranteeId { Participant(String), Automation(String), DryRun(String) }   // Display: id, "owner/<id>", "dryrun/<ulid>"
pub struct ModuleRef { pub module_id: u32, pub cache_key: CacheKey, pub compiled: Arc<CompiledModule> }
pub struct WorkerSpec { pub grantee: GranteeId, pub version: Hash /* manifest or automation content hash */,
    pub modules: Vec<ModuleRef>, pub max_in_flight: u8 /* §9.2: derived from the grantee's listeners, ≤ 4 */ }
pub struct InvocationRequest { pub invocation_id: String /* ULID */, pub spec: Arc<WorkerSpec>, pub module_id: u32,
    pub handler: Handler, pub timeout: Duration /* listener timeout, §8.5 */, pub time_zone: String, pub utc_offset_minutes: i32 }
pub struct InvocationTicket { pub invocation_id: String, pub grantee: GranteeId, pub version: Hash, pub mode: HandlerMode, pub authority_until: Instant,
    pub cutoff: Cutoff /* which limit authority_until is */ }
pub enum Cutoff { ListenerDeadline /* ready_at + timeout */, EventExpiry /* capped by the event's or action record's expiry */ }
pub enum AdmitRefusal { Expired(Cutoff) /* which bound had passed when the pool checked before sending */, Ineligible(String), Unavailable /* the admit turn rolled back (storage) */ }
pub enum InvocationEnd { Outcome(InvocationOutcome), NotAdmitted(AdmitRefusal), WorkerCrashed, Killed(KillReason), StartFailed(String), LoadFailed(LoadError) }
// Pool report per cause (06; the breaker effect comes only from the EndClass table): deadline backstop → Killed(OwnDeadline) for each
// invocation whose own authority_until + kill_grace has passed at the kill, Killed(Collateral) for the others;
// forget / retire → Killed(Collateral) for all; memory ceiling → Killed(MemoryCeiling) for all; protocol violation by the worker
// and any exit the pool did not cause → WorkerCrashed for all.
// A waiter past readiness whose worker dies before its Invoke is handed to the worker's writer (its admit reply pending, or the ticket received
// but the frame not yet handed off; the hand-off is the one pre-send/in-flight boundary, round 7) ends once: at the reply, NotAdmitted(r) if it refused; otherwise Killed(Collateral), with no Invoke (07c then finishes a Running execution as failed-action, interrupted).
// An invocation still waiting for its worker to start when that worker dies ends StartFailed(<reason>). The first cause decides.
pub enum KillReason { OwnDeadline /* this invocation's authority_until + kill_grace passed */, Collateral /* the worker was killed for another invocation's deadline, or retired */,
    MemoryCeiling /* the worker's sampled memory passed its ceiling */ }   // reported per invocation by the pool
pub struct InvocationReport { pub end: InvocationEnd, pub ready: Option<Instant>, pub ended: Instant, pub logs: Vec<(LogLevel, String)> }
#[async_trait] pub trait HostCallRouter: Send + Sync {
    /// The worker-ready boundary: called once per invocation after the worker is running and the module loaded,
    /// immediately before `Invoke` is sent. The router re-checks and returns the ticket (contract "Worker authority").
    async fn admit(&self, invocation_id: &str, ready_at: Instant) -> Result<InvocationTicket, AdmitRefusal>;
    async fn host_call(&self, ticket: &InvocationTicket, call: HostCall) -> Result<HostReply, BusErrorWire>;
}
/// The dry-run recorder (10a) also learns the draft's compile result, in the dry-run lane, before `admit` is called.
/// Its tickets use `Cutoff::ListenerDeadline` (a dry run has no event or record expiry).
#[async_trait] pub trait DryRunRecorder: HostCallRouter { async fn compiled(&self, handlers: &HandlerSet); }
pub struct CompileRequest { pub grantee: GranteeId, pub kind: ModuleKind, pub files: BTreeMap<String, Vec<u8>>, pub entry: String,
    pub cache_key: CacheKey, pub wall_timeout: Duration }
pub enum CacheKey { Component { grantee: String, module_hash: Hash, engine_build: String },
    Js { grantee: String, bundle_hash: Hash, entry: String, engine_build: String } }
pub enum CompileError { Load(LoadError), CpuBackstop, WallTimeout, NoCompileSlot, Worker(String) }   // Clone, Display (as LoadError)
pub struct DryRunRequest { pub kind: ModuleKind, pub files: BTreeMap<String, Vec<u8>>, pub entry: String, pub handler: Handler,
    pub timeout: Duration, pub recorder: Arc<dyn DryRunRecorder>, pub time_zone: String, pub utc_offset_minutes: i32 }
pub struct DryRunReport { pub compile: Result<HandlerSet, CompileError>, pub invocation: Option<InvocationReport> }
pub struct PoolConfig { pub worker_exe: PathBuf, pub idle_timeout: Duration /* 60 s */, pub kill_grace: Duration /* 500 ms */,
    pub sample_every: Duration /* 100 ms */, pub compile_slots: usize /* 2 */, pub compile_cpu_limit: Duration /* 30 s */,
    pub ceiling_override: Option<u64> /* tests only */ }
pub struct WorkerPool;                                           // Clone
impl WorkerPool {
    pub fn new(cfg: PoolConfig, router: Arc<dyn HostCallRouter>) -> WorkerPool;
    pub async fn invoke(&self, req: InvocationRequest) -> InvocationReport;
    pub async fn compile(&self, req: CompileRequest) -> Result<Arc<CompiledModule>, CompileError>;  // memory-cache hit or compile worker
    pub async fn engine_build(&self) -> Result<String, CompileError>;   // learned from a worker's Ready frame: bkbus-core does not link bkbus-runtime
    pub fn cached(&self, key: &CacheKey) -> Option<Arc<CompiledModule>>;
    pub fn evict(&self, key: &CacheKey);                           // a removed bundle version or automation
    pub async fn retire(&self, grantee: &GranteeId, keep_version: Option<Hash>); // other versions stop taking work, finish and exit
    pub async fn forget(&self, grantee: &GranteeId);              // stop workers, drop the grantee's cache entries
    pub async fn dry_run(&self, req: DryRunRequest) -> DryRunReport;
    pub fn stats(&self) -> PoolStats;                             // workers by grantee/version, pids, in-flight, spawns, compile spawns
}
pub fn worker_ceiling(code_bytes: u64, max_in_flight: u8) -> u64; // 16 MiB + code + 20 MiB × max_in_flight (§9.2)
```

**Invocation backend (07a, `backend.rs`).** The router reaches the pool only through `InvocationBackend`, a trait 07a owns with exactly `WorkerPool`'s methods (all but `new`), implemented for `WorkerPool` by forwarding and by `FakeBackend` in tests. The router's `HostCallRouter` is `RouterHostCalls`, which sends `admit` and each host call to the actor as commands with a oneshot reply. Each invocation runs in a spawned task that awaits `backend.invoke` and posts an `Ended` command; the actor never awaits the pool.

**Router, Node and Session (07a–c; 07a `open_session`; 08a `is_paired`; 08b session limits, pairing and shutdown).**

```rust
pub enum Grantee { Participant(String), Automation(String) }   // as_str(): id or "owner/<id>"
impl Grantee { pub fn to_id(&self) -> GranteeId; }             // also From<&Grantee> for GranteeId; DryRun has no Grantee
pub struct NodeIdentity { pub spki_der: Vec<u8>, pub node_id: String, /* pkcs8 */ }  // load_or_create(&Store), pub fn pkcs8_der(); node_id_for(spki)
pub struct ConnId(pub u64);                                    // allocated by 08a's ApiServer; one paired key may hold several connections (≤ 16 per participant, §13.7)
pub struct ConnInfo { pub conn_id: ConnId, pub component_key: Vec<u8>, pub transport: Transport /* UnixSocket */, pub peer_pid: Option<i32> }
pub enum KvOp { Get { key: String }, Set { key: String, value: Value }, Delete { key: String },
                List { prefix: Option<String>, cursor: Option<String>, limit: Option<u32> }, CompareAndSet { key: String, expected: KvExpected, value: Value } }
pub enum ServerNotification { Wake(WakeDeliveryParams), Cancel { id: String }, GrantsChanged(GrantsResult), Action(ActionDeliveryParams), Close { reason: String } }
pub struct NodeConfig { pub data_dir: PathBuf, pub worker_exe: PathBuf, pub limits: Limits, pub time_zone: String }
pub struct Node;                                               // Clone; handle to the router actor
impl Node {
    pub async fn start(cfg: NodeConfig) -> Result<Node>;
    pub async fn start_with(cfg: NodeConfig, store: Store, backend: Arc<dyn InvocationBackend>, clock: Arc<dyn Clock>) -> Result<Node>; // tests
    pub async fn shutdown(&self) -> Result<()>;                // 08b; 09 adds Wakes::shutdown at its hook, 07b undelivered counts to the trace log
    pub fn identity(&self) -> &NodeIdentity;
    pub fn node_id(&self) -> &str;
    pub fn limits(&self) -> &Limits;                          // 07a: the configured limits (§13.7), read by 10a's draft_bundle and validation
    pub fn public_key_der(&self) -> &[u8];                     // node key SPKI (TLS identity), §14.2
    pub fn snapshot(&self) -> Arc<NodeSnapshot>;               // read-only catalogue view, no actor turn
    // pairing (08b; types in bkbus_core::pairing: PairingRequest, PairingConn { conn: ConnInfo, exporter, since_tls: Duration /* time since TLS completion */ }, PairingHandle,
    //  PairingFault { Close, Error }, PairingEvent { Approved(Session), Declined, Expired }, PendingPairing, PairingConflict, ConflictReason)
    pub async fn pairing_begin(&self, req: PairingRequest, conn: PairingConn) -> Result<PairingHandle, BusError>;  // bound to one TLS connection
    pub fn is_paired(&self, spki: &[u8]) -> Result<bool, StoreError>;   // 08a; store reader, no actor turn; Ok(true) only for an active key, Err refuses admission
    #[cfg(any(feature = "testing", feature = "dev-approval"))] pub async fn pending_pairings(&self) -> Vec<PendingPairing>;
    #[cfg(any(feature = "testing", feature = "dev-approval"))] pub async fn confirm_pairing(&self, pairing_id: &str, code: &str, approve: bool, local_name: Option<&str>) -> Result<(), BusError>;
    #[cfg(any(feature = "testing", feature = "dev-approval"))] pub async fn pairing_conflicts(&self) -> Vec<PairingConflict>;
    // participant sessions (08a, limits 08b): one per authenticated connection; the participant is resolved from the key, never from params
    pub async fn open_session(&self, key_spki: Vec<u8>, conn: ConnInfo) -> Result<Session, BusError>;
    pub fn owner(&self) -> OwnerOps;                           // 10a
    // router commands behind OwnerOps (signatures in 07a/07c): propose, automation_status, automation_export, disable_automation,
    // pause, compile_draft, dry_run, and with dev-approval: dev_requests, dev_decide, dev_activate_action, dev_inbox, dev_trace, dev_resume
}
pub struct Session;                                            // a paired component's connection
impl Session {
    pub fn participant(&self) -> &str;                         // bound at open_session from the authenticated key
    pub fn notifications(&mut self) -> mpsc::Receiver<ServerNotification>;
    pub async fn register(&self, p: RegisterParams) -> Result<RegisterResult, BusError>;   // manifest.id ≠ participant() → identity-mismatch, before anything else
    pub async fn unregister(&self) -> Result<(), BusError>;
    pub async fn set_enabled(&self, enabled: bool) -> Result<(), BusError>;
    pub async fn serve(&self, p: ServeParams) -> Result<(), BusError>;      // entries and notificationActions
    pub async fn publish(&self, p: PublishParams) -> Result<PublishResult, BusError>;
    pub async fn wake(&self, p: WakeParams) -> Result<WakeResult, BusError>;
    pub async fn notify(&self, p: NotifyParams) -> Result<NotifyResult, BusError>;
    pub async fn ack(&self, p: AckParams) -> Result<(), BusError>;          // wake deliveries (09), then action deliveries (07c)
    pub async fn kv(&self, op: KvOp) -> Result<Value, BusError>;
    pub async fn grants(&self) -> Result<GrantsResult, BusError>;
    pub async fn close(self);                                  // connection closed
}
impl NodeSnapshot {                                            // 07a; read by 07c, 09, 10a
    pub fn paused(&self) -> bool;
    pub fn participant(&self, id: &str) -> Option<&ParticipantView>;        // state, approved display name, pending rename, launch (inert)
    pub fn participants(&self) -> impl Iterator<Item = &ParticipantView>;
    pub fn topic(&self, full_name: &str) -> Option<&TopicView>;            // active ValidatedTopic, publisher, contract hash
    pub fn topics(&self) -> impl Iterator<Item = &TopicView>;
    pub fn entry(&self, participant: &str, entry: &str) -> Option<&EntryView>; // active ValidatedEntry, contract, version history (version, schema hash, doc hash)
    pub fn automation(&self, id: &str) -> Option<&AutomationView>;
    pub fn automations(&self) -> impl Iterator<Item = &AutomationView>;
    pub fn grants_of(&self, g: &Grantee) -> &[GrantView];
    pub fn grants_on(&self, object: &str) -> impl Iterator<Item = &GrantView>;
    pub fn requests_of(&self, g: &Grantee) -> &[RequestView];
}
```
**Trace codec (07b: key, `Resolved`, `TokenUseResult`, `log_token_use`, a stub `resolve_token`; 07c: the codec, `issue_token`, the real `resolve_token`; one signature set).**

```rust
pub(crate) enum TokenKind { Wake /* 24 h */, Action /* 1 h */ }                                    // §12.2
impl TraceState {
    pub fn issue_token(&self, origin_node_id: &str, ctx: &TraceContext, kind: TokenKind, now_ms: i64) -> String;   // 09 (wakes), 07c (actions); pure: the caller also runs 07b's keep_chain_names(tx, names, token expiry) with the chain's names in the same transaction; TTL from Limits::{token_ttl_ms, action_token_ttl_ms},
                                                                       // which TraceState::load_or_create takes (so bkbusd-fixture's --token-ttl-ms reaches it)
    pub fn load_or_create(store: &Store, limits: &Limits) -> Result<TraceState, StoreError>;      // 07b: key; keeps the two token TTLs
    pub fn resolve_token(&self, token: Option<&str>, presenter: &str, now_ms: i64) -> Resolved;   // pure; every caller then runs 07b's attach_names(tx, &mut r) before deriving a child
    pub fn attach_names(&self, tx: &WriteTx, r: &mut Resolved) -> Result<(), StoreError>;          // 07b: Token → names from chain_names; any key without a row → Stale (state Stale)                       // pure: writes nothing
    pub fn log_token_use(&mut self, tx: &mut WriteTx, r: &Resolved, op: &'static str /* publish | wake | notify */, result: TokenUseResult, now_ms: i64) -> Result<(), StoreError>;
}
pub(crate) struct Resolved { pub parent: TraceParent, pub warning: Option<TraceWarning>, pub state: Option<TokenState> /* None: no token */, pub presenter: String }
pub enum TokenState { Valid, Stale, Forged, Unverifiable }                                           // kebab-case on the wire
pub(crate) enum TokenUseResult { Node(String) /* the node the operation created */, Repeat(String) /* idempotent repeat: the original ID */, Refused(ErrorCode) /* the real code, from Denial.real */ }
```
`resolve_token` classifies: no token → `Root`, state `None`; longer than 4 KiB, not base64url, shorter than key ID + nonce + tag, or naming a key ID the bus does not hold → `Unverifiable` (`Root`, no warning); authentication fails under a key the bus holds → `Forged` (`Root`, `InvalidTraceToken`); authentic and expired → `Stale { origin, presenter }`; authentic and live → `Token { origin, presenter }`. The presenter is the caller's, attached on resolution, never decoded. **Per-use log (§12.2):** every operation that presented a token calls `log_token_use` exactly once in its turn, whatever happened: created a node, was an idempotent repeat, or was refused (the refusal uses `Refusal::Keep`). The record (kind `token`) holds the presenter, the state, the operation and the result, under the origin's trace ID for `Valid` and `Stale`, otherwise under the created node's trace ID (none for a refused forged or unverifiable use: it is listed by its own record ID). A created node also carries `token`, `presentedBy` and, for `Stale`, `staleParent: { traceId, nodeId }`: `log_token_use` with `Node(id)` writes them onto that node. `dev.trace` returns both kinds as `TraceNodeInfo` (10a), field `id` for every node. A node is written once and **updated in place** by ID (04's `trace_set_token` and `trace_set_outcome(node_id, outcome)`); a wake's final outcome, at normal finality and at restart reconciliation, updates its original node and never appends a second one with the same ID (round 3 #11).

For dry runs and `check`, 07c provides `router::dryrun::judge(snapshot: &NodeSnapshot, limits: &Limits, caller: &Grantee, op: &ActCall, assume_requested: &RequestSet, draft: &ValidatedAutomation, handlers: &HandlerSet) -> Result<(), BusError>`: the static checks listed in 07c Task 5's table (sizes and §11.5 steps 3, 4, 5, 6, 8, 9, with step 7 replaced by "requested"), with no rate limits (except one static fact: a target entry whose current `maxPerHour` is 0 is judged `{"refused": "rate-limited"}`, after authorization and payload validation (spec-gaps #71; an exhausted window stays `would-accept`)) and no state changes. Its result is labelled a prediction ("would-accept"), never a promise. 07c also provides `Node::charge_dry_run()`, a persisted window of 60 dry runs per hour that 10a charges before each `automation.test`.

**Router parts and hooks (07a).** `RouterCtx` (fields `tx`, `clock`, `now`, `now_ms`, `wnow_ms` = the WindowClock reading, `limits`, `state`, `sessions` (lookups, plus the turn's staged changes), `effects` (post-commit queue), `trace` (07b)), the `Effect` enum, and the `RouterPart` trait are defined in 07a's Interfaces and are normative. Every later unit is a `RouterPart`, and **the one part order** is: 07b `Dispatch`, 08b `Pairings`, 09 `Wakes`, 07c `Actions`. `on_ack` tries Wakes, then Actions, and stops at the first `true`. Later units add to 07a's files only at the marked `// ext(<unit>)` lines (a `RouterCtx` field, a part field in `Router`, `Command` arms, test helpers). `Node::open_session` is implemented in 07a (`session::open_in_actor`, also used by 08b's pairing commit); 08a wires it to connections.

Hook rules that cross units (07a's trait lists them all):
- **Serve, in three steps in one turn.** (1) `on_serve(ctx, conn, participant, &ServeParams) -> TurnResult<()>` on each part in order: validation only, no delivery; a part returns its failure with `.discard()`; the first `Err` is the reply and the turn writes nothing (`Refusal::Discard`). (2) 07a stages the connection's new served entries and `notificationActions` flag in `ctx.sessions`; from here on every lookup in the turn (`serves_entry`, `serves_actions`, `conns_of`) sees the **new** flags, and a rollback restores the old ones. (3) `on_served(ctx, conn)` on each part in order: 09 delivers held wakes, 07c offers waiting actions, both reading `ctx.sessions`.
- **Grant changes are target-specific.** Revocation, expiry and suspension of a grant reach the parts through `on_grants_changed(ctx, &GrantChange)` only; 09 discards held and re-offer-pending wakes of exactly that (waker, entry). `on_grantee_blocked` is reserved for a change of the grantee's own state (disabled, suspended, removed, deleted).
- **Key retirement.** `on_key_retired(ctx, participant, key_spki)` runs when a component key is retired (unregister, or the slice's test-only removal); 07c discards that key's action records and pending actions.
- **Every hook that can write is fallible (round 3 #1).** Hook return types (`on_conn_closed(ctx, conn, closed_at: Instant)` takes the close's first-arrival time, round 6): `on_serve`, `on_served`, `on_conn_closed`, `on_tick`, `on_paused`, `on_grantee_blocked`, `on_target_inactive`, `on_grants_changed`, `on_topic_version`, `on_contract_change`, `on_automation_activated`, `on_resume_listener`, `on_key_retired`, `on_wake_started`, `on_wake_final`, `on_action_ended`, `reconcile_at_start` and `shutdown` return `TurnResult<()>`; `on_ack` returns `TurnResult<bool>`; `on_action_admit` returns `TurnResult<Result<(), AdmitRefusal>>` (the inner `Err` is a business refusal that commits; a `Refusal` from the hook aborts). The router propagates the first `Refusal` out of the handler, including from the `wake_finals` drain, so a storage failure between two writes of one hook rolls the whole turn back. `finish_turn` is infallible (it only applies or drops staged memory). `WakePort::accept` returns `TurnResult<WakeAccepted>` everywhere. Cross-part calls that can reach a write are fallible too: `Dispatch::enqueue_action` (07c's activation and restart call it; it may schedule and write delivery nodes) returns `TurnResult<Enqueued>` and is called with `?`, where `enum Enqueued { Queued, ListenerSuspended(String /* "load-failed" or the suspension code */) }`: onto a suspended listener nothing is queued, and 07c finishes the execution in the same turn as `on_action_ended(.., &EndClass::LoadFailed, Some(code))` would.
- **Contract changes come first (round 3 #10).** When a registration changes an entry's contract, 07a calls `on_contract_change(participant, entry)` **before** the `on_grants_changed(Suspended("entry-contract"))` calls it causes, so 09 finals affected wakes as `ContractChanged` (key released) and the later grant hook finds nothing left to final for them.
- **Hosted actions.** `on_action_admit(ctx, execution_id, version) -> TurnResult<Result<(), AdmitRefusal>>` is called by 07b's admission for an action invocation, in part order (only 07c answers); `on_wake_started(ctx, &WakeStarted)` is called only for a **new** wake (`!acc.repeated`; an idempotent repeat records no new intent, round 3 #8) and carries the invocation ID, the action execution and wake ordinal (`Option<(String, u32)>`, from 07b's invocation record, so 07c needs no lookup into 07b), the request and the acceptance (with `delivered_now`); `on_action_ended(ctx, execution_id, &EndClass, code: Option<&str>)` carries the classified outcome and error code, per the `EndClass` table below.
- **Staging.** Every part that keeps in-memory state (07b queues, slots and invocation records; 08b pairings; 09 held and in-flight wakes and timers; 07c action offers and attempts) changes it only through a per-turn stage that `finish_turn(true)` applies and `finish_turn(false)` drops. Nothing a part does in a rolled-back turn is visible afterwards.

**Command outcomes (07a).** A handler returns `TurnResult<T> = Result<T, Refusal>`, with `enum Refusal { Keep(BusError), Discard(BusError) }`. `Ok` and `Keep` both **commit** the turn's writes and run its effects; `Keep` then replies with the public error. `Discard` rolls back: no writes, no effects, `finish_turn(false)`. `From<StoreError> for Refusal` gives `Discard(BusError::new(Overloaded, "storage unavailable"))` (spec-gaps #64). There is deliberately **no** `From<BusError> for Refusal`: a handler states each refusal's kind with `.keep()?` or `.discard()?` (07a's `RefuseExt`). **Hooks never keep.** A `Refusal` returned by a hook (or from the `wake_finals` drain) always rolls the turn back, whichever variant it carries; only a command handler's own `Keep` commits. A business result a hook wants committed is its `Ok` value (as `on_action_admit`'s inner `Err(AdmitRefusal)`). **Poison:** the one write inside an infallible helper, `RouterCtx::authorize`'s denial node, calls `ctx.poison(e)` on failure; the router checks poison **before every commit, on every turn path** (commands, `Tick`, `Admit`, `HostCall`, `Ended`, prepare results) and a poisoned turn ends as `Discard(overloaded "storage unavailable")` whatever it returned. `log_node`, `set_outcome` and `log_token_use` return `Result<(), StoreError>` and are called with `?`. **Internal completion events are retried:** any failure of the turn's `Store::write` (opening `BEGIN IMMEDIATE`, a write, the commit, or poison) goes through the same path. A connection close is kept the same way, keyed by connection ID, so a rolled-back close is re-run until the session is gone (round 5). When a close reaches the actor, the connection is marked **dead** in memory before its turn runs, and the mark survives a rollback: no lookup (`serves_entry`, `serves_actions`, `conns_of`) returns a dead connection, so nothing is routed to it while the cleanup retries; `is_dead(conn)` is true and `info(conn)` still returns it, and 09's ack-deadline sweep skips deliveries on a dead connection, leaving them to the kept close (round 7). The close report keeps the monotonic time of its first arrival, and every retry judges ack deadlines at that time; the 60 s re-offer window is checked when the re-offer happens (round 6). An `Ended` (or other pool or prepare report that no caller waits for; a prepare result that answers a caller, `RegisterPrepared`, `ProposePrepared` or `DecidePrepared`, replies with its rollback and is not kept) whose turn rolls back is kept by the actor and re-run on the next tick until a turn commits it; the invocation record keyed by invocation ID makes a repeat after a commit a no-op (round 4 #2). 07b's compile report carries its job identity (grantee, version, code hash) and a per-attempt ID; it is applied only if that attempt is the staged outstanding one (the mark is consumed on commit, so a replay after commit is a no-op) and that version is still active. A load failure, from a compile report or an `Ended`, suspends the listener only if the reporting version (`InvocationRecord.version` or the job's) is the active one; the reporting invocation's own action execution is finished either way. `Router::fail_load` takes a `LoadFailure` reason (`Load(LoadError)` or `Compile(CompileError)`), so every compile error, `CodeTooLarge` included, reaches it typed (round 6). `Keep` is for refusals whose bookkeeping must survive: the register and proposal byte charges before decoding, `identity-mismatch` after its charge, an authorization denial's trace node with its real reason, the hop-limit owner notice, token-use records, rate-window refusals that record nothing, and the dry-run charge. A refusal discovered after the turn changed state it must not keep uses `Discard`.

**Wakes (types in 07a's `router/wake_port.rs`; behaviour in 09).** 09's `Wakes` implements `WakePort` (`accept`) and `RouterPart`, and replaces 07a's `StubWakes` in `Node::start`. The types are 07a's so that 07b and 07c compile before 09.

```rust
pub struct WakeRequest { pub waker: Grantee, pub participant: String, pub entry: String, pub entry_version: Option<RequestedVersion> /* Some from the API, None hosted */,
    pub payload: Value, pub key: KeySpec, pub origin: TraceParent, pub listener: Option<ChainEntry> }
pub enum TraceParent { Root, Stale { origin: TokenOrigin, presenter: String }, Token { origin: TokenOrigin, presenter: String, names: Vec<ChainEntry> /* empty from resolve_token; filled by 07b's attach_names */ },
    Node { node_id: String, ctx: TraceContext, names: Vec<ChainEntry> } }
pub struct TokenOrigin { pub origin_node_id: String, pub trace_id: String, pub generation: String, pub hops: u32, pub chain: Vec<ChainKey> }  // what the token encrypts
pub enum KeySpec { Explicit(String), Default { cause_id: String, listener_id: String, ordinal: u32 }, None }
pub struct WakeAccepted { pub wake_id: String, pub repeated: bool, pub delivered_now: bool /* Delivered committed in this turn */, pub trace_warning: Option<TraceWarning> }
pub struct WakeStarted<'a> { pub invocation_id: &'a str, pub execution: Option<(&'a str /* execution ID */, u32 /* wake ordinal */)>,
    pub req: &'a WakeRequest, pub acc: &'a WakeAccepted }
pub enum WakeFinal { Acked, AckedError(String), AckTimeout, HoldExpired, ContractChanged, Revoked, ConnectionLost, LostInRestart, NotRunning }
pub enum EndClass { Ok, Error, Trap, Timeout, Expired /* cut by event or record expiry */, RefusedDownstream, NotAdmitted, StartFailed, LoadFailed, Crashed, Collateral }  // 07b classifies
```
`pub(crate) trait WakePort: RouterPart { fn accept(&mut self, ctx: &mut RouterCtx, req: WakeRequest) -> TurnResult<WakeAccepted>; }` (07a declares it). Each wake's final outcome is reported once through `ctx.on_wake_final`, keyless wakes included. Default keys are stored in typed columns apart from explicit keys (contract "Wake keys and the wake journal"), never as a string prefix. `EndClass` is the router's classification of an invocation end; 04's `OutcomeKind` (the Appendix E outcome strings) is what gets stored. **The one mapping** (07b classifies and stores; for an action invocation 07b passes the class and code to `on_action_ended`, and 07c uses the inbox column):

| `InvocationEnd` | `EndClass` | Breaker | Outcome row | Code passed / stored | Action: execution, inbox |
|---|---|---|---|---|---|
| `Outcome(Ok)` | `Ok` | resets | `ok` | none | handler ended ok; ends when wakes are final |
| `Outcome(Error(m))`, `Outcome(Trap(m))` after a refused last `act` (§8.6 codes) | `RefusedDownstream` | no | `refused-downstream` | the refused `act`'s code | `failed-action` |
| `Outcome(Error(m))` / `Outcome(Trap(m))` otherwise | `Error` / `Trap` | counts | `error` / `trap` | `"error"` / `"trap"` (never the text) | `failed-action` |
| `Outcome(Timeout)`, `Killed(OwnDeadline)` with `cutoff = ListenerDeadline` | `Timeout` | counts | `timeout` | `"timeout"` | `failed-action` |
| the same with `cutoff = EventExpiry` | `Expired` | no | none (trace node) | `"expired"` | `failed-action` |
| `Killed(MemoryCeiling)`, `WorkerCrashed` | `Crashed` | counts | `error` | `"crashed"` | `failed-action` |
| `Killed(Collateral)` | `Collateral` | no | none (trace node) | `"interrupted"` | `failed-action` |
| `NotAdmitted(Expired(EventExpiry))` | `NotAdmitted` | no | none (trace node) | `"expired"` | record expired: inbox `stale`, execution failed |
| `NotAdmitted(Expired(ListenerDeadline))` | `NotAdmitted` | no | none (trace node) | `"not-started"` | `failed-action` (the record still has time) |
| `NotAdmitted(Ineligible(r))` | `NotAdmitted` | no | none (trace node) | `"not-admitted"` | inbox `stale`, execution failed, owner notice |
| `NotAdmitted(Unavailable)` | `NotAdmitted` | no | none (trace node) | `"storage-unavailable"` | `failed-action` (the record and grant may still be valid; not stale) |
| `StartFailed(_)` | `StartFailed` | no | none (trace node); 07b queues one owner notice | `"start-failed"` | `failed-action`; 07c adds no second notice |
| `LoadFailed(_)` | `LoadFailed` (listener suspended if the reporting version is still active, "Command outcomes") | no | none (trace node) | `"load-failed"` | `failed-action` |

**OwnerOps (10a; the one owner-facing list).** Each method calls the `Node` commands above; reads use `Node::snapshot`. `PeerInfo { uid: u32, pid: Option<i32>, exe: Option<PathBuf> }` lives in `bkbus-core::owner` (10a); 10b fills it from peer admission. 10a also provides `owner::draft_bundle(&FilesParam, &BundleLimits) -> Result<Bundle, BusError>` (07a's `decode_files`, then `Bundle::from_files` with the node's configured `Node::limits().bundle`) for check and test.

```rust
impl OwnerOps {
    pub async fn catalogue(&self, p: CatalogueParams) -> Result<Value, BusError>;
    pub fn guide(&self) -> Guide;
    pub fn limits(&self) -> &Limits;                                   // the node's configured limits (Node::limits), for 10b's draft_bundle call
    pub async fn automation_check(&self, bundle: Bundle) -> CheckResult;
    pub async fn automation_test(&self, files: &FilesParam, input: DryRunInput, kv: Option<BTreeMap<String, Value>>) -> Result<DryRunResult, BusError>;  // charges first, then draft_bundle
    pub async fn automation_propose(&self, p: ProposeParams, peer: &PeerInfo) -> Result<ProposeResult, BusError>;
    pub async fn automation_status(&self, id: &str) -> Result<AutomationStatus, BusError>;
    pub async fn automation_export(&self, id: &str) -> Result<AutomationExport, BusError>;
    pub async fn automation_disable(&self, id: &str) -> Result<(), BusError>;
    pub async fn pause(&self) -> Result<(), BusError>;
    // feature "dev-approval" only (fixture daemon and tests); each is a pass-through to the Node command of the same name:
    pub async fn dev_requests(&self) -> Vec<DevRequest>;       // Node::dev_requests: the one merge point (07a, with 08b's rows at ext(08b))
    pub async fn dev_confirm_pairing(&self, pairing_id: &str, code: &str, approve: bool, local_name: Option<&str>) -> Result<(), BusError>;
    pub async fn dev_decide(&self, d: DevDecision) -> Result<DevDecideResult, BusError>;   // contract "Approval binding"
    pub async fn dev_activate_action(&self, notification_id: &str, action_id: &str) -> Result<(), BusError>;
    pub async fn dev_inbox(&self) -> Vec<InboxEntry>;
    pub async fn dev_trace(&self, id: &str) -> Vec<TraceNodeInfo>;   // trace ID or any node or token-use record ID in it
    pub async fn dev_resume(&self, what: Resume) -> Result<(), BusError>;
}
```

**Owner wire types: one set, one owner.** `bkbus_proto::owner` is **created by 07a Task 5**, the first consumer, with the `dev-approval`-gated set below (`bkbus-proto` gets a `dev-approval` feature; `bkbus-core/dev-approval` enables it). 07c adds `InboxEntry`, `TraceNodeInfo` and `StaleParent` to the same module; 10a adds the non-dev owner types (`FilesParam`, `CatalogueParams`, …). No unit defines a second copy. Every type: `#[serde(rename_all = "camelCase", deny_unknown_fields)]`, enums kebab-case. `TokenState` (above) is ungated in `bkbus_proto` (07b Task 1). 07a Task 5 also writes `conformance/fixtures/owner/dev-wire.json` (one `DevRequest` of each kind and row state, one `DevDecision`, one `DevDecideResult`), which `bkbus-proto`'s round-trip test, 10b's CLI and 11's fixture driver all read.

```rust
pub struct DevRequest { pub id: String, pub kind: DevRequestKind, pub grantee: String, pub code: Option<String> /* pairings */, pub rows: Vec<DevRow> }
pub enum DevRequestKind { Pairing, PairingConflict, Consent, AutomationGroup, LaunchTarget, Rename }
pub struct DevRow { pub index: usize, pub member: Option<String> /* automation ID, AutomationGroup only */, pub request: Option<Request> /* consent and group rows */,
    pub state: RowState, pub approvable: bool, pub reason: Option<String>, pub shown: ShownHashes }
pub enum RowState { Open, SuspendedForReview, WaitingObject, Forbidden, Incompatible /* §10.1: needs a new waker revision */, Declined, Informational }
pub struct ShownHashes(pub Value);                              // canonical object; shapes below
pub struct DevDecision { pub request_id: String, pub approve: bool, pub rows: Vec<DevRowDecision> }
pub struct DevRowDecision { pub index: usize, pub shown: ShownHashes }
pub struct DevDecideResult { pub applied: Vec<usize>, pub stale: Vec<usize> /* nothing written for them */, pub activated: Vec<String> /* automation IDs */ }
pub struct DevConfirmPairingParams { pub pairing_id: String, pub code: String, pub approve: bool, pub local_name: Option<String> }   // owner-socket params (10b Task 2 adds them here); localName optional
pub struct DevActivateActionParams { pub notification_id: String, pub action_id: String }
pub enum Resume { Bus, Automation { id: String }, Participant { id: String }, Listener { grantee: String, listener_id: String } }  // #[serde(tag = "what")]
pub struct InboxEntry { pub notification_id: String, pub notifier: String, pub title: String, pub body: Option<String>, pub actions: Vec<Value>,
    pub data: Option<Value>, pub state: String /* shown | acted | dismissed | failed-action | outcome-unknown | stale */, pub error: Option<String> }   // 07c
pub struct TraceNodeInfo { pub id: String, pub kind: String /* event | delivery | wake | notification | action | denial | drop | token */, pub trace_id: Option<String>,
    pub generation: Option<String>, pub caused_by: Option<String>, pub hops: Option<u32>, pub chain: Vec<ChainEntry>, pub topic: Option<String>, pub target: Option<String>,
    pub presented_by: Option<String>, pub token: Option<TokenState>, pub stale_parent: Option<StaleParent>, pub operation: Option<String> /* token records */,
    pub result: Option<Value> /* token records: {nodeId} | {repeatOf} | {refused} */, pub outcome: Option<String> }                       // 07c
pub struct StaleParent { pub trace_id: String, pub node_id: String }
```

`ShownHashes` shapes (every one has `kind`, `rowKey` and `state`, the row's `DevRowState` when shown; an approval compares the whole object, a decline compares `rowKey` and `state`):
- grant row (consent and automation group): `{ kind: "grant", rowKey: <request key>, granteeVersion, capability, object, view?: { name, fields: { <field>: <field schema hash> } }, contractHash: <hash> | null /* null: the target no longer exists */, entryContract?, policy: <the §6.5 fields relevant to the capability, as declared>, wakeShares?: { <grantee>: <share> } }`. `wakeShares` is the **whole allocation** for the entry after this decision (contract "Approval binding"), this grantee included.
- rename row: `{ kind: "rename", rowKey: sha256(canonical {kind, participant, pendingName}), granteeVersion, approvedName, pendingName }`.
- version row (automation group, one per member, approvable while the member is pending): `{ kind: "version", rowKey: sha256(canonical {kind, automation id}), member, granteeVersion: <the member's content hash> }`. It binds every member, including one with no grant rows, to the content shown; approval completeness counts it like any row, and a decline of it declines the member. It is a consent-screen row only: `AutomationStatus.rows` (Appendix E, every row a `Request`) never lists it.
- launch-target row (informational): `{ kind: "launch", rowKey: sha256(canonical {kind, participant, launch}), granteeVersion, launch }`.
- pairing row: `{ kind: "pairing", rowKey: <pairing ID>, participantId, component, name, nameCollides }`, decided only by `dev_confirm_pairing`; conflict rows: `{ kind: "pairing-conflict", rowKey: <audit record ID>, … }`, informational.

**Test harnesses.** `bkbus_core::testing::TestNode` (07a, feature `testing`): in-memory store, `TestClock`, `FakeBackend` (programmable: per-module scripts of host calls and outcomes, and refusals), or a real pool with `with_pool`; `participant`, `automation`, `approve_all`, `clock().advance`, `hosted_wake`, `restart` (same store, new actor, **without** calling `shutdown`, to model a crash), `restart_graceful`. `TestNode` also has `node()`, `tick()`, `store()`, `on_disk(dir)` (whose `restart` reopens the store from disk, modelling a crash), `fail_next_commit()` (skips a Register or Propose Turn A, so rollback tests reach Turn C), `probe(n, refuse)`, `seeded_session`, `seed_grant`, `recording_part` (with `fail_serve(e)`), `wakes_stub`, `proposal_origin(id)`, `activate_action` (07c), `with_wakes()` and `on_disk_with_wakes(dir)` (09: the real `Wakes` instead of `StubWakes`), and `TestClock::jump_wall(±Duration)`; test-only `Node` methods (feature `testing`): `revoke_grant`, `delete_automation`, `suspend_participant`, `set_grant_expiry`, `stop_actor`; `TestParticipant` has `session()`, `open_session()`, `reregister()`, `key_pkcs8()`. `bkbus_api::testing::TestClient` (08a, 08b; feature `testing`, which enables no `bkbus-core` feature): `connect`, `hello`, `pair_until_code`, `pair_confirm`, `call`, `next_notification`, `send_raw`, `is_closed`, `close_code`, and `FixedCreds`.

The router actor's command enum and state structs are 07a's; other units use only the types above and `RouterCtx`.

### Processes (08b, 10b, 11)

- `bkbusd [--home <dir>] [--data-dir <dir>] [--api-socket <path>] [--owner-socket <path>] [--worker-exe <path>] [--time-zone <IANA>]` (08b defines all but `--owner-socket`, which 10b adds). `bkbusd-fixture` takes the same flags plus the fixture-only `--token-ttl-ms <ms>` (sets `Limits::token_ttl_ms`, for 11's token-expiry test). `cargo xtask fixture-daemon` builds `bkbusd-fixture` and the fixture `bkbus` (the one with `dev` commands) into `target/fixture/bin/` and prints their paths as JSON. Both CLIs honour `BKBUS_OWNER_SOCKET`.
- `bkbus` talks only to the owner socket. The `dev` subcommands exist only in the fixture build of `bkbus`; they all call the single method `dev.decide` for approve and decline. Fixture-build commands: `bkbus dev requests | confirm-pairing <id> <code> [--decline] [--local-name <name>] | approve <id> [--rows 0,2] | decline <id> [--rows …] | activate-action <nid> <aid> | inbox | trace <id> | resume [...]`. `approve`/`decline` first fetch the request and send back each row's `shown` value.
- Socket paths live in `bkbus_proto::paths` (08a creates it with the tier function, `check_socket_dirs` and `api_socket_path`; 10b adds `owner_socket_path` over the same tier function), so `bkbus-cli`, both listeners and the TypeScript SDK share one rule, pinned by the shared vector file `conformance/vectors/paths/socket-paths.json` (08a; read by `bkbus-proto`'s test and by 11). **Three tiers**, chosen by length only (a path fits when its byte length + 1 ≤ 104): (1) the spec path `<home>/Library/Application Support/bearingkind-bus-api/api.sock`; (2) the spec's fallback `<home>/.bearingkind-bus/api/api.sock`; (3) `/tmp/bkbus-<uid>/api/api.sock` (not in the spec; amendment written in 08a Task 0, spec-gaps #48). The owner socket uses the same tiers (10b names its directories). The same file's `dirCases` pin the directory policy (format in 08a Task 1).
- **Directory policy (one function, `bkbus_proto::paths::check_socket_dirs(path: &SocketPath, mode: DirMode)`, where `SocketPath { path: PathBuf, tier: Tier, own_dirs: Vec<PathBuf> /* outermost first */ }` comes from the tier function, or from `SocketPath::explicit(path)` whose only own directory is the socket's parent, used by the binder in `Create` mode and by every client in `Verify` mode):** the tier's *own* directories are the ones the bus creates for it: tier 1 `bearingkind-bus-api/`; tier 2 `.bearingkind-bus/` and `api/`; tier 3 `bkbus-<uid>/` and `api/`. Each own directory must be a real directory by `lstat` (no symlink), owned by the bus UID, mode exactly `0700`; `Create` makes a missing one with `0700`, `Verify` never creates. The socket's directory holds nothing but the socket. **Ancestors** above the own directories are checked, before `Create` makes anything, and never changed. Every component of the path is examined with `lstat`, from `/` down: a directory owned by the UID must not be writable by group or others (`mode & 0o022 == 0`) (the home directory and `~/Library/Application Support`, typically `0755`, pass); a directory owned by another UID must be root-owned and, if group or others may write it (`mode & 0o022 != 0`), sticky; a **symlink** component is accepted only if it is on a fixed list of system aliases (`/tmp` → `private/tmp`, `/var` → `private/var`, `/etc` → `private/etc`), is itself owned by root, and sits in a root-owned directory not writable by group or others; its target is then checked by the same rules. Any other symlink anywhere in the path is refused (round 3 #13). Anything else is refused with the failing path named. For an explicit socket path (`--api-socket`, `--owner-socket`, `BKBUS_API_SOCKET`, `BKBUS_OWNER_SOCKET`), the socket's parent directory is the one own directory and everything above it is an ancestor. `Verify` also refuses a socket directory holding any entry other than the socket. A client reports a refusal as `unsafe-socket-path` (client-side code), and a missing own directory or socket as bus-unavailable. Both listeners bind through `bkbus_api::peer::bind_unix`, which calls `check_socket_dirs(.., Create)`, probes for a live endpoint before unlinking a stale socket, and `chmod 0600`s the socket; clients call `check_socket_dirs(.., Verify)` before connecting. Peers are admitted through `bkbus_api::peer::Admission::new(Arc<dyn CredSource>).admit(&stream)` (`OsCreds` in production, `testing::FixedCreds` in tests), before any TLS or protocol byte.

## Cross-section contracts

**Approval binding (07a; #1, round 2 #6, #7).** `dev_requests` computes each row's `ShownHashes` (shapes in "Owner wire types") from current state. `dev_decide` takes the rows the client decides together with the `ShownHashes` it received. The deciding transaction recomputes each decided row's **display** value (as `dev_requests` would show it now) and compares canonical forms; the submitted set is used only after that, to validate coupling and to compute the writes. A mismatching row writes nothing, is returned in `stale`, and the next `dev_requests` shows it again with the change. Declining compares `rowKey` and `state`. Only rows with `approvable: true` can be approved; `Forbidden`, `WaitingObject`, `Incompatible`, `Declined` and `Informational` rows are listed with their real state and reason (the owner channel hides nothing) and an approval naming one is `not-permitted`.
- **Row state and missing targets (round 3 #2).** Every `ShownHashes` carries the row's `state`, so a row declined, superseded or made `WaitingObject` after display is stale. A grant row whose target no longer exists has `contractHash: null` and no `view`/`entryContract`/`wakeShares`. Every deciding turn (07a's Turn C for groups, the single turn for consent) first compares each submitted row's `ShownHashes` with the current **display** value (computed exactly as `dev_requests` shows it, so `wakeShares` assumes every coupled row approved), and only then, on a match, re-checks membership, eligibility, coupling and completeness (an incomplete coupled set is refused naming the missing rows, not `stale`); a mismatch is `stale` (nothing written), never `not-permitted`. A valid decision is coupled-complete, so its commit projection equals the display projection. In the allocation, `n` is the number of distinct grantees in the projected grant set, after removals.
- **Wake shares are computed for the whole decision.** `wakeShares` in a row is the complete allocation for that entry over the **projected grant set** of the decision: existing grants, plus every `approvable` `wake` row on the entry **in the same request** approved (one predicate: the row's `approvable` flag, `SuspendedForReview` rows included), minus the grants this decision removes (an activating automation member's grants that no row of its new version uses, round 3 #3): `n` is the number of distinct grantees in the projected grant set (a grantee re-approving its own existing grant counts once), each new or changed share is `max(1, floor(maxPerHour / n))`, an owner-set limit is kept (capped at `maxPerHour`; the slice has no method that sets one, so the rule applies once the Owner UI plan adds it), and an existing share is **never raised** (it only falls). Because of that, approving one `wake` row of an entry needs every `approvable` `wake` row of that entry in the request in the same decision (else `not-permitted`, naming the coupled rows); to approve only one, the owner first declines the others, and the next `dev_requests` shows the new numbers. The commit recomputes the allocation over the same projected set and writes exactly what the rows showed, as revisions of the surviving grants it lowers. A narrowing (lower `maxPerHour`) lowers shares to the formula only where the formula is lower; revocation, suspension and expiry never recompute (§13.7).
- **Automation groups (§9.6, §13.6).** A group's rows belong to members, and activation is **per member version**: a member activates when all of its rows are approved; declining any row of a member declines that member's whole version (its prior version keeps running); other members stay pending. An approval must name every not-yet-declined row of every member still pending in the group (the group is approved as one consent screen), else `not-permitted`. If any decided row is stale, **nothing** is written for any member and the whole group stays inactive (the owner's recorded rule); otherwise every member whose rows are now all approved activates in the same transaction, and `DevDecideResult.activated` lists them.

**Authorization (07b; #2).** `Router::authorize(snapshot, caller, op, now_ms) -> Result<Authorized, Denial>` (pure; `now_ms` is the turn's wall time, so an expired grant fails step 7 even before the expiry tick revokes it; `Denial { real: BusError, public: BusError, step: u8 }`, and `RouterCtx::authorize` returns the `Denial` so a caller can log the real code while replying with `public`; `RouterCtx::last_denial() -> Option<&Denial>` gives the latest refusing `authorize` of the turn (the slot is reset when each turn's context is built, before the handler runs; a successful `authorize` does not clear it), so a caller that only sees a `Refusal` from another part, as 09's API `Wake` arm (`ext(09)` in 07a's `router/mod.rs`) does after `WakePort::accept`, logs `TokenUseResult::Refused(last_denial().map_or(public.code, |d| d.real.code))`) (the `Op` and `Authorized { implicit, grant, version }` types are in 07b's Interfaces; `Op::Wake { participant, entry, entry_version, payload }`) is the only implementation of §11.5 steps 1–9, for every operation (publish trigger, delivery, wake, notify, action delivery). It owns the mode, policy, grant, contract and version checks. Step 9 (payload against the schema) is in it, so `Op` carries the payload. A suspended or wrong-version grant fails at **step 7** (`not-granted`); step 8 is reached only with a grant that passed step 7 (or an implicit right). One exception, for §10.1's incompatible request: an unexpired suspended `wake` grant (any suspension reason; an expired one fails step 7 even before Tick) on an active entry whose request lists no entry version sharing the active schema hash (07a's `consent::wake_request_compatible(snapshot, grant, current_request)` is the one test; `authorize` resolves the waker's **current** request for the entry from `snapshot.requests_of(waker)` before calling it) is **inactive**, and a wake through it fails at step 8 with `schema-version-conflict` (the caller holds a grant, so the code is not masked); its row is `Incompatible` in `dev_requests`, never approvable, and needs a new waker revision. Callers:
- apply **step 0** before calling it: message and payload size limits and the **caller's own** rate limits (publish per participant, wake and notify per waker or notifier, KV per grantee, invocation budget);
- apply **step 10** after it succeeds: idempotency (wakes first), then **per-object** limits (publish per topic, `maxPerHour` and shares, the hop limit, node budgets). Repetition is checked only where a listener is about to be invoked (07b invocation start), never at step 10 of a wake or publish.
Masking happens once, at the end of `authorize`: if the caller neither owns the object nor holds any grant on it (suspended included), a denial from steps 3, 4, 6, 7 and 8 becomes `BusError::masked()`, which **replaces the whole public error**: code `not-granted`, a fixed message, no data. The real reason goes to the trace log. JSON-profile failures are intrinsic and are rejected at decoding (08a's frame decoder and the host-call decoder) with `invalid-payload` before step 0; schema failures happen at step 9. 09 and 07c never re-check steps 1–9 themselves.

**Contracts and versions (03, 04, 07a, 09; #8).** Every topic version stores its full `contract_hash` (gap #9) and every entry version its `EntryContract` and `contract_hash`. Registering an existing topic version with a different contract hash, or an entry contract change other than `ContractChange::Narrowing` without a new entry version, is `schema-version-conflict` (B.4 −32025; `immutable-version` is only for manifest labels, §5.4). The store reports `Conflict`; 07a maps the code. One function, `consent::contract_check(grant, current) -> Covered | Suspend`, is used by participant installs and automation activation alike. Entry installation, its version history and suspension of `wake` grants are 07a's (register); 07a calls `Wakes::on_contract_change` after commit-time state changes, and 09 fails held and re-offer-pending wakes with `ContractChanged`; a delivery already sent and awaiting acknowledgement finishes (gap #56, 09).

**Identity and consent lifecycle (07a, 08b; #3).** A session's participant comes from its authenticated key (`open_session`). `register` rejects a manifest whose `id` differs from `Session::participant()` with `identity-mismatch` before any namespace derivation (the byte charge before it is kept: `Refusal::Keep`). The approved display name stays until the owner confirms a rename (`dev_requests` shows a rename row). When a topic or entry appears, 07a re-evaluates every pending request naming it, for any grantee, in the same transaction. Grant expiry is handled exactly like revocation (a timer in 07a), through `on_grants_changed` with that grant: queued deliveries of the affected listeners discarded (07b), held wakes of that (waker, entry) discarded (09), action records under a revoked or expired `notify` grant stop (07c), post-commit `grantsChanged` notifications sent. Re-approval writes a new grant revision.

**Actor work boundary (07a; #12).** Registration and proposals run in three steps: (1) in the actor, charge the submitted byte weight (the manifest and base64 text as received; for proposals, the base64 text of every file) to the register or proposal window **before** decoding or expanding anything, and keep that charge even if anything later fails (`Refusal::Keep`); nothing outside the actor decodes base64 before this turn, so `OwnerOps::automation_propose` passes the files still encoded; (2) outside the actor, on a bounded preparation pool (2 concurrent), decode base64, expand bundles, validate, compile schemas and, for proposals, compile code; (3) back in the actor, re-check everything preparation assumed (versions, names, limits) and commit in one transaction. Effects that leave the node (snapshot publication, notifications, worker retirement, cache eviction) are queued during the transaction and run only after it commits; a rolled-back transaction produces none (contract "Command outcomes" above). A bundle row is deleted only when no retained version references it.

**Worker authority (06, 07b; #6).** Queue entry → scheduler slot → `backend.invoke(req)` with only the listener `timeout`. When the worker is running and the module loaded, the pool calls `admit(invocation_id, ready_at)`. In that actor turn the router re-checks, then records in the invocation record the handler mode and the absolute `authority_until`, and returns the ticket:
- **dispatch:** event expiry, then eligibility (`authorize(Op::Deliver)`, active state, pause, breaker); `authority_until = min(ready_at + timeout, ctx.now + (expires_at_ms − ctx.now_ms))`: the listener deadline counts from readiness, and the remaining wall time is converted at the **actor turn's** monotonic `ctx.now`, so time spent waiting for the actor is never subtracted twice (round 3 #5); `cutoff = EventExpiry` when the second term is the smaller;
- **action:** the action record's expiry, then `authorize(Op::ActionDelivery)` (pause, notifier active, `notify` grant) and the code hash equal to the active one, then `on_action_admit` (07c persists the execution as `Running` in this turn, before `Invoke` is sent, §10.4); `authority_until = min(ready_at + timeout, ctx.now + (record_expires_at_ms − ctx.now_ms))` with the same `cutoff` rule. `ActionWork` carries `record_expires_at_ms` from the persisted record, on first enqueue and on re-enqueue at start.
A refusal ends the invocation with `NotAdmitted`, which is not a listener failure. The supervisor sends `Invoke` with the absolute deadline (`deadline_uptime_ns`), refuses to send it once `authority_until` has passed, kills at `authority_until + kill_grace`, and forwards host calls only while `now < authority_until` on the worker that holds the invocation. The actor checks `now < authority_until` again in the turn that would accept the side effect, and refuses `act` when `!ticket.mode.may_act()`. **Breaker accounting** follows the `EndClass` table: a timeout counts only at the listener's own deadline (`Timeout` or `Killed(OwnDeadline)` with `cutoff = ListenerDeadline`); the pool reports `Killed` per invocation with its reason ("Pool report per cause"): every invocation past its own `authority_until + kill_grace` at the kill is `OwnDeadline` and counts if its cutoff was `ListenerDeadline`; the others are `Collateral` and never count (§8.6 "at the listener's own deadline"). **Load failures:** a module that fails to load ends with `LoadFailed` (the pool reports it before asking for admission, 06 step 3), and 07b suspends the listener (`load-failed`) whether it is the first load or a later one, **if the reporting version is still the active one** ("Command outcomes", round 6; a stale report finishes only its own invocation and suspends nothing, round 7); in the suspension turn every queued `ActionWork` of that listener (including one dropped by a scheduler-side `CodeTooLarge` before any invocation started) is finished by execution ID through `on_action_ended(.., &EndClass::LoadFailed, Some("load-failed"))`, so no persisted action stays `Pending` (round 5) (§9.2 "a module that fails to load later suspends its listener"); a load failure is never a breaker failure.

**Trace contexts and tokens (07b, 07c; #9).** Internally a chain is `Vec<ChainKey>`; `ChainKey` = first 8 bytes of HMAC-SHA-256(trace key, grantee ‖ 0x00 ‖ listener ID). Repetition checks compare keys, and run only where a listener is **about to be invoked** (07b's invocation start, against the delivered node's chain, §12.3), never when a wake or publish is accepted; the hop check runs on every new node. The trace log stores the names next to each node it records. A token encrypts `TokenOrigin { origin_node_id, trace_id, generation, hops, chain }` and its expiry, where `origin_node_id` is the **delivered wake's or action node's own ID**, so work started from it gets `caused_by = origin_node_id` and `hops = origin hops + 1`. The codec signatures, classification and per-use log are in "Trace codec" above; publish, wake and notify all use them. The token's wire form is unpadded base64url of key ID ‖ nonce ‖ ciphertext ‖ 16-byte tag, so flipping a byte of the tag is a forgery, not an unverifiable token. 07a defines the `TraceParent` data; 07b gives it meaning with `derive_child(effects, parent, listener)`, which takes the cause from the parent and enforces the hop limit; 07c adds the codec.

**Wake keys and the wake journal (04, 09; #11, #21, round 2 #15).** Two tables, kept apart. **`wake_keys`** maps a key to the wake that currently holds it: scope `(waker, participant/entry)`, key `KeyName::Explicit(String)` or `KeyName::Default { cause_id, listener_id, ordinal }` in separate typed columns (no explicit key is reserved), the `wake_id`, the payload hash, `accepted_at_ms` and `released`. **`wake_journal`** has one row per accepted wake, keyed by `wake_id`, keyed or keyless: scope, key (nullable), state `Accepted | Held | Delivered | Final(kind)`, `ever_delivered`, `accepted_at_ms`. Every state change names the `wake_id` and touches the journal, so a wake whose key row was replaced (a default key with a new payload) still records its own delivery and final outcome. Releasing a key names the `wake_id` and changes the key row only if it still belongs to that wake, so an older delivery's failure never frees a newer row. A key row is live while it is unreleased and `now_ms < accepted_at_ms + 24 h`, and `prune_wake_keys(before_ms)` deletes rows with `accepted_at_ms ≤ before_ms` (called with `now − 24 h`): both treat exactly 24 h as expired. The journal state moves to `Delivered` in a committed transaction **before** the notification is handed to a connection; a crash after that commit keeps the key (the wake may have arrived). At start, `reconcile_wakes_at_start` finals every non-final journal row once, keyless ones included: each becomes `LostInRestart`; its key is released only if the wake was never delivered (`ever_delivered` false, for example `Accepted` or a first hold) and the key row still names it; a wake that was ever delivered (`Delivered`, or `Held` again while waiting for a re-offer) keeps its key. No reconciliation depends on a graceful `shutdown`. Immediately before each send, 09 re-checks grant, contract, pause and expiry through `ctx.authorize` and the bound contract hash. On a connection close, a delivery whose 5 s ack deadline has already passed finals `AckTimeout` (key kept) and is never re-offered; only an attempt still inside its deadline is re-offered within the 60 s window. The waker's result is returned only after the acceptance transaction commits. **Delivered key form:** an explicit key is delivered as given (≤ 128 characters, §10.2); a default key is delivered as `"default:" + hex(SHA-512(canonical {causeId, listenerId, ordinal}))`, 136 characters, so no explicit key can ever equal it and a recipient de-duplicating on `(source, idempotencyKey)` never confuses the two (spec-gaps #58).

**Action delivery (07c; #10, #21, round 2 #11–#13).** 07c owns delivery of notification actions, for API-posted and hosted notifications alike; 09 does not. A hosted action runs through 07b's scheduler (slots, admission with the action branch above, authority). An API-posted action goes to a connection of the **posting component key** that serves notification actions, with a fresh attempt ID, an `ack` accepted only from that connection for that attempt **and only while `now <` the attempt's 5 s deadline (monotonic) and the record has not expired, checked in the `ack` turn itself**; a late `ack` returns `{}` and changes nothing, whatever the next `Tick` would have done. Re-offer: after a timeout or a lost connection, the next attempt goes to the next serving connection of the key **in connection order after the failed one, excluding it**; the failed connection becomes eligible again only after it calls `serve` again. With no eligible connection the action waits. Initial hold (§10.4, gap #45): if no connection of the key serves actions when the owner activates it, a **primary** component's action is held for 60 s of elapsed time from activation: while running, 07c keeps a monotonic deadline (`ctx.now + 60 s`) and checks it in the one offer path before every send (so a `serve` after the boundary never wins against the tick) and on tick; `hold_until_ms` (activation wall ms + 60 000) is persisted only for restart, where the remaining hold is `clamp(hold_until_ms − now_ms, 0, 60 s)` converted to a new monotonic deadline, and a zero remainder fails the action (round 3 #9, round 4 #6), for a connection to `serve` (none of its connections connected → `not-running` at once, as for a wake with no launch target, 00 slice simplifications); when the hold ends with nothing delivered, the action fails `not-running` (inbox `failed-action`). A non-primary component's action waits until the record expires. Once an attempt was delivered, re-offers continue until an `ack` or the record's expiry. Pending state survives restart and is re-offered at start. Every **hosted** activation persists a stable execution ID (an API-posted action has none: its pending action is the record), the per-wake intent (inserted with the acceptance's `delivered_now`, so an immediately delivered wake is never recorded as undelivered) and the outcome with its classified error code (`action_executions`), so a later rerun command can retry selectively. A hosted execution ends when the handler has ended **and** every recorded wake is final, whichever of `on_action_ended` and `on_wake_final` completes it.

**Pairing (08b; #4, round 2 #18).** One pairing per TLS connection, driven by a single state machine in `bkbus-core::pairing`; every pairing message is checked against the connection's active `pairingId`. Disconnect, expiry and the owner's decision are serialized through the actor. Expiry is checked in **every** handler that could commit or confirm (`pairConfirm`, `confirm_pairing`, the commit), not only on `Tick`; the five-minute limit runs from the connection's TLS completion (carried in `PairingConn`). The **commit point** is one actor turn: re-check participant-ID uniqueness, the 30-day binding tombstone and whether the key is bound anywhere (also when the participant ID has no row), **reserve the session** (`session::admit_in_actor`: connection limits and attempt bucket, staged), then write the binding and open the reserved session in the same transaction; if the reservation fails, nothing is written and the pairing is declined like a conflict. `paired: true` is sent only after the commit. A disconnect observed before the commit withdraws the pairing; after the commit the binding stands and the component reconnects. A decline's random 20–60 s delay never outlives the five-minute limit: at the limit the decline is delivered and the connection closed (spec-gaps #53). At most 8 unpaired connections are live at once (§13.7). A binding conflict looks to the component exactly like a decline (same messages, same delay), and is recorded for the owner (`dev_requests` shows it). The TypeScript SDK persists the tentative pin before sending `pairConfirm`, clears it on an explicit `approved: false`, and keeps it only across an ambiguous disconnect (11).

## Conventions

- **KV value depth (amendment 0005):** 07b's KV handler, the one path for `kv.set` and `kv.compareAndSet` over the local API and for the listener's `kv-set`/`kv-compare-and-set` host calls (05a passes them through unchanged), refuses a value with `bkbus_json::depth(v) > MAX_KV_DEPTH` (64) with `invalid-payload`, as part of decoding the request. In a `compareAndSet` that passes every other check (profile, §9.4 key rules and quota, `value` within 64), an `expected.value` deeper than 64 is not an error: nothing stored can equal it, so the result is `{ ok: false }` over the API and `false` through the listener interface. Notification `data` is not capped this way.
- **Errors:** library crates return `BusError` at the bus boundary and their own `thiserror` enums inside. No `unwrap()` on input-derived data outside tests.
- **Time:** `std::time::Instant` (monotonic; does not advance during sleep on macOS) for deadlines, backoff and in-memory rate buckets. Hourly windows that must survive restarts are measured on 07a's `WindowClock` (spec-gaps.md #18): a persisted, non-decreasing millisecond clock that advances with monotonic time while the bus runs and starts at `max(wall ms, persisted high-water mark)`, so wall-clock jumps never re-admit or release entries while running. Every persisted window, pairing's per-process and total windows included, is charged and checked on the WindowClock through 07a's `RollingWindow`, whose `retryAfterMs` is the latest, over the windows that refuse, of `window_free_at(bucket, since, need) + 1 h − now`, where `need = sum + weight − limit` for that window; no unit computes its own retry time. Wall clock (`time` crate, RFC 3339 with milliseconds and `Z`) only for `time`, `expiresAt` and record expiry (§8.5). Tests inject a `Clock` trait (`bkbus_core::clock::Clock { fn now(&self) -> Instant; fn wall(&self) -> OffsetDateTime }`) so rate windows and expiry are testable without sleeping.
- **Tests:** `cargo test -p <crate>` per crate; cross-crate behaviour in `crates/bkbus-core/tests/`. Test-only harnesses sit behind a `testing` cargo feature (`TestNode`, `TestClient`, `FakeBackend`). Every spec rule a task implements gets a test named after it, citing the section in a comment (`// §8.2 queue bound`). A limit test gives every other limit headroom, so it fails for the limit it names. Conformance fixtures live in `conformance/`, never inside a crate, and exist before their first consumer's test.
- **Commits:** one per task, message `<unit>: <what>`, for example `07b: authorization procedure steps 0-10`. No Co-Authored-By line.
- **Review:** at the end of each unit, Sol reviews `git diff <unit-start>..HEAD` in prompted mode with the unit file as the brief. Each finding is verified, fixed or declined with a reason in `m1-core-slice/reviews/<unit>-sol.md`, then the unit is closed.
- **Handoff:** `m1-core-slice/handoff.md` is the only live status file. At most 40 lines: the units done (commit range), anything a later unit must know that isn't in this plan, and open problems. Update it in the unit's last commit.
- **Spec gaps:** the known ones are in [`spec-gaps.md`](spec-gaps.md), each with the unit that hits it and its provisional choice. A gap marked "amendment needed" gets its amendment written at the start of that unit, before the code, and Sol reviews it with the unit. A new gap found while coding is handled the same way: stop, add a row, write the amendment proposal (`docs/amendments/README.md`) rather than deciding silently. Small implementation choices that don't change behaviour visible to participants or the owner are the implementer's to make; record them as rows too.
