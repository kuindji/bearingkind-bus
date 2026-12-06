# 03. Manifests, bundles and wire types

**Goal:** the wire types (`bkbus-proto`) and the rules that turn a submitted manifest, or an automation directory, into a validated, hashed object the router can install (`bkbus-manifest`). Also the conformance fixtures of §17.1, Appendix C.1 and §17.4, which every later section uses.

**Crates:** `crates/bkbus-proto` (serde types, `ErrorCode`, `BusError`), `crates/bkbus-manifest` (depends on `bkbus-json`, `bkbus-schema`, `bkbus-proto`, `zip`, `unicode-security`).

**Spec:** §5.3 (identifiers, display strings), §5.4 (content hash, register limits), §6.2–§6.5, §8.3 (strategy compatibility), §9.5 (bundles), §9.6 (automations), §10.1 (wake entries, entry contract), §11.1 (no export/import in v1), §11.3 (requests), §13.7 (limits), §20 (M1: participant bundles carry schemas only), Appendices A, B (B.2/B.3/B.4), C and E.

**Prerequisites:** sections 01 and 02 are done. Note the base commit.

## Global constraints (verbatim values)

- Identifiers are ASCII. The participant ID is `[A-Za-z0-9]+(\.[A-Za-z0-9_-]+)+`, at most 128 characters. Topic local names, wake entry names, view names, listener IDs, automation IDs and component name keys are `[a-z0-9][a-z0-9._-]*`, at most 64 characters. A topic name is `<participant ID>/<local>` or `owner/<automation ID>/<local>`. `primary` is reserved as a component key, `full` as a view name, and `bus` and `owner` as participant IDs (the grammar already excludes them).
- Display strings: `name` ≤ 64 characters, `description` ≤ 500, `reason` ≤ 200, `doc` ≤ 2 000 (Unicode scalar values). They are rendered as plain text with control and bidi formatting characters removed.
- Manifest ≤ 256 KiB. Topics per participant ≤ 64, wake entries ≤ 32, listeners ≤ 32. Bundle ≤ 2 MiB compressed, ≤ 4 MiB expanded, ≤ 256 entries. `examples` ≤ 3, each ≤ 4 KiB. `maxPerHour` ≤ 3 600. `docsUrl` is `https://` only, ≤ 2 048 characters. Payload ≤ 64 KiB.
- Unknown fields in a manifest or automation manifest are rejected.
- Content hash: `SHA-256(JCS(manifest) ‖ bundleHash)`, with the 32 raw bytes of the bundle hash appended (the hash of an empty bundle when there is none). Bundle hash: SHA-256 over JCS of `[[path, lowercase-hex SHA-256(file)]…]`, sorted by path in UTF-8 byte order. An automation's content hash is the bundle hash of its files, `automation.json` included.
- Policy defaults are recorded symbolically, so changing a bus-wide setting never invalidates a grant (§6.5).
- In v1 the bus rejects `export` and `import` requests (§11.1). M1 participant bundles carry schemas only; hosted participant listeners arrive in M2 (§20).

## Decisions this section makes

- **A participant manifest with `listeners` is rejected** in this slice (`invalid-manifest`, "hosted participant listeners arrive in M2"). §20 says M1 accepts participant bundles for schemas only.
- **Bundle `.json` files:** every bundle file whose path ends in `.json` must parse as I-JSON (otherwise `invalid-bundle`) and is inserted into the resource map at `bundle:/<path>`. Bundle paths starting with `.manifest/` are rejected (§6.4).
- **Policy keys that don't apply to the topic's mode** (for example `pipe.allowAbort` on a dispatch topic, per the "Applies to" column of §6.3) are `invalid-manifest`.
- **Over-long display strings in manifests are rejected** (`invalid-manifest`), not cut. Only notification texts are cut (§10.4, section 07).
- **`doc` hash** in an entry contract: `sha256(doc as UTF-8 bytes)`.
- **Topic contract hash** (`ValidatedTopic::contract_hash`, the "same contract" test of §5.4 and §6.5): `canonical_hash({"mode", "schemaHash", "resultSchemaHash" (or null), "views" (name → field list, "full" excluded), "policy" (declared form, defaults symbolic), "doc"})`. `examples` are excluded, because they may change with any manifest version (§6.2).

## Review focus

1. **A manifest whose topic `$ref`s a bundle schema that isn't in the bundle**: `invalid-manifest` naming the URI, not a panic or `invalid-bundle`. Test: `missing_bundle_schema`.
2. **Zip entries with Windows separators (`a\..\b`), duplicate names differing only in case, and directory entries**: separators are rejected; names differing in case are allowed, because bundle paths are case-sensitive and only exact duplicates are rejected; directory entries are skipped. Tests: `zip_backslash_rejected`, `zip_case_variants_allowed`, `zip_directory_entries_skipped`.
3. **A zip whose central directory lies about sizes** (a "zip bomb"): extraction stops at 4 MiB of actual output. Test: `zip_lying_sizes_stopped`.
4. **Re-zipping the same files** with different compression or order gives the same bundle hash. Test: `bundle_hash_independent_of_archive`.
5. **An automation `subscribe` naming the same topic twice** is `invalid-manifest` ("each topic at most once per listener"). Test: `automation_duplicate_topic`.

---

### Task 1: `bkbus-proto` wire types and error codes

**Files:**
- Create: `crates/bkbus-proto/Cargo.toml`, `src/lib.rs`, `src/error.rs`, `src/manifest.rs`, `src/wire.rs` (B.2/B.3), `src/envelope.rs`, `src/catalogue.rs` (Appendix E)
- Test: `crates/bkbus-proto/tests/proto.rs`

**Interfaces (from 00, verbatim):** `ErrorCode` with `as_str()` and `rpc_code()`; `BusError { code, message, data }`; the serde types listed in 00. Additions this section defines:
- `TopicPolicy` as it appears in a manifest: `PartialTopicPolicy` with every field `Option<…>` and `#[serde(rename = "pipe.onStepFailure")]` etc. for the dotted keys.
- `impl BusError { pub fn new(code: ErrorCode, msg: impl Into<String>) -> Self }`.
- `pub struct ChainEntry { pub grantee: String, pub listener_id: String }`, the element of `TraceContext.chain` (07 uses it for loop protection and the trace log).
- `impl From<BusError> for (i32, String, Value)`, which gives the JSON-RPC error triple: `code`, `message`, and `data` with `"code": <string>` merged in.

B.4 table (normative for `rpc_code`): `unsupported-version` −32001, `not-paired` −32002, `identity-mismatch` −32003, `not-permitted` −32004, `not-granted` −32010, `policy-forbids` −32011, `invalid-payload` −32020, `invalid-manifest` −32021, `invalid-bundle` −32022, `immutable-version` −32023, `too-large` −32024, `schema-version-conflict` −32025, `rate-limited` −32030, `overloaded` −32031, `hop-limit` −32032, `kv-quota-exceeded` −32033, `unknown-topic` −32040, `unknown-entry` −32041, `not-running` −32044, `participant-disabled` −32050, `bus-paused` −32051.

- [ ] **Step 1: Write the failing tests:**
  - `error_codes_match_b4`: a table test over all 21 variants checks `as_str` and `rpc_code` against the list above.
  - `manifest_rejects_unknown_field`: `serde_json::from_value::<Manifest>(json!({...C.1..., "extra": 1}))` is an error. `Manifest`, `AutomationManifest`, `TopicDeclaration`, `WakeEntry`, `Subscription` and `ListenerDeclaration` are all `deny_unknown_fields`.
  - `c1_round_trips`: C.1's manifest (from `conformance/fixtures/participants/tasktray/manifest.json`, written in Task 6; until then, inline it in the test) deserializes, re-serializes, and has the same `canonical` as the input.
  - `dotted_policy_keys`: `{"pipe.onStepFailure":"abort","pipe.allowAbort":true}` deserializes into `PartialTopicPolicy`.
  - `request_variants`: deserializing `{"capability":"wake","target":"dev.taskflow/agent.run","reason":"x"}` gives the wake variant, and `{"capability":"observe",…}` gives the observe variant (accepted by serde; rejected by validation in Task 4).
  - `envelope_listener_shape`: `DeliveredEnvelope` serializes `trace` as `{ "traceId", "hops" }` only and has no `signature` field.
- [ ] **Step 2: Run** `cargo test -p bkbus-proto`. Expected: FAIL.
- [ ] **Step 3: Implement** the types. `Request` is an internally tagged enum on `capability`, `Launch` and `Pending` are untagged or tagged as Appendix C writes them, and all fields are camelCase.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** — `03: wire types and error codes`

### Task 2: Identifiers and display strings

**Files:**
- Create: `crates/bkbus-manifest/Cargo.toml`, `src/lib.rs`, `src/ident.rs`, `src/display.rs`
- Test: `crates/bkbus-manifest/tests/ident.rs`

**Interfaces:**
- From 00: `check_identifier(kind: IdKind, s: &str) -> Result<(), BusError>` and `sanitize_display(s: &str, max_chars: usize) -> String`.
- Added: `pub enum IdKind { ParticipantId, LocalName, TopicName, WakeTarget }`; `pub fn split_topic(name: &str) -> Option<TopicOwner<'_>>` with `pub enum TopicOwner<'a> { Participant { id: &'a str, local: &'a str }, Automation { id: &'a str, local: &'a str }, Bus { local: &'a str } }`; `pub fn check_display(field: &'static str, s: &str, max_chars: usize) -> Result<(), BusError>` (rejects over-long strings with `invalid-manifest`); `pub fn name_skeleton(s: &str) -> String` (UTS #39 skeleton of the case-folded string, through `unicode_security::skeleton`, for the uniqueness and reserved-name checks in section 07).

- [ ] **Step 1: Write the failing tests:**
  - `participant_ids`: `com.bearingkind.tasktray` and `A1.b_c-d` are OK. `bus`, `owner`, `com`, `.com`, `com.`, `com..x`, `com.bear/x`, `com.ü`, and a 129-character ID are all rejected.
  - `local_names`: `task.created`, `agent.run` and `a` are OK. `Task`, `.x`, `-x`, `a/b`, a name with a space, and a 65-character name are rejected.
  - `topic_names`: `com.bearingkind.gmailtray/mail.received` and `owner/lupe-mail/x` are OK. `owner/x`, `bus/` and `com.x/` are rejected. `bus/loop.detected` is OK, and `split_topic` gives `Bus`.
  - `wake_targets`: `dev.taskflow/agent.run` is OK. `owner/x/y` is rejected, because automations declare no entries.
  - `sanitize_strips_controls_and_bidi`: `sanitize_display("a\u{202E}b\u{0007}c\u{2066}", 64) == "abc"`, and a 70-character input is cut to 64 characters.
  - `skeleton_folds_confusables`: `name_skeleton("TaskTray") == name_skeleton("ТaskTray")` (Cyrillic Т) and `== name_skeleton("tasktray")`.
- [ ] **Step 2: Run** `cargo test -p bkbus-manifest --test ident`. Expected: FAIL.
- [ ] **Step 3: Implement.** The grammars are hand-written matchers, not regexes. Bidi formatting set: U+061C, U+200E, U+200F, U+202A–U+202E, U+2066–U+2069. Controls: `char::is_control`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** — `03: identifiers and display strings`

### Task 3: Bundles

**Files:**
- Create: `src/bundle.rs`
- Test: `crates/bkbus-manifest/tests/bundle.rs`

**Interfaces (from 00):** `Bundle::{from_zip, from_files, hash, get, files}`. Added: `pub struct BundleLimits { pub max_compressed: u64, pub max_expanded: u64, pub max_entries: usize }` with `Default` = `2 << 20, 4 << 20, 256`; `pub fn empty_bundle_hash() -> Hash` (the hash of `[]`).

Rules: `from_zip` checks the archive length ≤ `max_compressed`, reads the central directory, rejects more than `max_entries` file entries or a declared expanded total above `max_expanded`, then extracts each file while counting the bytes actually written and stops with `invalid-bundle` past `max_expanded`. Paths: no leading `/`, no `\`, no `.` or `..` segment, no empty segment, not starting with `.manifest/`, no symlink (Unix mode `S_IFLNK` in the external attributes), no exact duplicate. Directory entries are skipped. `from_files` applies the same path rules and size limits.

- [ ] **Step 1: Write the failing tests:** `bundle_hash_matches_definition` (two files: the hash equals `sha256(canonical(json!([["a.json", hex(sha256(a))], ["b/c.js", hex(sha256(c))]])))`), `bundle_hash_independent_of_archive` (stored vs deflated, reversed entry order: equal), `empty_bundle_hash_is_hash_of_empty_array`, `zip_dotdot_rejected`, `zip_absolute_rejected`, `zip_backslash_rejected`, `zip_symlink_rejected`, `zip_duplicate_rejected`, `zip_case_variants_allowed`, `zip_directory_entries_skipped`, `zip_257_entries_rejected`, `zip_lying_sizes_stopped` (the central directory declares 1 KiB, the data inflates to 5 MiB: `invalid-bundle`), `zip_over_2mib_rejected`, and `manifest_prefix_rejected` (`.manifest/x.json`). Each asserts `ErrorCode::InvalidBundle`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement** with `zip::ZipArchive` over a `Cursor` and `Read::take(remaining + 1)` per entry.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** — `03: bundles and bundle hash`

### Task 4: `validate_manifest`

**Files:**
- Create: `src/manifest.rs`, `src/policy.rs`, `src/contract.rs`
- Test: `crates/bkbus-manifest/tests/manifest.rs`

**Interfaces (from 00):** `validate_manifest(manifest_json: &Value, bundle: Bundle) -> Result<ValidatedManifest, BusError>`, `ValidatedManifest`, `ValidatedTopic`, `ValidatedEntry`. Added:
- `pub enum Sym<T> { Declared(T), BusMax, AllCompatible }` (serialized as the value, or as `"bus-max"` / `"all-compatible"`).
- `pub struct EffectivePolicy { pub triggerable_by: TriggerableBy, pub grantable_views: BTreeMap<Capability, Vec<String>>, pub bands: Vec<Band>, pub strategies: Sym<Vec<Strategy>>, pub max_listener_timeout_ms: Sym<u32>, pub max_total_timeout_ms: Sym<u32>, pub pipe_on_step_failure: Option<OnStepFailure>, pub pipe_allow_abort: Option<bool>, pub pipe_return_view: Option<String>, pub collect_max_answer_bytes: Option<u32>, pub exportable: bool }` with `fn declared_form(&self) -> Value` (the snapshot that grants record).
- `pub struct EntryContract { pub version: u32, pub schema_hash: Hash, pub doc_hash: Hash, pub max_per_hour: u32, pub activates: bool, pub wakeable_by: WakeableBy }`.
- `pub fn content_hash(manifest: &Value, bundle_hash: &Hash) -> Hash`.

Checks, each giving `invalid-manifest` with a message naming the JSON path unless noted:
1. Serialized size ≤ 262 144 bytes (`too-large`). `bkbus_json::check_value`. Then deserialize into `Manifest`; unknown fields are rejected.
2. `manifestVersion == 1`; `id` passes `ParticipantId`; `name` ≤ 64; `version` ≤ 64 characters and non-empty; `description` ≤ 500; `docsUrl` starts with `https://` and is ≤ 2 048.
3. `components`: keys pass `LocalName` and are not `primary`; `name` ≤ 64.
4. `launch.macos.bundleId`, when present, equals `id` (§10.1). `command` arrays are non-empty. `launch` is stored and unused in the slice.
5. `listeners` present: rejected (decision above).
6. Topics: at most 64 with unique names. For each topic:
   - `name` passes `LocalName`; `mode` is valid; `schemaVersion` ≥ 1.
   - The schema is inline at `bundle:/.manifest/topic/<name>/schema` and compiled `Payload`.
   - `resultSchema` is present iff the mode is `collect`, at `…/result`, compiled `Result`.
   - Views: names pass `LocalName` and are not `full`, with fields in `schema.field_names()`. `views` in the result include `"full"` mapped to every field.
   - `doc` is required, ≤ 2 000.
   - `examples` ≤ 3, each ≤ 4 096 bytes serialized, each validates (`StepMeter::new(100_000)`).
7. Policy defaults (§6.3):
   - `triggerableBy` defaults to `publisher-only`.
   - `grantableViews` defaults to `{<own capability>: ["full", …declared views]}`, with no `export` entry. Every named view must exist; capability keys are limited to `observe`/`respond`/`transform`/`export`, and only the topic's own capability or `export` is allowed.
   - `bands` (collect/pipe only) defaults to `["normal"]`.
   - `strategies` (collect only) defaults to `AllCompatible`. When declared, each must be compatible with the result schema (§8.3: `merge` needs `root_type() == Some("object")`, `concat` needs `Some("array")`).
   - `maxListenerTimeoutMs` ≤ 5 000 (`BusMax` when absent). `maxTotalTimeoutMs` (collect/pipe only) ≤ 10 000.
   - `pipe.onStepFailure: abort` requires `pipe.allowAbort: true`. `pipe.returnView` names a view. `collect.maxAnswerBytes` ≤ 65 536.
   - A key outside its mode is rejected (decision above).
8. Wake entries: at most 32, unique names passing `LocalName`. `version` ≥ 1. Schema at `bundle:/.manifest/wake/<name>/schema`, compiled `WakeEntry`. `doc` ≤ 2 000. `examples` as for topics. `maxPerHour` in 1..=3600. `activates` defaults to false, `wakeableBy` to `granted`. Build the `EntryContract`.
9. `requests`: only `trigger`, `wake` and `notify` (`observe`/`respond`/`transform` are derived, never written; `export`/`import` are rejected in v1). `reason` is required and ≤ 200. A `trigger` topic passes `TopicName`. A `wake` target passes `WakeTarget`, and `entryVersions`, when present, are non-empty and ≥ 1.
10. The `ResourceMap` holds the inline schemas plus every `.json` bundle file. A `$ref` to a missing resource is `invalid-manifest`.
11. `content_hash = content_hash(&manifest_json, &bundle.hash())`. `contract_hash` per topic as under "Decisions".

- [ ] **Step 1: Write the failing tests:** `c1_validates` (C.1 with its two bundle schemas: two topics, one entry, `summary` view fields `["taskId","title","attributes","revision"]`, `views["full"]` holding all six fields), `c1_content_hash_frozen` (the hash equals the value frozen in `conformance/fixtures/participants/tasktray/expected.json`, written in Task 6 from a first green run and checked by hand against the formula with `python3 -I conformance/fixtures/hash.py`), `missing_bundle_schema`, `listeners_rejected_in_slice`, `export_request_rejected`, `observe_request_rejected`, `view_unknown_field`, `view_named_full_rejected`, `grantable_views_default_recorded`, `timeouts_default_bus_max` (`declared_form()` gives `"bus-max"`), `strategies_merge_needs_object_result`, `abort_needs_allow_abort`, `pipe_key_on_dispatch_rejected`, `example_must_validate`, `example_over_4kib_rejected`, `max_per_hour_3601_rejected`, `launch_bundle_id_must_equal_id`, `docs_url_http_rejected`, `name_65_rejected`, `manifest_over_256kib_too_large`, `entry_contract_doc_hash` (`doc_hash == sha256(doc.as_bytes())`), and `contract_hash_ignores_examples` (two manifests differing only in `examples` give the same topic `contract_hash`).
- [ ] **Step 2: Run** `cargo test -p bkbus-manifest --test manifest`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** — `03: manifest validation, policy defaults, entry contracts`

### Task 5: `validate_automation`

**Files:**
- Create: `src/automation.rs`
- Test: `crates/bkbus-manifest/tests/automation.rs`

**Interfaces (from 00):** `validate_automation(bundle: Bundle) -> Result<ValidatedAutomation, BusError>`.

Checks:
- `automation.json` exists at the bundle root and parses as I-JSON into `AutomationManifest` (unknown fields rejected). `manifestVersion == 1`. `id` passes `LocalName`, `name` ≤ 64, `description` ≤ 500.
- `module` exists in the bundle and ends in `.js` or `.wasm`.
- `subscribe` is non-empty: each `topic` passes `TopicName` and appears at most once; `view` passes `LocalName` or is `full`; `schemaVersions` is non-empty with each ≥ 1; `reason` is required (≤ 200) unless the topic is the automation's own `owner/<id>/…`; `fields`, when present, are non-empty, unique and pass `LocalName`.
- Mode-dependent checks (`band` only for collect/pipe, `fields` within the view, a handler for each mode) are deferred to proposal time in section 07 (Appendix A).
- `requests` only `trigger`/`wake`/`notify`.
- `topics` are dispatch only, validated as in Task 4 with the full name `owner/<id>/<name>`.
- `timeoutMs` in 1..=5000. `retry.max` in 1..=3 (stored; retries are M2).
- `content_hash = bundle.hash()`.

- [ ] **Step 1: Write the failing tests:** `spec_automations_validate` (all five fixture automations from Task 6), `automation_content_hash_is_bundle_hash`, `automation_json_required`, `module_missing`, `module_bad_extension`, `automation_duplicate_topic`, `reason_required_for_foreign_topic`, `own_topic_needs_no_reason`, `collect_topic_declaration_rejected` (an automation `topics` entry with `mode: "collect"`), `timeout_5001_rejected`, and `unknown_field_rejected`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** — `03: automation validation`

### Task 6: Conformance fixtures

**Files** (all under `conformance/fixtures/`):
- `README.md` (what each fixture stands for and which spec section it comes from)
- `hash.py` (an independent content-hash and bundle-hash calculator for the `expected.json` files; `python3 -I`)
- `participants/gmailtray/manifest.json` and `schemas/mail.received.json`; `participants/gmailtray-starred/` (the same, plus topic `mail.starred`)
- `participants/tasktray/manifest.json` (Appendix C.1 verbatim), `schemas/task.json` and `schemas/task-status.json` (verbatim), `expected.json`; `participants/tasktray-create/` (plus entry `task.create`)
- `participants/taskflow/manifest.json`
- `automations/lupe-mail-js/{automation.json,index.js}` (automation name `lupe-mail`), `automations/agent-tasks/…`, `automations/review-ready/…` (§17.1 verbatim, with the `// automation.json` comment lines dropped), `automations/starred-to-task/…` (§17.4 verbatim)
- `automations/starred-to-task-probe/…`: the `starred-to-task` manifest under the name `starred-to-task-probe`, whose handler wakes with `notes` set to `Object.keys(event.payload).sort().join(",")` (used by 10 and 11 to show the projection, §7.2)
- `automations/spin/…`: a dispatch handler that never returns (`for (;;) {}`), on `mail.starred` (used by 10's timeout test)
- `automations/lupe-mail-rust/automation.json`: the same as `lupe-mail-js`'s (name `lupe-mail`, so a test never loads both into one node) but with `"module": "lupe_mail.wasm"`. The crate itself (`Cargo.toml`, `src/lib.rs`) is section 05's (05 Task 4), and so is `cargo xtask fixtures`, which builds it into `lupe_mail.wasm` in this directory (gitignored, not committed). If 05 has not landed, write only `automation.json` here; tests that need the `.wasm` are 05's, 06's and 11's.

Content the spec leaves to us, fixed here:
- **GmailTray** `mail.received` (dispatch, v1). Fields, each with a `description`: `account`, `from`, `fromAddress` (lowercase mailbox), `domainAuth` (`enum ["pass","fail","none"]`), `subject`, `receivedAt`, `threadId`, `snippet`. Required: all except `snippet`. View `headers` = `["account","from","fromAddress","domainAuth","subject","receivedAt","threadId"]`. Policy `grantableViews: { observe: ["headers","full"] }` (§17.1). Two examples, one from `lupe@example.com` with `domainAuth: "pass"`.
- **`mail.starred`** (§17.4): fields `threadId`, `subject`, `fromAddress`, `snippet`. View `headers` = `["threadId","subject","fromAddress"]`. Two examples, `example-1.json` and `example-2.json`, also stored as `DryRunInput` files (`{"kind":"event","topic":…,"payload":…}`) next to the manifest for §17.4 step 3.
- **TaskTray `tasktray-create`** entry `task.create`: `{ title (string ≤ 500), notes? (string ≤ 20 000) }`, `maxPerHour: 30`, `activates: false`, version 1, one example.
- **Taskflow**: `id: "dev.taskflow"`. Entry `agent.run` (version 1, `{ project, prompt, label }`, all required strings, `maxPerHour: 20`, `activates: false`, `wakeableBy: "automations"`, doc as §10.1).

- [ ] **Step 1: Write the fixtures**, then run `cargo test -p bkbus-manifest` (Tasks 4 and 5 already reference them). Expected: PASS, except the frozen-hash tests.
- [ ] **Step 2: Freeze hashes.** Run `python3 -I conformance/fixtures/hash.py participants/tasktray`. It prints the bundle hash and content hash. Write them to `expected.json` and check they equal the Rust values (`cargo test -p bkbus-manifest c1_content_hash_frozen`). Expected: PASS.
- [ ] **Step 3: Run** `cargo xtask vectors` (it also covers `conformance/fixtures/**/*.json`; extend the glob in this step). Expected: exit 0.
- [ ] **Step 4: Commit** — `03: conformance fixtures for §17.1, C.1 and §17.4`

---

## Section acceptance

```bash
cargo test -p bkbus-proto -p bkbus-manifest
cargo clippy --workspace -- -D warnings
cargo xtask vectors
python3 -I conformance/fixtures/hash.py --check      # every expected.json matches
```

## Sol review

As in section 01, with the brief: "Review $ART/diff implementing docs/plans/m1-core-slice/03-manifest.md against docs/spec.md §5.3, §5.4, §6.2–§6.5, §8.3, §9.5, §9.6, §10.1, §11.1, §11.3, §13.7, §20 and Appendices B.4 and C. Look for: manifest rules missing or applied to the wrong field; bundle path and size checks an archive can bypass; hash definitions that differ from the spec (content hash byte layout, bundle hash, contract hash); policy defaults not recorded symbolically; fixture content contradicting the spec's examples. Report numbered findings with severity, file:line, problem, fix." Record dispositions in `reviews/03-sol.md`.

## Handoff

- Section 04 stores `ValidatedManifest`/`ValidatedAutomation` pieces: the manifest JSON, the bundle files, `content_hash`, per-topic `contract_hash`, `schema.hash()`, `field_hashes()`, `EffectivePolicy::declared_form()`, and `EntryContract`.
- Section 07 runs the checks deferred to proposal and approval time: mode-dependent `band`/`fields`/handler checks, `trigger` on collect/pipe, and name uniqueness and reserved names through `name_skeleton`.
- Section 05 owns the `lupe-mail-rust` crate and adds `cargo xtask fixtures`, which builds it into `conformance/fixtures/automations/lupe-mail-rust/lupe_mail.wasm`.
- The fixtures under `conformance/fixtures/` are shared by sections 07, 10 and 11. Don't fork copies.
