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
- **Deviations from 02's text:**
  - The regex subset is parsed and translated by `src/re2.rs`, not a `regex-syntax` AST whitelist. Task 2 check 5 in the plan is updated.
  - Resolution, pointer and key tests are unit tests in `src/uri.rs`, because those functions are private.
  - Two clarifications to 0004's regex bullet match RE2: a zero bound counts as 1 in the nested-repetition product, and a surrogate `\x{…}` escape is left out. They are recorded in the 0004 review file.
- **Frozen vectors:** `conformance/vectors/schema/bundle-uri/expected.json` was written by `compute.py`, an independent stdlib Python implementation, and the Rust tests agree with it. `c1/task.json` must stay byte-identical with 03's copy.

## Next session: finish 02's review (round 3)

Unit 02 is **not closed**. Sol's round 2 (`reviews/02-sol.md`, "Round 2") rejected amendment 0007 as written. All 8 findings are accepted. Do these in order, one commit each:

1. **Working-tree fix, uncommitted.** `src/re2.rs` clears `self.directive` when a group returns, with tests (finding 3 and the automated security review). Run `cargo test -p bkbus-schema` and clippy, then commit.
2. **Compiled validator (findings 2 and 4, and the rest of 1).** Rewrite `validate.rs` to run on a compiled form built by `compile()`: an arena of schema nodes with `NodeId` children, `$ref` resolved to a `NodeId`, and regexes by ID. Validation never touches `Loc`, `ResourceMap` lookups or pattern strings. Rules:
   - A view is a root node whose `properties` point at the topic's own nodes.
   - Children whose failures are discarded (`contains`, `anyOf`, `oneOf`, `not`, the `if` condition) run in quiet mode, without paths.
   - The one reported failure renders its path once.
   - `patternProperties` does nothing per pattern on an object with no members.
   - An empty `enum` never sizes the instance.

   Keep every cost and outcome. The existing tests pin them, and `per_step_work_is_bounded` gets Sol's round-2 cases: a fan-out of 12 000 `prefixItems` entries, 3 000 patterns on `{}`, `contains` under a 48 000-byte name, empty `enum` on 60 KB, and a 60 000-zero `\x{…}` pattern.
3. **Amendment 0007, round 3 (findings 1, 5, 7 and 8, and the wording):**
   - one step per `prefixItems` entry applied;
   - `pattern`/`patternProperties` charges multiplied by `⌈w/64⌉`, where `w` is the pattern weight (choose and measure);
   - `uniqueItems` work must be linear in the array's bytes;
   - every group weighs 1 plus its contents;
   - a pinned Unicode version for `\p{…}`, case folding and capture names: check which Unicode version `regex-syntax` in `Cargo.lock` carries, and add a conformance vector with U+1C89;
   - Sol's wording fixes: "every name occurrence listed below", scope the UTF-8 formula, Appendix E's transitive closure of whole resources;
   - `(?)a`, `\<`, `\>` and `\b{2}` accepted (finding 6).
4. Sol round 3 on the delta, then dispositions in `reviews/02-sol.md`, 0007's review line, and push.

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
