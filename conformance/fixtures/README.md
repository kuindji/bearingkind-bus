# Shared fixtures

Inputs for the worked examples of the spec (§17.1, §17.4, Appendix C.1), shared by the Rust crates (05a, 07a–c, 09, 10a, 10b) and the TypeScript SDK (11). Unit 03 of the M1 plan created them. Rust code loads them only through `bkbus_manifest::testing::{participant_fixture, automation_fixture}` (feature `testing`); the TypeScript suite applies the bundle rules below. Don't fork copies.

## Bundle rules

These rules are normative for every consumer, Rust and TypeScript.

- **Participant fixture** (`participants/<name>/`): the manifest is `manifest.json`. The bundle is the files under `schemas/`, at paths `schemas/<file>` (recursively). Other files (`expected.json`, `example-*.json`) are not in the bundle.
- **Automation fixture** (`automations/<name>/`): the bundle is every regular file in the directory, recursively, except `expected.json`, `Cargo.toml`, `Cargo.lock`, and anything under `src/` or `target/`. So the bundle of a crate-backed fixture (05a) is `automation.json` plus the built `.wasm`.

## Frozen hashes

`expected.json` holds the hashes, written as 64 lowercase hex characters (amendment 0008):

- participants: `{"bundleHash", "contentHash"}`, where `contentHash = SHA-256(JCS(manifest) ‖ the 32 raw bytes of bundleHash)` (§5.4);
- automations: `{"contentHash"}`, the bundle hash of the automation's files, `automation.json` included (§9.6).

The bundle hash is SHA-256 over JCS of `[[path, lowercase hex SHA-256(file)], …]`, sorted by path in UTF-8 byte order (§9.5).

`hash.py` computes them independently of the Rust code. Run it with `python3 -I`:

- `--self-test`: the empty bundle hash is `sha256(b"[]")`, and the two-file bundle of `bkbus-manifest`'s `bundle_hash_matches_definition` test equals the formula written out.
- `--write`: writes every `expected.json`. Use it only when a fixture input changes on purpose.
- `--check`: recomputes every `expected.json` and checks that the shared schema copies are byte-identical. Exits non-zero on any difference.

Its JCS is Python's `json.dumps` with sorted keys, which equals RFC 8785 only for integers and member names inside the BMP, so it refuses any fixture JSON with a float, an integer outside ±(2^53 − 1), a member name outside the BMP or a duplicate member name.

If the Rust test `fixture_hashes_frozen` disagrees with these files, one implementation is wrong. Find which side breaks the definition and fix that side; never rewrite `expected.json` from the Rust output.

Automations whose module is a `.wasm` file, or whose directory holds a `Cargo.toml`, have no `expected.json`: their bundle holds a built file whose bytes depend on the toolchain.

## Participants

| Fixture | Stands for | Source |
|---|---|---|
| `tasktray` | TaskTray, Appendix C.1 **verbatim**, including `launch` (accepted inertly in the slice). `schemas/task.json` is a byte copy of `../vectors/schema/c1/task.json`; `schemas/task-status.json` is C.1's second file. | Appendix C.1, §17.1 |
| `tasktray-create` | TaskTray `2.4.0`: C.1 plus the wake entry `task.create` (`{ title ≤ 500, notes? ≤ 20 000 }`, `maxPerHour: 30`, `activates: false`, version 1, one example). Byte-identical schema copies. | §17.4 step 1 |
| `gmailtray` | GmailTray `1.0.0`: dispatch topic `mail.received` v1 with view `headers` and `grantableViews: { observe: ["headers", "full"] }`, two examples (one from `lupe@example.com` with `domainAuth: "pass"`). | §17.1 |
| `gmailtray-starred` | GmailTray `1.1.0`: `mail.received` plus `mail.starred` (view `headers` = `threadId`, `subject`, `fromAddress`; two examples). `example-1.json` and `example-2.json` are `DryRunInput` files holding the same two payloads. | §17.4 steps 1 and 3 |
| `taskflow` | Taskflow (`dev.taskflow`) `1.0.0`: wake entry `agent.run` v1 (`{ project, prompt, label }`, `maxPerHour: 20`, `activates: false`, `wakeableBy: "automations"`), schema `{ "$ref": "/schemas/agent.run.json" }` as in §10.1. | §10.1, §17.1 |

The spec fixes the C.1 content and the shape of the others; the rest (field lengths, descriptions, example values, the `task.create` schema) is chosen here.

## Automations

| Fixture | Stands for | Source |
|---|---|---|
| `lupe-mail-js` | `lupe-mail` (ID `lupe-mail`), the JavaScript version. | §17.1 verbatim |
| `lupe-mail-rust` | `lupe-mail` with `"module": "lupe_mail.wasm"`. Same ID as `lupe-mail-js`, so a test never loads both into one node. Unit 05a owns the crate and `cargo xtask fixtures`, which builds `lupe_mail.wasm` here (gitignored). No `expected.json`. | §17.1 (Rust version) |
| `agent-tasks` | Tasks tagged `agent` start an agent. | §17.1 verbatim |
| `review-ready` | Notify, then wake `task.update` from the notification action. | §17.1 verbatim |
| `starred-to-task` | Starred mail becomes a task. | §17.4 verbatim |
| `starred-to-task-probe` | `starred-to-task` under the ID `starred-to-task-probe`, whose wake sets `notes` to `Object.keys(event.payload).sort().join(",")`, to show the field projection (§7.2). Its `name` gains " (field probe)", because automation names must be unique after confusable folding (§5.3) and 10a proposes both in one group. | §17.4, changed |
| `spin` | A dispatch handler on `mail.starred` that never returns (`for (;;) {}`), for timeout tests. | none |

In the verbatim fixtures only the `// automation.json` and `// index.js` comment lines of the spec's code blocks are dropped (and §17.4's list indentation). `noop-dispatch-rust` and `probe-rust` are entirely 05a's.
