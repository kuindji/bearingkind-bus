# M1 core slice: handoff

**State (2026-12-07):**
- Unit 01 is **done**, base `6b9cc02`: `a9e51b7` through the commit that adds `reviews/01-sol.md`. Sol reviewed it in four rounds (`reviews/01-sol.md`).
- Unit 02 (`bkbus-schema`) is **implemented**, base `c3058a7`, commits `40e128b`..the commit that adds this note. Amendment 0004 was accepted after four Sol rounds (`reviews/02-amendment-0004-sol.md`). The code review is `reviews/02-sol.md`, when it lands.
- The plan revision has landed (Sol plan rounds 2–7).

## Unit 01: what later units must know

- **Amendments 0005 and 0006 landed.** Every JSON text is nested at most 128 levels (`MAX_DEPTH`). A KV value is capped at 64 levels on its own (`MAX_KV_DEPTH`, checked with `bkbus_json::depth`), and a deeper write is `invalid-payload`. A `compareAndSet` whose request is valid but whose `expected.value` is deeper than 64 returns `ok: false`. Number tokens are rounded to binary64 before the range checks. base64 decoding accepts only the canonical form. B.4's `invalid-payload` row covers profile and nesting violations.
- **Handed to the plan-revision session** (confirm it landed before 02): `MAX_KV_DEPTH`/`depth()` in 00's `bkbus-json` block; KV depth checks on every write path (05a/07b host calls, 08a API) with 64/65 and deep-`expected` tests; 00's vector-format sentence (decoding the file leaves the backslash escape in `text`); 11 gets the `noncharacter` error kind and canonical-base64 SDK tests; a spec-gaps row for how hashes are written as text in JSON (the plan uses 64 lowercase hex).
- **Deviations from 01's text:** `ulid` 3 has `Ulid::generate()`, not `Ulid::new()`. `JsonError` and `JsonErrorKind` also derive `Clone, PartialEq, Eq`. `Hash::from_str` fails with `HashParseError`. The vector files carry extra cases beyond the minimum set, which Sol checked.
- **Editing the vectors:** the tool layer that writes files can turn a `\uXXXX` escape into its character. Write escapes from code (`chr(92) + "u..."`), then check the decoded code points. `cargo xtask vectors` guards only profile validity, not intent.

## Unit 02: what later units must know

- **Amendment 0004** (`docs/amendments/0004-schema-hashing-and-keywords.md`) defines §6.4/§6.5 exactly:
  - root-first hash arrays;
  - references only in schema positions;
  - the key encoding and strict `bundle:` lookup;
  - an exact keyword list with value shapes;
  - root aliases resolved for every kind, with validation starting there too;
  - an order-free step cost with exact formulas;
  - an RE2-subset regex dialect with a portable pattern weight (1 000 per pattern, 10 000 per schema);
  - the cycle graph;
  - exact decimal `multipleOf`;
  - the `view:` key, with `#` inside a view naming the document root;
  - the wake-entry root exemption.
- **API as built** matches 00's block. Additions:
  - `ValidationError` and `SchemaError` derive `Clone, PartialEq, Eq`;
  - `export()` keys resources by their encoded `bundle:` URI (`bundle:/` + the key-encoded path), the form `$ref`s resolve against.
- **03:** insert every bundle file that parses under the JSON profile, whatever its suffix (Sol 0004 #7; 03's plan and gap #10 are updated). A reference to one that does not parse is `UnresolvedRef` with the raw `path`.
- **07b:** `StepMeter::new(100_000)` per instance. Every `ValidationError` is `invalid-payload`. The validator charges the full evaluation, so it never short-circuits inside a branch, and it grows its stack on the heap (`stacker`) for deep `$ref` chains.
- **`bkbus-json` additions (02 round 4):** `serialized_len` counts the canonical length without sorting or writing; `equality_key(v)` is a string two profile values share exactly when they are equal by value, built in linear work (members in the map's UTF-8 order). Use it for any by-value dedup.
- **Deviations from 02's text:**
  - The regex subset is parsed and translated by `src/re2.rs`, not a `regex-syntax` AST whitelist. Task 2 check 5 in the plan is updated.
  - Resolution, pointer and key tests are unit tests in `src/uri.rs`, because those functions are private.
  - Validation runs on a compiled program (`src/program.rs`: nodes and regexes by ID, built by `compile()`); views add one root node. Only the reported failure renders a path.
  - Two clarifications to 0004's regex bullet match RE2: a zero bound counts as 1 in the nested-repetition product, and a surrogate `\x{…}` escape is left out. They are recorded in the 0004 review file.
- **Frozen vectors:** `conformance/vectors/schema/bundle-uri/expected.json` was written by `compute.py`, an independent stdlib Python implementation, and the Rust tests agree with it. `c1/task.json` must stay byte-identical with 03's copy.

## Next session: finish 02's review (round 6)

Unit 02 is **not closed**. Round 5 landed in:
- `efc69b3`: a class weighs `max(1, ⌈u/16⌉)` over its UTF-8 byte-range sequences, `(?i)` is tracked per group, and folded sets are written under `(?-i:…)`;
- `4691ec8`: named class items are computed once;
- `b52d7a8`: the POSIX scan, hashed name lookups, the `propertyNames` name table and cached lengths;
- `74d94dc` and `97b176f`: wording.

Measurement tools: `google-re2` through `uv run --no-project --with google-re2 python -I` in the scratchpad (`re2.compile(p, opts).programsize`).

Sol's round 5 (`reviews/02-sol.md`, "Round 5") closed round-4 #2, #3, #5 and #6, and checked the `(?i)` handling against RE2. All 5 new findings are accepted. Finding 1 can change weights between implementations, so the stopping rule did not allow closing. One commit each:

1. **The split rule's ASCII base case (finding 1).** In §6.4 and 0007, a range within U+0000–U+007F is one sequence, and the continuation-byte rule applies to multibyte ranges. Say the count is canonical over Unicode scalars (RE2 has compiler shortcuts). Present the RE2 instruction figures as measurements, noting RE2's temporary alternation and trie instructions. Add a vector: `[ -~ĀĂĄĆĈĊČĎĐĒĔĖĘĚĜ]{1000}` is accepted (16 sequences); build it from code points.
2. **Write normalized classes, never under an exact `{0}` (findings 2 and 3).** The translator writes a class's normalized set in both flag states, keeping a compact named spelling (`\p{L}`, `[0-9]`) when the class is one named item and that spelling is shorter. It writes nothing for an operand under an exact `{0}` once its syntax and product are checked. That needs the class written after `quantifier` sees what follows, or the output truncated on `{0}`. Tests: 9 000 `\pL{0}` under `(?i)`, a class with 6 000 `\p{L}`, and 16 000 descending singletons, each with a time bound and a bound on the output length.
3. **One-time work (findings 4 and 5).**
   - Build the `propertyNames` name table at the first reached application: a `OnceCell` owned by `validate` and borrowed for `'v`.
   - Look names up directly until an object has had several lookups, then index it.
   - Size an array or object only after a cheap lower bound (its item or member count) has been charged.
   - `json_eq` compares the two sorted member streams, with the sort-check fallback `equality_key` uses.
4. Sol round 6 on the delta (phrase cost questions as cost-model accuracy; ask for each finding whether it changes a cost or an outcome), dispositions in `reviews/02-sol.md`, 0007's review line, push. Same stopping rule: if round 6 has no high finding and nothing that changes cost or outcomes, close 02 (0007 accepted, minor findings deferred in `reviews/02-sol.md`) and point this section at 05a Task 1; otherwise write a round-7 section and stop.

After that: 05a Task 1 (`bkbus-types`, with `MAX_GRANTEE_CODE_BYTES` and `check_grantee_code_size`), then 03. 03's amendment is now 0008.

## Open items from the Sol plan reviews (rounds 2–7)

The revision session verified round-2 findings 2–25, fixed 00 first, then the units, ran a cross-unit pass, and had Sol re-review the delta three times (rounds 3, 4 and 5; reports `reviews/plan-sol-round3.md` to `round5.md`). Dispositions are in `reviews/plan-sol-round2-disposition.md` (round 2, unit-01 items, cross-unit pass) and `reviews/plan-sol-round3-disposition.md` (rounds 3, 4 and 5). Every finding was accepted and fixed; there are no deferred items. The items handed over from unit 01 (KV depth in 00 and 07b, the vector-format sentence, 11's `noncharacter` and base64 tests, the hash text-form gap #66 with 03's new Task 0 amendment) landed in `9ed5bba`.

- **Round 6** (`reviews/plan-sol-round6.md`, on `0a144d2..04a154b`) cleared 03, 05a, 05b and 11. Its 11 findings (dead-connection routing during close retries, stale-version load failures, `Enqueued` handling, compile-attempt IDs, the pre-send worker-loss window, test ordering) are fixed in 00, 06, 07a, 07b, 07c and 09 (`reviews/plan-sol-round3-disposition.md`, "Round 6"). Commit `b8b9872`.
- **Round 7** (`reviews/plan-sol-round7.md`, on `04a154b..b8b9872`) resolved round-6 items 1, 2, 8 and 11. Its 7 findings are fixed in 00, 06, 07b and 09 ("Round 7" in the same disposition file). They are:
  - the version guard on load failures, stated everywhere 00 describes them;
  - one pre-send boundary, the hand-off to the worker's writer;
  - the ack sweep skips dead connections;
  - four test fixes.
  These fixes are narrow and not re-reviewed yet. Before 06 or 07a–c start, run one Sol pass on the round-7 commit. 02, 04, 05a, 05b, 08a, 08b, 10a and 10b do not wait for it.
- **Shared rules units must keep** (all in 00): hooks never keep, and poison is checked before every commit; internal reports and connection closes are kept and re-run until committed; the `EndClass` table is the one mapping for breaker, outcome, code and inbox; approvals compare the display projection first; the primary hold is monotonic while running.
- **Amendments the units write** (the next free number each): 03 hash text form (#66), 07a gaps #12/#18, 07c #30, 08a socket tiers and directory policy (§13.6 too), 09, 10a owner methods.

## Decisions already made (still binding)

- **#5 dev approval:** only `bkbusd-fixture` (own Cargo workspace) has `dev-approval`; production `bkbusd` fails to compile with it; the release check uses a raw owner-socket client against production `bkbusd`.
- **#1 approval binding:** `dev_decide` takes the `ShownHashes` the client received; the transaction recomputes them; stale rows write nothing; a stale row in an automation group leaves the whole group inactive.
- **#16 launch:** accepted inertly; wakes behave as if there were no launch target (a recorded deviation from §10.1, gap #39).
- **#7 cache:** the compiled-code cache is in memory only in the slice.
- **#19 schema hashing:** amendment 0004 first in 02; `multipleOf` uses exact decimal semantics.
- **#20:** `dev.*` names stay fixture contract, never in Appendix E.
- **#13:** the JS design A/B decision comes from 06 Task 9's signed-worker measurement, never from spike timings.

## Process reminders

Claude implements and Sol reviews. Sign local builds with the Apple Development identity of team 9SX8S58CA8, by hash `DDB307A988C42AE8C2F53C3E3FFD32E712F68AE5`. Never run keychain probes from a terminal. Commits carry no Co-Authored-By line. Never run `--all-features` on the workspace.
