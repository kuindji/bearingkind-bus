# 10b. Owner socket, `bkbus` CLI and fixture daemon

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:executing-plans to implement this unit task by task. Read `handoff.md`, `00-architecture.md` and this file first. Steps use checkboxes (`- [ ]`).

**Goal:** the owner channel's transport and its clients, composed from 10a's `OwnerOps`:
- `bkbus-owner`: a Unix-socket server carrying JSON-RPC 2.0 over WebSocket without TLS, admitting only the owner's UID through 08a's peer admission path, with a closed request envelope for every method;
- `--owner-socket` on production `bkbusd`, with a compile-time refusal of `dev-approval`;
- `bkbus` (crate `bkbus-cli`), which reads every local input itself and prints JSON for every command;
- the fixture daemon `bkbusd-fixture` and the fixture `bkbus` with `dev` commands, in their own Cargo workspace, built by `cargo xtask fixture-daemon`;
- the release check against production `bkbusd` with a raw owner-socket client.

**Architecture:** `bkbus-owner` is transport only: listener, admission, WebSocket, envelope decoding into a typed request, dispatch to `OwnerOps`. All logic is 10a's. `bkbus-cli` is a library (`run(args) -> ExitCode`) plus a thin `main.rs`, so the fixture workspace can build a second `bkbus` binary with the `dev` subcommand. Production crates never see `dev-approval` in a main-workspace build (00).

**Crates:** `bkbus-owner`, `bkbus-cli`, `bkbusd` (modify), `crates/bkbusd-fixture/` (own workspace), `xtask` (`fixture-daemon`, `release-check`), `bkbus-core::owner::dev` (the two pairing stubs).

**Tech stack:** tokio, tokio-tungstenite 0.30, clap 4 (derive), serde_json, `assert_cmd` (tests), `libc` (`proc_pidpath` on macOS); no TLS on this socket.

**Spec:** §13.2, §13.6, §13.7 (WebSocket message 8 MiB), §9.6, §4.3, Appendix B.4, Appendix E, §17.4. Amendments: none.

**Prerequisites:** 08a (`bkbus_proto::paths`, peer admission, `bind_unix`, `TestClient`), 08b (pairing commands, `bkbusd` and its `DEV_APPROVAL` assertion), 09 (real wake delivery, for the §17.4 flow) and 10a merged. Note the unit's base commit with `git rev-parse HEAD`, for the review diff.

## Global constraints

- **Socket path** (§13.6, 00 "Processes"). `bkbus_proto::paths::owner_socket_path(home)` uses the same three tiers and `fits_sun_path` rule as 08a's `api_socket_path`: `<home>/Library/Application Support/bearingkind-bus-owner/owner.sock` if it fits in `sun_path` (104 bytes with the NUL); else the spec's fallback `<home>/.bearingkind-bus/owner/owner.sock` if that fits; else `/tmp/bkbus-<uid>/owner/owner.sock` (spec-gap row "short socket fallback", shared with 08a). Linux: `$XDG_RUNTIME_DIR/bearingkind-bus-owner/owner.sock`, compiled only (M3). Every directory from the chosen root down is checked with `lstat`: a real directory (no symlink), owned by the bus's UID, mode exactly `0700`, created so if missing; otherwise the server refuses to start. The socket is mode `0600` and its directory holds nothing else.
- **Admission.** Every accepted stream goes through 08a's admission path (`bkbus_api::peer`) before any byte is read: a peer whose UID is not the bus's UID, or whose credentials cannot be read, is closed before the WebSocket handshake. A handshake with an `Origin` header gets 403 (as §13.1 does for the API).
- **The bus never accepts a file-system path** (§13.6). Bundles travel as `FilesParam` (bundle-relative keys, base64 values); events, actions and KV as JSON values. The CLI reads every local file and sends only contents.
- **Messages:** at most 8 MiB (8 388 608 bytes) per WebSocket message, as §13.7 sets for WebSocket. The server closes a larger one (close code 1009). The CLI refuses to send a request whose encoded text exceeds the limit (Task 4, spec-gap row "proposal group size").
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
- 10a: `OwnerOps` (every method), `PeerInfo`, `bkbus_proto::owner` types, `owner::decode_files`. 07a: `bkbus_core::DEV_APPROVAL`.
- 08a: `bkbus_proto::paths::{fits_sun_path, api_socket_path_in}` (10b adds `owner_socket_path` and `owner_socket_path_in` next to them); `bkbus_api::peer::{bind_unix, Admission, CredSource, OsCreds, PeerCred, Refused}` and `bkbus_api::testing::FixedCreds`, the one admission path (10b adds no second one): `bind_unix(path)` probes an existing socket (live → `AddrInUse`, refused → unlink; a non-socket → error), binds and sets `0600`; `Admission::new(Arc<dyn CredSource>).admit(&stream)` refuses a foreign UID (`Refused::ForeignUid`) and unreadable credentials (`Refused::Unavailable`). `bkbus_api::testing::TestClient`.
- 08b: `Node::pending_pairings`, `Node::pairing_conflicts`, `Node::confirm_pairing` (under `testing` or `dev-approval`), the `bkbusd` command line and its `bkbus_core::DEV_APPROVAL` assertion (08b Task 10).
- 09: real wake delivery to a serving `TestClient` session.

**Produces:**

```rust
// bkbus_proto::paths (08a creates the module; bkbus-cli depends only on bkbus-proto, 00)
pub fn owner_socket_path(home: &Path) -> PathBuf;                     // the three tiers above, short root /tmp/bkbus-<uid>
pub fn owner_socket_path_in(home: &Path, short_root: &Path) -> PathBuf; // tests inject the short root
// bkbus_owner
pub const DEV_APPROVAL: bool = cfg!(feature = "dev-approval");
pub const METHODS: &[&str];                                           // every method name this build serves
pub async fn serve(node: Node, path: PathBuf) -> Result<OwnerServer, OwnerError>;           // bind_unix + Admission::new(OsCreds)
pub async fn serve_with(node: Node, listener: UnixListener, admission: Admission) -> OwnerServer;  // tests inject credentials
impl OwnerServer { pub async fn shutdown(self); pub fn upgrades(&self) -> u64; }            // upgrades: handshakes that reached accept_hdr_async
pub fn decode(method: &str, params: Option<Value>) -> Result<OwnerRequest, RpcError>;      // closed types, one variant per method
// bkbus_cli
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode;
```

Method table (owner presence per §13.2; the non-dev names go into the owner-CLI amendment, gap #28):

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
- Modify: `crates/bkbus-proto/src/paths.rs` (`owner_socket_path`, `owner_socket_path_in`)
- Test: `crates/bkbus-owner/tests/socket.rs`

- [ ] **Step 1: write failing tests.**

```rust
#[tokio::test] async fn creates_private_dir_and_socket() {            // §13.6
    let t = TestNode::new().await; let p = short_tmp().join("o/owner.sock");
    let s = bkbus_owner::serve(t.node.clone(), p.clone()).await.unwrap();
    assert_eq!(mode(p.parent().unwrap()), 0o700); assert_eq!(mode(&p), 0o600); s.shutdown().await;
}
#[tokio::test] async fn refuses_dir_with_wrong_mode_or_symlink() { /* 0755 dir → Err; a symlink to a 0700 dir → Err */ }
#[tokio::test] async fn live_socket_is_not_unlinked() {
    let (_t, s1, p) = started().await;
    assert!(matches!(bkbus_owner::serve(node2, p.clone()).await, Err(OwnerError::Io(e)) if e.kind() == AddrInUse));
    assert!(call(&p, "guide", json!({})).await["result"]["wit"].is_string());   // the first server still answers
}
#[tokio::test] async fn dead_socket_is_replaced() { /* bind a UnixListener at p, drop it without unlinking; serve(p) succeeds */ }
#[tokio::test] async fn regular_file_at_path_refused() { /* serve fails, the file is untouched */ }
#[tokio::test] async fn foreign_uid_never_reaches_upgrade() {          // Review focus 1
    let s = bkbus_owner::serve_with(node, listener, Admission::new(Arc::new(FixedCreds::uid(own_uid() + 1)))).await;
    assert!(ws_connect(&p, &[]).await.is_err());                       // closed before any HTTP response
    assert_eq!(s.upgrades(), 0);
}
#[tokio::test] async fn unreadable_creds_never_reach_upgrade() { /* bkbus_api::testing::FixedCreds::error() → same as above */ }
#[tokio::test] async fn rejects_origin_header() { /* 403, upgrades() counts the attempt, no request handled */ }
#[tokio::test] async fn oversize_message_closes() { /* a text frame of 8 MiB + 1 → close 1009; a new connection still works */ }
#[tokio::test] async fn peer_info_is_own_process() {
    // through the real OsCreds path: the PeerInfo handed to OwnerOps has uid = geteuid(), pid = this process, exe = current_exe()
}
#[test] fn path_tiers_and_each_fits() {
    // home of 40 bytes → Application Support path; home of 60 bytes → <home>/.bearingkind-bus/owner/owner.sock;
    // home of 90 bytes → <short root>/owner/owner.sock; fits_sun_path holds for each
}
#[tokio::test] async fn fallback_paths_bind() {                       // the fallback must fit sun_path in practice, not on paper
    // a real home dir of 60 bytes under the short temp root: serve(owner_socket_path(home)) binds and a client connects;
    // the /tmp tier uses an injected short root (owner_socket_path_in(home, root)) so tests never touch the real /tmp/bkbus-<uid>
}
#[tokio::test] async fn squatted_short_root_refused() { /* the short root exists with mode 0777 → serve fails */ }
```
- [ ] **Step 2: run.** `cargo test -p bkbus-owner --test socket`. Expected: compile failure (crate is empty).
- [ ] **Step 3: implement.** `serve` = directory preparation from the chosen root down, `bind_unix`, then `serve_with(.., Admission::new(Arc::new(OsCreds)))`. The accept loop calls `admission.admit(&stream)` first; on `Err` it drops the stream and records the refusal in the trace log (UID and PID only). On success it builds `PeerInfo { uid, pid, exe }`, where `exe` comes from `proc_pidpath` (macOS) or `/proc/<pid>/exe` (Linux), a hint only. Then `accept_hdr_async` with a callback that rejects `Origin` with 403 and any path but `/` with 404, `max_message_size = max_frame_size = 8 MiB`. `conn.rs` reads text frames (a binary frame closes the connection) and hands each to Task 2's handler.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10b: owner socket listener through 08a's peer admission`

### Task 2: envelope, method table and dispatch

**Files:**
- Create: `crates/bkbus-owner/src/rpc.rs`, `src/methods.rs`
- Test: `crates/bkbus-owner/tests/methods.rs`, `tests/methods_dev.rs` (`required-features = ["dev-approval"]`)

- [ ] **Step 1: failing tests.** A table `CASES: &[(&str /* method */, Value /* valid params */)]` holds one valid params value per method; `every_method_has_a_case` asserts its keys equal `bkbus_owner::METHODS`, so a method added later without a case fails the build of the test. Then, for **every** method in `METHODS`:
  - `valid_params_decode`: `decode(method, Some(valid))` is `Ok`.
  - `extra_member_rejected_at_every_level`: for each object inside the valid params (found by walking the value), a copy with `"path": "/etc/passwd"` added at that object gives `-32602`. This covers `automations[0]`, `automations[0].automation`, `input`, `rows`, the `Resume` object.
  - `wrong_shapes_rejected`: params as an array, a string or `null` give `-32602`; for methods with required params, absent params give `-32602`; for `EmptyParams` methods, absent and `{}` decode and `{"x":1}` gives `-32602`.
  - `nothing_runs_on_rejection`: over the socket, each rejected request leaves the node unchanged (snapshot version, proposal window, dry-run window).
  Envelope tests over the socket: an extra top-level member (`"path"`), a missing `id`, `"jsonrpc":"1.0"`, a batch array, a bare string → `-32600`; text with a duplicate key → `-32700`; an unknown method → `-32601`.
  `files_are_content_not_paths`: `automation.check` with `files: {"/etc/passwd": <b64>}` or `{"../x": …}` → `invalid-bundle`; `{"src/index.js": …}` is accepted as a bundle-relative path, and a file with different content at `src/index.js` in the server's working directory changes nothing: the reported problems and hash come from the sent bytes.
  `dev_methods_absent_without_feature` (default build): each `dev.*` name in the fixture contract list (00) gives `-32601`, and `bkbus_owner::DEV_APPROVAL` is false. `methods_dev.rs` repeats the table with the dev methods included.
- [ ] **Step 2: run.** `cargo test -p bkbus-owner --test methods && cargo test -p bkbus-owner --features dev-approval --test methods_dev`. Expected: FAIL.
- [ ] **Step 3: implement.** `rpc.rs` parses each frame with `bkbus_json::parse` and checks the envelope by hand (exact member set). `methods::decode` deserializes params into the closed type for the method, producing `OwnerRequest`; `dispatch(ops, peer, req)` calls `OwnerOps`. `automation.check` and `automation.test` turn `FilesParam` into a `Bundle` with `decode_files` then `Bundle::from_files(.., &BundleLimits::default())`; `automation.propose` passes `ProposeParams` and the connection's `PeerInfo` to `OwnerOps::automation_propose` and **never builds a `Bundle`**: 10a decodes file maps and 07a charges the proposal window before `Bundle::from_files` (contract "Actor work boundary"). A test asserts that a proposal whose files break the path rules is still charged against the window and then refused `invalid-bundle`. The `dev.*` arms are `#[cfg(feature = "dev-approval")]`, and so are their `METHODS` entries.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10b: closed owner request envelopes and method table`

### Task 3: `bkbusd --owner-socket`, the production guard, and real pairing in `dev_*`

**Files:**
- Modify: `crates/bkbusd/src/main.rs` (08b Task 10's daemon), `crates/bkbusd/Cargo.toml` (depends on `bkbus-owner` without features), `crates/bkbus-core/src/owner/dev.rs` (replace the 10a pairing stubs)
- Test: `crates/bkbusd/tests/daemon.rs` (add cases), `crates/bkbus-owner/tests/integration.rs` (real API sessions, real pool, 09's wakes), `crates/bkbus-owner/tests/dev_pairing.rs` (`required-features = ["dev-approval"]`)

- [ ] **Step 1: failing tests.**
  - `daemon_serves_owner_socket`: `bkbusd --home <short tmp>` creates the owner socket at `owner_socket_path(home)` with modes `0700`/`0600`; `--owner-socket <p>` overrides it; a raw client's `guide` answers.
  - `daemon_rejects_fixture_flags`: production `bkbusd --token-ttl-ms 1` exits 2 (unknown flag).
  - `daemon_refuses_second_instance`: a second `bkbusd` on the same home exits non-zero naming the live owner socket, and the first keeps serving.
  - `pairing_rows_and_confirmation_over_owner_socket` (replaces 10a's stubs): a `TestClient` pairs up to the code; `dev.requests` lists a `pairing` request with that code and no rows; `dev.confirmPairing` with a wrong code fails; with the right code and `pairConfirm` the client gets `paired: true`. A second primary with another key for the same participant ID then shows up as a `pairing-conflict` request (08b).
  - `integration.rs` `would_accept_ignores_rate_windows` (gap #30, with 09's real counting): TaskTray wakes its own `task.create` 30 times (the entry's total for the hour); `automation.test` of `starred-to-task` still reports the wake as `would-accept`.
  - `stale_row_over_the_socket` (#1, end to end): a paired TaskTray (`tasktray-create`) and GmailTray (`gmailtray-starred`) over real API sessions; propose `starred-to-task`; `dev.requests`; TaskTray re-registers with `maxPerHour` 20; `dev.decide` with the listed rows as `{ index, shown }` → `stale: [1]`, `applied: []`, `automation.status` still `proposed`, and the participant's `grants` call shows no change.
- [ ] **Step 2: run.** `cargo test -p bkbusd && cargo test -p bkbus-owner --test integration && cargo test -p bkbus-owner --features dev-approval --test dev_pairing`. Expected: FAIL.
- [ ] **Step 3: implement.** `bkbusd` gains `--owner-socket <path>` (default `owner_socket_path(home)`), starts `bkbus_owner::serve` after the node and the API listener, and shuts it down first. `main.rs` extends 08b's guard (`!bkbus_core::DEV_APPROVAL`) to the form in 00:
  ```rust
  const _: () = assert!(!bkbus_core::DEV_APPROVAL && !bkbus_owner::DEV_APPROVAL, "dev-approval in a production daemon");
  ```
  In `owner/dev.rs`, `pairing_requests` maps 08b's `Node::pending_pairings()` to `DevRequest { kind: Pairing, code: Some(..), rows: [] }` and `Node::pairing_conflicts()` to `DevRequest { kind: PairingConflict, rows: [] }`, and `dev_confirm_pairing` calls `Node::confirm_pairing`.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10b: bkbusd owner socket, production guard, pairing in dev operations`

### Task 4: `bkbus` CLI

**Files:**
- Create: `crates/bkbus-cli/Cargo.toml` (lib `bkbus_cli`, bin `bkbus`; feature `dev-approval = ["bkbus-proto/dev-approval"]`), `src/lib.rs`, `src/main.rs`, `src/client.rs`, `src/dirread.rs`, `src/output.rs`
- Test: `crates/bkbus-cli/tests/cli.rs` (`assert_cmd`; a real owner server on a `TestNode` in a short temp dir; a capturing fake server for wire assertions)

**Commands** (each prints one JSON value):

```
bkbus catalogue [--summary | --participant ID | --topic NAME | --entry PARTICIPANT/ENTRY]
bkbus guide
bkbus automation check <dir>
bkbus automation test <dir> (--event FILE | --action FILE) [--kv FILE]
bkbus automation propose <dir>... [--title T] [--replaces ID=HASH]...
bkbus automation status <id>
bkbus automation export <id> --out <dir> [--force]
bkbus automation disable <id>
bkbus pause
global: [--pretty] [--socket PATH]   (PATH also from BKBUS_OWNER_SOCKET, in both the production and the fixture bkbus; default owner_socket_path($HOME))
```
`--event` and `--action` take a `DryRunInput` file (Appendix E), `--kv` an object file; all three are parsed with `bkbus_json::parse` and sent as values. `bkbus automation test --help` says what `would-accept` predicts, in 10a Task 3's words.

- [ ] **Step 1: failing tests.**
  - `every_command_prints_json`: each command's stdout parses as one JSON value; `--pretty` gives the same value.
  - `missing_bus_prints_error_json`: no socket → exit 1 and `{"error":{"code":"bus-unavailable",…}}`.
  - `socket_from_env`: with `BKBUS_OWNER_SOCKET` set and no `--socket`, the CLI reaches the server at that path; `--socket` wins over the variable.
  - `local_filenames_never_sent` (Review focus 2): `automation test /abs/tmp/draft --event /abs/tmp/ev.json --kv /abs/tmp/kv.json` against the capturing server; no string anywhere in the captured request (keys and values, walked recursively) contains `/abs/tmp` or the file names `ev.json` and `kv.json`; the bundle keys are `automation.json` and `src/index.js`, and the server's recomputed content hash equals the CLI's.
  - `symlink_or_special_file_refused_before_send`: exit 1, `invalid-bundle` naming the entry, and the capturing server saw no connection.
  - `group_over_8_mib_refused_before_send` (#14): three drafts, each with a 3 MiB file (each within the 4 MiB expanded limit), encode to more than 8 MiB → exit 1, `too-large` whose message names 8 388 608 bytes and the encoded size, and the server saw no request; two drafts of 2.5 MiB each (encoded under the limit) are proposed as one group.
  - `export_writes_files_and_verifies_hash`: files written under `--out`; stdout's `contentHash` equals the recomputed bundle hash; a non-empty `--out` without `--force` → exit 1.
  - `replaces_flag_parsed`: `--replaces lupe-mail=<hex>` reaches `replaces` of the member whose `automation.json` has that ID; an ID matching no member → exit 2.
  - `summary_with_selector_is_usage_error`: exit 2.
- [ ] **Step 2: run.** `cargo test -p bkbus-cli`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - `dirread::read_automation_dir(dir) -> Result<BTreeMap<String, Vec<u8>>, CliError>` walks with `symlink_metadata`, refuses symlinks, special files, `..` and absolute paths, applies `BundleLimits` (256 entries, 4 MiB expanded) and returns bundle-relative keys with `/` on every platform. The directory path itself goes nowhere but the error messages printed locally.
  - **Group bound** (finding #14, chosen option: refuse before sending): the client serializes the request text, and if it exceeds 8 388 608 bytes it fails with `too-large` before connecting. A single automation always fits (4 MiB expanded is at most about 5.4 MiB of base64 and JSON), so only groups can hit this (spec-gap row "proposal group size").
  - The client opens a plain WebSocket over `tokio::net::UnixStream` with `client_async`, no `Origin` header, `max_message_size` 8 MiB.
  - Output with `serde_json::to_writer` or `to_writer_pretty`. Export checks the recomputed hash before writing anything.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10b: bkbus CLI`

### Task 5: fixture workspace, `bkbus dev`, and the §17.4 flow

**Files:**
- Create: `crates/bkbusd-fixture/Cargo.toml` (its own `[workspace]`; package `bkbusd-fixture` with bins `bkbusd-fixture` and `bkbus`; path dependencies on `bkbusd` (library), `bkbus-core`, `bkbus-owner` and `bkbus-cli`, the last three with `dev-approval`; `bkbus-api` with `testing` as a dev-dependency), `src/bin/bkbusd-fixture.rs`, `src/bin/bkbus.rs`, `Cargo.lock` (committed), `tests/dev_cli.rs`, `tests/agent_flow.rs`
- Create: `crates/bkbus-cli/src/dev.rs` (`#[cfg(feature = "dev-approval")]`)
- Modify: root `Cargo.toml` (`exclude` gains `crates/bkbusd-fixture`), `xtask/src/main.rs` (`fixture-daemon`)

`bkbusd-fixture` is `bkbusd`'s `main` without the guard, plus the fixture-only flag `--token-ttl-ms <ms>`, which sets `Limits::token_ttl_ms` (07a) before the node starts (11's token-expiry test needs it). Production `bkbusd` rejects the flag as unknown. The daemon code is shared: `bkbusd` gains a `lib.rs` exposing `bkbusd::run(args)`, and the guard stays in `bkbusd/src/main.rs` (the bin target), so the fixture workspace, which builds only `bkbusd`'s library, compiles with the feature on while production `bkbusd` cannot. The fixture `bkbus` is `bkbus_cli::run` built with `dev-approval`. `cargo xtask fixture-daemon` runs `cargo build --locked --manifest-path crates/bkbusd-fixture/Cargo.toml`, copies `bkbusd-fixture` and the fixture `bkbus` to `target/fixture/bin/`, and prints `{"bkbusd": "target/fixture/bin/bkbusd-fixture", "bkbus": "target/fixture/bin/bkbus"}` (absolute paths). When `--locked` fails after a main-workspace dependency change, run `cargo update -w --manifest-path crates/bkbusd-fixture/Cargo.toml` and commit the lock; daemons take `--worker-exe` pointing at the main workspace's signed `bkbus-worker`.

Dev commands (fixture `bkbus` only): `bkbus dev requests | confirm-pairing <id> <code> [--decline] | approve <id> [--rows 0,2] | decline <id> [--rows …] | activate-action <nid> <aid> | inbox | trace <traceId or nodeId> | resume [--automation <id> | --participant <id> | --listener <grantee> <listenerId>]` (`resume` with no option resumes the bus). `approve` and `decline` call `dev.requests`, take the named request's rows (all, or those in `--rows`), and send `dev.decide { requestId, approve, rows: [{ index, shown }] }` with each row's `shown` value exactly as received. `dev.decide` is the single approve and decline method. If the result's `stale` is non-empty, the CLI prints the result and exits 1.

- [ ] **Step 1: failing tests.**
  - `dev_cli.rs` `approve_sends_back_fetched_shown`: against a recording owner server, the `dev.decide` params equal the rows of the preceding `dev.requests` response, byte for byte in canonical form.
  - `dev_cli.rs` `token_ttl_flag_reaches_limits`: `bkbusd-fixture --token-ttl-ms 2000` issues trace tokens that `dev.trace` reports `stale` after 2 s of real time (a wake's token presented on a publish).
  - `dev_cli.rs` `stale_result_exits_1`: a scripted server answers `dev.decide` with `stale: [1]` → exit 1 and the result on stdout.
  - `dev_cli.rs` `partial_group_approval_refused`: `approve <group> --rows 0` → `not-permitted` (07a), exit 1.
  - `agent_flow.rs` (§17.4, real wake from 09): start `bkbusd-fixture` in a short temp home; two `TestClient`s pair as `gmailtray-starred` and `tasktray-create` through `bkbus dev requests` and `dev confirm-pairing`; both register; TaskTray serves `task.create`. Then through the fixture `bkbus` only: `catalogue --summary`, `catalogue --topic com.bearingkind.gmailtray/mail.starred`, `automation test` with `example-1` as `--event` (`would-accept`), `automation propose`, `dev requests`, `dev approve`. GmailTray publishes `mail.starred`; TaskTray receives a `wake` of `task.create` with `{"title":"Re: invoice","notes":"Gmail thread t_1"}` and acks; `automation status starred-to-task` reports `approved` with `recent[0].outcome == "ok"`.
- [ ] **Step 2: run.** `cargo xtask sign && cargo xtask fixture-daemon && cargo test --manifest-path crates/bkbusd-fixture/Cargo.toml`. Expected: FAIL.
- [ ] **Step 3: implement** the fixture package, `bkbus_cli::dev`, the `bkbusd` library split, and the xtask subcommand.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10b: fixture daemon workspace, bkbus dev, §17.4 flow`

### Task 6: release check

**Files:**
- Create: `crates/bkbusd/tests/release_check.rs` (`#[ignore]`d; run with `BKBUSD_EXE` set)
- Modify: `xtask/src/main.rs` (`release-check`)

`cargo xtask release-check` does, in order, and fails on the first failure:
1. `cargo build --release -p bkbusd -p bkbus-worker -p bkbus-cli` (no features) and `cargo xtask sign target/release/bkbus-worker`.
2. `cargo build -p bkbusd --features bkbus-core/dev-approval` **must fail**, and its output must contain `dev-approval in a production daemon`. The same for `--features bkbus-owner/dev-approval`.
3. `cargo tree -p bkbusd -e features --target all` must not contain `dev-approval`.
4. `BKBUSD_EXE=target/release/bkbusd cargo test -p bkbusd --test release_check -- --ignored`.
5. `strings target/release/bkbus` contains no `dev.` method name (a hygiene check of the client only; the daemon checks above are what count).

`release_check.rs` starts the given production daemon in a short temp home and uses a **raw** client (`tokio-tungstenite` over a `UnixStream` as the same UID, not `bkbus`):
- `every_dev_method_absent`: each name in the fixture contract list (`dev.requests`, `dev.confirmPairing`, `dev.decide`, `dev.activateAction`, `dev.inbox`, `dev.trace`, `dev.resume`, plus the retired `dev.approve` and `dev.decline`) with valid-looking params gets `-32601`.
- `pending_pairing_stays_pending`: a `TestClient` (the `testing` feature of `bkbus-api` is linked only into this test binary, not the daemon under test) pairs up to its code; the raw client sends `dev.confirmPairing` with the right pairing ID and code → `-32601`; the component sends `pairConfirm` and gets no `paired: true` within 3 s; a new connection's `hello` reports it unpaired.
- `pending_proposal_stays_pending`: the raw client proposes an inline automation that names no other participant (a minimal JS module with a dispatch handler, its own topic and a `notify` request), sends `dev.decide` approving every row with plausible `shown` values → `-32601`; `automation.status` still reports `proposed` with every row `pending`.

- [ ] **Step 1: write the tests and the xtask step.** **Step 2: run** `cargo xtask release-check`. Expected: FAIL (no subcommand). **Step 3: implement.** **Step 4: run.** Expected: PASS. **Step 5: commit.** `10b: release check against production bkbusd`

## Section acceptance

```bash
cargo xtask jsrt && cargo xtask fixtures && cargo xtask sign
cargo test -p bkbus-owner -p bkbus-cli -p bkbusd
cargo test -p bkbus-owner --features dev-approval --test methods_dev --test dev_pairing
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
"Slice simplifications" and "Processes") against docs/spec.md §13.2, §13.6, §13.7 and Appendix B.4. Work read-only. Look for:
an accept path that reaches the WebSocket upgrade without 08a's admission; a stale-socket path that can unlink a live socket or
follow a symlink; a request envelope or params type that accepts an unknown member at any level; a local filename that reaches a
request; a way for production bkbusd to link dev-approval, or for the release check to pass while a dev method or approval path
exists; dev approve/decline sending anything other than the fetched shown values. Report numbered findings with severity,
file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/10b-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the last commit:
- 11 uses `cargo xtask fixture-daemon`: `target/fixture/bin/bkbusd-fixture` and `target/fixture/bin/bkbus` (paths printed as JSON), passes `--worker-exe` to the signed main-workspace worker, `--token-ttl-ms` for its token-expiry test, and may set `BKBUS_OWNER_SOCKET`.
- The non-dev owner method names go into the owner-CLI amendment (gaps #27, #28 and "proposal group size"); `dev.*` stays fixture contract, to be removed by the macOS app plan.
- `cargo xtask release-check` is part of every later release gate.

Spec gaps this unit hits (rows in `spec-gaps.md`): #28 (non-dev method names), "short socket fallback" (shared with 08a), "proposal group size" (new, unnumbered).
