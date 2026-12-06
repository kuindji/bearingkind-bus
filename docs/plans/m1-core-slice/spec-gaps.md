# M1 core slice: spec gaps

Gaps between Draft 2.2 (plus amendments) and what the slice needs, collected from the section briefs. Each row names the section whose code first hits the gap, the choice the plan makes for now, and whether an amendment must land first.

**Amendment needed** means: at the start of that section, before its code, write the amendment proposal (`docs/amendments/README.md`) using the provisional choice as the draft. Sol reviews it together with the section. **Implementation choice** means the choice doesn't change what the spec promises participants or the owner. It is recorded here and in the section, and needs no amendment.

| # | Gap | Section | Provisional choice | Status |
|---|---|---|---|---|
| 1 | §6.5 hash array order: the sentence can be read two ways | 02 | Every (key, subschema) pair, the hashed subschema's own included, is sorted by key, and that one sorted array is hashed. The fixture freezes this reading. | amendment needed |
| 2 | Unknown schema keywords: the spec doesn't say what happens to them | 02 | Rejected at registration (`SchemaError::UnknownKeyword`). Allowed: the 2020-12 validation and applicator vocabularies minus the unsupported list, plus the annotations listed in 02. | amendment needed |
| 3 | View-schema hash key | 02 | A derived view is hashed under the key `<root uri>#`; referenced subschemas keep their keys. A view whose field references the root (`"#"`) is rejected (`ViewRefsRoot`). | amendment needed |
| 4 | Wake-entry root rule: the topic-root rule (field `description`s) would reject Appendix C.1's own `task.update` | 02 | `RootKind::WakeEntry` is exempt, like `Result`. | amendment needed |
| 5 | Participant manifests with `listeners` | 03 | Rejected in the slice with `invalid-manifest` ("hosted participant listeners arrive in M2"), per §20's M1 scope. | implementation choice, recorded |
| 6 | Policy keys that don't apply to the topic's mode | 03 | `invalid-manifest`. | implementation choice, recorded |
| 7 | Over-long display strings in manifests | 03 | Rejected (`invalid-manifest`), not cut. Only notification texts are cut. | implementation choice, recorded |
| 8 | Entry `doc` hash input | 03 | `sha256(doc as UTF-8 bytes)`. | implementation choice, recorded |
| 9 | Topic contract hash composition | 03 | `canonical_hash({mode, schemaHash, resultSchemaHash or null, views without "full", policy in declared form, doc})`; `examples` excluded. | implementation choice, recorded |
| 10 | Bundle files ending in `.json` | 03 | Must parse as I-JSON (else `invalid-bundle`); inserted into the resource map at `bundle:/<path>`. | implementation choice, recorded |
| 11 | Rollback to a recorded, non-active manifest label | 07 | `invalid-manifest` (rollback is M2). | implementation choice, recorded |
| 12 | When automation code is compiled | 07 | At proposal; a load error rejects the proposal with `invalid-bundle` and the reason. | implementation choice, recorded |
| 13 | How the owner re-enables or resumes | 07, 10 | Only through `dev.resume` (bus, automation, participant, listener) in the slice; the Owner UI plan replaces it. | implementation choice, recorded |
| 14 | Node-wide schema-validation step budget | 07 | Deferred; each instance gets `StepMeter::new(100_000)`. | implementation choice, recorded |
| 15 | Default idempotency keys for `publish` and `notify` | 07 | None; only wakes have default keys. | implementation choice, recorded |
| 16 | Grants on a topic re-declared within 30 days of removal | 07 | Restored only as suspended for owner review, never active. | implementation choice, recorded |
| 17 | Separation of default and explicit idempotency keys | 07, 09 | Default keys are stored as `~<cause>/<listener>/<ordinal>`; explicit keys starting with `~` are refused with `invalid-payload`. | amendment needed |
| 18 | Persisted rate windows vs the monotonic clock of §8.5 | 07, 09 | Hourly windows that must survive restarts (§10.2 `maxPerHour`, register, proposals, notify) use wall-clock milliseconds in the store; token buckets stay monotonic. | amendment needed |
| 19 | Start of the 60 s re-offer window after a connection drop | 09 | Measured from acceptance. | amendment needed |
| 20 | Compiled-code cache integrity | 06 | Cache files are not authenticated in the slice; the storage plan closes this. | implementation choice, recorded |
| 21 | Worker memory reservation accounting | 06 | None in the slice; only the per-worker ceiling is sampled. | implementation choice, recorded |
| 22 | Cleanup of worker sandbox containers when a grantee is forgotten | 06 | Not done in the slice; the worker packaging plan decides. | implementation choice, recorded |
| 23 | Conformance hooks for amendment 0001 seeds | 05 | A test-only `selftest` world with a `selftest-seeds` export, compiled only with the `selftest` feature; never in a release artifact. | implementation choice, recorded |
| 24 | `pairReveal` timeout on the Unix socket | 08 | 10 s, armed at TLS completion. | implementation choice, recorded |
| 25 | M2 methods reached in the slice | 08 | Answered with `not-permitted`. | implementation choice, recorded |
| 26 | Error code for "needs owner presence" | 10 | `not-permitted` with `data.reason = "owner-presence-required"`. | amendment needed |
| 27 | `bkbus catalogue --summary` format | 10 | `CatalogueSummary` as defined in 10. | amendment needed |
| 28 | Owner-socket method names (Appendix E has none) | 10 | The names in 10's method table, including `dev.*` for the slice only. | amendment needed |
| 29 | Export of an ID with no approved version | 10 | `unknown-entry`, the closest B.4 code. | implementation choice, recorded |
| 30 | "Within limits" in dry-run judging | 07, 10 | Static limits only (sizes, schema, notification limits), not rate windows. | implementation choice, recorded |
| 31 | The guide's list of "limits that apply to automations" | 10 | The enumerated list chosen in 10. | implementation choice, recorded |
| 32 | Reading traces in the slice | 07, 10, 11 | Through `dev.trace`, which accepts a trace ID or any node ID in it. | implementation choice, recorded |
| 33 | The §17.1 CLI step without a join path | 11 | A stand-in child process that receives `BUS_TRACE_TOKEN`. | implementation choice, recorded |
| 34 | How the TS SDK binds topics to schema versions (§13.9) | 11 | An explicit `bindTopics` map; generated types come in a later SDK plan. | implementation choice, recorded |
| 35 | The failed-action case of §10.4 | 07, 11 | The slice marks the inbox entry `failed-action` and does not surface it further; the Notifier plan completes it. | implementation choice, recorded |
