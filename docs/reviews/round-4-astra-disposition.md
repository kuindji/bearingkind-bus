# Round 4, Astra: disposition

Reviewed Draft 1.2. All 16 findings accepted. Result: Draft 1.3.

- **1 (pipe return view narrowed in flight).** Accepted. Positions are authorised against the pinned view's fields. Before returning, a pipe result is projected to the return-view fields that the caller's current grant revision still covers, and `aborted.reason` is dropped in that case (§11.6).
- **2 (observe and `triggerableBy`).** Accepted. `triggerableBy` is now a relevant policy field for `observe` carry-over (§6.5). Observe consent rows say who can raise the events (§11.3). The §17.1 `lupe-mail` automation, in both JavaScript and Rust, checks `source.participant` before relying on `domainAuth`.
- **3 (approval race).** Accepted. Each approved row carries hashes of what was displayed and is compared in the transaction that writes the grant. On a mismatch the row is shown again (§11.3).
- **4 (Flatpak host launch target).** Accepted. A participant identified as a Flatpak app may declare only its own Flatpak launch target. The installation, ref and origin are rechecked before every launch, and host commands are labelled "runs on the host, outside any sandbox" (§10.2).
- **5 (Store builds and library validation).** Accepted, verified in the local SDK: `CSCommon.h` defines `kSecCodeSignatureLibraryValidation = 0x2000` and `kSecCodeSignatureRuntime = 0x10000`, and Apple documents library validation as a hardened-runtime default. A Store build now needs one of the two flags to be verified, and M1 compares Store builds with and without the hardened runtime (§5.2).
- **6 (transform consent and later steps).** Accepted. The `transform` row now says later steps whose view includes a changed field see the change (§8.4).
- **7 (side effects after the deadline).** Accepted. The bus expires invocation IDs at the earliest applicable deadline and checks them in the transaction that accepts each side effect (§9.2).
- **8 (dropped requests).** Accepted. Installation revokes grants that no request or subscription of the new version asks for. Asking again needs fresh approval (§9.5).
- **9 (restore and pinned bus key).** Accepted. The component side has an owner-initiated "pair with a restored bus" flow with two-sided comparison. Restored grants stay suspended until the owner reviews them, and an ordinary reconnect with an unexpected key still fails (§5.3).
- **10 (aggregate worker memory).** Accepted. Memory is reserved before admission: a per-worker base plus code size, 20 MiB per invocation, and 512 MiB per compile worker with at most 2 at once. The total is limited to 1.5 GiB, and work waits when its reservation does not fit. Each worker is held to its reservation (§9.2, §13.7).
- **11 (JavaScript cache key).** Accepted. JavaScript compile results are keyed by bundle hash and entry path, and a conformance case changes only an imported file (§9.2).
- **12 (view of a `full` grant with a narrower subscription).** Accepted. The subscription's view selects what is delivered and what may be patched; the grant only authorises it (§7.2, §8.4).
- **13 (offline action delivery).** Accepted. The chosen action is persisted as a pending action in the same transaction that consumes the click. API deliveries repeat until acknowledged or expired, and hosted handlers run once (§10.4).
- **14 (JSON profile).** Accepted. All JSON is I-JSON (RFC 7493), as RFC 8785 requires, with integers limited to ±(2^53 − 1). Values that break the profile are rejected before validation or storage, and the conformance suite has shared SDK vectors (Appendix B).
- **15 (`expiresAt` for collect/pipe).** Accepted. For collect and pipe it is informational only; the monotonic overall deadline governs (§7.1).
- **16 (conflicting compile limits).** Accepted. §13.7 still had the Draft 1.1 CPU limits. It now lists the deterministic validity limits and the 30 s backstop, and §8.5 matches.
