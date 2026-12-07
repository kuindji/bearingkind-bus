# 02. Schemas

**Goal:** amendment 0004 settles how schemas are checked, hashed and viewed, and is accepted before any hash is frozen. Then `bkbus-schema` holds the restricted JSON Schema 2020-12 subset of §6.4: it builds the `bundle:` resource map, runs the registration checks, validates instances with metering (§11.5 step 9), computes the §6.5 whole-schema and per-field hashes, and derives view schemas with their own hash identity. A frozen conformance fixture pins the hashes for every implementation.

**Crate:** `crates/bkbus-schema` (depends on `bkbus-json`, `regex`, `thiserror`). No big-integer or URI crate.

**Spec:** §6.4 (all of it), §6.5 "Schema hashes" and the view-hash exception for `schemaVersions`, §8.3 (strategy compatibility needs `root_type`), §11.5 step 9 and the JSON profile of Appendix B (the split between decoding and validation), Appendix C.1 (fixture schemas), Appendix E (`{ root, resources }` export). Amendments: `docs/amendments/README.md` for the format.

**Prerequisites:** section 01 is done. Note the base commit with `git rev-parse HEAD`.

## Global constraints (verbatim values)

- `$ref` resolves only within the manifest and its bundle; remote references are rejected at registration.
- A reference cycle that does not consume input is rejected. "Consumes" means passing through `properties`, `additionalProperties`, `patternProperties`, `items`, `prefixItems`, `contains` or `propertyNames`; `then`/`else` are edges only beside an `if`; the check covers every schema position of a checked resource (decision 12).
- `pattern`/`patternProperties` use RE2 syntax, and expressions that can't be compiled are rejected.
- Not supported (rejected at registration): `$dynamicRef`, `$dynamicAnchor`, `unevaluatedProperties`, `unevaluatedItems`, `$id`, `$anchor`. Amendment 0004 adds `$vocabulary` and `contentSchema`.
- `format` is an annotation only.
- Schemas: at most 64 KiB serialized and 32 levels of nesting. `enum`: at most 1 000 members, and each member or `const` value at most 4 KiB serialized.
- Validation: instances nested deeper than 32 levels are rejected; at most 100 000 evaluation steps.
- Step weights (exact formulas in §6.4 as amended, decision 10): `enum` `max(1, ⌈max(m,i)/64⌉)` per element, all elements, and `const` that once; `uniqueItems: true` `n(n−1)/2`; `pattern` `max(1, ⌈s/64⌉)`; `patternProperties` that per (pattern, name) pair, matching or not.
- Topic root (payload schemas): `type: object` with fields in `properties`. Every top-level field's subschema has a `description`. The root allows only `type, properties, required, additionalProperties, $defs, $schema, title, description`, and `additionalProperties` MUST be `false`. A root that is only a `$ref` is resolved first.
- Resource URIs: `bundle:/<path>`. Inline schemas are `bundle:/.manifest/topic/<local name>/schema`, `…/result` and `bundle:/.manifest/wake/<entry name>/schema`. Hash keys are `<uri>#<RFC 6901 pointer in URI-fragment form>`; the root key is `<uri>#`.
- JSON-profile failures (Appendix B) are intrinsic: `bkbus-json` rejects them at decoding, before §11.5 step 0. Schema failures are §11.5 step 9. The validator never re-judges the profile.

## Amendment 0004: the decisions it records

Task 0 writes these as `docs/amendments/0004-schema-hashing-and-keywords.md` and edits §6.4 and §6.5 to match. Sol reviews them before Task 2 starts. If the review changes a decision, update this section and the tests below in the same commit as the amendment.

1. **Hash array order (root first).** The §6.5 array starts with the pair of the hashed subschema itself. The pairs of every schema it transitively references follow, sorted by key in UTF-8 byte order. Each key appears once; a subschema that references itself (directly or through others) appears only in first place. *Why:* "the subschema itself followed by every schema it transitively references" reads this way. With the whole array sorted, the array would not say which pair is the subject, so two mutually recursive definitions (`a` references `b`, `b` references `a`) would hash equal although they validate different instances.
2. **What counts as a reference.** Only a `$ref` member of an object in a **schema position** (list below) is a reference. Values of `enum`, `const`, `default`, `examples` and the other annotations are data: an object member named `$ref` inside them is not a reference, and neither is a property *named* `$ref` under `properties`. The transitive closure for a hash walks only schema positions. Data is still part of the schema object that holds it, so changing a literal `{"$ref": "x"}` inside `enum` changes that schema's hash; it just adds no reference.
3. **Key encoding.** A key is the resource URI, `#`, and the pointer. Pointer tokens are escaped (`~` → `~0`, `/` → `~1`); then, in the path of the resource URI and in the fragment, every UTF-8 byte that is not an RFC 3986 unreserved character, a sub-delim, `:`, `@` or `/` is percent-encoded with uppercase hex digits, and nothing else is encoded. `$ref` values must be RFC 3986 URI references (non-ASCII and other disallowed characters percent-encoded); a fragment is empty or an RFC 6901 pointer. A reference is resolved, percent-decoded and re-encoded this way, so equal targets have equal keys.
4. **Keywords.** The allowed keywords are exactly:
   - core: `$schema` (only at a resource root, value exactly `"https://json-schema.org/draft/2020-12/schema"`), `$ref`, `$defs`, `$comment`;
   - applicators: `allOf`, `anyOf`, `oneOf`, `not`, `if`, `then`, `else`, `dependentSchemas`, `prefixItems`, `items`, `contains`, `properties`, `patternProperties`, `additionalProperties`, `propertyNames`;
   - validation: `type`, `enum`, `const`, `multipleOf`, `maximum`, `exclusiveMaximum`, `minimum`, `exclusiveMinimum`, `maxLength`, `minLength`, `pattern`, `maxItems`, `minItems`, `uniqueItems`, `maxContains`, `minContains`, `maxProperties`, `minProperties`, `required`, `dependentRequired`;
   - annotations: `title`, `description`, `default`, `examples`, `deprecated`, `readOnly`, `writeOnly`, `format`, `contentEncoding`, `contentMediaType`.

   Unsupported, rejected: `$id`, `$anchor`, `$dynamicRef`, `$dynamicAnchor`, `$vocabulary`, `unevaluatedProperties`, `unevaluatedItems`, `contentSchema` (a schema-valued annotation the bus never evaluates). Any other keyword is rejected as unknown, including draft-07 names such as `definitions` and `dependencies`. Each keyword's value must have the shape the 2020-12 meta-schema requires (table in Task 2); a schema is an object or a boolean. A `$ref` must land on a schema: a resource root or a subschema in a schema position. A pointer into `enum`, into a `properties` map itself or into any non-schema value is rejected. Every resource that holds the root or that a reference lands in is checked as a whole.
5. **`multipleOf` is exact on decimals.** `x` is a multiple of `m` when `x / m` is an integer, computed exactly on the shortest decimal representations of the two binary64 values (the RFC 8785 number form). `0.3` is a multiple of `0.1`; `0.30000000000000004` is not.
6. **View-schema identity.** The derived view schema of §6.4 is hashed under the key `view:` followed by the resolved root's key, for example `view:bundle:/schemas/task.json#` or `view:bundle:/schemas/defs.json#/$defs/task`. This key never equals a `bundle:` key. References inside the copied fields resolve against the original resources with the resolved root's URI as base: `#` names the original **document** root, a reference to the resolved root names the original topic subschema, and neither ever names the view; the schema reached is included under its own key (Sol 0004 #1). So a field that recurses through the root (`"parent": {"$ref": "#"}`) is allowed in a view. A view restricted to a subscription's effective field set uses the same key.
7. **Wake-entry schemas are exempt from the topic-root rule**, like result schemas. Appendix C.1's `task.update` schema has no field `description`s, so the payload rule would reject the spec's own fixture. All other §6.4 rules (keywords, references, sizes) apply.
8. **Root aliases, every kind (Sol 0004 #2; round 2 #1, #6).** Before hashing, a root that is exactly `{"$ref": …}` (one member) is resolved, repeatedly, for `Payload`, `Result` and `WakeEntry` alike. A root with any other member is hashed as written. Validation and metering start at the same resolved root, so an alias costs no step. Moving a schema to another location changes its key and so its hash.
9. **Lookup (Sol 0004 #3; round 2 #4).** A reference has no authority (`RemoteRef`) and no query (`BadUri`). Resolution is strict RFC 3986 §5.2 on the encoded forms (`bundle:x.json` is `BadUri`), with the base path encoded by the key encoding, then one percent-decoding as UTF-8. `%2F` in the path, and a `.` or `..` segment in the decoded path, give `BadUri`. A file named `a%20b.json` is referenced as `a%2520b.json`.
10. **Order-free step cost (Sol 0004 #4; round 3 #1, #2).** The cost is that of the applications §6.4 lists, each made even where the result is already known: every branch of `allOf`/`anyOf`/`oneOf`; `not`; `if` whenever present, and `then`/`else` as `if` selects; `dependentSchemas` per present member; `$ref`; `properties` per named present member; `patternProperties` per matching (pattern, name); `additionalProperties` per member no sibling `properties` names and no sibling pattern matches (by name, never by child results); `propertyNames` per name; `prefixItems` per item at its index; `items` per item past the sibling `prefixItems` length; `contains` per item. Each application of a schema object costs one step per keyword, except `$defs`, `$schema`, `$comment` and the annotations (free); a boolean schema is free. A keyword on an instance type it does not apply to costs its one step only. Weighted extras (round 2 #2, the spec's formulas): `enum` `max(1, ⌈max(m,i)/64⌉)` for every element and `const` that once, `m` and `i` the JCS byte lengths of member and instance; `uniqueItems: true` on an array `n(n−1)/2` (`false` adds nothing); `pattern` on a string `max(1, ⌈s/64⌉)`, `s` its UTF-8 length; `patternProperties` on an object that per (pattern, member name) pair, matching or not. The validator may stop as soon as the instance is invalid or the cost passes the limit. **Amended by 0007** (Sol 02 #1 and measurements): `uniqueItems` adds `⌈b/64⌉` for the array's serialized length; `minLength`/`maxLength` cost like `pattern`; on an object every name read costs `max(1, ⌈s/64⌉)` (`required` and `dependentRequired` names, `properties` and `dependentSchemas` member names present or not, `additionalProperties` and `propertyNames` instance member names); `allOf`/`anyOf`/`oneOf` add one per branch. Constant subschemas (booleans, objects of free keywords only) are judged without walking instance members, and instance paths are built only for a failure. **0007 round 3** (Sol 02 round 2 #1, #5): `prefixItems` adds one per entry applied, `min(p, n)`; `pattern` and each `patternProperties` pair multiply their byte charge by `max(1, ⌈w/64⌉)` for pattern weight `w`; `uniqueItems` work must be linear in `b`. The validator runs on a compiled program (nodes and regexes by ID, `src/program.rs`), renders only the reported failure, and evaluates discarded children quietly (round 2 #2, #4).
11. **RE2 semantics, an RE2 subset (Sol 0004 #5; round 2 #3).** `\d`, `\s` (`[\t\n\f\r ]`), `\w` and `\b` are ASCII classes, case-folded under `(?i)` as RE2 does (`(?i)\w` matches U+212A). `BadRegex`: anything RE2 rejects; the RE2 syntax v1 leaves out (`\C`, octal escapes, `\p{…}`/`\P{…}` other than general categories and `Any`, and in a bracket class an unescaped `[` that does not open a POSIX class, or unescaped `&&`, `--`, `~~`); and group names not starting with an ASCII letter or `_`, nested counted repetitions whose product of largest bounds exceeds 1 000, as RE2 rejects them (round 3 #3); and syntax only other engines accept (the Rust boundaries `\<`, `\>`, `\b{…}`, `\u`/`\U` escapes, flags other than `i`, `m`, `s`, `U`, repetition counts above 1 000). Round 4 #1: also `\Q…\E`, an unescaped `{` that does not begin `{n}`, `{n,}` or `{n,m}` without leading zeros, and stacked repetitions (`a**`, `a{2}{3}`). Round 4 #2, **pattern weight**: at most 1 000 per pattern and 10 000 for all patterns of one `compile` (every checked resource); a literal, `.` or assertion weighs 1, a class 1 per listed item and 64 per `\p`/`\P` item, a lone `\p…` 64; sums for concatenation, alternation and groups; `*`, `+`, `?` count once; a counted repetition multiplies by its largest bound. **Amended by 0007** (Sol 02 #6–#8): `{0,}` weighs its operand once; groups nest at most 100 deep; a repetition after a flag directive repeats the operand before it and is rejected when that operand is already repeated. **0007 round 3** (round 2 #6–#8): a group weighs 1 plus its contents; `(?)`, `\<`, `\>` (as literals) and repeated assertions (`\b{2}`) are accepted, as in RE2; `\p{…}`, case folding and capture names follow Unicode 16.0.0 (`conformance/vectors/schema/regex/`). The weight is computed by the pre-scan's own tokenizer, not from the Rust AST, so `{01}` is never read as a repetition.
12. **Cycles (Sol 0004 #6; round 2 #5).** `propertyNames` consumes input. `then` and `else` are cycle edges only where their schema object has an `if`. Both stay schema positions for the structural checks and the hash walk. The check covers every schema position of every checked resource, reachable by evaluation or not.

## Review focus

1. **Root-first order is what the fixture pins.** The `tags` field of the fixture's `t` topic (subject key `…#/properties/tags` sorts after its referenced `…#/$defs/tag`) and the `pa`/`pb` pair (equal under a fully sorted array) must hash as decision 1 says. Tests: `order_reading_is_pinned` (unit test in `src/hash.rs`), `mutual_recursion_hashes_differ`.
2. **References only in schema positions.** A `$ref` inside `enum`, `examples` or `default` data, or a property named `$ref`, is never followed and never checked as a reference; it is hashed only as data of the schema that holds it. Tests: `ref_inside_enum_is_data`, `property_named_ref`, `unused_resource_does_not_change_hash`, `ref_data_literal_changes_hash`.
3. **View identity.** A view whose resolved root is a non-root pointer, with a field referencing the document root `#`, gets two distinct keys (`view:…` and `bundle:…#`). A recursive field through the root is accepted. Tests: `view_key_distinct_from_resource_root`, `view_with_recursive_field`.
4. **Relative `$ref` from a copied view field** resolves against the original root document, not the view. Test: `view_ref_resolves_against_original`.
5. **Cycles:** a cycle through `allOf`/`$ref` only is rejected; a recursive tree (`properties` → `$ref` → root) is accepted. Tests: `cycle_non_consuming_rejected`, `recursive_tree_accepted`.
6. **`multipleOf`** with decimal operands, and the `uniqueItems` and `pattern` step weights; a cost that does not depend on branch order; ASCII regex classes. Tests: `multiple_of_decimal`, `unique_items_metered`, `pattern_weighted`, `any_of_cost_is_order_free`, `pattern_classes_ascii`.
7. **Decoding versus step 9:** `ValidationError` has no profile variant. An instance 33 levels deep parses and then fails validation with `TooDeep`. Test: `depth_33_is_step_9`.

---

### Task 0: Amendment 0004 (gate for every hash vector)

**Files:**
- Create: `docs/amendments/0004-schema-hashing-and-keywords.md`
- Modify: `docs/spec.md` (§6.4 bullets on `$ref`, unsupported keywords and "Resource URIs"; §6.4 "View schema"; §6.5 "Schema hashes"; the status line's applied list gains 0004 and keeps every entry already there: `Applied: 0001–0003, 0005, 0006.` becomes `Applied: 0001–0006.`)

- [ ] **Step 1: Write the amendment** in the README format: **Finding** (the plan review of M1 section 02, Sol round 1 #19: the §6.5 sentence has two readings, unknown keywords are unspecified, the old view key `<root uri>#` could put two different schemas under one key and excluded valid recursion, `task.update` fails the topic-root rule, `multipleOf` on binary64 is inexact); **Change** (the seven decisions above, as spec text, with the section of each edit); **Why** (the reasons given above, and the rejected alternatives: fully sorted order; ignoring unknown keywords; keying the view at `<root uri>#`; rejecting views that reference the root; float quotient for `multipleOf`); **Review** (left as "pending Sol" until Step 3).
- [ ] **Step 2: Edit `docs/spec.md`** with the same text. Keep each edit to the sentences the decision touches. In the status line, add 0004 to the applied list without dropping 0005 or 0006, so it reads `Applied: 0001–0006.`
- [ ] **Step 3: Sol review of the amendment.** It takes a while; run it in the background.

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-0004.XXXXXX")
git diff -- docs/spec.md docs/amendments > "$ART/diff"; cat docs/amendments/0004-schema-hashing-and-keywords.md >> "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review amendment 0004 (docs/amendments/0004-schema-hashing-and-keywords.md) and its spec edits in $ART/diff
against docs/spec.md §6.4, §6.5, §10.1 and Appendix C.1, and the plan section docs/plans/m1-core-slice/02-schema.md.
Work read-only. Check that each rule gives one answer on every implementation: hash array order, which \$ref values
are references, key and percent-encoding, the keyword list and value shapes, legal reference targets, multipleOf,
the view key and reference resolution inside views, and the wake-entry exemption. Look for schemas two careful
implementations would hash or validate differently, and for valid 2020-12 schemas the rules reject without need.
Report numbered findings with severity, the spec text, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

- [ ] **Step 4: Verify each finding.** Fix the amendment, the spec text and this section's decisions and tests together. Record dispositions in `docs/plans/m1-core-slice/reviews/02-amendment-0004-sol.md`. If a finding is high, run Step 3 once more on the revised text. Then set the amendment's review line to `- **Review:** Sol (gpt-6.2-sol), <date>: accepted.` followed by a one-sentence summary (the gates below grep for this form).
- [ ] **Step 5: Commit:** `02: amendment 0004 (schema hashing, keywords, view identity, wake-entry root)`.

**Gate.** Task 1 may proceed while Step 3 runs. Task 2 starts only after Step 5. **No file under `conformance/vectors/schema/` is written before Step 5**: Task 2 Step 0 and Task 4 Step 0 check that the amendment is accepted before they write any. Task 2 writes the fixture inputs; Task 4 adds the frozen hashes.

### Task 1: ResourceMap, URI resolution, pointers, keys

**Files:**
- Create: `crates/bkbus-schema/Cargo.toml`, `src/lib.rs` (declares only `mod resource; mod uri; mod error;` now; later tasks declare their modules in the commit that adds the file), `src/error.rs`, `src/resource.rs`, `src/uri.rs`
- Test: `crates/bkbus-schema/tests/resource.rs`

**Interfaces:**
- Produces (from 00): `ResourceMap::new()`, `ResourceMap::insert(&mut self, uri: &str, schema: Value) -> Result<(), SchemaError>`. `uri` is `bundle:/` followed by the **raw** bundle path or `.manifest/` name, not percent-encoded (03 forms it from the file path). The map stores raw paths.
- Private, used throughout: `struct Loc { path: String /* raw, decoded */, pointer: Vec<String> /* decoded tokens */ }`; `fn resolve_ref(base: &Loc, reference: &str) -> Result<Loc, SchemaError>` (RFC 3986 §5.2 on the encoded forms, then percent-decoding of path and fragment, then RFC 6901 parsing); `fn ResourceMap::get(&self, loc: &Loc) -> Option<&Value>`; `fn key(loc: &Loc) -> String` with the encoding of decision 3.
- `#[derive(thiserror::Error, Debug)] pub enum SchemaError`: `BadUri(String)`, `RemoteRef(String)`, `UnresolvedRef { reference: String, path: String /* raw, decoded bundle path of the missing resource, as insert takes it after "bundle:/" */ }`, `BadRefTarget { reference: String, at: String }`, `Unsupported { keyword: String, at: String }`, `UnknownKeyword { keyword: String, at: String }`, `BadKeywordShape { keyword: String, at: String, expected: &'static str }`, `TooLarge(String)`, `TooDeep(String)`, `EnumTooLarge(String)`, `BadRegex { at: String, err: String }`, `RefCycle(String)`, `BadRoot { uri: String, reason: String }`, `UnknownField(String)`. Each `at` is a key. `UnresolvedRef.path` lets 03 tell a missing file from a bundle `.json` file it kept out of the map because it does not parse. `BadRefTarget` is new relative to 00's list; 00's `ViewRefsRoot` is removed (decision 6 makes such views valid).

- [ ] **Step 1: Write the failing tests:**
  - `relative_and_absolute_refs`: from base `bundle:/schemas/task.json`, `"common.json#/$defs/id"` gives path `schemas/common.json` with tokens `["$defs","id"]`; `"/schemas/x.json"` gives `schemas/x.json`; `"#/a~1b"` gives the token `a/b`; `"../top.json"` gives `top.json`; `"#/a%20b"` gives the token `a b`.
  - `remote_ref_rejected`: `"https://example.com/s.json"`, `"bundle://host/x"`, `"urn:x"` and `"other:/x"` all give `RemoteRef`.
  - `bad_reference_syntax`: `"#/a b"` (raw space) and `"#/é"` (raw non-ASCII) give `BadUri`; `"#foo"` (plain-name fragment) gives `BadRefTarget`.
  - `key_format`: `"bundle:/s.json#"` for a resource root; `"bundle:/s.json#/properties/a~1b"`; tokens `a b`, `50%`, `é` and `$ref` give `a%20b`, `50%25`, `%C3%A9` and `$ref`; a path `schemas/a b é.json` gives `bundle:/schemas/a%20b%20%C3%A9.json#`.
  - `encoded_and_decoded_refs_meet`: after `insert("bundle:/schemas/a b.json", …)`, the reference `"a%20b.json"` from `bundle:/schemas/x.json` finds it. `"#/~1"` and `"#/%7E1"` both give the token `/` (percent-decoding comes before pointer unescaping, RFC 6901 §6), and both give the key `…#/~1`.
  - `insert_rejects_non_bundle_uri`: `insert("file:/x", …)` gives `BadUri`; `insert("bundle://h/x", …)` gives `BadUri`.
  - `lookup_rules` (decision 9): `"x.json?rev=1"`, `"dir%2Fx.json"`, `"a/%2E%2E/x.json"` and `"1:x.json"` (RFC 3986 `path-noscheme`, round 3 #5) give `BadUri`, while `"./1:x.json"` and `"1%3Ax.json"` find `schemas/1:x.json`; a file inserted as `bundle:/schemas/a%20b.json` (a literal `%`) has the key `bundle:/schemas/a%2520b.json#` and is found by `"a%2520b.json"`, not by `"a%20b.json"`.
- [ ] **Step 2: Run** `cargo test -p bkbus-schema --test resource`. Expected: compile failure.
- [ ] **Step 3: Implement** RFC 3986 §5.2 resolution restricted to the `bundle:` scheme with an empty authority and absolute paths (remove dot segments), URI-reference syntax checking, percent-decoding, RFC 6901 parsing and lookup, and `key`.
- [ ] **Step 4: Run** the test. Expected: PASS.
- [ ] **Step 5: Commit:** `02: resource map, bundle: URI resolution, pointers, canonical keys`

### Task 2: Fixture inputs, registration checks and `compile`

Starts after Task 0 Step 5.

**Files:**
- Create: `src/keywords.rs` (the keyword table: name, class, shape, schema-position kind), `src/check.rs`, `src/compile.rs`
- Create: `conformance/vectors/schema/bundle-uri/resources.json` (inputs only, no hashes) and `conformance/vectors/schema/c1/` (`task.json`, `task.update.json`, `payloads.json`, `README.md`)
- Test: `crates/bkbus-schema/tests/common/mod.rs` (fixture readers), `crates/bkbus-schema/tests/registration.rs`

**Fixture inputs** (Step 1, before any test that reads them; nothing here holds a hash):
- `bundle-uri/resources.json`: `{ "version": 1, "resources": { "<uri>": <schema>, … }, "cases": [ { "name", "root", "kind": "payload"|"result"|"wake" } ], "viewCases": [] }`. Task 4 adds `expected.json` beside it; Task 5 fills `viewCases`. Resources (URIs written raw, as `insert` takes them):
  - `bundle:/.manifest/topic/t/schema` = `{"$ref":"/schemas/task.json"}`.
  - `bundle:/schemas/task.json`: a topic root with `required` `["id","title"]`, `$defs` `tag` (`{"type":"string","maxLength":32}`) and `node` (`{"type":"object","properties":{"children":{"type":"array","items":{"$ref":"#/$defs/node"}}}}`), and fields, each with a `description`: `id` → `{"$ref":"common/id.json"}`; `title` → `{"type":"string","examples":[{"$ref":"common/unused.json"}]}`; `tags` → `{"type":"array","items":{"$ref":"#/$defs/tag"}}`; `parent` → `{"$ref":"#"}`; `tree` → `{"$ref":"#/$defs/node"}`; `kind` → `{"enum":[{"$ref":"common/unused.json"},"plain"]}`.
  - `bundle:/schemas/common/id.json` = `{"type":"string","maxLength":64}`; `bundle:/schemas/common/unused.json` = `{"type":"string"}` (referenced only from data, so it must not affect any hash).
  - `bundle:/schemas/pair.json` = `{"$defs":{"a":{…},"b":{…}}}`: `a` is a topic root whose fields are `b` → `{"$ref":"#/$defs/b"}` and `doc` → `{"$ref":"#"}`; `b` is a topic root whose field `a` → `{"$ref":"#/$defs/a"}`.
  - `bundle:/.manifest/topic/pa/schema` = `{"$ref":"/schemas/pair.json#/$defs/a"}` and `…/topic/pb/schema` = `{"$ref":"/schemas/pair.json#/$defs/b"}` (roots that resolve to non-root pointers).
  - `bundle:/.manifest/topic/odd/schema`: an inline topic root with string fields named `a/b`, `a b`, `50%`, `é` and `$ref`, and a field `ext` → `{"$ref":"/schemas/a%20b%20%C3%A9.json"}`; `bundle:/schemas/a b é.json` = `{"type":"string"}`.
  - `bundle:/.manifest/topic/c/result` = `{"type":"array","items":{"$ref":"/schemas/common/id.json"}}`.
  - `bundle:/.manifest/wake/task.update/schema` = C.1's `task.update` schema verbatim (the same value as `c1/task.update.json`).
  - `bundle:/.manifest/wake/w/schema` = `{"$ref":"/schemas/common/id.json"}` (a wake root alias, decision 8).

  Cases: `t`, `pa`, `pb`, `odd` (payload), `c` (result), `task.update`, `w` (wake). Values are only strings, integers, booleans, null, arrays and objects, with BMP characters and no control characters (Task 4's `compute.py` relies on this).
- `c1/task.json`: C.1's `schemas/task.json` verbatim (the `// schemas/task.json` comment line dropped). 03's C.1 participant fixture holds a byte-identical copy, and a 03 test asserts it.
- `c1/task.update.json`: the `schema` value of C.1's `task.update` wake entry, verbatim.
- `c1/payloads.json`: `{ "version": 1, "summaryFields": ["taskId","title","attributes","revision"], "cases": [ { "name", "payload", "summary" } ] }`. Two `task.created` payloads valid against `task.json`: `with-notes` (all six fields, `attributes` `["agent"]`) and `minimal` (the five required fields, `attributes` `[]`). Each `summary` is its payload restricted to `summaryFields` (C.1's `summary` view).
- `c1/README.md`: where each file comes from (Appendix C.1), that 03's copy of `task.json` must stay byte-identical, and that the files change only with C.1.
- `tests/common/mod.rs`: `fn vector(rel: &str) -> Value` (reads `env!("CARGO_MANIFEST_DIR")/../../conformance/vectors/schema/<rel>` with `bkbus_json::parse_bytes`) and `fn bundle_uri_map(replace: &BTreeMap<String, Value>) -> ResourceMap` (every resource of `resources.json`, with the given replacements), under `#![allow(dead_code)]` since not every test file uses both. Every integration test in this crate that needs a fixture schema reads it through these; none copies one inline.

**Interfaces:**
- Produces (from 00): `pub enum RootKind { Payload, Result, WakeEntry }`, `compile(map: &ResourceMap, root_uri: &str, kind: RootKind) -> Result<CompiledSchema, SchemaError>`, `CompiledSchema::{field_names, required, root_type}`.
- `CompiledSchema` holds an `Arc<Inner>`: the checked resources (only those reached, each whole), the resolved root `Loc`, the set of schema-position keys per resource, compiled regexes keyed by `key(loc)`, and an optional view value (Task 5).

**Schema positions** (one table in `keywords.rs`, used by the checker, the validator and the hasher): the value of `items`, `contains`, `additionalProperties`, `propertyNames`, `not`, `if`, `then`, `else`; each element of `allOf`, `anyOf`, `oneOf`, `prefixItems`; each member value of `$defs`, `properties`, `patternProperties`, `dependentSchemas`; and each resource root.

**Value shapes** (2020-12 meta-schema): schema (object or boolean) for the single-schema applicators; non-empty array of schemas for `allOf`, `anyOf`, `oneOf`, `prefixItems`; object of schemas for `$defs`, `properties`, `patternProperties`, `dependentSchemas`; string for `$ref`, `$comment`, `title`, `description`, `format`, `contentEncoding`, `contentMediaType`, `pattern`; `type` is one of `null boolean object array number string integer` or a non-empty array of distinct ones; array for `enum` and `examples`; any value for `const` and `default`; number for `maximum`, `exclusiveMaximum`, `minimum`, `exclusiveMinimum`; number > 0 for `multipleOf`; non-negative integer (`1.0` counts, Appendix B) for `maxLength`, `minLength`, `maxItems`, `minItems`, `maxContains`, `minContains`, `maxProperties`, `minProperties`; boolean for `uniqueItems`, `deprecated`, `readOnly`, `writeOnly`; array of distinct strings for `required`; object of arrays of distinct strings for `dependentRequired`.

Checks, all before anything is compiled. The work list starts with the root's resource; a resource is added when a reference lands in it, and each resource is checked whole, once:
1. Serialized size (`bkbus_json::serialized_len`, the JCS UTF-8 length, round 3 #4) at most 65 536 bytes and depth at most 32 (`TooLarge`/`TooDeep`). The resource root is a schema (`BadRefTarget` otherwise when reached by a reference, `BadRoot` when it is the compile root).
2. Walk the resource's schema positions only. In each, every keyword is in the table: unsupported → `Unsupported`, absent → `UnknownKeyword`, `$schema` other than at the resource root or with another value → `Unsupported`. Every value has its shape (`BadKeywordShape`).
3. Every `$ref` in a schema position: URI-reference syntax (`BadUri`), `bundle:` only (`RemoteRef`), the resource exists (`UnresolvedRef`), and after that resource passes 1–2, the pointer names one of its schema positions (`BadRefTarget`).
4. `enum`: at most 1 000 members, each at most 4 096 bytes serialized; `const` at most 4 096 bytes (`EnumTooLarge`). Sizes are `serialized_len`.
5. `pattern` and every `patternProperties` key go through `src/re2.rs` (as built; the plan first named a `regex-syntax` AST whitelist): one recursive-descent parser for the RE2 subset (decision 11) checks the syntax, computes the weight and RE2's nested-repetition product (a bound of 0 counts as 1), and writes an equivalent pattern for Rust: `\d`, `\s`, `\w` and their negations become ASCII bracket classes (inside and outside bracket classes, under the current flags, so `(?i)` folds them as RE2 does); `\b`/`\B` become `(?-u:\b)`/`(?-u:\B)`; `\p{^X}` becomes `\P{X}`; `\p{Cs}`/`\P{Cs}` (no `Cs` in Rust; nothing in UTF-8 is a surrogate) become an empty or full class; every literal is escaped where Rust gives it meaning. Rust's parser therefore never reads syntax the subset forbids. Anything outside the subset is `BadRegex`. The translation compiles with `regex::RegexBuilder` (`size_limit(16 << 20)`, `dfa_size_limit(2 << 20)`, Unicode on). A class's weight is its UTF-8 sequence count over 16 (0007, Sol 02 round 4 #1), computed from its code point set; under `(?i)` the set is folded through the fold domain (characters with a folding partner) and written out under `(?-i:…)`, so Rust never folds a wide range itself. Measured: the worst allowed patterns (16 scattered 4-byte characters `{1000}`, `\p{L}{19}`, `.{1000}`) need at most 2 MiB, so a backend refusal is a bug, not a registration rule.
6. **Cycles:** a directed graph whose nodes are schema-position keys. Edges: `$ref`, plus the non-consuming applicators `allOf`, `anyOf`, `oneOf`, `not`, `if`, `dependentSchemas`, and `then` and `else` where the same object has `if` (decision 12). Edges through `properties`, `additionalProperties`, `patternProperties`, `items`, `prefixItems`, `contains` and `propertyNames` are omitted, and `$defs` containment is never an edge (round 4 #3; the spec states this list). Any cycle containing a `$ref` edge gives `RefCycle`.
7. **Root rule** (`Payload` only): resolve the root while it is exactly `{"$ref": …}` (cycle detection from step 6). Then `type == "object"`, only the allowed root keywords, `additionalProperties == false`, `properties` present, and every property value an object with a string `description`. The root-level combinators and object-count keywords of §6.4 are rejected (`BadRoot`, naming the resolved key). `Result` and `WakeEntry` skip this step (decision 7).

- [ ] **Step 0: Gate.** `grep -q '^- \*\*Review:\*\* Sol (gpt-6.2-sol), .*: accepted' docs/amendments/0004-schema-hashing-and-keywords.md && grep -Eq 'Applied: 0001–00(0[4-9]|[1-9][0-9])' docs/spec.md`. The second check passes only when the applied list is one range from 0001 through 0004 or later (`0001–0006` after Task 0, `0001–0007` after the review fixes, `0001–0008` once 03 adds its amendment). If either fails, stop: Task 0 is not done.
- [ ] **Step 1: Write the fixture inputs** and `tests/common/mod.rs`. Run `cargo xtask vectors`. Expected: exit 0 (every new file is profile-valid).
- [ ] **Step 2: Write the failing tests**, one per check, each asserting the exact variant: `fixture_inputs_consistent` (the `task.update` resource of `resources.json` equals `c1/task.update.json`; each `payloads.json` `summary` equals its payload restricted to `summaryFields`), `too_large_65537`, `too_deep_33`, `unsupported_dynamic_ref`, `unsupported_unevaluated_properties`, `unsupported_content_schema`, `id_rejected`, `anchor_rejected`, `vocabulary_rejected`, `unknown_keyword_rejected` (`{"definitions":{}}` → `UnknownKeyword`), `schema_keyword_rules` (`$schema` at a resource root with the 2020-12 URI passes; nested, or with the draft-07 URI, gives `Unsupported`), one `shape_<keyword>` test per row of the shape table (for example `shape_type_unknown_name`, `shape_required_duplicates`, `shape_multiple_of_zero`, `shape_min_length_negative`, `shape_all_of_empty`, `shape_items_number`), `min_length_1_0_is_integer` (`{"minLength":1.0}` passes), `boolean_schemas_accepted` (`{"items":false,"properties":{"a":true}}`), `unresolved_ref_names_raw_path` (`{"$ref":"/schemas/a%20b.json"}` with no such resource gives `UnresolvedRef` with `path == "schemas/a b.json"`), `ref_target_must_be_schema` (`"#/properties"`, `"#/enum/0"` and a reference to a bundle file whose content is `[1]` give `BadRefTarget`; `"#/$defs/a/properties/b"` passes), `ref_inside_enum_is_data` (`{"enum":[{"$ref":"https://x/y"}]}` and `{"examples":[{"$ref":"missing.json"}],"default":{"$ref":"#/nope"}}` compile), `property_named_ref` (`{"properties":{"$ref":{"type":"string"}}}` compiles and has no reference), `referenced_resource_checked_whole` (an unused `$defs` member with an unknown keyword in a referenced file gives `UnknownKeyword` at that key), `enum_1001_rejected`, `enum_member_4097_bytes_rejected`, `sizes_are_jcs_bytes` (a `const` of 700 `é` parsed from text that spells them `\\u00e9` is 1 402 bytes and registers; 2 049 `é` in a `const` is 4 100 bytes and gives `EnumTooLarge`), `bad_regex_lookahead_rejected` (`"(?=a)"`), `regex_subset_enforced` (`"[a-z&&[^x]]"`, `"[a&&b]"`, `"[a[bc]]"`, `"\\C"`, `"\\123"`, `"\\p{Greek}"`, `"\\p{Alphabetic}"`, `"\\u00e9"`, `"\\<a"`, `"(?x)a"`, `"a{1001}"`, `"(?:a{10}){101}"`, `"(?<1>a)"`, `"^a{01}$"`, `"a{,3}"`, `"^\\Q.\\E$"`, `"a**"`, `"a{2}{3}"`, `"\\p{L}{16}"` (weight 1 024), `"(?:\\p{L}|[a-z]){15}"` (weight 975) eleven times in one schema (11 × 975 = 10 725 > 10 000; the schema gives `BadRegex` at the pattern that crosses; ten times, 9 750, compiles) give `BadRegex`; `"[a\\&\\&b]"`, `"[[:alpha:]]"`, `"\\p{Lu}"`, `"\\pN"`, `"\\p{Any}"`, `"a{1000}"`, `"(?:a{10}){100}"`, `"(?<a1>a)"`, `"^a\\{01\\}$"`, `"(?i)\\p{L}{15}"` (weight 960), `"a*?"` compile; the weight-960 pattern compiles with the backend's `size_limit`, so the backend never decides), `cycle_non_consuming_rejected` (`{"$defs":{"a":{"allOf":[{"$ref":"#/$defs/a"}]}}, …}` referenced from the root), `recursive_tree_accepted` (`properties.children.items.$ref = "#"`), `property_names_recursion_accepted` (`{"propertyNames":{"$ref":"#"}}`), `then_without_if_accepted` (`{"then":{"$ref":"#"}}`), `if_then_cycle_rejected` (`{"if":true,"then":{"$ref":"#"}}` gives `RefCycle`), `inactive_self_loop_rejected` (`{"then":{"$ref":"#/then"}}` gives `RefCycle`: the check covers every position), `defs_containment_not_an_edge` (`{"properties":{"child":{"$ref":"#/$defs/node"}},"$defs":{"node":{"$ref":"#"}}}` compiles), `mutual_consuming_recursion_accepted` (`bundle_uri_map`'s `pair.json`), `root_requires_object`, `root_additional_properties_must_be_false`, `root_field_needs_description`, `root_allof_rejected`, `root_ref_resolved_then_checked` (the inline root `{"$ref":"/schemas/task.json"}` with `c1/task.json` at `bundle:/schemas/task.json` passes; with `description` removed from `title` it fails with `BadRoot` naming `bundle:/schemas/task.json#`), `root_ref_to_non_root_pointer` (the `pa` case of `bundle_uri_map`, `{"$ref":"/schemas/pair.json#/$defs/a"}`, passes as `Payload`), `result_kind_exempt_from_root_rule` (`{"type":"array"}` compiles), `wake_entry_exempt_from_root_rule` (`c1/task.update.json` compiles as `WakeEntry` and fails as `Payload`), `root_type_after_ref` (`Some("object")` for `c1/task.json` reached through a root `$ref`), `bundle_uri_cases_compile` (every case of `resources.json` compiles with its `kind`).
- [ ] **Step 3: Run** `cargo test -p bkbus-schema --test registration`. Expected: FAIL.
- [ ] **Step 4: Implement** `keywords.rs` (the tables as `const` arrays), `check.rs` and `compile.rs`.
- [ ] **Step 5: Run.** Expected: PASS.
- [ ] **Step 6: Commit:** `02: fixture inputs (bundle: resources, C.1 schemas and payloads); keyword table, shape and reference-target checks, cycles, topic-root rule`

### Task 3: Metered validator (§11.5 step 9)

**Files:**
- Create: `src/validate.rs`, `src/decimal.rs`
- Test: `crates/bkbus-schema/tests/validate.rs`

**Interfaces:**
- Produces (from 00): `pub struct StepMeter { pub remaining: u64 }` with `StepMeter::new(steps: u64)`; `CompiledSchema::validate(&self, instance: &Value, meter: &mut StepMeter) -> Result<(), ValidationError>`.
- `#[derive(thiserror::Error, Debug)] pub enum ValidationError { Invalid { instance_path: String, keyword: &'static str }, StepLimit, TooDeep }`. Every variant is a §11.5 step 9 failure; callers map each to `invalid-payload` at step 9. **Precondition** (doc comment): the instance came from `bkbus_json::parse`/`parse_bytes` or passed `bkbus_json::check_value`. The validator does not check the JSON profile and has no variant for it; profile failures are `JsonError`, rejected at decoding (08's frame decoder, 07b's host-call decoder) before step 0.

Step accounting (decision 10): each application of a schema object to one instance location costs 1 step per keyword it holds (including `$ref`, `then` and `else`), except `$defs`, `$schema`, `$comment` and the annotations; a boolean schema costs nothing; a keyword on a type it does not apply to costs only that step. Then: `enum` costs `max(1, ceil(bytes/64))` for **every** element, with `bytes = serialized_len(element).max(serialized_len(instance))` (comparison is by value, so `1.0 == 1`), and `const` that **once**; `uniqueItems: true` on an array costs 1 step per pair, all `n(n-1)/2` (`uniqueItems: false` adds nothing); `pattern` costs `max(1, ceil(len_bytes/64))` per string instance, and `patternProperties` that much per (pattern, member name), matching or not. The charge is that of the full evaluation, with the applications of decision 10 (`additionalProperties` chosen by name and pattern matches, never by child results; `items` past `prefixItems`; `if` always). The evaluator may return early only with an error: `Invalid` once the result is known false (any order of keywords), or `StepLimit` once `remaining` would go below 0. An accepted instance has always been charged in full. An instance deeper than 32 levels gives `TooDeep` before any keyword runs. `minLength`/`maxLength` count `chars()`. The validator follows `$ref` only from schema positions (the Task 2 table).

`multipleOf` (`decimal.rs`, decision 5): if `x == 0`, it is a multiple. Otherwise take each number's RFC 8785 form from `bkbus_json::canonical` (no second formatter) and parse it into a coefficient `c` (at most 17 significant digits, `u64`) and a power of ten `e`. With `x = cx·10^ex` and `m = cm·10^em`: if `ex >= em`, `x` is a multiple when `(cx mod cm) · (10^(ex−em) mod cm) mod cm == 0` (modular exponentiation in `u128`); if `ex < em`, it is a multiple only when `em − ex <= 17` and `cx` is divisible by `cm · 10^(em−ex)` (fits in `u128`). The sign of `x` is ignored; `m > 0` is guaranteed by Task 2.

- [ ] **Step 1: Write the failing tests:**
  - Keyword semantics, one test per keyword in the allowed set: for example `type_integer_accepts_1_0`, `required_missing`, `additional_properties_false`, `pattern_properties`, `prefix_items`, `contains_min_max`, `dependent_required`, `if_then_else`, `const_by_value`, `boolean_schema_false_rejects`, and `format_is_annotation` (`{"format":"email"}` accepts `"x"`).
  - `multiple_of_decimal`: with `multipleOf: 0.1`, `0.3`, `0.7`, `1`, `-0.3` and `0` pass, `0.35` and `0.30000000000000004` fail; `4.5`/`1.5` passes; `7.5`/`2` fails; `10`/`3` fails; `9007199254740990`/`3` passes; `0.1`/`1e-308` passes (both profile-valid; `1e308` is an out-of-range integer under Appendix B, Sol 0004 #9); `1e-7`/`1e-8` passes; `1`/`1e-30` passes; `1e-30`/`1` fails.
  - `length_counts_scalars`: `{"maxLength":4}` accepts `"😀😀😀😀"`.
  - `depth_32_ok_33_rejected`: an instance with 32 nested arrays passes against `{}`; 33 gives `TooDeep`.
  - `depth_33_is_step_9`: the 33-level text parses with `bkbus_json::parse` (its limit is 128), and `validate` then gives `ValidationError::TooDeep`: the same input is a decoding success and a step-9 failure.
  - `profile_not_rechecked`: `json!(9007199254740993_i64)` built in memory passes `{"type":"integer"}`, and `bkbus_json::check_value` on it fails. The test's comment states the precondition: callers run the profile check, the validator does not.
  - `step_limit_exact`: against `{"items":{"type":"string"}}`, an array of 99 999 strings needs 1 (`items`) + 99 999 (`type`) = 100 000 steps and passes with `StepMeter::new(100_000)`. One more element gives `StepLimit`.
  - `ref_costs_a_step`: `{"$ref":"#/$defs/s","$defs":{"s":{"type":"string"}}}` against `"x"` lowers `remaining` by exactly 2.
  - `enum_weighted`: `{"enum":[<a 638-character ASCII string>]}` against that string (640 JCS bytes with its quotes) costs 1 (keyword) + 10 steps, so `meter.remaining` decreases by exactly 11; with 639 characters (641 bytes) it costs 1 + 11.
  - `applications_fixed` (round 3 #1): `{"not":{"properties":{"x":false},"additionalProperties":{"uniqueItems":true}}}` against `{"x":[448 distinct integers]}` costs 1 + 2 + 0 = 3 steps (`not`; `properties`, `additionalProperties`; `x` is named, so `additionalProperties` never sees it; `false` is free) and is accepted; `{"if":{"uniqueItems":true}}` against 448 distinct integers costs 1 + 1 + 100 128 → `StepLimit`; `{"prefixItems":[true],"items":{"type":"string"}}` against `[1,"a","b"]` costs 2 + 2.
  - `const_charged_once` (round 3 #2): `{"items":{"const":0,"minimum":0,"maximum":0}}` against 24 999 zeroes costs 1 + 24 999 × (3 + 1) = 99 997 → pass; 25 000 zeroes cost 100 001 → `StepLimit`.
  - `extras_by_formula` (round 2 #2): 400 member names, none matching, against `patternProperties` with 250 patterns cost 1 + 100 000 → `StepLimit`, and with 249 patterns 1 + 99 600 → pass; `uniqueItems: false` on 448 items costs 1; `{"maxLength":1,"pattern":"a","uniqueItems":true}` against `5` costs 3; `{"type":"string"}` reached through a two-hop root alias costs 1, the same as validating the target directly (decision 8).
  - `unique_items_metered`: 1 000 distinct integers with `uniqueItems` cost 1 + 499 500 pair steps, so the result is `StepLimit` under 100 000.
  - `pattern_weighted`: a 6 400-byte string against `{"pattern":"a"}` costs 1 + 100.
  - `any_of_cost_is_order_free` (decision 10): 448 distinct integers against `{"anyOf":[{"uniqueItems":true},{"maxItems":500}]}` and against the branches swapped both give `StepLimit` (1 + 1 + 100 128 + 1 steps); with 447 integers (99 681 pairs) both pass and charge the same total.
  - `pattern_classes_ascii` (decision 11): `{"pattern":"(?i)^\\w$"}` accepts `"\u212a"` (KELVIN SIGN, RE2's case folding of `k`); `{"pattern":"^\\d$"}` rejects `"١"` and accepts `"1"`; `{"pattern":"^\\w+$"}` rejects `"é"`; `{"pattern":"^\\s$"}` rejects `"\u000b"`; `{"pattern":"^[\\d]$"}` rejects `"١"`; `{"patternProperties":{"^\\d$":false}}` accepts `{"١":1}` and rejects `{"1":1}`.
- [ ] **Step 2: Run** `cargo test -p bkbus-schema --test validate`. Expected: FAIL.
- [ ] **Step 3: Implement** `validate.rs` as a recursive evaluator over `Loc`s, with the meter passed down, regexes from `Inner`, and `$ref` followed through the checked resources; and `decimal.rs`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit:** `02: metered validator, exact decimal multipleOf`

### Task 4: Schema hashes and the frozen bundle fixture

**Files:**
- Create: `src/hash.rs` (with a `#[cfg(test)] mod tests`)
- Create: `conformance/vectors/schema/bundle-uri/expected.json`, `compute.py` and `README.md` (beside Task 2's `resources.json`, which this task does not change)
- Test: `crates/bkbus-schema/tests/hashes.rs`

**Interfaces:**
- Produces (from 00): `CompiledSchema::hash(&self) -> Hash` and `CompiledSchema::field_hashes(&self) -> BTreeMap<String, Hash>`.
- Private: `fn hash_input(&self, subject: &Loc) -> Vec<(String, Value)>` (the ordered pairs). Tests that inspect arrays are unit tests in `src/hash.rs` and `src/view.rs`, since integration tests can't reach it.

Algorithm (`hash.rs`, decisions 1–3): for a subject `Loc`, collect S = {subject} ∪ {every `Loc` targeted by a `$ref` in a schema position of a subschema already in S}, transitively. Searching a subschema walks its schema positions, nested ones included, and nothing else. Each element becomes `[key(loc), value_at(loc)]`. The array is the subject's pair, then the others sorted by key in UTF-8 byte order; `hash = sha256(canonical(array))`. `hash()` uses the resolved root as subject (a root `$ref` is resolved first, §6.5). `field_hashes()` uses `<resolved root>/properties/<field>` for each field.

**Fixture:** the resources and cases are Task 2's `resources.json`. `expected.json`: `{ "version": 1, "cases": { "<name>": { "hash": "<hex>", "fields": { "<f>": "<hex>" } } }, "viewCases": {} }`, every hash 64 lowercase hex characters (`hexdigest()`, the form of `bkbus_json::Hash` and of 03's hash amendment). `compute.py` produces JCS with `json.dumps(x, sort_keys=True, separators=(",", ":"), ensure_ascii=False)`, which is exact only for the value restrictions Task 2 states; it asserts those restrictions on its input.

**How the expected hashes are frozen:** `compute.py` is an independent Python implementation (stdlib only, run with `python3 -I`): its own reference resolver (no `urllib`), pointer escaping and key encoding, schema-position walk, closure and order. It also computes the fully sorted reading and **asserts** that it differs from root-first for `t`'s field `tags` and that it gives `pa` and `pb` equal whole hashes, while root-first gives them different ones. It asserts that every array's keys are unique. It writes `expected.json`; `--check` recomputes and compares. The Rust test reads the same files. Both must agree before commit; after that the files change only with an amendment. The README states this and cites amendment 0004.

- [ ] **Step 0: Gate.** `grep -q '^- \*\*Review:\*\* Sol (gpt-6.2-sol), .*: accepted' docs/amendments/0004-schema-hashing-and-keywords.md && grep -Eq 'Applied: 0001–00(0[4-9]|[1-9][0-9])' docs/spec.md`. The second check passes only when the applied list is one range from 0001 through 0004 or later (`0001–0006` after Task 0, `0001–0007` after the review fixes, `0001–0008` once 03 adds its amendment). If either fails, stop: Task 0 is not done.
- [ ] **Step 1: Write `compute.py` and `README.md`.** Run `python3 -I conformance/vectors/schema/bundle-uri/compute.py`; it writes `expected.json`.
- [ ] **Step 2: Write the failing tests:**
  - `bundle_uri_fixture_matches_expected` checks every case's `hash` and `fields` against `expected.json` (the map from `common::bundle_uri_map`).
  - `order_reading_is_pinned` (unit test in `hash.rs`): for `t`'s `tags`, the array's first key is the subject's, a sorted copy puts `…#/$defs/tag` first, and the sorted copy hashes differently.
  - `mutual_recursion_hashes_differ`: `pa` and `pb` whole hashes differ.
  - `unused_resource_does_not_change_hash`: editing `common/unused.json` leaves every hash the same, although `enum` and `examples` data name it.
  - `reordering_manifest_changes_nothing`: inserting the resources in a different order gives the same hashes.
  - `root_ref_hash_equals_target_hash`: the `.manifest/topic/t/schema` hash equals `task.json`'s whole-schema hash, and the wake case `w` hashes equal to `common/id.json` compiled as `WakeEntry` (decision 8). A root `{"$ref":"/schemas/common/id.json","description":"x"}` is not an alias: its hash differs. An inline copy of `common/id.json`'s value at `bundle:/.manifest/wake/w/schema` hashes differently from the alias, because the key differs (round 2 #6).
  - `ref_data_literal_changes_hash`: changing the `$ref` string inside `kind`'s `enum` changes `t`'s whole hash and `kind`'s field hash, and no resource is added to either array.
  - `recursion_terminates`: `parent` and `tree` hash in finite time and each array has each key once.
  - `escaped_field_keys` (unit test in `hash.rs`): the field subjects of `odd` have the keys `bundle:/.manifest/topic/odd/schema#/properties/a~1b`, `…/a%20b`, `…/50%25`, `…/%C3%A9` and `…/$ref`, and the array of `ext` contains `bundle:/schemas/a%20b%20%C3%A9.json#`.
- [ ] **Step 3: Run** `cargo test -p bkbus-schema --test hashes`. Expected: FAIL.
- [ ] **Step 4: Implement** `hash.rs`.
- [ ] **Step 5: Run.** Expected: PASS. Rust and Python agree.
- [ ] **Step 6: Commit:** `02: schema hashes and frozen bundle: URI fixture`

### Task 5: View schemas, view hashes, export

**Files:**
- Create: `src/view.rs`
- Modify: `conformance/vectors/schema/bundle-uri/` (`viewCases` in `resources.json` and `expected.json`, `compute.py`)
- Test: `crates/bkbus-schema/tests/views.rs`

**Interfaces:**
- Produces (from 00): `CompiledSchema::view(&self, fields: &[String]) -> Result<CompiledSchema, SchemaError>` and `CompiledSchema::export(&self) -> (String, BTreeMap<String, Value>)`.

The view's value is `{"type":"object","properties":{f: <field subschema unchanged>…},"required":[sorted topic.required ∩ fields, omitted if empty],"additionalProperties":false}`. Its key is `view:` + the resolved root's key (decision 6). The view `CompiledSchema` validates with its own value, and every `$ref` inside a copied field resolves against the original resources with the resolved root's URI as base; `#` and the resolved root's key name the original schema. Its `hash()` puts the view pair first, then the referenced pairs sorted, as in Task 4. A field absent from the root's `properties` gives `UnknownField`. `view()` on a view uses the original root's fields (a restricted view has the same key). `export()` of a schema returns `(key of the resolved root, every resource the checked set reached through references from the root, whole and unexpanded)`; `export()` of a view returns `(the view key, { the view key: view value } plus every original resource its references reach)`. The catalogue (10a) exports only topic, result and wake schemas, never views.

`viewCases`: `[ { "name", "case": "<case name>", "fields": [...], "replace"?: { "<uri>": <schema> } } ]` with expected `{ "<name>": { "key": "view:…", "hash": "<hex>" } }`:
- `t-id` (`["id"]`) and `t-id-65` (the same with `common/id.json` `maxLength` 65): the §6.4 conformance case.
- `t-id-tags` (`["id","tags"]`) and `t-id-tags-changed` (`tags` → `items.maxLength` changed in `$defs/tag` only).
- `t-parent` (`["parent"]`): recursion through the original root.
- `pa-doc-b` (`["doc","b"]`): resolved root at a non-root pointer, with a field referencing the document root.

- [ ] **Step 1: Write the failing tests:**
  - `view_required_is_sorted_intersection`: topic `required` `["taskId","title","createdAt"]` with fields `["title","taskId","notes"]` gives `required` `["taskId","title"]`. With fields `["notes"]`, `required` is absent.
  - `view_ref_resolves_against_original`: the `tags` field uses `"#/$defs/tag"`, and validation through the view accepts `["x"]` and rejects `[1]`.
  - `projected_payload_validates_against_view`: with `c1/task.json` at `bundle:/schemas/task.json` and the C.1 root `{"$ref":"/schemas/task.json"}` at `bundle:/.manifest/topic/task.created/schema` compiled `Payload`, for each case of `c1/payloads.json`: the payload validates against the topic schema; its `summary` validates against `view(summaryFields)`; and the unprojected payload fails against the view with `Invalid` (`createdAt` is not a view field, and the view has `additionalProperties: false`).
  - `bundled_ref_view_hash_changes`: `t-id` and `t-id-65` differ; `t-id-tags` and `t-id-tags-changed` differ; and `t-id` computed with the `t-id-tags-changed` replacement equals `t-id` (a definition the view doesn't reach leaves its hash alone). All frozen hashes match `expected.json`.
  - `view_with_recursive_field` (array checks as a unit test in `view.rs`): `t-parent` compiles; its array contains `view:bundle:/schemas/task.json#` first and `bundle:/schemas/task.json#` once; validating `{"parent":{"id":"x","title":"y"}}` through the view applies the **full** topic schema to `parent` (so `{"parent":{"id":"x"}}` fails on the missing `title`).
  - `view_key_distinct_from_resource_root` (unit test in `view.rs`): `pa-doc-b` has the key `view:bundle:/schemas/pair.json#/$defs/a`, and its array holds both that key and `bundle:/schemas/pair.json#`, with different values. Validation (decision 6, `#` is the document root): `{"doc":5}` is accepted by the `pa` topic schema and by the view, because `pair.json`'s document root accepts any value; a view that took `#` for the topic subschema would reject it.
  - `view_unknown_field`: `["nope"]` gives `UnknownField`.
  - `export_lists_reachable_resources`: `export()` of the `.manifest/topic/t/schema` root returns `root == "bundle:/schemas/task.json#"` and exactly the keys `bundle:/schemas/task.json` and `bundle:/schemas/common/id.json` (not `unused.json`).
  - `export_view`: `export()` of `t-id` returns root `view:bundle:/schemas/task.json#`, the view value under that key, and `bundle:/schemas/common/id.json`.
- [ ] **Step 2: Run** `cargo test -p bkbus-schema --test views`. Expected: FAIL.
- [ ] **Step 3: Implement** `view.rs`, and extend `compute.py` with view hashing (same rule; the view value is built in Python).
- [ ] **Step 4: Run** `cargo test -p bkbus-schema` and `python3 -I conformance/vectors/schema/bundle-uri/compute.py --check`. Expected: PASS.
- [ ] **Step 5: Update `handoff.md`** (02 done, commit range, the notes under "Handoff" below that are not already in this plan) and commit: `02: view schemas, view identity and hashes; export`

---

## Section acceptance

```bash
grep -q '^- \*\*Review:\*\* Sol (gpt-6.2-sol), .*: accepted' docs/amendments/0004-schema-hashing-and-keywords.md
grep -Eq 'Applied: 0001–00(0[4-9]|[1-9][0-9])' docs/spec.md   # 0004 applied, 0005 and 0006 kept
cargo test -p bkbus-schema
python3 -I conformance/vectors/schema/bundle-uri/compute.py --check   # exit 0: recomputation matches expected.json
cargo clippy --workspace -- -D warnings && cargo xtask vectors
```

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-02.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/02-schema.md (read it) against docs/spec.md
§6.4, §6.5, §11.5 step 9 and Appendix E, as amended by docs/amendments/0004-schema-hashing-and-keywords.md.
Work read-only. Look for: keywords accepted though unsupported or unknown, value shapes not checked, references
followed outside schema positions or landing on non-schemas; cycle detection gaps; step accounting that lets work
escape the meter; multipleOf answers that differ from exact decimal arithmetic; any place where hashes would differ
between implementations (key and percent-encoding, which references count, array order, view key and view
reference resolution); and whether compute.py is truly independent of the Rust code. Report numbered findings with
severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/02-sol.md`, then commit the fixes. A fix that would change a frozen hash needs a further amendment.

## Handoff

- Section 03 builds a `ResourceMap` from the manifest's inline schemas (URIs as in §6.4) and every bundle file that parses under the JSON profile, whatever its name (`insert("bundle:/" + raw path, …)`, not percent-encoded; Sol 0004 #7: §6.4 identifies a resource by path, not by suffix), then calls `compile` with `Payload` for topic schemas, `Result` for collect results and `WakeEntry` for entry schemas. A file that no schema references is never checked as a schema; one that does not parse stays out of the map, and a reference to it surfaces as `UnresolvedRef` with its `path`.
- 07b validates payloads at §11.5 step 9 with `StepMeter::new(100_000)` per instance and maps every `ValidationError` to `invalid-payload`. JSON-profile failures never reach the validator: they are `JsonError`s at decoding. A later plan debits the caller's own §13.7 step budget (per publisher, `trigger` holder or waker, gap #14) with the steps spent, `100_000 - meter.remaining` after `validate` returns. That is the meter's debit: on a failed charge the meter drops to 0, so a `StepLimit` debits everything that was left (§6.4 and 0007 allow this; `{"uniqueItems":true}` on 448 zeroes debits 100 000 before any key is built).
- `conformance/vectors/schema/c1/task.json` is C.1's `schemas/task.json`. 03's C.1 participant fixture holds a byte-identical copy and asserts it in a test; neither changes without the other.
- 07a and 10a compare view hashes for the `schemaVersions` exception with `topic.schema.view(effective_fields)?.hash()`.
- 10a's catalogue uses `export()` on topic, result and wake schemas; `root` is the resolved root's key.
- There is no `ViewRefsRoot`: views may reference the root.
