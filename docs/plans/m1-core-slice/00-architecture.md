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
| Worker channel | `socketpair`, frames of a 4-byte little-endian length followed by a `postcard`-encoded message, at most 16 MiB per frame. JSON values cross the channel as JSON text (postcard cannot carry `serde_json::Value`). | §9.2 |
| Zip | `zip` 9, reading only: entries checked from the central directory before extracting | §9.5 |
| Trace tokens | XChaCha20-Poly1305 (`chacha20poly1305`). The key lives in the store for now; the macOS storage plan moves it to the keychain. Key rotation is M2. | §12.2 |
| IDs | ULIDs (`ulid` 3) for event, wake, notification, invocation, delivery-attempt and action-execution IDs; node ID as §14.2 | |
| Feature policy | `dev-approval`, `testing` and the test-only features (`bkbus-runtime`: `test-entropy`, `entry-marker`, `test-jsrt-selftest`; `bkbus-worker`: `test-hooks`) are never enabled by a production binary. `bkbus_core::DEV_APPROVAL` is defined in 07a, where the feature first appears. Never run `--all-features` on the workspace; run feature-enabled tests per crate (`cargo test -p bkbus-core --features testing,dev-approval`). | finding #5 |

### Slice simplifications (each replaced by a later plan, never shipped in a release)

- **Owner approval.** The slice has no Owner UI. Approvals and test-only reads go through owner-socket methods named `dev.*`, compiled only with the cargo feature `dev-approval`, which **only the fixture daemon `bkbusd-fixture` enables** (10b). `bkbusd-fixture` lives in its own Cargo workspace (`crates/bkbusd-fixture/`, excluded from the main workspace like `bkbus-jsrt`), so a `cargo build --workspace` never unifies the feature into production crates. Production `bkbusd` refuses to compile if any linked crate has the feature on: `bkbus_core::DEV_APPROVAL` and `bkbus_owner::DEV_APPROVAL` are `cfg!(feature = "dev-approval")` constants, and `bkbusd/src/main.rs` has `const _: () = assert!(!bkbus_core::DEV_APPROVAL && !bkbus_owner::DEV_APPROVAL, "dev-approval in a production daemon");`. The release check (10b) runs the production `bkbusd` and a **raw same-UID owner-socket client** (not `bkbus`, which might refuse locally): every `dev.*` method returns JSON-RPC "method not found", and a pending approval stays pending. `dev.inbox` and `dev.trace` expose payload-like data and exist only in the fixture build. Each approval writes the same records the Owner UI will write, bound to the hashes the client was shown (contract "Approval binding"). The macOS app plan replaces these with the consent screens of §11.3. The `dev.*` names are fixture contract, never added to Appendix E (gap #28 covers only the other owner methods).
- **Participants pair over the Unix socket only** (§5.1: no enrollment window there) and are all **unverified**. Only `primary` components pair; a non-primary pairing needs a join token (M2) and is declined like a conflict. The code comparison is confirmed on the owner side by `dev.confirmPairing` (fixture build) or `Node::confirm_pairing` (tests). Loopback TCP, enrollment windows, bus proof, installation binding and verified attributes come in a later plan.
- **Launch targets are accepted inertly.** A manifest or `pair` may carry `launch` (Appendix C.1 does): it is validated, stored as an **unapproved** launch target, and shown in `dev.requests`, but nothing can approve it in the slice. Wakes behave as if the participant had no launch target: delivered to a serving connection, held for 60 s while the primary is connected but not serving, otherwise `not-running` (§10.2 step 2, last bullet). This deviates from §10.1, which refuses wakes while a declared target is unapproved; the slice cannot approve targets and §17.1 needs `task.update` to reach TaskTray. Launching and the §10.1 refusal come with the launch plan.
- **Notifications** go to the inbox table only, with no OS notification. An action can be activated with `dev.activateAction`, which runs the real §10.4 path (action record consumed, new generation, handler invoked or action delivered to the posting component).
- **Storage** is unencrypted (`PlainSealer`), the trace-token key is stored in the database, and the compiled-code cache is in memory only.
- **Limits:** the slice implements payload, message, queue, slot (32 per node, per grantee as §9.2 derives from its listeners, at most 4), rate (publish, invocations, KV, wakes with `maxPerHour` and shares, collect/pipe n/a), hop and repetition limits. The CPU-time budget, worker memory reservations and audit-log caps come later.
- **Schema versions:** as in M1, any schema change suspends every grant on the topic (no per-field carry-over, §20).
- Collect and pipe are M4/M5. In the slice the router refuses `collect` and `pipe` with `policy-forbids`, and the runtime still exports their handlers and refuses `act` from them (compute-only). Retries, rollback, key replacement, `bus/` topics, token-based joins and trace-key rotation are M2. Linux packaging is M3; placement machinery is M4/M5.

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
xtask/               `cargo xtask vectors` (01), `fixtures` (05a: build the fixture components), `jsrt` (05b), `sign [--test-hooks] [--path <bin>]` (06: signed workers in `target/worker/` and `target/worker-test/`), `fixture-daemon` and `release-check` (10b). Build order for anything that runs a worker: `jsrt`, then `fixtures`, then `sign`.
sdk/typescript/      11   client SDK (npm package `@bearingkind/bus-client`; tests with Node 22 `node --test`, `ws` the only dependency)
conformance/
  vectors/json/      01   profile.json, profile-bytes.json, jcs.json (shared with the TS SDK)
  vectors/schema/    02   bundle: resource map and hash fixture (§6.4), after amendment 0004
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
bkbusd, bkbusd-fixture = core + api + owner          bkbus-cli = proto (+ json)
```

### Module and table ownership

`bkbus-core` modules: `workers/` (06); `clock.rs`, `limits.rs`, `grantee.rs`, `identity.rs`, `backend.rs`, `node.rs`, `testing.rs`, `snapshot.rs`, `router/{mod,load,prepare,requests,register,automation,consent,wake_port}.rs` (07a); `router/{authz,trace,publish,queue,sched,invoke,kv}.rs` (07b); `router/{tokens,notify,actions,interrupt,dryrun}.rs` (07c); `session.rs` and `Node::{is_paired, open_session}` (08a); `pairing/{mod,crypto,machine}.rs`, session limits, `Node::shutdown` (08b); `wake/` (09); `owner/` incl. `PeerInfo` (10a). A later unit adds a method to an earlier unit's file only through a hook that file declares (for example `Router::on_ack` dispatches to 09's `Wakes::on_ack`, then 07c's `Actions::on_ack`).

All tables are in 04's migration `0001`, including `wake_keys` (with `wake_id` and delivery state, contract "Wake keys"), `window_events` (rolling windows: rows with a weight column, so byte budgets work), `entry_versions` (with history), `outcomes`, `outcome_counters` and `outcome_hours`, `action_records`, `action_executions`, `action_wakes`, `pending_actions` and `audit_refusals`. 08b, 09 and 07c add no tables.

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
impl Hash { pub fn as_bytes(&self) -> &[u8; 32]; }
pub struct JsonError { pub kind: JsonErrorKind, pub path: String /* RFC 6901 pointer, "" at the root */ }
pub enum JsonErrorKind { Syntax { offset: usize, msg: &'static str }, DuplicateKey { key: String }, LoneSurrogate { offset: usize }, Noncharacter { offset: usize },
    InvalidUtf8, NumberRange { offset: usize }, TooDeep, Base64 }
```

**Vector format** (normative for 01 and 11): `{ "version": 1, "cases": [ { "name", "text" | "hex", "accept": bool, "canonical"?: string } ] }`. `text` holds the JSON text under test; where a case is about escapes, the escapes are in the text itself (the vector file's own string contains `\\u0061`, so the text under test contains `a`). `hex` (only in `profile-bytes.json`) is the lowercase hex of raw bytes. Case names are normative for both suites.

### bkbus-types (05a Task 1)

Plain data with serde derives (`rename_all = "camelCase"`, and `postcard`-compatible: no `Value`, JSON as text). `bkbus-proto` re-exports `DeliveredEnvelope`, `NotificationAction`, `TraceInfo`, `EventSource` and `BusErrorWire`; where a JSON-text field must be a JSON value on the wire it adds a wire form (`WireNotificationAction`).

```rust
pub struct BusErrorWire { pub code: String, pub message: Option<String> }
pub enum LogLevel { Debug, Info, Warn, Error }
pub enum ModuleKind { Component, JavaScript }
pub struct HandlerSet { pub dispatch: bool, pub collect: bool, pub pipe: bool, pub action: bool }
pub enum HandlerMode { Dispatch, Action, Collect, Pipe }
impl HandlerMode { pub fn may_act(self) -> bool; }            // Dispatch | Action; Collect and Pipe are compute-only (§9.3)
pub struct TraceInfo { pub trace_id: String, pub hops: u32 }
pub struct EventSource { pub participant: String, pub verified: bool }
pub struct DeliveredEnvelope { pub id: String, pub topic: String, pub schema_version: u32, pub mode: String, pub source: EventSource,
    pub time: String, pub expires_at: String, pub trace: TraceInfo, pub payload: String /* JSON text, projected */ }
pub struct NotificationAction { pub notification_id: String, pub action_id: String, pub data: Option<String /* JSON text */>, pub trace: TraceInfo }
pub enum Handler { Dispatch(DeliveredEnvelope), Action(NotificationAction), Collect(DeliveredEnvelope), Pipe(DeliveredEnvelope) }
impl Handler { pub fn mode(&self) -> HandlerMode; }
pub enum HandlerResult { None, Answer(Option<String>), Step(StepOutput) }
pub enum StepOutput { Patch { set: String, remove: Vec<String> }, Unchanged, Abort(Option<String>) }
pub enum InvocationOutcome { Ok(HandlerResult), Error(String), Trap(String), Timeout }
pub enum LoadError { InvalidComponent(String), ForbiddenImport(String), NoHandler, TooManyFunctions(u32), FunctionTooLarge { index: u32, bytes: u32 },
    CodeTooLarge(u64), JsSyntax(String), JsImport(String), JsEvaluation(String) /* top-level throw */, FuelExhausted, Engine(String) }   // typed end to end; Display is the §9.2 reason text
pub struct CompiledModule { pub kind: ModuleKind, pub code: Vec<u8> /* cwasm, or postcard map path->bytecode */, pub entry: Option<String> /* JS entry, required by js-load.load */,
    pub handlers: HandlerSet, pub engine_build: String }
pub enum ActCall { KvSet { key: String, value: String }, KvDelete { key: String }, KvCompareAndSet { key: String, expected: Option<String>, next: String },
    Wake { participant: String, entry: String, payload: String, idempotency_key: Option<String> },
    Publish { topic: String, schema_version: u32, payload: String, expires_in_ms: Option<u32> },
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
    pub fn export(&self) -> (String, BTreeMap<String, Value>); // Appendix E { root, resources }: root = the resolved root key; for a view, the "view:" key, the view value and the original resources it references
}
pub struct StepMeter { pub remaining: u64 }                    // StepMeter::new(steps: u64); 100_000 per instance (§6.4)
// SchemaError { BadUri, RemoteRef, UnresolvedRef, BadRefTarget, Unsupported, UnknownKeyword, BadKeywordShape, TooLarge, TooDeep, EnumTooLarge, BadRegex, RefCycle, BadRoot, UnknownField }: 02.
// ValidationError { Invalid, StepLimit, TooDeep }: §11.5 step 9 only; its input has already passed the JSON-profile check (parse or check_value).
```

### bkbus-proto (03)

serde types, `#[serde(rename_all = "camelCase", deny_unknown_fields)]` where the spec rejects unknown fields: `Envelope`, `DeliveredEnvelope` (re-exported from `bkbus-types`), `TraceContext` (below), `Notification`, `NotificationAction`, `Manifest`, `AutomationManifest`, `TopicDeclaration`, `TopicPolicy` (with symbolic defaults), `ListenerDeclaration`, `Subscription`, `WakeEntry`, `Launch`, `Request`, `Pending`, `ListenerStatus`, `Grant`, every B.2 params and result struct (named `<Method>Params` / `<Method>Result`, for example `PublishParams`, `WakeParams` = the **request** a waker sends), the B.3 notification params (`WakeDeliveryParams` = the delivered `wake(...)` notification with `wakeDeliveryId`; `ActionDeliveryParams` = the delivered `action(...)` notification with its attempt ID; `PairedParams`, `GrantsChangedParams`), and the Appendix E types (`Catalogue`, `DryRunInput`, `DryRunResult`, `AutomationStatus`, `CheckResult`, `ProposeResult`).

```rust
pub enum ErrorCode { UnsupportedVersion, NotPaired, IdentityMismatch, NotPermitted, NotGranted, PolicyForbids,
    InvalidPayload, InvalidManifest, InvalidBundle, ImmutableVersion, SchemaVersionConflict, TooLarge, RateLimited,
    Overloaded, HopLimit, KvQuotaExceeded, UnknownTopic, UnknownEntry, NotRunning, ParticipantDisabled, BusPaused }
impl ErrorCode { pub fn as_str(&self) -> &'static str; pub fn rpc_code(&self) -> i32; } // B.4 strings and integers
pub struct BusError { pub code: ErrorCode, pub message: Option<String>, pub data: Option<Value> } // data carries retryAfterMs etc.
impl BusError { pub fn new(code: ErrorCode, msg: impl Into<String>) -> Self; pub fn masked() -> Self; /* not-granted, fixed message, no data */ }
impl From<BusError> for (i32, String, Value);                  // JSON-RPC error triple; data gets "code": <string>
pub struct ChainKey(pub [u8; 8]);                              // keyed hash of (grantee, listener ID), §12.2
pub struct TraceContext { pub trace_id: String, pub generation: String, pub caused_by: Option<String>, pub hops: u32, pub chain: Vec<ChainKey> }
pub struct ChainEntry { pub grantee: String, pub listener_id: String }   // names, for the trace log and for computing a ChainKey
pub enum TraceWarning { InvalidTraceToken }                    // the only wire value, "invalid-trace-token" (§12.2)
```
Owner-socket types live in `bkbus_proto::owner` (10a): `FilesParam`, `CatalogueParams`, `CatalogueSummary`, `CheckParams`, `TestParams`, `ProposeParams`, `IdParams`, `AutomationExport`, `Guide`, and with feature `dev-approval` the `Dev*` types.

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
pub fn validate_manifest(manifest_json: &Value, bundle: Bundle) -> Result<ValidatedManifest, BusError>;
pub fn validate_automation(bundle: Bundle) -> Result<ValidatedAutomation, BusError>;
pub fn sanitize_display(s: &str, max_chars: usize) -> String;  // §5.3: strip control and bidi formatting chars, cut
pub fn check_identifier(kind: IdKind, s: &str) -> Result<(), BusError>;  // §5.3 grammar; callers check before forming any path or filename
pub enum IdKind { ParticipantId, LocalName, TopicName, WakeTarget }
pub fn split_topic(name: &str) -> Option<TopicOwner<'_>>;      // TopicOwner { Participant { id, local }, Automation { id, local }, Bus { local } }
pub fn check_display(field: &'static str, s: &str, max_chars: usize) -> Result<(), BusError>;  // over-long → invalid-manifest
pub fn name_skeleton(s: &str) -> String;                       // UTS #39 skeleton of the case-folded string
pub struct BundleLimits { pub max_compressed: u64, pub max_expanded: u64, pub max_entries: usize }  // Default: 2 MiB, 4 MiB, 256
pub fn empty_bundle_hash() -> Hash;
pub fn content_hash(manifest: &Value, bundle_hash: &Hash) -> Hash;
pub enum Sym<T> { Declared(T), BusMax, AllCompatible }        // symbolic policy defaults; EffectivePolicy::declared_form() -> Value
pub struct EntryContract { pub version: u32, pub schema_hash: Hash, pub doc_hash: Hash, pub max_per_hour: u32,
    pub activates: bool, pub wakeable_by: WakeableBy }
impl EntryContract { pub fn change_from(&self, old: &EntryContract) -> ContractChange; }  // Same | Narrowing (lower maxPerHour, activates off) | Changed (§10.1)
```
`TopicPolicy` as written in a manifest is `PartialTopicPolicy` (every field optional, dotted keys renamed).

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
//   wake keys (WakeScope, KeyName, WakeKeyState in bkbus-store): put_wake_key(scope, key, wake_id, payload_hash, now_ms),
//              set_wake_state(scope, key, wake_id, state) -> bool and release_wake_key(scope, key, wake_id) -> bool (false, nothing changed, unless wake_id matches),
//              wake_key(scope, key), reconcile_wake_keys_at_start() -> Vec<(wake_id, previous state)>, prune_wake_keys(before_ms);
//   rolling windows: window_add(bucket, weight, now_ms), window_sum(bucket, since_ms), window_oldest(bucket, since_ms),
//              window_free_at(bucket, since_ms, need) (when enough weight leaves the window), window_prune(before_ms);
//   actions: put_pending_action, mark_action_delivered(id, attempt, conn), ack_pending_action(id, attempt, conn), withdraw_action_delivery, action executions
//              and action_wakes, discard_action_records_of_version, expire_notifications, reconcile_actions_at_start();
//   outcomes: add_outcome(.., delivery_id), outcome_counts(grantee, listener, kind, now_ms) -> { total, last24h, since_approval }, recent_outcomes;
//   outcome counters are kept apart from the bounded recent list;
//   breaker, inbox, action records and executions, pending actions, trace and audit logs.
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
    Invoke { invocation_id: String, module_id: u32, handler: Handler, remaining_ms: u32, time_zone: String, utc_offset_minutes: i32 },
    HostReply { invocation_id: String, seq: u32, reply: Result<HostReply, BusErrorWire> },
    Compile { kind: ModuleKind, files: Vec<(String, Vec<u8>)>, entry: String }, Shutdown }
pub enum FromWorker { Ready { pid: u32, engine_build: String }, Loaded { module_id: u32, result: Result<(), LoadError> },
    HostCall { invocation_id: String, seq: u32, call: HostCall }, Log { invocation_id: String, level: LogLevel, message: String },
    Done { invocation_id: String, outcome: InvocationOutcome }, Compiled { result: Result<CompiledModule, LoadError> } }
pub fn write_frame<W: Write>(w: &mut W, msg: &impl Serialize) -> io::Result<()>;   // u32 LE length + postcard; ≤ 16 MiB
pub fn read_frame<R: Read, T: DeserializeOwned>(r: &mut R) -> io::Result<T>;      // errors on > 16 MiB before allocating
```
`Invoke.remaining_ms` is computed by the supervisor from the ticket's absolute `authority_until` at the moment the frame is sent, so the guest's deadline never ends later than the supervisor's.

### bkbus-core (06, 07a–c, 08b, 09, 10a)

**Worker pool (06, `bkbus-core::workers`).** One worker process per (grantee, version); compile workers; the in-memory code cache; a single dry-run lane.

```rust
pub enum GranteeId { Participant(String), Automation(String), DryRun(String) }   // Display: id, "owner/<id>", "dryrun/<ulid>"
pub struct ModuleRef { pub module_id: u32, pub cache_key: CacheKey, pub compiled: Arc<CompiledModule> }
pub struct WorkerSpec { pub grantee: GranteeId, pub version: Hash /* manifest or automation content hash */,
    pub modules: Vec<ModuleRef>, pub max_in_flight: u8 /* §9.2: derived from the grantee's listeners, ≤ 4 */ }
pub struct InvocationRequest { pub invocation_id: String /* ULID */, pub spec: Arc<WorkerSpec>, pub module_id: u32,
    pub handler: Handler, pub timeout: Duration /* listener timeout, §8.5 */, pub time_zone: String, pub utc_offset_minutes: i32 }
pub struct InvocationTicket { pub invocation_id: String, pub grantee: GranteeId, pub version: Hash, pub mode: HandlerMode, pub authority_until: Instant }
pub enum AdmitRefusal { Expired, Ineligible(String) }
pub enum InvocationEnd { Outcome(InvocationOutcome), NotAdmitted(AdmitRefusal), WorkerCrashed, Killed /* backstop or memory ceiling */, StartFailed(String), LoadFailed(LoadError) }
pub struct InvocationReport { pub end: InvocationEnd, pub ready: Option<Instant>, pub ended: Instant, pub logs: Vec<(LogLevel, String)> }
#[async_trait] pub trait HostCallRouter: Send + Sync {
    /// The worker-ready boundary: called once per invocation after the worker is running and the module loaded,
    /// immediately before `Invoke` is sent. The router re-checks and returns the ticket (contract "Worker authority").
    async fn admit(&self, invocation_id: &str, ready_at: Instant) -> Result<InvocationTicket, AdmitRefusal>;
    async fn host_call(&self, ticket: &InvocationTicket, call: HostCall) -> Result<HostReply, BusErrorWire>;
}
pub struct CompileRequest { pub grantee: GranteeId, pub kind: ModuleKind, pub files: BTreeMap<String, Vec<u8>>, pub entry: String,
    pub cache_key: CacheKey, pub wall_timeout: Duration }
pub enum CacheKey { Component { grantee: String, module_hash: Hash, engine_build: String },
    Js { grantee: String, bundle_hash: Hash, entry: String, engine_build: String } }
pub enum CompileError { Load(LoadError), CpuBackstop, WallTimeout, NoCompileSlot, Worker(String) }
pub struct DryRunRequest { pub kind: ModuleKind, pub files: BTreeMap<String, Vec<u8>>, pub entry: String, pub handler: Handler,
    pub timeout: Duration, pub recorder: Arc<dyn HostCallRouter>, pub time_zone: String, pub utc_offset_minutes: i32 }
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

**Router, Node and Session (07a–c; 08a adds `is_paired` and `open_session`, 08b pairing and shutdown).**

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
    pub fn public_key_der(&self) -> &[u8];                     // node key SPKI (TLS identity), §14.2
    pub fn snapshot(&self) -> Arc<NodeSnapshot>;               // read-only catalogue view, no actor turn
    // pairing (08b; types in bkbus_core::pairing: PairingRequest, PairingConn { conn: ConnInfo, exporter }, PairingHandle,
    //  PairingFault { Close, Error }, PairingEvent { Approved(Session), Declined, Expired }, PendingPairing, PairingConflict, ConflictReason)
    pub async fn pairing_begin(&self, req: PairingRequest, conn: PairingConn) -> Result<PairingHandle, BusError>;  // bound to one TLS connection
    pub fn is_paired(&self, spki: &[u8]) -> bool;              // 08a; store reader, no actor turn
    #[cfg(any(feature = "testing", feature = "dev-approval"))] pub async fn pending_pairings(&self) -> Vec<PendingPairing>;
    #[cfg(any(feature = "testing", feature = "dev-approval"))] pub async fn confirm_pairing(&self, pairing_id: &str, code: &str, approve: bool) -> Result<(), BusError>;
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
For dry runs and `check`, 07c provides `router::dryrun::judge(snapshot: &NodeSnapshot, caller: &Grantee, op: &ActCall, assume_requested: &RequestSet, draft: &ValidatedAutomation, handlers: &HandlerSet) -> Result<(), BusError>`: the static checks listed in 07c Task 5's table (sizes and §11.5 steps 3, 4, 5, 6, 8, 9, with step 7 replaced by "requested"), with no rate limits and no state changes. Its result is labelled a prediction ("would-accept"), never a promise. 07c also provides `Node::charge_dry_run()`, a persisted window of 60 dry runs per hour that 10a charges before each `automation.test`.

**Router parts and hooks (07a).** `RouterCtx` (fields `tx`, `clock`, `now`, `now_ms`, `wnow_ms` = the WindowClock reading, `limits`, `state`, `sessions` (lookups only), `effects` (post-commit queue), `trace` (07b)), the `Effect` enum, and the `RouterPart` trait are defined in 07a's Interfaces and are normative. Every later unit is a `RouterPart` (07b `Dispatch`, 08b `Pairings`, 09 `Wakes`, 07c `Actions`) and is called in that order; `on_ack` tries Wakes, then Actions; `on_serve` returns `Result` and the first error stops `serve`; `finish_turn(committed)` runs on every part after each command's commit or rollback. Later units add to 07a's files only at the marked `// ext(<unit>)` lines (a `RouterCtx` field, a part field in `Router`, `Command` arms, test helpers). `Node::open_session` is implemented in 07a (`session::open_in_actor`, also used by 08b's pairing commit); 08a wires it to connections.

**Wakes (types in 07a's `router/wake_port.rs`; behaviour in 09).** 09's `Wakes` implements `WakePort` (`accept`) and `RouterPart`, and replaces 07a's `StubWakes` in `Node::start`. The types are 07a's so that 07b and 07c compile before 09.

```rust
pub struct WakeRequest { pub waker: Grantee, pub participant: String, pub entry: String, pub entry_version: Option<u32> /* Some from the API, None hosted */,
    pub payload: Value, pub key: KeySpec, pub origin: TraceParent, pub listener: Option<ChainEntry> }
pub enum TraceParent { Root, Stale(TokenOrigin), Token(TokenOrigin), Node { node_id: String, ctx: TraceContext, names: Vec<ChainEntry> } }
pub struct TokenOrigin { pub origin_node_id: String, pub trace_id: String, pub generation: String, pub hops: u32, pub chain: Vec<ChainKey>, pub presenter: String }
pub enum KeySpec { Explicit(String), Default { cause_id: String, listener_id: String, ordinal: u32 }, None }
pub struct WakeAccepted { pub wake_id: String, pub repeated: bool, pub trace_warning: Option<TraceWarning> }
pub enum WakeFinal { Acked, AckedError(String), AckTimeout, HoldExpired, ContractChanged, Revoked, ConnectionLost, LostInRestart, NotRunning }
```
Each wake's final outcome is reported once through `ctx.on_wake_final`. Default keys are stored in a separate key namespace (contract "Wake keys"), not as a string prefix.

**OwnerOps (10a; the one owner-facing list).** Each method calls the `Node` commands above; reads use `Node::snapshot`. `PeerInfo { uid: u32, pid: Option<i32>, exe: Option<PathBuf> }` lives in `bkbus-core::owner` (10a); 10b fills it from peer admission.

```rust
impl OwnerOps {
    pub async fn catalogue(&self, p: CatalogueParams) -> Result<Value, BusError>;
    pub fn guide(&self) -> Guide;
    pub async fn automation_check(&self, bundle: Bundle) -> CheckResult;
    pub async fn automation_test(&self, bundle: Bundle, input: DryRunInput, kv: Option<BTreeMap<String, Value>>) -> Result<DryRunResult, BusError>;
    pub async fn automation_propose(&self, p: ProposeParams, peer: &PeerInfo) -> Result<ProposeResult, BusError>;
    pub async fn automation_status(&self, id: &str) -> Result<AutomationStatus, BusError>;
    pub async fn automation_export(&self, id: &str) -> Result<AutomationExport, BusError>;
    pub async fn automation_disable(&self, id: &str) -> Result<(), BusError>;
    pub async fn pause(&self) -> Result<(), BusError>;
    // feature "dev-approval" only (fixture daemon and tests):
    pub async fn dev_requests(&self) -> Vec<DevRequest>;       // pairings and pairing conflicts (08b), consent and automation-group requests (07a), inert launch targets
    pub async fn dev_confirm_pairing(&self, pairing_id: &str, code: &str, approve: bool) -> Result<(), BusError>;
    pub async fn dev_decide(&self, d: DevDecision) -> Result<DevDecideResult, BusError>;   // contract "Approval binding"
    pub async fn dev_activate_action(&self, notification_id: &str, action_id: &str) -> Result<(), BusError>;
    pub async fn dev_inbox(&self) -> Vec<InboxEntry>;          // { notificationId, notifier, title, body?, actions, data?, state (incl. failed-action), error? }
    pub async fn dev_trace(&self, id: &str) -> Vec<TraceNodeInfo>;   // trace ID or any node ID in it; { id, kind, traceId, generation, causedBy?, hops, chain: [{grantee, listenerId}],
                                                               //   topic?, target?, presentedBy?, token?: valid|stale|forged|unverifiable, staleParent?, outcome? }
    pub async fn dev_resume(&self, what: Resume) -> Result<(), BusError>;  // Bus, Automation(id), Participant(id), Listener { grantee, listener_id }
}
pub struct DevRequest { pub id: String, pub kind: DevRequestKind /* Pairing | PairingConflict (informational) | Consent | AutomationGroup | LaunchTarget (not approvable) | Rename */, pub grantee: String,
    pub code: Option<String>, pub rows: Vec<DevRow> }
pub struct DevRow { pub index: usize, pub request: Request, pub fields: Option<Vec<String>>, pub shown: ShownHashes }
pub struct ShownHashes(pub Value);   // canonical object { granteeVersion, requestKey, fields?: {name: hash}, entryContract?, policy?, wakeShare? }
pub struct DevDecision { pub request_id: String, pub approve: bool, pub rows: Vec<DevRowDecision> /* every row the client decides; an automation group needs all its rows, else not-permitted */ }
pub struct DevRowDecision { pub index: usize, pub shown: ShownHashes }
pub struct DevDecideResult { pub applied: Vec<usize>, pub stale: Vec<usize> /* refreshed; nothing written for them */ }
```

**Test harnesses.** `bkbus_core::testing::TestNode` (07a, feature `testing`): in-memory store, `TestClock`, `FakeBackend` (programmable: per-module scripts of host calls and outcomes, and refusals), or a real pool with `with_pool`; `participant`, `automation`, `approve_all`, `clock().advance`, `hosted_wake`, `restart` (same store, new actor, **without** calling `shutdown`, to model a crash), `restart_graceful`. `TestNode` also has `node()`, `tick()`, `store()`, `on_disk(dir)` (whose `restart` reopens the store from disk, modelling a crash), `fail_next_commit()`, `seeded_session`, `seed_grant`, `recording_part`, `wakes_stub`, `proposal_origin(id)`, `activate_action` (07c), `with_wakes()` and `on_disk_with_wakes(dir)` (09: the real `Wakes` instead of `StubWakes`), and `TestClock::jump_wall(±Duration)`; test-only `Node` methods (feature `testing`): `revoke_grant`, `delete_automation`, `suspend_participant`, `set_grant_expiry`, `stop_actor`; `TestParticipant` has `session()`, `open_session()`, `reregister()`, `key_pkcs8()`. `bkbus_api::testing::TestClient` (08a, 08b; feature `testing`, which enables no `bkbus-core` feature): `connect`, `hello`, `pair_until_code`, `pair_confirm`, `call`, `next_notification`, `send_raw`, `is_closed`, `close_code`, and `FixedCreds`.

The router actor's command enum and state structs are 07a's; other units use only the types above and `RouterCtx`.

### Processes (08b, 10b, 11)

- `bkbusd [--home <dir>] [--data-dir <dir>] [--api-socket <path>] [--owner-socket <path>] [--worker-exe <path>] [--time-zone <IANA>]` (08b defines all but `--owner-socket`, which 10b adds). `bkbusd-fixture` takes the same flags plus the fixture-only `--token-ttl-ms <ms>` (sets `Limits::token_ttl_ms`, for 11's token-expiry test). `cargo xtask fixture-daemon` builds `bkbusd-fixture` and the fixture `bkbus` (the one with `dev` commands) into `target/fixture/bin/` and prints their paths as JSON. Both CLIs honour `BKBUS_OWNER_SOCKET`.
- `bkbus` talks only to the owner socket. The `dev` subcommands exist only in the fixture build of `bkbus`; they all call the single method `dev.decide` for approve and decline. Fixture-build commands: `bkbus dev requests | confirm-pairing <id> <code> [--decline] | approve <id> [--rows 0,2] | decline <id> [--rows …] | activate-action <nid> <aid> | inbox | trace <id> | resume [...]`. `approve`/`decline` first fetch the request and send back each row's `shown` value.
- Socket paths live in `bkbus_proto::paths` (08a creates it; 10b adds `owner_socket_path`), so `bkbus-cli` and both listeners share one rule. Three tiers: the spec path; if it does not fit `sun_path` (104 bytes with the NUL), the spec's fallback under `~/.bearingkind-bus/`; if that does not fit either, `/tmp/bkbus-<uid>/{api,owner}/…sock` (not in the spec; spec-gap row). Every directory from the chosen root down is checked with `lstat`: owned by the bus UID, mode 0700, no symlinks. Both listeners bind through `bkbus_api::peer::bind_unix`, which probes for a live endpoint before unlinking a stale socket, and admit peers through `bkbus_api::peer::Admission::new(Arc<dyn CredSource>).admit(&stream)` (`OsCreds` in production, `testing::FixedCreds` in tests), before any TLS or protocol byte.

## Cross-section contracts

**Approval binding (07a; #1).** `dev_requests` computes each row's `ShownHashes` from current state: grantee version (manifest content hash or automation content hash), request key, the view's fields and their field schema hashes, the entry contract (§10.1), the policy fields relevant to the capability (§6.5), and for `wake` the share this approval would record. `dev_decide` takes the rows the client decides together with the `ShownHashes` it received. The grant-writing transaction recomputes each row's value and compares canonical forms. A mismatching row writes nothing, is returned in `stale`, and the next `dev_requests` shows it again with the change. For an **automation group** (§9.6, one proposal), any stale row leaves the whole group inactive and writes nothing. Declining needs no hashes beyond the request key, but takes the same shape.

**Authorization (07b; #2).** `Router::authorize(caller, op) -> Result<Authorized, Denial>` (the `Op` and `Authorized { implicit, grant, version }` types are in 07b's Interfaces; `Op::Wake { participant, entry, entry_version, payload }`) is the only implementation of §11.5 steps 1–9, for every operation (publish trigger, delivery, wake, notify, action delivery). It owns the mode, policy, grant, contract and version checks. Step 9 (payload against the schema) is in it, so `Op` carries the payload. Callers:
- apply **step 0** before calling it: message and payload size limits and the **caller's own** rate limits (publish per participant, wake and notify per waker or notifier, KV per grantee, invocation budget);
- apply **step 10** after it succeeds: idempotency (wakes first), then **per-object** limits (publish per topic, `maxPerHour` and shares, hop and repetition, node budgets).
Masking happens once, at the end of `authorize`: if the caller neither owns the object nor holds any grant on it (suspended included), a denial from steps 3, 4, 6, 7 and 8 becomes `BusError::masked()`, which **replaces the whole public error**: code `not-granted`, a fixed message, no data. The real reason goes to the trace log. JSON-profile failures are intrinsic and are rejected at decoding (08a's frame decoder and the host-call decoder) with `invalid-payload` before step 0; schema failures happen at step 9. 09 and 07c never re-check steps 1–9 themselves.

**Contracts and versions (03, 04, 07a, 09; #8).** Every topic version stores its full `contract_hash` (gap #9) and every entry version its `EntryContract` and `contract_hash`. Registering an existing topic version with a different contract hash, or an entry contract change other than `ContractChange::Narrowing` without a new entry version, is `schema-version-conflict` (B.4 −32025; `immutable-version` is only for manifest labels, §5.4). The store reports `Conflict`; 07a maps the code. One function, `consent::contract_check(grant, current) -> Covered | Suspend`, is used by participant installs and automation activation alike. Entry installation, its version history and suspension of `wake` grants are 07a's (register); 07a calls `Wakes::on_contract_change` after commit-time state changes, and 09 fails or discards affected held and in-flight wakes.

**Identity and consent lifecycle (07a, 08b; #3).** A session's participant comes from its authenticated key (`open_session`). `register` rejects a manifest whose `id` differs from `Session::participant()` with `identity-mismatch` before any namespace derivation. The approved display name stays until the owner confirms a rename (`dev_requests` shows a rename row). When a topic or entry appears, 07a re-evaluates every pending request naming it, for any grantee, in the same transaction. Grant expiry is handled exactly like revocation (a timer in 07a): queued deliveries discarded (07b), held wakes discarded (09 via `on_grantee_blocked`), action records of revoked notify grants stop (07c), post-commit `grantsChanged` notifications sent. Re-approval writes a new grant revision.

**Actor work boundary (07a; #12).** Registration and proposals run in three steps: (1) in the actor, charge the submitted byte weight to the register or proposal window **before** decoding or expanding anything, and persist that charge even if validation later fails; (2) outside the actor, on a bounded preparation pool (2 concurrent), expand bundles, validate, compile schemas and, for proposals, compile code; (3) back in the actor, re-check everything preparation assumed (versions, names, limits) and commit in one transaction. Effects that leave the node (snapshot publication, notifications, worker retirement, cache eviction) are queued during the transaction and run only after it commits; a rolled-back transaction produces none. A bundle row is deleted only when no retained version references it.

**Worker authority (06, 07b; #6).** Queue entry → scheduler slot → `backend.invoke(req)` with only the listener `timeout`. When the worker is running and the module loaded, the pool calls `admit(invocation_id, ready_at)`. In that actor turn the router re-checks event expiry and eligibility (grant, active state, pause, breaker), then records in the invocation record the handler mode and the absolute `authority_until = ready_at + timeout` (capped by the event's expiry for dispatch), and returns the ticket. A refusal ends the invocation with `NotAdmitted`, which is not a listener failure. The supervisor sends `Invoke` with `remaining_ms` computed from `authority_until`, kills at `authority_until + kill_grace`, and forwards host calls only while `now < authority_until` on the worker that holds the invocation. The actor checks `now < authority_until` again in the turn that would accept the side effect, and refuses `act` when `!ticket.mode.may_act()`. Load failures: a module that fails to load at worker start ends with `LoadFailed`, and 07b suspends the listener (initial load) or counts a breaker failure (later loads), as §9.2 and §8.6 say.

**Trace contexts and tokens (07b, 07c; #9).** Internally a chain is `Vec<ChainKey>`; `ChainKey` = first 8 bytes of HMAC-SHA-256(trace key, grantee ‖ 0x00 ‖ listener ID). Repetition checks compare keys; the trace log stores the names next to each node it records. A token encrypts `{ origin_node_id, trace_id, generation, hops, chain, expires_at }` where `origin_node_id` is the **delivered wake's or action node's own ID**, so work started from it gets `caused_by = origin_node_id` and `hops = origin hops + 1`. 07c's `TraceState::resolve_token(token: Option<&str>, presenter: &str, now) -> (TraceParent, Option<TraceWarning>)` is the one path used by publish, wake and notify: it returns `TraceParent::Root` for no, forged or unverifiable tokens, `TraceParent::Stale(origin)` for an authentic but expired one (a new trace with a "stale parent" link in the trace log), and `TraceParent::Token(origin)` otherwise, recording each use with the presenting participant. Only a forged token (authentication fails under a key the bus holds) yields `TraceWarning::InvalidTraceToken`, which every result type carries. The token's wire form is unpadded base64url of key ID ‖ nonce ‖ ciphertext ‖ 16-byte tag, so flipping a byte of the tag is a forgery, not an unverifiable token. 07a defines the `TraceParent` data; 07b gives it meaning with `derive_child(effects, parent, listener)`, which takes the cause from the parent and enforces the hop limit; 07c adds the codec and `issue_token(origin_node_id, ctx, now)`.

**Wake keys (04, 09; #11, #21).** A wake key's scope is `(waker, participant/entry)` and its key is `KeyName::Explicit(String)` or `KeyName::Default { cause_id, listener_id, ordinal }`, stored in separate columns, so no explicit key is reserved. Each row records the `wake_id` it belongs to and a state: `Accepted`, `Held`, `Delivered`, `Finished` (final recorded, key kept), `Released`. Release always names the `wake_id` (`release_wake_key(scope, key, wake_id)`), so an older delivery's failure never frees a newer row. The state moves to `Delivered` in a committed transaction **before** the notification is handed to a connection; a crash after that commit keeps the key (the wake may have arrived). At start, `reconcile_wake_keys_at_start` releases `Accepted` and `Held` rows (never delivered) and moves `Delivered` ones to `Finished` (`LostInRestart`, key kept); no reconciliation depends on a graceful `shutdown`. Immediately before each send, 09 re-checks grant, contract, pause and expiry through `ctx.authorize` and the bound contract hash. The waker's result is returned only after the acceptance transaction commits.

**Action delivery (07c; #10, #21).** 07c owns delivery of notification actions, for API-posted and hosted notifications alike; 09 does not. A hosted action runs through 07b's scheduler (slots, admission, authority). An API-posted action goes to a connection of the **posting component key** that called `serve({ notificationActions: true })`, with a fresh attempt ID, an `ack` accepted only from that connection for that attempt, a 5 s timeout and re-offer to the next such connection within the record's lifetime, and pending state that survives restart and is re-offered at start. Every activation persists a stable execution ID, the per-wake intent and the outcome (`action_executions`), so a later rerun command can retry selectively; the operation-ordinal identity used for default keys is part of the execution record.

**Pairing (08b; #4).** One pairing per TLS connection, driven by a single state machine in `bkbus-core::pairing`; every pairing message is checked against the connection's active `pairingId`. Disconnect, expiry and the owner's decision are serialized through the actor: the **commit point** is one transaction that re-checks participant-ID uniqueness and the 30-day binding tombstone, writes the binding, and opens the session; `paired: true` is sent only after it. A disconnect observed before the commit withdraws the pairing; after the commit the binding stands and the component reconnects. At most 8 unpaired connections are live at once (§13.7). A binding conflict looks to the component exactly like a decline (same messages, same random delay), and is recorded for the owner (`dev_requests` shows it). The TypeScript SDK persists the tentative pin before sending `pairConfirm` (11).

## Conventions

- **Errors:** library crates return `BusError` at the bus boundary and their own `thiserror` enums inside. No `unwrap()` on input-derived data outside tests.
- **Time:** `std::time::Instant` (monotonic; does not advance during sleep on macOS) for deadlines, backoff and in-memory rate buckets. Hourly windows that must survive restarts are measured on 07a's `WindowClock` (spec-gaps.md #18): a persisted, non-decreasing millisecond clock that advances with monotonic time while the bus runs and starts at `max(wall ms, persisted high-water mark)`, so wall-clock jumps never re-admit or release entries while running. Wall clock (`time` crate, RFC 3339 with milliseconds and `Z`) only for `time`, `expiresAt` and record expiry (§8.5). Tests inject a `Clock` trait (`bkbus_core::clock::Clock { fn now(&self) -> Instant; fn wall(&self) -> OffsetDateTime }`) so rate windows and expiry are testable without sleeping.
- **Tests:** `cargo test -p <crate>` per crate; cross-crate behaviour in `crates/bkbus-core/tests/`. Test-only harnesses sit behind a `testing` cargo feature (`TestNode`, `TestClient`, `FakeBackend`). Every spec rule a task implements gets a test named after it, citing the section in a comment (`// §8.2 queue bound`). A limit test gives every other limit headroom, so it fails for the limit it names. Conformance fixtures live in `conformance/`, never inside a crate, and exist before their first consumer's test.
- **Commits:** one per task, message `<unit>: <what>`, for example `07b: authorization procedure steps 0-10`. No Co-Authored-By line.
- **Review:** at the end of each unit, Sol reviews `git diff <unit-start>..HEAD` in prompted mode with the unit file as the brief. Each finding is verified, fixed or declined with a reason in `m1-core-slice/reviews/<unit>-sol.md`, then the unit is closed.
- **Handoff:** `m1-core-slice/handoff.md` is the only live status file. At most 40 lines: the units done (commit range), anything a later unit must know that isn't in this plan, and open problems. Update it in the unit's last commit.
- **Spec gaps:** the known ones are in [`spec-gaps.md`](spec-gaps.md), each with the unit that hits it and its provisional choice. A gap marked "amendment needed" gets its amendment written at the start of that unit, before the code, and Sol reviews it with the unit. A new gap found while coding is handled the same way: stop, add a row, write the amendment proposal (`docs/amendments/README.md`) rather than deciding silently. Small implementation choices that don't change behaviour visible to participants or the owner are the implementer's to make; record them as rows too.
