# M1 core slice: handoff

**State (2026-12-06):** unit 01 is **done**: commits `a9e51b7`..the commit that adds `reviews/01-sol.md`, base `6b9cc02`. The workspace builds, `bkbus-json` is complete, and the JSON vectors are frozen. Sol reviewed it in four rounds (`reviews/01-sol.md`). It found nothing wrong in the scanner or the canonicalizer; the fixes were spec wording and vectors. The plan revision for Sol's plan round 2 (`reviews/plan-sol-round2.md`) runs in a parallel session and has not landed yet.

## Unit 01: what later units must know

- **Amendments 0005 and 0006 landed.** Every JSON text is nested at most 128 levels (`MAX_DEPTH`). A KV value is capped at 64 levels on its own (`MAX_KV_DEPTH`, checked with `bkbus_json::depth`), and a deeper write is `invalid-payload`. A `compareAndSet` whose request is valid but whose `expected.value` is deeper than 64 returns `ok: false`. Number tokens are rounded to binary64 before the range checks. base64 decoding accepts only the canonical form. B.4's `invalid-payload` row covers profile and nesting violations.
- **Handed to the plan-revision session** (confirm it landed before 02): `MAX_KV_DEPTH`/`depth()` in 00's `bkbus-json` block; KV depth checks on every write path (05a/07b host calls, 08a API) with 64/65 and deep-`expected` tests; 00's vector-format sentence (decoding the file leaves the backslash escape in `text`); 11 gets the `noncharacter` error kind and canonical-base64 SDK tests; a spec-gaps row for how hashes are written as text in JSON (the plan uses 64 lowercase hex).
- **Deviations from 01's text:** `ulid` 3 has `Ulid::generate()`, not `Ulid::new()`. `JsonError` and `JsonErrorKind` also derive `Clone, PartialEq, Eq`. `Hash::from_str` fails with `HashParseError`. The vector files carry extra cases beyond the minimum set, which Sol checked.
- **Editing the vectors:** the tool layer that writes files can turn a `\uXXXX` escape into its character. Write escapes from code (`chr(92) + "u..."`), then check the decoded code points. `cargo xtask vectors` guards only profile validity, not intent.

## Next session: unit 02 (after the plan revision lands)

1. Read the index, `00-architecture.md`, `02-schema.md`, and this file.
2. Task 0 is amendment 0004, which Sol reviews before any hash vector is frozen. 05a Task 1 (`bkbus-types`) is small and comes before 03.
3. Follow the same loop as 01: one commit per task, the acceptance commands, a Sol review in the background, `reviews/02-sol.md`, update this file, push.

Next after 01 and the plan-revision session: unit 02 starts with amendment 0004 (Task 0), Sol-reviewed before any hash vector is frozen. 05a Task 1 (`bkbus-types`) is small and should come before 03.

## Open items from Sol round 2 (`reviews/plan-sol-round2.md`)

Sol's verdict: 01 can start (its finding #1 is fixed in this commit); every other unit needs changes before its own session. Round-2 findings 2–25 are open (19 high), mostly seams between units revised in parallel. **Before unit 02 starts, run a plan-revision session** (it can run in parallel with 01, since it doesn't touch 01): verify each finding, fix 00 first (one owner type set for `DevDecision`/`ShownHashes` in `bkbus-proto`, one part order, a committed `CommandOutcome` that carries a public error, the trace codec signatures, the wake-key journal, the socket directory policy), then the units, record dispositions in `reviews/plan-sol-round2-disposition.md`, and have Sol re-review the delta. Verified by Claude: #1, #6, #8, #10.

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
