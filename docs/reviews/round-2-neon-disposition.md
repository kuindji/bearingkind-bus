# Round 2, Neon: disposition

16 of 17 findings accepted; one accepted in part.

- **1 (macOS launch), in part.** The claim that `NSWorkspace.OpenConfiguration` has no `allowsRunningApplicationSubstitution` is wrong: the property is declared in the macOS SDK (`AppKit.framework/Headers/NSWorkspace.h`). Accepted: "signature still matches" now means the §5.2 code requirement, and the bus checks running instances before launching (§10.2).
- **2, 3 (versions and hashes).** Per-field schema hashes, payload hash on `trigger` grants, policy compared with defaults written out; manifest label vs content hash, `immutable-version`, removals suspend grants for 30 days (§5.4, §6.5).
- **4 (pairing).** Request enters the queue only after the commitment and join proof check; joins prove the token with an HMAC bound to the TLS exporter instead of sending it; nonce encoding and lost-confirmation recovery defined (§5.1).
- **7 (runtime).** Dispatch serialized per listener with retry waits outside the runtime; other modes in separate contexts; never-settling handlers fail early (§8.2, §9.2).
- **13 (owner auth).** LocalAuthentication for every consent screen on macOS; X11 limitation stated (§13.2).
- **15.** Hosted listeners and automations trigger dispatch topics only (§9.6).
