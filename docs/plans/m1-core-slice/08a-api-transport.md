# 08a. Local API: transport

**Goal:** participants reach the bus over the Unix socket: peer admission by UID, mutually authenticated TLS 1.3 with pinned P-256 keys, WebSocket and JSON-RPC 2.0 with the B.4 error mapping. A paired key (seeded through 07a's `TestNode`) gets a session; an unpaired key gets `paired: false`. Pairing itself is 08b.

**Crates:** `crates/bkbus-api` (new), `crates/bkbus-core` (`Node::is_paired`, `Node::open_session` in `node.rs`).

**Spec:** §13.1, §13.3, §13.7 (pending handshakes, unpaired connections), §14.2, §11.5 (masking), Appendix B (JSON profile, B.1, B.4).

**Prerequisites:** 07c is merged (index). Read `handoff.md`, `00-architecture.md` (in particular "Router, Node and Session", "Processes", "Feature policy", and the contracts "Authorization" and "Identity and consent lifecycle") and this file. Note the unit's base commit with `git rev-parse HEAD`, for the review diff.

**Layering:** `bkbus-api` owns the wire: socket binding, peer admission, TLS, WebSocket, JSON-RPC framing and the per-connection task. 08b adds the pairing states of that task and the pairing state machine in `bkbus-core`.

**Tech stack:** rustls 0.23 (`aws-lc-rs`, TLS 1.3 only), tokio-rustls, rcgen 0.14, x509-parser, p256 0.14 (`pkcs8`, `spki`), tokio-tungstenite 0.30, rand (`OsRng`), libc.

**Features:** `bkbus-api` has `testing` (the `TestClient`, `ApiServer::start_with_creds`, `ApiServer::stats`, `testing::FixedCreds`). Its tests take `bkbus-core` with `testing` as a dev-dependency. `bkbus-api/testing` enables no `bkbus-core` feature. Nothing in this unit enables `dev-approval`.

## Global constraints (from the spec, verbatim values)

- Socket: `~/Library/Application Support/bearingkind-bus-api/api.sock`; if that path does not fit in `sun_path` (104 bytes including the NUL), `~/.bearingkind-bus/api/api.sock`; if neither fits, 00's short root `/tmp/bkbus-<uid>/api/api.sock` (not in the spec; spec-gap row). Socket mode `0600`, in a directory of its own that contains nothing else (§13.1). Linux (`$XDG_RUNTIME_DIR/bearingkind-bus-api/api.sock`) is M3 and only compiled here.
- Data dir `~/Library/Application Support/bearingkind-bus`, mode `0700` (§13.5).
- WebSocket path `/`. UTF-8 text frames only. No JSON-RPC batches. `hello` MUST be first. Ping every 30 s, close if no answer within 10 s. Message ≤ 8 MiB; larger closes the connection. Handshakes carrying an `Origin` header are rejected (§13.1).
- TLS 1.3 only, mutual, self-signed P-256 certificates. Each side checks only the peer's SubjectPublicKeyInfo (§13.3).
- Exporter: label `EXPORTER-bearingkind-bus-pairing`, empty context, 32 bytes. Code = first 4 bytes of `SHA-256(E ‖ nonceB ‖ nonceC ‖ busSPKI ‖ componentSPKI)` as a big-endian u32, mod 1 000 000, 6 digits with leading zeros (§13.3).
- Nonces are 32 bytes in standard padded base64. Commitment = `SHA-256(nonceC)`. Hashes are over raw bytes (§5.1, Appendix B "Encodings").
- Unpaired connection: only `hello`, `pair`, `pairCommit`, `pairReveal`, `pairChallenge`, `pairConfirm`, each ≤ 16 KiB, in that order. Anything out of order closes the connection; anything else fails with `not-paired`. One active `pair` per connection. Expiry 5 minutes. `paired { approved: true }` only after both confirmations arrive on the same live connection. A pairing request lives as long as its connection (§5.1).
- A decline, a binding conflict, a refused name and a discarded join all look the same to the component: `paired { approved: false }` after a random delay of 20–60 s. A binding conflict is shown to the owner as a conflict (§5.3). A declined key is not re-offered for 30 days (§5.1). After `unregister` the binding stays 30 days: only the same binding identity may pair under the ID (§5.4).
- Limits (§13.7): pending TLS handshakes on Unix sockets 32, closed if not completed within 2 s. Unpaired connections 8 (the 2 reserved for Owner UI windows do not apply to the Unix socket). An unpaired connection that has not sent `pairReveal` within 10 s of its TLS handshake is closed. Concurrent connections per participant 16. Connection attempts per participant 60/min (token bucket). Pairing requests 5/hour per process and 20/hour in total (rolling windows).
- Error objects (B.4): `error.code` = the integer; `error.data.code` = the string code. Parse error -32700, invalid request -32600, method not found -32601, invalid params -32602. A JSON-profile violation is `invalid-payload` inside participant data and invalid params in protocol fields (Appendix B).

The pairing constraints above are implemented in 08b; 08a only enforces the unpaired-connection cap, the reveal timer hook and the method whitelist for unpaired connections.

## Review focus

1. **Peer admission happens before TLS.** A foreign or unreadable peer credential never reaches the TLS or WebSocket upgrade, in the real accept loop. Test in Task 5.
2. **Stale sockets.** `bind_unix` never unlinks a live endpoint and refuses a squatted directory. Test in Task 1.
3. **Error mapping.** A masked denial is exactly `BusError::masked()` on the wire (code, message and data). A JSON-profile failure is rejected at decoding, before authorization, distinct from a schema failure. Test in Task 4 (08b Task 9 repeats it through sessions).

## Interfaces this unit produces (summary; 00 lists the shared ones)

- `bkbus_proto::paths` (re-exported as `bkbus_api::paths`): `api_socket_path(home)`, `api_socket_path_in(home, short_root)`, `data_dir(home)`, `fits_sun_path`. It lives in `bkbus-proto` so that `bkbus-cli`, which does not link `bkbus-api`, uses the same rule; 10b adds `owner_socket_path` there.
- `bkbus_api::peer` (the one peer admission path; 10b reuses it for the owner socket): `PeerCred`, `CredSource`, `OsCreds`, `Admission`, `Refused`, `bind_unix`; `testing::FixedCreds`.
- `bkbus_api::{tls, rpc, server}`: `ApiConfig`, `ApiServer`, the TLS and JSON-RPC functions below.
- `bkbus_api::testing::TestClient` (feature `testing`) for 09, 10b and 11.
- `bkbus_core::pairing`: `PairingRequest`, `PairingConn`, `PairingHandle`, `PairingFault`, `PairingEvent`, `PendingPairing`, `PairingConflict`, and `pairing::crypto::{pairing_code, commitment, decode_nonce}`.
- `Node::{pairing_begin, is_paired, pending_pairings, confirm_pairing, pairing_conflicts, open_session, shutdown}`.
- `conformance/vectors/pairing/transcript.json` (normative for 11).
- `bkbusd` with the 00 "Processes" flags except `--owner-socket` (10b).

---

Of these, 08a produces `bkbus_api::paths`, `bkbus_api::peer`, `bkbus_api::{tls, rpc, server}`, the WebSocket parts of `TestClient`, `Node::is_paired` and `Node::open_session`. The rest is 08b's.

---

### Task 1: Crate scaffold, socket paths, socket binding, peer admission

**Files:**
- Create: `crates/bkbus-api/Cargo.toml` (`[features] testing = []`), `crates/bkbus-api/src/lib.rs`, `crates/bkbus-proto/src/paths.rs` (plus `pub mod paths;` in `bkbus-proto/src/lib.rs`, and `pub use bkbus_proto::paths;` in `bkbus-api`), `crates/bkbus-api/src/peer.rs`, `crates/bkbus-api/src/testing.rs`
- Test: `crates/bkbus-proto/tests/paths.rs`, `crates/bkbus-api/tests/peer.rs`

**Interfaces (produces):**

```rust
// paths.rs
pub fn api_socket_path(home: &Path) -> PathBuf;               // api_socket_path_in(home, /tmp/bkbus-<uid>)
pub fn api_socket_path_in(home: &Path, short_root: &Path) -> PathBuf;
    // 1. <home>/Library/Application Support/bearingkind-bus-api/api.sock if it fits; 2. §13.1's <home>/.bearingkind-bus/api/api.sock
    // if it fits; 3. <short_root>/api/api.sock (00 "Processes"; spec-gap row "short socket fallback", shared with 10b's owner socket)
pub fn data_dir(home: &Path) -> PathBuf;
pub fn fits_sun_path(p: &Path) -> bool;                       // p.as_os_str().len() + 1 <= 104
// peer.rs
pub struct PeerCred { pub uid: u32, pub pid: Option<i32> }
pub trait CredSource: Send + Sync + 'static { fn peer_cred(&self, s: &tokio::net::UnixStream) -> io::Result<PeerCred>; }
pub struct OsCreds;                                          // getpeereid; pid via getsockopt(SOL_LOCAL, LOCAL_PEERPID) on macOS, SO_PEERCRED on Linux
pub enum Refused { ForeignUid(u32), Unavailable }
pub struct Admission { /* creds, own_uid = geteuid(), refusal counters */ }
impl Admission {
    pub fn new(creds: Arc<dyn CredSource>) -> Self;
    /// The one admission check. Callers run it on each accepted stream before reading or writing any byte,
    /// and drop the stream on Err.
    pub fn admit(&self, s: &tokio::net::UnixStream) -> Result<PeerCred, Refused>;
    pub fn refused(&self) -> (u64 /* foreign uid */, u64 /* unavailable */);
}
/// Prepares the directories and binds. Missing directories are created with 0700. The socket's parent must be a
/// real directory (not a symlink), owned by this UID, mode exactly 0700, holding nothing but this socket. Every
/// other ancestor this UID owns must be a real directory not writable by group or others; the first ancestor it
/// does not own (followed through links, as /tmp is on macOS) must be root-owned, and sticky if others may write it.
/// An existing path is unlinked only if it is a socket with no live endpoint (connect refused); a live endpoint
/// gives ErrorKind::AddrInUse and is left untouched; a non-socket is refused and left in place. chmod 0600 after bind.
pub fn bind_unix(path: &Path) -> io::Result<tokio::net::UnixListener>;
```

- [ ] **Step 1: Write failing tests**

```rust
// tests/paths.rs
#[test] fn socket_path_default() { // §13.1
    assert_eq!(api_socket_path(Path::new("/Users/a")),
        PathBuf::from("/Users/a/Library/Application Support/bearingkind-bus-api/api.sock")); }
#[test] fn spec_fallback_used_and_fits() { // §13.1 sun_path 104 bytes, with a home whose fallback really fits
    let home = PathBuf::from(format!("/Users/{}", "x".repeat(60)));          // default 124 bytes, fallback 97
    let p = api_socket_path(&home);
    assert_eq!(p, home.join(".bearingkind-bus/api/api.sock")); assert!(fits_sun_path(&p)); }
#[test] fn short_root_when_neither_fits() {
    let home = PathBuf::from(format!("/Users/{}", "x".repeat(80)));          // fallback 117 bytes
    assert_eq!(api_socket_path_in(&home, Path::new("/tmp/bkbus-501")), PathBuf::from("/tmp/bkbus-501/api/api.sock")); }
// tests/peer.rs (real sockets in a short temp dir: tempfile::Builder::new().prefix("bk").tempdir_in("/tmp"))
#[tokio::test] async fn spec_fallback_binds_and_accepts() {
    let t = short_tmp(); let home = t.path().join(pad_to(t.path(), 60));      // a real home of exactly 60 bytes
    std::fs::create_dir(&home).unwrap();
    let p = api_socket_path(&home); assert!(p.ends_with(".bearingkind-bus/api/api.sock"));
    let l = bind_unix(&p).unwrap(); let _c = tokio::net::UnixStream::connect(&p).await.unwrap(); l.accept().await.unwrap();
    assert_eq!(mode(&p) & 0o777, 0o600); assert_eq!(mode(p.parent().unwrap()) & 0o777, 0o700); }
#[tokio::test] async fn short_root_binds_and_accepts() {
    let t = short_tmp(); let home = t.path().join(pad_to(t.path(), 80)); std::fs::create_dir(&home).unwrap();
    let p = api_socket_path_in(&home, &t.path().join("r")); assert!(fits_sun_path(&p));   // never the real /tmp/bkbus-<uid>
    let l = bind_unix(&p).unwrap(); let _c = tokio::net::UnixStream::connect(&p).await.unwrap(); l.accept().await.unwrap(); }
#[tokio::test] async fn live_endpoint_is_not_unlinked() {
    let p = sock_in(short_tmp()); let live = bind_unix(&p).unwrap();
    assert_eq!(bind_unix(&p).unwrap_err().kind(), io::ErrorKind::AddrInUse);
    let _c = tokio::net::UnixStream::connect(&p).await.unwrap(); live.accept().await.unwrap(); }   // first listener still serves
#[tokio::test] async fn stale_socket_is_replaced() {
    let p = sock_in(short_tmp()); drop(bind_unix(&p).unwrap()); assert!(p.exists());    // the file stays after close
    let l = bind_unix(&p).unwrap(); let _c = tokio::net::UnixStream::connect(&p).await.unwrap(); l.accept().await.unwrap(); }
#[test] fn non_socket_is_refused_and_kept() {
    let p = sock_in(short_tmp()); mkdir_0700(p.parent()); std::fs::write(&p, b"x").unwrap();
    assert!(bind_unix(&p).is_err()); assert_eq!(std::fs::read(&p).unwrap(), b"x"); }
#[test] fn wrong_dir_mode_refused() { /* parent exists with 0755: error, no socket created */ }
#[test] fn symlinked_dir_refused() { /* parent is a symlink to a 0700 dir: error */ }
#[test] fn group_writable_ancestor_refused() { /* <tmp>/a is 0775 and ours, socket at <tmp>/a/b/api.sock: error */ }
#[test] fn extra_entry_in_dir_refused() { /* parent 0700 holding "other": error */ }
#[tokio::test] async fn admission_rules() {
    let (a, _b) = tokio::net::UnixStream::pair().unwrap();
    assert!(Admission::new(Arc::new(FixedCreds::uid(own_uid()))).admit(&a).is_ok());
    assert!(matches!(Admission::new(Arc::new(FixedCreds::uid(own_uid() + 1))).admit(&a), Err(Refused::ForeignUid(_))));
    assert!(matches!(Admission::new(Arc::new(FixedCreds::error())).admit(&a), Err(Refused::Unavailable))); }
#[tokio::test] async fn os_creds_report_own_uid_and_pid() {
    let (a, _b) = tokio::net::UnixStream::pair().unwrap();
    let c = OsCreds.peer_cred(&a).unwrap();
    assert_eq!(c.uid, unsafe { libc::geteuid() }); assert_eq!(c.pid, Some(std::process::id() as i32)); }
```

`FixedCreds` (a `CredSource` returning a fixed `PeerCred` or an error) lives in `bkbus_api::testing`, so 10b's accept-loop test uses the same one.

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing --test paths --test peer`. Expected: FAIL (items missing).
- [ ] **Step 3: Implement** `paths.rs`, `peer.rs` and `testing::FixedCreds`. `bind_unix` probes an existing socket with a blocking `std::os::unix::net::UnixStream::connect`: success means live (`AddrInUse`), `ECONNREFUSED` means stale (unlink), any other error is returned. Declare `pub mod paths; pub mod peer;` (and `#[cfg(feature = "testing")] pub mod testing;`) in `lib.rs` in this commit.
- [ ] **Step 4: Run** the same command. Expected: PASS.
- [ ] **Step 5: Commit** `08a: api crate, socket paths, bind_unix, peer admission`.

### Task 2: Node identity checks for TLS

07a creates the node key and node ID (`identity.rs`: `NodeIdentity { pub spki_der, pub node_id, pkcs8_der }`, `load_or_create(&Store)`, `pkcs8_der()`, `node_id_for`, `Node::identity()`; the PKCS#8 lives in 04's sealed meta key `node_key_pkcs8`). This task checks only what TLS needs from it, so that a later storage change can't break the API silently.

**Files:**
- Test: `crates/bkbus-api/tests/identity.rs`

**Interfaces:** consumes `NodeIdentity`, `node_id_for`, `Node::identity` (00). Produces nothing.

- [ ] **Step 1: Write the tests**

```rust
#[test] fn node_id_format() { // §14.2: "n_" + lowercase base32 (no padding) of the first 16 bytes of SHA-256(SPKI)
    let id = node_id_for(b"spki"); let h = bkbus_json::sha256(b"spki");
    assert_eq!(id, format!("n_{}", data_encoding::BASE32_NOPAD.encode(&h.0[..16]).to_lowercase())); assert_eq!(id.len(), 28); }
#[test] fn identity_usable_for_tls() {
    let t = tempfile::tempdir().unwrap();
    let a = NodeIdentity::load_or_create(&open_store(t.path())).unwrap();
    let b = NodeIdentity::load_or_create(&open_store(t.path())).unwrap();
    assert_eq!((a.spki_der.clone(), a.node_id.clone()), (b.spki_der, b.node_id));
    assert!(p256::PublicKey::from_public_key_der(&a.spki_der).is_ok());
    assert!(p256::SecretKey::from_pkcs8_der(a.pkcs8_der()).is_ok()); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --test identity`. Expected: PASS if 07a matches 00. If it fails, the fix belongs in 07a's `identity.rs`; make it in this task and say so in the commit message.
- [ ] **Step 3: Commit** `08a: node identity checks for TLS`.

### Task 3: TLS configuration, SPKI pinning, exporter

**Files:**
- Create: `crates/bkbus-api/src/tls.rs`
- Modify: `crates/bkbus-api/src/testing.rs` (feature `testing`, created in Task 1)
- Test: `crates/bkbus-api/tests/tls.rs`

**Interfaces (produces):**
- `pub fn self_signed_cert(pkcs8_der: &[u8]) -> Result<(CertificateDer<'static>, PrivateKeyDer<'static>)>` (rcgen, `PKCS_ECDSA_P256_SHA256`, any subject).
- `pub fn server_config(node: &NodeIdentity) -> Arc<rustls::ServerConfig>`: TLS 1.3 only; mandatory client auth through `AnyP256ClientVerifier`, which accepts any self-signed end-entity certificate whose SPKI is EC P-256, verifies the TLS 1.3 signature with `rustls::crypto::verify_tls13_signature`, and offers only `ECDSA_NISTP256_SHA256`. The paired or unpaired decision comes after the handshake.
- `pub fn client_config(pkcs8_der: &[u8], pin: Option<Vec<u8>>) -> Arc<rustls::ClientConfig>`: `PinnedServerVerifier` accepts the server only when its SPKI equals `pin`; with `None` it accepts any P-256 key.
- `pub fn peer_spki(certs: &[CertificateDer]) -> Result<Vec<u8>>` (x509-parser, raw SPKI DER).
- `pub fn exporter<C>(conn: &rustls::ConnectionCommon<C>) -> [u8; 32]`: label `b"EXPORTER-bearingkind-bus-pairing"`, context `Some(&[])`.
- `testing::TestClient::connect_tls(path: &Path, key_pkcs8: &[u8], pin: Option<Vec<u8>>) -> Result<TestClient>`, storing `bus_spki` and `exporter`.

- [ ] **Step 1: Write failing tests** (over `tokio::net::UnixStream::pair()` with tokio-rustls)

```rust
#[tokio::test] async fn mutual_tls_sees_both_keys_and_same_exporter() { // §13.3
    let (srv, cli) = handshake(node_key(), comp_key(), None).await.unwrap();
    assert_eq!(peer_spki(srv.peer_certificates().unwrap()).unwrap(), spki(&comp_key()));
    assert_eq!(peer_spki(cli.peer_certificates().unwrap()).unwrap(), spki(&node_key()));
    assert_eq!(exporter(&srv), exporter(&cli));
    assert_eq!(srv.protocol_version(), Some(rustls::ProtocolVersion::TLSv1_3)); }
#[tokio::test] async fn pinned_client_rejects_other_bus_key() {
    assert!(handshake(node_key(), comp_key(), Some(spki(&other_key()))).await.is_err()); }
#[tokio::test] async fn server_rejects_non_p256_client() { assert!(handshake_with_ed25519_client(node_key()).await.is_err()); }
#[tokio::test] async fn server_rejects_tls12_client() { assert!(handshake_tls12_only_client(node_key()).await.is_err()); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing --test tls`. Expected: FAIL.
- [ ] **Step 3: Implement** `tls.rs` and `TestClient::connect_tls`. WebSocket and JSON-RPC parts of `TestClient` come in Task 5.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08a: TLS 1.3 with SPKI pinning and exporter`.

### Task 4: JSON-RPC framing and error mapping

**Files:**
- Create: `crates/bkbus-api/src/rpc.rs`
- Test: `crates/bkbus-api/tests/rpc.rs`

**Interfaces:**
- Consumes: `bkbus_json::parse`, `JsonError { kind, path }` (01); `ErrorCode::{as_str, rpc_code}`, `BusError`, `BusError::masked()`, `From<BusError> for (i32, String, Value)` (03).
- Produces:
  - `pub enum Incoming { Request { id: Value, method: String, params: Value }, Notification { method: String, params: Value } }`
  - `pub fn decode(text: &str) -> Result<Incoming, RpcFailure>` where `pub struct RpcFailure { pub id: Value /* null if unreadable */, pub error: RpcError }`
  - `pub enum RpcError { Parse, InvalidRequest, MethodNotFound, InvalidParams(String), Bus(BusError) }` with `fn to_json(&self, id: &Value) -> String`
  - `pub fn response_ok(id: &Value, result: &Value) -> String`, `pub fn notification(method: &str, params: &Value) -> String`
  - `pub fn payload_paths(method: &str) -> &'static [&'static str]`: the pointer prefixes holding participant data: `/params/payload` (publish, collect, pipe, wake), `/params/value` and `/params/expected` (kv.set, kv.compareAndSet), `/params/notification/data` (notify), `/params/manifest` (register; Appendix B lists manifests among the texts whose profile failures are `invalid-payload`).

`RpcError::Bus(e).to_json` uses the triple from `From<BusError>` unchanged: `message` is `e.message` or the string code, and `data` is `{ "code": <string> }` merged with `e.data`. It adds nothing, so a masked error stays exactly `BusError::masked()` (00 contract "Authorization": masking replaces code, message and data).

**JSON-profile failures are rejected here, before step 0** (00 contract "Authorization"). A profile violation under a `payload_paths` prefix is `Bus(invalid-payload)` with the message `"payload breaks the JSON profile at <pointer>"`. Any other profile violation is `InvalidParams`. Schema failures are not decided here: they come from 07b's step 9 with the validator's message, so the two are distinguishable by where they arise and by message.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn batch_rejected() { assert!(matches!(decode("[]").unwrap_err().error, RpcError::InvalidRequest)); } // §13.1
#[test] fn parse_error() { assert!(matches!(decode("{").unwrap_err().error, RpcError::Parse)); }
#[test] fn missing_jsonrpc_is_invalid_request() { assert!(matches!(decode(r#"{"id":1,"method":"hello"}"#).unwrap_err().error, RpcError::InvalidRequest)); }
#[test] fn bus_error_shape() { // B.4
    let s = RpcError::Bus(BusError::new(ErrorCode::PolicyForbids, "view not grantable")).to_json(&json!(7));
    assert_eq!(bkbus_json::parse(&s).unwrap(), json!({"jsonrpc":"2.0","id":7,
        "error":{"code":-32011,"message":"view not grantable","data":{"code":"policy-forbids"}}})); }
#[test] fn masked_error_is_exactly_masked() { // §11.5, 00 "Authorization"
    let (code, msg, data) = BusError::masked().into();
    let v = bkbus_json::parse(&RpcError::Bus(BusError::masked()).to_json(&json!(1))).unwrap();
    assert_eq!(v["error"], json!({"code": code, "message": msg, "data": data}));
    assert_eq!(v["error"]["data"], json!({"code":"not-granted"})); }
#[test] fn rate_limited_keeps_retry_after() {
    let e = BusError { code: ErrorCode::RateLimited, message: None, data: Some(json!({"retryAfterMs": 250})) };
    let v = bkbus_json::parse(&RpcError::Bus(e).to_json(&json!(1))).unwrap();
    assert_eq!(v["error"]["data"], json!({"code":"rate-limited","retryAfterMs":250})); }
#[test] fn duplicate_key_in_payload_is_invalid_payload() { // Appendix B JSON profile
    let t = r#"{"jsonrpc":"2.0","id":1,"method":"publish","params":{"topic":"a.b/c","schemaVersion":1,"payload":{"x":1,"x":2}}}"#;
    let f = decode(t).unwrap_err(); assert_eq!(f.id, json!(1));
    match f.error { RpcError::Bus(e) => { assert_eq!(e.code, ErrorCode::InvalidPayload);
        assert!(e.message.unwrap().contains("JSON profile at /params/payload")); } r => panic!("{r:?}") } }
#[test] fn big_integer_in_kv_value_is_invalid_payload() {
    let t = r#"{"jsonrpc":"2.0","id":2,"method":"kv.set","params":{"key":"k","value":1e20}}"#;
    assert!(matches!(decode(t).unwrap_err().error, RpcError::Bus(e) if e.code == ErrorCode::InvalidPayload)); }
#[test] fn duplicate_key_in_protocol_field_is_invalid_params() {
    let t = r#"{"jsonrpc":"2.0","id":1,"method":"publish","params":{"topic":"a","topic":"b","schemaVersion":1,"payload":{}}}"#;
    assert!(matches!(decode(t).unwrap_err().error, RpcError::InvalidParams(_))); }
#[test] fn duplicate_key_in_manifest_is_invalid_payload() { /* register with {"manifest":{"id":"a","id":"b"}}: Bus(invalid-payload) */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --test rpc`. Expected: FAIL.
- [ ] **Step 3: Implement.** If `parse` fails with a syntax error, return `Parse`. On a profile violation, read `method` and `id` with a lenient pre-scan of the top-level members, then classify by `path` as above. On any error the response `id` is the request's id if it could be read, otherwise `null`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08a: JSON-RPC framing and B.4 error mapping`.

### Task 5: Listener, accept loop, WebSocket and connection loop

**Files:**
- Create: `crates/bkbus-api/src/server.rs`, `crates/bkbus-api/src/conn.rs`
- Modify: `crates/bkbus-api/src/testing.rs` (WebSocket, `connect`, `hello`, `call`, `next_notification`, `send_raw`, `is_closed`, `close_code`)
- Test: `crates/bkbus-api/tests/server.rs`

**Interfaces:**
- Consumes: `Node::identity` (00), `bkbus_core::testing::TestNode` (07a) for the node under test.
- Adds to `node.rs` (00 signatures): `Node::is_paired`, a lookup of an **active** component key through the store's read-only connection (`component_by_key(spki).is_some()`); and `Node::open_session`, a command over 07a's in-actor session opening (`session::open_in_actor(ctx, key_spki, conn)`, the function `TestNode::participant(...).session()` uses). 08b Task 9 adds its connection limits.
- Produces:
  - `pub struct ApiConfig { pub socket: PathBuf, pub ping_interval: Duration /* 30 s */, pub pong_timeout: Duration /* 10 s */, pub handshake_timeout: Duration /* 2 s */, pub max_pending_handshakes: usize /* 32 */, pub max_unpaired: usize /* 8 */, pub reveal_timeout: Duration /* 10 s */ }`, `Default` with the spec values; tests shorten them. Pairing expiry and the decline delay are the core's (08b Task 7), measured on the node's `Clock`.
  - `pub struct ApiServer`: `start(node: Node, cfg: ApiConfig) -> Result<ApiServer>` (uses `OsCreds`), `shutdown(self)`. With `testing`: `start_with_creds(node, cfg, creds: Arc<dyn CredSource>)` and `stats(&self) -> ServerStats { refused_foreign_uid, refused_unavailable, tls_started, unpaired_live }`.
  - `TestClient::{connect(path, key_pkcs8, pin) -> Result<TestClient>, hello(&mut self) -> Value, call(&mut self, method, params) -> Result<Value, Value /* error object */>, next_notification(&mut self, timeout) -> Option<(String, Value)>, send_raw(&mut self, Message), is_closed(&mut self) -> bool, close_code(&mut self) -> Option<u16>}` and the fields `key_pkcs8`, `bus_spki`, `exporter`.

The accept loop, in order:
1. Accept on the listener from `bind_unix` (Task 1), then `admission.admit(&stream)`. A refused peer is dropped before any byte is read or written, so `tls_started` does not move.
2. Take a pending-handshake permit with `try_acquire` from a semaphore of `max_pending_handshakes`; none free → drop the stream.
3. Under one `handshake_timeout`: increment `tls_started`, TLS accept, compute the exporter, WebSocket accept (`accept_hdr_async`: an `Origin` header → 403, a path other than `/` → 404; `max_message_size = max_frame_size = 8 MiB`). Release the permit.
4. If `!node.is_paired(spki)`, take an unpaired permit (`try_acquire` from a semaphore of `max_unpaired`); none free → close the WebSocket (1008, "too many unpaired connections"). The permit is held by the connection task until the connection closes or becomes a session.
5. Allocate a `ConnId` from a process-wide `AtomicU64` and spawn the connection task with `ConnInfo { conn_id, component_key: spki, transport: Transport::UnixSocket, peer_pid }` and the exporter.

`conn.rs` is the per-connection task: a `tokio::select!` over incoming frames, session notifications, pairing events, the ping timer and the reveal timer. States: `AwaitHello`, then `Unpaired(Option<PairingHandle>)` or `Paired(Session)`. A non-text frame, an over-size message, or an `Incoming::Notification` from the component closes the connection. In `AwaitHello`, any method but `hello` gets `InvalidRequest` and the connection closes. `hello` answers `unsupported-version` when `versions` lacks 1. For a paired key it calls `open_session` (08b Task 9 adds limits) and becomes `Paired`; for an unpaired key it answers `{version: 1, paired: false}` and becomes `Unpaired(None)`. 08b Task 8 fills in the unpaired states.

- [ ] **Step 1: Write failing tests** (a `TestNode` from 07a, then `ApiServer` on a socket in a short temp dir)

```rust
#[tokio::test] async fn hello_must_be_first() { // §13.1
    let mut c = client_unpaired().await;
    assert!(c.call("grants", json!({})).await.is_err()); assert!(c.is_closed().await); }
#[tokio::test] async fn hello_reports_paired_false_for_new_key() { // B.1
    assert_eq!(client_unpaired().await.call("hello", json!({"versions":[1]})).await.unwrap(), json!({"version":1,"paired":false})); }
#[tokio::test] async fn unsupported_version() {
    assert_eq!(client_unpaired().await.call("hello", json!({"versions":[2]})).await.unwrap_err()["code"], -32001); }
#[tokio::test] async fn origin_header_rejected() { assert_eq!(ws_handshake_status(&sock, Some("https://evil.example")).await, 403); } // §13.1
#[tokio::test] async fn wrong_ws_path_rejected() { assert_eq!(ws_handshake_status_path(&sock, "/x").await, 404); }
#[tokio::test] async fn binary_frame_closes() {
    let mut c = client_unpaired().await; c.send_raw(Message::Binary(vec![1].into())).await; assert!(c.is_closed().await); }
#[tokio::test] async fn message_over_8_mib_closes() { // §13.1; a paired client (helper from Task 8, enabled in that task)
    let mut c = client_paired(&tn).await; c.send_raw(Message::Text("x".repeat(8 * 1024 * 1024 + 1).into())).await;
    assert!(c.is_closed().await); }
#[tokio::test] async fn pong_timeout_closes() { // ping 30 s / 10 s, shortened
    let mut c = client_no_pong(cfg_ping(50.ms(), 50.ms())).await; sleep(200.ms()).await; assert!(c.is_closed().await); }
#[tokio::test] async fn pending_handshake_limit_and_timeout() { // §13.7: 32 pending, 2 s (shortened to 200 ms)
    let _idle: Vec<_> = (0..32).map(|_| raw_unix_connect(&sock)).collect();
    assert!(tls_connect(&sock).await.is_err());                              // 33rd dropped at once
    sleep(cfg.handshake_timeout + 100.ms()).await; assert!(tls_connect(&sock).await.is_ok()); }
#[tokio::test] async fn foreign_uid_never_reaches_tls() { // §13.1, through the real accept loop
    let srv = ApiServer::start_with_creds(tn.node(), cfg(), Arc::new(FixedCreds::uid(own_uid() + 1))).await.unwrap();
    assert!(raw_unix_connect_then_read(&sock).await.is_eof());               // closed before any server byte
    assert!(TestClient::connect_tls(&sock, &comp_key(), None).await.is_err());
    let s = srv.stats(); assert_eq!((s.refused_foreign_uid, s.tls_started), (2, 0)); }
#[tokio::test] async fn unavailable_credentials_never_reach_tls() {
    let srv = ApiServer::start_with_creds(tn.node(), cfg(), Arc::new(FixedCreds::error())).await.unwrap();
    assert!(TestClient::connect_tls(&sock, &comp_key(), None).await.is_err());
    let s = srv.stats(); assert_eq!((s.refused_unavailable, s.tls_started), (1, 0)); }
#[tokio::test] async fn own_uid_reaches_tls() { /* FixedCreds::uid(own_uid()): hello works; tls_started == 1 (control) */ }
#[tokio::test] async fn unpaired_connections_capped_at_8() { // §13.7
    let mut cs = Vec::new(); for _ in 0..8 { let mut c = client_unpaired().await; c.hello().await; cs.push(c); }
    let mut ninth = client_unpaired().await; assert!(ninth.is_closed().await); assert_eq!(ninth.close_code().await, Some(1008));
    let mut p = client_paired_key_seeded(&tn).await; assert_eq!(p.hello().await["paired"], true);   // paired keys are not counted
    drop(cs.pop()); settle().await;
    let mut again = client_unpaired().await; assert_eq!(again.hello().await["paired"], false); }   // a slot came free
```

`client_paired_key_seeded` uses a key seeded through `TestNode::participant` (07a, which binds a key directly), so this test does not depend on Task 8. Other limits have headroom: 10 handshakes (< 32), no `pair` sent (no pairing rate limit), one paired connection (< 16 per participant).

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing --test server`. Expected: FAIL. (`message_over_8_mib_closes` is `#[ignore]` until Task 8 provides `client_paired`; 08b Task 8 removes the `#[ignore]`.)
- [ ] **Step 3: Implement** `server.rs`, `conn.rs`, `Node::is_paired`, and the `TestClient` WebSocket parts.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08a: accept loop with peer admission, WebSocket, connection loop, unpaired cap`.


## Section acceptance

Runs only code that exists at the end of 08a. `message_over_8_mib_closes` stays `#[ignore]` until 08b Task 8.

```bash
cargo test -p bkbus-api --features testing
cargo clippy -p bkbus-api --all-targets --features testing -- -D warnings
```

## Sol review

Same command shape as 08b's (below in `08b-pairing-sessions.md`), with this file as the brief and the focus: peer credentials checked after TLS or not at all; stale-socket handling that could unlink a live endpoint; TLS pinning or exporter mistakes; error objects that leak more than `BusError::masked()`; JSON-profile failures that reach authorization; handshake and unpaired-connection limit bypasses. Record findings in `docs/plans/m1-core-slice/reviews/08a-sol.md`.

## Handoff

Update `handoff.md` in the unit's last commit: the commit range; `bkbus_api::peer::{Admission, bind_unix, CredSource, OsCreds}` and `testing::FixedCreds` (the peer admission path 08b and 10b reuse); the `TestClient` WebSocket API; any change made to 00's signatures in this unit.
