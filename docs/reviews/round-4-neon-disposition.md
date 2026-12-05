# Round 4, Neon: disposition

Reviewed Draft 1.3. Of 22 findings, 21 were accepted (some in part) and 1 rejected. Neon said its input stopped after Appendix D.1, but the prompt file held the whole spec through the end marker, so it probably just read the tail lightly. Result: Draft 1.4, which also adds the owner's request below.

- **1 (carry-over of suspended grants, return view, narrowed subscriptions).** Accepted. Only unsuspended grants carry over, and suspended ones stay suspended across versions and rollbacks. Pipe `trigger` grants compare return-view fields, not the view name. A `full` grant counts as used by a narrower subscription, so installation does not revoke it.
- **2 (memory reservations shrinking under a busy worker).** Accepted. A worker now reserves its ceiling (base + compiled code + 20 MiB per grantee slot) at start and releases it only at exit. Compile workers are limited to 1 per grantee. Without a delegated cgroup memory controller, the bus samples RSS instead.
- **3 (`allowsRunningApplicationSubstitution` "not documented").** Rejected again. It is declared in `NSWorkspace.h` of the installed SDK 27.2 (line 179), next to `createsNewApplicationInstance`, whose comment refers to it.
- **4 (double interpretation for JavaScript).** Accepted in part. The JavaScript runtime SHOULD be pre-initialized at build time (Wizer-style snapshot). If M1 misses the latency budget, the first fallback to evaluate is native compilation of that one trusted component (§19).
- **5 (trace token size).** Accepted. Chain entries in tokens are 8-byte keyed identifiers, and the hop limit cannot be raised beyond what fits in 4 KiB.
- **6 (restored storage for unverified participants).** Accepted. `hello` reports unpaired until re-pairing. Same-key re-pairing re-binds directly. For new keys, the owner chooses in the Owner UI which waiting participant a pairing replaces.
- **7 (`docsUrl`).** Accepted. `https://` only, at most 2 048 characters.
- **8 (launch target added after pairing).** Accepted. Only the primary component's `pair` may name a launch target. A new or changed macOS target must equal the participant ID and go through installation binding before approval.
- **9 (pairing order, window limits).** Accepted. The message order is fixed, `pairConfirm` waits for the installation choice and the challenge proof, and limits are 1 per key-bound window and 3 per unbound window.
- **10 (breaker reset by reconnecting).** Accepted. Breaker state is kept per (grantee, listener ID) across reconnections.
- **11 (schema base URIs, `$id`).** Accepted. Inline schemas get name-based URIs (`manifest:topic/<name>/schema`, …), and `$id` is not allowed in v1.
- **12 (duplicate subscriptions, listener status).** Accepted. A topic may appear at most once per listener. `ListenerStatus` gains per-subscription `active` and a roll-up rule.
- **13 (concurrent `register`).** Accepted. `register`/`unregister` are serialized per participant, the 60 s compile timer starts when a compile worker is assigned, and `overloaded` is returned if none can be assigned.
- **14 (CPU budget semantics).** Accepted. A caller over budget gets `rate-limited`. Answer and output validation is charged to the responder. Invocations ended by budget exhaustion count as refusals, not breaker failures, and the owner is told after 3 consecutive windows.
- **15 (headless mode, polkit caching).** Accepted. Headless is explicit install-time configuration, and polkit uses `auth_self`, never `auth_self_keep`.
- **16 (pending actions, final authorization, deleted automation topics).** Accepted. Pending actions are re-checked at each delivery and discarded on revocation. A collect/pipe result re-runs §11.5 steps 1–3 and 7. Deleted automation topics follow §5.4.
- **17 (`band`/`retry` checks on foreign topics).** Accepted. They are deferred to approval, like handler checks.
- **18 (result schema compatibility).** Accepted. The syntactic rule is a literal root `type` after resolving a root `$ref`.
- **19 (topic `doc`, `exportable`).** Accepted. `doc` is immutable within a version, and grants record `docHash`. `exportable` was removed from `observe`'s relevant fields.
- **20 (signature cache, non-dumpable Flatpak apps).** Accepted. The cache lasts at most 24 h, with a full validation before every launch; the cdhash already covers `Info.plist` and the resource seal. The `PR_SET_DUMPABLE` caveat is documented, and M3 evaluates `bwrapinfo.json`.
- **21 (enumeration through the challenge, discovery URL flood).** Accepted. The anti-enumeration claim is narrowed to pairings without installation binding, and discovery URLs are limited to one per 5 s per participant.
- **22 (small contracts).** Accepted: `serve` replaces the previous set (unknown entries fail), the notification-action connection rule, `ack`/`reply` errors capped at 1 KiB, `kv.list` defaults and cursor errors, `version` length, key revocation when `macosSigningIdentifier` changes, UTF-8-safe truncation, `pairChallenge` added to §13.4, the WebSocket size note, `signature` never delivered to listeners, domain separation for export signatures, and the missing M1/M2 items.

## Owner request added in this draft

The owner described a primary use: bus-enabled apps that know nothing about each other, no registry or standard of events, and the owner's own agent setting up the wiring (Zapier-like). Added:

- Motivation paragraph and goal 9 "owner-made wiring" (§1, §2.1).
- Optional `examples` on topics and wake entries, validated against the schema (§6.2, Appendix C).
- Owner CLI: a JSON catalogue readable without owner presence, a sandboxed dry run that records calls instead of performing them, and grouped proposals approved on one screen (§13.6). Catalogue text is untrusted input for agents.
- `description` and proposal source on automation approval screens; the capability rows remain the binding part (§9.6).
- Worked example §17.4. M1 now includes the catalogue, dry run and proposals, with §17.4 as a fixture.
- The review prompt names this use case, so the next rounds check it.
