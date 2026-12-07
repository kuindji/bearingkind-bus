# Appendix C.1 schema fixtures

- `task.json`: Appendix C.1's `schemas/task.json`, verbatim (the `// schemas/task.json` comment line dropped). Section 03's C.1 participant fixture holds a byte-identical copy, and a 03 test asserts that the two are equal.
- `task.update.json`: the `schema` value of C.1's `task.update` wake entry, verbatim.
- `payloads.json`: two `task.created` payloads valid against `task.json` (`with-notes` has all six fields, `minimal` the five required ones), each with its `summary`: the payload restricted to `summaryFields`, the fields of C.1's `summary` view.

These files change only when Appendix C.1 changes.
