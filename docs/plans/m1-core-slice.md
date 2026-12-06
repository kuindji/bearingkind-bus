# M1 core slice: implementation plan (index)

> **For agentic workers:** this file is only the index. Each unit lives in `docs/plans/m1-core-slice/` and is implemented in its own session. At the start of a session, read `m1-core-slice/handoff.md` (current state), `m1-core-slice/00-architecture.md` (decisions, cross-section interfaces and contracts), and the one unit you are implementing. Read spec passages only where a section points to them. Steps use checkboxes (`- [ ]`).

**Goal:** the headless core of the bus, running end to end on macOS, from a TypeScript participant to a hosted automation to a wake. Participants pair over the Unix socket, register manifests and publish. Automations written in JavaScript or as components are proposed with `bkbus`, dry-run and approved, then run in worker processes on Wasmtime/Pulley and wake participants. The §17.4 path and the §17.1 path (without the macOS Notifier UI and launches) run as fixtures.

**Architecture:** a Rust workspace. The library crates (JSON profile, schemas, manifests, store, runtime, router, API) are composed by the daemon `bkbusd` and the owner CLI `bkbus`. Listener code runs in a separate `bkbus-worker` process per grantee. The macOS app shell (SwiftUI Owner UI) will later embed the same core through a C ABI. That shell, and everything else listed under "Later plans", is out of this slice.

**Spec:** `docs/spec.md`, Draft 2.2 frozen, plus amendments in `docs/amendments/`. Evidence for runtime choices: `docs/spikes/worker-runtime.md`.

**Process:** Claude implements; Sol (gpt-6.2-sol, `codex exec` with `-m gpt-6.2-sol`) reviews each unit's diff before the unit's last commit. Commits carry no Co-Authored-By line. Local builds are signed with the Apple Development identity of team 9SX8S58CA8, by hash `DDB307A988C42AE8C2F53C3E3FFD32E712F68AE5`, never with Developer ID unless a section says so.

## Sections

Each row is one implementation unit and one session. A unit starts only when every unit it depends on is merged, and ends with its own runnable acceptance command (named at the bottom of its file).

| # | Unit | Produces | Depends on |
|---|---|---|---|
| 00 | [Architecture and conventions](m1-core-slice/00-architecture.md) | decisions, layering, ownership, cross-section interfaces and contracts | — |
| 01 | [JSON profile and shared vectors](m1-core-slice/01-json.md) | workspace, `bkbus-json`, JSON vectors | 00 |
| 02 | [Schemas](m1-core-slice/02-schema.md) | amendment 0004, `bkbus-schema`, schema vectors | 01 |
| 03 | [Manifests, bundles and wire types](m1-core-slice/03-manifest.md) | `bkbus-proto`, `bkbus-manifest`, shared fixtures | 01, 02 (its `conformance/vectors/schema/c1/` fixtures), 05a Task 1 (`bkbus-types`) |
| 04 | [Store](m1-core-slice/04-store.md) | `bkbus-store` (every table) | 03 |
| 05a | [Component runtime](m1-core-slice/05a-component-runtime.md) | `bkbus-types`, `wit/`, `bkbus-runtime` (components), fixture components | 01 |
| 05b | [JavaScript runtime](m1-core-slice/05b-js-runtime.md) | `bkbus-jsrt`, JS compile path; design B as a separately gated task | 05a |
| 06 | [Worker process and supervisor](m1-core-slice/06-worker.md) | `bkbus-worker-proto`, `bkbus-worker`, `workers` in `bkbus-core`; the signed-worker measurement that decides A/B | 05a, 05b |
| 07a | [Router: actor and durable consent](m1-core-slice/07a-router-consent.md) | amendments for gaps #12 and #18, actor, snapshot, backend trait, register, automations and proposals, requests, grants, approval binding, `bkbus_proto::owner` dev types, `conformance/fixtures/owner/dev-wire.json` | 03, 04, 06 |
| 07b | [Router: dispatch, invocation and authority](m1-core-slice/07b-router-dispatch.md) | authorization, trace context, `TokenState` and the token-use log, publish, queues, scheduler, invocations, host calls, breaker, KV | 07a |
| 07c | [Router: notifications and trace tokens](m1-core-slice/07c-router-notify.md) | amendment for gap #30, trace-token codec, owner interruptions, notify, inbox, action records and delivery, dry-run judging, `InboxEntry`/`TraceNodeInfo`, router integration | 07b |
| 08a | [Local API: transport](m1-core-slice/08a-api-transport.md) | amendment for gaps #48 and #53, `bkbus_proto::paths`, `conformance/vectors/paths/socket-paths.json`, `bkbus-api`: socket binding, peer admission, TLS, WebSocket, JSON-RPC | 07c |
| 08b | [Local API: pairing, sessions and `bkbusd`](m1-core-slice/08b-pairing-sessions.md) | pairing state machine, session routing and limits, `bkbusd` | 08a |
| 09 | [Wake delivery](m1-core-slice/09-wake.md) | amendment for gaps #19, #55 and #58, wake path in `bkbus-core` and `bkbus-api` | 07c, 08b |
| 10a | [Owner operations](m1-core-slice/10a-owner-ops.md) | owner-channel amendment (gaps #27, #28, #59, #60), `OwnerOps` in `bkbus-core` (catalogue, guide, check, dry run, propose, status, export, disable, pause, `dev_*`), non-dev `bkbus_proto::owner` types | 07c |
| 10b | [Owner socket, CLI and fixture daemon](m1-core-slice/10b-owner-cli.md) | `bkbus-owner`, `bkbus-cli`, `bkbusd-fixture`, owner cases in `socket-paths.json`, release check | 08a (`bkbus_proto::paths`), 08b, 09, 10a |
| 11 | [TypeScript client SDK and end-to-end fixtures](m1-core-slice/11-ts-sdk-e2e.md) | `sdk/typescript`, `conformance/e2e` | 08b, 09, 10b |

05a Task 1 (`bkbus-types`) is small and is done first among 03 and 05a, so 02–04 and 05a–06 can run in parallel after it. 10a can run in parallel with 08a–09.

**Spec gaps:** [m1-core-slice/spec-gaps.md](m1-core-slice/spec-gaps.md) lists every known gap, the section that hits it, the plan's provisional choice, and whether an amendment must be written at the start of that section.

## Later plans (rest of M1, not in this slice)

These come after the slice, each with its own plan: the macOS app shell (SwiftUI Owner UI embedding the core; LocalAuthentication; consent screens bound to displayed hashes, §11.3; replaces the fixture daemon's dev approval path), the Notifier with action records and failed actions (§10.4), launch-target approval and held-wake launching with NSWorkspace (§10.2; the slice stores `launch` inertly), loopback TCP enrollment windows, bus proof and installation binding with verified attributes (§5.1, §5.2), storage encryption and integrity with the Data Protection keychain, the persistent compiled-code cache with its integrity key (§9.2), and the login item (§13.5), worker sandbox packaging and the §9.2 acceptance test including the Data Protection keychain test and the packaged execution probe of amendment 0002, the M1 measurements on the slowest supported hardware, the Swift client SDK, the remaining limits and node budgets of §13.7, audit-log retention, the failed-action UI and rerun command (§10.4), and trace-key rotation (M2). Linux packaging is M3; placement machinery is M4/M5.
