# bearingkind-bus (working name)

A local-first, consent-gated event bus for applications, scripts and agents.

Apps publish events about their own domain. Other apps, scripts and agents react to them without either side knowing about the other. Three interaction modes come from [`@kuindji/reactive`](https://github.com/kuindji/reactive):

- **dispatch**: announce something; every listener is notified.
- **collect**: ask something; listeners answer and the caller combines the answers.
- **pipe**: pass data through listeners in order; each one may transform it.

Listeners are small sandboxed modules (WebAssembly components in any language, or JavaScript) that the bus runs under strict time limits, so the app behind a listener doesn't need to be running. The listener decides whether to wake its app. The owner of the machine grants everything explicitly, and optional bridges carry events between machines.

Status: specification only. See [docs/spec.md](docs/spec.md).
