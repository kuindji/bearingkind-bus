# Round 1, Neon: disposition

All 21 findings were checked against Draft 0.3 and accepted. Notes:

- **1 (shared workers).** One worker process per grantee (§9.2).
- **2 (pair vs bundle).** `pair` now carries identity and launch target only; manifest and bundle come with `register` (§5.1, Appendix B.2).
- **3 (Ed25519 on Apple).** Component and node keys are ECDSA P-256; bridge signatures use ES256 (§5.1, §13.3, §14.2).
- **4 (auto-rebind).** Unverified participants need owner confirmation for every code update; verified ones auto-rebind only `observe`/`respond`/`trigger`/`notify` (§9.5).
- **6 (warm state).** Fresh JS context per invocation (§9.2).
- **7 (MAS verification).** Stated explicitly: MAS apps are unverified in v1 (§5.2), listed as open question 11. The bus is not App-Sandboxed (§13.5). Installation chosen by the owner via Launch Services at pairing (§10.2).
- **10 (schema subsumption).** Contracts compare by hash only; carryover requires identical policy (§6.5, §10.1).
- **13 (Snap, polkit).** Snap deferred; owner CLI changes need interactive terminal confirmation, OS auth where available (§13.2).
- **14 (branching traces).** Trace `generation`, rotated by notification actions; repetition counted per generation (§12).
