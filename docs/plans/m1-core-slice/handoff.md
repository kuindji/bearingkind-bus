# M1 core slice: handoff

**State (2026-12-06):** the plan has been drafted (00–11 plus `spec-gaps.md`) and reviewed once by Sol (`reviews/plan-sol-round1.md`: 25 findings, 11 high). **No code exists yet.** The spike has been checked against three claims (#1, #16, #23) and all three held. Every finding is accepted unless a decision below says otherwise.

## Next session: revise the plan (no code)

1. Read 00, the index, this file and `reviews/plan-sol-round1.md`. Then read the sections as each finding requires.
2. Fix 00 and the index first: crate layering (#15: shared wire data in a dependency-free lower crate), file and table ownership, exact shared signatures, the 08/09 contracts, and the section split below.
3. Fix 01 next (#23: the `.cargo/config.toml` alias for `xtask`, modules declared only as their files land, parser tests split from canonical tests, vector inputs with literal escape sequences, the shared byte and depth cases, seeding this file). Section 01 may start as soon as that's done.
4. Then work through the findings section by section. Record each disposition (fixed, declined with reason) in `reviews/plan-sol-round1-disposition.md`.
5. Have Sol re-review the delta (`git diff <this commit>..HEAD -- docs/plans`) in prompted mode with `-m gpt-6.2-sol`. Stop after that round unless it finds something high.

## Decisions already made on the findings (Claude, 2026-12-06)

- **#5 dev approval.** A separate fixture daemon binary `bkbusd-fixture` (or a feature only that binary enables) carries `dev-approval`. Production `bkbusd` must fail to compile if the feature is on (`compile_error!`). The release check runs against production `bkbusd` with a raw owner-socket client: every `dev.*` method is absent, and a pending approval stays unchanged. `dev.inbox` exposes payload-like data and exists only in the fixture build.
- **#1 approval binding.** `dev_decide` takes the `shown_hashes` the client received. The grant-writing transaction recomputes and compares them; a mismatch refreshes the row, and for an automation group it leaves the whole group inactive.
- **#16 C.1 `launch`.** In the slice a manifest's `launch` is accepted inertly: it is stored as an unapproved target, and wakes behave as if there is no launch target. C.1 stays verbatim and registers.
- **#7 cache.** The compiled-code cache is in memory only in the slice. Persistence and the integrity key come with the storage plan.
- **#25 split.** 05 → 05a (component runtime) and 05b (JS runtime; snapshot rekeying as a separately gated task). 07 → 07a (actor and durable consent), 07b (dispatch, invocation and authority), 07c (notifications and trace). 10 → 10a (owner operations) and 10b (transport and CLI). Each unit needs its own runnable acceptance command.
- **#19 schema hashing.** Amendment 0004 (§6.5 hash array order, unknown keywords, view-schema identity, wake-entry root rule) is written and Sol-reviewed at the start of section 02, before any vector is frozen. Include a fixture where root-first and fully sorted ordering give different hashes. Fix `multipleOf` to use decimal semantics.
- **#20 `dev.*` names** stay in the fixture contract and are never added to Appendix E.
- **#13 A/B decision** for JS pre-initialization is made from the signed-worker measurement in 06, not from spike timings.

## Process reminders

Claude implements and Sol reviews. Sign local builds with the Apple Development identity of team 9SX8S58CA8, by hash `DDB307A988C42AE8C2F53C3E3FFD32E712F68AE5`. Never run keychain probes from a terminal. Commits carry no Co-Authored-By line.
