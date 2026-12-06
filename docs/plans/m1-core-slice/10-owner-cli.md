# 10. Owner socket and `bkbus` CLI

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:executing-plans to implement this section task by task. Read `handoff.md`, `00-architecture.md` and this file first. Steps use checkboxes (`- [ ]`).

**Goal:** the owner channel of §13.2/§13.6 for the slice. It has three parts:
- a Unix-socket server (`bkbus-owner`) carrying JSON-RPC 2.0 over WebSocket without TLS, open only to the owner's UID;
- the `OwnerOps` behind it: catalogue, guide, check, dry run, propose, status, export, and the narrowing actions;
- the `bkbus` CLI, which reads every local input itself and prints JSON for every command.

A `dev-approval` feature adds the `dev.*` methods that stand in for the Owner UI.

**Architecture:** `bkbus-owner` is transport only: socket, UID check, WebSocket and the JSON-RPC dispatch table. All logic lives in `bkbus-core::owner` (new modules `catalogue.rs`, `dryrun.rs`, `proposals.rs`, `guide.rs`, `dev.rs`). Those modules read the router's state through a snapshot and make changes through router commands, so the actor stays the only writer (00). `bkbus-cli` is a thin client: it builds requests, reads files and writes output.

**Tech stack:** tokio, tokio-tungstenite 0.30, clap 4 (derive), serde_json; no TLS on this socket.

**Spec:** §13.2, §13.6, §9.6, §11.3, §12.4, Appendix E, §17.4. Amendments: none.

## Global constraints

- Socket: macOS `~/Library/Application Support/bearingkind-bus-owner/owner.sock`, falling back to `~/.bearingkind-bus/owner/owner.sock` when the path is longer than 103 bytes (`sun_path` is 104 including NUL). Linux: `$XDG_RUNTIME_DIR/bearingkind-bus-owner/owner.sock`. The directory is mode `0700`, owned by the bus's UID, and contains nothing else. The socket is mode `0600`.
- A peer whose UID is not the bus's UID is closed before the WebSocket handshake. A WebSocket handshake with an `Origin` header is rejected (as §13.1 does for the API).
- **The bus never accepts a file-system path** on this socket (§13.6). Bundles travel as `{ files: { "<bundle path>": "<standard base64>" } }`, and events, actions and KV as JSON values.
- Reads without owner presence return metadata only (§13.6). The slice has no owner presence, so every read of payload-like content (payloads, `log` messages, error texts, `aborted.reason`, notification titles, bodies and `data`) is refused. **Exception:** the dry run returns its own draft's log and calls, because that content comes from the caller's own input, not from bus storage.
- Limits: proposals 10 per rolling hour, shared by every proposal source, and a group of up to 10 automations counts as one (§9.6, §13.6). Dry runs: 60 per rolling hour, one at a time (§13.6). Owner-socket messages: at most 8 MiB.
- Every CLI command prints exactly one JSON value on stdout, compact by default and pretty with `--pretty`, and exits 0 on success. On failure it prints `{ "error": { "code", "message" } }` on stdout and exits 1. Bad usage exits 2.
- `dev.*` methods and `bkbus dev …` exist only with cargo feature `dev-approval` on `bkbus-core`, `bkbus-owner` and `bkbus-cli`. Without it the method is unknown (JSON-RPC -32601), so a release build has no approval path.

## Review focus

1. **A path smuggled in place of content.** A request with a `path`, `dir` or `file` field in params must fail as invalid params (unknown field), never cause a read. Test in Task 2.
2. **Symlinks or `..` inside an automation directory.** The CLI refuses before sending (`invalid-bundle`, naming the entry), and the server's `Bundle::from_files` refuses too. Tests in Task 6 (CLI) and Task 4 (server).
3. **A dry run that never ends,** for example `while(true){}` or a stuck host call. It ends with `outcome: "timeout"` at the draft's `timeoutMs`, never later than the dispatch maximum, and the next dry run can start. Test in Task 4.
4. **Catalogue strings carrying control or bidi characters,** or examples over 4 KiB. Strings come back sanitized; an over-long example is replaced by `null`, with a marker counted in a new optional field `examplesOmitted`, which Appendix E permits. Test in Task 3.
5. **Two proposals of the same automation ID while one is pending.** The second supersedes the first, with no second consent screen. The status of the first reports `superseded` through a declined row with code `superseded`. Test in Task 5.

---

### Task 1: owner socket server and UID gate

**Files:**
- Create: `crates/bkbus-owner/Cargo.toml`, `crates/bkbus-owner/src/lib.rs`, `crates/bkbus-owner/src/socket.rs`, `crates/bkbus-owner/src/rpc.rs`
- Test: `crates/bkbus-owner/tests/socket.rs`

**Interfaces:**
- Consumes: `bkbus_core::Node`, `Node::owner() -> OwnerOps` (00); `bkbus_proto::BusError`, `ErrorCode::rpc_code()` (03).
- Produces:
  - `pub fn owner_socket_path() -> PathBuf` (platform default with fallback);
  - `pub async fn serve(node: Node, path: PathBuf) -> Result<OwnerServer, OwnerError>`, where `OwnerServer` has `pub async fn shutdown(self)`;
  - `pub struct PeerInfo { pub uid: u32, pub pid: Option<i32>, pub exe: Option<PathBuf> }`, passed to `OwnerOps` as the proposer hint (§9.6).

- [ ] **Step 1: write failing tests**

```rust
#[tokio::test] async fn creates_private_dir_and_socket() {            // §13.6
    let t = TestNode::new().await; let dir = t.tmp.join("o"); let p = dir.join("owner.sock");
    let s = bkbus_owner::serve(t.node.clone(), p.clone()).await.unwrap();
    assert_eq!(mode(&dir), 0o700); assert_eq!(mode(&p), 0o600);
    s.shutdown().await;
}
#[tokio::test] async fn refuses_existing_dir_with_wrong_mode() {
    let t = TestNode::new().await; let dir = t.tmp.join("o"); std::fs::create_dir(&dir).unwrap(); chmod(&dir, 0o755);
    assert!(bkbus_owner::serve(t.node.clone(), dir.join("owner.sock")).await.is_err());
}
#[tokio::test] async fn rejects_origin_header() {
    let (t, s, p) = started().await;
    let err = ws_connect(&p, &[("Origin", "https://evil.example")]).await.unwrap_err();
    assert!(err.to_string().contains("403"));
}
#[tokio::test] async fn unknown_method_and_batch() {
    let (_t, _s, p) = started().await; let mut c = ws_connect(&p, &[]).await.unwrap();
    assert_eq!(call_raw(&mut c, r#"{"jsonrpc":"2.0","id":1,"method":"nope"}"#).await["error"]["code"], -32601);
    assert_eq!(call_raw(&mut c, r#"[{"jsonrpc":"2.0","id":1,"method":"guide"}]"#).await["error"]["code"], -32600);
}
#[test] fn fallback_path_when_too_long() {
    assert!(path_for_home("/Users/".to_string() + &"x".repeat(90)).ends_with(".bearingkind-bus/owner/owner.sock"));
}
```
The UID gate is checked by a unit test of `accept_peer(uid_of_peer, own_uid) -> bool`. A real foreign-UID connection can't be made in CI; record that in the test as a comment.

- [ ] **Step 2: run.** `cargo test -p bkbus-owner --test socket`. Expected: compile failure (crate is empty).
- [ ] **Step 3: implement.** `serve` creates the directory with `0700`, or verifies an existing one (owner UID, mode exactly `0700`, refusing otherwise). It removes a stale socket file only if it is a socket, binds, then `chmod 0600`. For each accepted stream it reads `peer_cred()` and closes on a UID mismatch. On macOS it reads the PID with `getsockopt(LOCAL_PEERPID)` and the executable with `proc_pidpath`; on Linux with `SO_PEERCRED` and `/proc/<pid>/exe`. The PID and path are hints only. The WebSocket upgrade uses `accept_hdr_async`, rejecting a request that carries `Origin` with 403, and sets the maximum message size to 8 MiB. `rpc.rs` parses each text frame strictly (`bkbus_json::parse`): an array means -32600 (no batches), a missing `jsonrpc: "2.0"` means -32600, and dispatch goes to a `match` on the method name. A `BusError` maps to `{ code: rpc_code, message, data: { code: as_str, ...data } }` (Appendix B.4).
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10: owner socket server, UID gate, JSON-RPC framing`

### Task 2: method table and parameter types

**Files:**
- Create: `crates/bkbus-proto/src/owner.rs` (re-exported from `bkbus-proto`), `crates/bkbus-owner/src/methods.rs`
- Test: `crates/bkbus-owner/tests/methods.rs`

**Interfaces:**
- Produces, in `bkbus_proto::owner`, all `#[serde(rename_all = "camelCase", deny_unknown_fields)]`:
  - `FilesParam { files: BTreeMap<String, String> }` (base64 contents)
  - `CatalogueParams { summary: bool, participant: Option<String>, topic: Option<String>, entry: Option<String> }`
  - `CatalogueSummary { catalogue_version: u32, node: String, participants: Vec<SummaryParticipant { id, name, verified, active, topics: Vec<{ name, mode, schema_version, doc }>, wake_entries: Vec<{ target, version, doc }> }> }`
  - `CheckParams { automation: FilesParam }`
  - `TestParams { automation: FilesParam, input: DryRunInput, kv: Option<BTreeMap<String, Value>> }`
  - `ProposeParams { automations: Vec<ProposedAutomation { automation: FilesParam, replaces: Option<String> /* content hash */ }>, title: Option<String> }`
  - `IdParams { id: String }`
  - `AutomationExport { id: String, content_hash: Hash, files: BTreeMap<String, String> }`
  - `Guide { manifest_schema: Value, wit: String, javascript_types: String, limits: Value }`

Method names (the spec doesn't name them; this section defines them, and a later amendment adds them to Appendix E):

| Method | Params → Result | Owner presence (§13.2) |
|---|---|---|
| `catalogue` | `CatalogueParams` → `Catalogue` or `CatalogueSummary` | none |
| `guide` | `{}` → `Guide` | none |
| `automation.check` | `CheckParams` → `CheckResult` | none |
| `automation.test` | `TestParams` → `DryRunResult` | none |
| `automation.propose` | `ProposeParams` → `ProposeResult` | none (it is a proposal) |
| `automation.status` | `IdParams` → `AutomationStatus` | none |
| `automation.export` | `IdParams` → `AutomationExport` | none (the owner's own code; not payload-like) |
| `automation.disable` | `IdParams` → `{}` | none: reversible narrowing |
| `bus.pause` | `{}` → `{}` | none: reversible narrowing |
| `dev.*` (Task 7) | | feature `dev-approval` only |

- [ ] **Step 1: failing tests.** `params_reject_unknown_fields`: `automation.check` with `{"dir":"/etc"}` gives -32602. `catalogue_params_default`: `{}` deserializes to `summary=false` with every selector `None`. `files_must_be_base64`: invalid base64 gives -32602 with the entry path in the message.
- [ ] **Step 2: run.** Expected: FAIL.
- [ ] **Step 3: implement** the types and `methods::dispatch(ops: &OwnerOps, peer: &PeerInfo, method: &str, params: Value) -> Result<Value, RpcError>`. It decodes `FilesParam` into a `Bundle` with `Bundle::from_files(…, &BundleLimits::default())` before calling into `OwnerOps`.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10: owner method table and parameter types`

### Task 3: catalogue and guide

**Files:**
- Create: `crates/bkbus-core/src/owner/mod.rs`, `owner/catalogue.rs`, `owner/guide.rs`, `crates/bkbus-proto/schemas/automation-manifest.schema.json`, `sdk/listener/index.d.ts`
- Test: `crates/bkbus-core/tests/owner_catalogue.rs`

**Interfaces:**
- Consumes, from section 07:
  - `Node::snapshot(&self) -> Arc<NodeSnapshot>`, the router's read-only view with participants (with active state and provenance), active `ValidatedTopic`s and `ValidatedEntry`s, approved automations (manifest, content hash, enabled, topics), grants and pending requests;
  - `Limits` (07, `bkbus_core::limits`; `NodeConfig.limits` in 00).
- Produces:
  - `OwnerOps::catalogue(&self, p: CatalogueParams) -> Result<Value, BusError>`, which returns a serialized `CatalogueSummary` when `p.summary`, otherwise a `Catalogue` restricted to the selector;
  - `OwnerOps::guide(&self) -> Guide`.

- [ ] **Step 1: failing tests.** Use a `TestNode` with the C.1 TaskTray fixture registered and `dev.approve` used to grant `agent-tasks` (07's `testing` helpers).

```rust
#[tokio::test] async fn full_catalogue_matches_appendix_e() {
    let c: Catalogue = serde_json::from_value(ops.catalogue(Default::default()).await.unwrap()).unwrap();
    assert_eq!(c.catalogue_version, 1);
    let t = &c.participants[0].topics.iter().find(|t| t.name == "com.bearingkind.tasktray/task.created").unwrap();
    assert_eq!(t.schema.root, "bundle:/schemas/task.json#");
    assert!(t.schema.resources.contains_key("bundle:/schemas/task.json"));
    assert_eq!(t.views["summary"], vec!["taskId","title","attributes","revision"]);
    assert!(t.views.contains_key("full"));
    assert_eq!(t.policy.triggerable_by, "publisher-only");                   // defaults filled in (Appendix E)
    assert_eq!(c.participants[0].wake_entries[0].target, "com.bearingkind.tasktray/task.update");
}
#[tokio::test] async fn summary_has_only_ids_names_modes_doc() { /* no schema, views, policy or examples keys in the JSON */ }
#[tokio::test] async fn selector_topic_returns_one_topic() { /* --topic X → one participant, one topic, no entries */ }
#[tokio::test] async fn strings_sanitized_and_examples_capped() {             // §13.6, Review focus 4
    // register a fixture whose doc contains "\u{202E}evil" and an example of 5 KiB
    assert!(!doc.contains('\u{202E}')); assert_eq!(t.examples.as_ref().unwrap()[0], Value::Null);
}
#[tokio::test] async fn catalogue_never_contains_payload_like_content() {   // §13.6: metadata only
    // after a publish and a notify: serialize the catalogue and assert the payload's subject and notification title strings are absent
}
#[test] fn guide_contents() {
    let g = ops.guide(); assert!(g.wit.starts_with("package bearingkind:bus@1.0.0;"));
    assert!(g.javascript_types.contains("interface ActContext"));
    assert_eq!(g.limits["payloadBytes"], 65536);
    // the manifest schema accepts every automation fixture and rejects an unknown field
    for f in fixture_automation_manifests() { assert!(validate_with(&g.manifest_schema, &f)); }
}
```
- [ ] **Step 2: run.** `cargo test -p bkbus-core --test owner_catalogue`. Expected: FAIL.
- [ ] **Step 3: implement.** `catalogue.rs` builds `Catalogue` from the snapshot. Each topic's `schema`/`resultSchema` comes from `CompiledSchema::export()`. `views` include `full` with every field. `policy` is the effective policy with defaults resolved to values (not symbolic). Every participant-written string passes `sanitize_display`. Examples whose canonical form exceeds 4 096 bytes become `null`, with the count in `examplesOmitted`. Selectors filter by exact participant ID, full topic name and `<participant>/<entry>` target.

  `guide.rs` builds the guide:
  - `wit` from `include_str!("../../../../wit/bearingkind-bus/bus.wit")`;
  - `javascript_types` from `include_str!` of `sdk/listener/index.d.ts`, which this task writes: the §9.3 binding interfaces and the Appendix A `Envelope`, `BusError`, `Notification`, `NotificationAction`, `Unchanged`, `Remove` and `PipeAbort` declarations, verbatim from the spec;
  - `manifest_schema` from the JSON Schema of `AutomationManifest` (Appendix C), authored in this task with `additionalProperties: false` at every object level;
  - `limits` with the automation-relevant §13.7 values: `payloadBytes`, `kvNamespaceBytes`, `linearMemoryBytes`, `bundle` (compressed, expanded, entries), `dispatchTimeoutMs` (default and max), `kvOpsPerSecond`, `invocationsPerMinute`, `logMessageBytes` 1024, `logMessagesPerInvocation` 100, `proposalsPerHour` 10, `dryRunsPerHour` 60, `notification` (title 80, body 300, actions 3, label 32, data 4096).
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10: catalogue (Appendix E), summary, selectors, guide`

### Task 4: check and dry run

**Files:**
- Create: `crates/bkbus-core/src/owner/dryrun.rs`, `owner/check.rs`
- Test: `crates/bkbus-core/tests/owner_dryrun.rs`

**Interfaces:**
- Consumes, from section 06 (through 07's `Node`): `DryRunRequest { kind, files, entry, handler, timeout, recorder: Arc<dyn HostCallRouter>, time_zone, utc_offset_minutes }`, `DryRunReport { compile, invocation: Option<InvocationReport> }`, `HostCallRouter`, `InvocationTicket`. The pool runs the draft in a fresh worker of a temporary `GranteeId::DryRun(<ulid>)` and never reuses a production worker or the cache.
- Consumes, from section 07: `Node::dry_run(&self, req: DryRunRequest) -> DryRunReport` (forwards to the pool), `Node::compile_draft(&self, kind, files, entry) -> Result<HandlerSet, CompileError>`, `Node::snapshot()`, `RequestSet::from_draft`, and `authz::judge(snapshot: &NodeSnapshot, caller: &Grantee, op: &ActCall, assume_requested: &RequestSet) -> Result<(), BusError>`, the §11.5 procedure without step 7, rate limits or state changes. It applies steps 0 (sizes), 3, 4, 6, 8, 9 and the implicit right of step 5.
- Produces:
  - `OwnerOps::automation_check(&self, bundle: Bundle) -> CheckResult`;
  - `OwnerOps::automation_test(&self, bundle: Bundle, input: DryRunInput, kv: Option<BTreeMap<String, Value>>) -> Result<DryRunResult, BusError>`.

- [ ] **Step 1: failing tests.** Use the §17.4 fixtures (03): `conformance/fixtures/participants/gmailtray-starred/` (`mail.starred`) and `participants/tasktray-create/` (`task.create`, `maxPerHour: 30`), registered on a `TestNode::with_pool(..)` (real workers); automations from `conformance/fixtures/automations/`.

```rust
#[tokio::test] async fn dry_run_starred_to_task_records_one_wake() {        // §17.4 step 3
    let r = ops.automation_test(bundle("starred-to-task"), event("mail.starred", example(0)), None).await.unwrap();
    assert_eq!(r.outcome, "ok");
    assert_eq!(r.calls.len(), 1);
    assert_eq!(r.calls[0], json!({"call":"wake","target":"com.bearingkind.tasktray/task.create",
        "payload":{"title":"Re: invoice","notes":"Gmail thread t_1"},"result":"would-accept"}));
    assert!(r.kv_after.is_empty());
}
#[tokio::test] async fn handler_sees_only_requested_fields() {             // §7.2, §17.4 fixture
    // automation "starred-to-task-probe" wakes with notes = Object.keys(event.payload).sort().join(",")
    let r = ops.automation_test(bundle("starred-to-task-probe"), event("mail.starred", example(0)), None).await.unwrap();
    assert_eq!(r.calls[0]["payload"]["notes"], "subject,threadId");
}
#[tokio::test] async fn dry_run_performs_nothing() { /* afterwards: no wake key, no inbox row, no KV change, no trace record in the store */ }
#[tokio::test] async fn not_requested_is_not_granted_policy_forbids_and_invalid() {   // Appendix E judging
    // wake to an entry not in requests → {"refused":"not-granted"}; wake to an entry with wakeableBy "self" → policy-forbids;
    // payload missing "title" → {"refused":"invalid-payload"}; publish to own declared topic without request → "would-accept"
}
#[tokio::test] async fn refused_then_throw_is_refused_downstream() { /* awaited refused wake → outcome "refused-downstream" */ }
#[tokio::test] async fn infinite_loop_times_out_and_pool_recovers() {      // Review focus 3
    let r = ops.automation_test(bundle("spin"), ev(), None).await.unwrap(); assert_eq!(r.outcome, "timeout");
    assert_eq!(ops.automation_test(bundle("starred-to-task"), ev(), None).await.unwrap().outcome, "ok");
}
#[tokio::test] async fn kv_seed_and_after() { /* --kv {"n":1}; handler cas n 1→2; kvAfter {"n":2}; calls include {"call":"kv","op":"compareAndSet","key":"n"} */ }
#[tokio::test] async fn input_validated_against_active_schema() { /* payload missing a required field → Err(invalid-payload), nothing run */ }
#[tokio::test] async fn action_input_needs_action_handler() { /* DryRunInput::Action on a module without notificationAction → outcome "error" */ }
#[tokio::test] async fn sixty_per_hour_then_rate_limited() { /* with a test clock: the 61st within an hour → rate-limited with retryAfterMs */ }
#[tokio::test] async fn check_reports_problems() {
    // unknown topic → problem {path:"subscribe[0].topic", code:"unknown-topic"}; view not grantable → policy-forbids;
    // module missing → invalid-bundle; module lacks a dispatch handler for a dispatch subscription → invalid-bundle
    assert!(ops.automation_check(bundle("starred-to-task")).await.ok);
}
#[tokio::test] async fn bundle_with_dotdot_refused() { /* Bundle::from_files with "../x" → invalid-bundle (Review focus 2) */ }
```
- [ ] **Step 2: run.** Expected: FAIL.
- [ ] **Step 3: implement.**
  - **check:** `validate_automation`, then each subscription against the snapshot (topic exists, view or `full` permitted by `grantableViews` for the capability derived from the mode, `fields` within the view, at least one `schemaVersions` entry matching the active version or one with the same restricted view hash, §6.5); each `wake` or `trigger` request (target exists, `wakeableBy`/`triggerableBy` admit an automation); then compile through `Node::compile_draft` and require handlers for the subscribed modes (Appendix A). Every problem goes into `CheckResult.problems` with a JSON-pointer-like `path`; nothing stops at the first problem.
  - **dry run** follows the paragraph after Appendix E:
    - Validate the input payload against the topic's **active** schema with a fresh `StepMeter`, then project it to the subscription's view and `fields`.
    - Synthesize `DeliveredEnvelope`: a new ULID, `source` from the input or else the topic's publisher with its real `verified`, `time` now, `expiresAt` +15 min, `trace { traceId: new, hops: 0 }`.
    - For an action input, synthesize `NotificationAction { notificationId: "dryrun", actionId, data, trace }`.
    - Judge as `Grantee::Automation(<id>)` with the draft's own topics present; the worker itself runs as `GranteeId::DryRun(<ulid>)` (06). `DryRunRecorder` (in `owner/dryrun.rs`) implements `HostCallRouter`, is passed as `DryRunRequest.recorder`, and records every host call. `act` calls are judged by `authz::judge` with `assume_requested` = `RequestSet::from_draft` (the draft's requests plus its derived subscription requests); the result is `"would-accept"` or `{ refused: code }`, and the guest gets the same reply a granted call would (`ActReply::Id("dryrun-<n>")` for wakes and publishes) or the refusal. Recorded wakes, publishes and notifies are never performed.
    - KV lives in the recorder's `BTreeMap` seeded from `kv` (`KvGet`/`KvList` host calls and `KvSet`/`KvDelete`/`KvCompareAndSet` acts); quota and key rules match §9.4.
    - Logs come from `DryRunReport.invocation.logs`; a compile failure in `DryRunReport.compile` gives outcome `error` with the load reason.
    - Deadline: `min(timeoutMs or 1 000, 5 000)` ms.
    - Outcome: `refused-downstream` when the handler failed after its last `act` call was refused (§8.6 list of codes); `timeout` at the deadline; `trap`/`error` as the runtime reports them.
    - A per-node `Semaphore(1)` serializes dry runs; a rolling window allows 60 per hour.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10: automation check and dry run (Appendix E judging)`

### Task 5: propose, status, export, disable, pause

**Files:**
- Create: `crates/bkbus-core/src/owner/proposals.rs`
- Test: `crates/bkbus-core/tests/owner_proposals.rs`

**Interfaces:**
- Consumes, from section 07, router commands as `Node` methods (07 Interfaces):
  - `propose(&self, p: ProposeInput) -> Result<ProposeResult, BusError>`. It validates every member, checks the group size, consumes the 10-per-hour window, computes `stale`, creates one pending automation-group request per call with one row per derived and explicit request, and rejects at once (§11.3, automations) a request naming a missing topic or entry or one a policy forbids.
  - `automation_status(&self, id)`, `automation_export(&self, id) -> Result<(Hash, BTreeMap<String, Vec<u8>>), BusError>`, `disable_automation(&self, id)`, `pause(&self)`.
- Produces:
  - `OwnerOps::automation_propose(&self, p: ProposeParams, peer: &PeerInfo) -> Result<ProposeResult, BusError>`
  - `OwnerOps::automation_status(&self, id: &str) -> Result<AutomationStatus, BusError>`
  - `OwnerOps::automation_export(&self, id: &str) -> Result<AutomationExport, BusError>`
  - `OwnerOps::automation_disable(&self, id: &str) -> Result<(), BusError>`
  - `OwnerOps::pause(&self) -> Result<(), BusError>`

- [ ] **Step 1: failing tests.**

```rust
#[tokio::test] async fn propose_group_is_one_proposal() {                   // §13.6
    let r = ops.automation_propose(group(&["lupe-mail-js","agent-tasks","review-ready"], Some("Mail to review")), &peer()).await.unwrap();
    assert_eq!(r.proposals.len(), 3); assert!(r.proposals.iter().all(|p| !p.stale));
    assert_eq!(dev_requests(&t).await.iter().filter(|q| q.kind == "automation-group").count(), 1);
}
#[tokio::test] async fn eleven_in_group_rejected() { /* invalid-manifest, message names the limit 10 */ }
#[tokio::test] async fn ten_per_hour_then_rate_limited() { /* 10 single proposals ok; 11th rate-limited; a group counts once */ }
#[tokio::test] async fn replaces_stale_hash_reported() {                    // §13.6 --replaces
    // approve v1, propose v2 replacing v1's hash → stale false; propose v3 replacing an old hash → stale true
}
#[tokio::test] async fn proposal_naming_missing_entry_rejected_now() { /* §11.3: unknown-entry, nothing queued */ }
#[tokio::test] async fn second_proposal_supersedes_pending() { /* Review focus 5 */ }
#[tokio::test] async fn status_reports_rows_and_refused_downstream() {
    let s = ops.automation_status("lupe-mail").await.unwrap();
    assert_eq!(s.state, "proposed"); assert!(s.rows.unwrap().iter().all(|r| r.state == "pending"));
    // after dev approve, a target disabled and one event: refusedDownstream.last24h == 1, recent[0].outcome == "refused-downstream", recent[0].code == "participant-disabled"
}
#[tokio::test] async fn status_recent_has_no_texts() { /* a handler that throws "secret 42" → recent entries contain no "secret" */ }
#[tokio::test] async fn export_round_trips_content_hash() {
    let e = ops.automation_export("lupe-mail").await.unwrap();
    assert_eq!(Bundle::from_files(decode(e.files), &Default::default()).unwrap().hash(), e.content_hash);
}
#[tokio::test] async fn disable_applies_at_once_enable_is_not_offered() { /* §13.2: disable narrows; no owner method re-enables outside dev */ }
#[tokio::test] async fn pause_refuses_publish() { /* after pause, a session publish → bus-paused */ }
```
- [ ] **Step 2: run.** Expected: FAIL.
- [ ] **Step 3: implement.**
  - `automation_propose` decodes each `files` map into a `Bundle` and calls `Node::propose(ProposeInput { members: [(bundle, replaces)], title, origin: {"source": "owner-cli", "exe": peer.exe, "pid": peer.pid} })`. The rules (validation, at most 10 in a group, one token from the rolling 10-per-hour window per call whatever the group size, `stale = replaces.is_some() && replaces != current approved content hash`) are 07 Task 5's; these tests check them at the owner-socket boundary.
  - Status rows come from the router's record of the screen (`Node::automation_status`). The subscription and request `active`/`reason` fields come from the same eligibility checks 07 uses (§6.5, §10.1). `recent` holds the last 20 outcomes, as kinds and codes only.
  - Export wraps `Node::automation_export` into `AutomationExport`: the approved version's files exactly as approved. It refuses (`unknown-entry`, the closest B.4 code; see `spec-gaps.md`) for an ID with no approved version.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10: propose (groups, limit, replaces), status, export, disable, pause`

### Task 6: `bkbus` CLI

**Files:**
- Create: `crates/bkbus-cli/Cargo.toml` (bin `bkbus`), `src/main.rs`, `src/client.rs`, `src/dirread.rs`, `src/output.rs`
- Test: `crates/bkbus-cli/tests/cli.rs` (uses `assert_cmd`, and a `TestNode` with the owner socket in a temp dir; `BKBUS_OWNER_SOCKET` overrides the path)

**Interfaces:**
- Consumes: the method table of Task 2.
- Produces these commands. Each prints one JSON value.

```
bkbus catalogue [--summary] [--participant ID] [--topic NAME] [--entry PARTICIPANT/ENTRY]
bkbus guide
bkbus automation check <dir>
bkbus automation test <dir> (--event FILE | --action FILE) [--kv FILE]
bkbus automation propose <dir>... [--title T] [--replaces ID=HASH]...
bkbus automation status <id>
bkbus automation export <id> --out <dir> [--force]
bkbus automation disable <id>
bkbus pause
global: [--pretty] [--socket PATH]   (PATH also from BKBUS_OWNER_SOCKET)
```
`--event` and `--action` take a `DryRunInput` file (Appendix E), `--kv` an object file.

- [ ] **Step 1: failing tests.** `every_command_prints_json` runs each command and parses stdout as JSON. `missing_bus_prints_error_json`: no socket gives exit 1 and `{"error":{"code":"bus-unavailable",…}}`. `symlink_in_dir_refused_before_send`: exit 1 and code `invalid-bundle`, with no request reaching the server (asserted through a server-side call counter). `export_writes_files_and_verifies_hash`: the files are written, the stdout `contentHash` equals the recomputed bundle hash, and a non-empty `--out` without `--force` gives exit 1. `replaces_flag_parsed`: `--replaces lupe-mail=<hex>` reaches `replaces` on the matching automation by ID.
- [ ] **Step 2: run.** `cargo test -p bkbus-cli`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - `dirread::read_automation_dir(dir) -> Result<BTreeMap<String, Vec<u8>>, CliError>` walks with `symlink_metadata`, refuses symlinks, special files, `..` and absolute paths, and applies `BundleLimits` (256 entries, 4 MiB total) before sending. Bundle paths use `/` on every platform.
  - The client opens a plain WebSocket on the Unix socket (`tokio::net::UnixStream` plus `client_async`) with no `Origin` header.
  - Output uses `serde_json::to_writer` (compact) or `to_writer_pretty`.
  - Export writes each file under `--out`, creating directories, after checking that the recomputed hash equals `contentHash`.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10: bkbus CLI`

### Task 7: `dev-approval` methods

**Files:**
- Create: `crates/bkbus-core/src/owner/dev.rs` (`#[cfg(feature = "dev-approval")]`), `crates/bkbus-cli/src/dev.rs`
- Test: `crates/bkbus-core/tests/owner_dev.rs` (`required-features = ["dev-approval"]`)

**Interfaces:**
- Consumes, from 07 (each behind the same feature): `Node::dev_requests()`, `Node::dev_decide(request_id, rows: Option<Vec<usize>>, approve: bool)`, `Node::dev_activate_action(notification_id, action_id)`, `Node::dev_inbox()`, `Node::dev_trace(id)`, `Node::dev_resume(what: Resume)`. From 08: `Node::pending_pairings()` and `Node::confirm_pairing(pairing_id, code, approve)`. 07 writes the same grant, placement and audit records the Owner UI will write.
- Produces these `OwnerOps` methods and owner-socket methods `dev.requests`, `dev.confirmPairing`, `dev.approve`, `dev.decline`, `dev.activateAction`, `dev.inbox`, `dev.trace`, `dev.resume`:

```rust
#[cfg(feature = "dev-approval")]
impl OwnerOps {
    pub async fn dev_requests(&self) -> Vec<DevRequest>;   // { id, kind: "pairing"|"consent"|"automation-group", grantee, code?: String /* pairing code */, rows: Vec<DevRow { index, request: Request, fields?: Vec<String>, shown_hashes: Value }> }
    pub async fn dev_confirm_pairing(&self, pairing_id: &str, code: &str, approve: bool) -> Result<(), BusError>;   // 08's Node::confirm_pairing; fails on a code mismatch
    pub async fn dev_approve(&self, request_id: &str, rows: Option<Vec<usize>>) -> Result<(), BusError>;   // None = every row
    pub async fn dev_decline(&self, request_id: &str, rows: Option<Vec<usize>>) -> Result<(), BusError>;
    pub async fn dev_activate_action(&self, notification_id: &str, action_id: &str) -> Result<(), BusError>;
    pub async fn dev_inbox(&self) -> Vec<InboxEntry>;      // { notificationId, notifier, title, body?, actions, data?, state }
    pub async fn dev_trace(&self, id: &str) -> Vec<TraceNodeInfo>;   // a trace ID, or any node ID in it (event, wake, notification, action)   // { id, kind: "event"|"wake"|"notification"|"action", generation, causedBy?, hops, chain: Vec<(grantee, listenerId)>, topic?, target? }
    pub async fn dev_resume(&self, what: Resume) -> Result<(), BusError>;   // Resume { Bus, Automation(id), Participant(id), Listener { grantee, listener_id } }
}
```
CLI: `bkbus dev requests | confirm-pairing <id> <code> [--decline] | approve <id> [--rows 0,2] | decline <id> [--rows …] | activate-action <nid> <aid> | inbox | trace <traceId or nodeId> | resume [--automation <id> | --participant <id> | --listener <grantee> <listenerId>]` (`resume` with no option resumes the bus).

`dev_requests` merges 08's `Node::pending_pairings()` (as `kind: "pairing"`, `code` set, no rows) with 07's `Node::dev_requests()`. `dev_approve`/`dev_decline` call `Node::dev_decide(request_id, rows, true | false)`; a pairing ID is refused there with `NotPermitted` (use `dev_confirm_pairing`).

- [ ] **Step 1: failing tests.**
  - `approve_writes_grant_with_shown_hashes`: after approval, `grants()` of the automation holds a wake grant whose `entryContract.schemaHash` equals the row's `shown_hashes`.
  - `partial_decline_declines_version`: §9.6, partial activation never happens; status `declined`, with rows showing which were declined.
  - `activate_action_runs_handler_new_generation`: §12.1; the trace shows the action node with `hops: 0` and a new generation.
  - `release_build_has_no_dev_methods`: a separate test built without the feature sends `dev.approve` and gets -32601.
- [ ] **Step 2: run.** `cargo test -p bkbus-core --features dev-approval --test owner_dev`. Expected: FAIL.
- [ ] **Step 3: implement** as thin calls into 07's dev commands. `bkbus-owner` and `bkbus-cli` forward the feature to `bkbus-core/dev-approval`.
- [ ] **Step 4: run.** Expected: PASS, with and without the feature.
- [ ] **Step 5: commit.** `10: dev-approval owner methods and CLI`

## Section acceptance

- `cargo test -p bkbus-owner -p bkbus-cli -p bkbus-core --features dev-approval` passes, and `cargo test -p bkbus-owner -p bkbus-cli` passes without the feature.
- `cargo build --release -p bkbus-cli` with no features: `strings target/release/bkbus | grep -c 'dev\.approve'` prints 0.
- The §17.4 flow runs through the CLI against a `TestNode` (a script in `crates/bkbus-cli/tests/agent_flow.rs`): catalogue → test with the topic's first example → propose → `dev approve` → publish → wake received. Section 11 repeats it end to end.

## Sol review

```bash
ART=$(mktemp -d); git diff <section-start>..HEAD > $ART/diff
printf 'Review section 10 of docs/plans/m1-core-slice (owner socket and bkbus CLI) against docs/spec.md §13.2, §13.6, §9.6, Appendix E. The diff is at %s/diff. Focus: no path ever accepted, UID gate, metadata-only reads, dry-run judging rules, proposal limits, dev-approval absent from release builds. Report numbered findings with severity and location.\n' $ART > $ART/prompt.md
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o $ART/report.md - < $ART/prompt.md > $ART/log 2>&1
```
Verify every finding and record each disposition in `reviews/10-sol.md`.

## Handoff

Update `handoff.md`:
- The owner-socket method names defined here go into an amendment adding them to Appendix E, together with the gaps below.
- `dev.*` must be removed by the macOS app plan; it is listed there.

Spec gaps found (tracked in `spec-gaps.md`):
1. No B.4 code says "needs owner presence". The slice uses `not-permitted` with `data.reason = "owner-presence-required"`.
2. The `--summary` format isn't defined in Appendix E. `CatalogueSummary` is defined here.
3. Owner-socket method names aren't in the spec.
4. Export of an unknown ID has no fitting code; `unknown-entry` is used.
5. "Within limits" in dry-run judging is read as static limits (sizes, schema, notification limits), not rate windows.
6. The guide's "limits that apply to automations" is an enumerated list chosen here.
