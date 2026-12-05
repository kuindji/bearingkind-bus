# Owner decision: hosted-only listeners (Draft 2.1)

Astra argued in rounds 2, 3, 5 and 6 that connected (in-app) listeners contradict the hosted, deadline-bound listener model, because the bus cannot stop code running inside an app. The decision had been left to the owner.

The owner's decision, 2026-12-05: agree with Astra. The owner expects few apps to ship their own listeners. The main use is an agent wiring apps together on the owner's behalf, with listeners that live outside every app. That works as soon as an app publishes events, without waiting for adoption.

What changed in the spec:
- §3, §9.1: every listener is hosted. The two kinds are automations (owner-written, the main path) and participant listeners (shipped in a bundle).
- §8.3: the "connected handlers" contract and the `collect.hostedOnly` / `pipe.hostedOnly` policy fields are removed, because every handler is now enforced by the bus.
- §8.x, §8.5: connected delivery, `cancel` on deliveries, and the breaker rules for reconnecting listeners are removed.
- §9.5: the code-update rationale now rests on wakes to the participant's own entries.
- §12.2: trace tokens go only with wakes and notification actions.
- §13.4 and Appendix B: `subscribe`, `unsubscribe`, `reply`, and the `event` and `invoke` notifications are removed, along with the `already-subscribed` error. `ack` covers wakes and actions only.
- Appendix C: `ListenerDeclaration.module` is required, and the policy fields are removed.
- §20: connected listeners are listed as not in v1.

Apps still connect to the bus to publish, to serve wake entries and notification actions, and to use their own KV.
