1. **Blocker** — §6.5, §9.5
   **Problem:** §6.5 does not restrict automatic grant carry-over to *unsuspended* grants, so a subsequent schema bump or rollback can silently unsuspend a grant that was suspended by a verification-status change (§5.3) or a prior widening version. In addition, §6.5 bullet 4 allows pipe `trigger` carry-over when `pipe.returnView` narrows to a subset of fields while bullet 5 requires `pipe.returnView` to be unchanged, and §9.5 revokes grants no subscription still requests—which revokes a `full` grant and forces re-approval when a participant narrows a subscription to a named view, contradicting §6.5.
   **Fix:** Restrict carry-over to unsuspended grants (keep `suspended: true` across version changes and rollbacks), make §6.5 bullet 5 compare `returnViewFields` rather than the view name for `trigger` grants, and in §9.5 narrow an existing `full` grant in place without re-approval when all subscriptions on that topic narrow to a named view.

2. **Blocker** — §9.2
   **Problem:** Holding each worker's actual footprint to its *current* reservation via Linux cgroup `memory.max` and 100 ms macOS `ri_phys_footprint` sampling will kill healthy workers whenever one of up to 4 concurrent invocations ends and the bus lowers the reservation by 20 MiB before the worker's allocator returns freed pages to the OS, aborting sibling in-flight invocations and tripping circuit breakers. The spec also does not state whether missing Linux cgroup `memory` controller delegation fails closed or falls back to RSS sampling.
   **Fix:** Keep a running worker's `memory.max` / footprint limit at its high-water mark (or fixed ceiling `32 MiB + compiledCode + perGranteeSlots × 20 MiB`) and shrink reservations only when the worker is idle or after explicit page release (`MADV_DONTNEED`) brings measured footprint below target; specify the exact behavior when cgroup `memory` delegation is unavailable.

3. **Major** — §5.2, §10.2
   **Problem:** Installation binding (§5.2) and macOS wake launching (§10.2) rely on `NSWorkspace.OpenConfiguration.allowsRunningApplicationSubstitution = false`, which is not a documented AppKit property (`NSWorkspace.OpenConfiguration` exposes `createsNewApplicationInstance`, which spawns a duplicate instance even when the approved installation is running). Without it, a TOCTOU race between the `NSRunningApplication` check and `open(_:withApplicationAt:)` can route the challenge URL or wake launch to an unapproved copy with the same bundle ID.
   **Fix:** Verify whether this property exists in the target macOS SDK before M1; if not, pass `createsNewApplicationInstance = true` when launching a non-running app, refuse binding when another copy of the bundle ID exists or runs at a different path, and document the residual TOCTOU risk during URL delivery.

4. **Major** — §9.2, §20
   **Problem:** Running QuickJS-ng (an interpreter) compiled to WebAssembly inside Pulley (a ~10× slower Wasm interpreter) and initializing a fresh JS runtime with ES2023 built-ins on every invocation incurs double-interpretation overhead that risks missing the 20 ms p95 startup budget and eating a large share of 300–500 ms deadlines on slower hardware.
   **Fix:** Pre-initialize the QuickJS-ng Wasm component at build time (e.g., snapshotting the initialized `JSRuntime`/`JSContext` and globals with Wizer) so per-invocation startup copies a clean linear-memory snapshot instead of interpreting runtime setup in Pulley, and define an explicit M1 fallback (such as an AOT-compiled signed library for the built-in JS runtime) if the 20 ms p95 benchmark fails.

5. **Major** — §12.1, §12.2, §12.3
   **Problem:** At the default hop limit of 16, `chain` can hold 16 `(participantId ≤ 128 B, listenerId ≤ 64 B)` entries (~3.2 KiB); with metadata, AEAD overhead, and base64 encoding, a valid bus-issued `traceToken` exceeds the 4 KiB incoming token cap (~4.5 KiB) and gets silently ignored as unverifiable, breaking loop protection right as chains deepen (or if the owner raises the hop limit).
   **Fix:** Encode each `chain` entry in the opaque node-local token as a compact fixed-size identifier (e.g., an 8-byte keyed hash of `(grantee, listenerId)` or internal integer ID) and scale the incoming token size limit with the configured hop limit.

6. **Major** — §5.3, §5.1, §13.3
   **Problem:** Under "Restored storage," the bus matches re-pairing components by binding identity, which cannot work for unverified participants restored to a new machine because their binding identity is their old public keys and fresh keys will never match. On the same machine where keys survived, those keys are already in the restored store (conflicting with `hello().paired` and the one-key-per-component rule), and non-primary unverified components cannot obtain a `joinToken` until the primary re-pairs.
   **Fix:** On a restored store without its node key, mark all participants `needsRePairing` (so `hello` reports `paired: false`), allow same-key re-pairing to re-bind existing components directly without a `joinToken`, and let the owner explicitly associate a new-key pairing of an unverified participant with a `needsRePairing` record in the Owner UI.

7. **Major** — §5.3, §11.3, Appendix C
   **Problem:** `docsUrl` is rendered as a link on consent screens (§11.3) with no scheme or length restriction, letting an untrusted participant pass `file://`, `smb://`, `javascript:`, or custom schemes (including `bearingkind-bus://`) that launch local handlers or leak credentials when clicked.
   **Fix:** Restrict `docsUrl` to `https://` URLs of at most 2 048 characters, rejecting any other value at `register` with `invalid-manifest`.

8. **Major** — §5.2, §10.1, §10.2
   **Problem:** A component can skip macOS installation binding by omitting `launch` during `pair`, then submit a macOS `launch` target later via `register` where §10.1 only queues owner approval without running `pairChallenge`, checking `bundleId == participantId`, or triggering §5.3's verification-status review; nothing also forbids non-primary components from passing `launch` in `pair`.
   **Fix:** Reject `launch` in `pair` from non-primary components (`invalid-manifest`), require any `register` adding or changing a macOS `launch` target to satisfy `bundleId == participantId` and pass the §5.2 challenge-URL binding before activation, and trigger §5.3's review if verification status changes.

9. **Major** — §5.1, §5.2, §13.7
   **Problem:** After `pairReveal`, a component already holds both nonces and keys and can display the pairing code and send `pairConfirm` before the owner selects an installation and before `pairChallenge` runs, with no rule defining message ordering or `pairChallenge` retries. Additionally, §5.1 states key-bound windows accept 1 pairing request and Owner UI windows are exempt from budgets, contradicting the "3 per enrollment window (TCP)" limit in §5.1 and §13.7.
   **Fix:** Fix the pairing state machine (`pair` → `pairCommit` → `pairReveal` → single-attempt `pairChallenge` when a macOS launch target is claimed → `pairConfirm`), rejecting out-of-order messages and closing on challenge mismatch; state explicitly that TCP caps are 1 request per key-bound window and 3 attempts per Owner UI unbound window (exempt only from hourly budgets).

10. **Major** — §8.6, §13.7
    **Problem:** Suspending a tripped connected listener only "for the rest of their connection" (§8.6) lets a failing or misbehaving component disconnect and reconnect (up to 60/min under §13.7) to reset its circuit breaker, skip cool-downs, and avoid the 3rd-trip permanent suspension and owner notification.
    **Fix:** Track circuit-breaker failure streaks, cool-down deadlines, and consecutive-trip counts per `(grantee, listenerId)` across reconnections, just as for hosted listeners.

11. **Major** — §6.4, §6.5
    **Problem:** Using `manifest.json` JSON pointers (e.g., `manifest.json#/topics/1/schema/...`) as canonical base URIs in schema hashes changes a topic's and its fields' hashes whenever an unrelated topic is inserted or reordered earlier in `topics`, spuriously breaking grant carry-over and rollback checks. Permitting `$id` in §6.4 without specifying how it interacts with bundle-relative base URIs also leaves `$ref` resolution and remote-ref rejection ambiguous across validators.
    **Fix:** Give each inline schema a stable logical base URI keyed by name (`manifest://topic/<local-name>/schema`, `manifest://topic/<local-name>/result`, `manifest://wake/<entry-name>/schema`), and either disallow `$id` in v1 or require it to be ignored / equal to the canonical bundle-relative URI.

12. **Major** — §8.1, §6.5, Appendix C
    **Problem:** `ListenerDeclaration.subscribe` does not forbid duplicate entries for the same `topic`, yet placements have no subscription ID, `event`/`invoke` identify only `(listenerId, topic)`, and `ListenerStatus` has a single `state` for a listener whose multiple subscriptions may be in mixed states (active, awaiting grant, schema-version mismatch, missing handler).
    **Fix:** Require `topic` to be unique within each listener's `subscribe` list (rejecting duplicates with `invalid-manifest`), and define either per-subscription statuses (masking ungranted foreign topics) or an explicit roll-up rule for `ListenerStatus.state`.

13. **Major** — §9.2, §5.4, §9.5, §13.7
    **Problem:** A primary component with up to 16 concurrent connections can issue concurrent `register` calls that race on atomic manifest installation and occupy both node-wide compile workers (consuming 1 GiB of the 1.5 GiB total worker memory budget), while queued valid `register` calls hitting the 60 s wall-clock timeout fail with `invalid-bundle`.
    **Fix:** Serialize `register`/`unregister` per participant, cap compile workers at 1 per grantee, start the 60 s compilation timeout only after a compile worker is assigned, and return `overloaded` when no compile slot becomes available within a queue-wait timeout.

14. **Major** — §8.6, §13.7
    **Problem:** §13.7 charges bus-process schema validation to the caller's 2 s / 10 s CPU budget without specifying whether a caller over budget fails (`rate-limited`/`overloaded`) or waits, nor who is charged for validating `collect` answers and `pipe` outputs. Terminating running invocations "as timeouts" when the grantee's CPU budget expires also leaves ambiguous whether innocent sibling listeners trip their §8.6 circuit breakers or count as `skipped-refused`.
    **Fix:** Charge `collect` answer and `pipe` output validation to the responding listener's grantee; fail caller operations over CPU budget with `rate-limited`; and classify invocations ended by grantee CPU exhaustion as budget refusals (`skipped-refused` in pipe, not counting toward any listener's circuit breaker).

15. **Major** — §13.2
    **Problem:** §13.2 does not specify how a Linux node distinguishes headless mode (where `busctl` acts with a passphrase) from desktop mode (where `busctl` can only propose), nor does it forbid `auth_self_keep` in the polkit policy file (whose 5-minute auth cache would allow a same-user agent session to piggyback on a previous owner approval).
    **Fix:** Make headless mode an explicit install-time configuration requiring an initialized passphrase rather than a runtime `DISPLAY`/`WAYLAND_DISPLAY` check, and mandate `<allow_active>auth_self</allow_active>` (never `auth_self_keep`) in the polkit action file.

16. **Major** — §10.4, §11.6, §9.6
    **Problem:** (a) §10.4 checks active state, `notify` grant, and code hash / component key when a notification action is clicked, but does not require re-checking them or purging stored *pending actions* on delivery after grant revocation, key retirement (§5.3), or restart; (b) §11.6 re-checks only `trigger` grants before returning an in-flight collect/pipe result, omitting global-pause and publisher/caller suspension checks; (c) §9.6 deletes an automation's topics without specifying whether other grantees' grants on `owner/<id>/<name>` are suspended/revoked or whether topic `schemaVersion` history persists if the automation ID is recreated.
    **Fix:** Re-verify active state, `notify` grant, and code hash / component key before delivering any pending action (purging pending actions on revocation or key retirement); re-run §11.5 steps 1–3 and 7 before returning an in-flight collect/pipe result; and apply §5.4's grant suspension and permanent `schemaVersion` retention to deleted automation topics.

17. **Major** — §11.5, Appendix C
    **Problem:** Appendix A defers handler-mode checks for subscriptions to other publishers' topics until grant approval to avoid leaking topic existence and mode (§11.5), but Appendix C declares `retry` ("dispatch only") and `band` ("collect and pipe only") without deferring those mode checks for foreign topics at `register`.
    **Fix:** Explicitly defer `band` and `retry` mode-compatibility checks on foreign-topic subscriptions until grant approval/activation, matching Appendix A.

18. **Major** — §6.4, §8.3
    **Problem:** `resultSchema` is exempt from §6.4's root restrictions (allowing `allOf`, `oneOf`, `type: ["object", "null"]`, `$ref`, etc.), yet §8.3 requires rejecting incompatible `merge` and `concat` strategies at registration without defining the syntactic compatibility rule.
    **Fix:** Define compatibility syntactically: after resolving a root `$ref`, `merge` requires literal `"type": "object"` and `concat` requires literal `"type": "array"` at the root (rejecting type arrays and top-level union combinators).

19. **Minor** — §6.5, §10.1
    **Problem:** Unlike wake entries (§10.1), topic `doc` is omitted from topic grants, letting a publisher change a topic's documented semantics across a schema version bump without suspending grants; conversely, §6.5 includes `exportable` in `observe`'s relevant policy fields even though `exportable` governs only bridge `export` grants.
    **Fix:** Include `docHash` in topic grants so changing `doc` suspends grants for review, and remove `exportable` from `observe`'s relevant policy fields.

20. **Minor** — §5.2
    **Problem:** Caching macOS static code-signature verification based only on the top-level `.app` directory's modification time and main executable's code-directory hash misses changes to nested frameworks, plugins, `Info.plist`, or `CodeResources` (which do not update `.app`'s mtime). On Linux, reading `/proc/<pid>/root/.flatpak-info` from an unprivileged bus fails with `EACCES` for Flatpak apps that set `PR_SET_DUMPABLE = 0`, silently demoting them to unverified and suspending their grants.
    **Fix:** On macOS, revalidate on a bounded TTL or include `Info.plist` and `CodeResources` hashes/mtimes in the cache key; on Linux, document the `PR_SET_DUMPABLE` caveat and evaluate matching the peer's PID namespace against `$XDG_RUNTIME_DIR/.flatpak/<instance-id>/bwrapinfo.json` (`child-pid`) in M3.

21. **Minor** — §5.3, §13.1
    **Problem:** §5.3's claim that binding conflicts, refused names, and discarded joins look identical to an owner decline fails for macOS apps with a launch target, because only real pairings send `bearingkind-bus-challenge://` and wait for `pairConfirm`. Separately, `bearingkind-bus://discover?participant=<id>` (§13.1) is unthrottled, allowing any sandboxed app to spam port-discovery URLs into another running paired app.
    **Fix:** Narrow §5.3's anti-enumeration claim to non-challenge pairings (sending `paired { approved: false }` only after `pairConfirm` and a randomized delay), and rate-limit `bearingkind-bus://discover` per target participant (e.g., 1 per 5 s).

22. **Minor** — §5.3, §5.4, §7.1, §8.4, §9.4, §10.4, §13.1, §13.4, §14.2, §20, Appendix B & C
    **Problem:** Several small implementer contracts and cross-references are missing or inconsistent: (a) `serve` does not specify replace vs. merge semantics, error handling for unknown entries, or connection tie-breaking when multiple connections serve `notificationActions`; (b) `ack.error` and `reply.error` have no length cap (allowing multi-MiB error strings), `manifest.version`/`componentName`/`schemaVersion`/`maxPerHour`/`timeoutMs`/`expiresInMs` lack explicit bounds or clamp-vs-reject rules, and `kv.list` lacks default `limit`, `cursor` error semantics, and key-character rules; (c) changing `components[k].macosSigningIdentifier` on manifest update does not explicitly revoke the old paired key; (d) `aborted.reason` 256-byte truncation (§8.4) does not require UTF-8 codepoint boundaries; (e) `pairChallenge` is missing from §13.4, §13.1 refers to a "4 MiB bundle" instead of 2 MiB compressed, §7.2/Appendix A do not state that `Envelope.signature` (§7.1) is stripped before delivery to listeners, §14.2 signs raw JCS JSON with the TLS node key without a domain-separation prefix, and §20 omits restored storage, rollback, unavailable detection, circuit breaker, and verified joins from M1–M5.
    **Fix:** Define `serve` as full-set replacement (failing with `unknown-entry` on invalid entries, earliest connection wins for `notificationActions`), add explicit bounds/defaults and `kv.list` rules to Appendices B and C (e.g., cap `ack.error`/`reply.error` at 1 KiB), revoke a component's key if its `macosSigningIdentifier` changes, truncate `aborted.reason` on UTF-8 boundaries, prefix §14.2 signatures with a domain-separation tag, and reconcile the omissions in §7.2, §13.1, §13.4, and §20.

*(Note: The spec text in the prompt was truncated at the end of Appendix D.1, so the remainder of Appendix D.1 and Appendix D.2 were not reviewed.)*
