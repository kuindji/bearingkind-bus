# Round 3, Neon: disposition

11 of 12 findings accepted; one accepted in part. This was the last review round.

- **1 (handler check).** At `register`, mode-specific handler checks only for the participant's own topics; others are checked at grant approval, so registration reveals nothing about other publishers' topics (Appendix A).
- **2 (QuickJS).** Confirmed: one runtime per in-flight invocation, on its own thread; per-invocation 16 MiB limit; node-wide in-flight invocations lowered to 32, so heaps are bounded at 512 MiB (§9.2, §13.7).
- **3 (macOS pairing and discovery), in part.** The claim that `allowsRunningApplicationSubstitution` does not exist is again wrong (it is declared in `NSWorkspace.h` of the installed SDK). Accepted: discovery names the participant and answers only its approved, running installation; unpaired apps use the port shown in the Owner UI; the installation-binding sequence and challenge URL format are now defined, with a running-copy check (§5.2, §13.1).
- **6 (authorization order).** Size and caller rate limits first; the caller's own disabled state is never masked; version check and schema validation after the grant check (§11.5).
- **8 (Store builds).** Hardened runtime is required only for Developer ID; Store builds need the sandbox entitlement and no library-validation or dyld-environment exceptions (§5.2).
- **5, 9–12.** Grant records for wake contracts and return views, key uniqueness per component, unregister revokes keys, encodings (Appendix B), Flatpak metadata source, notification sanitization, trace and lockout details.
