# Unit 02 code review (Sol)

Reviewer: Sol (gpt-6.2-sol), through `codex exec`, read-only. Target: `c3058a7..8896f57` (the whole unit), against `02-schema.md`, spec §6.4, §6.5, §11.5 step 9 and Appendix E as amended by 0004.

## Round 1 dispositions

Claude checked each finding against the code before fixing it. All eight are accepted. Findings 1, 7 and 8 changed the spec, through amendment 0007 (`docs/amendments/0007-validation-work-bounds.md`).

1. **High, accepted, widened. Zero-cost applications dominate.** Confirmed: a boolean or annotation-only subschema costs nothing, and the `items`, `contains`, `propertyNames` and `additionalProperties` loops walked every member for it. `additionalProperties` also sorts before `patternProperties`, so it matched patterns before they were charged.
   - **Fixes:**
     - A constant subschema is judged without walking the instance or building a location.
     - The (pattern, name) matches are computed and charged once, before any keyword runs, and both keywords reuse them.
   - **Measuring the fix showed a wider gap in 0004's cost model:**
     - one step could pay for work that grows with the keyword's value (`allOf` branches, `required` names, `properties` names);
     - `uniqueItems` on large elements, and member names read by `additionalProperties` and `propertyNames`, did the same with the instance.
     - Through a `$ref` fan-out, that took 0.3–9.9 s per instance.
   - **Amendment 0007** prices this work: about 64 bytes per step, names by length, one step per `allOf`/`anyOf`/`oneOf` branch. The validator also builds instance paths only when it reports a failure.
   - **Remeasured** in release: every case now stops at the limit within 23 ms.
   - **Tests:** `constant_subschemas_keep_cost_and_outcome`, `pattern_pairs_charged_once`, `amendment_0007_charges`, `per_step_work_is_bounded`.
2. **Medium, accepted. Exports could dangle.** Confirmed: export walked the hash closure, but resources are exported whole. `export()` now follows the references made anywhere in each exported resource until nothing new is added. Hashes keep §6.5's subject closure. Test: `export_follows_whole_resources`.
3. **Medium, accepted. `\p{C}` differs.** Rust's `C` includes unassigned code points; RE2's is Cc, Cf, Co and Cs. `\p{C}` and `\P{C}` are now written out as `[\p{Cc}\p{Cf}\p{Co}]` and its complement. Tested on U+0378 and U+200B.
4. **Medium, accepted. `\B` inside UTF-8.** Confirmed in `regex` 1.13's builders: the string API sets `utf8_empty(true)`, the bytes API `false`. Patterns now compile with `regex::bytes`, Unicode mode on, and match on the string's bytes. Test: `word_boundary_inside_utf8_sequence` (`\B` matches in `aéa`; `^.$` still matches `é`).
5. **Medium, accepted. A range could swallow `--` or `&&`.** Before parsing, a pre-scan of each bracket class rejects any unescaped `&&`, `--` or `~~` it contains, outside escapes and POSIX classes. Tested on `[!--]`, `[!-&&]`, `[a~~]` and `[--a]`, and on their escaped spellings, which are accepted.
6. **Medium, accepted. RE2 spellings the parser refused.**
   - Repeated flags and `(?i-i)` are accepted, and the flags are normalized for Rust.
   - Duplicate capture names are accepted. Captures are written unnamed, since they do not affect matching.
   - Names after the ASCII first character use RE2's word characters (L, Nl, Mn, Mc, Nd, Pc), as the spec's exclusion only covers the first character.
   - `\x{…}` takes any number of leading zeros.
   - A repetition after a flag directive repeats the operand before it, as RE2 does (`a(?i){2}` matches `aa`, weight 2). One case RE2 accepts is rejected: the operand is already repeated (`a*(?i)*`), which would be a stacked repetition. 0007 states both.
   - `(?)`, `(?-)`, `(?i-)` and `(?-:` stay rejected.
7. **Medium, accepted. `{0,}` weighed 0.** 0007: `{0,}` weighs its operand once, and an exact `{0}` still weighs 0. `(?:\p{L}{1000}){0,}` is now rejected by weight.
8. **Medium, accepted. Rust's nesting limit decided registration.** 0007: groups nest at most 100 deep. The parser checks this before it recurses, so `(` × 40 000 is rejected without exhausting the stack. Rust's limit is set to 1 000 so it never decides.

**Note on `compute.py`, accepted.** Its resolver covers only the fixture. The docstring now says so: agreement on these vectors pins hashing, not URI conformance.

## Sol's report (round 1)

**Changes required.** The diff has a validation work gap, an incomplete catalogue export, and several RE2 compatibility defects.

1. **High. Zero-cost applications can dominate validation time.** A schema with 1,000 `allOf` branches of `{"items":true}` and an array of 30,000 zeros both fit the 64 KiB limits. The validator makes 30 million child calls and constructs their paths for 1,001 steps. `additionalProperties` also runs sibling regexes before `patternProperties` charges for those matches, so it can do work the meter would have stopped. **Fix:** Skip per-item work for constant subschemas while preserving their specified cost and outcome. Charge each pattern/name pair before matching and reuse the result for both keywords. [validate.rs:487](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/validate.rs:487) · [validate.rs:427](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/validate.rs:427)

2. **Medium. Catalogue exports can contain dangling references.** If the root references `defs.json#/$defs/used` and another definition in `defs.json` references `extra.json`, registration checks all three documents. Export includes all of `defs.json` but omits `extra.json` because it uses the hash closure starting at `used`. A consumer applying §6.4’s whole-resource check cannot reopen the export. **Fix:** Walk references from the document root of each exported resource. Keep §6.5’s subschema closure for hashes. [view.rs:82](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/view.rs:82) · [spec.md:259](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:259) · [spec.md:1967](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:1967)

3. **Medium. `\p{C}` matches different characters in Rust and RE2.** The translator passes `\p{C}` through unchanged. Rust matches unassigned U+0378 with `^\p{C}$`. RE2’s default table excludes it, which I confirmed with Arrow’s RE2 kernel. **Fix:** Translate from a pinned set of RE2 Unicode ranges and test both `\p{C}` and `\P{C}` on an unassigned scalar. [re2.rs:425](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/re2.rs:425) · [RE2 Unicode tables](https://github.com/google/re2/blob/main/re2/unicode_groups.cc#L7-L35)

4. **Medium. The string regex backend changes `\B` matching.** RE2 finds `\B` in `aéa` between the two UTF-8 bytes of `é`. Rust’s string regex builder suppresses empty matches within a UTF-8 character, even with the translated ASCII boundary `(?-u:\B)`. **Fix:** Use a byte-oriented backend with Unicode character matching enabled and preserve RE2’s byte-position behavior for assertions. Pin `aéa` as a matching test. [re2.rs:320](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/re2.rs:320) · [check.rs:186](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/check.rs:186) · [RE2 boundary checks](https://github.com/google/re2/blob/main/re2/prog.cc#L275-L305) · [Rust regex builders](https://github.com/rust-lang/regex/blob/master/src/builders.rs#L70-L94)

5. **Medium. A range can consume a forbidden bracket operator.** The class loop checks `&&`, `--`, and `~~` only at the start of an item. In `[!--]`, range parsing subsequently consumes the raw `--` and emits a valid Rust range. `[!-&&]` bypasses the check when the first `&` becomes the range endpoint. **Fix:** Check raw, unescaped operator pairs during tokenization before consuming range endpoints. Test escaped spellings alongside the rejected forms. [re2.rs:454](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/re2.rs:454) · [re2.rs:496](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/re2.rs:496)

6. **Medium. The parser rejects allowed RE2 spellings and misattributes repetition after a flag directive.** RE2 accepts repeated flags such as `(?ii)`, duplicate capture names, names such as `xé` with a valid ASCII initial, and `\x{000000061}`. The prescan rejects all four. It also attaches `{2}` to the zero-weight `(?i)` in `a(?i){2}` and emits a pattern Rust rejects. RE2 applies `{2}` to `a`, yielding weight 2 and matching `aa`. **Fix:** Model flag directives separately from repeatable atoms, normalize flags for Rust, validate capture names using RE2’s rules and discard capture metadata for boolean matching, and check hex escapes by scalar value. [re2.rs:127](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/re2.rs:127) · [re2.rs:240](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/re2.rs:240) · [re2.rs:278](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/re2.rs:278) · [re2.rs:359](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/re2.rs:359) · [RE2 parser](https://github.com/google/re2/blob/main/re2/parse.cc) · [RE2 duplicate capture handling](https://github.com/google/re2/blob/main/re2/regexp.cc#L556-L565)

7. **Medium. `{0,}` defeats the portable pattern weight.** The code follows the literal formula, giving `(?:\p{L}{1000}){0,}` weight zero and a nested product of 1,000. The outer repetition is equivalent to `*`, so Rust still compiles the expensive operand. I reproduced the 16 MiB rejection with ripgrep’s Rust backend. **Fix:** Amend the weight rule so `{0,}` counts its operand once, like `*`. Keep exact `{0}` at weight zero and retain the clarified nested-product rule. [re2.rs:185](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/re2.rs:185) · [check.rs:186](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/check.rs:186) · [spec.md:260](/Users/kuindji/Projects/bearingkind-bus/docs/spec.md:260)

8. **Medium. Rust’s default nesting limit adds a registration rule.** A literal wrapped in 260 noncapturing groups weighs one and matches in RE2. The translator preserves every group, and Rust rejects the result at its default nesting limit of 250. **Fix:** Flatten redundant groups during translation and handle nesting iteratively, or specify a portable nesting limit and enforce it before compilation. [re2.rs:227](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/re2.rs:227) · [check.rs:186](/Users/kuindji/Projects/bearingkind-bus/crates/bkbus-schema/src/check.rs:186)

I found no further mismatch in the keyword table, value shapes, reference-target checks, cycle graph, exact `multipleOf`, or hash construction, including view identity and reference resolution. The numeric step formulas and application counts match §6.4 on accepted inputs. Both documented implementation deviations are accounted for.

`compute.py` is independent of Rust and reproduces the frozen hashes. Its resolver is limited to the fixture inputs. For example, it accepts `%2F` in a path and rejects uppercase `BUNDLE:`, so agreement on these vectors does not establish general URI conformance. [compute.py:95](/Users/kuindji/Projects/bearingkind-bus/conformance/vectors/schema/bundle-uri/compute.py:95)

The review was read-only. The Python `--check` passed, and 132 tests passed in prebuilt Rust binaries. The hash and view binaries predate the final source files, so those two files were verified by inspection.