# Round 5, Fable: disposition

Reviewed Draft 1.4. 16 findings: 13 accepted, 3 accepted in part. Result: Draft 1.5.

- **1 (fake bus at first pairing).** Accepted. Before pairing over TCP, the SDK resolves the `bearingkind-bus://` handler, checks it against the bus's code requirement, and opens the enroll URL with a nonce in that installation. `pair` must return `busProof = HMAC(nonce, "bus" ‖ E ‖ busPublicKey)`. Components that cannot open URLs rely on the owner, and the Owner UI says so. M1 covers a sandboxed Store build (§5.1).
- **2 (version bumps stop automations).** Accepted. A subscription stays active while its view schema hash is unchanged. One notification lists the stopped automations, and the re-approval screen can extend `schemaVersions`. This also overrides part of round-4 Neon #19: topic `doc` stays immutable per version, but `docHash` no longer suspends grants, because a typo fix would otherwise cost the owner a round of re-approvals.
- **3 (refused calls tripping the breaker).** Accepted. An uncaught refusal of the listener's own call is "refused downstream": it is counted and shown, but does not count towards the breaker. Failed hosted actions can be re-run from the inbox (§8.6, §10.4).
- **4 (worker memory model).** Accepted. Reservations are sized by the slots a grantee can actually use (a dispatch-only automation: 44 MiB plus code). The total is 2 GiB and is the only worker limit; the 32-worker cap was removed. Dry runs have their own 512 MiB budget, and M1 measures delivering one event to 50 automations from cold.
- **5 (catalogue and dry-run formats).** Accepted. New Appendix E defines `Catalogue`, `DryRunInput` and `DryRunResult`. `bkbus automation check`, `automation status` and `guide` were added, inactive participants are listed and flagged, and the approval screen shows the proposing process as a hint.
- **6 (wake shares).** Accepted. `n` counts only grantees, and each grant records `wakeLimitPerHour`, shown on the row. New grants that lower existing shares show the new numbers, and §17.4's wording was corrected.
- **7 (revision pending).** Accepted. The approved version keeps running, and KV and placements are kept.
- **8 (rate-limit algorithm).** Accepted. Token buckets with a burst of 10 s, and `retryAfterMs` in `error.data`.
- **9 (wake idempotency, trace field).** Accepted. `idempotencyKey` on wakes, with a default for hosted listeners (event ID + listener + call ordinal) and a 24 h de-duplication window. §10.2 now matches B.3 (`traceToken`).
- **10 (grant expiry).** Accepted. The owner may set an expiry per row, expiry acts as revocation, and upcoming expiries are listed.
- **11 (milestones, App Review).** Accepted in part. The M2 CLI items are named exactly, token-based joins moved to M2, and App Review is a new §19 item with the test app submitted at the start of M1. Components and the Rust fixture stay in M1, because language neutrality is an owner requirement.
- **12 (token vs `hop-limit`).** Accepted. The sentence was reworded, and SDKs report `hop-limit` distinctly.
- **13 (automation names).** Accepted. Uniqueness and confusable rules cover automations too.
- **14 (`examples` and hashes).** Accepted in part. Examples may change with any manifest version, never affect grants, and changes are audited. They are not made immutable per version.
- **15 (`busctl` name clash).** Accepted. Renamed to `bkbus` (working name).
- **16 (removing an optional pipe field).** Accepted. `patch` now has `set` and `remove`; the JavaScript binding uses `ctx.REMOVE` and the connected `reply` gains `remove`.
