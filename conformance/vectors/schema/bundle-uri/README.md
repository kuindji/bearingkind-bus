# `bundle:` URI schema hash fixture

Spec §6.4 "Resource URIs" and §6.5 "Schema hashes", as amended by `docs/amendments/0004-schema-hashing-and-keywords.md`.

- `resources.json`: the inputs. `resources` maps each `bundle:` URI, written raw as `ResourceMap::insert` takes it, to its schema. `cases` lists each root and its kind (`payload`, `result` or `wake`). `viewCases` holds the view cases.
- `expected.json`: the expected hashes, each 64 lowercase hex characters. For every case this is the whole-schema `hash` and one hash per top-level field (`fields`), and for every view case its key and hash.
- `compute.py`: an independent implementation in Python, using the standard library only. It has its own reference resolver, key encoding, schema-position walk, closure and ordering. `python3 -I compute.py` writes `expected.json`, and `--check` recomputes it and compares. It also asserts the readings amendment 0004 separates:
  - the root-first and fully sorted arrays differ for `t`'s field `tags`;
  - `pa` and `pb` are equal under the fully sorted reading;
  - `pa` and `pb` differ under root-first.

The Rust tests (`crates/bkbus-schema/tests/hashes.rs`, `views.rs`) read the same files, and both implementations agreed when the hashes were frozen. From now on the files change only with a spec amendment.
