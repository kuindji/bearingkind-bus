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
- **Deferred hardening (02 review round 5, findings 2–5):** registration and validation work bounded by input size, with no effect on weights, steps or outcomes. Do it before schemas come from untrusted apps outside the slice:
  - write nothing for an operand under an exact `{0}`;
  - hand Rust each class's normalized set without `(?i)` too (today it reparses every item as written);
  - build the `propertyNames` name table lazily and look names up directly in sparse objects;
  - size an array or object only after a cheap lower bound is charged;
  - `json_eq` compares sorted member streams.
- **Regex weights (0007 round 5):** a class weighs `max(1, ⌈u/16⌉)` over its UTF-8 byte-range sequences after folding (`\p{L}` 52). Under `(?i)` the translator writes the folded set under `(?-i:…)`. RE2 program sizes are measured with `uv run --no-project --with google-re2 python -I` (`re2.compile(p, opts).programsize`).
- **Deviations from 02's text:**
  - The regex subset is parsed and translated by `src/re2.rs`, not a `regex-syntax` AST whitelist. Task 2 check 5 in the plan is updated.
  - Resolution, pointer and key tests are unit tests in `src/uri.rs`, because those functions are private.
  - Validation runs on a compiled program (`src/program.rs`: nodes and regexes by ID, built by `compile()`); views add one root node. Only the reported failure renders a path.
  - Two clarifications to 0004's regex bullet match RE2: a zero bound counts as 1 in the nested-repetition product, and a surrogate `\x{…}` escape is left out. They are recorded in the 0004 review file.
- **Frozen vectors:** `conformance/vectors/schema/bundle-uri/expected.json` was written by `compute.py`, an independent stdlib Python implementation, and the Rust tests agree with it. `c1/task.json` must stay byte-identical with 03's copy.

## Next session: 03

Unit 02 is **closed** (2026-12-07). The owner closed its code review after Sol's round 5, which had no high finding; amendment 0007 is accepted. Its last text fix (the UTF-8 split rule's ASCII base case) and the deferred findings are in `reviews/02-sol.md`, "Closure".

05a Task 1 is done: the `bkbus-types` crate. Next is 03 (`bkbus-proto`, manifests), whose amendment is now 0008. 05a Tasks 2–6 and 04 can follow in any order after it (00 crate graph).

## 05a Task 1: what later units must know

- `crates/bkbus-types` holds exactly 00's block, with `check_grantee_code_size` and the pinned `LoadError` texts. Dependencies are `serde` and `thiserror`; `postcard` (workspace dependency, `default-features = false`, `use-std`) is a dev-dependency.
- Choices the block left open:
  - every type derives `Serialize, Deserialize, Debug, Clone, PartialEq, Eq` with `rename_all = "camelCase"`, enums included, so variants serialize as `dispatch`, `javaScript`, `kvSet` and so on;
  - `LogLevel`, `ModuleKind`, `HandlerSet` and `HandlerMode` are also `Copy` (`may_act` takes `self`);
  - `LoadError` is serde too, so it can cross the worker channel as a typed value.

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
