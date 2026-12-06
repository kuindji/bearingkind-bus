# 02. Schemas

**Goal:** `bkbus-schema` holds the restricted JSON Schema 2020-12 subset of §6.4. It builds the `bundle:` resource map, runs the registration-time checks, validates instances with metering, computes the §6.5 whole-schema and per-field hashes, and derives view schemas. A frozen conformance fixture pins the hashes for every implementation.

**Crate:** `crates/bkbus-schema` (depends on `bkbus-json`, `regex`, `thiserror`).

**Spec:** §6.4 (all of it), §6.5 "Schema hashes" and the view-hash exception, §8.3 (strategy compatibility needs `root_type`), Appendix E (`{ root, resources }` export).

**Prerequisites:** section 01 is done. Note the base commit.

## Global constraints (verbatim values)

- `$ref` resolves only within the manifest and its bundle; remote references are rejected at registration.
- A reference cycle that does not consume input is rejected. "Consumes" means passing through `properties`, `additionalProperties`, `patternProperties`, `items`, `prefixItems` or `contains`.
- `pattern`/`patternProperties` use RE2 syntax, and expressions that can't be compiled are rejected.
- Not supported (rejected at registration): `$dynamicRef`, `$dynamicAnchor`, `unevaluatedProperties`, `unevaluatedItems`, `$id`, `$anchor`.
- `format` is an annotation only.
- Schemas: at most 64 KiB serialized and 32 levels of nesting. `enum`: at most 1 000 members, and each member or `const` value at most 4 KiB serialized.
- Validation: instances nested deeper than 32 levels are rejected; at most 100 000 evaluation steps.
- Step weights: `enum`/`const` cost 1 step per 64 bytes compared; `uniqueItems` 1 step per pair; `pattern` 1 step per 64 bytes scanned.
- Topic root (payload schemas): `type: object` with fields in `properties`. Every top-level field's subschema has a `description`. The root allows only `type, properties, required, additionalProperties, $defs, $schema, title, description`, and `additionalProperties` MUST be `false`. A root that is only a `$ref` is resolved first.
- Resource URIs: `bundle:/<path>`. Inline schemas are `bundle:/.manifest/topic/<local name>/schema`, `…/result` and `bundle:/.manifest/wake/<entry name>/schema`. Hash keys are `<uri>#<RFC 6901 pointer in URI-fragment form>`; the root key is `<uri>#`.

## Decisions this section makes

- **`RootKind::WakeEntry` is exempt from the topic-root rule** (like `Result`). Appendix C.1's `task.update` entry schema has no field `description`s, so applying the payload rule would reject the spec's own fixture. *00 records this; the amendment is listed in `spec-gaps.md`.*
- **Unknown keywords are rejected at registration** (`SchemaError::UnknownKeyword`). The allowed set is the 2020-12 validation and applicator vocabularies minus the unsupported list, plus the annotations `title, description, default, examples, deprecated, readOnly, writeOnly, $comment, format, contentEncoding, contentMediaType, contentSchema`. This is reported as a spec gap: the spec doesn't say what happens to unknown keywords.
- **Hash array order:** the §6.5 sentence can be read two ways. This section implements: *every* pair, the hashed subschema's own included, is sorted by key, and that one sorted array is hashed. This is reported as a spec gap needing an amendment to make it unambiguous. The fixture freezes this reading.
- **View schema key:** a derived view schema is hashed with the key `<root uri>#` (the base it is "as if" placed at) for the view itself. Referenced subschemas use their normal keys. If a field references the root itself (`"#"`), its key would collide with the view's. Such a view is rejected (`SchemaError::ViewRefsRoot`). Reported as a spec gap.

## Review focus

1. **Relative `$ref` from a copied view field.** `"#/$defs/x"` inside a field must resolve against the *original* root document, not the view. Test: `view_ref_resolves_against_original`.
2. **A cycle through `allOf`/`$ref` only (no consuming keyword) versus a recursive tree (`properties` → `$ref` → root).** The first is rejected, the second accepted. Tests: `cycle_non_consuming_rejected`, `recursive_tree_accepted`.
3. **Quadratic `uniqueItems` on a large array** stops on the step limit rather than running long. Test: `unique_items_metered`.
4. **`minLength`/`maxLength` count Unicode scalar values, not bytes**, so 4 emoji have length 4. Test: `length_counts_scalars`.
5. **A root that is a `$ref` into a bundle file** that is itself not a valid topic root is rejected, with the error naming the resolved URI. Test: `root_ref_resolved_then_checked`.

---

### Task 1: ResourceMap, URI resolution, JSON pointers

**Files:**
- Create: `crates/bkbus-schema/Cargo.toml`, `src/lib.rs`, `src/resource.rs`, `src/uri.rs`
- Test: `crates/bkbus-schema/tests/resource.rs`

**Interfaces:**
- Produces (from 00): `ResourceMap::new()`, `ResourceMap::insert(&mut self, uri: &str, schema: Value) -> Result<(), SchemaError>`.
- Private but used throughout: `struct Loc { uri: String, pointer: String }` (pointer as decoded tokens joined, with `""` for the root), `fn resolve_ref(base: &Loc, reference: &str) -> Result<Loc, SchemaError>` and `fn ResourceMap::get(&self, loc: &Loc) -> Option<&Value>`, plus `fn key(loc: &Loc) -> String`, which gives `<uri>#<fragment>` with RFC 6901 escaping (`~0`, `~1`) and RFC 3986 percent-encoding of characters not allowed in a fragment.
- `#[derive(thiserror::Error, Debug)] pub enum SchemaError` with variants at least `BadUri(String)`, `RemoteRef(String)`, `UnresolvedRef(String)`, `Unsupported { keyword: String, at: String }`, `UnknownKeyword { keyword: String, at: String }`, `TooLarge(String)`, `TooDeep(String)`, `EnumTooLarge(String)`, `BadRegex { at: String, err: String }`, `RefCycle(String)`, `BadRoot { uri: String, reason: String }`, `ViewRefsRoot`, `UnknownField(String)`. Each message names the URI and pointer.

- [ ] **Step 1: Write the failing tests:**
  - `relative_and_absolute_refs`: from base `bundle:/schemas/task.json`, `"common.json#/$defs/id"` gives `bundle:/schemas/common.json` with pointer `/$defs/id`; `"/schemas/x.json"` gives `bundle:/schemas/x.json`; `"#/a~1b"` gives a pointer whose token is `a/b`; and `"../top.json"` gives `bundle:/top.json`.
  - `remote_ref_rejected`: `"https://example.com/s.json"`, `"bundle://host/x"`, `"urn:x"` and `"other:/x"` all give `RemoteRef`.
  - `key_format`: `key` gives `"bundle:/s.json#"` for the root and `"bundle:/s.json#/properties/a~1b"`; a key with a space in it is percent-encoded (`%20`).
  - `insert_rejects_non_bundle_uri`: `insert("file:/x", …)` gives `BadUri`.
- [ ] **Step 2: Run** `cargo test -p bkbus-schema --test resource`. Expected: compile failure.
- [ ] **Step 3: Implement** RFC 3986 §5.2 reference resolution, restricted to the `bundle:` scheme with an empty authority and absolute paths (remove dot segments), and RFC 6901 pointer parsing and lookup. No general URI crate is needed.
- [ ] **Step 4: Run** the test. Expected: PASS.
- [ ] **Step 5: Commit** — `02: resource map, bundle: URI resolution, pointers`

### Task 2: Registration checks and `compile`

**Files:**
- Create: `src/check.rs`, `src/compile.rs`
- Test: `crates/bkbus-schema/tests/registration.rs`

**Interfaces:**
- Produces (from 00): `pub enum RootKind { Payload, Result, WakeEntry }`, `compile(map: &ResourceMap, root_uri: &str, kind: RootKind) -> Result<CompiledSchema, SchemaError>`, `CompiledSchema::{field_names, required, root_type}`.
- `CompiledSchema` holds an `Arc<Inner>` with the map snapshot (only the resources reachable from the root), the resolved root `Loc`, and compiled regexes keyed by `key(loc)`.

Checks, run over every subschema reachable from the root through applicators and `$ref`:
1. Each resource's serialized size is at most 65 536 bytes and its JSON depth at most 32. Otherwise `TooLarge`/`TooDeep`.
2. Keywords in the unsupported list give `Unsupported`. Keywords outside the allowed set give `UnknownKeyword`.
3. Every `$ref` resolves (`UnresolvedRef`/`RemoteRef`).
4. `enum`: at most 1 000 members, each at most 4 096 bytes serialized. `const`: at most 4 096 bytes. Otherwise `EnumTooLarge`.
5. `pattern`, and every `patternProperties` key, compiles with `regex::RegexBuilder` (`size_limit(1 << 20)`, `dfa_size_limit(1 << 20)`, Unicode on). Otherwise `BadRegex`.
6. **Cycles:** build a directed graph whose nodes are subschema keys. The edges are `$ref`, plus the non-consuming applicators: `allOf`, `anyOf`, `oneOf`, `not`, `if`, `then`, `else`, `dependentSchemas` and `propertyNames`. (`propertyNames` applies a schema to names, not a value one level down, so it is treated as non-consuming.) Edges through `properties`, `additionalProperties`, `patternProperties`, `items`, `prefixItems` and `contains` are omitted. Any cycle in this graph that contains a `$ref` edge gives `RefCycle`.
7. **Root rule** (`Payload` only): resolve the root first while it is exactly `{"$ref": …}` (a chain of such roots is followed, with cycle detection from step 6). Then check: `type == "object"`, only the allowed root keywords, `additionalProperties == false`, `properties` present, and every property value an object with a string `description`. The root-level combinators and object-count keywords listed in §6.4 are rejected.

- [ ] **Step 1: Write the failing tests**, one per check, each asserting the exact variant. Name them `too_large_65537`, `too_deep_33`, `unsupported_dynamic_ref`, `unsupported_unevaluated_properties`, `id_rejected`, `anchor_rejected`, `unknown_keyword_rejected`, `enum_1001_rejected`, `enum_member_4097_bytes_rejected`, `bad_regex_lookahead_rejected` (`"(?=a)"`), `cycle_non_consuming_rejected` (`{"$defs":{"a":{"allOf":[{"$ref":"#/$defs/a"}]}}, …}` referenced from the root), `recursive_tree_accepted` (a node schema with `properties.children.items.$ref = "#"`), `root_requires_object`, `root_additional_properties_must_be_false`, `root_field_needs_description`, `root_allof_rejected`, `root_ref_resolved_then_checked` (the inline root `{"$ref":"/schemas/task.json"}` with C.1's `task.json` passes; with `description` removed from `title` it fails with `BadRoot` naming `bundle:/schemas/task.json`), `result_kind_exempt_from_root_rule` (`{"type":"array"}` compiles), `wake_entry_exempt_from_root_rule` (C.1's `task.update` schema compiles), and `root_type_after_ref` (gives `Some("object")` for C.1 `task.json` reached through a root `$ref`).
- [ ] **Step 2: Run** `cargo test -p bkbus-schema --test registration`. Expected: FAIL.
- [ ] **Step 3: Implement** `check.rs` (a walk with the keyword tables as `const` arrays) and `compile.rs`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** — `02: registration checks, cycle detection, topic-root rule`

### Task 3: Metered validator

**Files:**
- Create: `src/validate.rs`
- Test: `crates/bkbus-schema/tests/validate.rs`

**Interfaces:**
- Produces (from 00): `pub struct StepMeter { pub remaining: u64 }` with `StepMeter::new(steps: u64)`; `CompiledSchema::validate(&self, instance: &Value, meter: &mut StepMeter) -> Result<(), ValidationError>`; and `#[derive(thiserror::Error, Debug)] pub enum ValidationError { Invalid { instance_path: String, keyword: &'static str }, StepLimit, TooDeep }`. Callers map every variant to `invalid-payload`.

Step accounting: each application of one keyword to one instance location costs 1 step. Then: `enum`/`const` cost `max(1, ceil(bytes/64))` per member compared, with `bytes = serialized_len(member).max(serialized_len(instance))` (comparison is by value, so `1.0 == 1`); `uniqueItems` costs 1 step per pair compared; `pattern` and `patternProperties` cost `max(1, ceil(len_bytes/64))` per string scanned. When `remaining` would go below 0, return `StepLimit`. An instance deeper than 32 levels gives `TooDeep` before any keyword runs. `minLength`/`maxLength` count `chars()`. `multipleOf` uses `(x / m).fract() == 0.0` with an exact check for integers. Applicators are evaluated without short-circuiting `anyOf`/`oneOf` beyond what the result needs, and the steps charged are those actually evaluated.

- [ ] **Step 1: Write the failing tests:**
  - Keyword semantics, one test each for the keywords in the allowed set: for example `type_integer_accepts_1_0` (the profile makes `1.0` an integer), `required_missing`, `additional_properties_false`, `pattern_properties`, `prefix_items`, `contains_min_max`, `dependent_required`, `if_then_else`, `const_by_value`, and `format_is_annotation` (`{"format":"email"}` accepts `"x"`).
  - `length_counts_scalars`: `{"maxLength":4}` accepts `"😀😀😀😀"`.
  - `depth_32_ok_33_rejected`: an instance with 32 nested arrays passes against `{}`; 33 gives `TooDeep`.
  - `step_limit_exact`: against `{"items":{"type":"string"}}`, an array of 99 999 strings needs 1 (`items`) + 99 999 (`type`) = 100 000 steps and passes with `StepMeter::new(100_000)`. One more element gives `StepLimit`.
  - `enum_weighted`: `{"enum":[<a 640-byte string>]}` against a 640-byte string costs 1 (keyword) + 10 steps, so `meter.remaining` decreases by exactly 11.
  - `unique_items_metered`: 1 000 distinct integers with `uniqueItems` cost 1 + 499 500 pair steps, so the result is `StepLimit` under 100 000.
  - `pattern_weighted`: a 6 400-byte string against `{"pattern":"a"}` costs 1 + 100.
- [ ] **Step 2: Run** `cargo test -p bkbus-schema --test validate`. Expected: FAIL.
- [ ] **Step 3: Implement** `validate.rs` as a recursive evaluator over `Loc`s, with the meter passed down, regexes taken from `Inner`, and `$ref` followed through the map snapshot.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** — `02: metered validator`

### Task 4: Schema hashes and the frozen bundle fixture

**Files:**
- Create: `src/hash.rs`
- Create: `conformance/vectors/schema/bundle-uri/` containing `resources.json`, `expected.json`, `compute.py` and `README.md`
- Test: `crates/bkbus-schema/tests/hashes.rs`

**Interfaces:**
- Produces (from 00): `CompiledSchema::hash(&self) -> Hash` and `CompiledSchema::field_hashes(&self) -> BTreeMap<String, Hash>`.

Algorithm (`hash.rs`): for a start `Loc`, collect the set S = {start} ∪ {every `Loc` targeted by a `$ref` anywhere inside a subschema already in S}, transitively. Searching a subschema means walking its whole JSON value, nested subschemas included. Each element becomes `[key(loc), value_at(loc)]`. Sort the array by key in UTF-8 byte order, then compute `sha256(canonical(array))`. `hash()` starts at the resolved root (the root `$ref` is resolved first, §6.5). `field_hashes()` starts at `<resolved root>#/properties/<field>` for each field.

**Fixture** (`resources.json`): `{ "resources": { "<uri>": <schema>, … }, "cases": [ { "name", "root", "kind": "payload"|"result"|"wake", "expect": { "hash": "<hex>", "fields": { "<f>": "<hex>" } } } ] }`. The resources are:
- `bundle:/.manifest/topic/t/schema` = `{"$ref":"/schemas/task.json"}`;
- `bundle:/schemas/task.json` (a topic root with `$defs` and fields `id` → `{"$ref":"common/id.json"}`, `tags` → `{"type":"array","items":{"$ref":"#/$defs/tag"}}`, and `parent` → a recursive `{"$ref":"#/$defs/node"}`);
- `bundle:/schemas/common/id.json`;
- `bundle:/schemas/common/unused.json` (must not affect any hash);
- a key needing escaping: a field named `a/b`.

Only strings, integers, booleans and null appear, with ASCII keys, so `compute.py` can produce JCS with `json.dumps(x, sort_keys=True, separators=(",", ":"), ensure_ascii=False)`.

**How the expected hashes are frozen:** `compute.py` is an independent Python implementation of the key and sort rule above (its own pointer escaping, its own ref walk). It writes `expected.json`. The Rust test reads the same fixture and asserts equality with `expected.json`. Both must agree before the file is committed. After that it never changes without an amendment. The README states this, and the hash-order reading recorded under "Decisions".

- [ ] **Step 1: Write the fixture and `compute.py`.** Run `python3 -I conformance/vectors/schema/bundle-uri/compute.py`; it writes `expected.json`.
- [ ] **Step 2: Write the failing tests:**
  - `bundle_uri_fixture_matches_expected` checks every case's `hash` and `fields` against `expected.json`.
  - `unused_resource_does_not_change_hash`: editing `common/unused.json` leaves every hash the same.
  - `reordering_manifest_changes_nothing`: inserting the resources in a different order gives the same hashes.
  - `root_ref_hash_equals_target_hash`: the `.manifest/topic/t/schema` hash equals `task.json`'s whole-schema hash.
  - `recursion_terminates`: `parent` hashes in finite time and its set has each key once.
- [ ] **Step 3: Run** `cargo test -p bkbus-schema --test hashes`. Expected: FAIL.
- [ ] **Step 4: Implement** `hash.rs`.
- [ ] **Step 5: Run.** Expected: PASS. Rust and Python agree.
- [ ] **Step 6: Commit** — `02: schema hashes and frozen bundle: URI fixture`

### Task 5: View schemas, view hashes, export

**Files:**
- Create: `src/view.rs`
- Modify: `conformance/vectors/schema/bundle-uri/` (add `view-cases` to `resources.json` and `expected.json`)
- Test: `crates/bkbus-schema/tests/views.rs`

**Interfaces:**
- Produces (from 00): `CompiledSchema::view(&self, fields: &[String]) -> Result<CompiledSchema, SchemaError>` and `CompiledSchema::export(&self) -> (String, BTreeMap<String, Value>)`.

The view's value is `{"type":"object","properties":{f: <field subschema unchanged>…},"required":[sorted topic.required ∩ fields, omitted if empty],"additionalProperties":false}`. It is placed *virtually* at the resolved root's `Loc`. That means the view `CompiledSchema` validates with its own value, but every `$ref` inside a copied field resolves against the original root document. Its `hash()` uses the key `<root uri>#` for the view value, plus the normal keys of everything referenced. A field naming a field absent from the root's `properties` gives `UnknownField`. A view whose transitive references include the root `Loc` itself gives `ViewRefsRoot`. `export()` returns `(key of the resolved root, every reachable resource whole and unexpanded)`.

- [ ] **Step 1: Write the failing tests:**
  - `view_required_is_sorted_intersection`: topic `required` `["taskId","title","createdAt"]` with fields `["title","taskId","notes"]` gives `required` `["taskId","title"]`. With fields `["notes"]`, `required` is absent.
  - `view_ref_resolves_against_original`: the `tags` field uses `"#/$defs/tag"`, and validation through the view accepts `["x"]` and rejects `[1]`.
  - `projected_payload_validates_against_view`: for each C.1 `task.json` valid payload in the fixtures, the projection to `summary` validates against the view.
  - `bundled_ref_view_hash_changes` (the §6.4 conformance case): a view of `["id"]`, where `id` → `{"$ref":"common/id.json"}`. Changing `common/id.json` (`maxLength` 64 → 65) changes the view hash. Changing the unrelated field `tags` doesn't. Both resulting hashes are frozen in `expected.json` through `compute.py` as `view-cases`.
  - `view_refs_root_rejected`: a view including `parent` gives `ViewRefsRoot`.
  - `export_lists_reachable_resources`: `export()` of the `.manifest/topic/t/schema` root returns `root == "bundle:/schemas/task.json#"` and exactly the keys `bundle:/schemas/task.json` and `bundle:/schemas/common/id.json`.
- [ ] **Step 2: Run** `cargo test -p bkbus-schema --test views`. Expected: FAIL.
- [ ] **Step 3: Implement** `view.rs`, and extend `compute.py` with view hashing (same rule; the view value is built in Python).
- [ ] **Step 4: Run** `cargo test -p bkbus-schema`. Expected: PASS.
- [ ] **Step 5: Commit** — `02: view schemas and view hashes; export`

---

## Section acceptance

```bash
cargo test -p bkbus-schema
python3 -I conformance/vectors/schema/bundle-uri/compute.py --check   # exit 0: recomputation matches expected.json
cargo clippy --workspace -- -D warnings && cargo xtask vectors
```

## Sol review

As in section 01, with the brief: "Review $ART/diff implementing docs/plans/m1-core-slice/02-schema.md against docs/spec.md §6.4, §6.5 and Appendix E. Look for: subset keywords that are mis-implemented or accepted though unsupported; cycle detection gaps; step accounting that lets work escape the meter; places where hashes would differ between implementations (key format, pointer escaping, which references count as transitive, view base URI); and the three decisions listed in the section (WakeEntry root rule, unknown keywords, hash array order). Report numbered findings with severity, file:line, problem, fix." Record the dispositions in `reviews/02-sol.md`.

## Handoff

- Section 03 builds a `ResourceMap` from the manifest's inline schemas (URIs as in §6.4) and every `.json` bundle file, then calls `compile` with `Payload` for topic schemas, `Result` for collect results and `WakeEntry` for entry schemas.
- Section 07 validates payloads with `StepMeter::new(100_000)` per instance, and charges `100_000 - meter.remaining` to the caller's validation budget later (the budget itself is a later plan).
- Open spec gaps (tracked in `spec-gaps.md`; their amendment is written at the start of this section): the hash array order reading, unknown keywords, the view-hash key and the root-reference edge, and the WakeEntry root rule.
