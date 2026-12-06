# 10a. Owner operations (`OwnerOps`)

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:executing-plans to implement this unit task by task. Read `handoff.md`, `00-architecture.md` and this file first. Steps use checkboxes (`- [ ]`).

**Goal:** the logic behind the owner channel of §13.2/§13.6, as `OwnerOps` in `bkbus-core::owner`: catalogue, guide, check, dry run, propose, status, export, disable, pause, and the fixture-only `dev_*` operations that stand in for the Owner UI. No transport: 10b puts these behind the owner socket and the `bkbus` CLI. Every test here calls `OwnerOps` directly on a `TestNode`.

**Architecture:** `bkbus-core::owner` (modules `mod.rs`, `catalogue.rs`, `guide.rs`, `check.rs`, `dryrun.rs`, `proposals.rs`, `dev.rs`) reads the router's state through `Node::snapshot()` and changes it only through `Node` commands, so the actor stays the only writer (00). The owner-socket wire types live in `bkbus_proto::owner` so that `bkbus-cli`, which depends only on `bkbus-proto` (00), can use them. `PeerInfo` lives in `bkbus-core::owner`; 10b fills it from peer admission.

**Crates:** `bkbus-core` (module `owner/`), `bkbus-proto` (module `owner`), `sdk/listener/index.d.ts`, `crates/bkbus-proto/schemas/automation-manifest.schema.json`.

**Spec:** §13.2, §13.6, §9.6, §11.3, §11.5, §8.5, §12.4, Appendix E, Appendix C (`AutomationManifest`), §17.4. Amendments: none (the owner-CLI amendment for gaps #27 and #28 is written later; see Handoff).

**Prerequisites:** 07c merged (07a's actor, snapshot, proposals, supersession, status and approval binding; 07b's authorization; 07c's `judge`, `Node::compile_draft`, `Node::dry_run`, `Node::charge_dry_run`). 08a, 08b and 09 are **not** required: pairing rows, pairing conflicts and pairing confirmation are stubs that 10b Task 3 replaces, and no test here needs a delivered wake. Note the unit's base commit with `git rev-parse HEAD`, for the review diff.

## Global constraints

- **No file-system path is ever an input** (§13.6). `OwnerOps` takes bundles as bytes (`Bundle` or base64 file maps), events, actions and KV as JSON values. No `OwnerOps` method opens a file named by its caller.
- **Reads without owner presence return metadata only** (§13.6, §12.4). The slice has no owner presence, so no non-dev operation returns payload-like content: payloads, `log` messages, error texts, `aborted.reason`, notification titles, bodies and `data`. Two exceptions: the dry run returns its own draft's log and calls, because that content comes from the caller's own input; and the fixture-only `dev_inbox` and `dev_trace` expose payload-like data, which is why they exist only with `dev-approval` (00, finding #5).
- Limits: proposals 10 per rolling hour, a group of up to 10 counts as one (§9.6, §13.6; enforced by 07a). Dry runs: 60 per rolling hour (§13.7), persisted per gap #18, one at a time (06's single dry-run lane).
- Dry-run deadline: `min(timeoutMs or 1 000, 5 000)` ms, the dispatch default and maximum of §8.5.
- Every `dev_*` operation and every `Dev*` type is `#[cfg(feature = "dev-approval")]`. Only the fixture daemon (10b) and per-crate feature tests enable it (00 feature policy). Never run `--all-features`.

## Review focus

1. **Approval bound to what was shown.** `dev_decide` must pass the client's `ShownHashes` to 07a's grant-writing transaction unchanged. A row whose target changed between `dev_requests` and `dev_decide` is reported `stale` and nothing is written for it; in an automation group, one stale row leaves the whole group inactive. Tests in Task 5.
2. **A dry run that never ends,** for example `for(;;){}` or a stuck host call. It ends with `outcome: "timeout"` at the draft's deadline, never later than 5 000 ms, and the next dry run starts. Test in Task 3.
3. **`would-accept` read as a promise.** It is a prediction from `judge`'s static checks only (listed in Task 3). The recorder must never perform a wake, publish, notify or KV write against real state. Test in Task 3.
4. **Catalogue strings carrying control or bidi characters,** and examples at the 4 KiB boundary. Display strings come back sanitized; registration (03) already refuses an example over 4 096 bytes, so the catalogue test sits at that boundary. Test in Task 2.
5. **Summary carrying more than §13.6 allows.** `--summary` lists IDs, names, modes and `doc` only. Test in Task 2.

---

## Interfaces

**Consumes (00, 07a–c):** `Node::snapshot() -> Arc<NodeSnapshot>` and its accessors (00); from 07a: `Node::propose(ProposeInput)` with `members: Vec<(BTreeMap<String, Vec<u8>>, Option<Hash>)>` (decoded file maps; 07a charges the proposal window before `Bundle::from_files`), `automation_status` (assembled by 07a), `automation_export`, `disable_automation`, `pause`, and with `dev-approval` `dev_requests` and `dev_decide` (07a Task 5), `dev_resume`; `bkbus_core::DEV_APPROVAL` (07a); `TestNode`, `TestClock`, `FakeBackend`, `with_pool` (07a, feature `testing`); from 07c: `router::dryrun::{judge, RequestSet}` with `judge(snapshot, caller, op, assume_requested, draft: &ValidatedAutomation, handlers: &HandlerSet)` and its table of checks (07c Task 5), `Node::compile_draft` and `Node::dry_run` (no actor turn), `Node::charge_dry_run()` (persisted 60/h window), and with `dev-approval` `dev_activate_action`, `dev_inbox`, `dev_trace`; `DryRunRequest`, `DryRunReport`, `HostCallRouter`, `InvocationTicket` (06, 00); `validate_automation`, `Bundle::from_files`, `sanitize_display` (03); `CompiledSchema::export`, `StepMeter` (02).

**Produces:** `OwnerOps` with exactly the methods listed in 00 ("OwnerOps (10a)"), `PeerInfo`, `owner::decode_files`, and `bkbus_proto::owner`:

```rust
// bkbus_proto::owner. Every struct and enum: #[serde(rename_all = "camelCase", deny_unknown_fields)].
pub struct FilesParam { pub files: BTreeMap<String /* bundle-relative path */, String /* standard base64 */> }
pub struct CatalogueParams { #[serde(default)] pub summary: bool, pub participant: Option<String>, pub topic: Option<String>, pub entry: Option<String> }
pub struct CatalogueSummary { pub catalogue_version: u32 /* 1 */, pub participants: Vec<SummaryParticipant>, pub automations: Vec<SummaryAutomation> }
pub struct SummaryParticipant { pub id: String, pub name: String, pub topics: Vec<SummaryTopic>, pub wake_entries: Vec<SummaryEntry> }
pub struct SummaryAutomation { pub id: String, pub name: String, pub topics: Vec<SummaryTopic> }
pub struct SummaryTopic { pub name: String, pub mode: String, pub doc: String }
pub struct SummaryEntry { pub target: String /* "<participant>/<entry>" */, pub doc: String }
pub struct CheckParams { pub automation: FilesParam }
pub struct TestParams { pub automation: FilesParam, pub input: DryRunInput, pub kv: Option<BTreeMap<String, Value>> }
pub struct ProposeParams { pub automations: Vec<ProposedAutomation>, pub title: Option<String> }
pub struct ProposedAutomation { pub automation: FilesParam, pub replaces: Option<Hash /* content hash it was based on */> }
pub struct IdParams { pub id: String }
pub struct EmptyParams {}                                       // guide, bus.pause, dev.requests, dev.inbox
pub struct AutomationExport { pub id: String, pub content_hash: Hash, pub files: BTreeMap<String, String /* base64 */> }
pub struct Guide { pub manifest_schema: Value, pub wit: String, pub javascript_types: String, pub limits: Value }
// feature "dev-approval" (fixture contract, never Appendix E):
pub struct DevRequest { pub id: String, pub kind: DevRequestKind, pub grantee: String, pub code: Option<String>, pub rows: Vec<DevRow> }
pub enum DevRequestKind { Pairing, PairingConflict, Consent, AutomationGroup, LaunchTarget, Rename }   // kebab-case on the wire
pub struct DevRow { pub index: usize, pub request: Request, pub fields: Option<Vec<String>>, pub shown: ShownHashes }
pub struct ShownHashes(pub Value);                              // canonical object, contract "Approval binding"
pub struct DevDecision { pub request_id: String, pub approve: bool, pub rows: Vec<DevDecisionRow> }   // every row the client decides
pub struct DevDecisionRow { pub index: usize, pub shown: ShownHashes }                               // what that row showed
pub struct DevDecideResult { pub applied: Vec<usize>, pub stale: Vec<usize> }
pub struct DevConfirmPairingParams { pub pairing_id: String, pub code: String, pub approve: bool }
pub struct DevActivateActionParams { pub notification_id: String, pub action_id: String }
pub enum Resume { Bus, Automation { id: String }, Participant { id: String }, Listener { grantee: String, listener_id: String } }  // #[serde(tag = "what")]
pub struct InboxEntry { pub notification_id: String, pub notifier: String, pub title: String, pub body: Option<String>,
    pub actions: Vec<Value>, pub data: Option<Value>, pub state: String /* includes "failed-action" */, pub error: Option<String> }   // payload-like
pub struct TraceNodeInfo { pub id: String, pub kind: String /* event|wake|notification|action */, pub trace_id: String, pub generation: String,
    pub caused_by: Option<String>, pub hops: u32, pub chain: Vec<ChainEntry /* { grantee, listenerId } */>, pub topic: Option<String>,
    pub target: Option<String>, pub presented_by: Option<String>, pub token: Option<TokenState>, pub stale_parent: Option<String>,
    pub outcome: Option<String> }                                                                   // payload-like
pub enum TokenState { Valid, Stale, Forged, Unverifiable }      // kebab-case on the wire
```

```rust
// bkbus_core::owner
pub struct PeerInfo { pub uid: u32, pub pid: Option<i32>, pub exe: Option<PathBuf> }    // hints only (§9.6); 10b fills it
pub fn decode_files(f: &FilesParam) -> Result<BTreeMap<String, Vec<u8>>, BusError>;     // base64 only; invalid-bundle naming the entry
```

`decode_files` never interprets a key as a local path: it decodes values and returns the map. Path rules (no `..`, no absolute paths, `/` separators, entry count and size limits) are `Bundle::from_files`'s (03): check and test apply it in `OwnerOps`, and for proposals 07a applies it in its preparation step after charging the window.

---

### Task 1: owner module, wire types and `PeerInfo`

**Files:**
- Create: `crates/bkbus-proto/src/owner.rs` (re-exported as `bkbus_proto::owner`), `crates/bkbus-core/src/owner/mod.rs`
- Modify: `crates/bkbus-core/src/lib.rs` (`pub mod owner;`), `crates/bkbus-core/src/node.rs` (`Node::owner() -> OwnerOps`, the hook 00 lists)
- Test: `crates/bkbus-proto/tests/owner_types.rs`, unit tests in `owner/mod.rs`

- [ ] **Step 1: write failing tests.**
  - `every_owner_type_is_closed`: for each params type, a JSON object with one extra member fails to deserialize, at the top level and at every nested object level (`ProposeParams.automations[0]`, `ProposedAutomation.automation`, `TestParams.input` for both `DryRunInput` kinds, `DevDecision`, `DevDecision.rows[0]`, `Resume`). Add the extra member `"path": "/etc/passwd"` so the test reads as the attack it stands for.
  - `catalogue_params_default`: `{}` gives `summary = false` with every selector `None`.
  - `empty_params_closed`: `{}` deserializes to `EmptyParams`; `{"x":1}` fails.
  - `decode_files_names_bad_entry`: invalid base64 in `"src/index.js"` gives `invalid-bundle` whose message names `src/index.js`.
  - `decode_files_keeps_relative_keys`: `{"automation.json": …, "src/index.js": …}` decodes to the same two keys and bytes, and no file is opened (the test runs with the current directory set to a temp dir that holds a different `src/index.js`; the decoded bytes are the sent ones).
- [ ] **Step 2: run.** `cargo test -p bkbus-proto --test owner_types && cargo test -p bkbus-core --features testing owner::`. Expected: FAIL.
- [ ] **Step 3: implement** the types, `decode_files`, `PeerInfo`, and `OwnerOps { node: Node }` with every method body `todo!()` except the ones Task 1 tests.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10a: owner wire types, PeerInfo, decode_files`

### Task 2: catalogue and guide

**Files:**
- Create: `crates/bkbus-core/src/owner/catalogue.rs`, `owner/guide.rs`, `crates/bkbus-proto/schemas/automation-manifest.schema.json`, `sdk/listener/index.d.ts`
- Test: `crates/bkbus-core/tests/owner_catalogue.rs`

**Interfaces:** `OwnerOps::catalogue(&self, p: CatalogueParams) -> Result<Value, BusError>` returns a serialized `CatalogueSummary` when `p.summary`, otherwise a `Catalogue` (Appendix E) restricted to the selector. `summary` together with a selector is `invalid-payload` ("--summary takes no selector"). `OwnerOps::guide(&self) -> Guide`.

- [ ] **Step 1: failing tests.** A `TestNode` with the C.1 TaskTray fixture registered and `agent-tasks` proposed and approved with `TestNode::approve_all` (07a).

```rust
#[tokio::test] async fn full_catalogue_matches_appendix_e() {
    let c: Catalogue = serde_json::from_value(ops.catalogue(Default::default()).await.unwrap()).unwrap();
    assert_eq!(c.catalogue_version, 1);
    let t = c.participants[0].topics.iter().find(|t| t.name == "com.bearingkind.tasktray/task.created").unwrap();
    assert_eq!(t.schema.root, "bundle:/schemas/task.json#");
    assert!(t.schema.resources.contains_key("bundle:/schemas/task.json"));
    assert_eq!(t.views["summary"], vec!["taskId","title","attributes","revision"]);
    assert!(t.views.contains_key("full"));
    assert_eq!(t.policy.triggerable_by, "publisher-only");                   // defaults filled in (Appendix E)
    assert_eq!(c.participants[0].wake_entries[0].target, "com.bearingkind.tasktray/task.update");
    assert_eq!(c.automations[0].id, "agent-tasks"); assert!(!c.grants.is_empty());
}
#[tokio::test] async fn summary_has_exactly_the_13_6_fields() {            // §13.6: IDs, names, modes and doc only
    let v = ops.catalogue(CatalogueParams { summary: true, ..Default::default() }).await.unwrap();
    assert_eq!(keys(&v), ["automations", "catalogueVersion", "participants"]);
    assert_eq!(keys(&v["participants"][0]), ["id", "name", "topics", "wakeEntries"]);
    assert_eq!(keys(&v["participants"][0]["topics"][0]), ["doc", "mode", "name"]);
    assert_eq!(keys(&v["participants"][0]["wakeEntries"][0]), ["doc", "target"]);
    assert_eq!(keys(&v["automations"][0]), ["id", "name", "topics"]);
}
#[tokio::test] async fn selector_topic_returns_one_topic() { /* topic X → one participant, one topic, no entries */ }
#[tokio::test] async fn selector_entry_returns_one_entry() { /* "<participant>/<entry>" → one participant, no topics, one entry */ }
#[tokio::test] async fn summary_with_selector_refused() { /* invalid-payload */ }
#[tokio::test] async fn display_strings_sanitized() {                       // §13.6, §5.3, Review focus 4
    // a test manifest whose description and topic doc contain "\u{202E}evil\u{0007}": the catalogue strings contain neither character
}
#[tokio::test] async fn example_at_the_4_kib_boundary() {                  // Review focus 4; the cap is enforced at registration (03)
    // an example whose canonical form is exactly 4 096 bytes registers and comes back unchanged in the catalogue;
    // the same manifest with a 4 097-byte example is refused at register with invalid-manifest naming topics[0].examples[0] (03's check)
}
#[tokio::test] async fn catalogue_never_contains_payload_like_content() {   // §13.6: metadata only
    // after a publish and a notify through sessions, the serialized catalogue contains neither the payload's subject nor the notification title
}
#[test] fn guide_contents() {
    let g = ops.guide(); assert!(g.wit.starts_with("package bearingkind:bus@1.0.0;"));
    assert!(g.javascript_types.contains("interface ActContext"));
    assert_eq!(g.limits["payloadBytes"], 65536);
    for f in fixture_automation_manifests() { assert!(validate_with(&g.manifest_schema, &f)); }   // and an unknown field is rejected
}
```
- [ ] **Step 2: run.** `cargo test -p bkbus-core --features testing --test owner_catalogue`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - `catalogue.rs` builds `Catalogue` from the snapshot. Each topic's `schema` and `resultSchema` come from `CompiledSchema::export()`. `views` include `full` with every field. `policy` is the effective policy with defaults resolved to values (not symbolic). Selectors filter by exact participant ID, full topic name and `<participant>/<entry>` target.
  - **Sanitizing:** every participant-written display string (participant name, description, provenance, topic and entry `doc`, automation name) passes `sanitize_display`. Examples are returned as registered: they are JSON values that validate against the topic's schema and are fed back as dry-run payloads (§17.4 step 3), so rewriting their strings could make them invalid (spec-gap row "catalogue examples"). Their size is already capped at registration (03: each ≤ 4 096 bytes of canonical form), so the catalogue adds no cap and no extra field.
  - **Summary:** `CatalogueSummary` above, built from the same snapshot pass. No `verified`, `active`, versions, schemas, views, policy or examples. `catalogueVersion` is the format marker Appendix E gives every catalogue form.
  - `guide.rs`: `wit` from `include_str!("../../../../wit/bearingkind-bus/bus.wit")`; `javascript_types` from `include_str!` of `sdk/listener/index.d.ts`, which this task writes (the §9.3 binding interfaces and the Appendix A `Envelope`, `BusError`, `Notification`, `NotificationAction`, `Unchanged`, `Remove` and `PipeAbort` declarations, verbatim from the spec, plus a comment that `would-accept` in a dry run is a prediction, worded as in Task 3); `manifest_schema` from the JSON Schema of `AutomationManifest` (Appendix C), authored here with `additionalProperties: false` at every object level; `limits` with the automation-relevant §13.7 values: `payloadBytes`, `kvNamespaceBytes`, `linearMemoryBytes`, `bundle` (compressed, expanded, entries), `dispatchTimeoutMs` (default 1 000, max 5 000), `kvOpsPerSecond`, `invocationsPerMinute`, `logMessageBytes` 1 024, `logMessagesPerInvocation` 100, `proposalsPerHour` 10, `dryRunsPerHour` 60, `notification` (title 80, body 300, actions 3, label 32, data 4 096), `ownerMessageBytes` 8 388 608.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10a: catalogue (Appendix E), summary, selectors, guide`

### Task 3: check and dry run

**Files:**
- Create: `crates/bkbus-core/src/owner/check.rs`, `owner/dryrun.rs`
- Test: `crates/bkbus-core/tests/owner_dryrun.rs`

**Interfaces:**
- Consumes (07c Task 5): `Node::dry_run(req: DryRunRequest) -> DryRunReport` and `Node::compile_draft(kind, files, entry) -> Result<HandlerSet, CompileError>`, both sent to the backend from the `Node` handle without an actor turn; `Node::charge_dry_run() -> Result<(), BusError>` (one actor turn charging the persisted `dry-run` rolling window, 60 per hour, `rate-limited` with `retryAfterMs`); `judge` and `RequestSet::from_draft`.
- Produces: `OwnerOps::automation_check(&self, bundle: Bundle) -> CheckResult`; `OwnerOps::automation_test(&self, bundle: Bundle, input: DryRunInput, kv: Option<BTreeMap<String, Value>>) -> Result<DryRunResult, BusError>`.

**What `would-accept` predicts.** The checks are 07c's, in the table of 07c Task 5; 10a neither adds nor drops any. In short: JSON-profile decoding, step 0 sizes, steps 3 and 4 against the current snapshot, step 5 implicit rights for the draft's own topics, step 6 policy, step 7 replaced by "the request key is in `assume_requested`" (else `not-granted`, never masked), step 8 versions, step 9 payload and notification structure, and `not-permitted` for a hosted notify with actions but no action handler. Not applied: rate limits, step 10 (idempotency, `maxPerHour` and shares, node budgets), pause, caller state, hop and repetition limits. So `would-accept` means: "valid now, and accepted at run time once the requested grants are approved, subject to rate limits and the state then." It is a prediction, never a promise (gap #30). 10a's `DryRunRecorder` reports it with that meaning; the guide and `bkbus automation test --help` (10b) use the same sentence.

- [ ] **Step 1: failing tests.** The §17.4 fixtures (03): `participants/gmailtray-starred/` (`mail.starred`) and `participants/tasktray-create/` (`task.create`, `maxPerHour: 30`), registered on `TestNode::with_pool(..)` (real signed workers); automations from `conformance/fixtures/automations/`.

```rust
#[tokio::test] async fn dry_run_starred_to_task_records_one_wake() {        // §17.4 step 3
    let r = ops.automation_test(bundle("starred-to-task"), event("mail.starred", example(0)), None).await.unwrap();
    assert_eq!(r.outcome, "ok"); assert_eq!(r.calls.len(), 1);
    assert_eq!(r.calls[0], json!({"call":"wake","target":"com.bearingkind.tasktray/task.create",
        "payload":{"title":"Re: invoice","notes":"Gmail thread t_1"},"result":"would-accept"}));
    assert!(r.kv_after.is_empty());
}
#[tokio::test] async fn handler_sees_only_requested_fields() {             // §7.2
    let r = ops.automation_test(bundle("starred-to-task-probe"), event("mail.starred", example(0)), None).await.unwrap();
    assert_eq!(r.calls[0]["payload"]["notes"], "subject,threadId");
}
#[tokio::test] async fn dry_run_performs_nothing() {                       // Review focus 3
    // afterwards: no wake key, no inbox row, no KV change, no trace record, no window charge except dry-run, snapshot unchanged
}
#[tokio::test] async fn judging_codes() {                                   // Appendix E
    // wake to an entry not in requests → {"refused":"not-granted"}; wake to an entry with wakeableBy "self" → policy-forbids;
    // payload missing "title" → invalid-payload; publish to own declared topic without a request → "would-accept";
    // wake to a disabled target → participant-disabled; notify with a 81-char title → too-large
}
// "would-accept" ignoring an exhausted maxPerHour window needs 09's real wake counting: 10b Task 3 tests it (07c tests judge_ignores_rate_limits).
#[tokio::test] async fn refused_then_throw_is_refused_downstream() { /* awaited refused wake, then throw → outcome "refused-downstream" */ }
#[tokio::test] async fn infinite_loop_times_out_and_lane_recovers() {      // Review focus 2
    let t0 = Instant::now(); let r = ops.automation_test(bundle("spin"), ev(), None).await.unwrap();
    assert_eq!(r.outcome, "timeout"); assert!(t0.elapsed() < Duration::from_millis(5_000 + 500 /* kill grace */ + 2_000 /* compile */));
    assert_eq!(ops.automation_test(bundle("starred-to-task"), ev(), None).await.unwrap().outcome, "ok");
}
#[tokio::test] async fn kv_seed_and_after() { /* kv {"n":1}; handler cas n 1→2; kvAfter {"n":2}; calls include {"call":"kv","op":"compareAndSet","key":"n"} */ }
#[tokio::test] async fn input_validated_against_active_schema() { /* payload missing a required field → Err(invalid-payload), nothing run (the dry-run window was charged first) */ }
#[tokio::test] async fn action_input_needs_action_handler() { /* DryRunInput::Action on a module without notificationAction → outcome "error" */ }
#[tokio::test] async fn sixty_per_hour_then_rate_limited_across_restart() {
    // test clock: 60 dry runs (FakeBackend dry-run lane, so the test is fast); restart the TestNode; the 61st within the hour → rate-limited with retryAfterMs
}
#[tokio::test] async fn check_reports_every_problem() {
    // one draft with: unknown topic → {path:"subscribe[0].topic", code:"unknown-topic"}; view not grantable → policy-forbids;
    // wake to a missing entry → unknown-entry; module lacks a dispatch handler → invalid-bundle; all four reported, none stops the others
    assert!(ops.automation_check(bundle("starred-to-task")).await.ok);
}
#[tokio::test] async fn bundle_paths_checked() { /* Bundle::from_files with "../x" or "/abs" → invalid-bundle; "src/index.js" accepted */ }
```
- [ ] **Step 2: run.** `cargo xtask jsrt && cargo xtask fixtures && cargo xtask sign && cargo test -p bkbus-core --features testing --test owner_dryrun`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - **check:** `validate_automation`, then each subscription against the snapshot (topic exists, view or `full` permitted by `grantableViews` for the capability derived from the mode, `fields` within the view, at least one `schemaVersions` entry matching the active version or one with the same restricted view hash, §6.5); each `wake` or `trigger` request (target exists, `wakeableBy`/`triggerableBy` admit an automation); then `Node::compile_draft` and the handlers the subscribed modes need (Appendix A). Every problem goes into `CheckResult.problems` with a JSON-pointer-like `path`; nothing stops at the first problem.
  - **dry run** follows the paragraph after Appendix E:
    - Call `Node::charge_dry_run()` first, before any other work, on every `automation_test` (cheap limits first, as §11.5 step 0). Then validate the input payload against the topic's **active** schema with a fresh `StepMeter`, and project it to the subscription's view and `fields`.
    - Synthesize `DeliveredEnvelope`: a new ULID, `source` from the input or else the topic's publisher with its real `verified`, `time` now, `expiresAt` +15 min, `trace { traceId: new, hops: 0 }`. For an action input, `NotificationAction { notificationId: "dryrun", actionId, data, trace }`.
    - `DryRunRecorder` (in `owner/dryrun.rs`) implements `HostCallRouter` and is passed as `DryRunRequest.recorder`. `admit` returns a ticket with the handler's mode and `authority_until = ready_at + deadline`. `host_call` refuses `act` when `!ticket.mode.may_act()` or `now >= authority_until`, then judges each `act` with `judge(snapshot, &Grantee::Automation(<id>), &op, &RequestSet::from_draft(..), &draft, &handlers)`, where `handlers` is the `HandlerSet` from the dry run's compile. The result is `"would-accept"` or `{ refused: code }`; the guest gets the reply a granted call would get (`ActReply::Id("dryrun-<n>")` for wakes, publishes and notifies) or the refusal. Nothing is performed.
    - KV lives in the recorder's `BTreeMap`, seeded from `kv`; quota and key rules match §9.4.
    - Logs come from `DryRunReport.invocation.logs`; a compile failure gives outcome `error` with the load reason.
    - Outcome: `refused-downstream` when the handler failed after its last `act` was refused (§8.6 codes); `timeout` at the deadline; `trap` or `error` as the runtime reports them.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10a: automation check and dry run (judge, recorder, KV)`

### Task 4: propose, status, export, disable, pause

**Files:**
- Create: `crates/bkbus-core/src/owner/proposals.rs`
- Test: `crates/bkbus-core/tests/owner_proposals.rs`

**Interfaces:**
- Consumes (07a Task 7): `Node::propose(ProposeInput)`, whose rules are all 07a's: validation, at most 10 members, one charge of the 10-per-hour window per call whatever the group size (charged before `Bundle::from_files`, contract "Actor work boundary"), `stale = replaces.is_some() && replaces != approved content hash`, immediate rejection of a request naming a missing topic or entry or one a policy forbids (§11.3), and proposal supersession. `Node::automation_status` (assembled by 07a), `automation_export -> (Hash, BTreeMap<String, Vec<u8>>)`, `disable_automation`, `pause`.
- Produces: `OwnerOps::automation_propose(&self, p: ProposeParams, peer: &PeerInfo)`, `automation_status`, `automation_export`, `automation_disable`, `pause` (signatures in 00).

- [ ] **Step 1: failing tests.**

```rust
#[tokio::test] async fn propose_group_charges_one_token() {                 // §13.6, §9.6
    let r = ops.automation_propose(group(&["lupe-mail-js","agent-tasks","review-ready"], Some("Mail to review")), &peer()).await.unwrap();
    assert_eq!(r.proposals.len(), 3); assert!(r.proposals.iter().all(|p| !p.stale));
    for _ in 0..9 { ops.automation_propose(single("starred-to-task"), &peer()).await.unwrap(); }   // 10 calls in total
    assert_eq!(ops.automation_propose(single("starred-to-task"), &peer()).await.unwrap_err().code, ErrorCode::RateLimited);
}
#[tokio::test] async fn eleven_in_group_rejected() { /* invalid-manifest, message names the limit 10 */ }
#[tokio::test] async fn replaces_stale_hash_reported() { /* approve v1; v2 replacing v1's hash → stale false; v3 replacing an old hash → stale true */ }
#[tokio::test] async fn proposal_naming_missing_entry_rejected_now() { /* §11.3: unknown-entry naming the request, nothing pending */ }
#[tokio::test] async fn superseded_group_members_report_declined() {    // rules: 07a Task 7 "Supersession"; 10a adds none
    // group {lupe-mail-js, agent-tasks} pending; propose lupe-mail-js alone: automation_status("agent-tasks").state == "declined"
    // (Appendix E has no "superseded" state); the new proposal is pending
}
#[tokio::test] async fn proposer_hint_comes_from_peer() {                 // §9.6
    // PeerInfo { pid: Some(42), exe: Some("/usr/local/bin/agent") } → the stored proposal origin is
    // {"source":"owner-cli","pid":42,"exe":"/usr/local/bin/agent"} (read through 07a's TestNode accessor for the pending proposal)
}
#[tokio::test] async fn status_reports_rows_and_refused_downstream() {
    let s = ops.automation_status("lupe-mail").await.unwrap();
    assert_eq!(s.state, "proposed"); assert!(s.rows.unwrap().iter().all(|r| r.state == "pending"));
    // approve_all, disable the wake target, FakeBackend plays one dispatch whose `wake` act the router refuses at step 3 (07b), then the handler throws:
    // refusedDownstream.last24h == 1, recent[0].outcome == "refused-downstream", recent[0].code == "participant-disabled"
}
#[tokio::test] async fn status_recent_has_no_texts() { /* a handler that throws "secret 42" → no "secret" anywhere in the serialized status */ }
#[tokio::test] async fn export_round_trips_content_hash() {
    let e = ops.automation_export("lupe-mail").await.unwrap();
    assert_eq!(Bundle::from_files(decode(e.files), &Default::default()).unwrap().hash(), e.content_hash);
}
#[tokio::test] async fn export_of_unknown_id() { /* unknown-entry (gap #29) */ }
#[tokio::test] async fn disable_applies_at_once() { /* §13.2: narrowing; no non-dev OwnerOps method re-enables */ }
#[tokio::test] async fn pause_refuses_publish() { /* after pause, a session publish → bus-paused */ }
```
- [ ] **Step 2: run.** `cargo test -p bkbus-core --features testing --test owner_proposals`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - `automation_propose` checks nothing and charges nothing itself. It turns each member's `FilesParam` into a file map with `decode_files` (bounded: the owner message is at most 8 MiB) and calls `Node::propose(ProposeInput { members: Vec<(file map, replaces)>, title, origin: {"source": "owner-cli", "pid": peer.pid, "exe": peer.exe} })`. It never builds a `Bundle`: 07a expands and validates after charging the window. The `exe` and `pid` are hints shown to the owner, never opened or trusted.
  - `automation_status` forwards to `Node::automation_status`, which 07a assembles: row states, superseded members as `declined`, `active`/`reason` fields, and the `recent` list (kinds and codes only).
  - `automation_export` wraps `Node::automation_export` into `AutomationExport` (files base64-encoded, exactly as approved). An ID with no approved version is `unknown-entry` (gap #29).
  - `automation_disable` and `pause` forward to `Node::disable_automation` and `Node::pause`.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10a: propose, status, export, disable, pause`

### Task 5: `dev_*` operations (feature `dev-approval`)

**Files:**
- Create: `crates/bkbus-core/src/owner/dev.rs` (`#[cfg(feature = "dev-approval")]`)
- Test: `crates/bkbus-core/tests/owner_dev.rs` (`required-features = ["testing", "dev-approval"]`)

**Interfaces:** the `dev_*` methods of 00's `OwnerOps` block. `dev_decide(DevDecision)` passes the decision unchanged to the router command `Node::dev_decide` (07a Task 5), whose grant-writing transaction recomputes each row's `ShownHashes` and compares canonical forms (contract "Approval binding"); it refuses a partial row list on an automation group with `not-permitted`. `dev_requests` merges 07a's `Node::dev_requests()` (`Consent`, `AutomationGroup`, `LaunchTarget`, `Rename`) with `Pairing` and `PairingConflict` requests. Pairings are 08b's and 08b is not a dependency of this unit, so:

```rust
fn pairing_requests(&self) -> Vec<DevRequest> { Vec::new() }            // stub: replaced by 10b Task 3 (08b's Node::pending_pairings, pairing_conflicts)
pub async fn dev_confirm_pairing(&self, _: &str, _: &str, _: bool) -> Result<(), BusError> {
    Err(BusError::new(ErrorCode::NotPermitted, "pairing arrives with 08b"))  // stub: replaced by 10b Task 3 (08b's Node::confirm_pairing)
}
```

A `dev_decide` on a `Pairing`, `PairingConflict` or `LaunchTarget` request is `not-permitted` (use `dev_confirm_pairing`; conflicts are informational; launch targets cannot be approved in the slice, 00). `Rename` rows are decided by 07a.

- [ ] **Step 1: failing tests.** Fixtures `gmailtray-starred`, `tasktray-create`, automation `starred-to-task` (rows: `observe mail.starred view headers`, `wake tasktray/task.create`).
  - `approve_with_shown_writes_grants`: `dev_requests` → `dev_decide { approve: true, rows: every { index, shown } }` → `applied` holds both rows, `stale` is empty; the automation's wake grant records the entry contract hash that `shown` carried.
  - `target_change_between_listing_and_approval_is_stale` (#1): list; then TaskTray re-registers `task.create` with `maxPerHour` 30 → 20 (a narrowing, so the request stays pending but its entry contract and share change); `dev_decide` with the listed `shown` → `applied: []`, `stale: [1]`; no grant exists for the automation; `automation_status` is still `proposed`; the next `dev_requests` shows row 1 with the new contract; deciding with the fresh `shown` applies both rows and activates the automation.
  - `stale_row_in_group_leaves_whole_group_inactive` (#1, §9.6): propose a group of `starred-to-task` and `lupe-mail-js`; list; change only `starred-to-task`'s wake target as above; decide every row of both members with the listed values → `applied: []`, the stale row in `stale`, **neither** automation active, no grant written for either.
  - `consent_rows_decided_independently`: an inline test participant requesting `observe gmailtray-starred/mail.starred` and `wake tasktray-create/task.create`; change the wake target as above; decide both → the observe row is `applied` with its grant written, the wake row `stale` with nothing written (consent requests are per row, contract "Approval binding").
  - `decline_needs_only_the_request_key`: `dev_decide { approve: false, rows: [{ index: 0, shown }] }` on an automation group declines the whole version (§9.6), even after a target change; status `declined` with rows showing which were declined.
  - `partial_group_row_list_refused`: approving only row 0 of an automation group → `not-permitted` (07a), nothing written.
  - `pairing_and_launch_ids_refused_by_decide`: `not-permitted`.
  - `inbox_and_trace_shapes`: after a notify with an action and its activation, `dev_inbox` entries and `dev_trace` nodes round-trip through `InboxEntry` and `TraceNodeInfo` with `deny_unknown_fields` (catches drift from 07c).
  - `activate_action_runs_handler_new_generation`: §12.1; `dev_trace` on the action node shows `hops: 0` and a new generation.
  - `inbox_and_trace_are_fixture_only`: a compile-time test file built without the feature (`tests/owner_no_dev.rs`, `required-features = ["testing"]`) asserts `!bkbus_core::DEV_APPROVAL` (07a's constant); `owner_dev.rs` asserts it is true.
- [ ] **Step 2: run.** `cargo test -p bkbus-core --features testing,dev-approval --test owner_dev`. Expected: FAIL.
- [ ] **Step 3: implement** as thin calls into 07a's and 07c's dev commands, plus the merge in `dev_requests` (pairings first, then 07a's requests in its order).
- [ ] **Step 4: run** with the feature, then `cargo test -p bkbus-core --features testing --test owner_no_dev`. Expected: PASS.
- [ ] **Step 5: commit.** `10a: dev-approval owner operations bound to shown hashes`

## Section acceptance

```bash
cargo xtask jsrt && cargo xtask fixtures && cargo xtask sign
cargo test -p bkbus-proto --test owner_types
cargo test -p bkbus-core --features testing --test owner_catalogue --test owner_dryrun --test owner_proposals --test owner_no_dev
cargo test -p bkbus-core --features testing,dev-approval --test owner_dev
cargo clippy -p bkbus-core --features testing -- -D warnings
cargo clippy -p bkbus-core --features testing,dev-approval -- -D warnings
```

Everything runs against `TestNode`. Pairing rows, pairing conflicts and pairing confirmation are stubs (10b Task 3 replaces them); delivered wakes and the CLI path are 10b's.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-10a.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/10a-owner-ops.md (read it, and 00-architecture.md's
"OwnerOps" block and "Approval binding" contract) against docs/spec.md §13.2, §13.6, §9.6, §11.3, §11.5 and Appendix E. Work
read-only. Look for: an operation that reads a file named by its caller; payload-like content in a non-dev result; a summary with
fields beyond §13.6; dry-run judging that skips or adds a §11.5 step compared with the list in Task 3, or a recorder that performs
anything; approval that does not pass the shown hashes through unchanged, or a group that activates with a stale row; dev code
compiled without the dev-approval feature. Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/10a-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the last commit:
- The `OwnerOps` surface is complete except the two pairing stubs in `owner/dev.rs` (10b Task 3 replaces them with 08b's pairing commands).
- `bkbus_proto::owner` holds every owner wire type; `bkbus-cli` uses only these.
- `Node::charge_dry_run` (07c) holds the persisted dry-run window.

Spec gaps this unit hits (rows in `spec-gaps.md`): #27 (summary format), #29 (export of an unknown ID), #30 (what `would-accept` predicts), #31 (the guide's limits list), and the "catalogue examples" row (examples returned as registered, not sanitized). The owner-CLI amendment for #27 and #28 covers only the non-dev method names; `dev.*` stays fixture contract.
