You are reviewing a design specification. Do not edit any files. Write your review as your final answer.

## What to review

The whole document `docs/spec.md` in this repository (read it in full). `README.md` gives a one-paragraph summary. Earlier review reports, if any, are in `docs/reviews/`; you may read them to avoid repeating findings that were already addressed, but review the current spec on its own merits.

## Context

The project is an installable, local-first event bus between independent applications, scripts and AI agents on one machine, optionally bridged to other machines. Its semantics come from the author's TypeScript library `@kuindji/reactive` (events with dispatch, collect and pipe modes). The author's motivating use case is in §17 of the spec. A primary use, stated by the owner: the owner has several bus-enabled apps that know nothing about each other's events, there is no public registry or standard of events, and the owner asks their own AI agent to set up the wiring between them (Zapier-like owner automations, §17.4). Check that the spec supports this path well.

The following are settled decisions by the owner. Do not argue against them; do point out where the spec fails to implement them well:

1. The bus only delivers according to consents. It is agnostic to what a listener is (app, script, agent) and to what it does with an event.
2. Listeners are code hosted by the bus with strict timeouts. The listener decides whether to wake its app; the bus never decides that. There are no listeners inside apps (no "connected listeners"): apps publish, and receive wakes and notification actions. The main source of listeners is the owner, or an agent acting for the owner (owner decision after round 6).
3. Consent works like OAuth-style permission screens, granted by the machine owner, revocable.
4. Remote transport is optional and pluggable; the bus core does not know where a bridge sends events.
5. The bus is a separately installed, opt-in, documented service. Participant apps (some of them Mac App Store apps) advertise bus support openly; nothing is hidden.

## What to look for

- Internal contradictions, undefined terms, ambiguous or underspecified semantics (especially delivery modes, ordering, timeouts, failure handling, schema/view projection, consent evaluation, trace propagation).
- Security and privacy gaps: identity spoofing, consent bypass, data leakage through views/logs/KV/notifications/bridges, abuse via wake, denial of service.
- Platform feasibility on macOS (including sandboxed Mac App Store participants) and Linux. Flag claims that are wrong or unverifiable.
- Missing pieces an implementer would need to build v1 (§20) without guessing.
- Scope problems: things that are over-engineered for v1, or things missing that v1 needs.

## Report format

Numbered findings, most severe first. For each: severity (blocker / major / minor), the spec section, the problem in one or two sentences, and a concrete proposed fix. Skip praise and summaries of the spec. If you find nothing worth changing, say exactly "No findings."
