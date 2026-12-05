# Round 3, Fable: disposition

No blockers were reported. All 23 findings were checked against Draft 0.7; 21 accepted as proposed, 2 in part.

- **1 (enrollment).** URL-opened windows are key-bound to the hash of the component's key; unbound windows only from the Owner UI (§5.1).
- **2 (bundle ID squatting).** New installation binding: name and icon come from the owner-chosen installation, and a challenge URL opened in that installation must come back over TLS. This also verifies Mac App Store apps, replacing the old open question (§5.2, §19 item 12).
- **3 (compute-only).** The confidentiality claim was removed; consent screens treat `respond`/`transform` as "can read and keep" (§9.2).
- **5 (keys).** Replace-key flow, binding kept 30 days after unregister, self-clearing `unavailable` state, restored-storage behaviour (§5.3, §5.4).
- **6, 7, 11 (versions and grants).** Subscriptions declare `schemaVersions`; carry-over writes grant revisions; only capability-relevant policy fields compared, defaults recorded symbolically; `full` covers named views (§6.5, §11.5).
- **15 (sandbox_init).** Stated plainly: the documented named profile `kSBXProfilePureComputation` is evaluated first, the undocumented custom profile is the fallback (§9.2).
- **22 (M1 scope), in part.** Moved owner CLI, `bus/` topics, key rotation, retries and per-field carry-over to M2. `Grant.expiresAt` was kept, because §11.3 lets the owner give time-limited grants; `export`/`import` request types were kept for forward compatibility, and v1 rejects them.
- **12 (ports), in part.** The range is a hint with an ephemeral-port fallback announced through the challenge URL scheme; handshake caps added. The fallback only reaches participants with a launch target.
