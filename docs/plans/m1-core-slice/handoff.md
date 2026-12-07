# M1 core slice: handoff

**State (2026-12-07):**
- Unit 01 is **done**, base `6b9cc02`: `a9e51b7` through the commit that adds `reviews/01-sol.md`. Sol reviewed it in four rounds (`reviews/01-sol.md`).
- Unit 02 (`bkbus-schema`) is **implemented**, base `c3058a7`, commits `40e128b`..the commit that adds this note. Amendment 0004 was accepted after four Sol rounds (`reviews/02-amendment-0004-sol.md`). The code review is `reviews/02-sol.md`, when it lands.
- The plan revision has landed (Sol plan rounds 2–7).
- Unit 03 (`bkbus-proto`, `bkbus-manifest`, the shared fixtures, amendment 0008) is **done**, base `594c087`, commits `eea133f`..the commit that updates this handoff. Sol reviewed it in 45 rounds (`reviews/03-sol.md`); round 45 had no high finding, which closed it under the stopping rule agreed with the owner.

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

## Next session: 05a Tasks 2–6 or 04

Unit 03 is **closed** (2026-12-07): 145 tests in `bkbus-types`, `bkbus-proto` and `bkbus-manifest` pass (`cargo test -p bkbus-proto -p bkbus-manifest -p bkbus-types --features bkbus-manifest/testing`), clippy is clean, and `python3 -I conformance/fixtures/hash.py --check` and `cargo xtask vectors` pass. 05a Tasks 2–6 and 04 can follow in either order (00 crate graph). Read "Unit 03: what later units must know" below first; 04 depends on its store-facing notes (request states, `requests_naming`, `submitted_reason`, `prune_request_declines`, `ContractVersion`).

The repo is not rustfmt-formatted: never run `cargo fmt` on a whole crate, which rewrites thousands of lines.

## 05a Task 1: what later units must know

- `crates/bkbus-types` holds exactly 00's block, with `check_grantee_code_size` and the pinned `LoadError` texts. Dependencies are `serde` and `thiserror`; `postcard` (workspace dependency, `default-features = false`, `use-std`) is a dev-dependency.
- Choices the block left open:
  - every type derives `Serialize, Deserialize, Debug, Clone, PartialEq, Eq` with `rename_all = "camelCase"`, enums included, so variants serialize as `dispatch`, `javaScript`, `kvSet` and so on;
  - `LogLevel`, `ModuleKind`, `HandlerSet` and `HandlerMode` are also `Copy` (`may_act` takes `self`);
  - `LoadError` is serde too, so it can cross the worker channel as a typed value.

## Unit 03: what later units must know

- **Amendment 0008** (`docs/amendments/0008-hash-text-form.md`): every content hash in JSON (content and bundle hashes, schema hashes of every kind, `docHash`, contract hashes, `approvedForVersion` when it is an automation hash, `ProposeResult.replaces`) is 64 lowercase hex characters, and only that form decodes (`bkbus_json::Hash`). Accepted. Base64 stays for commitments, nonces, proofs and keys.
- **API as built** matches 00's blocks, with these additions (00 updated):
  - `EntryContract` and `ContractChange` live in `bkbus-proto` (`Grant.entryContract` holds the type), with `change_from` and `contract_hash`; `bkbus-manifest` re-exports both.
  - `Grant.policySnapshot` is a `serde_json::Value`: the relevant part of `EffectivePolicy::declared_form()`, whose bus-dependent defaults are the strings `"bus-max"` and `"all-compatible"`. Fixed defaults (`publisher-only`, `["normal"]`, `skip`, `false`, `full`, 65 536, the default `grantableViews`) are recorded as values (Sol round 1 #6, declined: an explicit default and an omission are the same policy).
  - `bkbus_proto::TopicPolicy` is the catalogue form, every Appendix A field required; build it with `ValidatedTopic::catalogue_policy(bus_max_listener_ms, bus_max_total_ms)` (10a).
  - `EffectivePolicy` has a public `mode`; `Sym<T>` serializes as the value, `"bus-max"` or `"all-compatible"`.
  - `bkbus_schema::CompiledSchema::resolved_root()` (the §8.3 root-combinator rule).
  - B.2/B.3 types: `KvExpected` (`NotFound` / `Found(Value)`, a stored `null` is `Found(Null)`) is the `kv.get` result and the `compareAndSet` `expected`; `GrantsChangedParams = GrantsResult`; `CollectResult` and `PipeResult` carry `traceWarning` too; `Empty` is `{}`.
  - Appendix E: `DryRunHandlerResult::{CollectAnswer(Value), CollectAbstain, Pipe { .. }}`; `DryRunCall` with `CallJudgement::{WouldAccept, Refused(code)}`; `RunOutcome`; `ProposeResult.replaces: Option<Hash>`.
  - Constants: `MAX_MANIFEST_BYTES`, `MAX_TOPICS`, `MAX_WAKE_ENTRIES`, `MAX_EXAMPLES`, `MAX_EXAMPLE_BYTES`, `MAX_PER_HOUR`, `STEPS_PER_INSTANCE`, `BUS_MAX_LISTENER_TIMEOUT_MS`, `BUS_MAX_TOTAL_TIMEOUT_MS`, `MAX_ANSWER_BYTES`, `AUTOMATION_JSON`.
- **Validation rules later units rely on:**
  - Optional manifest members are absent, never `null` (`null` is rejected outside schema and example data).
  - Declared timeouts (`maxListenerTimeoutMs`, `maxTotalTimeoutMs`, an automation's `timeoutMs`) are caps ≥ 1 with no upper bound. **07b** computes a deadline as the smallest of the listener's `timeoutMs`, the topic's cap and the bus maximum for the mode (§8.5).
  - Views and subscription `fields` may be empty; `fields` are payload property names, not identifiers.
  - `listeners: []` is accepted; any listener is `invalid-manifest` (M2).
  - Bundles: §9.5 plus the archive profile of spec-gaps #68 (UTF-8 names, no control characters, no file that is also a directory, regular files only, consistent zip headers, exact lengths). Directory entries count against the 256-entry limit.
- **04** stores the `ValidatedManifest`/`ValidatedAutomation` pieces: the manifest JSON, the bundle files, `content_hash`, per-topic `contract_hash`, `schema.hash()`, `field_hashes()`, `EffectivePolicy::declared_form()`, each `EntryContract` with its `contract_hash`, and `launch` (inert). 04 calls `EntryContract::change_from` for its entry-history guard.
- **07a** runs the checks deferred to proposal and approval: mode-dependent `band`/`fields`/handler checks, `trigger` on collect or pipe topics, and name uniqueness and reserved names through `NameKeys::collides` and `is_reserved_name` (below). 07a maps contract changes to error codes; `change_from` only classifies.
- **05a** owns the `lupe-mail-rust` and `noop-dispatch-rust` crates and `cargo xtask fixtures`, which builds `conformance/fixtures/automations/lupe-mail-rust/lupe_mail.wasm` (gitignored). `automation_fixture` skips top-level `src/`, `target/`, `expected.json`, `Cargo.toml` and `Cargo.lock` before reading; `cargo xtask vectors` skips `target/` directories.
- **Fixtures** (`conformance/fixtures/`, README there) are shared by 05a, 07a–c, 09, 10a, 10b and 11. Rust loads them only through `bkbus_manifest::testing::{participant_fixture, automation_fixture}`; 11 applies the README's bundle rules. Don't fork copies. `hash.py --check` must pass; if `fixture_hashes_frozen` disagrees with an `expected.json`, fix the wrong side, never rewrite `expected.json` from Rust output. Content chosen here: `mail.starred` example 1 is `{threadId: "t_1", subject: "Re: invoice", …}` (10a's dry-run assertions use it); `mail.starred.subject` is ≤ 500 characters so the §17.4 handler's title always fits `task.create`; `starred-to-task-probe` is named "Starred mail becomes a task (field probe)", since 10a proposes it with `starred-to-task` and names must not collide (§5.3); `spin` has `timeoutMs: 1000`.
- **Deviations from 03's text:** the nine above (EntryContract placement, policySnapshot as a value, `fields` grammar, null members, the archive profile, the probe's name, the name-collision check, trace warnings on collect/pipe results, the root-combinator rule), plus the round-1 fixes in `reviews/03-sol.md`.
- **Added during the Sol review (rounds 13–45; dispositions in `reviews/03-sol.md`):**
  - **Versions.** `bkbus_types::ContractVersion = u32` types every installed topic schema version and wake-entry version (Appendix D.1's WIT carries `schema-version` as `u32`); manifests and drafts refuse a version above `u32::MAX` (gap #72). `bkbus_types::RequestedVersion = i64` types the version a caller names in `publish`, `collect`, `pipe` and `wake`, so any JSON-profile integer decodes and a mismatch is `schema-version-conflict` after the grant check (§8.2), never `-32602`. `HelloParams.versions` is `Vec<i64>` for the same reason. Repeated versions in `schemaVersions` and `entryVersions` are allowed and kept as submitted.
  - **Names (gap #73).** `bkbus_manifest::name_keys(s)` builds a `NameKeys` over the sanitized name; `NameKeys::collides` is the one comparison (an automaton intersection over per-unit pieces `skeleton(casefold(skeleton(v)))` for every case-form combination, units split only at characters that stay starters after mapping). A unit past 256 case-form combinations is unanalysable: it collides with everything and `is_reserved_name` is true, so such a name is refused at pairing and for automations. 04 stores no name keys; it compares shown names pairwise.
  - **Limits.** `maxPerHour: 0` and `collect.maxAnswerBytes: 0` are valid (gap #71: a zero wake cap is `rate-limited` without `retryAfterMs`, after idempotency, counted as refused-downstream). Versions start at 1 and declared timeouts at 1 ms (gap #72). `WS_MESSAGE_BYTES` (8 MiB) is fixed in the slice.
  - **Types moved or added.** `TopicMode` lives in `bkbus-types` (re-exported by `bkbus-proto`); `DeliveredEnvelope.mode` and `Envelope.mode` use it. Catalogue status reasons are per field (`SubscriptionInactiveReason`, `RequestInactiveReason`). The owner wire (`bkbus_proto::owner`, used by 07a Task 7): `AutomationExport`, `RpcId` (≤ 64 serialized bytes), `encode_result`, `encode_error(Option<&RpcId>, &RpcError)`, `RpcError::{Protocol{..}, Bus(BusError)}`.
  - **Bundles.** A zip entry with a Unicode Path extra field is refused (names are UTF-8 in the header).
- **Plans of later units changed by this review.** Rounds 17–45 changed 00, 04, 07a, 07b, 07c, 08a, 08b, 09, 10a, 10b, 11 and spec-gaps (#30, #44, #47, #56, #59, #68, #71–#74). The largest change is 07a's consent model: one `derive_requests` path from the submitted subscriptions (with listener IDs, `band` and the submitted reason, stored as `submitted_reason`), the ownership rule against the incoming manifest's own objects, group proposals with a projected sibling contract, the Turn C order, the pending-request budget (gap #74: `RequestState::{Deferred, Review}`, `is_open`, one `reopen_request` path that checks a live decline first, shared by an automation's installed and proposed versions), removal-suspension expiry, and bundle release on decline, supersession, activation and unregister. Each later unit should re-read its own plan whole and have its own review check it, rather than trust the patches piecemeal.
- **Deferred at close:** catalogue and dry-run report delivery past one owner message (10a/10b); the `Limits.participants` and `Limits.automations` caps (07a).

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
- **Amendments the units write** (the next free number each; 0008, 03's hash text form, is accepted): 07a gaps #12/#18, 07c #30, 08a socket tiers and directory policy (§13.6 too), 09, 10a owner methods.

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
