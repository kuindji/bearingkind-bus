# 08. Local API: transport, handshake, pairing, `bkbusd`

> **For agentic workers:** implement task by task. Read `handoff.md`, `00-architecture.md` and this file. Spec references: §5.1, §5.3, §13.1, §13.3, §13.4, §13.7, Appendix B. Steps use checkboxes (`- [ ]`).

**Goal:** participants reach the bus over the Unix socket: mutually authenticated TLS 1.3 with pinned P-256 keys, WebSocket and JSON-RPC 2.0. An unpaired component pairs with commit-reveal and a pairing code that the owner confirms (dev path), and a paired component's requests are routed to its `Session`. `bkbusd` runs the node and this listener.

**Architecture:** `bkbus-api` owns the wire: socket listener, TLS, WebSocket, JSON-RPC framing, pairing cryptography, and the per-connection state machine (unpaired → paired session). `bkbus-core` owns the node identity, the pairing registry (owner queue, rate limits, declined-key memory, binding decisions, recording keys) and sessions. `bkbusd` composes them. A `testing` feature of `bkbus-api` provides a Rust test client used by sections 09–11.

**Tech stack:** rustls 0.23 (`aws-lc-rs`, TLS 1.3 only), rcgen 0.14, x509-parser, p256 0.14 (`pkcs8`, `spki`), tokio-tungstenite 0.30, data-encoding (base32), rand.

## Global constraints (from the spec, verbatim values)

- Socket: `~/Library/Application Support/bearingkind-bus-api/api.sock`; if that path does not fit in `sun_path` (104 bytes including the NUL), `~/.bearingkind-bus/api/api.sock`. Linux: `$XDG_RUNTIME_DIR/bearingkind-bus-api/api.sock`. Socket mode `0600`, in a directory of its own (`0700`) that contains nothing else (§13.1).
- Data dir `~/Library/Application Support/bearingkind-bus`, mode `0700` (§13.5).
- WebSocket path `/`. UTF-8 text frames only. No JSON-RPC batches. `hello` MUST be first. Ping every 30 s, close if no answer within 10 s. Message ≤ 8 MiB, larger closes the connection. Handshakes carrying an `Origin` header are rejected (§13.1).
- TLS 1.3 only, mutual. Self-signed certificates, P-256. Each side checks only the peer's SubjectPublicKeyInfo (§13.3).
- Exporter: label `EXPORTER-bearingkind-bus-pairing`, empty context, 32 bytes. Code = first 4 bytes of `SHA-256(E ‖ nonceB ‖ nonceC ‖ busSPKI ‖ componentSPKI)` as big-endian u32, mod 1 000 000, 6 digits with leading zeros (§13.3).
- Nonces are 32 bytes in standard padded base64. Commitment = `SHA-256(nonceC)`. Hashes are over raw bytes (§5.1).
- Unpaired connection: only `hello`, `pair`, `pairCommit`, `pairReveal`, `pairChallenge`, `pairConfirm`, each ≤ 16 KiB, in that order. Anything out of order closes the connection. One active `pair` per connection. Expiry 5 minutes. An unpaired connection that has not sent `pairReveal` within 10 s of its TLS handshake is closed (§5.1, §13.7).
- A decline, a binding conflict and a refused name all look the same to the component: `paired { approved: false }`, sent after a random delay of 20–60 s (§5.3). A declined key is not re-offered for 30 days (§5.1).
- Limits (§13.7): pending TLS handshakes on Unix sockets 32, closed if not completed within 2 s. Concurrent connections per participant 16. Connection attempts per participant 60/min. Pairing requests 5/hour per process (Unix socket) and 20/hour in total.
- Error objects (B.4): `error.code` = the integer; `error.data.code` = the string code. Standard JSON-RPC integers for parse error (-32700), invalid request (-32600), method not found (-32601), invalid params (-32602).

## Review focus

1. **A component that drops the connection mid-pairing.** The request must leave the owner queue at once (§5.1 "lives as long as its connection"), and a later `dev.confirmPairing` on it must fail. Test in Task 7.
2. **A JSON-profile violation inside a payload vs inside a protocol field.** Duplicate keys in `params.payload` are `invalid-payload` (-32020); duplicates in `params.topic`'s object level are invalid params (-32602). Test in Task 4.
3. **The owner confirms but the component never sends `pairConfirm`.** No key is recorded, and after 5 minutes the connection is closed. Test in Task 7.
4. **A reconnect presenting a paired key while that key's old connection is still open.** Both are sessions and count towards the 16-connection limit. The 17th is refused before `hello` completes (closed). Test in Task 8.
5. **`ack` racing a cancel.** A late `ack` returns `{}` and does nothing; it is never an error (B.2). Test in section 09; the API layer must pass an `ack` for an unknown ID through to the session and return `{}`. Test in Task 8.

---

### Task 1: Crate scaffolds, socket paths and peer checks

**Files:**
- Create: `crates/bkbus-api/Cargo.toml`, `crates/bkbus-api/src/lib.rs`, `crates/bkbus-api/src/paths.rs`, `crates/bkbus-api/src/peer.rs`
- Test: `crates/bkbus-api/tests/paths.rs`

**Interfaces:**
- Produces: `pub fn api_socket_path(home: &Path) -> PathBuf` (macOS rule with fallback; Linux: `$XDG_RUNTIME_DIR` rule, `#[cfg(target_os = "linux")]`); `pub fn prepare_socket_dir(socket: &Path) -> io::Result<()>` (creates the parent with `0700`, removes a stale socket file only if it is a socket); `pub fn data_dir(home: &Path) -> PathBuf`; `pub struct PeerCred { pub uid: u32, pub pid: Option<i32> }`; `pub fn peer_cred(stream: &tokio::net::UnixStream) -> io::Result<PeerCred>` (`getpeereid`, and `LOCAL_PEERPID` via `getsockopt(SOL_LOCAL, LOCAL_PEERPID)` on macOS).

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn socket_path_default() { // §13.1
    assert_eq!(api_socket_path(Path::new("/Users/a")),
        PathBuf::from("/Users/a/Library/Application Support/bearingkind-bus-api/api.sock")); }
#[test] fn socket_path_falls_back_when_too_long() { // §13.1 sun_path 104 bytes
    let home = format!("/Users/{}", "x".repeat(60));
    assert_eq!(api_socket_path(Path::new(&home)), Path::new(&home).join(".bearingkind-bus/api/api.sock")); }
#[test] fn socket_dir_is_0700() {
    let t = tempfile::tempdir().unwrap(); let s = t.path().join("api/api.sock");
    prepare_socket_dir(&s).unwrap();
    assert_eq!(std::fs::metadata(t.path().join("api")).unwrap().permissions().mode() & 0o777, 0o700); }
#[tokio::test] async fn peer_cred_reports_own_uid() {
    let (a, _b) = tokio::net::UnixStream::pair().unwrap();
    assert_eq!(peer_cred(&a).unwrap().uid, unsafe { libc::geteuid() }); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --test paths`. Expected: FAIL (crate items missing).
- [ ] **Step 3: Implement** the four functions above. The length rule counts `path.as_os_str().len() + 1 > 104`.
- [ ] **Step 4: Run** the same command. Expected: PASS.
- [ ] **Step 5: Commit** `08: api crate, socket paths, peer credentials`.

### Task 2: Node identity

07 Task 1 already creates the node key and node ID (`crates/bkbus-core/src/identity.rs`: `NodeIdentity { pub spki_der, pub node_id, pkcs8_der }`, `NodeIdentity::load_or_create(&Store)`, `fn pkcs8_der(&self) -> &[u8]`, `node_id_for`, `Node::identity()`; the PKCS#8 lives in 04's sealed meta key `node_key_pkcs8`). This task only checks what TLS needs from it, so that a later storage change can't break the API silently.

**Files:**
- Test: `crates/bkbus-api/tests/identity.rs`

**Interfaces:**
- Consumes: `NodeIdentity`, `node_id_for`, `Node::identity` (07, listed in 00).
- Produces: nothing new.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn node_id_format() { // §14.2: "n_" + lowercase base32 (no padding) of first 16 bytes of SHA-256(SPKI)
    let id = node_id_for(b"spki");
    let h = bkbus_json::sha256(b"spki");
    let expect = format!("n_{}", data_encoding::BASE32_NOPAD.encode(&h.0[..16]).to_lowercase());
    assert_eq!(id, expect); assert_eq!(id.len(), 2 + 26); }
#[test] fn identity_usable_for_tls() {
    let t = tempfile::tempdir().unwrap();
    let a = NodeIdentity::load_or_create(&open_store(t.path())).unwrap();
    let b = NodeIdentity::load_or_create(&open_store(t.path())).unwrap();
    assert_eq!(a.spki_der, b.spki_der); assert_eq!(a.node_id, b.node_id);
    assert!(p256::PublicKey::from_public_key_der(&a.spki_der).is_ok());
    assert!(p256::SecretKey::from_pkcs8_der(a.pkcs8_der()).is_ok()); }   // rcgen and rustls load this
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --test identity`. Expected: FAIL only if 07's identity differs from the above; fix it in 07's module, in this task.
- [ ] **Step 3: Implement** nothing else. The macOS storage plan later moves the secret to the keychain behind `load_or_create`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08: node identity checks for TLS`.

### Task 3: TLS configuration, SPKI pinning, exporter

**Files:**
- Create: `crates/bkbus-api/src/tls.rs`, `crates/bkbus-api/src/testing.rs` (behind `[features] testing = []`)
- Test: `crates/bkbus-api/tests/tls.rs`

**Interfaces:**
- Produces:
  - `pub fn self_signed_cert(pkcs8_der: &[u8]) -> Result<(CertificateDer<'static>, PrivateKeyDer<'static>)>` (rcgen, `PKCS_ECDSA_P256_SHA256`, any subject).
  - `pub fn server_config(node: &NodeIdentity) -> Arc<rustls::ServerConfig>`: TLS 1.3 only; client auth mandatory through `AnyP256ClientVerifier`, which accepts any self-signed end-entity certificate whose SPKI is EC P-256. The paired/unpaired decision happens after the handshake. It verifies the TLS 1.3 signature with `rustls::crypto::verify_tls13_signature` and offers only `ECDSA_NISTP256_SHA256`.
  - `pub fn client_config(pkcs8_der: &[u8], pin: Option<Vec<u8>>) -> Arc<rustls::ClientConfig>`: the `PinnedServerVerifier` accepts the server only when its SPKI equals `pin`. With `None` it accepts any P-256 key and records it for pairing.
  - `pub fn peer_spki(certs: &[CertificateDer]) -> Result<Vec<u8>>` (x509-parser, raw SPKI DER).
  - `pub fn exporter<C>(conn: &rustls::ConnectionCommon<C>) -> [u8; 32]`: label `b"EXPORTER-bearingkind-bus-pairing"`, context `Some(&[])`.
  - `testing::TestClient` (step 3 below).

- [ ] **Step 1: Write failing tests** (over `tokio::net::UnixStream::pair()` with `tokio-rustls`)

```rust
#[tokio::test] async fn mutual_tls_sees_both_keys_and_same_exporter() { // §13.3
    let (srv, cli) = handshake(node_key(), comp_key(), None).await.unwrap();
    assert_eq!(peer_spki(srv.peer_certificates().unwrap()).unwrap(), spki(&comp_key()));
    assert_eq!(peer_spki(cli.peer_certificates().unwrap()).unwrap(), spki(&node_key()));
    assert_eq!(exporter(&srv), exporter(&cli));
    assert_eq!(srv.protocol_version(), Some(rustls::ProtocolVersion::TLSv1_3)); }
#[tokio::test] async fn pinned_client_rejects_other_bus_key() {
    assert!(handshake(node_key(), comp_key(), Some(spki(&other_key()))).await.is_err()); }
#[tokio::test] async fn server_rejects_non_p256_client() { // Ed25519 client cert
    assert!(handshake_with_ed25519_client(node_key()).await.is_err()); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing --test tls`. Expected: FAIL.
- [ ] **Step 3: Implement** `tls.rs`. Then add `testing::TestClient::connect_tls(path: &Path, key_pkcs8: &[u8], pin: Option<Vec<u8>>) -> Result<TestClient>`, which stores `bus_spki` and `exporter`. The WebSocket and JSON-RPC parts are added in Task 5.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08: TLS 1.3 with SPKI pinning and exporter`.

### Task 4: JSON-RPC framing and error mapping

**Files:**
- Create: `crates/bkbus-api/src/rpc.rs`
- Test: `crates/bkbus-api/tests/rpc.rs`

**Interfaces:**
- Consumes: `bkbus_json::parse` (01). `JsonError { kind, path }` (01): `path` is the RFC 6901 pointer of the offending value. Also `ErrorCode::{as_str, rpc_code}` and `BusError` (03).
- Produces:
  - `pub enum Incoming { Request { id: Value, method: String, params: Value }, Notification { method: String, params: Value } }`
  - `pub fn decode(text: &str) -> Result<Incoming, RpcError>`
  - `pub enum RpcError { Parse, InvalidRequest, MethodNotFound, InvalidParams(String), Bus(BusError) }` with `fn to_json(&self, id: &Value) -> String`
  - `pub fn response_ok(id: &Value, result: &Value) -> String`
  - `pub fn notification(method: &str, params: &Value) -> String`
  - `pub fn payload_paths(method: &str) -> &'static [&'static str]`: the pointer prefixes whose content is participant data rather than protocol fields: `/params/payload` (publish, collect, pipe, wake), `/params/value` and `/params/expected` (kv.set, kv.compareAndSet), `/params/notification/data` (notify).

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn batch_rejected() { assert!(matches!(decode("[]"), Err(RpcError::InvalidRequest))); } // §13.1
#[test] fn parse_error() { assert!(matches!(decode("{"), Err(RpcError::Parse))); }
#[test] fn bus_error_shape() { // B.4
    let s = RpcError::Bus(BusError { code: ErrorCode::NotGranted, message: None, data: None }).to_json(&json!(7));
    assert_eq!(bkbus_json::parse(&s).unwrap(), json!({"jsonrpc":"2.0","id":7,
        "error":{"code":-32010,"message":"not-granted","data":{"code":"not-granted"}}})); }
#[test] fn rate_limited_keeps_retry_after() {
    let e = BusError { code: ErrorCode::RateLimited, message: None, data: Some(json!({"retryAfterMs": 250})) };
    let v = bkbus_json::parse(&RpcError::Bus(e).to_json(&json!(1))).unwrap();
    assert_eq!(v["error"]["data"], json!({"code":"rate-limited","retryAfterMs":250})); }
#[test] fn duplicate_key_in_payload_is_invalid_payload() { // Appendix B JSON profile
    let t = r#"{"jsonrpc":"2.0","id":1,"method":"publish","params":{"topic":"a.b/c","schemaVersion":1,"payload":{"x":1,"x":2}}}"#;
    match decode(t) { Err(RpcError::Bus(e)) => assert_eq!(e.code, ErrorCode::InvalidPayload), r => panic!("{r:?}") } }
#[test] fn duplicate_key_in_protocol_field_is_invalid_params() {
    let t = r#"{"jsonrpc":"2.0","id":1,"method":"publish","params":{"topic":"a","topic":"b","schemaVersion":1,"payload":{}}}"#;
    assert!(matches!(decode(t), Err(RpcError::InvalidParams(_)))); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --test rpc`. Expected: FAIL.
- [ ] **Step 3: Implement.** If `parse` fails with a syntax error, return `Parse`. If it fails with a profile violation whose `path` starts with one of `payload_paths(method)`, return `Bus(InvalidPayload)` (the method is read from a lenient pre-scan of the top-level `"method"` member). Any other profile violation is `InvalidParams`. On error the response `id` is the request's id if it could be read, otherwise `null`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08: JSON-RPC framing and B.4 error mapping`.

### Task 5: Listener, WebSocket and connection loop

**Files:**
- Create: `crates/bkbus-api/src/server.rs`, `crates/bkbus-api/src/conn.rs`
- Modify: `crates/bkbus-api/src/testing.rs` (WebSocket, `call`, `next_notification`)
- Test: `crates/bkbus-api/tests/server.rs`

**Interfaces:**
- Consumes: `Node::{identity, open_session}` (00). Produces `Node::is_paired(&self, spki: &[u8]) -> bool` (listed in 00).
- Produces:
  - `pub struct ApiConfig { pub socket: PathBuf, pub ping_interval: Duration /* 30 s */, pub pong_timeout: Duration /* 10 s */, pub handshake_timeout: Duration /* 2 s */, pub max_pending_handshakes: usize /* 32 */, pub reveal_timeout: Duration /* 10 s */, pub pairing_expiry: Duration /* 5 min */, pub decline_delay: (Duration, Duration) /* 20 s, 60 s */ }`, with `Default` holding the spec values. Tests shorten them.
  - `pub struct ApiServer`, with `ApiServer::start(node: Node, cfg: ApiConfig) -> Result<ApiServer>` and `ApiServer::shutdown(self)`.
  - `TestClient::{connect(path, key, pin) -> Result<TestClient>, call(&mut self, method: &str, params: Value) -> Result<Value, Value /* error object */>, next_notification(&mut self, timeout: Duration) -> Option<(String, Value)>, send_raw(&mut self, frame: Message), is_closed(&mut self) -> bool}`.

- [ ] **Step 1: Write failing tests** (start a `Node` on a temp dir, then `ApiServer` on a temp socket)

```rust
#[tokio::test] async fn hello_must_be_first() { // §13.1
    let mut c = client_unpaired().await;
    assert!(c.call("grants", json!({})).await.is_err()); assert!(c.is_closed().await); }
#[tokio::test] async fn hello_reports_paired_false_for_new_key() { // B.1
    let mut c = client_unpaired().await;
    assert_eq!(c.call("hello", json!({"versions":[1]})).await.unwrap(), json!({"version":1,"paired":false})); }
#[tokio::test] async fn unsupported_version() {
    let e = client_unpaired().await.call("hello", json!({"versions":[2]})).await.unwrap_err();
    assert_eq!(e["code"], -32001); }
#[tokio::test] async fn origin_header_rejected() { // §13.1
    assert_eq!(ws_handshake_status(&sock, Some("https://evil.example")).await, 403); }
#[tokio::test] async fn wrong_ws_path_rejected() { assert_eq!(ws_handshake_status_path(&sock, "/x").await, 404); }
#[tokio::test] async fn binary_frame_closes() {
    let mut c = client_unpaired().await; c.send_raw(Message::Binary(vec![1].into())).await; assert!(c.is_closed().await); }
#[tokio::test] async fn message_over_8_mib_closes() {
    let mut c = client_paired().await; c.send_raw(Message::Text("x".repeat(8 * 1024 * 1024 + 1).into())).await;
    assert!(c.is_closed().await); }
#[tokio::test] async fn pong_timeout_closes() { // ping 30 s / 10 s, shortened via ApiConfig
    let mut c = client_paired_no_pong(cfg_ping(50.ms(), 50.ms())).await; sleep(200.ms()).await; assert!(c.is_closed().await); }
#[tokio::test] async fn handshake_timeout_and_limit() { // §13.7: 32 pending, 2 s
    let idle: Vec<_> = (0..32).map(|_| raw_unix_connect(&sock)).collect();
    assert!(tls_connect(&sock).await.is_err());                   // 33rd waits/fails while 32 are pending
    sleep(cfg.handshake_timeout + 50.ms()).await; assert!(tls_connect(&sock).await.is_ok()); }
#[tokio::test] async fn foreign_uid_refused() { /* unit test of the uid check with an injected PeerCred */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing --test server`. Expected: FAIL.
- [ ] **Step 3: Implement.** `server.rs` binds the socket (`prepare_socket_dir`, then `bind`, then `chmod 0600`) and runs the accept loop:
  - check `peer_cred().uid == geteuid()`, else drop;
  - take a handshake permit from a semaphore of 32;
  - run the TLS accept and WebSocket accept (`accept_hdr_async`, whose callback rejects an `Origin` header with 403 and any path but `/` with 404) under one `handshake_timeout`, then release the permit.

  `conn.rs` is the per-connection task: a `tokio::select!` over incoming frames, session notifications, the ping timer and the pairing timers. Its state is `AwaitHello`, then `Unpaired(PairingState)` or `Paired(Session)`. WebSocket config: `max_message_size = max_frame_size = 8 MiB`. Exceeding it, sending a non-text frame, or an `Incoming::Notification` from the component all close the connection.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08: Unix-socket listener, WebSocket, connection loop`.

### Task 6: Pairing cryptography

**Files:**
- Create: `crates/bkbus-api/src/pairing.rs` (pure functions)
- Test: `crates/bkbus-api/tests/pairing_crypto.rs`

**Interfaces:**
- Produces:
  - `pub fn pairing_code(e: &[u8; 32], nonce_b: &[u8; 32], nonce_c: &[u8; 32], bus_spki: &[u8], comp_spki: &[u8]) -> String`
  - `pub fn commitment(nonce_c: &[u8; 32]) -> [u8; 32]`
  - `pub fn decode_nonce(b64: &str) -> Result<[u8; 32], RpcError>` (standard padded base64, exactly 32 bytes, else `InvalidParams`)

- [ ] **Step 1: Write failing tests** (vector computed independently with Python `hashlib`)

```rust
#[test] fn pairing_code_vector() { // §13.3
    assert_eq!(pairing_code(&[1; 32], &[2; 32], &[3; 32], b"bus-spki", b"component-spki"), "851070"); }
#[test] fn commitment_vector() { // §5.1 step 3
    assert_eq!(bkbus_json::b64::std_encode(&commitment(&[3; 32])), "ZIqlxXn7MPOK90TZfW7IQMepEnekmaDXgPPnMU7KCQs="); }
#[test] fn code_has_leading_zeros() { /* find inputs whose code < 100000 by search over nonce_b[0]; assert len == 6 */ }
#[test] fn nonce_must_be_32_bytes() { assert!(decode_nonce(&bkbus_json::b64::std_encode(&[0; 31])).is_err()); }
```

- [ ] **Step 2: Run.** Expected: FAIL. **Step 3: Implement.** **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08: pairing code and commitment`.

### Task 7: Pairing state machine (core registry and API flow)

**Files:**
- Create: `crates/bkbus-core/src/pairing.rs`
- Modify: `crates/bkbus-api/src/conn.rs` (unpaired states), `crates/bkbus-core/src/node.rs` (the pairing commands below)
- Test: `crates/bkbus-api/tests/pairing.rs`

**Interfaces:**
- Produces (additions to 00):
  - `pub struct PairingRequest { pub component_spki: Vec<u8>, pub participant_id: String, pub name: String, pub component: String, pub component_name: String, pub launch: Option<Launch>, pub peer_pid: Option<i32> }`
  - `Node::pairing_begin(&self, req: PairingRequest) -> Result<PairingHandle, BusError>`. It errors only for invalid params (`invalid-manifest` for a bad identifier or a `launch` from a non-primary component, §10.1), and for `rate-limited`: 5/hour per `peer_pid` and 20/hour in total, rolling windows.
  - `PairingHandle`:
    - `fn id(&self) -> &str`
    - `async fn revealed(&self, code: String)`: only now does the request enter the owner queue, with one owner notification, §5.1 step 5.
    - `async fn component_confirmed(&self)`
    - `async fn outcome(&self) -> PairingOutcome`, where `pub enum PairingOutcome { Approved, Declined }`.
    - Dropping the handle withdraws the request.
  - `Node::pending_pairings(&self) -> Vec<PendingPairing { pairing_id, participant_id, name, component, component_name, code, verified: false }>`, under `#[cfg(feature = "dev-approval")]`. Section 10's `OwnerOps::dev_requests` lists these as `kind: "pairing"` requests next to 07's.
  - `Node::confirm_pairing(&self, pairing_id: &str, code: &str, approve: bool) -> Result<(), BusError>`, under `#[cfg(feature = "dev-approval")]`. It fails if the code doesn't match. Section 10 exposes it as `OwnerOps::dev_confirm_pairing(pairing_id, code, approve)` and wires it as `dev.confirmPairing`.
- Behaviour decided in the registry, and invisible to the component until the outcome:
  - **Binding.** A `primary` pairing for a participant ID that isn't bound binds it to the key set `{key}`. A primary pairing for a bound ID (case-insensitive uniqueness, §5.3) whose key isn't in the set is a **conflict**.
  - **Joins.** A non-primary component of an unverified participant needs a join token, which is M2, so in the slice it is discarded and behaves like a conflict.
  - **Names.** A name resembling the bus or the system (`bearingkind-bus`, `System`, `macOS`, after case and confusable folding using `bkbus_manifest::sanitize_display` and a skeleton function) is refused like a conflict. A name colliding with another participant is accepted; the owner sets a display name later.
  - **Declined keys.** A key declined in the last 30 days is discarded silently.
  - A conflict, a refusal or a discard becomes `Declined` at once, while the API layer still applies the random 20–60 s delay. Approval records the key in the store (participant, component, key) in one transaction. It is reported only when both the owner and the component confirmations have arrived while the handle is alive.

- [ ] **Step 1: Write failing tests** (TestClient helper `pair_flow(&mut self, req) -> PairStep`; the owner side is called on the `Node` directly, as `let owner = node.clone();`, because 10's `OwnerOps` may not exist yet)

```rust
#[tokio::test] async fn happy_path_then_session() { // §5.1
    let mut c = client_unpaired().await; c.hello().await;
    let code = c.pair_until_code(pair_req("com.example.app", "primary")).await;   // pair, pairCommit, pairReveal; computes code
    assert_eq!(owner.pending_pairings().await[0].code, code);
    owner.confirm_pairing(&pid(&c), &code, true).await.unwrap();
    c.call("pairConfirm", json!({"pairingId": pid(&c)})).await.unwrap();
    assert_eq!(c.next_notification(1.s()).await.unwrap(), ("paired".into(), json!({"pairingId": pid(&c), "approved": true})));
    assert!(c.call("grants", json!({})).await.is_ok());                        // same connection is now a session
    let mut c2 = client_with_key(&c.key, Some(c.bus_spki.clone())).await;
    assert_eq!(c2.call("hello", json!({"versions":[1]})).await.unwrap()["paired"], true); }
#[tokio::test] async fn not_enqueued_before_reveal() { // §5.1 step 5
    c.call("pair", req).await.unwrap(); c.call("pairCommit", commit).await.unwrap();
    assert!(owner.pending_pairings().await.is_empty()); }
#[tokio::test] async fn wrong_reveal_closes_and_never_enqueues() {
    /* commit to nonce A, reveal nonce B */ assert!(c.is_closed().await); assert!(owner.pending_pairings().await.is_empty()); }
#[tokio::test] async fn out_of_order_closes() { /* pairCommit before pair */ assert!(c.is_closed().await); }
#[tokio::test] async fn pair_challenge_out_of_order_in_slice() { /* challengeRequired false; pairChallenge closes */ }
#[tokio::test] async fn unpaired_message_over_16_kib_closes() { /* pair with a 17 KiB name */ assert!(c.is_closed().await); }
#[tokio::test] async fn confirm_before_owner_waits_then_approves() { /* pairConfirm first, then owner; paired arrives */ }
#[tokio::test] async fn disconnect_withdraws_request() {
    let code = c.pair_until_code(req).await; drop(c); settle().await;
    assert!(owner.pending_pairings().await.is_empty());
    assert!(owner.confirm_pairing(&id, &code, true).await.is_err()); }
#[tokio::test] async fn expiry_closes_after_5_minutes() { /* cfg.pairing_expiry shortened; no key recorded */ }
#[tokio::test] async fn reveal_timeout_10_s() { /* hello + pair, then silence > cfg.reveal_timeout: closed */ }
#[tokio::test] async fn decline_looks_delayed_and_is_remembered() { // §5.1, §5.3
    owner.confirm_pairing(&id, &code, false).await.unwrap();
    let t = Instant::now(); let (m, p) = c.next_notification(5.s()).await.unwrap();
    assert_eq!((m.as_str(), &p["approved"]), ("paired", &json!(false))); assert!(t.elapsed() >= cfg.decline_delay.0);
    assert!(c.is_closed().await);
    let mut again = client_with_key(&key, None).await; again.hello().await; again.pair_until_code_or_close(req).await;
    assert!(owner.pending_pairings().await.is_empty()); }                       // not re-offered (30 days)
#[tokio::test] async fn binding_conflict_looks_like_decline() {
    /* pair com.example.app with key A (approved), then primary pair with key B: paired false after delay, owner queue empty */ }
#[tokio::test] async fn wrong_code_in_owner_confirmation_fails() {
    assert!(owner.confirm_pairing(&id, "000000", true).await.is_err()); }
#[tokio::test] async fn pairing_rate_limits() { // §13.7: 5/hour per process, 20/hour total
    for _ in 0..5 { assert!(begin_from_pid(1).await.is_ok()); }
    assert_eq!(begin_from_pid(1).await.unwrap_err().code, ErrorCode::RateLimited);
    for p in 2..17 { begin_from_pid(p).await.unwrap(); }                      // total now 20
    assert_eq!(begin_from_pid(99).await.unwrap_err().code, ErrorCode::RateLimited); }
#[tokio::test] async fn launch_from_non_primary_is_invalid_manifest() { // §10.1
    assert_eq!(pair_err(pair_req_with_launch("com.example.app", "cli")).await["code"], -32021); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing,bkbus-core/dev-approval --test pairing`. Expected: FAIL.
- [ ] **Step 3: Implement.** The registry is part of the router actor's state (07), with commands `PairingBegin`, `PairingRevealed`, `PairingConfirmComponent`, `PairingOwnerConfirm`, `PairingWithdraw`. `PairingHandle` holds a `watch::Receiver<Option<PairingOutcome>>`, and its `Drop` sends `PairingWithdraw`. Records persist through the store's participant/component repository (04); declined keys are kept by SPKI hash with an expiry. The state machine in `conn.rs` (each state accepts exactly one method; anything else closes the connection):
  1. `AwaitPair`. On `pair`: start the 5-minute expiry, then call `pairing_begin`. If that is rate-limited, return the error and close.
  2. `AwaitCommit`. Store the commitment, generate `nonceB` with `OsRng`, and return it.
  3. `AwaitReveal`. If `commitment(nonceC)` mismatches, close. Otherwise compute the code from `exporter(conn)`, call `revealed(code)`, and return `{challengeRequired: false}`.
  4. `AwaitConfirm`. On `pairConfirm`, call `component_confirmed()` and return `{}`. Then wait for the outcome. `Approved` sends `paired{approved:true}`, calls `node.open_session(spki, conn_info)` and switches to `Paired`. `Declined` sleeps a random duration in `decline_delay`, sends `paired{approved:false}`, and closes.

  The 10 s reveal timer is armed at TLS completion and disarmed by a valid `pairReveal`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08: Unix-socket pairing with commit-reveal and owner confirmation`.

### Task 8: Paired sessions: method routing, notifications, connection limits

**Files:**
- Create: `crates/bkbus-api/src/methods.rs`
- Modify: `crates/bkbus-api/src/conn.rs`
- Test: `crates/bkbus-api/tests/session.rs`

**Interfaces:**
- Consumes: `Session` (00). `ServerNotification` (07), which needs the variants `Wake(WakeParams)`, `Cancel { id: String }`, `GrantsChanged(GrantsResult)`, `Action(ActionParams)` and `Close { reason: String }`; `Close` is used when a key is retired (§5.3). `KvOp` (07): `Get{key}`, `Set{key,value}`, `Delete{key}`, `List{prefix,cursor,limit}`, `CompareAndSet{key,expected,value}`. `ConnInfo { pub conn_id: ConnId, pub component_key: Vec<u8>, pub transport: Transport, pub peer_pid: Option<i32> }` and `ConnId(pub u64)` (07): the `ApiServer` allocates `ConnId`s from a process-wide counter and sets `transport: Transport::UnixSocket`.
- Produces: `pub async fn route(session: &Session, method: &str, params: Value) -> Result<Value, RpcError>`. Params are deserialized into the proto structs (03); a serde error is `InvalidParams`. The method table:
  - `register`, `unregister`, `setEnabled`, `serve`, `publish`, `wake`, `notify`, `ack`, `kv.get`, `kv.set`, `kv.delete`, `kv.list`, `kv.compareAndSet`, `grants`, and `hello` (repeated `hello` is `InvalidRequest`) go to their `Session` methods.
  - `collect` and `pipe` return `Bus(PolicyForbids)` in the slice (00).
  - `issueJoinToken`, `launchChallenge`, and the pairing methods on a paired session return `Bus(NotPermitted)` with the message "not available in this build".
  - Anything else is `MethodNotFound`.
- Connection limits, enforced at `open_session` by core: 16 concurrent connections per participant (the 17th is closed with `Close`), and 60 connection attempts per minute per participant, counted when a paired key completes `hello`. Over that limit, the connection is closed after the `hello` error `rate-limited`.

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test] async fn grants_roundtrip() { assert!(paired().await.call("grants", json!({})).await.unwrap()["grants"].is_array()); }
#[tokio::test] async fn collect_refused_in_slice() {
    assert_eq!(paired().await.call("collect", json!({"topic":"a.b/c","schemaVersion":1,"payload":{},"strategy":"all"})).await.unwrap_err()["code"], -32011); }
#[tokio::test] async fn unknown_method() { assert_eq!(paired().await.call("nope", json!({})).await.unwrap_err()["code"], -32601); }
#[tokio::test] async fn bad_params() { assert_eq!(paired().await.call("publish", json!({"topic": 5})).await.unwrap_err()["code"], -32602); }
#[tokio::test] async fn late_ack_is_empty_object() { // B.2
    assert_eq!(paired().await.call("ack", json!({"id":"01UNKNOWN","outcome":"ok"})).await.unwrap(), json!({})); }
#[tokio::test] async fn grants_changed_is_forwarded() { /* node pushes GrantsChanged via owner dev approval; client receives "grantsChanged" */ }
#[tokio::test] async fn retired_key_closes_connection() { /* core sends Close: client is_closed */ }
#[tokio::test] async fn seventeenth_connection_refused() { // §13.7
    let cs = connect_n_paired(&key, 16).await; assert!(connect_paired(&key).await.is_closed().await); }
#[tokio::test] async fn sixty_one_attempts_per_minute_refused() { /* injected clock; 61st hello: -32030 then closed */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing,bkbus-core/dev-approval --test session`. Expected: FAIL.
- [ ] **Step 3: Implement** `route` and the notification forwarding (`ServerNotification`, then `rpc::notification(name, params)`, then a WebSocket text frame; `Close` closes the WebSocket with code 1008).
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08: session method routing, notifications, connection limits`.

### Task 9: `bkbusd`

**Files:**
- Create: `crates/bkbusd/Cargo.toml`, `crates/bkbusd/src/main.rs`
- Modify: `crates/bkbus-core/src/lib.rs` (`Node::shutdown`)
- Test: `crates/bkbusd/tests/daemon.rs`

**Interfaces:**
- Consumes: `Node::start`, `ApiServer::start`.
- Produces:
  - `Node::shutdown(&self) -> Result<()>`, an addition to 00: stop accepting work, discard queues, and record the number of undelivered events per listener in the trace log (§8.2). The recording itself belongs to 07; this task calls it.
  - The `bkbusd` command line: `bkbusd [--home <dir>] [--data-dir <dir>] [--api-socket <path>] [--worker-exe <path>] [--time-zone <IANA>]`. Defaults: `$HOME`, `data_dir(home)`, `api_socket_path(home)`, the `bkbus-worker` next to the `bkbusd` executable, and the system zone from `iana-time-zone`. Section 10 adds `--owner-socket`.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn daemon_creates_dirs_and_socket_then_stops_on_sigterm() {
    let home = tempfile::tempdir_in("/tmp").unwrap();          // short path, avoids the sun_path fallback
    let mut d = Command::new(env!("CARGO_BIN_EXE_bkbusd")).arg("--home").arg(home.path()).spawn().unwrap();
    let sock = home.path().join("Library/Application Support/bearingkind-bus-api/api.sock");
    wait_for(|| sock.exists(), 5.s());
    assert_eq!(mode(&sock) & 0o777, 0o600);
    assert_eq!(mode(&home.path().join("Library/Application Support/bearingkind-bus")) & 0o777, 0o700);
    kill(d.id(), SIGTERM); assert!(d.wait().unwrap().success()); assert!(!sock.exists()); }
#[tokio::test] async fn hello_against_running_daemon() { /* TestClient connects to the daemon's socket: paired false */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbusd`. Expected: FAIL.
- [ ] **Step 3: Implement** `main` with `clap`. Create the data dir with `0700`, start the node and the API server, wait for SIGTERM or SIGINT (`tokio::signal::unix`), call `ApiServer::shutdown`, then `Node::shutdown`, then remove the socket. Exit 0.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08: bkbusd daemon`.

---

## Section acceptance

- `cargo test -p bkbus-api --features testing,bkbus-core/dev-approval && cargo test -p bkbusd ` all pass (the identity checks run in `bkbus-api`).
- Manual check: `bkbusd --home /tmp/bk-h &`. The Rust test client (`cargo run -p bkbus-api --features testing --example pair -- /tmp/bk-h/...`) pairs, the owner confirms through the test hook, and `grants` returns `{grants:[],pending:[],listeners:[]}`.

## Sol review

- [ ] Run, in the background, from the repo root:

```bash
ART=<scratchpad>/sol-08; mkdir -p $ART; git diff <section-start>..HEAD > $ART/diff.patch
# prompt: "Review section 08 of docs/plans/m1-core-slice (brief: docs/plans/m1-core-slice/08-api.md) against
# docs/spec.md §5.1, §5.3, §13.1, §13.3, §13.7 and Appendix B. Diff: $ART/diff.patch. Focus: pairing order and
# timing leaks, TLS pinning, exporter use, error masking, limits. Report numbered findings with severity."
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o $ART/report.md - < $ART/prompt.md > $ART/log 2>&1
```

- [ ] Verify each finding, fix or decline it with a reason in `docs/plans/m1-core-slice/reviews/08-sol.md`, and commit `08: address Sol review`.

## Handoff

Update `handoff.md`:
- the commit range;
- that `bkbus-api` has the `testing` feature (`TestClient` with `connect`, `hello`, `pair_until_code`, `call` and `next_notification`) for 09–11;
- the 00 additions this section produced (`Node::is_paired`, `Node::shutdown`, `PairingRequest`/`PairingHandle`, `Node::{pending_pairings, confirm_pairing}`, `JsonError::path`) and any change to them;
- that 10 must add `--owner-socket` and the `dev.confirmPairing` method to `bkbusd`/`bkbus-owner`.
