# 10a. Owner operations (`OwnerOps`)

> **For agentic workers:** REQUIRED SUB-SKILL: use superpowers:executing-plans to implement this unit task by task. Read `handoff.md`, `00-architecture.md` and this file first. Steps use checkboxes (`- [ ]`).

**Goal:** the logic behind the owner channel of §13.2/§13.6, as `OwnerOps` in `bkbus-core::owner`: catalogue, guide, check, dry run, propose, status, export, disable, pause, and the fixture-only `dev_*` operations that stand in for the Owner UI. No transport: 10b puts these behind the owner socket and the `bkbus` CLI. Every test here calls `OwnerOps` directly on a `TestNode`.

**Architecture:** `bkbus-core::owner` (modules `mod.rs`, `catalogue.rs`, `guide.rs`, `check.rs`, `dryrun.rs`, `proposals.rs`, `dev.rs`) reads the router's state through `Node::snapshot()` and changes it only through `Node` commands, so the actor stays the only writer (00). The owner-socket wire types live in `bkbus_proto::owner` so that `bkbus-cli`, which depends only on `bkbus-proto` (00), can use them. 07a created that module with the `dev-approval` types and 07c added `InboxEntry`, `TraceNodeInfo` and `StaleParent` (00 "Owner wire types"); 10a adds only the non-dev owner types. `PeerInfo` lives in `bkbus-core::owner`; 10b fills it from peer admission.

**Crates:** `bkbus-core` (module `owner/`), `bkbus-proto` (module `owner`: the non-dev types), `sdk/listener/index.d.ts`, `crates/bkbus-proto/schemas/automation-manifest.schema.json`, `docs/amendments/` and `docs/spec.md` (Task 0).

**Spec:** §13.2, §13.6, §9.6, §11.3, §11.5, §8.5, §12.4, Appendix E, Appendix C (`AutomationManifest`), §17.4. Amendments: the owner-channel amendment for gaps #27, #28, #59 and #60, written in Task 0 and Sol-reviewed with the unit.

**Prerequisites:** 07c merged (07a's actor, snapshot, proposals, supersession, status, approval binding, `decode_files` and the `bkbus_proto::owner` dev types; 07b's authorization; 07c's `judge`, `Node::compile_draft`, `Node::dry_run`, `Node::charge_dry_run`, `InboxEntry`, `TraceNodeInfo`). 08a, 08b and 09 are **not** required: pairing and pairing-conflict rows reach `dev_requests` through 07a's `Node::dev_requests` once 08b fills its `ext(08b)` merge, pairing confirmation is a stub that 10b Task 3 replaces, and no test here needs a delivered wake. Note the unit's base commit with `git rev-parse HEAD`, for the review diff.

## Global constraints

- **No file-system path is ever an input** (§13.6). `OwnerOps` takes bundles as bytes (`Bundle` or base64 file maps), events, actions and KV as JSON values. No `OwnerOps` method opens a file named by its caller.
- **Reads without owner presence return metadata only** (§13.6, §12.4). The slice has no owner presence, so no non-dev operation returns payload-like content: payloads, `log` messages, error texts, `aborted.reason`, notification titles, bodies and `data`. Two exceptions: the dry run returns its own draft's log and calls, because that content comes from the caller's own input; and the fixture-only `dev_inbox` and `dev_trace` expose payload-like data, which is why they exist only with `dev-approval` (00, finding #5).
- Limits: proposals 10 per rolling hour, a group of up to 10 counts as one (§9.6, §13.6; enforced by 07a). Dry runs: 60 per rolling hour (§13.7), persisted per gap #18, one at a time (06's single dry-run lane).
- Dry-run deadline: 07b's live formula (§8.5): for an event input `min(timeoutMs or limits.dispatch_default_ms, the topic's maxListenerTimeoutMs, limits.dispatch_max_ms)`, for an action input the same without the topic cap (1 000 and 5 000 by default). Test `dry_run_deadline_uses_topic_cap` (`dispatch_max_ms = 500`, topic cap 100 ms, a draft without `timeoutMs`: the dry run's deadline is 100 ms, so a host call at 150 ms is not recorded).
- Every `dev_*` operation is `#[cfg(feature = "dev-approval")]`, as 07a's `Dev*` types are. Only the fixture daemon (10b) and per-crate feature tests enable it (00 feature policy). Never run `--all-features`. A test that needs an approved automation calls `TestNode::approve_all` (feature `dev-approval`) and lives in a `dev-approval` test target (`owner_approved.rs`, `owner_dev.rs`); a `testing`-only target writes grants with `TestNode::seed_grant` instead.

## Review focus

1. **Approval bound to what was shown.** `dev_decide` must pass the client's `ShownHashes` to 07a's grant-writing transaction unchanged, and `dev_requests` must return 07a's list unchanged (no second merge). A row whose target changed between `dev_requests` and `dev_decide` is reported `stale` and nothing is written for it; in an automation group, one stale row writes nothing for any member. Coupled `wake` rows of one entry show the whole allocation (00 "Approval binding"). Tests in Task 5.
2. **A dry run that never ends,** for example `for(;;){}` or a stuck host call. It ends with `outcome: "timeout"` at the draft's deadline, never later than `limits.dispatch_max_ms` (5 000 ms by default), and the next dry run starts. Test in Task 3.
3. **`would-accept` read as a promise.** It is a prediction from `judge`'s static checks only (listed in Task 3). The recorder must never perform a wake, publish, notify or KV write against real state. Test in Task 3.
4. **Catalogue strings carrying control or bidi characters,** and examples at the 4 KiB boundary. Display strings come back sanitized; registration (03) already refuses an example over 4 096 bytes, so the catalogue test sits at that boundary. Test in Task 2.
5. **Summary carrying more than §13.6 allows.** `--summary` lists IDs, names, modes and `doc` only. Test in Task 2.

---

## Interfaces

**Consumes (00, 07a–c):** `Node::snapshot() -> Arc<NodeSnapshot>` and its accessors (00); from 07a: `Node::propose(ProposeInput)`, whose `members` carry each member's file map **still base64-encoded, as received**, with its `replaces` hash (07a charges the proposal window on the encoded text, then decodes in preparation; contract "Actor work boundary"), `automation_status` (assembled by 07a), `automation_export`, `disable_automation`, `pause`, and with `dev-approval` `dev_requests` (the one merge point, 08b's pairing rows included at `ext(08b)`), `dev_decide` and `dev_resume` (07a Task 5); `decode_files` (07a `router/prepare.rs`, re-exported from `bkbus_core`: standard base64 values to bytes, `invalid-bundle` naming the entry, keys never read as local paths); `bkbus_core::DEV_APPROVAL` (07a); the `dev-approval` set of `bkbus_proto::owner` (`DevRequest`, `DevRequestKind`, `DevRow`, `RowState`, `ShownHashes`, `DevDecision`, `DevRowDecision`, `DevDecideResult`, `Resume`; shapes and row states in 00 "Owner wire types", wire fixture `conformance/fixtures/owner/dev-wire.json`); `TestNode`, `TestClock`, `FakeBackend`, `with_pool`, `seed_grant`, `proposal_origin`, and with `dev-approval` `approve_all` (07a, feature `testing`); from 07c: `router::dryrun::{judge, RequestSet}` with `judge(snapshot, limits: &Limits, caller, op, assume_requested, draft: &ValidatedAutomation, handlers: &HandlerSet)` and its table of checks (07c Task 5), `Node::compile_draft` and `Node::dry_run` (no actor turn), `Node::charge_dry_run()` (persisted 60/h window), `router::notify::notification_content` (`pub(crate)`: the notification content step, cut and sanitize, §10.4), `InboxEntry`, `TraceNodeInfo` and `StaleParent` in `bkbus_proto::owner`, `TestNode::stub_wake_token`, and with `dev-approval` `dev_activate_action`, `dev_inbox`, `dev_trace`; `DryRunRequest`, `DryRunReport`, `DryRunRecorder` (with `compiled(&HandlerSet)`), `HostCallRouter`, `InvocationTicket`, `Cutoff` (06, 00); `validate_automation`, `Bundle::from_files`, `BundleLimits`, `sanitize_display` (03); `CompiledSchema::export`, `StepMeter` (02).

**Produces:** `OwnerOps` with exactly the methods listed in 00 ("OwnerOps (10a)"), `PeerInfo`, `owner::draft_bundle`, and the non-dev types of `bkbus_proto::owner` (no `Dev*` type, no `InboxEntry` or `TraceNodeInfo`: those are 07a's and 07c's, 00):

```rust
// bkbus_proto::owner, added to the module 07a created. Every struct: #[serde(rename_all = "camelCase", deny_unknown_fields)].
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
// AutomationExport { id, content_hash, files: BTreeMap<String, String /* base64 */> } and owner::encode_result come from 07a Task 7
pub struct Guide { pub manifest_schema: Value, pub wit: String, pub javascript_types: String, pub limits: Value }
```

```rust
// bkbus_core::owner
pub struct PeerInfo { pub uid: u32, pub pid: Option<i32>, pub exe: Option<PathBuf> }    // hints only (§9.6); 10b fills it
pub fn draft_bundle(f: &FilesParam, limits: &BundleLimits) -> Result<Bundle, BusError>;  // Bundle::from_files(decode_files(&f.files)?, limits); callers pass Node::limits().bundle
```

`draft_bundle` is how check and test drafts become a `Bundle`. 10b's dispatcher calls it for `automation.check`; `automation_test` takes the raw `FilesParam` and calls it itself, **after** charging the dry-run window (round 3 #15), so a draft that fails to decode or breaks the path rules is still charged. It reuses 07a's `decode_files` and never interprets a key as a local path. Path rules (no `..`, no absolute paths, `/` separators, entry count and size limits) are `Bundle::from_files`'s (03). Proposals never pass through it: `automation_propose` hands the encoded maps to `Node::propose`, and 07a decodes and applies the same rules in its preparation step, after charging the window.

---

### Task 0: owner-channel amendment (gaps #27, #28, #59, #60)

**Files:**
- Create: `docs/amendments/NNNN-owner-channel.md` (the next free number; follow `docs/amendments/README.md`)
- Modify: `docs/spec.md` (§13.6, Appendix E and the status line, as the amendment says), `docs/plans/m1-core-slice/spec-gaps.md` (the four rows name the amendment)

The amendment states, from the rows of `spec-gaps.md`:
- **#27 summary format.** `catalogue --summary` returns `CatalogueSummary` (Interfaces above): `catalogueVersion`, and per participant `id`, `name`, `topics: [{name, mode, doc}]`, `wakeEntries: [{target, doc}]`; per automation `id`, `name`, `topics`. IDs, names, modes and `doc` only, as §13.6 lists. A selector with `--summary` is `invalid-payload`.
- **#28 owner method names and contract.** The owner socket carries JSON-RPC 2.0 over WebSocket (no TLS, owner UID only). Methods and their params and results: `catalogue` (`CatalogueParams` → `Catalogue` or `CatalogueSummary`), `guide` (none → `Guide`), `automation.check` (`CheckParams` → `CheckResult`), `automation.test` (`TestParams` → `DryRunResult`), `automation.propose` (`ProposeParams` → `ProposeResult`), `automation.status`, `automation.export`, `automation.disable` (`IdParams` → `AutomationStatus`, `AutomationExport`, `{}`), `bus.pause` (none → `{}`). The request envelope is exactly `{jsonrpc: "2.0", id, method, params?}`; no batches and no notifications (`-32600`); every params type is closed (an unknown member is `-32602`); text outside the JSON profile is `-32700`; errors are B.4's. Bundles travel as base64 file maps with bundle-relative keys; no parameter is ever a file-system path. Owner presence per §13.2: none of these needs it. The `dev.*` names are fixture contract and are not in the amendment (00). A request `id` is a number or a string whose serialized token (quotes and escapes included) is at most 64 bytes; a longer one is an invalid request.
- **#59 proposal frame limit.** One owner message is at most 8 MiB (8 388 608 bytes), the §13.7 WebSocket value; the bus closes a larger one with 1009. The CLI refuses a request over the limit with `too-large` before sending; a group that does not fit is proposed as smaller groups. A chunked upload is left to a later amendment.
- **#60 examples in the catalogue.** Participant-written display strings are sanitized; examples are returned as registered (each at most 4 096 bytes of canonical form, checked at registration), so they stay valid dry-run payloads.

- [ ] **Step 1:** write the amendment and apply its spec edits. The `Review:` line says "Sol (gpt-6.2-sol), with unit 10a"; the Sol review below covers it.
- [ ] **Step 2: Commit** `10a: amendment for the owner channel (gaps #27, #28, #59, #60)`.

### Task 1: owner module, non-dev wire types, `PeerInfo` and `draft_bundle`

**Files:**
- Modify: `crates/bkbus-proto/src/owner.rs` (07a created it; add the non-dev types above, ungated)
- Create: `crates/bkbus-core/src/owner/mod.rs`
- Modify: `crates/bkbus-core/src/lib.rs` (`pub mod owner;`), `crates/bkbus-core/src/node.rs` (`Node::owner() -> OwnerOps`, the hook 00 lists)
- Test: `crates/bkbus-proto/tests/owner_params.rs`, unit tests in `owner/mod.rs`

- [ ] **Step 1: write failing tests.**
  - `every_owner_param_is_closed`: for each of this unit's params types, a copy of a valid value with the extra member `"path": "/etc/passwd"` (so the test reads as the attack it stands for) fails to deserialize when the member is added to a **typed** object, listed explicitly: the top-level params object of each type; `CheckParams.automation`; `TestParams.automation`; `TestParams.input` for the `event` and the `action` kind of `DryRunInput`, and `TestParams.input.source`; `ProposeParams.automations[0]`; `ProposeParams.automations[0].automation`. The `Dev*` types and `Resume` are 07a's and tested there.
  - `positional_objects_rejected`: the same typed objects, each replaced by an array of its members' values in declaration order, fail `bkbus_proto::decode` (every params type here implements `Inbound`, 00, listing those positions).
  - `free_form_values_stay_open`: the same extra member inside `TestParams.input.payload`, `TestParams.input.data` and a `TestParams.kv` value deserializes (these are JSON values the spec does not close). A `FilesParam.files` key is a bundle path, not a member: an added `"path"` entry becomes a file and is judged by `draft_bundle` (invalid base64 → `invalid-bundle`).
  - `catalogue_params_default`: `{}` gives `summary = false` with every selector `None`.
  - `empty_params_closed`: `{}` deserializes to `EmptyParams`; `{"x":1}` fails.
  - `draft_bundle_uses_sent_bytes` (unit test): `{"automation.json": …, "src/index.js": …}` gives a `Bundle` with the same two keys and bytes, and no file is opened (the test runs with the current directory set to a temp dir that holds a different `src/index.js`; the bundle holds the sent bytes). The base64 rules themselves are 07a's `decode_files` tests.
- [ ] **Step 2: run.** `cargo test -p bkbus-proto --test owner_params && cargo test -p bkbus-core --features testing owner::`. Expected: FAIL.
- [ ] **Step 3: implement** the types, `draft_bundle`, `PeerInfo`, and `OwnerOps { node: Node }` with every method body `todo!()` except the ones Task 1 tests and `OwnerOps::limits` (`self.node.limits()`, which 10b's dispatcher calls; test `limits_are_the_nodes`: a node started with `bundle.max_entries = 3` → `ops.limits().bundle.max_entries == 3`, and `draft_bundle` with those limits refuses four files).
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10a: owner wire types, PeerInfo, draft_bundle`

### Task 2: catalogue and guide

**Files:**
- Create: `crates/bkbus-core/src/owner/catalogue.rs`, `owner/guide.rs`, `crates/bkbus-proto/schemas/automation-manifest.schema.json`, `sdk/listener/index.d.ts`
- Test: `crates/bkbus-core/tests/owner_catalogue.rs`; create `crates/bkbus-core/tests/owner_approved.rs` (`required-features = ["testing", "dev-approval"]`: the tests that need an approved automation, here and in Task 4)

**Interfaces:** `OwnerOps::catalogue(&self, p: CatalogueParams) -> Result<Value, BusError>` returns a serialized `CatalogueSummary` when `p.summary`, otherwise a `Catalogue` (Appendix E) restricted to the selector. `summary` together with a selector is `invalid-payload` ("--summary takes no selector"). `OwnerOps::guide(&self) -> Guide`.

- [ ] **Step 1: failing tests.** In `owner_catalogue.rs` (feature `testing` only): a `TestNode` with the C.1 TaskTray fixture and the `taskflow` fixture (`agent-tasks` requests `dev.taskflow/agent.run`) registered, a second test participant whose `observe` request on `task.created` is written with `TestNode::seed_grant` (so `grants` is not empty without any approval), and `agent-tasks` proposed (pending, not approved).

```rust
#[tokio::test] async fn full_catalogue_matches_appendix_e() {
    let c: Catalogue = serde_json::from_value(ops.catalogue(Default::default()).await.unwrap()).unwrap();
    assert_eq!(c.catalogue_version, 1);
    let tasktray = c.participants.iter().find(|p| p.id == "com.bearingkind.tasktray").unwrap();
    let t = tasktray.topics.iter().find(|t| t.name == "com.bearingkind.tasktray/task.created").unwrap();
    assert_eq!(t.schema.root, "bundle:/schemas/task.json#");
    assert!(t.schema.resources.contains_key("bundle:/schemas/task.json"));
    assert_eq!(t.views["summary"], vec!["taskId","title","attributes","revision"]);
    assert!(t.views.contains_key("full"));
    assert_eq!(t.policy.triggerable_by, TriggerableBy::PublisherOnly);      // defaults filled in (Appendix E)
    assert_eq!(tasktray.wake_entries[0].target, "com.bearingkind.tasktray/task.update");
    assert!(c.automations.is_empty());                                      // agent-tasks is only proposed
    assert!(!c.grants.is_empty());                                          // the seeded observe grant
}
#[tokio::test] async fn summary_has_exactly_the_13_6_fields() {            // §13.6: IDs, names, modes and doc only
    let v = ops.catalogue(CatalogueParams { summary: true, ..Default::default() }).await.unwrap();
    assert_eq!(keys(&v), ["automations", "catalogueVersion", "participants"]);
    let tasktray = v["participants"].as_array().unwrap().iter().find(|p| p["id"] == "com.bearingkind.tasktray").unwrap();
    assert_eq!(keys(tasktray), ["id", "name", "topics", "wakeEntries"]);
    assert_eq!(keys(&tasktray["topics"][0]), ["doc", "mode", "name"]);
    assert_eq!(keys(&tasktray["wakeEntries"][0]), ["doc", "target"]);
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
    // after a publish and a notify through sessions (the notify grant written with seed_grant),
    // the serialized catalogue contains neither the payload's subject nor the notification title
}
#[test] fn guide_contents() {
    let g = ops.guide(); assert!(g.wit.starts_with("package bearingkind:bus@1.0.0;"));
    assert!(g.javascript_types.contains("interface ActContext"));
    assert_eq!(g.limits["payloadBytes"], 65536);
    for f in fixture_automation_manifests() { assert!(validate_with(&g.manifest_schema, &f)); }   // and an unknown field is rejected
}
```
  In `owner_approved.rs` (features `testing`, `dev-approval`), the same fixture with `agent-tasks` approved by `TestNode::approve_all(&Grantee::Automation("agent-tasks"))`:
  - `catalogue_lists_approved_automation`: `c.automations[0].id == "agent-tasks"`, `enabled`, `contentHash` equals the approved content hash, and its own topics are normalized like participants' topics.
  - `summary_lists_approved_automation`: `keys(&v["automations"][0]) == ["id", "name", "topics"]`.
- [ ] **Step 2: run.** `cargo test -p bkbus-core --features testing --test owner_catalogue && cargo test -p bkbus-core --features testing,dev-approval --test owner_approved`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - `catalogue.rs` builds `Catalogue` from the snapshot. Each topic's `schema` and `resultSchema` come from `CompiledSchema::export()`. `views` include `full` with every field. `policy` is the effective policy with defaults resolved to values (not symbolic). Selectors filter by exact participant ID, full topic name and `<participant>/<entry>` target.
  - **Names:** a participant's name in both catalogue forms is `ParticipantView::shown_name()` (the owner's local name when set, 08b), so the catalogue shows what the Owner UI shows.
  - **Sanitizing:** every participant-written display string (participant name, description, provenance, topic and entry `doc`, automation name) passes `sanitize_display`. Examples are returned as registered: they are JSON values that validate against the topic's schema and are fed back as dry-run payloads (§17.4 step 3), so rewriting their strings could make them invalid (gap #60, Task 0). Their size is already capped at registration (03: each ≤ 4 096 bytes of canonical form), so the catalogue adds no cap and no extra field.
  - **Summary:** `CatalogueSummary` above, built from the same snapshot pass. No `verified`, `active`, versions, schemas, views, policy or examples. `catalogueVersion` is the format marker Appendix E gives every catalogue form.
  - `guide.rs`: `wit` from `include_str!("../../../../wit/bearingkind-bus/bus.wit")`; `javascript_types` from `include_str!` of `sdk/listener/index.d.ts`, which this task writes (the §9.3 binding interfaces and the Appendix A `Envelope`, `BusError`, `Notification`, `NotificationAction`, `Unchanged`, `Remove` and `PipeAbort` declarations, verbatim from the spec, with a doc comment on `Envelope.schemaVersion` carrying §6.5's warning: it is the topic's active version, which can lie outside the subscription's `schemaVersions` when the projected view is unchanged, so handlers must not branch on it; plus a comment that `would-accept` in a dry run is a prediction, worded as in Task 3); `manifest_schema` from the JSON Schema of `AutomationManifest` (Appendix C), authored here with `additionalProperties: false` at every object level; `limits` with the automation-relevant §13.7 values, every one read from `Node::limits()`, the same setting its enforcement path reads (the configured values, not the defaults; test `guide_reports_configured_limits` on a node with non-default `manifest_bytes`, `bundle`, `kv_list_max`, `notify_per_hour`, `dispatch_max_ms` and `dry_runs_per_hour`: each reported value equals the setting; enforcement of the same settings is tested where it runs, in 07b's `configured_dispatch_max_applies` and `kv_list_cap_is_configured` and 07c's `dry_run_window_is_configured`): `manifestBytes` (the `automation.json` cap), `topics` (an automation's own topics), `kvListPage` (`kv_list_default`, `kv_list_max`), `publishPerSecond` (per grantee and per topic), `notifications` (burst and per hour per notifier), `payloadBytes`, `wakePayloadBytes` (`limits.wake_payload_bytes`), `kvNamespaceBytes`, `linearMemoryBytes` (fixed in the slice: the 16 MiB 06's worker passes, not a `Limits` setting), `bundle` (compressed, expanded, entries), `dispatchTimeoutMs` (`limits.dispatch_default_ms`, `limits.dispatch_max_ms`), `kvOpsPerSecond`, `invocationsPerMinute`, `logMessageBytes` 1 024, `logMessagesPerInvocation` 100, `proposalsPerHour` (`limits.proposals_per_hour`), `dryRunsPerHour` (`limits.dry_runs_per_hour`), `notification` (title 80, body 300, actions 3, label 32, data 4 096), `ownerMessageBytes` (`bkbus_proto::WS_MESSAGE_BYTES`).
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10a: catalogue (Appendix E), summary, selectors, guide`

### Task 3: check and dry run

**Files:**
- Create: `crates/bkbus-core/src/owner/check.rs`, `owner/dryrun.rs`
- Test: `crates/bkbus-core/tests/owner_dryrun.rs`

**Interfaces:**
- Consumes (07c Task 5): `Node::dry_run(req: DryRunRequest) -> DryRunReport` and `Node::compile_draft(kind, files, entry) -> Result<HandlerSet, CompileError>`, both sent to the backend from the `Node` handle without an actor turn; in the dry-run lane, 06 calls `req.recorder.compiled(&handlers)` with the draft's compile result **before** `admit` (00 `DryRunRecorder`); `Node::charge_dry_run() -> Result<(), BusError>` (one actor turn charging the persisted `dry-run` rolling window, 60 per hour, `rate-limited` with `retryAfterMs`); `judge` and `RequestSet::from_draft`.
- Produces: `OwnerOps::automation_check(&self, bundle: Bundle) -> CheckResult`; `OwnerOps::automation_test(&self, files: &FilesParam, input: DryRunInput, kv: Option<BTreeMap<String, Value>>) -> Result<DryRunResult, BusError>` (00: charges first, then `draft_bundle`).

**What `would-accept` predicts.** The checks are 07c's, in the table of 07c Task 5; 10a neither adds nor drops any. In short: JSON-profile decoding, step 0 sizes, steps 3 and 4 against the current snapshot, step 5 implicit rights for the draft's own topics, step 6 policy, step 7 replaced by "the request key is in `assume_requested`" (else `not-granted`, never masked), step 8 versions, step 9 payload and notification structure, `not-permitted` for a hosted notify with actions but no action handler, and last, after authorization and payload validation, a target entry declaring `maxPerHour: 0` as `rate-limited` (07c, spec-gaps #71: a zero-cap wake with an invalid payload is `invalid-payload`). Not applied: rate limits, step 10 (idempotency, `maxPerHour` usage and shares, node budgets; an exhausted positive window stays `would-accept`), pause, caller state, hop and repetition limits. So `would-accept` means: "valid now, and accepted at run time once the requested grants are approved, subject to rate limits and the state then" (the guide and help add: "a wake to an entry that allows none per hour is reported as rate-limited"). It is a prediction, never a promise (gap #30). 10a's recorder reports it with that meaning; the guide and `bkbus automation test --help` (10b) use the same sentence.

- [ ] **Step 1: failing tests.** The §17.4 fixtures (03): `participants/gmailtray-starred/` (`mail.starred`) and `participants/tasktray-create/` (`task.create`, `maxPerHour: 30`), registered on `TestNode::with_pool(..)` (real signed workers); automations from `conformance/fixtures/automations/`. `draft(name)` reads a fixture automation's files into a `FilesParam` (base64 values, bundle-relative keys); `bundle(name)` is `draft_bundle(&draft(name), &BundleLimits::default()).unwrap()`, used only for `automation_check`.

```rust
#[tokio::test] async fn dry_run_starred_to_task_records_one_wake() {        // §17.4 step 3
    let r = ops.automation_test(&draft("starred-to-task"), event("mail.starred", example(0)), None).await.unwrap();
    assert_eq!(r.outcome, "ok"); assert_eq!(r.calls.len(), 1);
    assert_eq!(r.calls[0], json!({"call":"wake","target":"com.bearingkind.tasktray/task.create",
        "payload":{"title":"Re: invoice","notes":"Gmail thread t_1"},"result":"would-accept"}));
    assert!(r.kv_after.is_empty());
}
#[tokio::test] async fn handler_sees_only_requested_fields() {             // §7.2
    let r = ops.automation_test(&draft("starred-to-task-probe"), event("mail.starred", example(0)), None).await.unwrap();
    assert_eq!(r.calls[0]["payload"]["notes"], "subject,threadId");
}
#[tokio::test] async fn dry_run_performs_nothing() {                       // Review focus 3
    // afterwards: no wake key, no inbox row, no KV change, no trace record, no window charge except dry-run, snapshot unchanged
}
#[tokio::test] async fn judging_codes() {                                   // Appendix E
    // wake to an entry not in requests → {"refused":"not-granted"}; wake to an entry with wakeableBy "self" → policy-forbids;
    // payload missing "title" → invalid-payload; publish to own declared topic without a request → "would-accept";
    // wake to a disabled target → participant-disabled;
    // notify with an 81-character title → "would-accept", and the recorded notification's title is cut to 80 characters ending with "…" (§10.4: cut, not refused);
    // notify with a 70 000-character body → "would-accept", the recorded body cut to 300 characters ending with "…" (§10.4); notify with 5 KiB of data → {"refused":"invalid-payload"} (07b step 9);
    // notify with actions from a module without a notificationAction handler → {"refused":"not-permitted"}; the same with the handler → "would-accept"
}
#[tokio::test] async fn recorder_learns_handlers_before_admit() {          // 00 DryRunRecorder
    // the recorder logs its callbacks: `compiled` exactly once, before `admit`; the HandlerSet it got equals Node::compile_draft's for the same files
}
// "would-accept" ignoring an exhausted maxPerHour window needs 09's real wake counting: 10b Task 3 tests it (07c tests judge_ignores_rate_limits).
#[tokio::test] async fn refused_then_throw_is_refused_downstream() { /* awaited refused wake, then throw → outcome "refused-downstream" */ }
#[tokio::test] async fn infinite_loop_times_out_and_lane_recovers() {      // Review focus 2
    let t0 = Instant::now(); let r = ops.automation_test(&draft("spin"), ev(), None).await.unwrap();
    assert_eq!(r.outcome, "timeout"); assert!(t0.elapsed() < Duration::from_millis(5_000 + 500 /* kill grace */ + 2_000 /* compile */));
    assert_eq!(ops.automation_test(&draft("starred-to-task"), ev(), None).await.unwrap().outcome, "ok");
}
#[tokio::test] async fn kv_seed_and_after() { /* kv {"n":1}; handler cas n 1→2; kvAfter {"n":2}; calls include {"call":"kv","op":"compareAndSet","key":"n"} */ }
#[tokio::test] async fn input_validated_against_active_schema() { /* payload missing a required field → Err(invalid-payload), nothing run (the dry-run window was charged first) */ }
#[tokio::test] async fn undecodable_draft_is_charged_then_refused() {     // 00 OwnerOps: charge first, then draft_bundle (round 3 #15)
    // 30 drafts whose src/index.js is not valid base64 and 30 with a "../x" key: each → Err(invalid-bundle) naming the entry, nothing run;
    // the 61st, valid (starred-to-task), → rate-limited with retryAfterMs (each bad draft was charged before decoding)
}
#[tokio::test] async fn action_input_needs_action_handler() { /* DryRunInput::Action on a module without notificationAction → outcome "error" */ }
#[tokio::test] async fn sixty_per_hour_then_rate_limited_across_restart() {
    // test clock: 60 dry runs (FakeBackend dry-run lane, so the test is fast); restart the TestNode; the 61st within the hour → rate-limited with retryAfterMs
}
#[tokio::test] async fn check_reports_every_problem() {
    // one draft with: unknown topic → {path:"subscribe[0].topic", code:"unknown-topic"}; view not grantable → policy-forbids;
    // wake to a missing entry → unknown-entry; module lacks a dispatch handler → invalid-bundle; all four reported, none stops the others
    assert!(ops.automation_check(bundle("starred-to-task")).await.ok);
}
#[tokio::test] async fn bundle_paths_checked() { /* draft_bundle with "../x" or "/abs" → invalid-bundle; "src/index.js" accepted */ }
```
- [ ] **Step 2: run.** `cargo xtask jsrt && cargo xtask fixtures && cargo xtask sign && cargo test -p bkbus-core --features testing --test owner_dryrun`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - **check:** `validate_automation(bundle, &node.limits().manifest())`, then each subscription through 07a's `check_request` (the one function proposal uses: target resolved by the own-namespace rule, the same rule the dry run uses for input projection and the deadline's topic cap; view permitted, `fields` within the view, `band` only on collect or pipe), followed by 10a's own version diagnostics (at least one `schemaVersions` entry matching the active version or one with the same restricted view hash, §6.5); each `wake` or `trigger` request through 07a's proposal step 2 check, the same function (`router::consent::check_request(snapshot, grantee, request, draft)`, which 07a Task 7 makes `pub(crate)` for this use): target exists, `wakeableBy`/`triggerableBy` admit an automation, and the §9.6 trigger rule (an automation's `trigger` request on a collect or pipe topic is rejected, whatever `triggerableBy` says); test `check_refuses_trigger_proposal_refuses` (a collect topic with `triggerableBy: granted`: `check` and `propose` both report `policy-forbids` for the request); then `Node::compile_draft` and the handlers the subscribed modes need (Appendix A). Every problem goes into `CheckResult.problems` with a JSON-pointer-like `path`; nothing stops at the first problem.
  - **dry run** follows the paragraph after Appendix E:
    - Call `Node::charge_dry_run()` first, before any other work, on every `automation_test` (cheap limits first, as §11.5 step 0). Then `draft_bundle(files, &node.limits().bundle)`: a decoding or path failure is returned as `invalid-bundle` after the charge, and nothing runs. Then `validate_automation(bundle, &node.limits().manifest())`, giving the `ValidatedAutomation` the recorder and the compile use; a failure is returned after the charge, and nothing runs. Then validate the input payload against the topic's **active** schema with a fresh `StepMeter`, and project it to the subscription's view and `fields`.
    - Synthesize `DeliveredEnvelope`: a new ULID, `source` = `EnvelopeSource { node: the local node ID, participant, verified }`, from the input (`DryRunSource`) or else the topic's publisher with its real `verified`, `time` now, `expiresAt` +15 min, `trace { traceId: new, hops: 0 }`. For an action input, `NotificationAction { notificationId: "dryrun", actionId, data, trace }`.
    - `Recorder` (private, in `owner/dryrun.rs`; holding an owned `Limits` (`node.limits().clone()`, since it lives in the worker's `Arc<dyn DryRunRecorder>`) and the snapshot `Arc` taken at the dry run's start) implements 00's `DryRunRecorder` (and so `HostCallRouter`) and is passed as `DryRunRequest.recorder`. `compiled(&handlers)` stores the draft's `HandlerSet` (06 calls it in the lane before `admit`). `admit` refuses with `AdmitRefusal::Ineligible("not compiled")` if `compiled` was not called, otherwise returns a ticket with the handler's mode, `authority_until = ready_at + deadline` and `cutoff: Cutoff::ListenerDeadline` (a dry run has no event or record expiry, 00 `DryRunRecorder`). `host_call` refuses `act` when `!ticket.mode.may_act()` or `now >= authority_until`, then judges each `act` with `judge(snapshot, &self.limits, &Grantee::Automation(<id>), &op, &RequestSet::from_draft(..), &draft, &handlers)`, where `handlers` is the stored `HandlerSet`. The result is `"would-accept"` or `{ refused: code }`; the guest gets the reply a granted call would get (`ActReply::Id("dryrun-<n>")` for wakes, publishes and notifies) or the refusal. A `notify` is recorded after 07c's `router::notify::notification_content` (title and body cut, display strings sanitized), as the notifier would post it; 10a has no content code of its own. Nothing is performed.
    - KV lives in the recorder's `BTreeMap`, seeded from `kv`; quota and key rules match §9.4.
    - Logs come from `DryRunReport.invocation.logs`; a compile failure gives outcome `error` with the load reason.
    - Outcome: `refused-downstream` when the handler failed after its last `act` was refused (§8.6 codes); `timeout` at the deadline; `trap` or `error` as the runtime reports them.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10a: automation check and dry run (judge, recorder, KV)`

### Task 4: propose, status, export, disable, pause

**Files:**
- Create: `crates/bkbus-core/src/owner/proposals.rs`
- Test: `crates/bkbus-core/tests/owner_proposals.rs` (feature `testing`), `crates/bkbus-core/tests/owner_approved.rs` (add cases; features `testing`, `dev-approval`)

**Interfaces:**
- Consumes (07a Task 7): `Node::propose(ProposeInput)`, whose rules are all 07a's: the proposal window charged on the base64 text as received, before anything is decoded (contract "Actor work boundary"), decoding with `decode_files` and validation in preparation, at most 10 members, one charge of the 10-per-hour window per call whatever the group size, `stale = replaces.is_some() && replaces != approved content hash`, immediate rejection of a request naming a missing topic or entry or one a policy forbids (§11.3), and proposal supersession. `Node::automation_status` (assembled by 07a), `automation_export -> (Hash, BTreeMap<String, Vec<u8>>)`, `disable_automation`, `pause`.
- Produces: `OwnerOps::automation_propose(&self, p: ProposeParams, peer: &PeerInfo)`, `automation_status`, `automation_export`, `automation_disable`, `pause` (signatures in 00).

- [ ] **Step 1: failing tests.** In `owner_proposals.rs` (feature `testing`; nothing here approves):

```rust
// helpers: group(names, title) and single(name) build ProposeParams (what OwnerOps::automation_propose takes) from the fixture drafts; single_variant(name, i) is
// single(name) with a comment `// variant i` appended to its entry file, so each i has its own content hash
#[tokio::test] async fn propose_group_charges_one_token() {                 // §13.6, §9.6
    let r = ops.automation_propose(group(&["lupe-mail-js","agent-tasks","review-ready"], Some("Mail to review")), &peer()).await.unwrap();
    assert_eq!(r.proposals.len(), 3); assert!(r.proposals.iter().all(|p| !p.stale));
    // distinct content each time: 04 refuses a repeated (id, content_hash) with Conflict
    for i in 0..9 { ops.automation_propose(single_variant("starred-to-task", i), &peer()).await.unwrap(); }   // 10 calls in total
    assert_eq!(ops.automation_propose(single_variant("starred-to-task", 9), &peer()).await.unwrap_err().code, ErrorCode::RateLimited);
}
#[tokio::test] async fn undecodable_files_are_charged_then_refused() {     // contract "Actor work boundary"
    // 10 proposals whose src/index.js is not valid base64: each → invalid-bundle naming src/index.js;
    // the 11th, valid, → rate-limited (each bad one was charged before decoding)
}
#[tokio::test] async fn eleven_in_group_rejected() { /* invalid-manifest, message names the limit 10 */ }
#[tokio::test] async fn proposal_naming_missing_entry_rejected_now() { /* §11.3: unknown-entry naming the request, nothing pending */ }
// in owner_approved.rs (features testing, dev-approval: the test approves)
#[tokio::test] async fn supersession_touches_only_the_named_member() {  // rules: 07a Task 7 "Supersession"; 10a adds none
    // group {lupe-mail-js, agent-tasks} pending; propose a changed lupe-mail-js alone (single_variant, a new content hash):
    // automation_status("lupe-mail") reports the new version, "proposed"; the old version, read by its hash through the
    // test store (TestNode::automation_version_state(id, hash)), is superseded; agent-tasks stays "proposed", and a
    // dev_decide approving every row dev_requests lists for it (grant rows and its version row) activates it
}
#[tokio::test] async fn proposer_hint_comes_from_peer() {                 // §9.6
    // PeerInfo { pid: Some(42), exe: Some("/usr/local/bin/agent") } → the stored proposal origin is
    // {"source":"owner-cli","pid":42,"exe":"/usr/local/bin/agent"} (read through TestNode::proposal_origin)
}
#[tokio::test] async fn status_of_a_proposal() {                         // after proposing lupe-mail-js
    let s = ops.automation_status("lupe-mail").await.unwrap();
    assert_eq!(s.state, AutomationState::Proposed); assert!(s.rows.unwrap().iter().all(|r| r.state == catalogue::RowState::Pending));
}
#[tokio::test] async fn export_of_unknown_id() { /* unknown-entry (gap #29); a proposed but never approved ID is unknown-entry too */ }
#[tokio::test] async fn pause_refuses_publish() { /* after pause, a session publish → bus-paused */ }
```

  In `owner_approved.rs` (features `testing`, `dev-approval`; each test approves with `TestNode::approve_all`):

```rust
#[tokio::test] async fn replaces_stale_hash_reported() { /* approve v1; v2 replacing v1's hash → stale false; v3 replacing an old hash → stale true */ }
#[tokio::test] async fn status_reports_refused_downstream() {
    // approve_all, disable the wake target, FakeBackend plays one dispatch whose `wake` act the router refuses at step 3 (07b), then the handler throws:
    // state "approved", refusedDownstream.last24h == 1, recent[0].outcome == "refused-downstream", recent[0].code == "participant-disabled"
}
#[tokio::test] async fn status_recent_has_no_texts() { /* a handler that throws "secret 42" → no "secret" anywhere in the serialized status */ }
#[tokio::test] async fn export_round_trips_content_hash() {
    let e = ops.automation_export("lupe-mail").await.unwrap();
    assert_eq!(draft_bundle(&FilesParam { files: e.files.clone() }, &BundleLimits::default()).unwrap().hash(), e.content_hash);
}
#[tokio::test] async fn disable_applies_at_once() { /* §13.2: narrowing; status "disabled"; no non-dev OwnerOps method re-enables */ }
```
- [ ] **Step 2: run.** `cargo test -p bkbus-core --features testing --test owner_proposals && cargo test -p bkbus-core --features testing,dev-approval --test owner_approved`. Expected: FAIL.
- [ ] **Step 3: implement.**
  - `automation_propose` checks nothing, decodes nothing and charges nothing itself. It calls `Node::propose(ProposeInput { members, title, origin: {"source": "owner-cli", "pid": peer.pid, "exe": peer.exe} })` with each member's `FilesParam.files` map **unchanged** (still base64) and its `replaces`. It never builds a `Bundle`: 07a charges the window on the encoded text, then decodes, expands and validates in preparation. The `exe` and `pid` are hints shown to the owner, never opened or trusted.
  - `automation_status` forwards to `Node::automation_status`, which 07a assembles: row states, superseded members as `declined`, `active`/`reason` fields, and the `recent` list (kinds and codes only).
  - `automation_export` wraps `Node::automation_export` into `AutomationExport` (files base64-encoded, exactly as approved). An ID with no approved version is `unknown-entry` (gap #29).
  - `automation_disable` and `pause` forward to `Node::disable_automation` and `Node::pause`.
- [ ] **Step 4: run.** Expected: PASS.
- [ ] **Step 5: commit.** `10a: propose, status, export, disable, pause`

### Task 5: `dev_*` operations (feature `dev-approval`)

**Files:**
- Create: `crates/bkbus-core/src/owner/dev.rs` (`#[cfg(feature = "dev-approval")]`)
- Test: `crates/bkbus-core/tests/owner_dev.rs` (`required-features = ["testing", "dev-approval"]`), `crates/bkbus-core/tests/owner_no_dev.rs` (`required-features = ["testing"]`)

**Interfaces:** the `dev_*` methods of 00's `OwnerOps` block, each a pass-through to the `Node` command of the same name (07a, 07c). Types, `ShownHashes` shapes and row states are 00's "Owner wire types"; the rules are 00's contract "Approval binding", implemented by 07a:
- `dev_requests` returns `Node::dev_requests()` unchanged. That command is the one merge point: 07a's `Consent`, `AutomationGroup`, `LaunchTarget` and `Rename` requests, and 08b's `Pairing` and `PairingConflict` requests through 07a's `ext(08b)` merge once 08b is merged. `OwnerOps` adds no rows and merges nothing.
- `dev_decide(DevDecision)` passes the decision, with each `DevRowDecision { index, shown }`, unchanged to `Node::dev_decide`, and returns `DevDecideResult { applied, stale, activated }` unchanged. Comparison, ordering and eligibility are 07a Task 5's alone (compare against the current display first; eligibility applies to approvals only, so a forbidden row can still be declined); 10a adds no check.
- `dev_activate_action`, `dev_inbox`, `dev_trace` (07c) and `dev_resume` (07a) forward unchanged.
- `dev_confirm_pairing` is a stub, because 08b is not a dependency of this unit:

```rust
pub async fn dev_confirm_pairing(&self, _: &str, _: &str, _: bool, _: Option<&str>) -> Result<(), BusError> {
    Err(BusError::new(ErrorCode::NotPermitted, "pairing arrives with 08b"))  // stub: replaced by 10b Task 3 (08b's Node::confirm_pairing)
}
```

- [ ] **Step 1: failing tests** in `owner_dev.rs`. Fixtures `gmailtray-starred`, `tasktray-create` (`task.create`, `maxPerHour: 30`, no other `wake` grantee), and `taskflow` (`dev.taskflow`, entry `agent.run`, which `lupe-mail-js` requests; without it a group containing `lupe-mail-js` is `unknown-entry`). Rows are selected from the listing by `member` and `kind` (and `capability` for grant rows), never by a fixed index; "every row of a member" includes its `version` row. automations `starred-to-task` (rows: `observe mail.starred view headers`, `wake tasktray/task.create`) and `starred-to-task-probe` (the same two requests).
  - `dev_requests_is_the_node_list`: `ops.dev_requests()` equals `node.dev_requests()` (same requests, same order, no added or repeated request); every row of an `AutomationGroup` request has `member` set to its automation ID, `state: Open`, `approvable: true`, and a `shown` with `kind` and `rowKey`.
  - `approve_with_shown_writes_grants`: `dev_requests` → `dev_decide { approve: true, rows: every { index, shown } }` → `applied` holds the two grant rows and the member's `version` row, `stale` is empty, `activated == ["starred-to-task"]`; the automation's wake grant records the entry contract hash and the share that `shown` carried.
  - `target_change_between_listing_and_approval_is_stale` (#1): list; then `narrow_task_create(&t, 20)` (a shared helper: TaskTray re-registers with a fresh manifest `version` label, `task.create`'s entry version unchanged and `maxPerHour` 30 → 20, and asserts registration succeeded; a narrowing, so the request stays pending but its entry contract and share change); `dev_decide` with the listed `shown` → `applied: []`, `stale: [w]` where `w` is the listed index of the member's `wake` row, `activated: []`; no grant exists for the automation; `automation_status` is still `proposed`; the next `dev_requests` shows that member's `wake` row (looked up again by member and capability) with the new contract and share; deciding every row of the member with the fresh `shown` (both grant rows and the `version` row) applies them and activates the automation; the expected stale index is the listed index of the member's `wake` row.
  - `stale_row_in_group_writes_nothing_for_any_member` (#1, §9.6): propose a group of `starred-to-task` and `lupe-mail-js`; list; change only `starred-to-task`'s wake target as above; decide every row of both members with the listed values → `applied: []`, the stale row in `stale`, `activated: []`, **neither** automation active, no grant written for either.
  - `coupled_wake_rows_show_the_whole_allocation` (00 "Approval binding"): propose a group of `starred-to-task` and `starred-to-task-probe`; both `wake` rows on `task.create` show `wakeShares == {"owner/starred-to-task": 15, "owner/starred-to-task-probe": 15}` (`max(1, floor(30 / 2))`). Decline the probe's wake row (`rows: [{ index, shown }]`): the probe member is declined, `starred-to-task` stays pending. The next `dev_requests` shows `starred-to-task`'s wake row with `wakeShares == {"owner/starred-to-task": 30}`; approving all its rows (both grant rows and its `version` row) with the wake row's earlier `shown` (share 15) → that row `stale`, nothing written; with the fresh `shown` → all three applied, `activated == ["starred-to-task"]`, and the grant's share is 30.
  - `consent_rows_decided_independently`: an inline test participant whose manifest requests `wake` on TaskTray's `task.create` (target built from the registered manifest ID, `com.bearingkind.tasktray/task.create`), plus a pending derived `observe` row on `com.bearingkind.gmailtray/mail.starred` written with `TestNode::seed_pending_subscription(&grantee, "main", "com.bearingkind.gmailtray/mail.starred", "headers", None, Some("Notice starred mail"))` (M1 participants have no listeners, so registration cannot derive one); change the wake target with `narrow_task_create` as above; decide both → the observe row is `applied` with its grant written, the wake row `stale` with nothing written (consent requests are per row, contract "Approval binding").
  - `decline_compares_only_row_key`: on a group of `starred-to-task` and `lupe-mail-js`, after a target change, `dev_decide { approve: false, rows: [{ index, shown: { kind, rowKey, state } }] }` for `starred-to-task`'s `wake` row (the one whose target contract changed, found by member and capability; `kind`, `rowKey` and `state` taken from the listed `shown`, the rest of which no longer matches) declines that member's whole version (§9.6): its status is `declined` with the rows showing which were declined; `lupe-mail` stays `proposed`, and approving every row of `lupe-mail-js` alone then activates it (`activated == ["lupe-mail"]`).
  - `partial_group_row_list_refused`: approving only row 0 of a pending group → `not-permitted` (07a), nothing written.
  - `launch_target_refused_by_decide`: with the C.1 TaskTray fixture (it declares `launch`), `dev_requests` shows a `LaunchTarget` request whose row is `approvable: false`; `dev_decide` approving it → `not-permitted`. Pairing requests need 08b; 10b Task 3 tests them over the socket.
  - `confirm_pairing_is_a_stub`: `dev_confirm_pairing` → `not-permitted` (until 10b Task 3).
  - `inbox_and_trace_shapes`: after a notify with an action and its activation, `dev_inbox` entries and `dev_trace` nodes round-trip through 07c's `InboxEntry` and `TraceNodeInfo` with `deny_unknown_fields` (catches drift from 07c); every node has a non-empty `id`. A session publish presenting the malformed token `"!!"` gives an event node with `token: "unverifiable"` and `presentedBy`, and a node of kind `token` with `operation: "publish"` and `result: {"nodeId": <the event>}`. A publish presenting a token from `TestNode::stub_wake_token(W)` after `clock().advance` past `Limits::token_ttl_ms` gives `token: "stale"` and `staleParent: {"traceId": <W's trace>, "nodeId": W}`.
  - `activate_action_runs_handler_new_generation`: §12.1; `dev_trace` on the action node shows `hops: 0` and a new generation.
  - `owner_dev.rs` asserts `bkbus_core::DEV_APPROVAL` is true; `owner_no_dev.rs` (built without the feature) asserts it is false (07a's constant), so `dev_inbox` and `dev_trace` are fixture-only.
- [ ] **Step 2: run.** `cargo test -p bkbus-core --features testing,dev-approval --test owner_dev`. Expected: FAIL.
- [ ] **Step 3: implement** as thin calls into 07a's and 07c's dev commands, and the `dev_confirm_pairing` stub.
- [ ] **Step 4: run** with the feature, then `cargo test -p bkbus-core --features testing --test owner_no_dev`. Expected: PASS.
- [ ] **Step 5: commit.** `10a: dev-approval owner operations bound to shown hashes`

## Section acceptance

```bash
cargo xtask jsrt && cargo xtask fixtures && cargo xtask sign
cargo test -p bkbus-proto --test owner_params
cargo test -p bkbus-core --features testing owner::
cargo test -p bkbus-core --features testing --test owner_catalogue --test owner_dryrun --test owner_proposals --test owner_no_dev
cargo test -p bkbus-core --features testing,dev-approval --test owner_approved --test owner_dev
cargo clippy -p bkbus-core --features testing -- -D warnings
cargo clippy -p bkbus-core --features testing,dev-approval -- -D warnings
```

Everything runs against `TestNode`. Pairing rows arrive with 08b through `Node::dev_requests`; pairing confirmation is a stub (10b Task 3 replaces it); delivered wakes and the CLI path are 10b's.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-10a.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/10a-owner-ops.md (read it, and 00-architecture.md's
"OwnerOps" block, "Owner wire types" and the "Approval binding" and "Actor work boundary" contracts) against docs/spec.md §13.2,
§13.6, §9.6, §11.3, §11.5 and Appendix E. Work read-only. Look for: an operation that reads a file named by its caller; payload-like
content in a non-dev result; a summary with fields beyond §13.6; proposal files decoded before 07a's charge, or a dry-run draft decoded
before the dry-run charge; a recorder ticket whose cutoff is not ListenerDeadline; dry-run judging that
skips or adds a §11.5 step compared with the list in Task 3, or a recorder that performs anything or judges without the compiled
HandlerSet; approval that does not pass the shown hashes through unchanged, a second merge of dev requests, or a group that
activates with a stale row; a second copy of a type 00 assigns to 07a or 07c; dev code compiled without the dev-approval feature;
a test built without dev-approval that calls approve_all. Also review the amendment written in Task 0 (docs/amendments/, the
§13.6 and Appendix E edits) against spec-gaps rows #27, #28, #59 and #60: method names, envelope and params contract, the 8 MiB
limit, the summary format and examples. Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/10a-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the last commit:
- The `OwnerOps` surface is complete except the `dev_confirm_pairing` stub in `owner/dev.rs` (10b Task 3 replaces it with 08b's `Node::confirm_pairing`). Pairing rows need no change in 10a: they reach `dev_requests` through 07a's `Node::dev_requests`.
- `bkbus_proto::owner` holds every owner wire type (07a's dev set, 07c's inbox and trace types, 10a's non-dev types); `bkbus-cli` uses only these. `owner::draft_bundle` turns a check or test draft into a `Bundle`; 10b calls it for check only, since `automation_test` takes the raw `FilesParam` and decodes after its charge; proposals go to `Node::propose` still encoded.
- `Node::charge_dry_run` (07c) holds the persisted dry-run window.
- The owner-channel amendment (Task 0) is written and names the non-dev methods and their contract; 10b implements it.

Spec gaps this unit hits (rows in `spec-gaps.md`): #27 (summary format), #28 (owner method names and contract), #59 (proposal frame limit) and #60 (examples in the catalogue), all in Task 0's amendment; #29 (export of an unknown ID), #30 (what `would-accept` predicts) and #31 (the guide's limits list), implementation choices. `dev.*` stays fixture contract, never in the amendment.
