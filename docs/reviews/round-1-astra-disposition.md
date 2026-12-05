# Round 1, Astra: disposition

All 22 findings were checked against Draft 0.2 and accepted. Notes:

- **1 (relay MITM).** Confirmed: a process holding a port in the discovery range could relay the signature handshake and then read plaintext. Every transport now uses mutually authenticated TLS 1.3 with pinned Ed25519 keys; the pairing code comes from the TLS exporter on each side (§5.1, §13.3).
- **19 (cross-user pairing).** Unpaired TCP connections are accepted only during an owner-opened enrollment window, requested via a URL only the owner's GUI session can open (§5.1).
- **4 (app + CLI).** Unverified bindings are a set of owner-approved component keys; joins add keys (§5.3).
- **9 (connected purity).** Stated as a participant contract; `collect.hostedOnly` / `pipe.hostedOnly` let publishers require enforcement (§8.3).
- **13 (pipe return).** Added `pipe.returnView` and explicit consent wording (§6.3, §8.4).
- **14 (authorization).** New single procedure, §11.5.
- **15 (manifest).** Normative manifest in Appendix C with the TaskTray app/CLI example; outbound `wake` added to the API.
