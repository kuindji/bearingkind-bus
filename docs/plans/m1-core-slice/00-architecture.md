# 00. Architecture and conventions

Every other section of this plan relies on this file. A section may add private items, but it must not change a name or signature defined here without updating this file in the same commit.

## Decisions

| Decision | Choice | Why |
|---|---|---|
| Implementation language | Rust for the core, the worker and the CLI. The macOS app shell (later plan) is SwiftUI and links the core through a C ABI. | Wasmtime is a Rust library. One core for macOS and Linux (M3). |
| Toolchain | Rust 1.97, pinned in `/rust-toolchain.toml` with target `wasm32-wasip2`; wasi-sdk 34 for `bkbus-jsrt`, at the path in `WASI_SDK` (the `xtask` fetches it into `.tools/` if unset) | Wasmtime 51 needs 1.97 (spike F10) |
| Async runtime | tokio 1 (multi-thread) | |
| Router concurrency | One **router actor** task owns all mutable node state and handles commands from an `mpsc` channel in order. Storage writes happen inside the command's handling, in one SQLite transaction. | The spec's atomicity rules (§9.5, §9.6, §11.5 "never sees a half-applied change") then hold by construction. |
| Storage | SQLite through `rusqlite` (bundled), WAL. One writer connection owned by the router actor, plus read-only connections for the owner CLI's catalogue reads. Payload-like columns pass through a `Sealer` trait; the slice ships `PlainSealer`, and the later macOS storage plan adds encryption and integrity. | |
| Wasm engine | Wasmtime 51 with `pulley64`, epoch interruption, and component pre-initialization with `wasmtime-wizer` 51 | spike |
| JavaScript engine | QuickJS-NG through rquickjs 0.15, built as the component `bkbus-jsrt`, pre-initialized, with a vendored patch for amendment 0001 (section 05) | spike F1–F4, amendment 0001 |
| TLS | rustls 0.23 with the `aws-lc-rs` provider, TLS 1.3 only, ECDSA P-256 self-signed certificates made with `rcgen`, custom verifiers that pin the peer's SubjectPublicKeyInfo, and the exporter from `export_keying_material` | §13.3 |
| WebSocket and JSON-RPC | `tokio-tungstenite` 0.30. JSON-RPC 2.0 is hand-rolled in `bkbus-api`: text frames, no batches. | §13.1 |
| Strict JSON | Own scanner in `bkbus-json` producing `serde_json::Value`; own RFC 8785 serializer | Appendix B JSON profile |
| Schema validation | Own validator for the §6.4 subset, with step metering; regexes with the `regex` crate (linear time) | §6.4 |
| Worker channel | `socketpair`, frames of a 4-byte little-endian length followed by a `postcard`-encoded message, at most 16 MiB per frame | §9.2 |
| Zip | `zip` 9, reading only: entries checked from the central directory before extracting | §9.5 |
| Trace tokens | XChaCha20-Poly1305 (`chacha20poly1305`). The key lives in the store for now; the macOS storage plan moves it to the keychain. | §12.2 |
| IDs | ULIDs (`ulid` 3) for event, wake, notification and invocation IDs; node ID as §14.2 | |

### Slice simplifications (each replaced by a later plan, never shipped in a release)

- **Owner approval.** The slice has no Owner UI. Approvals go through owner-socket methods named `dev.*`, compiled only with the cargo feature `dev-approval` (off by default; tests and fixtures turn it on). Each approves exactly the current state and writes the same records the Owner UI will write, with the hashes the screen would show. A release build without the feature has no way to approve anything, which is fail-closed. The macOS app plan replaces these with the consent screens of §11.3.
- **Participants pair over the Unix socket only** (§5.1: no enrollment window there) and are all **unverified**. The code comparison is confirmed on the owner side by `dev.confirmPairing`. Loopback TCP, enrollment windows, bus proof, installation binding and verified attributes come in a later plan.
- **No launches.** A participant has no launch target in the slice. Wakes go to a serving connection, are held for 60 s when the primary is connected but not serving, and otherwise fail with `not-running` (§10.2 step 2, last bullet).
- **Notifications** go to the inbox table only, with no OS notification. An action can be activated with `dev.activateAction`, which runs the real §10.4 path (action record consumed, new generation, handler invoked).
- **Storage** is unencrypted (`PlainSealer`), and the trace-token key is stored in the database.
- **Limits:** the slice implements payload, message, queue, slot (32 per node, 4 per grantee), rate (publish, invocations, KV, wakes with `maxPerHour` and shares, collect/pipe n/a), hop and repetition limits. The CPU-time budget, worker memory reservations and audit-log caps come later.
- **Schema versions:** as in M1, any schema change suspends every grant on the topic (no per-field carry-over, §20).
- Collect and pipe are M4/M5. In the slice the router refuses `collect` and `pipe` with `policy-forbids`, and the runtime still exports their handlers. Retries, rollback, key replacement, `bus/` topics and token-based joins are M2.

## Workspace layout

```
Cargo.toml                    workspace; members = crates/* except bkbus-jsrt
rust-toolchain.toml           1.97, targets = ["wasm32-wasip2"]
wit/bearingkind-bus/bus.wit   Appendix D.1, verbatim
wit/internal/js-load.wit      package bearingkind:bus-internal@0.1.0 (Appendix D.3 load interface)
crates/
  bkbus-json/        01  strict I-JSON, RFC 8785, hashes, encodings, ULID, Hash type
  bkbus-schema/      02  resource map, registration checks, metered validator, schema hashes, view schemas
  bkbus-proto/       03  serde types of Appendices A, B, C, E; ErrorCode; BusError
  bkbus-manifest/    03  manifest and automation-manifest validation, bundles, content hashes, display strings
  bkbus-store/       04  SQLite store and repositories
  bkbus-runtime/     05  Wasmtime host: compile, load, invoke; permitted imports; limits; deadlines
  bkbus-jsrt/        05  wasm32-wasip2 guest: the JavaScript runtime component (excluded from workspace build)
  bkbus-worker-proto/06  channel messages
  bkbus-worker/      06  worker binary (run and compile modes)
  bkbus-core/        06, 07, 09  supervisor, router actor, Node and Session API
  bkbus-api/         08, 09  Unix-socket listener, TLS, WebSocket, JSON-RPC, pairing
  bkbus-owner/       10  owner socket server
  bkbusd/            08  daemon binary
  bkbus-cli/         10  `bkbus` binary
xtask/               build helpers: `cargo xtask jsrt` (build, pre-initialize and precompile bkbus-jsrt), `cargo xtask sign` (sign worker with the team identity), `cargo xtask vectors`
sdk/typescript/      11  client SDK (npm package `@bearingkind/bus-client`, bun for tests)
conformance/
  vectors/json/      01  shared JSON-profile vectors (also used by the TS SDK)
  vectors/schema/    02  bundle: resource map and hash fixture (§6.4)
  fixtures/          03  §17.1 manifests, Appendix C.1, automations of §17.1 and §17.4 (JS and Rust)
  e2e/               11  end-to-end scripts
```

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
```

### bkbus-schema (02)

```rust
pub struct ResourceMap { /* bundle: URI -> schema Value */ }
impl ResourceMap {
    pub fn new() -> Self;
    pub fn insert(&mut self, uri: &str, schema: Value) -> Result<(), SchemaError>; // uri like "bundle:/schemas/task.json" or "bundle:/.manifest/topic/<n>/schema"
}
pub enum RootKind { Payload, Result, WakeEntry }               // Payload: the topic-root rule of §6.4; WakeEntry: same rule as Payload; Result: exempt
pub struct CompiledSchema;                                     // Clone + Send + Sync, cheap to share (Arc inside)
pub fn compile(map: &ResourceMap, root_uri: &str, kind: RootKind) -> Result<CompiledSchema, SchemaError>;
impl CompiledSchema {
    pub fn validate(&self, instance: &Value, meter: &mut StepMeter) -> Result<(), ValidationError>;
    pub fn hash(&self) -> Hash;                                // whole-schema hash, §6.5
    pub fn field_names(&self) -> Vec<String>;                  // top-level properties (Payload/WakeEntry roots)
    pub fn required(&self) -> Vec<String>;
    pub fn field_hashes(&self) -> BTreeMap<String, Hash>;      // §6.5 per-field hashes
    pub fn view(&self, fields: &[String]) -> Result<CompiledSchema, SchemaError>; // derived view schema, §6.4
    pub fn root_type(&self) -> Option<&str>;                   // after resolving a root $ref (collect strategy compatibility)
    pub fn export(&self) -> (String, BTreeMap<String, Value>); // Appendix E { root, resources }
}
pub struct StepMeter { pub remaining: u64 }                    // StepMeter::new(100_000) per instance (§6.4)
```

### bkbus-proto (03)

serde types, `#[serde(rename_all = "camelCase", deny_unknown_fields)]` where the spec rejects unknown fields: `Envelope`, `DeliveredEnvelope` (listener view: `trace: { traceId, hops }`, no signature), `TraceContext { trace_id, generation, caused_by, hops, chain: Vec<ChainEntry> }`, `Notification`, `NotificationAction`, `Manifest`, `AutomationManifest`, `TopicDeclaration`, `TopicPolicy` (with symbolic defaults), `ListenerDeclaration`, `Subscription`, `WakeEntry`, `Launch`, `Request`, `Pending`, `ListenerStatus`, `Grant`, every B.2/B.3 params and result struct (named `<Method>Params` / `<Method>Result`, for example `PublishParams`), and the Appendix E types (`Catalogue`, `DryRunInput`, `DryRunResult`, `AutomationStatus`, `CheckResult`, `ProposeResult`).

```rust
pub enum ErrorCode { UnsupportedVersion, NotPaired, IdentityMismatch, NotPermitted, NotGranted, PolicyForbids,
    InvalidPayload, InvalidManifest, InvalidBundle, ImmutableVersion, SchemaVersionConflict, TooLarge, RateLimited,
    Overloaded, HopLimit, KvQuotaExceeded, UnknownTopic, UnknownEntry, NotRunning, ParticipantDisabled, BusPaused }
impl ErrorCode { pub fn as_str(&self) -> &'static str; pub fn rpc_code(&self) -> i32; } // B.4 strings and integers
pub struct BusError { pub code: ErrorCode, pub message: Option<String>, pub data: Option<Value> } // data carries retryAfterMs etc.
```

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
    pub policy: EffectivePolicy, pub contract_hash: Hash }
pub struct ValidatedEntry { pub decl: WakeEntry, pub schema: CompiledSchema, pub contract: EntryContract }
pub struct ValidatedManifest { pub manifest: Manifest, pub bundle: Bundle, pub content_hash: Hash,
    pub topics: Vec<ValidatedTopic>, pub entries: Vec<ValidatedEntry> }
pub struct ValidatedAutomation { pub manifest: AutomationManifest, pub bundle: Bundle /* includes automation.json */,
    pub content_hash: Hash, pub topics: Vec<ValidatedTopic> }
pub fn validate_manifest(manifest_json: &Value, bundle: Bundle) -> Result<ValidatedManifest, BusError>;
pub fn validate_automation(bundle: Bundle) -> Result<ValidatedAutomation, BusError>;
pub fn sanitize_display(s: &str, max_chars: usize) -> String;  // §5.3: strip control and bidi formatting chars, cut
pub fn check_identifier(kind: IdKind, s: &str) -> Result<(), BusError>;  // §5.3 grammar
```

### bkbus-store (04)

`Store::open(path: &Path, sealer: Box<dyn Sealer>) -> Result<Store>`; `store.write(|tx: &mut WriteTx| -> Result<T>) -> Result<T>` (one SQLite transaction); `store.read(...)` likewise with `ReadTx`. Repository methods live on `WriteTx`/`ReadTx` and are defined in section 04. Section 07 is the only writer.

### bkbus-runtime (05)

```rust
pub struct Runtime;                                            // Clone; wraps a wasmtime::Engine (pulley64)
pub struct RuntimeConfig { pub max_memory_bytes: u64 /* 16 MiB total */, pub max_stack_bytes: usize, pub js_compile_fuel: u64 }
pub enum ModuleKind { Component, JavaScript }
pub struct HandlerSet { pub dispatch: bool, pub collect: bool, pub pipe: bool, pub action: bool }
pub struct CompiledModule { pub kind: ModuleKind, pub code: Vec<u8> /* cwasm, or postcard map path->bytecode */, pub handlers: HandlerSet, pub engine_build: String }
pub struct LoadedModule;                                       // InstancePre + indices, Send + Sync
pub enum Handler { Dispatch(DeliveredEnvelope), Action(NotificationAction) }   // collect/pipe added in M4/M5
pub enum InvocationOutcome { Ok, Error(String), Trap(String), Timeout }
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
    pub fn compile_component(&self, wasm: &[u8]) -> Result<CompiledModule, LoadError>;       // §9.2 limits, D.2 import check
    pub fn compile_js(&self, files: &BTreeMap<String, Vec<u8>>, entry: &str) -> Result<CompiledModule, LoadError>;
    pub fn load(&self, m: &CompiledModule) -> Result<LoadedModule, LoadError>;
    pub fn invoke(&self, m: &LoadedModule, h: Handler, deadline: Instant, act_allowed: bool, host: &mut dyn Host) -> InvocationOutcome;
}
```
`BusErrorWire { code: String, message: Option<String> }` and `ActCall`/`ActReply`/`LogLevel` are defined in `bkbus-worker-proto` (06), which `bkbus-runtime` depends on, so that host calls cross the channel unchanged.

### bkbus-core (06, 07, 09)

```rust
pub struct NodeConfig { pub data_dir: PathBuf, pub worker_exe: PathBuf, pub limits: Limits, pub time_zone: String }
pub struct Node;                                               // Clone; handle to the router actor
impl Node {
    pub async fn start(cfg: NodeConfig) -> Result<Node>;
    pub fn node_id(&self) -> &str;
    pub fn public_key_der(&self) -> &[u8];                     // node key SPKI (TLS identity), §14.2
    // pairing (08)
    pub async fn pairing_begin(&self, req: PairingRequest) -> Result<PairingHandle, BusError>;
    // participant sessions (08): one per authenticated connection
    pub async fn open_session(&self, key_spki: Vec<u8>, conn: ConnInfo) -> Result<Session, BusError>;
    pub fn owner(&self) -> OwnerOps;                           // 10
}
pub struct Session;                                            // a paired component's connection
impl Session {
    pub fn notifications(&mut self) -> mpsc::Receiver<ServerNotification>; // wake, cancel, grantsChanged, action
    pub async fn register(&self, p: RegisterParams) -> Result<RegisterResult, BusError>;
    pub async fn unregister(&self) -> Result<(), BusError>;
    pub async fn set_enabled(&self, enabled: bool) -> Result<(), BusError>;
    pub async fn serve(&self, p: ServeParams) -> Result<(), BusError>;
    pub async fn publish(&self, p: PublishParams) -> Result<PublishResult, BusError>;
    pub async fn wake(&self, p: WakeParams) -> Result<WakeResult, BusError>;
    pub async fn notify(&self, p: NotifyParams) -> Result<NotifyResult, BusError>;
    pub async fn ack(&self, p: AckParams) -> Result<(), BusError>;
    pub async fn kv(&self, op: KvOp) -> Result<Value, BusError>;
    pub async fn grants(&self) -> Result<GrantsResult, BusError>;
    pub async fn close(self);                                  // connection closed
}
pub struct OwnerOps;                                           // methods defined in 10; reads take a snapshot, changes go through the actor
```

The router actor's internal command enum, state structs and the supervisor's `WorkerPool` API are defined in sections 06 and 07; other sections use only the types above.

## Conventions

- **Errors:** library crates return `BusError` at the bus boundary and their own `thiserror` enums inside. No `unwrap()` on input-derived data outside tests.
- **Time:** `std::time::Instant` (monotonic; does not advance during sleep on macOS) for deadlines, backoff and rate windows. Wall clock (`time` crate, RFC 3339 with milliseconds and `Z`) only for `time`, `expiresAt` and record expiry (§8.5). Tests inject a `Clock` trait (`bkbus_core::clock::Clock { fn now(&self) -> Instant; fn wall(&self) -> OffsetDateTime }`) so rate windows and expiry are testable without sleeping.
- **Tests:** `cargo test -p <crate>` per crate; cross-crate behaviour in `crates/bkbus-core/tests/`. Every spec rule a task implements gets a test named after it, citing the section in a comment (`// §8.2 queue bound`). Conformance fixtures live in `conformance/`, never inside a crate.
- **Commits:** one per task, message `<section>: <what>`, for example `07: authorization procedure steps 0-10`. No Co-Authored-By line.
- **Review:** at the end of each section, Sol reviews `git diff <section-start>..HEAD` in prompted mode with the section file as the brief. Each finding is verified, fixed or declined with a reason in `m1-core-slice/reviews/<NN>-sol.md`, then the section is closed.
- **Handoff:** `m1-core-slice/handoff.md` is the only live status file. At most 40 lines: the sections done (commit range), anything a later section must know that isn't in this plan, and open problems. Update it in the section's last commit.
- **Spec gaps:** if the code needs a decision the spec doesn't make, or contradicts it, stop and write an amendment proposal (`docs/amendments/README.md`) rather than deciding silently. Small implementation choices that don't change behaviour visible to participants or the owner are the implementer's to make.
