# 03. Manifests, bundles and wire types

**Goal:** the shared conformance fixtures of §17.1, Appendix C.1 and §17.4 (created first, with their frozen hashes, so every consumer finds them in place), the wire types (`bkbus-proto`), and the rules that turn a submitted manifest, or an automation directory, into a validated, hashed object the router can install (`bkbus-manifest`).

**Crates:** `crates/bkbus-proto` (serde types, `ErrorCode`, `BusError`; depends on `bkbus-json` and `bkbus-types`, and re-exports `DeliveredEnvelope`, `NotificationAction`, `TraceInfo`, `EventSource` and `BusErrorWire` from `bkbus-types`; 03 gives it no cargo features), `crates/bkbus-manifest` (depends on `bkbus-json`, `bkbus-schema`, `bkbus-proto`, `zip`, `unicode-security`; cargo feature `testing` for the fixture loaders). Also `conformance/fixtures/` (inputs and `hash.py`) and the `vectors` glob in `xtask`.

**Spec:** §5.3 (identifiers, display strings), §5.4 (content hash, register limits), §6.2–§6.5, §8.3 (strategy compatibility), §9.5 (bundles), §9.6 (automations), §10.1 (wake entries, entry contract, launch target), §11.1 (no export/import in v1), §11.3 (requests), §12.2 (`traceWarning`), §13.7 (limits), §20 (M1: participant bundles carry schemas only), Appendices A, B (B.2/B.3/B.4), C and E. Amendment: Task 0 writes the hash text-form amendment (spec-gaps #66).

**Prerequisites:** units 01 and 02 are merged (Task 1 copies `conformance/vectors/schema/c1/task.json`, which 02 writes), and 05a Task 1 (`bkbus-types`) is merged. If `crates/bkbus-types` does not exist, stop: 03 cannot start. Note the base commit with `git rev-parse HEAD`.

## Global constraints (verbatim values)

- Identifiers are ASCII. The participant ID is `[A-Za-z0-9]+(\.[A-Za-z0-9_-]+)+`, at most 128 characters. Topic local names, wake entry names, view names, listener IDs, automation IDs and component name keys are `[a-z0-9][a-z0-9._-]*`, at most 64 characters. A topic name is `<participant ID>/<local>` or `owner/<automation ID>/<local>`. `primary` is reserved as a component key, `full` as a view name, and `bus` and `owner` as participant IDs (the grammar already excludes them).
- Display strings: `name` ≤ 64 characters, `description` ≤ 500, `reason` ≤ 200, `doc` ≤ 2 000 (Unicode scalar values). They are rendered as plain text with control and bidi formatting characters removed.
- Defaults, owner-configurable (§13.7), passed in as `ManifestLimits` and `BundleLimits`: manifest ≤ 256 KiB, topics per participant ≤ 64, wake entries ≤ 32; bundle ≤ 2 MiB compressed, ≤ 4 MiB expanded, ≤ 256 entries. Listeners per participant: 32 by default, but M1 accepts only `listeners: []` (gap #5). `examples` ≤ 3, each ≤ 4 KiB. `maxPerHour` ≤ 3 600. `docsUrl` is `https://` only, ≤ 2 048 characters. Payload ≤ 64 KiB.
- Unknown fields in a manifest or automation manifest are rejected.
- Content hash: `SHA-256(JCS(manifest) ‖ bundleHash)`, with the 32 raw bytes of the bundle hash appended (the hash of an empty bundle when there is none). Bundle hash: SHA-256 over JCS of `[[path, lowercase-hex SHA-256(file)]…]`, sorted by path in UTF-8 byte order. An automation's content hash is the bundle hash of its files, `automation.json` included.
- Policy defaults are recorded symbolically, so changing a bus-wide setting never invalidates a grant (§6.5). Every omitted policy field is recorded symbolically, not only the bus-dependent ones: `"bus-max"`, `"all-compatible"`, and `"default"` for the fixed defaults (Sol 03 round 2 #1, spec-gaps #69).
- In v1 the bus rejects `export` and `import` requests (§11.1). M1 participant bundles carry schemas only; hosted participant listeners arrive in M2 (§20).

## Decisions this section makes

- **A participant manifest with `listeners` is rejected** in this slice (`invalid-manifest`, "hosted participant listeners arrive in M2"). §20 says M1 accepts participant bundles for schemas only. (gap #5)
- **`launch` is accepted inertly** (00, slice simplifications). It is validated (Task 5, check 4) and returned in `ValidatedManifest::launch`. 07a stores it as an unapproved launch target; nothing in the slice approves or uses it, and wakes behave as if the participant had no launch target. Appendix C.1 therefore registers verbatim, and no no-launch variant exists.
- **Bundle files as schema resources** (gap #10, preserving the spec; any suffix, Sol's review of amendment 0004 #7: §6.4 names a resource by path, not by suffix): every bundle file is parsed with `bkbus_json::parse_bytes`. One that parses is inserted into the resource map at `bundle:/<path>`. One that does not is kept as opaque bundle data (it still counts in the bundle hash) and is an error only when a schema `$ref` reaches it: then `invalid-bundle`, naming the file and the parse error. An unreferenced file that does not parse (a `.js` module, a malformed `.json` file) never makes the bundle invalid. Bundle paths starting with `.manifest/` are rejected (§6.4).
- **Policy keys that don't apply to the topic's mode** (for example `pipe.allowAbort` on a dispatch topic, per the "Applies to" column of §6.3) are `invalid-manifest`. (gap #6)
- **Over-long display strings in manifests are rejected** (`invalid-manifest`), not cut. Only notification texts are cut (§10.4, unit 07c). (gap #7)
- **`doc` hash** in an entry contract: `sha256(doc as UTF-8 bytes)`. (gap #8)
- **Topic contract hash** (`ValidatedTopic::contract_hash`, the "same contract" test of §5.4 and §6.5): `canonical_hash({"mode", "schemaHash", "resultSchemaHash" (or null), "views" (name → field list, "full" excluded), "policy" (declared form, defaults symbolic), "doc"})`. `examples` are excluded, because they may change with any manifest version (§6.2). (gap #9)
- **Entry contract hash** (`ValidatedEntry::contract_hash`): `canonical_hash` of the contract in the Appendix C `entryContract` shape, `{"version", "schemaHash", "docHash", "maxPerHour", "activates", "wakeableBy"}`, hashes as lowercase hex. A narrowing (lower `maxPerHour`, `activates` turned off) changes this hash without a new version, so 04 keeps a history of contracts per entry version. (new gap row, see the unit report)
- **`EntryContract::change_from(old)`** is the one classification of an entry contract change (§10.1): `Same` when equal; `Narrowing` when `version`, `schemaHash`, `docHash` and `wakeableBy` are equal, nothing widened, and `maxPerHour` went down or `activates` went from true to false; `Changed` otherwise. Narrowing `wakeableBy` (for example `granted` → `automations`) is `Changed`, because §10.1 allows only the two named changes without a new version.
- **Fixture bundle rules** (normative for every consumer, Rust and TypeScript): a participant fixture's manifest is `manifest.json` and its bundle is the files under `schemas/`, at paths `schemas/<file>`; other files (`expected.json`, `example-*.json`) are not in the bundle. An automation fixture's bundle is every regular file in its directory, recursively, except `expected.json`, `Cargo.toml`, `Cargo.lock` and anything under `src/` or `target/`. So the bundle of a crate-backed fixture (05a) is `automation.json` plus the built `.wasm`.

## Review focus

1. **A manifest whose topic `$ref`s a bundle schema that isn't in the bundle**: `invalid-manifest` naming the URI, not a panic or `invalid-bundle`. Test: `missing_bundle_schema`.
2. **Zip entries with Windows separators (`a\..\b`), duplicate names differing only in case, and directory entries**: separators are rejected; names differing in case are allowed, because bundle paths are case-sensitive and only exact duplicates are rejected; directory entries are skipped. Tests: `zip_backslash_rejected`, `zip_case_variants_allowed`, `zip_directory_entries_skipped`.
3. **A zip whose central directory lies about sizes** (a "zip bomb"): extraction stops at 4 MiB of actual output. Test: `zip_lying_sizes_stopped`.
4. **Two topic declarations with the same payload schema but a different view, policy, result schema or `doc`** get different contract hashes and the same schema hash. This is what lets 04 and 07a refuse a same-version change that `schema_hash` alone would miss (#8). Test: `contract_hash_covers_views_policy_doc_result`.
5. **An entry change that lowers `maxPerHour` while also editing `doc`** is `Changed`, not `Narrowing`. Test: `entry_change_narrowing_plus_doc_is_changed`.
6. **C.1 with its `launch` block** validates and keeps `launch` (inert). Test: `c1_launch_kept_inert`.
7. **A bundle file that does not parse** fails only when a schema reaches it, as `invalid-bundle` naming the file. Tests: `unreferenced_malformed_json_accepted`, `referenced_malformed_json_rejected`, `schema_file_without_json_suffix` (a schema at `schemas/task.schema`, referenced from a topic, registers; amendment 0004 review).

---

### Task 0: Amendment for the text form of hashes (spec-gaps #66)

**Files:** create `docs/amendments/NNNN-hash-text-form.md` (the next free number, following `docs/amendments/README.md`; 0008 if 0004–0007 are the latest); modify `docs/spec.md` (Appendix B "Encodings", and the status line's applied list).

Appendix B says binary values in JSON are base64, but every SHA-256 hash the bus shows or records in JSON (content and bundle hashes, grant `fieldSchemaHashes`, `entryContract.schemaHash` and `docHash`, contract hashes, `ShownHashes`, `contentHash` in Appendix E) is written by this plan as 64 lowercase hex characters (`bkbus_json::Hash`). The amendment states that rule for hashes in Appendix B "Encodings", leaves base64 for other binary values (keys, nonces, tokens), and lists the fields it covers. Sol reviews it with the unit.

**Gate scope.** No hash in **03's own fixtures** (Task 1's `expected.json` files under `conformance/fixtures/`) is frozen before this commit. 02's fixtures already exist and are not re-frozen: `conformance/vectors/schema/c1/` (`task.json`, `task.update.json`, `payloads.json`, `README.md`) holds schemas and payloads and no hash; `conformance/vectors/schema/bundle-uri/expected.json` holds schema hashes, already written as 64 lowercase hex characters, the form this amendment states, so it stays as it is. The amendment names it as conforming.

- [ ] **Step 1:** write the amendment.
- [ ] **Step 2:** edit `docs/spec.md` with the same text: the hash rule in Appendix B "Encodings" (keep the edit to the sentences it touches), and the status line's applied list gains the new number and keeps every entry already there (after 02 it reads `Applied: 0001–0007.`; with 0008 it becomes `Applied: 0001–0008.`).
- [ ] **Step 3:** commit `03: amendment for the text form of hashes`.

### Task 1: Conformance fixtures and frozen hashes

Every fixture input and every frozen hash exists before the first test that reads it (Tasks 2–6 here, and 05a, 07a–c, 09, 10a, 10b, 11 later). This task writes no Rust except the `xtask` glob.

**Files** (all under `conformance/fixtures/` unless noted):
- `README.md`: what each fixture stands for, the spec section it comes from, and the fixture bundle rules (Decisions above).
- `hash.py`: an independent bundle-hash and content-hash calculator, run with `python3 -I`. Its JCS is `json.dumps(v, sort_keys=True, separators=(",", ":"), ensure_ascii=False)`, which equals RFC 8785 only for integers and BMP keys, so it **refuses** any fixture JSON holding a float or a key outside the BMP. Modes: `--self-test` (the empty bundle hash is `sha256(b"[]")`; the two-file bundle of Task 4's `bundle_hash_matches_definition` gives the same value as the formula computed inline), `--write` (writes every `expected.json`), and `--check` (recomputes every `expected.json`, and checks that the shared schema files are byte-identical: `participants/tasktray/schemas/task.json` equals `../vectors/schema/c1/task.json` (02's copy), `participants/tasktray/schemas/{task,task-status}.json` equal the copies in `participants/tasktray-create/schemas/`, and `participants/gmailtray/schemas/mail.received.json` equals the copy in `participants/gmailtray-starred/schemas/`; exit non-zero on any difference).
- `participants/tasktray/manifest.json`: Appendix C.1 **verbatim, including `launch`**. `schemas/task.json`: a byte copy of 02's `conformance/vectors/schema/c1/task.json` (`cp`, never retyped). `schemas/task-status.json`: C.1's second schema file verbatim (the `// schemas/…` comment line dropped). `expected.json`.
- `participants/tasktray-create/`: C.1 with `"version": "2.4.0"` and the extra entry `task.create`; `schemas/` holds byte-identical copies of the two C.1 schema files; `expected.json`.
- `participants/gmailtray/manifest.json`, `schemas/mail.received.json`, `expected.json`.
- `participants/gmailtray-starred/`: the GmailTray manifest with `"version": "1.1.0"` plus topic `mail.starred`; `schemas/mail.received.json` (byte-identical copy) and `schemas/mail.starred.json`; `example-1.json` and `example-2.json` (`DryRunInput` files, `{"kind":"event","topic":…,"payload":…}`, for §17.4 step 3); `expected.json`.
- `participants/taskflow/manifest.json`, `schemas/agent.run.json` (referenced as `{"$ref": "/schemas/agent.run.json"}`, as in §10.1's example), `expected.json`.
- `automations/lupe-mail-js/{automation.json,index.js,expected.json}` (automation ID `lupe-mail`), `automations/agent-tasks/…`, `automations/review-ready/…` (§17.1 verbatim, with the `// automation.json` comment lines dropped), `automations/starred-to-task/…` (§17.4 verbatim).
- `automations/starred-to-task-probe/…`: the `starred-to-task` manifest under the ID `starred-to-task-probe`, whose handler wakes with `notes` set to `Object.keys(event.payload).sort().join(",")` (used by 10a and 11 to show the projection, §7.2).
- `automations/spin/…`: a dispatch handler that never returns (`for (;;) {}`), on `mail.starred` (used by 10a's timeout test).
- `automations/lupe-mail-rust/automation.json`: the same as `lupe-mail-js`'s (ID `lupe-mail`, so a test never loads both into one node) but with `"module": "lupe_mail.wasm"`. No `expected.json`: its bundle includes the built `.wasm`, whose bytes depend on the toolchain. The crate (`Cargo.toml`, `src/lib.rs`) and `cargo xtask fixtures`, which builds `lupe_mail.wasm` here (gitignored), are 05a's. If 05a has already created the directory, add only `automation.json`. `automations/noop-dispatch-rust/` is entirely 05a's; 03 does not touch it.
- Modify: `xtask/src/main.rs` (01's `vectors` subcommand): extend its glob from `conformance/vectors/**/*.json` to also cover `conformance/fixtures/**/*.json`.

Content the spec leaves to us, fixed here:
- **GmailTray** (`com.bearingkind.gmailtray`, `"version": "1.0.0"`) `mail.received` (dispatch, v1). Fields, each with a `description`: `account`, `from`, `fromAddress` (lowercase mailbox), `domainAuth` (`enum ["pass","fail","none"]`), `subject`, `receivedAt`, `threadId`, `snippet`. Required: all except `snippet`. View `headers` = `["account","from","fromAddress","domainAuth","subject","receivedAt","threadId"]`. Policy `grantableViews: { observe: ["headers","full"] }` (§17.1). Two examples, one from `lupe@example.com` with `domainAuth: "pass"`.
- **`mail.starred`** (§17.4): fields `threadId`, `subject`, `fromAddress`, `snippet`, each with a `description`. View `headers` = `["threadId","subject","fromAddress"]`. Two examples, the same payloads as `example-1.json` and `example-2.json`.
- **TaskTray `tasktray-create`** entry `task.create`: `{ title (string ≤ 500), notes? (string ≤ 20 000) }`, `maxPerHour: 30`, `activates: false`, version 1, one example.
- **Taskflow**: `id: "dev.taskflow"`, `"version": "1.0.0"`. Entry `agent.run` (version 1, `{ project, prompt, label }`, all required strings, `maxPerHour: 20`, `activates: false`, `wakeableBy: "automations"`, doc as §10.1).
- `expected.json`: `{"bundleHash": "<hex>", "contentHash": "<hex>"}` for participants; `{"contentHash": "<hex>"}` for automations (the bundle hash, §9.6).

- [ ] **Step 0: Gate.** The amendment file from Task 0 exists, and the status line of `docs/spec.md` lists its number. If not, stop: Task 0 is not done, and no `expected.json` is written.
- [ ] **Step 1: Write the fixture inputs and `hash.py`.** Run `python3 -I conformance/fixtures/hash.py --self-test`. Expected: exit 0.
- [ ] **Step 2: Freeze hashes.** Run `python3 -I conformance/fixtures/hash.py --write`, then `python3 -I conformance/fixtures/hash.py --check`. Expected: exit 0. Task 5's `fixture_hashes_frozen` later compares the Rust values with these files; a mismatch there means one implementation is wrong, and the fix is never to rewrite `expected.json` from the Rust output.
- [ ] **Step 3: Extend the `vectors` glob and run** `cargo xtask vectors`. Expected: exit 0 (every fixture JSON file is profile-valid).
- [ ] **Step 4: Commit** `03: conformance fixtures for §17.1, C.1 and §17.4, frozen hashes`

### Task 2: `bkbus-proto` wire types and error codes

**Files:**
- Create: `crates/bkbus-proto/Cargo.toml`, `src/lib.rs`, `src/error.rs`, `src/manifest.rs`, `src/wire.rs` (B.2/B.3), `src/envelope.rs`, `src/trace.rs`, `src/catalogue.rs` (Appendix E)
- Test: `crates/bkbus-proto/tests/proto.rs`

**Interfaces (from 00, verbatim):** `ErrorCode` with `as_str()` and `rpc_code()`; `BusError { code, message, data }` with `new` and `masked()`; `impl From<BusError> for (i32, String, Value)`; `ChainKey(pub [u8; 8])`; `TraceContext { trace_id, generation, caused_by, hops, chain: Vec<ChainKey> }`; `Envelope` (§7.1, as the bus holds it: `trace: EnvelopeTrace { trace_id, generation, caused_by, hops, chain: Vec<ChainEntry> }`, `caused_by` and `signature: Option<EventSignature { key_id, alg: ES256, value }>` required and nullable (`null` is `None`); Sol 03 rounds 4 #6 and 5 #4; the §14.2 export envelope is a separate M2 type; listeners get `DeliveredEnvelope`); `ChainEntry { grantee, listener_id }`; `TraceWarning { InvalidTraceToken }`; the serde types listed in 00, including `WakeParams` (the request a waker sends), `WakeDeliveryParams` and `ActionDeliveryParams` (B.3 notifications), `PairedParams` and `GrantsChangedParams`. Re-exports: `pub use bkbus_types::{DeliveredEnvelope, NotificationAction, TraceInfo, EventSource, BusErrorWire};`. Additions this unit defines:
- `TopicPolicy` as it appears in a manifest: `PartialTopicPolicy` with every field `Option<…>` and `#[serde(rename = "pipe.onStepFailure")]` etc. for the dotted keys.
- `impl FromStr for ErrorCode` (the B.4 string), `impl From<&BusError> for BusErrorWire` and `impl BusError { pub fn from_wire(w: BusErrorWire) -> BusError }` (an unknown code string becomes `not-permitted` with the original string in `data.wireCode`). These are the conversions that sit above `bkbus-types` (#15).
- `masked()`: code `not-granted`, message exactly `"not granted"`, `data: None`. The JSON-RPC triple of a masked error is therefore `(-32010, "not granted", {"code":"not-granted"})` whatever the real reason was (00, contract "Authorization").
- `WakeDeliveryParams { wake_delivery_id, wake_id, entry, entry_version: ContractVersion, payload: Value, source: EventSource, timeout_ms: u32, trace_token: String, idempotency_key: Option<String> }` (B.3 `wake`).
- `ActionDeliveryParams { action_delivery_id: String, action: WireNotificationAction, timeout_ms: u32, trace_token: String }` (B.3 `action`), where `WireNotificationAction { notification_id, action_id, data: Option<Value>, trace: TraceInfo }` is the wire form of `bkbus_types::NotificationAction`, with `impl TryFrom<&NotificationAction> for WireNotificationAction` (parses the JSON text with `bkbus_json::parse`). `bkbus-types` carries JSON as text for postcard; on the wire `data` must be a JSON value, so the conversion lives here.
- Every result that can carry a trace warning has `trace_warning: Option<TraceWarning>`, serialized as `traceWarning` and omitted when `None`: `PublishResult`, `WakeResult`, `NotifyResult` (B.2, §12.2).
- `ChainKey` and `TraceContext` derive `Serialize`/`Deserialize` (07c encodes them with postcard inside tokens); they never appear in a JSON-RPC message.
- **Left to later units** (00 "bkbus-proto" and "Owner wire types"): `src/lib.rs` declares only this task's modules, and `Cargo.toml` has an empty `[features]` table. 07a Task 5 adds the `dev-approval` feature and creates `bkbus_proto::owner` (07c and 10a add to it); 07b Task 1 adds `TokenState`; 08a adds `bkbus_proto::paths`. 03 defines none of these, so no 03 test or acceptance command names the feature.

B.4 table (normative for `rpc_code`): `unsupported-version` −32001, `not-paired` −32002, `identity-mismatch` −32003, `not-permitted` −32004, `not-granted` −32010, `policy-forbids` −32011, `invalid-payload` −32020, `invalid-manifest` −32021, `invalid-bundle` −32022, `immutable-version` −32023, `too-large` −32024, `schema-version-conflict` −32025, `rate-limited` −32030, `overloaded` −32031, `hop-limit` −32032, `kv-quota-exceeded` −32033, `unknown-topic` −32040, `unknown-entry` −32041, `not-running` −32044, `participant-disabled` −32050, `bus-paused` −32051.

- [ ] **Step 1: Write the failing tests:**
  - `error_codes_match_b4`: a table test over all 21 variants checks `as_str`, `rpc_code` and `from_str` against the list above.
  - `masked_error_is_fixed`: `BusError::masked()` converts to `(-32010, "not granted", {"code":"not-granted"})`, and has no other data key.
  - `error_wire_round_trip`: `BusError::from_wire(BusErrorWire::from(&e))` keeps code and message for every variant.
  - `manifest_rejects_unknown_field`: the C.1 manifest read from `conformance/fixtures/participants/tasktray/manifest.json` with an added `"extra": 1` fails to deserialize. `Manifest`, `AutomationManifest`, `TopicDeclaration`, `WakeEntry`, `Subscription`, `ListenerDeclaration` and `Launch` are all `deny_unknown_fields`.
  - `c1_round_trips`: the same fixture file deserializes into `Manifest`, re-serializes, and has the same `canonical` as the input; `launch.macos` is the `bundleId` variant.
  - `launch_variants`: `{"macos":{"command":["/usr/local/bin/x"]}}` and `{"linux":{"flatpak":"com.example.App"}}` deserialize; `{"macos":{"bundleId":"a.b","command":["x"]}}` fails.
  - `dotted_policy_keys`: `{"pipe.onStepFailure":"abort","pipe.allowAbort":true}` deserializes into `PartialTopicPolicy`.
  - `request_variants`: `{"capability":"wake","target":"dev.taskflow/agent.run","reason":"x"}` gives the wake variant, and `{"capability":"observe",…}` gives the observe variant (accepted by serde; rejected by validation in Task 5).
  - `wake_delivery_shape`: `WakeDeliveryParams` serializes with exactly the B.3 keys (`wakeDeliveryId`, `wakeId`, `entry`, `entryVersion`, `payload`, `source`, `timeoutMs`, `traceToken`, and `idempotencyKey` only when set); `WakeParams` (the request) has `participant`, `entry`, `entryVersion`, `payload`, optional `traceToken` and `idempotencyKey`, and no `wakeDeliveryId`.
  - `action_delivery_data_is_json`: a `NotificationAction` with `data: Some("{\"a\":1}".into())` converts to `WireNotificationAction` and serializes with `"data":{"a":1}` (an object, not a string), and `"trace":{"traceId":…,"hops":0}`.
  - `trace_warning_wire_value`: `PublishResult { event_id, trace_warning: Some(InvalidTraceToken) }` serializes `"traceWarning":"invalid-trace-token"`; with `None` the key is absent. Same for `WakeResult` and `NotifyResult`.
  - `trace_context_postcard_round_trip`: a `TraceContext` with three `ChainKey`s survives `postcard::to_allocvec` and back.
  - `reexports_are_types_crate`: `let _: bkbus_types::DeliveredEnvelope = bkbus_proto::DeliveredEnvelope { … };` compiles (type identity, not a copy).
- [ ] **Step 2: Run** `cargo test -p bkbus-proto`. Expected: FAIL.
- [ ] **Step 3: Implement** the types. `Request` is an internally tagged enum on `capability`; `Launch` has optional `macos` and `linux`, each an untagged enum of single-key structs with `deny_unknown_fields`; `Pending` is tagged on `kind`; all fields are camelCase.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `03: wire types and error codes`

### Task 3: Identifiers and display strings

**Files:**
- Create: `crates/bkbus-manifest/Cargo.toml`, `src/lib.rs`, `src/ident.rs`, `src/display.rs`
- Test: `crates/bkbus-manifest/tests/ident.rs`

**Interfaces (from 00):** `check_identifier(kind: IdKind, s: &str) -> Result<(), BusError>`, `IdKind { ParticipantId, LocalName, TopicName, WakeTarget }`, `split_topic(name: &str) -> Option<TopicOwner<'_>>` with `pub enum TopicOwner<'a> { Participant { id: &'a str, local: &'a str }, Automation { id: &'a str, local: &'a str }, Bus { local: &'a str } }`, `sanitize_display(s: &str, max_chars: usize) -> String`, `check_display(field: &'static str, s: &str, max_chars: usize) -> Result<(), BusError>` (rejects over-long strings with `invalid-manifest`), `name_keys(s: &str) -> NameKeys` (00's contract, defined there once: the pairwise test `NameKeys::collides` of spec-gaps #73, for the uniqueness and reserved-name checks in 07a and 08b).

- [ ] **Step 1: Write the failing tests:**
  - `participant_ids`: `com.bearingkind.tasktray` and `A1.b_c-d` are OK. `bus`, `owner`, `com`, `.com`, `com.`, `com..x`, `com.bear/x`, `com.ü`, and a 129-character ID are all rejected.
  - `local_names`: `task.created`, `agent.run` and `a` are OK. `Task`, `.x`, `-x`, `a/b`, a name with a space, and a 65-character name are rejected.
  - `topic_names`: `com.bearingkind.gmailtray/mail.received` and `owner/lupe-mail/x` are OK. `owner/x`, `bus/` and `com.x/` are rejected. `bus/loop.detected` is OK, and `split_topic` gives `Bus`.
  - `wake_targets`: `dev.taskflow/agent.run` is OK. `owner/x/y` is rejected, because automations declare no entries.
  - `sanitize_strips_controls_and_bidi`: `sanitize_display("a\u{202E}b\u{0007}c\u{2066}", 64) == "abc"`, and a 70-character input is cut to 64 characters.
  - `skeleton_folds_confusables`: `TaskTray` collides with `ТaskTray` (Cyrillic Т) and `tasktray`; `Straße` with `STRASSE`; `Invoice` with `invoice` and `lnvoice`.
- [ ] **Step 2: Run** `cargo test -p bkbus-manifest --test ident`. Expected: FAIL.
- [ ] **Step 3: Implement.** The grammars are hand-written matchers, not regexes. Bidi formatting set: U+061C, U+200E, U+200F, U+202A–U+202E, U+2066–U+2069. Controls: `char::is_control`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `03: identifiers and display strings`

### Task 4: Bundles and fixture loaders

**Files:**
- Create: `src/bundle.rs`, `src/testing.rs` (`#[cfg(feature = "testing")] pub mod testing;`)
- Test: `crates/bkbus-manifest/tests/bundle.rs`

**Interfaces (from 00):** `Bundle::{from_zip, from_files, hash, get, files}`, `BundleLimits { max_compressed, max_expanded, max_entries }` with `Default` = `2 << 20, 4 << 20, 256`, and `empty_bundle_hash() -> Hash` (the hash of `[]`). Added, feature `testing` (used by 07a–c, 09, 10a, 10b; 11 implements the same rules in TypeScript from the README):
- `pub fn fixtures_dir() -> PathBuf` (`env!("CARGO_MANIFEST_DIR")/../../conformance/fixtures`).
- `pub fn participant_fixture(name: &str) -> (Value, Bundle)`: `participants/<name>/manifest.json` parsed with `bkbus_json::parse_bytes`, and the bundle of the files under its `schemas/`.
- `pub fn automation_fixture(name: &str) -> Bundle`: the bundle of `automations/<name>/` by the fixture bundle rule (Decisions).

Rules: `from_zip` checks the archive length ≤ `max_compressed`, reads the central directory, rejects more than `max_entries` entries (directory entries included, §9.5; Sol 03 round 1 #1), a local header that disagrees with the central directory, or a declared expanded total above `max_expanded`, then extracts each file while counting the bytes actually written and stops with `invalid-bundle` past `max_expanded`. Paths: UTF-8, no leading `/`, no `\`, no `.` or `..` segment, no empty segment, not starting with `.manifest/`, no symlink (Unix mode `S_IFLNK` in the external attributes), no exact duplicate. Directory entries are skipped. `from_files` applies the same path rules and size limits.

- [ ] **Step 1: Write the failing tests:** `bundle_hash_matches_definition` (two files: the hash equals `sha256(canonical(json!([["a.json", hex(sha256(a))], ["b/c.js", hex(sha256(c))]])))`, the same case `hash.py --self-test` computes), `bundle_hash_independent_of_archive` (stored vs deflated, reversed entry order: equal), `empty_bundle_hash_is_hash_of_empty_array`, `zip_dotdot_rejected`, `zip_absolute_rejected`, `zip_backslash_rejected`, `zip_symlink_rejected`, `zip_duplicate_rejected`, `zip_case_variants_allowed`, `zip_directory_entries_skipped`, `zip_257_entries_rejected`, `zip_lying_sizes_stopped` (the central directory declares 1 KiB, the data inflates to 5 MiB: `invalid-bundle`), `zip_over_2mib_rejected`, and `manifest_prefix_rejected` (`.manifest/x.json`). Each rejection asserts `ErrorCode::InvalidBundle`. With `--features testing`: `fixture_loaders_follow_bundle_rules` (`participant_fixture("gmailtray-starred")` holds exactly `schemas/mail.received.json` and `schemas/mail.starred.json`; `automation_fixture("lupe-mail-js")` holds `automation.json` and `index.js` and not `expected.json`).
- [ ] **Step 2: Run** `cargo test -p bkbus-manifest --features testing --test bundle`. Expected: FAIL.
- [ ] **Step 3: Implement** with `zip::ZipArchive` over a `Cursor` and `Read::take(remaining + 1)` per entry.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `03: bundles, bundle hash, fixture loaders`

### Task 5: `validate_manifest`, contract hashes and entry contracts

**Files:**
- Create: `src/manifest.rs`, `src/policy.rs`, `src/contract.rs`
- Test: `crates/bkbus-manifest/tests/manifest.rs`, `crates/bkbus-manifest/tests/contract.rs`

**Interfaces (from 00):** `validate_manifest(manifest_json: &Value, bundle: Bundle, limits: &ManifestLimits) -> Result<ValidatedManifest, BusError>` (`ManifestLimits { max_manifest_bytes, max_topics, max_wake_entries }`, the node's configured §13.7 limits, `Default` = 256 KiB, 64, 32; Sol 03 rounds 10–12); `ValidatedManifest { manifest, bundle, content_hash, topics, entries, launch: Option<Launch> }`; `ValidatedTopic { decl, full_name, schema, result_schema, views, policy, contract_hash }`; `ValidatedEntry { decl, schema, contract, contract_hash }`; `EntryContract { version, schema_hash, doc_hash, max_per_hour, activates, wakeable_by }` with `change_from(&self, old) -> ContractChange`; `content_hash(manifest, bundle_hash)`; `Sym<T> { Declared(T), BusMax, AllCompatible }`. Added:
- `pub enum ContractChange { Same, Narrowing, Changed }`.
- `EntryContract` derives `Serialize`/`Deserialize` in the Appendix C `entryContract` shape (camelCase, hashes as hex), so 07a puts it into `Grant.entryContract` unchanged and 04 stores it as JSON; `pub fn contract_hash(&self) -> Hash` (the Decisions formula; `ValidatedEntry::contract_hash` is this value).
- One private function, `topic_contract_hash`, computes the topic formula of the Decisions; `validate_manifest` and `validate_automation` (Task 6) both call it, and `ValidatedTopic::contract_hash` is its value.
- `Sym<T>` serializes as the value, or as `"bus-max"` / `"all-compatible"`.
- `pub struct EffectivePolicy { pub triggerable_by: TriggerableBy, pub grantable_views: BTreeMap<Capability, Vec<String>>, pub bands: Vec<Band>, pub strategies: Sym<Vec<Strategy>>, pub max_listener_timeout_ms: Sym<u64>, pub max_total_timeout_ms: Sym<u64>, pub pipe_on_step_failure: Option<OnStepFailure>, pub pipe_allow_abort: Option<bool>, pub pipe_return_view: Option<String>, pub collect_max_answer_bytes: Option<u32>, pub exportable: bool, pub mode: TopicMode, pub declared: PartialTopicPolicy }` with `fn declared_form(&self) -> Value` (the snapshot that grants record; omitted fields symbolic, spec-gaps #69). Declared timeouts are `u64` (any positive JSON integer; Sol 03 round 2 #7).

Checks, each giving `invalid-manifest` with a message naming the JSON path unless noted:
1. Serialized size ≤ `limits.max_manifest_bytes`, the caller's configured limit (`too-large`; §13.7, default `MAX_MANIFEST_BYTES` = 262 144; never a fixed cap here). `bkbus_json::check_value`. Then deserialize into `Manifest`; unknown fields are rejected.
2. `manifestVersion == 1`; `id` passes `ParticipantId`; `name` ≤ 64; `version` ≤ 64 characters and non-empty; `description` ≤ 500; `docsUrl` starts with `https://` and is ≤ 2 048.
3. `components`: keys pass `LocalName` and are not `primary`; `name` ≤ 64.
4. `launch`, when present: `macos.bundleId` equals `id` (§10.1); `command` arrays name a program (non-empty, with a non-empty first string; later arguments may be empty, Appendix C `string[]`); `launchdLabel`, `flatpak`, `dbusName` and `systemdUnit` are non-empty and ≤ 256 characters. The value is returned in `ValidatedManifest::launch` and used for nothing else here (inert, Decisions).
5. `listeners` with any entry: rejected (Decisions); `listeners: []` declares no listener and is accepted (Sol 03 round 1 #13).
6. Topics: at most `limits.max_topics` (default 64) with unique names. For each topic:
   - `name` passes `LocalName`; `mode` is valid; `schemaVersion` in 1..=`u32::MAX` (`ContractVersion`, spec-gaps #72: Appendix D.1 carries it as `u32`).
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
   - `maxListenerTimeoutMs` ≥ 1 (`BusMax` when absent). `maxTotalTimeoutMs` (collect/pipe only) ≥ 1. Declared timeouts are caps: the deadline is the smallest of the listener's `timeoutMs`, the topic's cap and the bus maximum (§8.5), which the owner may change, so no upper bound is checked here (Sol 03 round 1 #7).
   - `pipe.onStepFailure: abort` requires `pipe.allowAbort: true`. `pipe.returnView` names a view. `collect.maxAnswerBytes` in 0..=65 536 (§6.3 sets only the upper bound).
   - A key outside its mode is rejected (Decisions).
8. Wake entries: at most `limits.max_wake_entries` (default 32), unique names passing `LocalName`. `version` in 1..=`u32::MAX` (as `schemaVersion`). Schema at `bundle:/.manifest/wake/<name>/schema`, compiled `WakeEntry`. `doc` ≤ 2 000. `examples` as for topics. `maxPerHour` in 0..=3600 (§10.1 sets only the upper bound; 0 keeps the entry and lets no wake through, a narrowing change). `activates` defaults to false, `wakeableBy` to `granted`. Build the `EntryContract` and its `contract_hash`.
9. `requests`: only `trigger`, `wake` and `notify` (`observe`/`respond`/`transform` are derived, never written; `export`/`import` are rejected in v1). `reason` is required and ≤ 200. A `trigger` topic passes `TopicName`. A `wake` target passes `WakeTarget`, and `entryVersions`, when present, are non-empty and ≥ 1 (repeats allowed, as for `schemaVersions`).
10. The `ResourceMap` holds the inline schemas plus every bundle file that parses, whatever its suffix (Decisions). `compile`'s `SchemaError::UnresolvedRef { path, .. }` becomes `invalid-bundle` naming `path` and its parse error when `path` is a bundle file (of any suffix) that failed to parse, and `invalid-manifest` naming the URI otherwise.
11. `content_hash = content_hash(&manifest_json, &bundle.hash())`. `contract_hash` per topic and per entry as under Decisions.

- [ ] **Step 1: Write the failing tests.** Every C.1 test loads the one fixture through `participant_fixture("tasktray")` (feature `testing`), so the two schema resources are the same bytes in every case.
  - In `tests/manifest.rs`: `c1_validates` (two topics, one entry, `summary` view fields `["taskId","title","attributes","revision"]`, `views["full"]` holding all six fields), `c1_launch_kept_inert` (`launch == Some(Launch { macos: Some(MacLaunch::BundleId { bundle_id: "com.bearingkind.tasktray" }), linux: None })`), `fixture_hashes_frozen` (for every participant fixture with an `expected.json`, `validate_manifest` gives that `contentHash` and `bundle.hash()` that `bundleHash`; for every automation fixture with one, `automation_fixture(..).hash()` equals its `contentHash`), `c1_schema_matches_schema_vector` (`participants/tasktray/schemas/task.json` and `fixtures_dir()/../vectors/schema/c1/task.json` are byte-identical, and the fixture manifest's `task.update` schema equals the value of `c1/task.update.json`), `missing_bundle_schema`, `unreferenced_malformed_json_accepted` (C.1's bundle plus `notes/broken.json` holding `{"a":` validates, and the file is in `bundle.files()` and in the content hash), `referenced_malformed_json_rejected` (C.1 with `schemas/task.json` replaced by `{"type":` gives `invalid-bundle` whose message names `schemas/task.json`), `listeners_rejected_in_slice`, `export_request_rejected`, `observe_request_rejected`, `view_unknown_field`, `view_named_full_rejected`, `grantable_views_default_recorded`, `timeouts_default_bus_max` (`declared_form()` gives `"bus-max"`), `strategies_merge_needs_object_result`, `abort_needs_allow_abort`, `pipe_key_on_dispatch_rejected`, `example_must_validate`, `example_over_4kib_rejected`, `max_per_hour_3601_rejected`, `launch_bundle_id_must_equal_id`, `launch_empty_command_rejected`, `docs_url_http_rejected`, `name_65_rejected`, `manifest_over_256kib_too_large`.
  - In `tests/contract.rs`: `entry_contract_doc_hash` (`doc_hash == sha256(doc.as_bytes())`), `entry_contract_json_shape` (serializes to exactly the six Appendix C keys; `contract_hash == canonical_hash(that JSON)`), `contract_hash_ignores_examples` (two manifests differing only in `examples` give the same topic `contract_hash`), `contract_hash_covers_views_policy_doc_result` (starting from C.1's `task.created`, four variants that each change only the `summary` view's fields, `grantableViews`, `doc`, or, on a collect topic, the result schema: each has the same `schema.hash()` as its base and a different `contract_hash`), and the `change_from` table:
    - `entry_change_same` (identical → `Same`);
    - `entry_change_lower_max_per_hour_is_narrowing` (60 → 30);
    - `entry_change_activates_off_is_narrowing` (true → false);
    - `entry_change_both_narrowings` (→ `Narrowing`);
    - `entry_change_raise_max_is_changed` (30 → 60);
    - `entry_change_activates_on_is_changed`;
    - `entry_change_doc_is_changed`, `entry_change_schema_is_changed`;
    - `entry_change_wakeable_by_is_changed` (`granted` → `automations`);
    - `entry_change_narrowing_plus_doc_is_changed` (Review focus 5);
    - `entry_change_other_version_is_changed`.
- [ ] **Step 2: Run** `cargo test -p bkbus-manifest --features testing --test manifest --test contract`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS. If `fixture_hashes_frozen` fails, find which side breaks the formula (Rust or `hash.py`) and fix that side.
- [ ] **Step 5: Commit** `03: manifest validation, policy defaults, contract hashes`

### Task 6: `validate_automation`

**Files:**
- Create: `src/automation.rs`
- Test: `crates/bkbus-manifest/tests/automation.rs`

**Interfaces (from 00):** `validate_automation(bundle: Bundle, limits: &ManifestLimits) -> Result<ValidatedAutomation, BusError>`.

Checks:
- `automation.json` exists at the bundle root, is at most `limits.max_manifest_bytes` serialized (`too-large`), and parses as I-JSON into `AutomationManifest` (unknown fields rejected); at most `limits.max_topics` own topics. `manifestVersion == 1`. `id` passes `LocalName`, `name` ≤ 64, `description` ≤ 500.
- `module` exists in the bundle and ends in `.js` or `.wasm`. Its length has no rule beyond Task 4's path rules: the compiled JavaScript module names its entry by an index into the bytecode map, not by this path (00 "Worker channel").
- `subscribe` is required and may be empty (Appendix C types it `Subscription[]`, and §9.6 sets no minimum: an automation that only notifies, wakes or publishes subscribes to nothing). Each entry: `topic` passes `TopicName` and appears at most once; `view` passes `LocalName` or is `full`; `schemaVersions` is non-empty with each in 1..=`u32::MAX` (a repeated version is allowed: it changes no membership, and the array is kept as submitted for the content hash); `reason` is required (≤ 200) unless the topic is the automation's own `owner/<id>/…`; `fields`, when present, are unique, and may be empty, a subset of any view (§7.2; Sol 03 round 1 #5) (they are payload property names such as `threadId`, not identifiers, so no grammar applies; corrected during implementation).
- Mode-dependent checks (`band` only for collect/pipe, `fields` within the view, a handler for each mode) are deferred to proposal time in 07a (Appendix A).
- `requests` only `trigger`/`wake`/`notify`.
- `topics` are dispatch only, validated as in Task 5 with the full name `owner/<id>/<name>`, including their `contract_hash`. The resource map and the malformed-`.json` rule (Task 5 check 10) come from the same private helper Task 5 uses; `automation.json` itself must parse (`invalid-manifest` otherwise).
- `timeoutMs` ≥ 1 (a cap, as for topics). `retry.max` in 1..=3 (stored; retries are M2).
- `content_hash = bundle.hash()`.

- [ ] **Step 1: Write the failing tests:** `spec_automations_validate` (the JS fixtures `lupe-mail-js`, `agent-tasks`, `review-ready`, `starred-to-task`, `starred-to-task-probe` and `spin`, each through `automation_fixture`), `lupe_mail_rust_manifest_validates` (`automations/lupe-mail-rust/automation.json` plus a placeholder `lupe_mail.wasm` of 8 bytes, through `Bundle::from_files`: validation checks presence and extension, not the code), `automation_content_hash_is_bundle_hash`, `automation_json_required`, `empty_subscribe_validates` (an `automation.json` with `"subscribe": []`, one `notify` request and one own dispatch topic, plus its `index.js`, validates through `Bundle::from_files`), `subscribe_missing_rejected` (the same without the `subscribe` key fails with `invalid-manifest`), `module_missing`, `module_bad_extension`, `automation_duplicate_topic`, `reason_required_for_foreign_topic`, `own_topic_needs_no_reason`, `collect_topic_declaration_rejected` (an automation `topics` entry with `mode: "collect"`), `timeout_5001_rejected`, and `unknown_field_rejected`.
- [ ] **Step 2: Run** `cargo test -p bkbus-manifest --features testing --test automation`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `03: automation validation`

---

## Section acceptance

```bash
python3 -I conformance/fixtures/hash.py --self-test && python3 -I conformance/fixtures/hash.py --check
cargo test -p bkbus-proto
cargo test -p bkbus-manifest --features testing
cargo clippy -p bkbus-proto -p bkbus-manifest --features bkbus-manifest/testing -- -D warnings
cargo xtask vectors
```

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-03.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/03-manifest.md (read it, and the
bkbus-proto and bkbus-manifest parts of docs/plans/m1-core-slice/00-architecture.md) against docs/spec.md
§5.3, §5.4, §6.2-§6.5, §8.3, §9.5, §9.6, §10.1, §11.1, §11.3, §12.2, §13.7, §20 and Appendices B and C.
Work read-only. Look for: manifest rules missing or applied to the wrong field; bundle path and size checks
an archive can bypass; hash definitions that differ from the spec or from the unit's Decisions (content hash
byte layout, bundle hash, topic and entry contract hashes); an entry change that change_from misclassifies;
policy defaults not recorded symbolically; wire shapes that differ from B.2/B.3 (traceWarning, wake and
action delivery params, masked errors); fixture content contradicting the spec's examples, or a fixture
consumed before the task that creates it; a hash.py that would agree with a wrong Rust implementation.
Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/03-sol.md`, then commit the fixes.

## Handoff

Update `handoff.md` in the last commit:
- 04 stores `ValidatedManifest`/`ValidatedAutomation` pieces: the manifest JSON, the bundle files, `content_hash`, per-topic `contract_hash`, `schema.hash()`, `field_hashes()`, `EffectivePolicy::declared_form()`, each `EntryContract` with its `contract_hash`, and `launch` (inert). 04 calls `EntryContract::change_from` for its entry-history guard.
- 07a runs the checks deferred to proposal and approval time: mode-dependent `band`/`fields`/handler checks, `trigger` on collect/pipe, and name uniqueness and reserved names through `name_keys`. 07a maps contract changes to error codes; `change_from` only classifies.
- 05a owns the `lupe-mail-rust` and `noop-dispatch-rust` crates and `cargo xtask fixtures`, which builds `conformance/fixtures/automations/lupe-mail-rust/lupe_mail.wasm`.
- The fixtures under `conformance/fixtures/` (Task 1) are shared by 05a, 07a–c, 09, 10a, 10b and 11. Rust consumers load them only through `bkbus_manifest::testing::{participant_fixture, automation_fixture}`; 11 applies the README's bundle rules. Don't fork copies.
