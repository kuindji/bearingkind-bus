# Round 6, Neon: disposition

Reviewed Draft 1.9 in two parts (the full spec exceeds the Neon CLI's prompt limit). Part 1: 16 findings, 15 accepted and 1 declined. Part 2: 16 findings, all accepted, 3 in part. Result: Draft 2.0. This was the last round.

## Part 1 (§1–§12)

- **1 (action records vs wakes that fail later; key schemes).** Accepted. An action record stays open until the handler and every wake it started reach a final state, and it records each wake's outcome. One key scheme: the execution ID is reused by every run. A wake that failed explicitly releases its key, so a rerun repeats only the failed work (§10.2, §10.4).
- **2 (Flatpak identity by copied `.flatpak-info`).** Accepted. The peer is bound to the instance's `child-pid` (process ancestry, mount namespace where readable), and metadata is read from the instance record, which also covers non-dumpable apps. M3 confirms the binding (§5.2).
- **3 (`wakeableBy` in the policy check and contract).** Accepted. `wakeableBy` is checked in §11.4 and §11.5 step 6 on every call and recorded in `entryContract`.
- **4 (`fields` and carry-over, grant keying).** Accepted. Carry-over and the view-hash exception use the effective field set. There is one grant per (capability, topic, view) with the approved union of fields, and decline memory includes the sorted fields (§6.5).
- **5 (native QuickJS by default).** Declined. Raised for the third time (r4, r5, r6). Native QuickJS stays the defined M1 fallback if the latency budget is missed; making it the default would drop the Wasm layer around the JavaScript engine before any measurement. The owner may decide otherwise.
- **6 (entry versions too strict, versions on calls).** Accepted. As for topics, a request stays eligible for re-approval while the entry schema hash matches a listed version, and only a schema change needs a code revision. Grants record the entry version, and `wake` over the API may name `entryVersion` (`schema-version-conflict` on mismatch) (§10.1, B.2).
- **7 (unbound-window fallback contradiction).** Accepted. Owner-initiated pairing in an unbound window needs no `busProof`; only URL-initiated pairing does (§5.1).
- **8 (sandboxed apps switching to host launch targets).** Accepted. The bundle-ID rule is scoped to application-bundle targets, and installation-bound or sandboxed apps cannot declare `command`/`launchdLabel` (§10.1).
- **9 (pending subscriptions, automation proposals).** Accepted. Capability is derived when the topic appears, and one-listener collisions become inactive. Automation proposals naming a missing or forbidden topic or entry are rejected at once (§11.3).
- **10 (missing installations vs status changes; cache claim).** Accepted. Missing or moved means unavailable. A status change happens only for a different identity or lost properties. The cache claim is corrected: it detects updates, not tampering, and full checks precede launches (§5.2).
- **11 (pairing order signals, launch challenge connection).** Accepted. `pairReveal` returns `challengeRequired`, and `launchChallengePending` names the connection before the URL is opened (§5.1, §10.1, B.3).
- **12 (hash key syntax, recursive keywords).** Accepted. The key is `<bundle URI>#<RFC 6901 pointer>`, a root `$ref` is resolved before hashing, and the input-consuming keywords now include `additionalProperties`, `patternProperties` and `contains` (§6.4, §6.5).
- **13 (worker ceiling after updates, container leftovers).** Accepted. A new version gets a fresh worker while the old one drains. Workers create no files, and the container is cleaned on every worker exit (§9.2).
- **14 (rollback of entries and versions after rollback).** Accepted (§5.4).
- **15 (retries on permanent refusals).** Accepted. Only transient downstream refusals are retried (§8.2).
- **16 (runtime edge cases).** Accepted: WASI clocks and randomness work during handler discovery, rules for non-async handlers, unhandled rejections and nested or conflicting `REMOVE`, and inbox error text capped and sanitized.

## Part 2 (§13 to the end, appendices)

- **1 (Flatpak escape permissions).** Accepted. Session or system bus, the Flatpak, systemd, secrets and KWallet services, the owner-socket directory, and X11 on X11 all count as unconfined (§13.5).
- **2 (paths over the agent socket).** Accepted. `bkbus` sends file contents, never paths, and the agent socket is allowlisted (§13.6).
- **3 (authentication for content reads and destructive approvals).** Accepted. Both need widening-level authentication; on Wayland without polkit, content reads over the CLI are refused (§13.2).
- **4 (entry version plumbing).** Accepted, together with part 1 #6.
- **5 (validation billed to listeners' CPU).** Accepted. There is a separate per-caller budget of evaluation steps (default 2 000 000 per 10 s, set from M1) (§13.7).
- **6 (grant/pending fields, `retry` placement).** Accepted in part. `Pending` gains `fields` and `band`, `viewFields` is defined as the approved field set, and `retry` is per listener. `band` stays out of `Grant`: placements are stored apart from grants by design (§8.1).
- **7 (keychain access groups, TypeScript key store).** Accepted. Data Protection keychain with the embedded profile; shared-runtime TypeScript uses `0600` files (§13.5, §13.9).
- **8 (unpaired connections holding slots).** Accepted in part. The 5-minute pairing expiry already bounds each connection, and with 20 URL windows per hour no program can hold all slots. `paired` now states the in-place upgrade or close.
- **9 (catalogue and dry-run gaps).** Accepted. Wake schemas use `{root, resources}`, automation topics are normalized and dispatch-only, dry runs report `policy-forbids` and include the draft's own topics, and `--replaces <id>=<hash>`.
- **10 (owner socket, formats).** Accepted in part. Paths, framing (JSON-RPC over WebSocket on a Unix socket, UID check, no TLS), `AutomationStatus`, `CheckResult`, `ProposeResult` and `guide` content are defined. Export uses the files on disk and needs no schema.
- **11 (integer rule).** Accepted. The rule is now lexical, and SDKs need a strict scanner.
- **12 (late ack after cancel).** Accepted. Returns `{}` as a no-op.
- **13 (`bkbus-client` milestone and registration).** Accepted. It belongs to M2 with pair/register/join commands; macOS storage encryption and the login item are in M1.
- **14 (discovery fallbacks).** Accepted. SDKs always offer the manual port and the unbound window.
- **15 (bridge request comments, import view).** Accepted.
- **16 (JavaScript runtime internals).** Accepted. D.3 describes the bus-internal load interface.
