# 10b. Owner socket, `bkbus` CLI and fixture daemon

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:executing-plans to implement this unit task by task. Read `handoff.md`, `00-architecture.md` and this file first. Steps use checkboxes (`- [ ]`).

**Goal:** the owner channel's transport and its clients, composed from 10a's `OwnerOps`:
- `bkbus-owner`: a Unix-socket server carrying JSON-RPC 2.0 over WebSocket without TLS, admitting only the owner's UID through 08a's peer admission path, with a closed request envelope for every method;
- `--owner-socket` on production `bkbusd`, with a compile-time refusal of `dev-approval`;
- `bkbus` (crate `bkbus-cli`), which reads every local input itself and prints JSON for every command;
- the fixture daemon `bkbusd-fixture` and the fixture `bkbus` with `dev` commands, in their own Cargo workspace, built by `cargo xtask fixture-daemon`;
- the release check against production `bkbusd` with a raw owner-socket client.

**Architecture:** `bkbus-owner` is transport only: listener, admission, WebSocket, envelope decoding into a typed request, dispatch to `OwnerOps`. All logic is 10a's. `bkbus-cli` is a library (`run(args) -> ExitCode`) plus a thin `main.rs`, so the fixture workspace can build a second `bkbus` binary with the `dev` subcommand. Production crates never see `dev-approval` in a main-workspace build (00).

**Crates:** `bkbus-owner`, `bkbus-cli`, `bkbusd` (modify), `crates/bkbusd-fixture/` (own workspace), `xtask` (`fixture-daemon`, `release-check`), `bkbus-core::owner::dev` (10a's `dev_confirm_pairing` stub), `bkbus-proto` (`paths::OWNER` and `paths::owner_socket_path`, and the two `dev-approval` params types of `owner`), `conformance/vectors/paths/socket-paths.json` (owner tier cases and owner `dirCases` appended).

**Tech stack:** tokio, tokio-tungstenite 0.30, clap 4 (derive), serde_json, `assert_cmd` (tests), `libc` (`proc_pidpath` on macOS); no TLS on this socket.

**Spec:** §13.2, §13.6, §13.7 (WebSocket message 8 MiB), §9.6, §4.3, Appendix B.4, Appendix E, §17.4. Amendments: none new. 10b implements 10a Task 0's owner-channel amendment (gaps #28 and #59) and 08a Task 0's socket-path amendment (gap #48).

**Prerequisites:** 08a (`bkbus_proto::paths`, peer admission, `bind_unix`, `TestClient`), 08b (pairing commands, `bkbusd` and its `DEV_APPROVAL` assertion), 09 (real wake delivery, for the §17.4 flow) and 10a merged. Note the unit's base commit with `git rev-parse HEAD`, for the review diff.

## Global constraints

- **Socket path** (§13.6, 00 "Processes"). `bkbus_proto::paths::owner_socket_path(home, uid)` is `socket_path(&OWNER, home, &short_root(uid))`, 08a's tier function with the owner names, nothing else; it returns 08a's `SocketPath { path, tier, own_dirs }`. Tier 1 `<home>/Library/Application Support/bearingkind-bus-owner/owner.sock`, tier 2 `<home>/.bearingkind-bus/owner/owner.sock`, tier 3 `/tmp/bkbus-<uid>/owner/owner.sock` (gap #48), chosen by length as 00 says. The owner tiers' own directories: tier 1 `bearingkind-bus-owner/`; tier 2 `.bearingkind-bus/` and `owner/`; tier 3 `bkbus-<uid>/` and `owner/`. The owner names are longer than the API's, so the owner socket can fall to a later tier than the API socket for the same home (tier 1 up to a 42-byte home, tier 2 up to 69, against 46 and 73 for the API). An explicit path (`--owner-socket`, `BKBUS_OWNER_SOCKET`, `--socket`) is `SocketPath::explicit(path)`: its parent is the one own directory, which the caller creates `0700`. Linux: `$XDG_RUNTIME_DIR/bearingkind-bus-owner/owner.sock`, compiled only (M3).
- **Socket directories:** 00's directory policy, through 08a's one function. The server binds through `bkbus_api::peer::bind_unix(&sp)`, which runs `check_socket_dirs(&sp, DirMode::Create)`; the CLI runs `check_socket_dirs(&sp, DirMode::Verify)` before connecting. 10b adds no directory rule and no directory code of its own: ancestors are checked by `lstat` from `/` before anything is created, and no symlink is accepted but the root-owned system aliases (round 3 #13).
- **Admission.** Every accepted stream goes through 08a's admission path (`bkbus_api::peer`) before any byte is read: a peer whose UID is not the bus's UID, or whose credentials cannot be read, is closed before the WebSocket handshake. A handshake with an `Origin` header gets 403 (as §13.1 does for the API).
- **The bus never accepts a file-system path** (§13.6). Bundles travel as `FilesParam` (bundle-relative keys, base64 values); events, actions and KV as JSON values. The CLI reads every local file and sends only contents.
- **Messages:** at most `WS_MESSAGE_BYTES` (8 388 608 bytes) per WebSocket message, as §13.7 sets for WebSocket. The server closes a larger one (close code 1009). The CLI refuses to send a request whose encoded text exceeds the limit (Task 4, gap #59).
- **Envelope:** a request is exactly `{ "jsonrpc": "2.0", "id": <number|string>, "method": <string>, "params"?: <object> }`. Any other member, a missing `id` (notifications are not accepted on this socket), an array (batch) or a non-object is `-32600`. Text that breaks the JSON profile is `-32700`. Params that fail their closed type are `-32602`. A `BusError` maps to `{ code: rpc_code, message, data: { code: as_str, ...data } }` (B.4).
- **CLI output:** every command prints exactly one JSON value on stdout, compact by default and pretty with `--pretty`, and exits 0 on success. On failure it prints `{ "error": { "code", "message" } }` and exits 1. Bad usage exits 2.
- **Dev methods** (`dev.*`) exist only when `bkbus-owner` is built with `dev-approval`, which only the fixture workspace enables. Without it the method is unknown (`-32601`). The names are fixture contract and never go into Appendix E (00, gap #28).

## Review focus

1. **Admission wiring.** The real accept loop must call 08a's admission path; a predicate tested alone proves nothing. Tests inject foreign and unreadable credentials into the real loop and assert the upgrade is never reached. Task 1.
2. **A path smuggled in place of content,** at any nesting level of any method, or a local filename from the CLI reaching the request. Tasks 2 and 4.
3. **Stale socket handling.** A live owner socket is never unlinked; a dead one is replaced; a non-socket file is refused. Task 1.
4. **Release builds.** Production `bkbusd` must not compile with `dev-approval`, and a raw same-UID client must find no `dev.*` method and be unable to change a pending approval. Task 6.
5. **Shown values round trip.** `bkbus dev approve|decline` sends back exactly the `shown` values it fetched; a target change between listing and deciding is reported stale and writes nothing. Tasks 3 and 5.

---

## Interfaces

**Consumes:**
- 10a: `OwnerOps` (every method), `PeerInfo`, `owner::draft_bundle` (07a's `decode_files` plus `Bundle::from_files`), the non-dev types of `bkbus_proto::owner`, and the owner-channel amendment (Task 0). 07a: `bkbus_core::DEV_APPROVAL`, the `dev-approval` types of `bkbus_proto::owner` (`DevRequest`, `DevRow`, `RowState`, `ShownHashes`, `DevDecision`, `DevRowDecision`, `DevDecideResult`, `Resume`; 00 "Owner wire types") and the wire fixture `conformance/fixtures/owner/dev-wire.json`; `Node::dev_requests` is the one merge point of dev requests, pairing rows included. 07c: `InboxEntry`, `TraceNodeInfo`.
- 08a: `bkbus_proto::paths` (`SocketNames`, `API`, `Tier`, `SocketPath { path, tier, own_dirs }` with `SocketPath::explicit`, the tier function `socket_path(&SocketNames, home, short_root)`, `short_root(uid)`, `api_socket_path(home, uid)`, `fits_sun_path`, `DirMode`, `check_socket_dirs(&SocketPath, DirMode)`; 10b adds `OWNER` and `owner_socket_path` next to them) and the shared vector `conformance/vectors/paths/socket-paths.json` in 08a's format; `bkbus_api::peer::{bind_unix, Admission, CredSource, OsCreds, PeerCred, Refused}` and `bkbus_api::testing::FixedCreds`, the one admission path (10b adds no second one): `bind_unix(&SocketPath)` runs `check_socket_dirs(.., Create)`, probes an existing socket (live → `AddrInUse`, refused → unlink; a non-socket → error), binds and sets `0600`; `Admission::new(Arc<dyn CredSource>).admit(&stream)` refuses a foreign UID (`Refused::ForeignUid`) and unreadable credentials (`Refused::Unavailable`). `bkbus_api::testing::TestClient`.
- 08b: `Node::confirm_pairing` (under `testing` or `dev-approval`), its pairing and conflict rows in `Node::dev_requests` (`ext(08b)`), the `bkbusd` command line and its `bkbus_core::DEV_APPROVAL` assertion (08b Task 10).
- 06: the signed worker from `cargo xtask sign` (`target/worker/bkbus-worker`); every daemon test passes it as `--worker-exe`.
- 09: real wake delivery to a serving `TestClient` session.

**Produces:**

```rust
// bkbus_proto::paths (08a creates the module; bkbus-cli depends only on bkbus-proto, 00)
pub const OWNER: SocketNames = SocketNames { spec_dir: "bearingkind-bus-owner", sub: "owner", file: "owner.sock" };
pub fn owner_socket_path(home: &Path, uid: u32) -> SocketPath;        // socket_path(&OWNER, home, &short_root(uid)); tests call socket_path
                                                                      // with an injected short root
// bkbus_proto::owner, #[cfg(feature = "dev-approval")], camelCase, deny_unknown_fields (fixture contract, never Appendix E)
pub struct DevConfirmPairingParams { pub pairing_id: String, pub code: String, pub approve: bool, pub local_name: Option<String> }  // `--local-name` (08b's shown-name collision)
pub struct DevActivateActionParams { pub notification_id: String, pub action_id: String }
// bkbus_owner
pub const DEV_APPROVAL: bool = cfg!(feature = "dev-approval");
pub const METHODS: &[&str];                                           // every method name this build serves
pub async fn serve(node: Node, sp: SocketPath) -> Result<OwnerServer, OwnerError>;          // bind_unix(&sp) + Admission::new(OsCreds)
pub async fn serve_with(node: Node, listener: UnixListener, admission: Admission) -> OwnerServer;  // tests inject credentials
impl OwnerServer { pub async fn shutdown(self); pub fn upgrades(&self) -> u64; pub fn last_peer(&self) -> Option<PeerInfo>; }
// upgrades: handshakes that reached accept_hdr_async; last_peer: the PeerInfo the accept loop built for the most recent admitted
// connection (a field-by-field copy of the value its connection task holds and Task 2's dispatch hands to OwnerOps)
pub fn decode(method: &str, params: Option<Value>) -> Result<OwnerRequest, RpcError>;      // closed types, one variant per method
// bkbus_cli
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode;
```

Method table (owner presence per §13.2; the non-dev names and their contract are 10a Task 0's amendment, gap #28):

| Method | Params → Result | Owner presence |
|---|---|---|
| `catalogue` | `CatalogueParams` → `Catalogue` or `CatalogueSummary` | none |
| `guide` | `EmptyParams` or absent → `Guide` | none |
| `automation.check` | `CheckParams` → `CheckResult` | none |
| `automation.test` | `TestParams` → `DryRunResult` | none |
| `automation.propose` | `ProposeParams` → `ProposeResult` | none (it is a proposal) |
| `automation.status` | `IdParams` → `AutomationStatus` | none |
| `automation.export` | `IdParams` → `AutomationExport` | none (the owner's own code) |
| `automation.disable` | `IdParams` → `{}` | none: reversible narrowing |
| `bus.pause` | `EmptyParams` or absent → `{}` | none: reversible narrowing |
| `dev.requests` | `EmptyParams` or absent → `DevRequest[]` | fixture build only |
| `dev.confirmPairing` | `DevConfirmPairingParams` → `{}` | fixture build only |
| `dev.decide` | `DevDecision` → `DevDecideResult` | fixture build only |
| `dev.activateAction` | `DevActivateActionParams` → `{}` | fixture build only |
| `dev.inbox` | `EmptyParams` or absent → `InboxEntry[]` (payload-like) | fixture build only |
| `dev.trace` | `IdParams` → `TraceNodeInfo[]` (payload-like) | fixture build only |
| `dev.resume` | `Resume` → `{}` | fixture build only |

---

### Task 1: owner socket server and admission

**Files:**
- Create: `crates/bkbus-owner/Cargo.toml` (feature `dev-approval = ["bkbus-core/dev-approval", "bkbus-proto/dev-approval"]`), `src/lib.rs`, `src/listener.rs`, `src/conn.rs`, `src/exe.rs`
- Modify: `crates/bkbus-proto/src/paths.rs` (`OWNER`, `owner_socket_path`, over 08a's tier function), `conformance/vectors/paths/socket-paths.json` (append the owner tier cases and owner `dirCases` entries below, in 08a's format with `"socket": "owner"`; who runs which is stated once in 08a's vector format, "Runners")
- Test: `crates/bkbus-owner/tests/socket.rs`, `crates/bkbus-proto/tests/owner_paths.rs`

- [ ] **Step 1: write failing tests.**

```rust
#[tokio::test] async fn creates_private_dir_and_socket() {            // §13.6; the directory rules are 08a's check_socket_dirs, reached through serve
    let t = TestNode::new().await; let root = short_tmp().join("r");
    let sp = socket_path(&OWNER, &long_home(), &root);                 // tier 3: <root>/owner/owner.sock, own_dirs [<root>, <root>/owner]
    let s = bkbus_owner::serve(t.node.clone(), sp.clone()).await.unwrap();
    for d in &sp.own_dirs { assert_eq!(mode(d), 0o700); } assert_eq!(mode(&sp.path), 0o600); s.shutdown().await;
}
#[tokio::test] async fn refuses_dir_with_wrong_mode_or_symlink() { /* an existing owner/ dir with 0755 → Err naming it; owner/ a symlink to a 0700 dir → Err */ }
#[tokio::test] async fn live_socket_is_not_unlinked() {
    let (_t, s1, sp) = started().await;                                  // sp: SocketPath
    let before = s1.upgrades();
    assert!(matches!(bkbus_owner::serve(node2, sp.clone()).await, Err(OwnerError::Io(e)) if e.kind() == AddrInUse));
    assert!(ws_connect(&sp.path, &[]).await.is_ok());                   // the first server still upgrades a new connection
    assert_eq!(s1.upgrades(), before + 1);                               // (methods are Task 2's; this task has no handler to call)
}
#[tokio::test] async fn dead_socket_is_replaced() { /* bind a UnixListener at sp.path, drop it without unlinking; serve(sp) succeeds */ }
#[tokio::test] async fn regular_file_at_path_refused() { /* serve fails, the file is untouched */ }
#[tokio::test] async fn foreign_uid_never_reaches_upgrade() {          // Review focus 1
    let s = bkbus_owner::serve_with(node, listener, Admission::new(Arc::new(FixedCreds::uid(own_uid() + 1)))).await;
    assert!(ws_connect(&sp.path, &[]).await.is_err());                 // closed before any HTTP response
    assert_eq!(s.upgrades(), 0);
}
#[tokio::test] async fn unreadable_creds_never_reach_upgrade() { /* bkbus_api::testing::FixedCreds::error() → same as above */ }
#[tokio::test] async fn rejects_origin_header() { /* 403, upgrades() counts the attempt, no request handled */ }
#[tokio::test] async fn oversize_message_closes() { /* a text frame of 8 MiB + 1 → close 1009; a new connection still works */ }
#[tokio::test] async fn peer_info_is_own_process() {                // asserted at this task's connection boundary (round 4 #9)
    // serve(node, sp) (the real OsCreds path); ws_connect(&sp.path) succeeds; then s.last_peer() is Some(p) with
    // p.uid == geteuid(), p.pid == Some(process::id() as i32), and p.exe canonicalized == current_exe() canonicalized.
    // Before any connection, last_peer() is None. Dispatch to OwnerOps is Task 2's; this test does not call a method.
}
#[tokio::test] async fn fallback_paths_bind() {                       // the fallback must fit sun_path in practice, not on paper
    // a real home dir of 60 bytes under the short temp root: serve(owner_socket_path(home, uid)) binds (tier 2) and a client connects;
    // the /tmp tier uses an injected short root (socket_path(&OWNER, home, root)) so tests never touch the real /tmp/bkbus-<uid>
}
#[tokio::test] async fn squatted_short_root_refused() { /* the short root exists with mode 0777 → serve fails naming it */ }
#[tokio::test] async fn symlinked_ancestor_refused_before_create() {  // 00 "Directory policy", round 3 #13
    // R/link → /private/tmp (a user-owned link to the root-owned sticky dir): serve(SocketPath::explicit(R/link/<R's name>/owner/o.sock))
    // fails naming R/link, and R/owner was not created
}
```
  Owner tier cases appended to `conformance/vectors/paths/socket-paths.json` (08a's format, `"socket": "owner"`, lengths in UTF-8 bytes): `owner-tier1-typical` (`/Users/a`), `owner-tier1-boundary` (a 42-byte home: the tier-1 owner path is exactly 103 bytes), `owner-tier2-boundary-low` (43 bytes), `owner-tier2-boundary-high` (69 bytes: tier-2 path exactly 103), `owner-tier3-boundary` (70 bytes), `owner-api-split` (a 44-byte home: owner tier 2 while the API socket is tier 1), `owner-uid-zero` (uid 0, a 200-byte home: `/tmp/bkbus-0/owner/owner.sock`). Written by hand; the Rust test checks each.
  Owner directory-policy cases appended to the same file's `dirCases` (08a's format, `"socket": "owner"`, round 3 #13). 08a's Rust runner and 11's TS runner run them with every other entry (08a's "Runners"); this unit adds no `dirCases` runner: `owner-tmp-alias-accepted` (`mkdir owner 0700`, `bind owner/owner.sock`; check `owner/owner.sock` → `"ok"`) and `owner-user-symlink-to-sticky-root-dir` (`mkdir owner 0700`, `bind owner/owner.sock`, `symlink link → /private/tmp`; check `link/{rootName}/owner/owner.sock` → `{ "refused": "link" }`).
  In `crates/bkbus-proto/tests/owner_paths.rs`:
  - `owner_socket_paths_match_shared_vector`: for every case with `"socket": "owner"`, `owner_socket_path(home, uid)` gives the case's `path`, `tier` and `ownDirs` exactly (the same assertions as 08a's `socket_paths_match_shared_vector` for `"api"`), and `fits_sun_path(path)` holds for tiers 1 and 2.
  - `owner_and_api_tiers_are_independent`: for the `owner-api-split` home, `api_socket_path(home, uid).tier == Tier::Spec` and `owner_socket_path(home, uid).tier == Tier::SpecFallback`; both come from the one `socket_path` function.
- [ ] **Step 2: run.** `cargo test -p bkbus-proto --test owner_paths && cargo test -p bkbus-proto --test paths && cargo test -p bkbus-owner --test socket`. Expected: compile failure (functions and crate missing). The `paths` run is 08a's, which checks the appended owner `dirCases` entries.
- [ ] **Step 3: implement.** `owner_socket_path` calls 08a's `socket_path` with `OWNER` and `short_root(uid)`. `serve` = `bind_unix(&sp)` (which runs `check_socket_dirs(&sp, DirMode::Create)`), then `serve_with(.., Admission::new(Arc::new(OsCreds)))`. The accept loop calls `admission.admit(&stream)` first; on `Err` it drops the stream and records the refusal in the trace log (UID and PID only). On success it builds `PeerInfo { uid, pid, exe }`, where `exe` comes from `proc_pidpath` (macOS) or `/proc/<pid>/exe` (Linux), a hint only, records it as `last_peer`, and moves it into the connection task. Then `accept_hdr_async` with a callback that rejects `Origin` with 403 and any path but `/` with 404, `max_message_size = max_frame_size = bkbus_proto::WS_MESSAGE_BYTES`. `conn.rs` reads text frames (a binary frame closes the connection) and hands each to Task 2's handler.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10b: owner socket listener through 08a's peer admission`

### Task 2: envelope, method table and dispatch

**Files:**
- Create: `crates/bkbus-owner/src/rpc.rs`, `src/methods.rs`
- Modify: `crates/bkbus-proto/src/owner.rs` (`DevConfirmPairingParams`, `DevActivateActionParams`, gated on `bkbus-proto/dev-approval`)
- Test: `crates/bkbus-owner/tests/methods.rs`, `tests/methods_dev.rs` (`required-features = ["dev-approval"]`)

- [ ] **Step 1: failing tests.** A table `CASES: &[(&str /* method */, Value /* valid params */, &[&str] /* JSON pointers of its typed objects */)]` holds at least one valid params value per method (`automation.test` has one per `DryRunInput` kind, `dev.resume` one per `what` variant); `every_method_has_a_case` asserts the set of its methods equals `bkbus_owner::METHODS`, so a method added later without a case fails the test. The typed objects are listed explicitly, never found by walking the value:
  - every method: `""` (the params object itself);
  - `automation.check`: `/automation`; `automation.test`: `/automation`, `/input` (both kinds), `/input/source` (event kind);
  - `automation.propose`: `/automations/0`, `/automations/0/automation`;
  - `dev.decide`: `/rows/0`; `dev.resume`: `""` for each variant (the `Resume` object).

  Free-form values are never injected into: `/input/payload`, `/input/data`, `/kv/<key>`, `/rows/0/shown` (a `ShownHashes` value; an added member there makes the row stale, not invalid), and `/automation/files` (a map whose keys are bundle paths; an added key is a file, judged by `files_are_content_not_paths`). Then, for **every** case:
  - `valid_params_decode`: `decode(method, Some(valid))` is `Ok`.
  - `extra_member_rejected_in_every_typed_object`: for each listed pointer, a copy with `"path": "/etc/passwd"` added at that object gives `-32602`.
  - `free_form_values_stay_open`: the same member added inside each free-form value above still decodes (the spec does not close them).
  - `wrong_shapes_rejected`: params as an array, a string or `null` give `-32602`; for methods with required params, absent params give `-32602`; for `EmptyParams` methods, absent and `{}` decode and `{"x":1}` gives `-32602`.
  - `nothing_runs_on_rejection`: over the socket, each rejected request leaves the node unchanged (snapshot version, proposal window, dry-run window).
  Envelope tests over the socket: an extra top-level member (`"path"`), a missing `id`, `"jsonrpc":"1.0"`, a batch array, a bare string → `-32600`; text with a duplicate key → `-32700`; an unknown method → `-32601`.
  `files_are_content_not_paths`: `automation.check` with `files: {"/etc/passwd": <b64>}` or `{"../x": …}` → `invalid-bundle`; `{"src/index.js": …}` is accepted as a bundle-relative path, and a file with different content at `src/index.js` in the server's working directory changes nothing: the reported problems and hash come from the sent bytes.
  `dev_methods_absent_without_feature` (default build): each `dev.*` name in the fixture contract list (00) gives `-32601`, and `bkbus_owner::DEV_APPROVAL` is false. `methods_dev.rs` repeats the table with the dev methods included.
- [ ] **Step 2: run.** `cargo test -p bkbus-owner --test methods && cargo test -p bkbus-owner --features dev-approval --test methods_dev`. Expected: FAIL.
- [ ] **Step 3: implement.** `rpc.rs` parses each frame with `bkbus_json::parse` and checks the envelope by hand (exact member set); `id` goes through `bkbus_proto::owner::RpcId::decode`, which refuses a token longer than `MAX_ID_TOKEN_BYTES` (64, quotes and escapes included, as `encode_result` writes it) as an invalid request, answered by `encode_error(None, &RpcError::Protocol { code: InvalidRequest, .. })` (`-32600`, `"id": null`); successful replies go through `encode_result`, every error through `encode_error` (protocol errors as `RpcError::Protocol`, keeping the id whenever it was read and valid; bus errors as `RpcError::Bus`). 07a's export bound counts a 64-byte token. Test (Task 2's Step 1, `envelope.rs`) `escaped_id_bound`: an id of 11 NUL characters, 68 bytes once escaped as `\u0000`, → invalid request with `"id": null`; a 62-character ASCII id, a 64-byte token, is answered with that id. `methods::decode` decodes params into the closed type for the method with `bkbus_proto::decode` (every owner params type implements `Inbound`, 00), producing `OwnerRequest`; `dispatch(ops, peer, req)` calls `OwnerOps` with the `PeerInfo` the connection task holds (Task 1). `automation.check` turns `FilesParam` into a `Bundle` with 10a's `owner::draft_bundle(&p.automation, &ops.limits().bundle)` (`OwnerOps::limits`, 00; `node` stays private). `automation.test` passes the raw `TestParams.automation` (`&FilesParam`) to `OwnerOps::automation_test` and decodes nothing itself: 10a charges the dry-run window first, then calls `draft_bundle` (round 3 #15). A test asserts that an `automation.test` whose files are not valid base64, or break the path rules, is still charged against the dry-run window and then refused `invalid-bundle`. `automation.propose` passes `ProposeParams` and the connection's `PeerInfo` to `OwnerOps::automation_propose` and **never decodes or builds a `Bundle`**: 10a passes the files still base64-encoded to `Node::propose`, and 07a charges the proposal window on the encoded text before decoding (contract "Actor work boundary"). A test asserts that a proposal whose files are not valid base64, or break the path rules, is still charged against the window and then refused `invalid-bundle`. The `dev.*` arms are `#[cfg(feature = "dev-approval")]`, and so are their `METHODS` entries.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10b: closed owner request envelopes and method table`

### Task 3: `bkbusd --owner-socket`, the production guard, and real pairing confirmation in `dev_*`

**Files:**
- Modify: `crates/bkbusd/src/main.rs` (08b Task 10's daemon), `crates/bkbusd/Cargo.toml` (depends on `bkbus-owner` without features), `crates/bkbus-core/src/owner/dev.rs` (replace 10a's `dev_confirm_pairing` stub)
- Test: `crates/bkbusd/tests/daemon.rs` (add cases), `crates/bkbus-owner/tests/integration.rs` (real API sessions, real pool, 09's wakes), `crates/bkbus-owner/tests/dev_socket.rs` (`required-features = ["dev-approval"]`: every test here that calls a `dev.*` method)

Every daemon test starts `bkbusd` with `--worker-exe` set to the signed worker from `cargo xtask sign` (`target/worker/bkbus-worker`), never an unsigned build output. Every daemon test's short home (`tempfile::Builder::new().prefix("bk").tempdir_in("/tmp")`) has `Library/Application Support` created first, as 08b's daemon test does: it is an ancestor of the tier-1 sockets and the data dir, which the binder checks and never creates.

- [ ] **Step 1: failing tests.**
  - `daemon_serves_owner_socket`: `bkbusd --home <short tmp>` creates the owner socket at `owner_socket_path(home, geteuid()).path`, its own directories `0700` and the socket `0600`; `--owner-socket <dir>/o.sock` inside a `0700` directory the test created overrides it (`SocketPath::explicit`); a raw client's `guide` answers.
  - `daemon_rejects_fixture_flags`: production `bkbusd --token-ttl-ms 1` exits 2 (unknown flag).
  - `daemon_refuses_second_instance`: a second `bkbusd` on the same home exits non-zero naming the live owner socket, and the first keeps serving.
  - `dev_socket.rs` `pairing_rows_and_confirmation_over_owner_socket` (replaces 10a's stub): a `TestClient` pairs up to the code; `dev.requests` lists **exactly one** `pairing` request with that code (the merge is 07a's `Node::dev_requests` alone, so nothing is listed twice), whose one row has `shown.kind == "pairing"` and `shown.rowKey` equal to the pairing ID; `dev.decide` on it → `not-permitted`; `dev.confirmPairing` with a wrong code fails; with the right code and `pairConfirm` the client gets `paired: true`. A second primary with another key for the same participant ID then shows up as exactly one `pairing-conflict` request (08b).
  - `integration.rs` `would_accept_ignores_rate_windows` (gap #30, with 09's real counting): TaskTray wakes its own `task.create` 30 times (the entry's total for the hour); `automation.test` of `starred-to-task` still reports the wake as `would-accept`.
  - `dev_socket.rs` `stale_row_over_the_socket` (#1, end to end): a paired TaskTray (`tasktray-create`) and GmailTray (`gmailtray-starred`) over real API sessions; propose `starred-to-task`; `dev.requests`; TaskTray re-registers with a fresh manifest `version` label and `maxPerHour` 20; `dev.decide` with the listed rows as `{ index, shown }` → `stale: [w]`, `w` the listed index of `starred-to-task`'s `wake` row (found by member and capability), `applied: []`, `activated: []`, `automation.status` still `proposed`, and the participant's `grants` call shows no change.
- [ ] **Step 2: run.** `cargo xtask sign && cargo test -p bkbusd && cargo test -p bkbus-owner --test integration && cargo test -p bkbus-owner --features dev-approval --test dev_socket`. Expected: FAIL.
- [ ] **Step 3: implement.** `bkbusd` gains `--owner-socket <path>` (`SocketPath::explicit(path)`; default `owner_socket_path(home, geteuid())`), starts `bkbus_owner::serve` after the node and the API listener, and shuts it down first. `main.rs` extends 08b's guard (`!bkbus_core::DEV_APPROVAL`) to the form in 00:
  ```rust
  const _: () = assert!(!bkbus_core::DEV_APPROVAL && !bkbus_owner::DEV_APPROVAL, "dev-approval in a production daemon");
  ```
  In `owner/dev.rs`, `dev_confirm_pairing` calls `Node::confirm_pairing`, forwarding `local_name`. Test `confirm_pairing_local_name` in Task 3's `dev_socket.rs` (over the owner socket, `bkbus_owner::serve` on the test node, as the existing pairing case there; the `bkbusd` library, the fixture daemon and `bkbus` exist only from Task 5): pair `TestClient` A as "Notes", then B (another ID) also named "Notes": `dev.requests` shows B's row with `nameCollides: true`; `dev.confirmPairing` for B without `localName` → `not-permitted`, B still pending; with `localName: "Notes (B)"` → B paired, and `catalogue` shows B's name as "Notes (B)". Task 5's `dev_cli.rs` `confirm_pairing_local_name_cli` repeats it end to end through the fixture daemon and `bkbus dev requests` / `dev confirm-pairing [--local-name]` (exit 1 and `not-permitted` without the name). Nothing else in `OwnerOps` changes: pairing and conflict requests already reach `dev_requests` through 07a's `Node::dev_requests` (08b's `ext(08b)` merge).
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10b: bkbusd owner socket, production guard, pairing confirmation in dev operations`

### Task 4: `bkbus` CLI

**Files:**
- Create: `crates/bkbus-cli/Cargo.toml` (lib `bkbus_cli`, bin `bkbus`; feature `dev-approval = ["bkbus-proto/dev-approval"]`), `src/lib.rs`, `src/main.rs`, `src/client.rs`, `src/dirread.rs`, `src/output.rs`
- Test: `crates/bkbus-cli/tests/cli.rs` (`assert_cmd`; a real owner server on a `TestNode` in a short temp dir; a capturing fake server for wire assertions)

**Commands** (each prints one JSON value):

```
bkbus catalogue [--json] [--summary | --participant ID | --topic NAME | --entry PARTICIPANT/ENTRY]   (output is JSON either way; `--json` is accepted because §17.4 writes `bkbus catalogue --json`)
bkbus guide
bkbus automation check <dir>
bkbus automation test <dir> (--event FILE | --action FILE) [--kv FILE]
bkbus automation propose <dir>... [--title T] [--replaces ID=HASH]...
bkbus automation status <id>
bkbus automation export <id> --out <dir> [--force]
bkbus automation disable <id>
bkbus pause
global: [--pretty] [--socket PATH]   (PATH also from BKBUS_OWNER_SOCKET, in both the production and the fixture bkbus, as SocketPath::explicit;
                                     default owner_socket_path($HOME, geteuid()))
```
`--event` and `--action` take a `DryRunInput` file (Appendix E), `--kv` an object file; all three are parsed with `bkbus_json::parse` and sent as values. `bkbus automation test --help` says what `would-accept` predicts, in 10a Task 3's words.

- [ ] **Step 1: failing tests.**
  - `every_command_prints_json`: each command's stdout parses as one JSON value; `--pretty` gives the same value.
  - `missing_bus_prints_error_json`: no socket → exit 1 and `{"error":{"code":"bus-unavailable",…}}`.
  - `socket_from_env`: with `BKBUS_OWNER_SOCKET` set and no `--socket`, the CLI reaches the server at that path; `--socket` wins over the variable.
  - `socket_dirs_verified_before_connect` (00 directory policy, `Verify`): a live server whose socket directory was then made `0755`, or reached through a symlinked own directory, or through a user-owned symlink ancestor (`BKBUS_OWNER_SOCKET=R/link/<R's name>/owner/o.sock` with `R/link → /private/tmp`, round 3 #13) → exit 1, an error naming the failing path, and the server saw no connection; the CLI never creates a missing directory.
  - `local_filenames_never_sent` (Review focus 2): `automation test /abs/tmp/draft --event /abs/tmp/ev.json --kv /abs/tmp/kv.json` against the capturing server; no string anywhere in the captured request (keys and values, walked recursively) contains `/abs/tmp` or the file names `ev.json` and `kv.json`; the bundle keys are `automation.json` and `src/index.js`, and the server's recomputed content hash equals the CLI's.
  - `symlink_or_special_file_refused_before_send`: exit 1, `invalid-bundle` naming the entry, and the capturing server saw only the `guide` preflight (which supplies the limits) and no draft request.
  - `group_over_8_mib_refused_before_send` (#14): three drafts, each with a 3 MiB file (each within the 4 MiB expanded limit), encode to more than 8 MiB → exit 1, `too-large` whose message names 8 388 608 bytes and the encoded size, and the server saw only the `guide` preflight, no `automation.propose`; two drafts of 2.5 MiB each (encoded under the limit) are proposed as one group.
  - `export_writes_files_and_verifies_hash`: files written under `--out`; stdout's `contentHash` equals the recomputed bundle hash; a non-empty `--out` without `--force` → exit 1.
  - `replaces_flag_parsed`: `--replaces lupe-mail=<hex>` reaches `replaces` of the member whose `automation.json` has that ID; an ID matching no member → exit 2.
  - `summary_with_selector_is_usage_error`: exit 2.
- [ ] **Step 2: run.** `cargo test -p bkbus-cli`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - `dirread::read_automation_dir(dir, limits: &bkbus_manifest::BundleLimits) -> Result<BTreeMap<String, Vec<u8>>, CliError>` walks with `symlink_metadata`, refuses symlinks, special files, `..` and absolute paths, applies the given limits (draft commands pass the node's configured `limits.bundle`, read from `guide` before the directory is walked, so a node configured above the 256-entry default accepts what the CLI sends; test `draft_uses_node_bundle_limits`: with `bundle.max_entries = 300`, a 257-file draft is sent; the owner-message cap stays its own check) and returns bundle-relative keys with `/` on every platform. The directory path itself goes nowhere but the error messages printed locally.
  - **Request bound** (finding #14, chosen option: refuse before sending; every draft command, single or group): the client serializes the request text, and if it exceeds `WS_MESSAGE_BYTES` (8 388 608) it fails with `too-large` without sending it. Draft commands make that one `guide` call first; every local refusal (directory, limits, size) sends no draft request after it. At the default bundle limits a single draft fits (4 MiB expanded is at most about 5.4 MiB of base64 and JSON); with a raised `bundle.max_expanded` a single draft can exceed it, and is refused the same way (gap #59, 10a Task 0's amendment). Test `single_draft_over_message_refused` (node with `bundle.max_expanded` = 7 MiB: one draft with a 6 MiB file → `too-large`, no `automation.*` request sent).
  - Before connecting, the client calls `check_socket_dirs(&sp, DirMode::Verify)` (08a) on the `SocketPath` and maps a refusal to exit 1 with the failing path in the message.
  - The client opens a plain WebSocket over `tokio::net::UnixStream` with `client_async`, no `Origin` header, `max_message_size` `WS_MESSAGE_BYTES` (8 MiB). The server applies the same `WS_MESSAGE_BYTES` to every frame it receives and sends, and 07a's export bound guarantees every approvable bundle's export fits it. Request ids are Task 2's (`RpcId`).
  - Output with `serde_json::to_writer` or `to_writer_pretty`. Export checks the recomputed hash (`bkbus_manifest::Bundle::from_files(files, &limits)?.hash()`, the bus's own bundle hash, never a second implementation) before writing anything. It then writes into a fresh staging directory beside `--out`, creating every file with `create_new` (so two bundle paths that one volume treats as the same file, `A.json` and `a.json` on a case-insensitive volume or two Unicode normalizations, fail rather than overwrite), reads the staging directory back (`read_automation_dir` with limits equal to the exported bundle's own file count and size, so the node's settings play no part) and compares its file set and bundle hash with the returned files and content hash, and only then moves it to `--out`: without `--force` an existing `--out` is an error before anything is written; with `--force` an existing `--out` is first renamed to a fresh backup name beside it and the staging directory renamed to `--out`; if that second rename fails, the backup is renamed back, so the previous export survives. The second rename is the commit point: the new export is in place and the command's result is success. Removing the backup comes after it; if removal fails (a read-only subdirectory, say), the command still exits 0 with the export's JSON and adds `"warning": "removing the previous export failed; files may remain at <backup path>"` (removal may have deleted part of it). A `create_new` collision or a read-back hash mismatch exits 1 with "the bundle has paths this volume cannot keep apart (…); export to a case-sensitive volume"; other failures report their own cause. Any failure removes the staging directory. Test `export_force_replaces_non_empty` (export twice with `--force` over a directory holding an extra file: the result is exactly the bundle). Test `export_refuses_case_collision` (a bundle with `A.json` and `a.json` exported to a case-insensitive temp volume, skipped when the temp volume is case-sensitive: exit 1 and `--out` absent).
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10b: bkbus CLI`

### Task 5: fixture workspace, `bkbus dev`, and the §17.4 flow

**Files:**
- Create: `crates/bkbusd-fixture/Cargo.toml` (its own `[workspace]`; package `bkbusd-fixture` with bins `bkbusd-fixture` and `bkbus`; path dependencies on `bkbusd` (library), `bkbus-core`, `bkbus-owner` and `bkbus-cli`, the last three with `dev-approval`; `bkbus-api` with `testing` as a dev-dependency), `src/bin/bkbusd-fixture.rs`, `src/bin/bkbus.rs`, `Cargo.lock` (committed), `tests/dev_cli.rs`, `tests/agent_flow.rs`
- Create: `crates/bkbus-cli/src/dev.rs` (`#[cfg(feature = "dev-approval")]`)
- Modify: root `Cargo.toml` (`exclude` gains `crates/bkbusd-fixture`), `xtask/src/main.rs` (`fixture-daemon`)

`bkbusd-fixture` is `bkbusd`'s `main` without the guard, so it takes the same socket flags: an explicit `--api-socket` or `--owner-socket` path inside a directory the caller created with mode `0700` is accepted (00: for an explicit path the parent is the one own directory, everything above it an ancestor), which is how 11's `startBus` runs it. It adds the fixture-only flag `--token-ttl-ms <ms>`, which sets `Limits::token_ttl_ms` (07a) in the `Limits` the node starts with; `TraceState::load_or_create(store, limits)` (07b) keeps it, and `issue_token` uses it for wake tokens (00 "Trace codec", round 3 #12). 11's token-expiry test needs it. Production `bkbusd` rejects the flag as unknown. The daemon code is shared: `bkbusd` gains a `lib.rs` exposing `bkbusd::run(args)`, and the guard stays in `bkbusd/src/main.rs` (the bin target), so the fixture workspace, which builds only `bkbusd`'s library, compiles with the feature on while production `bkbusd` cannot. The fixture `bkbus` is `bkbus_cli::run` built with `dev-approval`. `cargo xtask fixture-daemon` runs `cargo build --locked --manifest-path crates/bkbusd-fixture/Cargo.toml`, copies `bkbusd-fixture` and the fixture `bkbus` to `target/fixture/bin/`, and prints `{"bkbusd": "target/fixture/bin/bkbusd-fixture", "bkbus": "target/fixture/bin/bkbus"}` (absolute paths). When `--locked` fails after a main-workspace dependency change, run `cargo update -w --manifest-path crates/bkbusd-fixture/Cargo.toml` and commit the lock; daemons take `--worker-exe` pointing at the main workspace's signed `bkbus-worker`. Every test here that starts `bkbusd-fixture` gives it a short home with `Library/Application Support` created first, as Task 3's daemon tests do.

Dev commands (fixture `bkbus` only): `bkbus dev requests | confirm-pairing <id> <code> [--decline] [--local-name <name>] | approve <id> [--rows 0,2] | decline <id> [--rows …] | activate-action <nid> <aid> | inbox | trace <traceId or nodeId> | resume [--automation <id> | --participant <id> | --listener <grantee> <listenerId>]` (`resume` with no option resumes the bus). `approve` and `decline` call `dev.requests`, take the named request's rows (those in `--rows`; by default `approve` takes the rows of members not declined, so declining A of a group and then approving the group sends B's rows only, and the router's completeness check still applies to pending members; `decline` defaults to all rows; test `approve_after_declining_a_member`), and send `dev.decide { requestId, approve, rows: [{ index, shown }] }` with each row's `shown` value exactly as received. `dev.decide` is the single approve and decline method. `approve` and `decline` always print the `DevDecideResult` (`applied`, `stale`, `activated`) as their one JSON value; if `stale` is non-empty they exit 1, else 0.

- [ ] **Step 1: failing tests.**
  - `dev_cli.rs` `approve_sends_back_fetched_shown`: against a recording owner server that answers `dev.requests` with the requests of 07a's wire fixture `conformance/fixtures/owner/dev-wire.json`, `approve <id>` sends `dev.decide` params whose rows equal that request's rows as `{ index, shown }`, byte for byte in canonical form; `decline <id> --rows 1` sends only row 1.
  - `dev_cli.rs` `token_ttl_flag_reaches_limits`: `bkbusd-fixture --token-ttl-ms 2000`; a wake's token presented on a publish at once gives an event node with `token: "valid"` in `dev.trace`, and the same token presented again 2.5 s later (real time) gives `token: "stale"`. Under the default 24 h TTL it would still be valid, so this shows the flag reached `TraceState` through `Limits`.
  - `dev_cli.rs` `missing_target_row_round_trips` (00 "Approval binding", round 3 #2): a recording server answers `dev.requests` with a consent request whose grant row's target is gone: `state: "waiting-object"`, `approvable: false`, `shown` with `state: "waiting-object"`, `contractHash: null` and no `view`, `entryContract` or `wakeShares`. `bkbus dev requests` prints that row with `contractHash` as `null` (the member present, not dropped), and `decline <id>` sends its `shown` back byte for byte in canonical form, `null` included.
  - `dev_cli.rs` `stale_result_exits_1`: a scripted server answers `dev.decide` with `stale: [1]` → exit 1 and the `DevDecideResult` on stdout; with `stale: []` → exit 0 and the result on stdout.
  - `dev_cli.rs` `explicit_sockets_in_caller_dirs`: `bkbusd-fixture --home <h> --api-socket <d>/api/a.sock --owner-socket <d>/owner/o.sock`, with `<d>/api` and `<d>/owner` created `0700` by the test under a short temp dir: both sockets bind there and the fixture `bkbus` with `BKBUS_OWNER_SOCKET=<d>/owner/o.sock` answers `guide`; the same with `<d>/owner` at `0755` → the daemon exits non-zero naming that directory.
  - `dev_cli.rs` `confirm_pairing_local_name_cli` (moved from Task 3, which keeps the socket case): the Task 3 scenario through `bkbusd-fixture` and `bkbus dev requests` / `dev confirm-pairing <id> <code> [--local-name]`.
  - `dev_cli.rs` `partial_group_approval_refused`: `approve <group> --rows 0` → `not-permitted` (07a), exit 1.
  - `agent_flow.rs` (§17.4, real wake from 09): start `bkbusd-fixture` in a short temp home; two `TestClient`s pair as `gmailtray-starred` and `tasktray-create` through `bkbus dev requests` and `dev confirm-pairing`; both register; TaskTray serves `task.create`. Then through the fixture `bkbus` only: `catalogue --json` (§17.4's first command; the full catalogue), `catalogue --summary`, `catalogue --topic com.bearingkind.gmailtray/mail.starred`, `automation test` with `example-1` as `--event` (`would-accept`), `automation propose`, `dev requests`, `dev approve` (its result's `activated` is `["starred-to-task"]`). GmailTray publishes `mail.starred`; TaskTray receives a `wake` of `task.create` with `{"title":"Re: invoice","notes":"Gmail thread t_1"}` and acks; `automation status starred-to-task` reports `approved` with `recent[0].outcome == "ok"`.
- [ ] **Step 2: run.** `cargo xtask sign && cargo xtask fixture-daemon && cargo test --manifest-path crates/bkbusd-fixture/Cargo.toml`. Expected: FAIL.
- [ ] **Step 3: implement** the fixture package, `bkbus_cli::dev`, the `bkbusd` library split, and the xtask subcommand.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10b: fixture daemon workspace, bkbus dev, §17.4 flow`

### Task 6: release check

**Files:**
- Create: `crates/bkbusd/tests/release_check.rs` (`#[ignore]`d; run with `BKBUSD_EXE` set)
- Modify: `xtask/src/main.rs` (`release-check`)

`cargo xtask release-check` does, in order, and fails on the first failure:
1. `cargo build --release -p bkbusd -p bkbus-worker -p bkbus-cli` (no features), then `cargo xtask sign --path target/release/bkbus-worker` (06's syntax; signs that binary in place, so the daemon's default worker, the `bkbus-worker` next to `bkbusd`, is the signed one).
2. `cargo build -p bkbusd --features bkbus-core/dev-approval` **must fail**, and its output must contain `dev-approval in a production daemon`. The same for `--features bkbus-owner/dev-approval`.
3. `cargo tree -p bkbusd -e features --target all` must not contain `dev-approval`.
4. `BKBUSD_EXE="$(pwd)/target/release/bkbusd" cargo test -p bkbusd --test release_check -- --ignored`, run from the workspace root. The path is **absolute** because Cargo runs an integration test with the package directory (`crates/bkbusd`) as its working directory; `release_check.rs` asserts `Path::new(&env::var("BKBUSD_EXE")?).is_absolute()` and that the file exists, and fails with that message otherwise.
5. `strings target/release/bkbus` contains no `dev.` method name (a hygiene check of the client only; the daemon checks above are what count).

`release_check.rs` starts the given production daemon in a short temp home (`tempdir_in("/tmp")`, with `Library/Application Support` created first, as 08b's daemon test does, since the binder checks that ancestor and never creates it) and uses a **raw** client (`tokio-tungstenite` over a `UnixStream` as the same UID, not `bkbus`):
- `every_dev_method_absent`: each name in the fixture contract list (`dev.requests`, `dev.confirmPairing`, `dev.decide`, `dev.activateAction`, `dev.inbox`, `dev.trace`, `dev.resume`, plus the retired `dev.approve` and `dev.decline`) with valid-looking params gets `-32601`.
- `pending_pairing_stays_pending`: a `TestClient` (the `testing` feature of `bkbus-api` is linked only into this test binary, not the daemon under test) pairs up to its code; the raw client sends `dev.confirmPairing` with the right pairing ID and code → `-32601`; the component sends `pairConfirm` and gets no `paired: true` within 3 s; a new connection's `hello` reports it unpaired.
- `pending_proposal_stays_pending`: the raw client proposes an inline notify-only automation that names no other participant: `subscribe: []` (03 and 07a accept an empty list, as Appendix C allows), one topic of its own under `owner/<id>/…`, and one `notify` request, with a minimal JS module. The test first asserts the proposal reached the state it probes: `automation.propose` succeeds and `automation.status` reports `proposed` with every row `pending`. Then the raw client sends `dev.decide` approving every row with plausible `shown` values → `-32601`, and `automation.status` still reports `proposed` with every row `pending`.

- [ ] **Step 1: write the tests and the xtask step.** **Step 2: run** `cargo xtask release-check`. Expected: FAIL (no subcommand). **Step 3: implement.** **Step 4: run.** Expected: PASS. **Step 5: commit.** `10b: release check against production bkbusd`

## Section acceptance

```bash
cargo xtask jsrt && cargo xtask fixtures && cargo xtask sign
cargo test -p bkbus-proto --test owner_paths --test paths
cargo test -p bkbus-owner -p bkbus-cli -p bkbusd
cargo test -p bkbus-owner --features dev-approval --test methods_dev --test dev_socket
cargo xtask fixture-daemon && cargo test --manifest-path crates/bkbusd-fixture/Cargo.toml
cargo xtask release-check
cargo clippy -p bkbus-owner -p bkbus-cli -p bkbusd -- -D warnings
```

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-10b.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/10b-owner-cli.md (read it, and 00-architecture.md's
"Slice simplifications", "Owner wire types" and "Processes") against docs/spec.md §13.2, §13.6, §13.7, Appendix B.4 and the
owner-channel amendment 10a wrote. Work read-only. Look for: an accept path that reaches the WebSocket upgrade without 08a's
admission; a socket-directory check that is not 08a's check_socket_dirs (Create in the server, Verify in the CLI); a stale-socket
path that can unlink a live socket or follow a symlink; a request envelope or typed params object that accepts an unknown member;
a local filename that reaches a request; proposal files decoded before 07a's charge, or dry-run files decoded before 10a's charge; a second merge of dev requests; a way for production bkbusd to link dev-approval, or for the release check to pass while a dev method or approval path
exists; dev approve/decline sending anything other than the fetched shown values. Report numbered findings with severity,
file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/10b-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the last commit:
- 11 uses `cargo xtask fixture-daemon`: `target/fixture/bin/bkbusd-fixture` and `target/fixture/bin/bkbus` (paths printed as JSON), passes `--worker-exe` to the signed main-workspace worker, `--token-ttl-ms` for its token-expiry test, and may set `BKBUS_OWNER_SOCKET`.
- The non-dev owner methods follow 10a Task 0's owner-channel amendment (gaps #27, #28, #59, #60); `dev.*` stays fixture contract, to be removed by the macOS app plan.
- `cargo xtask release-check` is part of every later release gate.

Spec gaps this unit hits (rows in `spec-gaps.md`): #28 (non-dev method names and contract) and #59 (proposal frame limit), both in 10a Task 0's amendment; #48 (short socket fallback, amendment in 08a Task 0, shared with 08a).
