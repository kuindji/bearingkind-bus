# Round 2, Fable: disposition

All 24 findings were checked against Draft 0.4 and accepted. Notes:

- **1, 2 (pairing).** Confirmed both. Pairing now uses commit-then-reveal nonces mixed into the code with the TLS exporter and both keys, and the owner confirms on both sides before the component pins the bus key (§5.1, §13.3). Numeric comparison was kept rather than a PAKE, since it needs no typing.
- **3 (code updates).** Accepted the argument that grants belong to the grantee, so confirming each hosted bundle protects nothing the app cannot already do through connected listeners. This reverses Neon round 1 finding 4: new versions activate atomically; only new or wider requests wait (§9.5).
- **11 (milestones).** GmailTray and TaskTray are Swift apps, so a Swift SDK is in M1. Every feature is assigned to a milestone; collect and pipe examples added (§17.2, §17.3, §20).
- **Unverified restriction lifted.** With two-sided pairing binding identity to approved keys, verification only adds vendor provenance. Unverified participants may hold `transform`/`export` with a stronger warning (§5.2). This reverses Fable round 1 finding 9's restriction.
- **5 (repetition).** Counted along the causal chain, carried in the trace context and token (§12.1, §12.3).
- **7 (owner channel).** The bus, not the CLI, checks owner presence: proposals approved in the Owner UI on GUI nodes, owner passphrase on headless nodes (§13.2).
- **8 (macOS worker).** Deny-default `sandbox_init` profile instead of App Sandbox alone (§9.2), with the deprecation tracked in §19.
