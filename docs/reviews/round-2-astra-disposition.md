# Round 2, Astra: disposition

18 of 19 findings accepted as proposed; one accepted in part.

- **1 (connected listeners), in part.** Removing connected listeners from topic subscriptions would contradict the owner's position that the bus is agnostic to what a listener is. Instead, collect and pipe topics are hosted-only by default (publishers may opt in to connected responders, shown on consent), and connected dispatch listeners stay (§8.3, §6.3).
- **3 (join token).** The token is sent in `pairConfirm`, after the owner confirmed matching codes on the component side, so it only ever reaches the real bus (§5.3).
- **4, 5 (Flatpak).** Flatpak launch targets always use `flatpak run`; participant-supplied host commands are suggestions the owner must accept. Participant IDs allow uppercase; Flatpak verification is labelled as app ID plus origin, not developer (§5.2, §5.3, §10.2).
- **8, 9 (collect).** Positions are snapshotted at acceptance; `value` never depends on size limits or arrival order; `responses` truncation is separate (§8.3).
- **15.** `allowsRunningApplicationSubstitution = false` (§10.2).
- **16.** Example now uses a normalized, DMARC-authenticated sender field.
