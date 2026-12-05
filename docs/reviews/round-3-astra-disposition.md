# Round 3, Astra: disposition

18 of 19 findings accepted; one declined and left for the owner.

- **2 (Mac App Store signatures).** Confirmed: Apple re-signs Store apps. §5.2 now has separate Developer ID and Mac App Store requirements, with the team ID taken from validated signing information, and a Store-app-plus-CLI acceptance case in M1.
- **3 (installation binding).** `pairChallenge` allowed only for the challenge issued on the same connection; challenge URL opened with `allowsRunningApplicationSubstitution = false`; a failed challenge fails the pairing for components with a launch target.
- **5 (macOS worker).** Confirmed on this machine: `sandbox_init(3)` in the macOS 27.2 SDK says the named profiles must not be used with SDK 27 or later and opting in kills the process. The worker is now an App Sandbox helper whose container the bus empties before each start; the remaining cross-grantee channel is an open question (§9.2, §19 item 3).
- **4 (connected listeners), declined.** Same contention as round 2 finding 1. Connected dispatch listeners stay; collect and pipe are hosted-only by default. Left for the owner to decide.
- **12 (reply memory).** Reply capacity is reserved at acceptance (§8.3).
- **13.** Every trigger names its expected `schemaVersion`.
- **14, 15, 16.** Example uses a task revision, describes DMARC accurately, and ships complete fixtures.
