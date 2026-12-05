# Round 1, Fable: disposition

All 35 findings were checked against Draft 0.1 and accepted, with these deviations from the proposed fixes:

- **2, 3 (loopback auth and discovery).** Identity on every transport is now a paired component key (numeric-comparison pairing, §5.1) plus a mutual handshake against the pinned bus key (§13.3). Discovery uses a fixed port range (§13.1).
- **9 (Linux identity).** Only Flatpak/Snap app IDs are verified attributes. Unverified participants cannot get `transform` or `export` (§5.2).
- **12 (notification actions).** `bus/notification.action` was removed. Actions are delivered only to the notifier's `notificationAction` handler, with `data` echoed (§10.4).
- **14 (collect side effects).** Collect and pipe handlers now get a compute-only context with no wake, publish, notify or KV writes (§9.3). Concurrent invocation stays. `untilTrue`/`untilFalse` were dropped from collect: in `@kuindji/reactive` they are sequential dispatch with stop-propagation, not collectors (§19 item 4).
- **15 (pipe abort).** The separate `transform:abort` grant was removed. Abort power is a topic property (`pipe.allowAbort`, required by `onStepFailure: abort`) and is shown on consent screens (§8.4).
- **19 (trace tokens).** Tokens are HMAC-authenticated but not bound to a participant, because they are meant to pass between participants (§12.2). Owner actions reset hops (§12.1). Hop limit raised to 16, plus a repetition rule (§12.3).
- **31 (multiple schema versions).** v1 allows one active version per topic (§6.5).
- **32 (bridges).** §14 keeps the model and signing format; remote collect and pipe were removed from policy and listed as open (§19 item 7). Re-export is forbidden.
