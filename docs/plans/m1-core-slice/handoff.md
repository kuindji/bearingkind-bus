# M1 core slice: handoff

**State (2026-12-06):** the plan was revised for Sol's round 1 (25 findings, all accepted; `reviews/plan-sol-round1-disposition.md`) and re-reviewed by Sol (`reviews/plan-sol-round2.md`: 25 new findings, 19 high, see below). **No code exists yet.** The revision split four sections into units: 05a/05b, 07a/07b/07c, 08a/08b, 10a/10b. The index lists 17 units with their dependencies.

## Next session: implement unit 01

1. Read the index (`../m1-core-slice.md`), `00-architecture.md` in full, and `01-json.md`. You don't need the other units.
2. Note the base commit (`git rev-parse HEAD`) for the review diff.
3. Implement Tasks 1–4 of 01 in order (Task 2 starts with amendment 0005, the JSON nesting limit), one commit per task (`01: <what>`). Every commit builds: declare a module only in the commit that creates its file. The vector files are a frozen contract shared with the TS SDK (unit 11). Escape cases must contain literal backslash escapes in the text under test, and the depth and byte cases are committed literally.
4. Run the acceptance commands at the bottom of 01, then the Sol review there (in the background, `-m gpt-6.2-sol`). Record dispositions in `reviews/01-sol.md`.
5. Update this file in the unit's last commit (at most 40 lines): units done with their commit range, anything a later unit must know, open problems. Then push.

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
