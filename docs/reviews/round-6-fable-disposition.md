# Round 6, Fable: disposition

Reviewed Draft 1.7. All 22 findings accepted, two in part. Result: Draft 1.8.

- **1 (plaintext data on macOS).** Accepted. §4.3 now distinguishes the platforms: on macOS, App Data protection, hardened runtime and App Management do limit same-user code. The bus encrypts all payload-like content it stores with a keychain key in its own access group, and `bkbus` returns such content only with the owner present (§4.3, §13.5).
- **2 (skipping installation binding).** Accepted. Every primary component pairing over macOS loopback TCP is bound to an installation whose bundle ID equals the participant ID; `launch` now decides only whether the bus may start it (§5.2).
- **3 (decline memory vs automation fixes).** Accepted. The 30-day memory applies to participants. An automation decline discards only that content hash, and there is a "don't show proposals for this ID" choice (§11.3).
- **4 ("refused downstream" for components).** Accepted. The bus decides it from its own call record (last `act` call refused with a listed code), for every binding, with a conformance case for both `lupe-mail` fixtures (§8.6).
- **5 (wake entry versions).** Accepted. `WakeEntry.version` is raised on every contract change, and `wake` requests name `entryVersions`. A mismatch makes the request inactive and needs a code revision, not a re-approval. §17.4 was corrected (§10.1, Appendix C, E).
- **6 (headless passphrase capture).** Accepted. Owner presence on headless nodes is stated as best effort against same-user code. An optional agent socket, limited to catalogue/guide/check/dry run/status/export/propose, supports running agents under a different OS user (§13.2).
- **7 (CPU budget).** Accepted. This reverses the round-4/5 rule that killed running invocations: exhaustion now only delays new invocations. The default is set from the M1 measurement, and validation is metered by evaluation steps (§13.7, §9.2).
- **8 (who may wake, launch caps).** Accepted. `wakeableBy` (`self`/`automations`/`granted`), `maxPerHour` at most 3 600, 20 launches per participant per hour, the pairing screen says whether the app may start itself or come forward, and `activates: false` is advisory on both platforms (§10.1, §10.2).
- **9 (scripts on macOS).** Accepted. macOS `launchdLabel` and `command` launch targets with "runs on the host" approval, a generic `bkbus-client`, and the TypeScript SDK's key store specified (§10.2, §13.9, Appendix C).
- **10 (CLI authority).** Accepted. Reversible narrowing applies at once; undoing it, and destructive narrowing (delete, revoke, remove), are proposals (§13.2).
- **11 (catalogue size).** Accepted. `--summary` and selectors, sanitized strings, and examples at most 4 KiB (§13.6).
- **12 (asking for fewer fields).** Accepted. Subscriptions may carry `fields`, a subset of the view; the grant and consent row show only those. §17.4 now uses it (§7.2, Appendix C).
- **13 (owner glue cannot ask).** Accepted as an open question: `collect` from dispatch/action handlers after M4, with the interim guidance to put lookup data in events (§19 item 9).
- **14 (failed installation re-check).** Accepted. It refuses the connection and marks the participant unavailable; it is a status change only if the identity differs or the failure lasts 10 minutes (§5.2).
- **15 (retries repeat publish/notify).** Accepted. Default keys de-duplicate `publish` and `notify` across one event's retries (§10.2).
- **16 (quiet loss, persistence of limits).** Accepted. The owner is notified daily when an automation is refused downstream. Hourly windows and idempotency keys persist; held wakes do not (§8.6, §10.2).
- **17 (notification volume).** Accepted. Per notifier: a burst of 5 and 30 per hour; node-wide: 120 per hour, then inbox only. The inbox is the fallback when notification permission is denied (§10.4, §13.7).
- **18 (`schemaVersion` under the view-hash exception).** Accepted. The wording now says the listener sees the same fields, warns against branching on `schemaVersion`, and `bkbus guide` repeats the warning (§6.5).
- **19 (local time).** Accepted. `time-zone` and `utc-offset-minutes` in `compute`, `ctx.timeZone`/`ctx.utcOffsetMinutes` in JavaScript; listener clocks stay UTC (Appendix D, §9.3). WIT re-validated with `wasm-tools`.
- **20 (nonce eviction).** Accepted. Nonces freeze once the key's connection is accepted, and an enroll URL with a nonce can attach to an open unbound window (§13.7).
- **21 (Linux desktop in no milestone).** Accepted. M3 now lists the Linux Owner UI, polkit, notifications, Secret Service encryption, cgroup limits and the agent socket.
- **22 (small items).** Accepted: the `launch` comment aligned with §10.1 (`not-running`), `full`-vs-named-view in step 6, the placement sentence scoped to collect/pipe, `manifestVersion` on automation manifests (all examples updated), acknowledged wake errors from actions shown in the inbox, and certificates compared by key only.
