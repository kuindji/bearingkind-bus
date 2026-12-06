# Spec amendments

Draft 2.2 of `docs/spec.md` was frozen as the v1 baseline on 2026-12-06. No more full review rounds are planned.

The spec changes only through amendments. An amendment is a small change tied to a concrete finding from implementation or a prototype, for example a measurement, a platform behaviour or a gap the code ran into. Each one gets a file here, `NNNN-<slug>.md`, with:

- **Finding:** what was observed, and where (spike, test or code path).
- **Change:** the exact spec sections edited.
- **Why:** the reasoning, and the alternatives that were rejected.
- **Review:** who reviewed it. An amendment that touches security (identity, consent, sandboxing, the owner channel) gets a Sol review before it lands.

The spec's status line keeps the Draft 2.2 label and lists applied amendments by number.
