# Amendment 0004: Sol review

Sol (gpt-6.2-sol) reviewed the amendment and its spec edits through `codex exec`, read-only, on 2026-12-07.

## Round 1: dispositions

Claude checked each finding against the spec and the plan. All nine are accepted.

| # | Sev | Decision | Where |
|---|---|---|---|
| 1 | High | `#` inside a view names the original **document** root, as in the original resource. A reference to the resolved root names the topic subschema. Neither ever names the view. `pa-doc-b` now also asserts validation: `{"doc":5}` is accepted by the view, because `pair.json`'s document root accepts anything. | spec §6.4 "View schema"; amendment; plan decision 6, Task 5 |
| 2 | High | A root that is exactly `{"$ref": …}` is resolved, repeatedly, before hashing, for payload, result and wake-entry schemas alike. A root with any sibling member is hashed as written. New fixture case `w`, a wake alias, hashes equal to its target. | spec §6.5; amendment; plan decision 8, fixture, Task 4 |
| 3 | Medium | The lookup rules are stated. A reference has no authority and no query. It is resolved on the encoded form, then decoded once as UTF-8. `%2F` and decoded dot segments are rejected. A literal-`%` file name is pinned (`a%2520b.json`). The Task 1 resolver is updated, with the `lookup_rules` test. | spec §6.4 "Resource URIs"; amendment; plan decision 9, Task 1; `src/uri.rs` |
| 4 | Medium | The step cost is that of full evaluation, independent of order and short-circuiting. The spec says which keywords cost a step. A validator may stop early only to reject. Test: `any_of_cost_is_order_free`. | spec §6.4 validation bullet; amendment; plan decision 10, Task 3 |
| 5 | Medium | RE2 matching semantics, not only RE2 syntax: `\d`, `\s`, `\w` and `\b` are ASCII-only, and Rust-only syntax is rejected. The plan translates patterns from the `regex-syntax` AST. Tests: `pattern_classes_ascii`, `rust_only_regex_syntax_rejected`. | spec §6.4 regex bullet; amendment; plan decision 11, Task 2 check 5 |
| 6 | Medium | `propertyNames` consumes input. `then` and `else` are cycle edges only next to an `if`. Tests: `property_names_recursion_accepted`, `then_without_if_accepted`, `if_then_cycle_rejected`. | spec §6.4 cycle sentence; amendment; plan decision 12, Task 2 check 6 |
| 7 | Medium | Bundle files of any suffix are parsed and inserted, not only `.json` files. | plan 02 handoff, 03 Decisions and Task 10, spec-gaps #10 |
| 8 | Low | The plan wording is corrected: `$ref` data is not followed, but it is hashed as data of the schema that holds it. Test: `ref_data_literal_changes_hash`. | plan decision 2, review focus 2, Task 4 |
| 9 | Low | The `1e308 / 1e-308` vector is replaced by `0.1 / 1e-308`, because `1e308` is an out-of-range integer under Appendix B. | plan Task 3 |

Sol's report follows.

## Clarifications made while implementing (Task 2)

These two make the regex bullet match RE2 exactly. Neither reopens a decision.

- **A bound of 0 counts as 1** in the nested-repetition product, as in RE2, which skips zero bounds. Without this, `(?:(?:a{100}){0}){11}` would pass the product check, but RE2 rejects it.
- **A `\x{…}` escape naming a surrogate** is left out of the dialect. RE2 accepts it, and in UTF-8 text it can never match. Rust's `regex` rejects it, so the subset lists it, like the other syntax the two engines treat differently.

`\p{Cs}` stays allowed, because it is a general category. Rust's `regex` has no `Cs`, so the translation writes it as an empty class, and `\P{Cs}` as the full range. A unit test compiles every allowed category in Rust.

## Round 1: Sol's report

**Changes required.** The diff matches the proposed spec edits and amendment. The root-first hash order, the `view:` key within each hash array, and the wake-entry exemption are clear. Appendix C.1’s `task.update` schema fits the exemption. The findings below affect which schemas register, what they accept, or which hash they produce. The review was read-only.

1. **High — `#` has two meanings inside a view.** §6.4 says copied references use the original resource as their base, then says `#` names the original topic schema. Suppose `/schemas/defs.json` has `type: "string"` at its document root and an object topic at `#/$defs/task`, with a described `parent` field whose `$ref` is `"#"`. The full topic accepts `{"parent":"x"}`. A view that interprets `#` as the topic pointer rejects it and hashes a different reference closure. Specify that `#` always names the original **document** root. A reference to `#/$defs/task` names the original topic subschema. Update the plan’s `pa-doc-b` case to assert validation as well as key identity. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:276) · [Plan Task 5](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:234)

2. **High — Wake and result hashes lack an explicit rule for root aliases.** §6.5 says a *topic* root `$ref` is resolved before hashing. §10.1 uses the hash for wake compatibility, and the plan’s shared `hash()` uses the resolved root. For `agent.run`, changing `/schemas/agent.run.json` to `bundle:/schemas/agent.run.json` changes a hash that includes the inline wrapper and leaves a target-only hash unchanged. I computed both inputs and confirmed the difference. The choice determines whether an earlier wake version stays compatible. Specify across payload, result, and wake schemas whether to follow chains of exact `{"$ref": ...}` wrappers before hashing. Preserve any schema object with sibling keywords, which can add assertions under 2020-12. Add a bundled wake vector. [Spec §6.5](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:292) · [Spec §10.1](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:695) · [Plan Task 4](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:202) · [JSON Schema Core §8.2.3.1](https://json-schema.org/draft/2020-12/json-schema-core#section-8.2.3.1)

3. **Medium — The canonical key format is precise, but the `bundle:` lookup rules are incomplete.** §6.4 invokes RFC 3986 and §6.5 says to resolve, decode, and re-encode. A path-only resolver can bind `task.json?rev=1` to `task.json` by discarding the query, while the current Rust resolver rejects it. The current resolver also treats `dir%2Ftask.json` as `dir/task.json`, an equivalence RFC 3986 does not supply for reserved `/`. Specify the scheme rules in §6.4. Require the authority and query to be absent, resolve encoded components using RFC 3986 §5.2, decode once as UTF-8, state whether encoded slashes alias separators, and parse the decoded fragment as RFC 6901. Pin a literal-percent filename such as `a%20b.json`, whose canonical URI ends in `a%2520b.json`. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:270) · [Spec §6.5](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:292) · [Rust resolver](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/uri.rs:210) · [RFC 3986 §2.2](https://www.rfc-editor.org/rfc/rfc3986.html#section-2.2)

4. **Medium — The work limit can change whether the same payload validates.** §6.4 caps validation at 100,000 steps. The plan charges work actually performed and leaves `anyOf` branch order open. For `{"anyOf":[{"uniqueItems":true},{"maxItems":500}]}` and 448 distinct integers, checking the first branch takes 100,128 pair comparisons and hits the cap. Checking `maxItems` first succeeds immediately. Specify a reference evaluation order, short-circuit points, and charges that optimizations must preserve. Add a vector that distinguishes the two outcomes. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:272) · [Plan Task 3](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:170)

5. **Medium — The planned regex engine disagrees with the specified dialect.** §6.4 calls for RE2 syntax. The plan calls Rust `regex::RegexBuilder` with Unicode enabled. For `{"pattern":"^\\d$"}`, RE2 rejects the Arabic-Indic digit `"١"` and the planned engine accepts it. Require RE2-equivalent syntax and matching semantics, and pin the example for both `pattern` and `patternProperties`. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:260) · [Plan Task 2](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:148) · [RE2 syntax](https://github.com/google/re2/wiki/Syntax#perl-character-classes-all-ascii-only) · [Rust regex Unicode behavior](https://docs.rs/regex/latest/regex/#unicode)

6. **Medium — The cycle rule rejects schemas that cannot recurse indefinitely.** §6.4’s consuming-edge list omits `propertyNames`, and the plan adds unconditional edges for `then` and `else`. `{"propertyNames":{"$ref":"#"}}` terminates because the recursive call sees a string. `{"then":{"$ref":"#"}}` terminates because 2020-12 ignores `then` when `if` is absent. Treat `propertyNames` as consuming for cycle detection and omit inactive conditional edges. Keep both positions in the structural checks and hash walk. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:259) · [Plan Task 2](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:149) · [JSON Schema Core §§10.2.2 and 10.3.2.4](https://json-schema.org/draft/2020-12/json-schema-core#section-10.2.2)

7. **Medium — The plan adds a `.json` restriction to legal bundle targets.** §6.4 identifies a resource by bundle path. The plan only loads files ending in `.json`. A valid schema in `schemas/task.schema` therefore resolves under the spec and fails under the plan. Load referenced bundle files as profile-valid JSON regardless of suffix, and test a file whose name does not end in `.json`. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:270) · [Plan handoff](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:291)

8. **Low — The plan misstates what happens to literal `$ref` data.** It says a `$ref` “whose value is in a schema position” is followed and that `$ref` data is “never hashed.” §6.4 and §6.5 give the intended result. A `$ref` member of a schema object adds a reference edge. A literal `{"$ref":"x"}` inside `enum` adds no edge, but changing `"x"` to `"y"` changes the serialized schema and its hash. Correct the plan wording and test both outcomes. [Plan decisions and review focus](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:30) · [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:259) · [Spec §6.5](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:292)

9. **Low — One `multipleOf` vector cannot reach schema validation.** The exact arithmetic rule is determinate on RFC 8785 number forms. The plan’s `1e308 / 1e-308` passing case conflicts with Appendix B, because binary64 `1e308` is integral and exceeds the safe-integer limit. Use `0.1 / 1e-308`, which exercises the large exponent gap with two profile-valid operands. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:268) · [Appendix B](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:1471) · [Plan test vector](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:176)
## Round 2: dispositions

Sol re-reviewed the revised text. Of round 1's findings, #1, #2 and #9 are resolved. #3–#8 are partly resolved, and their remainders are covered below. #6 is the plan's global-constraints line, now corrected. #7 is 03 Task 10's suffix wording and the missing non-`.json` test, now fixed. #8 is decision 2's wording, now "a `$ref` member of an object in a schema position". Claude checked each new finding. Five are accepted, and one is accepted in part.

| # | Sev | Decision | Where |
|---|---|---|---|
| 1 | High | Validation and its cost start at the resolved root that hashing uses, for all three kinds, so a root alias costs no step. A `$ref` anywhere else costs its step. Test: a two-hop alias costs the same as its target (`extras_by_formula`). | spec §6.4 validation bullet; amendment; plan decision 8, Task 3 |
| 2 | Medium | The step formulas are now normative in the spec. Rounding is up, `enum` and `const` use JCS byte lengths, and regex input uses UTF-8 lengths. Every `patternProperties` pair costs, whether it matches or not. `uniqueItems: false` adds nothing. A keyword on a type it does not apply to costs only its one step. `enum_weighted` is corrected to a 638-character string (640 JCS bytes). New test: `extras_by_formula`. | spec §6.4; amendment; plan decision 10, Task 3 |
| 3 | Medium | The regex dialect is an explicit RE2 subset, with RE2 semantics. Perl classes are ASCII and are case-folded as RE2 folds them. Left out: `\C`, octal escapes, `\p` names other than general categories and `Any`, and unescaped `[`, `&&`, `--` or `~~` inside a bracket class. Syntax only other engines accept is rejected. The implementation whitelists AST nodes, after a raw pre-scan. Tests: `regex_subset_enforced`, and `pattern_classes_ascii` with KELVIN SIGN. | spec §6.4 regex bullet; amendment; plan decision 11, Task 2 check 5 |
| 4 | Medium | Strict RFC 3986 resolution: an explicit `bundle:` must give an absolute path, and `bundle:x.json` is `BadUri`. The Task 1 resolver already did this (`bad_reference_syntax`). | spec §6.4 "Resource URIs"; amendment; plan decision 9 |
| 5 | Medium | Accepted in part. The scope is now explicit: the cycle check covers every schema position of every checked resource, whether evaluation reaches it or not, so `{"then":{"$ref":"#/then"}}` is rejected. Declined: restricting the check to positions evaluation can reach. That would need a reachability analysis every implementation must match, and every other registration check already covers the whole resource. Test: `inactive_self_loop_rejected`. | spec §6.4; amendment; plan decision 12, Task 2 |
| 6 | Medium | The rationale is corrected: an alias's spelling and chain do not change the hash, but moving a schema to another location changes its key, and so its hash. Test: an inline copy hashes differently from the alias (Task 4). | amendment; plan decision 8, Task 4 |

## Round 2: Sol's report

**Changes required.** The frozen diff matches the working text. Root aliases and step weights can still change which payloads pass, and the lookup, RE2, and cycle rules leave registration differences.

| # | Round-1 finding | Status |
|---|---|---|
| 1 | `#` inside a view | **Resolved.** It names the original document root. A pointer to the resolved topic names that topic subschema. The plan tests both the view’s separate key and validation through `#`. |
| 2 | Root aliases for result and wake hashes | **Resolved.** Exact aliases are followed repeatedly for all three schema kinds, and siblings are preserved. The wake fixture compares the alias with its bundled target. Finding 1 covers a new metering consequence. |
| 3 | `bundle:` lookup | **Partly resolved.** Authority, query, decode-once, encoded slash, decoded dot segments, and literal `%` are covered. Strict versus non-strict RFC 3986 resolution remains open. See finding 4. |
| 4 | Evaluation-order-dependent step limit | **Partly resolved.** Full evaluation fixes the `anyOf` example in round 1. Implementations can still assign different costs to that full evaluation. See findings 1 and 2. |
| 5 | RE2 matching | **Partly resolved.** The tests pin the original default-mode ASCII examples. Case folding and RE2 syntax that the Rust parser rejects still need coverage. See finding 3. |
| 6 | `propertyNames` and inactive conditional cycles | **Partly resolved.** Decision 12 and the new tests fix both original examples. The plan’s global constraints still give the old consuming-edge list, and the graph can still reject cycles wholly inside inactive branches. See finding 5. |
| 7 | Non-`.json` bundle files | **Partly resolved.** Valid schemas now load regardless of suffix. Task 10 still uses the suffix to classify a referenced file that fails to parse, and the requested non-`.json` registration test is absent. [Plan 03, Task 10](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/03-manifest.md:201) |
| 8 | Literal `$ref` data | **Partly resolved.** The hash rule and test now cover literal data correctly. Decision 2 still says “whose value is in a schema position.” Say “a `$ref` member of an object in a schema position.” The value is a URI string. [Plan 02, decision 2](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:30) |
| 9 | Out-of-profile `multipleOf` vector | **Resolved.** `0.1 / 1e-308` exercises the large exponent gap with profile-valid operands. The RFC 8785 decimal rule gives one answer. |

1. **High — Identical wake hashes can have different validation limits.**  
   **Spec text.** §6.5 resolves exact root aliases before hashing. §6.4 charges for each keyword, and the plan evaluates from the resolved root.  
   **Problem.** A result or wake validator that starts at the declared root charges for `$ref`; one that starts at the resolved root skips that charge. For a target with `type`, `minItems`, `maxItems`, and `items` at the root, and four numeric checks per item, 24,999 zeroes cost exactly 100,000 steps and serialize to 49,999 bytes. The exact alias has the same hash, but costs 100,001 if its `$ref` is evaluated. §10.1 uses hash equality to decide whether an earlier caller’s payload still fits.  
   **Fix.** Explicitly start validation and metering at the same resolved root used for whole-schema hashing for all three schema kinds. Keep charging for `$ref` inside evaluated schemas, including roots with siblings. Pin the boundary with a two-hop wake alias. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:272) · [Spec §6.5](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:292) · [Spec §10.1](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:695) · [Plan 02, Task 2](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:144)

2. **Medium — The weighted step formulas still leave different totals.**  
   **Spec text.** §6.4 gives one step per keyword and describes the extra charges in prose, including “at least one step per match” for `patternProperties`.  
   **Problem.** With 250 patterns and 400 short property names that match none of them, the plan charges 100,001 steps and rejects. An implementation that charges only successful matches spends one step and accepts. `uniqueItems: false` on 448 items likewise costs either 1 or 100,129 depending on whether pair charges apply when the assertion is disabled. `enum` and `const` also need a byte representation and rounding rule. Under the plan’s canonical serialization, a string containing 640 ASCII characters occupies 642 bytes, so `enum_weighted` should charge 12 steps, while the test expects 11.  
   **Fix.** Make Task 3’s formulas normative. Specify base plus extras, ceiling division, JCS byte lengths for `enum` and `const`, and decoded UTF-8 lengths for regex input. Charge every pattern/name attempt, including failed matches. State when extras apply, including `uniqueItems: false` and wrong instance types. Add exact totals for those cases and fix the `enum_weighted` fixture. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:272) · [Plan 02, Task 3](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:177) · [JSON Schema `uniqueItems`](
   https://json-schema.org/draft/2020-12/json-schema-validation#section-6.4.3)

3. **Medium — The RE2 rule and planned Rust parser disagree on valid patterns.**  
   **Spec text.** §6.4 requires RE2 syntax and matching semantics and calls `\w` ASCII-only. Task 2 starts with a Rust `regex-syntax` parse.  
   **Problem.** RE2 gives `^[a&&b]$` literal ampersand semantics and matches `"&"`. Rust parses the class as an intersection, so rejecting that AST also rejects a valid pattern. RE2 also accepts `\C` as a byte match, which the planned string parser cannot express. And RE2’s `(?i)^\w$` matches `"K"` through Unicode case folding, while an unconditional ASCII-only reading rejects it.  
   **Fix.** Specify the reference RE2 configuration and say the Perl classes start with ASCII ranges, with RE2’s flag behavior applied afterward. Use RE2 or a compatible parser and matcher. Pin literal `&&`, case folding, and byte matching, or explicitly define a narrower dialect if byte matching is to be excluded. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:260) · [Plan 02, Task 2](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:155) · [RE2 syntax](https://github.com/google/re2/wiki/Syntax) · [RE2 parser](https://github.com/google/re2/blob/main/re2/parse.cc#L1534) · [RE2 case-fold table](https://github.com/google/re2/blob/main/re2/unicode_casefold.cc#L7) · [Rust character classes](https://docs.rs/regex/latest/regex/#character-classes)

4. **Medium — RFC 3986 permits two results for an explicit `bundle:` scheme.**  
   **Spec text.** §6.4 delegates resolution to RFC 3986 §5.2.  
   **Problem.** From `bundle:/schemas/task.json`, a non-strict resolver may strip the matching scheme from `bundle:x.json` and resolve it to `bundle:/schemas/x.json`. Strict resolution retains the scheme and produces a rootless path, which the current resolver rejects. Registration and the reference closure therefore depend on the resolver mode.  
   **Fix.** Require strict §5.2 resolution and an absolute path for references with an explicit `bundle:` scheme, matching Task 1’s approach. Test `bundle:x.json` alongside `x.json` and `bundle:/schemas/x.json`. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:270) · [Current resolver](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/uri.rs:234) · [RFC 3986 §5.2.2](https://www.rfc-editor.org/rfc/rfc3986.html#section-5.2.2)

5. **Medium — An inactive conditional can still fail the cycle check.**  
   **Spec text.** §6.4 omits `then` and `else` edges when there is no sibling `if`. Task 2 rejects any `$ref` cycle in the graph of schema positions in checked resources.  
   **Problem.** `{"then":{"$ref":"#/then"}}` has a legal target. Dropping the edge from the root to `then` still leaves a self-loop on the child, so a whole-graph check rejects it. Evaluation always terminates because 2020-12 ignores `then` here. The current test uses `"$ref":"#"`, where dropping the parent edge happens to break the loop.  
   **Fix.** Keep structural, target, and hash checks on all schema positions. Limit cycle rejection to positions reachable for evaluation from the registered entry root, using consuming edges for reachability and non-consuming edges for cycle detection. Test both the inactive self-loop and a root that explicitly references it and must fail. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:259) · [Plan 02, Task 2](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:156) · [JSON Schema Core §10.2.2](https://json-schema.org/draft/2020-12/json-schema-core#section-10.2.2)

6. **Medium — The amendment promises hash stability when a schema moves inline, but the key changes.**  
   **Spec text.** The amendment’s rationale says a bundled wake alias and an inline copy of its target must hash alike. §6.5 includes the resolved location key in the hash input.  
   **Problem.** `{"type":"string"}` written inline hashes under `bundle:/.manifest/wake/w/schema#`. The exact alias to `/schemas/x.json` hashes the same object under `bundle:/schemas/x.json#`. I verified that the two hash inputs produce different digests. The plan tests alias versus target at the bundled location, so that fixture will pass while a real inline-to-bundle move changes the wake contract.  
   **Fix.** Keep location-keyed hashing and correct the rationale. Alias spelling and chain changes preserve the hash when they reach the same keyed target. Moving the schema to a different key changes the hash and follows §10.1’s version rule. Add an inline-copy inequality assertion beside the alias-to-target equality test. [Amendment rationale](/Users/kuindji/Projects/bearingkind-bus/docs/amendments/0004-schema-hashing-and-keywords.md:36) · [Spec §6.5](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:292) · [Plan 02, Task 4](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:225)
## Round 3: dispositions

Of round 2's findings, #1, #4 and #6 are resolved. #5 stands as decided: Sol notes that the spec now gives one answer, and that the reachability exemption was declined. The remainders of #2 and #3 are findings 2 and 3 below. Claude checked each new finding, and all five are accepted.

| # | Sev | Decision | Where |
|---|---|---|---|
| 1 | High | The metered applications are listed in the spec. `additionalProperties` covers the members that no sibling `properties` names and no sibling pattern matches, chosen by name and never by child results. `items` covers the items past the sibling `prefixItems` length. `if` is applied whenever present. Test: `applications_fixed` pins Sol's two examples. | spec §6.4 validation bullet; amendment; plan decision 10, Task 3 |
| 2 | Medium | `enum` is charged per element. `const` is charged once, whatever its value. Task 3's pair formula now says `uniqueItems: true` on an array. Test: `const_charged_once`. | spec §6.4; plan decision 10, Task 3 |
| 3 | Medium | The dialect also leaves out group names that do not start with an ASCII letter or `_`. The spec states RE2's nested repetition limit: the product of the largest bounds along the nesting must not exceed 1 000. Tests: `regex_subset_enforced` gains `(?<1>a)` and `(?:a{10}){101}` as rejected, and `(?<a1>a)` and `(?:a{10}){100}` as accepted. | spec §6.4 regex bullet; amendment; plan decision 11 |
| 4 | Medium | Every size limit measures the UTF-8 length of the RFC 8785 serialization (`serialized_len`). Test: `sizes_are_jcs_bytes`. | spec §6.4 size bullet; amendment; plan Task 2 checks 1 and 4 |
| 5 | Medium | RFC 3986 `path-noscheme` is enforced: `1:x.json` is `BadUri`, while `./1:x.json` and `1%3Ax.json` resolve. Fixed in `src/uri.rs`. | Task 1 resolver; plan Task 1 |

## Round 3: Sol's report

**Changes required.** The frozen diff matches the working files. The new rules still allow different registration and validation outcomes across implementations.

| Round 2 | Status | Assessment |
|---|---|---|
| 1. Root alias metering | Resolved | Whole-schema hashing, validation, and metering start at the same resolved root for payloads, results, and wakes. |
| 2. Weighted step formulas | Partly resolved | Rounding, byte lengths, failed pattern matches, and wrong-type charges are explicit. The `const` formula still says “for every member,” and Task 3 still charges pairs for `uniqueItems: false`. See finding 2. |
| 3. RE2 syntax and matching | Partly resolved | The narrower dialect and Kelvin-sign test address the prior examples. The planned Rust parser still disagrees with RE2 on patterns within the stated rules. See finding 3. |
| 4. Strict URI resolution | Resolved | Strict RFC 3986 resolution and the absolute-path requirement give `bundle:x.json` one answer. Finding 5 covers a separate URI grammar defect. |
| 5. Inactive conditional cycle scope | Partly resolved | The spec now gives one answer. It deliberately rejects cycles in every checked schema position, including an inactive `then` that references itself. The proposed reachability exemption was declined. |
| 6. Hash stability when moving a schema | Resolved | The rationale and test preserve alias equivalence and distinguish a schema moved to a different key. |

1. **High. Full evaluation still leaves different subschema applications to meter.**  
   **Spec text.** §6.4 charges for “applying every subschema 2020-12 applies.” [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:272)  
   **Problem.** Take `{"not":{"properties":{"x":false},"additionalProperties":{"uniqueItems":true}}}` and an object whose only field, `x`, contains 448 distinct integers. Selecting additional properties by name match costs **3 steps** and accepts. Selecting them from retained annotations after `properties` fails can send `x` through `uniqueItems`, costing **100,132 steps** and rejecting. JSON Schema 2020-12 explicitly allows the two `additionalProperties` approaches because the assertion result agrees. Its conditional rule also allows another metering split here: a bare `{"if":{"uniqueItems":true}}` can cost **1** or **100,130** steps, depending on whether the evaluator evaluates the condition with no branch to select. [JSON Schema Core §10.3.2.3](https://json-schema.org/draft/2020-12/json-schema-core#section-10.3.2.3) · [JSON Schema Core §10.2.2.1](https://json-schema.org/draft/2020-12/json-schema-core#section-10.2.2.1)  
   **Fix.** Define the applications the bus meters. Select `additionalProperties` by sibling name and pattern matches, and select `items` by the sibling `prefixItems` length, independently of child validity. Charge the subschema of every present `if`, including a bare `if`, which also matches the current cycle graph. Pin both examples in conformance tests.

2. **Medium. `const` and disabled `uniqueItems` still admit different charges.**  
   **Spec text.** §6.4 groups `enum` and `const` under “for every member.” It explicitly exempts `uniqueItems: false` from pair charges. Task 3’s implementation paragraph charges every pair for `uniqueItems` without that qualifier, while its test expects one step. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:273) · [Plan Task 3](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:177)  
   **Problem.** A scalar `const` has no members. For `{"items":{"const":0,"minimum":0,"maximum":0}}`, 25,000 zeroes cost **75,001** steps if the scalar adds zero comparisons or **100,001** if it adds one per item. The payload is 50,001 bytes and fits the wake limit. Separately, Task 3’s unqualified pair formula yields **100,129** steps for `uniqueItems: false` on 448 items, against the spec’s **1**.  
   **Fix.** Charge once per `enum` element and exactly once for the entire `const` value, including scalars and empty containers. Qualify Task 3’s pair formula with `uniqueItems: true` on an array, and add a scalar `const` boundary test.

3. **Medium. The planned regex checks still differ from the stated RE2 dialect.**  
   **Spec text.** §6.4 rejects syntax RE2 rejects and lists the additional exclusions. Task 2 parses with `regex-syntax` and uses a whitelist. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:260) · [Plan Task 2](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:155)  
   **Problem.** RE2 accepts `(?<1>a)`, which is outside the listed exclusions. The Rust parser rejects a capture name starting with a digit before the whitelist runs. In the other direction, Rust accepts `(?:a{10}){101}`, while RE2 rejects the nested repetition because it expands to 1,010 copies. A per-quantifier check against 1,000 misses it. I verified both Rust parser outcomes with ripgrep and checked the RE2 rules in its parser source. [RE2 capture names](https://github.com/google/re2/blob/main/re2/parse.cc#L1927) · [RE2 nested repetitions](https://github.com/google/re2/blob/main/re2/parse.cc#L491) · [Rust grouping syntax](https://docs.rs/regex/latest/regex/#grouping-and-flags)  
   **Fix.** Use an RE2-compatible syntax check and translate accepted constructs before the Rust parse where necessary. Pin both cases so the backend parser cannot silently determine what registers.

4. **Medium. Registration byte limits leave the serialization open.**  
   **Spec text.** §6.4 caps schemas at 64 KiB “serialized” and `enum` members and `const` values at 4 KiB “serialized.” The metering formula names RFC 8785 explicitly. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:271) · [Plan Task 2](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:150)  
   **Problem.** A `const` string of 700 `é` characters occupies **1,402 bytes** in JCS and **4,202 bytes** when the serializer emits `\u00e9`. The parsed value and hash are identical, but registration can differ.  
   **Fix.** Use RFC 8785 UTF-8 byte lengths for both schema registration limits and comparison-value limits. Test equivalent literal and escaped input.

5. **Medium. Task 1 accepts a relative path outside the required URI grammar.**  
   **Spec text.** §6.4 requires every `$ref` value to be an RFC 3986 URI reference. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:259)  
   **Problem.** From `bundle:/schemas/task.json`, the current resolver treats `1:x.json` as a relative filename and can bind it to `bundle:/schemas/1:x.json`. The initial digit makes `1` an invalid scheme, and a raw colon in the first segment is forbidden in a relative-path reference. An RFC-conforming resolver rejects it. [Task 1 resolver](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/uri.rs:234) · [RFC 3986 §4.2](https://www.rfc-editor.org/rfc/rfc3986.html#section-4.2)  
   **Fix.** Enforce `path-noscheme` before merging relative paths. Test that `1:x.json` fails and `./1:x.json` and `1%3Ax.json` resolve to the intended file.

The read-only review found no further material issues in hash ordering, schema-position traversal, legal pointer targets, exact `multipleOf`, the view key and `#` behavior, or the wake-entry exemption.
## Round 4: dispositions

Of round 3's findings, #1, #4 and #5 are resolved. #2's remainder was a stale summary line in the plan's global constraints, which now says "per `enum` element, once per `const`". #3's remainder is finding 1 below. Claude checked each new finding, and all three are accepted. None is high.

| # | Sev | Decision | Where |
|---|---|---|---|
| 1 | Medium | The dialect narrows further. `\Q…\E` is left out. An unescaped `{` must begin `{n}`, `{n,}` or `{n,m}` with no leading zeros (RE2 reads `{01}` literally, and Rust reads it as a repetition). Stacked repetitions are rejected, as in RE2. The pre-scan uses its own RE2-style tokenizer, so the Rust parser never interprets anything the subset forbids. Tests: `^a{01}$`, `a{,3}`, `^\Q.\E$`, `a**` and `a{2}{3}` are rejected, and `^a\{01\}$` compiles. | spec §6.4 regex bullet; amendment; plan decision 11, Task 2 check 5 |
| 2 | Medium | Registration no longer depends on the engine's compile limit. A portable **pattern weight** has these rules. Atoms weigh 1, and a `\p`/`\P` class weighs 64. Counted repetitions multiply. A pattern may weigh at most 1 000, and all the patterns of one schema at most 10 000. Measured in Rust's `regex`: `\p{L}{1000}` needs about 64 MiB and 0.5 s to compile, `\p{L}{100}` about 8 MiB, and `.{1000}` under 1 MiB. The backend's `size_limit` (16 MiB) is set well above the worst allowed pattern, and a boundary test pins it, so a backend refusal is a bug. | spec §6.4; amendment; plan decision 11, Task 2 |
| 3 | Medium | The spec states the cycle graph: schema positions are the nodes, and the edges are `$ref` plus the same-location applicators. `$defs` containment is never an edge. Test: `defs_containment_not_an_edge`. | spec §6.4; amendment; plan Task 2 check 6 |

## Round 4: Sol's report

**Changes required.** The frozen diff matches the working spec and amendment. The remaining issues affect schema registration, regex matching, or metering.

| Round-3 finding | Status | Assessment |
|---|---|---|
| 1. Metered subschema applications | Resolved | §6.4 selects `additionalProperties` by sibling names and pattern matches, applies `items` past `prefixItems`, and meters every present `if`, including a bare `if`. |
| 2. `const` and `uniqueItems` charges | Partly resolved | §6.4, decision 10, and Task 3 charge `const` once and add pair charges only for `uniqueItems: true` on arrays. The plan’s global constraints still say `enum` and `const` charge “per member.” For 25,000 zeroes against the existing scalar-`const` test schema, that gives 75,001 steps instead of 100,001 and flips the result. Replace the stale summary with “per `enum` element, once per `const`.” [Plan global constraints](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:20) |
| 3. RE2 syntax and matching | Partly resolved | The two reported cases have explicit rules and test vectors. Task 2 still parses with Rust before translating, which leaves the differences in finding 1. |
| 4. Registration byte limits | Resolved | Schema, `enum` member, and `const` limits use JCS UTF-8 byte lengths. The plan tests escaped input at the registration boundary. |
| 5. Relative URI grammar | Resolved | The resolver enforces `path-noscheme`. Its tests reject `1:x.json` and resolve both `./1:x.json` and `1%3Ax.json`. [Resolver test](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/uri.rs:408) |

### New findings

1. **Medium. Rust tokenization still changes the meaning of allowed RE2 patterns.**  
   **Spec text.** §6.4 requires RE2 matching semantics. Task 2 parses with `regex-syntax` before translating. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:260) · [Plan Task 2](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:155)  
   **Problem.** RE2 treats `{01}` in `^a{01}$` as literal text, so the pattern matches `a{01}`. I verified that ripgrep’s Rust parser instead matches `a`. An AST whitelist sees an ordinary repetition after Rust has already interpreted it. The same pipeline rejects `^\Q.\E$` before translation, although RE2 accepts it as a pattern matching a literal period. [RE2 repetition parser](https://github.com/google/re2/blob/main/re2/parse.cc#L1268-L1327) · [RE2 literal quoting](https://github.com/google/re2/wiki/Syntax)  
   **Fix.** Tokenize the allowed dialect with RE2 rules before handing it to Rust, or use an RE2-compatible parser. Add conformance cases that assert both registration and matching.

2. **Medium. The regex backend’s compilation limit changes which schemas register.**  
   **Spec text.** §6.4 defines the allowed syntax and repetition bound. Task 2 separately makes a Rust compiled-size cap of 1 MiB a registration check. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:260) · [Plan Task 2](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:155)  
   **Problem.** `^\p{N}{1000}$` uses an allowed Unicode category and meets the repetition bound. Ripgrep rejects it at the planned 1 MiB cap. At 16 MiB, the same engine compiles it and matches 1,000 Arabic-Indic digits. The wire spec gives implementations no shared rule for this registration decision.  
   **Fix.** Define any registration limit in terms of a portable measure of the parsed pattern. Use a backend that can compile or evaluate the patterns within that limit.

3. **Medium. The spec leaves `$defs` containment open in the cycle graph.**  
   **Spec text.** §6.4 lists which paths consume input and says to check every schema position. Task 2 gives an explicit edge list that excludes `$defs` containment. [Spec §6.4](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:259) · [Plan cycle graph](/Users/kuindji/Projects/bearingkind-bus/docs/plans/m1-core-slice/02-schema.md:156)  
   **Problem.** In `{"properties":{"child":{"$ref":"#/$defs/node"}},"$defs":{"node":{"$ref":"#"}}}`, evaluation reaches `node` only after consuming `child`. The plan accepts this recursive schema. A structural walk that treats `$defs` containment as a non-consuming edge finds a cycle from the root through `node` and back to the root and rejects it. [JSON Schema Core §8.2.4](https://json-schema.org/draft/2020-12/json-schema-core#section-8.2.4)  
   **Fix.** Put Task 2’s edge list in §6.4. Keep every `$defs` member as a graph node and omit the containment edge from its parent. Pin this recursive case alongside the existing cycle tests.

The review was read-only.