# Delta review (Astra): disposition

Scope: only the changes from Draft 1.9 to Draft 2.1, which are the round 6 Neon fixes plus the removal of connected listeners. All 16 findings were checked against the spec. All are real and were accepted. Result: Draft 2.2.

1. **Two completion rules for hosted actions.** Accepted. One rule now applies: a pending action ends when the handler has finished and every wake it started is final. Each wake is recorded against the action before its `wakeId` is returned (§10.4).
2. **A rerun cannot redeliver a wake that was never delivered.** Accepted. A wake that was never delivered releases its key, just as an explicit failure does. A wake that was delivered but not acknowledged keeps its key and shows as "outcome unknown" (§10.2, §10.4).
3. **A rerun can shift ordinals and repeat a wake that succeeded.** Accepted. If the handler succeeded and only some wakes failed, the bus retries just the recorded failed wakes and does not rerun the handler. A whole-handler rerun happens only when the handler itself failed, and the spec says to use explicit keys when calls depend on state the handler changed (§10.4).
4. **A moved macOS app cannot rebind.** Accepted. A new "rebinding" connection state allows only `hello`, `ping` and `launchChallenge` until the new installation has proved itself (§5.2).
5. **Rollback lets an entry version number be reused.** Accepted. Versions only go up for changed entries, as for topics, and a version number never names two contracts (§5.4).
6. **An older CLI can wake under a newer contract.** Accepted. `entryVersion` is required on API wakes. It is accepted if it is the active version, or an older one with the same schema and `doc` hash. Step 8 and B.4 now cover wakes (§10.1, §11.5, B.2, B.4).
7. **Narrowed subscriptions still use whole-view tests.** Accepted. The activation exception and in-flight authorization now use the effective field set. §17.4 step 5 now separates compatible changes from breaking ones (§6.5, §11.6, §17.4).
8. **`wakeableBy` blocks a participant's wakes of its own entries.** Accepted. `wakeableBy` applies only to other wakers. Self-wakes still face the version, schema and rate checks (§11.5 step 6).
9. **The client SDK still had `bus.on`.** Accepted. Replaced by `bus.serve` and `bus.onAction`; event handlers are hosted modules (§13.9).
10. **A dry run rejects publishing to the automation's own topic.** Accepted. Dry runs are judged as `owner/<id>`, so implicit rights apply first (Appendix E).
11. **The JSON number rule fails after JCS serialization.** Accepted. The rule now depends only on the value, so `1e20` is rejected however it is written, and the shared vectors include the round trip (Appendix B).
12. **Decline memory ignores fields.** Accepted. The §11.3 key now includes the sorted effective field set.
13. **Leftovers from connected listeners.** Accepted. Key retirement now closes only `serve` registrations and pending wake and action deliveries, the reference to `reply` is gone, and `unknown-listener` is removed (§5.3, §10.2, B.4).
14. **The shared-runtime key file was per participant.** Accepted. There is one file per component (§13.9).
15. **The owner socket sat under the API directory.** Accepted. On macOS, `api.sock` and `owner.sock` are now in sibling directories, apart from storage, each with a short-path fallback (§13.1, §13.6).
16. **The status format cannot report the refusal count.** Accepted. `AutomationStatus.refusedDownstream` gives counts for the last 24 hours and since approval (Appendix E).
