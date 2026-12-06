# M1 core slice: implementation plan (index)

> **For agentic workers:** this file is only the index. Each section lives in `docs/plans/m1-core-slice/` and is implemented in its own session. At the start of a session, read `m1-core-slice/handoff.md` (current state), `m1-core-slice/00-architecture.md` (decisions and cross-section interfaces), and the one section you are implementing. Read spec passages only where a section points to them. Steps use checkboxes (`- [ ]`).

**Goal:** the headless core of the bus, running end to end on macOS, from a TypeScript participant to a hosted automation to a wake. Participants pair over the Unix socket, register manifests and publish. Automations written in JavaScript or as components are proposed with `bkbus`, dry-run and approved, then run in worker processes on Wasmtime/Pulley and wake participants. The §17.4 path and the §17.1 path (without the macOS Notifier UI and launches) run as fixtures.

**Architecture:** a Rust workspace. The library crates (JSON profile, schemas, manifests, store, runtime, router, API) are composed by the daemon `bkbusd` and the owner CLI `bkbus`. Listener code runs in a separate `bkbus-worker` process per grantee. The macOS app shell (SwiftUI Owner UI) will later embed the same core through a C ABI. That shell, and everything else listed under "Later plans", is out of this slice.

**Spec:** `docs/spec.md`, Draft 2.2 frozen, plus amendments in `docs/amendments/`. Evidence for runtime choices: `docs/spikes/worker-runtime.md`.

**Process:** Claude implements; Sol (gpt-6.2-sol, `codex exec` with `-m gpt-6.2-sol`) reviews each section's diff before the section's last commit. Commits carry no Co-Authored-By line. Local builds are signed with the Apple Development identity of team 9SX8S58CA8, by hash `DDB307A988C42AE8C2F53C3E3FFD32E712F68AE5`, never with Developer ID unless a section says so.

## Sections

| # | Section | Produces | Depends on |
|---|---|---|---|
| 00 | [Architecture and conventions](m1-core-slice/00-architecture.md) | decisions, workspace layout, cross-section interfaces | — |
| 01 | [JSON profile and shared vectors](m1-core-slice/01-json.md) | `bkbus-json` | 00 |
| 02 | [Schemas](m1-core-slice/02-schema.md) | `bkbus-schema` | 01 |
| 03 | [Manifests, bundles and wire types](m1-core-slice/03-manifest.md) | `bkbus-proto`, `bkbus-manifest` | 01, 02 |
| 04 | [Store](m1-core-slice/04-store.md) | `bkbus-store` | 03 |
| 05 | [Listener runtime and JS runtime component](m1-core-slice/05-runtime.md) | `wit/`, `bkbus-jsrt`, `bkbus-runtime` | 01 |
| 06 | [Worker process and supervisor](m1-core-slice/06-worker.md) | `bkbus-worker-proto`, `bkbus-worker`, supervisor in `bkbus-core` | 05 |
| 07 | [Router: registration, consent, dispatch](m1-core-slice/07-router.md) | `bkbus-core` | 03, 04, 06 |
| 08 | [Local API: transport, handshake, pairing](m1-core-slice/08-api.md) | `bkbus-api`, `bkbusd` | 07 |
| 09 | [Wake delivery](m1-core-slice/09-wake.md) | wake path in `bkbus-core` and `bkbus-api` | 07, 08 |
| 10 | [Owner socket and `bkbus` CLI](m1-core-slice/10-owner-cli.md) | `bkbus-owner`, `bkbus-cli` | 07 |
| 11 | [TypeScript client SDK and end-to-end fixtures](m1-core-slice/11-ts-sdk-e2e.md) | `sdk/typescript`, `conformance/e2e` | 08, 09, 10 |

Sections 05 and 06 can run in parallel with 02–04, and 10 in parallel with 08–09.

**Spec gaps:** [m1-core-slice/spec-gaps.md](m1-core-slice/spec-gaps.md) lists every known gap, the section that hits it, the plan's provisional choice, and whether an amendment must be written at the start of that section.

## Later plans (rest of M1, not in this slice)

These come after the slice, each with its own plan: the macOS app shell (SwiftUI Owner UI embedding the core; LocalAuthentication; consent screens bound to displayed hashes, §11.3; replaces the dev approval path), the Notifier with action records and failed actions (§10.4), launch targets and held-wake launching with NSWorkspace (§10.2), loopback TCP enrollment windows, bus proof and installation binding with verified attributes (§5.1, §5.2), storage encryption and integrity with the Data Protection keychain, and the login item (§13.5), worker sandbox packaging and the §9.2 acceptance test including the Data Protection keychain test, the M1 measurements on the slowest supported hardware, the Swift client SDK, the remaining limits and node budgets of §13.7, and audit-log retention.
