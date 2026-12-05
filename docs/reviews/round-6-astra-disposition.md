# Round 6, Astra: disposition

Reviewed Draft 1.8. 14 findings: 12 accepted (some in part), 1 accepted in a different form, 1 declined and left for the owner. Result: Draft 1.9.

- **1 (`fields` fails the grant check).** Accepted; this was a real bug introduced in Draft 1.8. An "effective field set" (`fields`, else the view's fields) is now used for authorization, delivery, pipe patches and carry-over, and the §17.4 fixture checks that `fromAddress` never arrives (§7.2, §11.5).
- **2 (pairing fallback without a checked bus).** Accepted. If no `bearingkind-bus://` handler can be checked, the component does not pair automatically and pins nothing. The owner is told to install the bus in `/Applications` or to pair from the installed bus's Owner UI. M1 confirms the check works there (§5.1).
- **3 (CLI reads of content).** Accepted. Without owner presence, trace and status reads return metadata only; content reads need owner authentication on both platforms (§13.6).
- **4 (connected listeners).** Declined and left for the owner, as for rounds 2, 3 and 5. This is the open owner decision recorded in the handoff.
- **5 (wake delivered to another entry version).** Accepted. Accepted wakes are bound to the entry version and contract hash. `serve` declares versions per entry, the `wake` notification carries `entryVersion`, and the contract is re-checked before delivery (§10.2, B.2, B.3).
- **6 (retrying a failed action is a no-op).** Accepted. Explicit failures and lost outcomes are told apart: retrying a lost outcome reuses its keys, while retrying an explicit failure is a new attempt with new keys. The recipient's error text is shown in the inbox (§10.4).
- **7 (restart during a hosted action).** Accepted. A stable execution ID is recorded before the handler runs, and an interrupted action shows as "outcome unknown" for the owner to decide. A rerun de-duplicates wakes, publishes and notifications, but not KV writes (§10.4).
- **8 (unverified macOS reconnect).** Accepted. The re-check covers only what pairing established (for unverified builds: path, bundle ID and their own signature), with a pair/disconnect/reconnect/move fixture (§5.2).
- **9 (field meaning changes).** Accepted in a different form. Three reviews (Neon r4, Neon r5, now Astra) asked for a topic `doc` hash on grants; Fable r5 showed that costs re-approvals for typo fixes. Resolution: every top-level field MUST have a `description`. Descriptions are already inside the field schema hash, so a change of meaning suspends exactly the grants on that field, while the topic `doc` (when the event occurs) can change freely. The C.1 fixtures gained descriptions (§6.4).
- **10 (partial approval).** Accepted. An automation version activates only when every row is approved. Any declined row declines the version, the prior version keeps running, and `status` reports the declined rows (§9.6).
- **11 (restore without other keys).** Accepted. Recovery is defined separately for each missing key: integrity key (no grants restored), encryption key (KV, inbox and actions lost and reported), node key (re-pairing) (§5.3).
- **12 (no-op `register` unmetered).** Accepted. 64 MiB of submitted bytes per participant per hour, counting every call (§5.4).
- **13 (recursive schemas in the catalogue).** Accepted. Schemas are given as a root URI plus a finite resource map (Appendix E).
- **14 (named Flatpak installations).** Accepted. Launches use `--installation=<name>` for system installations, since `--system` means only the default one (§10.2).
