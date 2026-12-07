# Regex dialect vectors

Spec §6.4, the `pattern` bullet, as amended by `docs/amendments/0004-schema-hashing-and-keywords.md` and `0007-validation-work-bounds.md`.

- `cases.json`: `cases` lists patterns that register, each with strings it must match (`match`) and strings it must not (`noMatch`), applied as `{ "pattern": … }` to a string instance. `rejected` lists patterns registration must reject. Each entry has a `note`.
- The first four cases pin Unicode 16.0.0 for `\p{…}`, case folding and capture names. U+1C89 CYRILLIC CAPITAL LETTER TJE was added in 16.0, so an engine with older tables fails them (RE2's checked-in tables do).
- The next four pin what the categories and folding mean: `C` is `Cc`, `Cf`, `Co` and `Cs` as in RE2, so unassigned U+0378 is outside `\p{C}`; `(?i)` folds `\w` to match U+212A KELVIN SIGN, while `\b` keeps its ASCII test and finds no boundary before it.
- Five entries (three cases, two rejected) pin class weights at the 1 000 limit; one shows that an ASCII range counts as one sequence: `\p{L}` weighs 52 and the folded range `(?i)[\x{80}-\x{1E00}]` weighs 2, from their UTF-8 sequence counts.
- The rest are RE2 spellings other linear-time engines read differently: `(?)`, `\<` and `\>`, a repeated assertion, and flag directives next to repetitions.

The Rust test (`crates/bkbus-schema/tests/validate.rs`, `regex_vectors`) reads this file. It changes only with a spec amendment.
