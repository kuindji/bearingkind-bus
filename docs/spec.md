# bearingkind-bus specification

**Working name.** `bearingkind-bus` is a placeholder; the final name is undecided.
**Status:** Draft 2.2 (review rounds 1–6 and a delta review complete; hosted-only listeners per owner decision), 2026-12-05. **Frozen as the v1 baseline on 2026-12-06.** From here on the spec changes only by amendment: a small change tied to a concrete finding from implementation or a prototype, recorded with its reason in `docs/amendments/`. Applied: 0001–0008. Review history is in `docs/reviews/`.

The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are used as in RFC 2119.

---

## 1. Motivation

Desktop applications that want to cooperate must, today, know about each other. An app that wants to react to new mail has to integrate with one specific mail app's API, URL scheme, AppleScript dictionary or D-Bus interface. Every integration is point-to-point.

Inside one program this problem was solved long ago by the event bus. A component announces what happened, and whoever cares subscribes, without either side naming the other. `@kuindji/reactive` implements such a bus with three interaction modes:

- **dispatch**: announce. Every listener is notified.
- **collect**: ask. Listeners answer, and the caller combines the answers (`first`, `all`, `merge`, …).
- **pipe**: pass data through listeners in order, each one transforming it.

This project brings those modes to the operating-system level: between independent applications, scripts and agents on one machine, and optionally across machines.

Applications need not agree on events in advance. Each one documents its own events and entry points, and the wiring between them can come from the machine's owner, much as in Zapier or Home Assistant automations, but local and under the owner's consent. Since no registry or standard of events exists, the owner will often ask an AI agent to read what the installed apps offer and write that wiring (§17.4).

No mainstream OS provides this. Android intents and ordered broadcasts come closest. D-Bus, macOS distributed notifications, XPC, Plan 9's plumber and the Windows hook chain each cover a fragment. The bus is therefore an installable service, not an OS feature.

## 2. Goals and non-goals

### 2.1 Goals

1. **Decoupling.** A publisher announces events about its own domain and does not learn who listens. A listener knows a topic and its schema, never the identity of other listeners.
2. **Three modes.** Dispatch, collect and pipe are first-class, with semantics close to `@kuindji/reactive`.
3. **Consent.** Nothing flows without an explicit, revocable grant by the machine's owner, within limits the topic's publisher sets.
4. **Hosted listeners.** Listeners are small pieces of code the bus executes in a sandbox, under strict time limits. An application does not need to be running for its listener to run. The listener decides whether to wake its application.
5. **Agnostic delivery.** The bus does not know or care what a listener does, or what kind of program stands behind it (an app, a script, an AI agent). Its job is delivery according to consents.
6. **Traceability.** Every event can be traced back through the chain of events that caused it.
7. **Optional remote transport.** Events may cross machine boundaries through pluggable bridges. The bus core does not know where a bridge sends events.
8. **Transparency.** The bus is a separately installed, opt-in, documented service. Participating applications advertise their bus support. Nothing is hidden.
9. **Owner-made wiring.** The owner, or an assistant such as an AI agent acting for the owner, can connect participants that know nothing about each other, using only what the bus documents about them on this machine: no registry or shared standard of events is needed (§9.6, §13.6, §17.4).

### 2.2 Non-goals

- **Not an agent framework.** The bus has no notion of agents, prompts, tools or models.
- **Not a durable log or message broker.** No replay from offset, no consumer groups, no exactly-once. Events are short-lived notifications with an expiry.
- **Not a workflow engine.** Chains of reactions emerge from independent listeners. The bus does not define flows.
- **Not an RPC system.** Participants do not call each other's methods through the bus. The only directed operation is *wake* (§10), which hands a payload to a participant's declared entry point.
- **Not a replacement for OS IPC.** Apps that already integrate directly keep doing so.
- **Not multi-user.** One bus instance serves one OS user on one machine. Other OS users on the same machine run their own instances and cannot reach this one (§13.1).

## 3. Terminology

| Term | Meaning |
|---|---|
| **Owner** | The human who owns the OS user account the bus runs in. The only source of grants. |
| **Node** | One running bus instance: one per OS user per machine. |
| **Participant** | A program registered with the bus through a manifest: an application, a CLI tool, a bridge. Identified by a reverse-DNS **participant ID**. A participant may consist of several **components** (e.g. an app and its CLI), §5.3. |
| **Publisher** | The participant that declares a topic. Only the publisher may declare a topic in its namespace. |
| **Topic** | A named, schema-typed event channel declared by one publisher. |
| **Event** | One message on a topic, wrapped in an **envelope** (§7). |
| **Trigger** | Raising an event on a topic, in the topic's mode. |
| **Listener** | A unit of code that receives events of one or more topics. Every listener is **hosted**: it runs in the bus's sandboxed runtime, never inside a participant's app. A running app reacts to events through a listener that wakes it (§10). |
| **Automation** | A hosted listener the owner writes, not shipped by any participant (§9.6). |
| **Grantee** | A participant or an automation. Grants are held by grantees, never by individual listeners. |
| **Grant** | A recorded consent from the owner allowing a grantee one capability on one object (§11). |
| **Wake** | Delivery of a payload to a participant's declared wake entry, launching the participant if needed (§10). |
| **Bridge** | A participant that moves events between this node and something outside it (§14). |
| **Trace node** | Anything that can cause something else: an event, a wake, a notification, a notification action. Each has an ID (§12). |

Note the distinction between the **owner** (the human) and the **publisher** (the participant that declares a topic). Policy values use `publisher-only`, never "owner", for the latter.

## 4. Threat model

### 4.1 Assets

Event payloads (which can include mail and other personal data); grants and their integrity; wake entries (which can start costly or consequential work); the owner's attention (consent and notification flooding); the node key.

### 4.2 In scope

The bus MUST defend against:

1. **Sandboxed apps** of the same user (including Mac App Store apps) that try to read events, impersonate another participant, or exceed their grants.
2. **Registered participants** exceeding their grants: reading fields outside their granted views, waking entries they were not granted, flooding.
3. **Hosted listener code** trying to escape the listener sandbox or to exhaust the bus.
4. **Web pages** in the owner's browser trying to reach the bus over loopback.
5. **Other OS users** on the same machine.
6. **Remote nodes and bridges** sending forged, replayed or unauthorised events (§14).
7. **Hostile payload content** reaching the bus itself (oversized payloads, schema bombs). Payload content reaching *listeners* is the listeners' concern (§7.3).

### 4.3 Out of scope

Unsandboxed native code running as the same OS user with no restrictions. On Linux such code can read the user's files, attach to processes and replace the bus binary. On macOS it is more limited: other apps' containers are behind the App Data prompt, hardened-runtime processes refuse debugger attachment, and App Management guards installed apps. The bus must not weaken those protections by gathering protected data where any process can read it, so on macOS it encrypts the payload-like content it stores (§13.5), and `bkbus` returns such content only with the owner present (§13.6). Beyond that, the bus SHOULD make tampering detectable where the platform makes it cheap (§13.5), but does not claim to resist it. On Linux, where most applications run unsandboxed, this limits what "verified" can mean (§5.2).

This class includes **AI agent sessions** the owner runs unsandboxed, such as the sessions in §17, even though they read untrusted content (mail) and may be manipulated by it. The bus cannot stop such a session from doing anything the owner's account can do. It does make sure that the one thing that matters most to the bus, the owner channel, cannot be driven by such a session without the owner present (§13.2).

## 5. Participants and identity

### 5.1 Component keys and pairing

Every component of a participant holds an ECDSA P-256 **component key pair**, generated on first use and stored in the platform secret store (macOS keychain, where it MAY live in the Secure Enclave; Linux Secret Service, or a `0600` file when none is available). P-256 is used because Apple's native TLS stack (Security.framework, Network.framework) does not accept Ed25519 identities, and every other platform supports P-256. Identity on every connection is proven by this key (§13.3), on every transport.

A component becomes known to the bus through **pairing**. Pairing establishes identity and the launch target only; topics, listeners, wake entries and requests are submitted afterwards with `register` (§5.4) and approved as consent requests (§11.3).

1. **Enrollment window.** Over loopback TCP (§13.1), the bus accepts an unpaired connection only during an **enrollment window**. A participant asks for one by opening the URL `bearingkind-bus://enroll?key=<base64url SHA-256 of its public key>` (which only processes in the owner's own GUI session can do). Such a window is **key-bound**: it admits only a connection presenting that key, accepts one pairing request, and lasts 2 minutes; several key-bound windows may be open at once. Other processes, including other OS users' and bystander apps polling the port, cannot use a window they did not open. The owner can also open an **unbound** window in the Owner UI (for components that cannot open URLs); it lasts 2 minutes, accepts up to 3 pairing attempts, closes early when one is approved, and is exempt from the URL rate limit. Outside a window, unpaired TCP connections are closed without a prompt or notification. Over a Unix socket, which only the owner's UID can reach, no window is needed.
2. The component connects (probing every port of the discovery range, §13.1). The channel is established as in §13.3, with the component's key not yet pinned. The component sends `pair` with its participant ID, name, component name and launch target (Appendix B.2). A connection may have one active `pair`.
3. **Commit, then reveal.** The component sends a commitment `SHA-256(nonceC)` to a fresh random `nonceC`. The bus replies with its own fresh `nonceB`. The component then reveals `nonceC`, and the bus checks it against the commitment; on a mismatch it closes the connection. Both nonces are 32 bytes, sent as standard base64; every hash in pairing is computed over raw bytes, never over the base64 text.
4. **Join proof.** A component joining an unverified participant (§5.3) includes in `pairReveal` the value `HMAC-SHA-256(joinToken, "join" ‖ E ‖ busPublicKey)`, where `E` is the TLS exporter value (§13.3). This proves it holds an unconsumed join token for that participant without revealing the token, even to a program impersonating the bus. A join without a valid proof is discarded before it reaches the owner, and the token is consumed by the first valid proof.
5. Only now does the bus place a pairing request in the Owner UI's request queue (non-modal) and post one notification, so that requests that fail the commitment or join proof never reach the owner.
6. Both sides **independently** compute the 6-digit **pairing code** (§13.3) from the TLS exporter value, both nonces and both public keys; neither side sends the code to the other. Apps show it in their bus settings; CLIs print it to the terminal. Because the component committed to its nonce before seeing the bus's, a relay that runs two TLS sessions cannot search for values that make both sides show the same code: it gets one guess, with a one-in-a-million chance.
7. The owner confirms **on both sides** that the codes match: in the Owner UI (which shows the participant's verified attributes, §5.2, and its launch target, §10.2) and in the app or CLI, which then sends `pairConfirm`. The component pins the bus's key only after the owner confirms on the component side **and** it receives `paired { approved: true }`. A program that answered on a discovery port without being the real bus never gets a matching request into the real Owner UI, so the owner has nothing to confirm there and does not confirm on the component side either.
8. The bus records the component's public key.

Before pairing completes, an unpaired connection may send only `hello`, `pair`, `pairCommit`, `pairReveal`, `pairChallenge` (only to answer the challenge the bus issued on this same connection, §5.2) and `pairConfirm`, each at most 16 KiB, and only in this order: `hello`, `pair`, `pairCommit`, `pairReveal`, then `pairChallenge` when the pairing involves installation binding (one attempt; a wrong proof closes the connection), then `pairConfirm`. The `pairReveal` result says whether installation binding is required (`challengeRequired`). A `pairConfirm` sent before the owner has chosen the installation and the challenge proof has been verified is out of order and closes the connection; a component shows the pairing code only once its own `pairChallenge`, if required, has been accepted. Any message out of order closes the connection. A pairing that the owner has not confirmed on both sides within 5 minutes expires, its connection is closed, and its slot is released. The bus records the component's key and sends `paired { approved: true }` only after both confirmations (Owner UI and `pairConfirm`) arrive on the same live connection. Anything else fails with `not-paired`. A pairing request lives as long as its connection: if the connection closes, the request disappears from the queue.

**Lost confirmation.** If the connection drops after the owner approved but before the component received `paired`, the component keeps the bus key it saw in that session, the one whose code the owner confirmed, as a *tentative* key. On reconnect it accepts the bus only if the bus presents that same key, and the `hello` result tells it whether its own key is now paired. If it is, the component pins the tentative key. If not, pairing starts over.

**Proving the bus (macOS loopback).** Before its first pairing over TCP, a component cannot know that the program answering on a discovery port is the bus. A sandboxed app could listen there, register `bearingkind-bus://` and draw a look-alike window, most easily on a Mac where the bus is not installed. So a component that opens the enroll URL first lists the handlers of `bearingkind-bus://` (`NSWorkspace.urlsForApplications(toOpen:)`, so that another app registering the scheme cannot block pairing), checks them statically against the bus's code requirement (shipped in the SDK; a developer may override it) and uses one that passes, and opens `bearingkind-bus://enroll?key=<…>&nonce=<32 random bytes, unpadded base64url>` in exactly that installation (`open(_:withApplicationAt:configuration:)` with `allowsRunningApplicationSubstitution = false`, after checking with `NSRunningApplication.runningApplications(withBundleIdentifier:)` that no copy of the bus at another location is running; if one is, it stops and says so). The `pair` result then carries `busProof = HMAC-SHA-256(nonce, "bus" ‖ E ‖ busPublicKey)` for each nonce the window holds, and the component continues, and shows a pairing code, only if one of them is valid for its own nonce. If no installation passes the check, the component says the bus is not installed. Pairing that the owner starts in an unbound window of the Owner UI (§5.1 step 1) needs no proof, because the owner began it from the bus itself; components that cannot open URLs pair that way and rely on the two-sided code comparison, and the Owner UI says so. M1 includes a sandboxed Store build doing this, including with a second copy of the bus running from another location. If no handler can be checked, because App Sandbox denies the static check (for example for a bus installed outside `/Applications`), the component does not pair automatically: a nonce proof from an unchecked handler proves nothing about the bus. It tells the owner to install the bus in `/Applications` or to pair from the Owner UI of the installed bus, and pins no key from URL-initiated pairing until a proof from a checked installation arrives; owner-initiated pairing in an unbound window proceeds as described above. M1 determines whether the check works for a bus in `/Applications`, the documented install location.

Pairing proves that the program on the other end of the connection is the program the owner is looking at, independently of the transport. Pairing alone grants nothing beyond registration. Capabilities still need grants (§11).

Pairing requests are rate-limited: one per key-bound enrollment window and up to 3 attempts per unbound window over TCP, 5 per hour per process over Unix sockets, and 20 per hour in total. Windows the owner opens from the Owner UI are exempt from the hourly budgets, so a flood of `bearingkind-bus://enroll` requests from other programs cannot lock the owner out. A declined pairing is remembered by public key only and not re-offered for 30 days; a fresh key from the real app is not affected.

### 5.2 Verified attributes

Where the platform can tell the bus which program is connecting, the bus records **verified attributes** and checks them again on every connection:

- **macOS**: a code-signing team ID and signing identifier, established by checking the code (the peer's audit token on Unix sockets via `LOCAL_PEERTOKEN`, or the installation on disk, below) against a code requirement. There are two signature kinds, and the bus checks the one that applies:
  - **Developer ID**: `anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = "<team ID>" and identifier "<signing identifier>"`.
  - **Mac App Store**: Apple re-signs Store apps with its own leaf certificate, so the leaf's organizational unit is not the developer's team. The bus checks `anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.9] and identifier "<signing identifier>"` and takes the team ID from the validated signing information (`kSecCodeInfoTeamIdentifier` after a successful validity check).

  Both forms must also pass the signature properties listed under installation binding below. Reading the strings from a signature without checking a requirement is not verification. A Store app and its Developer ID-signed CLI belong to the same participant when their validated team IDs match; M1 includes this as an acceptance case with a real Store installation. Those properties make sure that a signed binary which accepts injected libraries does not count as verified. Because `LOCAL_PEERTOKEN` needs the raw socket descriptor, the bus serves its Unix socket with BSD sockets and a TLS 1.3 library that supports exporters, not through Network.framework. For loopback TCP, the bus MAY resolve the peer socket to a process of the same UID and check its signature; this resolution is racy and is used only as a hint that is shown to the owner, never as a verified attribute.
- **Linux**: a Flatpak application ID, read for the peer through its pidfd (`SO_PEERPIDFD`, Linux 6.5 and later; on older kernels every participant is unverified). The pidfd does not carry the app ID itself. The bus finds the peer's Flatpak instance and binds the peer to it: the peer must be the instance's `child-pid` (from `$XDG_RUNTIME_DIR/.flatpak/<instance-id>/bwrapinfo.json`) or a descendant of it, and share its mount namespace where the bus can read it. It then reads the app's metadata from the instance record (`$XDG_RUNTIME_DIR/.flatpak/<instance-id>/info`), not from inside the peer's file system, and confirms through the pidfd before and after reading that the process is still the same one, so a reused PID cannot be mistaken for it. A process in another sandbox that copies an instance's `.flatpak-info` into its own root therefore gains nothing. M3 confirms this binding against real Flatpak releases. A Flatpak app ID proves which installed application is connecting, not who developed it; the bus also records the installation (per-user or system), the full application ref (`app/<id>/<arch>/<branch>`), and the origin remote and its signing key, which it reads from the installation's Flatpak/OSTree metadata for the deployment named by `app-path` in `.flatpak-info` (`.flatpak-info` itself does not contain them; for apps installed from a local bundle without a remote, the label says "no origin"), and the Owner UI labels such participants "Flatpak app ID verified (origin: <remote>)", never with a developer name. If a later connection comes from a different installation, ref or origin, the bus treats it as a change of verification status (§5.3). Because the metadata comes from the instance record, a Flatpak app that makes itself non-dumpable (`PR_SET_DUMPABLE` 0) can still be identified, where its process ancestry can be read. Executable paths and hashes are not verified attributes: they change on every update, identify the interpreter rather than the script, and are trivially spoofed by same-user code. Snap is not supported in v1 (§19).

A participant is **verified** when all its components have verified attributes consistent with each other (§5.3). Otherwise it is **unverified**. Automations are always verified: their identity is the owner's.

What verification adds is **vendor provenance**: the bus knows which developer signed the code. Identity itself comes from pairing for every participant: an unverified participant is exactly the program the owner approved in a two-sided pairing, and the bus binds its namespace to its approved keys (§5.3). So unverified participants may hold every capability.

The Owner UI shows provenance as follows: for Developer ID builds, the organization name of the developer certificate next to the team ID; for Mac App Store builds, "Mac App Store, team <ID>", because Apple's re-signing leaves no developer name in the signature; for Flatpak, as described above. Verification binds a participant to a team on first use. It does not prove that the team is the vendor the owner expects. The Owner UI MUST label unverified participants on every screen that mentions them, and approval rows for `transform` and `export` to an unverified participant carry an additional warning that the developer could not be confirmed.

**Installation binding (macOS apps over TCP).** Sandboxed apps connect over loopback TCP, where the bus cannot read the peer's audit token. So every primary component that pairs over macOS loopback TCP is bound to an installed application, whose bundle ID MUST equal the participant ID, whether or not the participant wants to be woken; without that, a sandboxed app could pair under another app's participant ID before the real app does. A manifest's `launch` then decides only whether the bus may start it. Components without an application bundle pair as joins (§5.3) or over the Unix socket. The binding:

The sequence, which runs between steps 4 and 6 of §5.1:

1. The component's `pair` names the bundle ID it claims (its launch target). After the commitment check, the bus looks the bundle ID up with Launch Services and puts the request in the queue as **"an app claiming to be <name> (<bundle ID>)"**, with the name and icon of the installation(s) found. No challenge is sent yet.
2. The owner chooses the installation in the Owner UI (if Launch Services found only one, the owner confirms it). The bus checks its signature statically (`SecStaticCode` against the code requirement above). From now on, the participant's display **name and icon come from that installation**, never from `pair`.
3. The bus checks running copies with `NSRunningApplication.runningApplications(withBundleIdentifier:)`. If a copy at another location is running, it stops and tells the owner.
4. The bus opens `bearingkind-bus-challenge://pair?pairingId=<id>&challenge=<32 random bytes, unpadded base64url>` in that installation with `NSWorkspace.open(_:withApplicationAt:configuration:)`, `activates = false` and `allowsRunningApplicationSubstitution = false`, so that a running copy at another location cannot receive it. The participant app declares the URL scheme `bearingkind-bus-challenge` and, within 60 s, sends `pairChallenge` on the TLS connection that started the pairing with `proof = HMAC-SHA-256(challenge, "challenge" ‖ E ‖ componentPublicKey)`, where `E` is that connection's TLS exporter value (§13.3). The challenge itself never travels over TLS, so a relay between the app and the bus cannot pass installation binding with its own key. The app MUST ignore challenge URLs whose `pairingId` does not name a pairing it started and that is waiting for a challenge.
5. Only the chosen installation receives the URL, so a program that claims another app's bundle ID cannot answer it. If no valid proof arrives in time, the pairing fails: a primary component pairing over TCP must prove it is that installation. A joining component (a CLI, a helper) skips installation binding.
6. The owner then compares pairing codes (§5.1 step 6 onwards).

On every later TCP connection from the participant, the bus checks the recorded installation statically again before accepting it. If the check fails, the connection is refused with `identity-mismatch` and the participant is marked unavailable (§5.4), since an update may be in progress; a missing or moved installation is likewise unavailable until it returns or the owner chooses its new location (§10.2). When the owner chooses a new location, the bus admits the participant's next connection with its pinned key in a **rebinding** state, in which only `hello`, `ping` and `launchChallenge` are allowed; it sends `launchChallengePending` and binds the new installation as in §10.1. Normal access resumes only once the challenge proof and the static check of the new installation succeed; if either fails, the connection is closed and the participant stays unavailable. Only an installation that validates with a different signing identity, or that has lost the signature properties its verification rested on, is a change of verification status (§5.3). It re-checks what the pairing established, no more: for a verified participant, the code requirement and signature properties; for an unverified one (for example a TestFlight or development build), that the installation still exists at the recorded path with the same bundle ID and a valid signature under its own designated requirement. The conformance suite pairs, disconnects and reconnects an unverified build, and moves its installation. It MAY reuse an earlier result for up to 24 hours while the installation's path, the main executable's code-directory hash (which detects normal updates and re-signing, not tampering with sealed resources, which §4.3 leaves out of scope; the full check before each launch covers those) and the bundle's modification time are all unchanged, and always validates fully before a launch (§10.2).

A build that answers the challenge but fails the code requirement or the signature properties below (an Apple Development, ad hoc or TestFlight build, or one that allows library injection) pairs as **unverified**, and the Owner UI shows why. Its installation is still the approved launch target.

A participant that passes installation binding is **verified** with the installation's team ID and signing identifier, provided the static check also passes these signature properties:

- Developer ID apps: the hardened runtime flag (`kSecCodeSignatureRuntime`, which notarization already requires) and no `com.apple.security.cs.disable-library-validation` or `com.apple.security.cs.allow-dyld-environment-variables` entitlement.
- Mac App Store apps, which Apple does not require to use the hardened runtime: the `com.apple.security.app-sandbox` entitlement, neither of the two entitlements above, and evidence that library validation is in force: the code signature flags (`kSecCodeInfoFlags`) include `kSecCodeSignatureRuntime` or `kSecCodeSignatureLibraryValidation`. Library validation is a default of the hardened runtime, not of App Sandbox, so a Store build with neither flag pairs as unverified. M1 checks a Store build with the hardened runtime and one without.

This is how Mac App Store apps become verified. The M1 prototype must confirm that the challenge URL is delivered to a sandboxed app that is not running and one that is, and must verify a real Store build against these checks.

### 5.3 Identifiers, participant IDs and components

**Identifier grammar.** All identifiers are ASCII:

| Identifier | Grammar | Max length |
|---|---|---|
| participant ID | reverse-DNS: `[A-Za-z0-9]+(\.[A-Za-z0-9_-]+)+`, at least one dot; compared case-sensitively, but unique among paired participants case-insensitively | 128 |
| topic local name, wake entry name, view name, listener ID, automation ID, component name key | `[a-z0-9][a-z0-9._-]*` | 64 |
| topic name | `<participant ID>/<topic local name>`, or for automations `owner/<automation ID>/<topic local name>` | |

`/`, `@`, whitespace and control characters never appear inside an identifier, so topic names and `<participant>/<entry>` wake targets are unambiguous. The component key `primary` is reserved and cannot appear in `components`. The participant IDs `bus` and `owner` are reserved (and excluded by the grammar), as is every name starting with `@`. The view name `full` is reserved for the implicit view and cannot be declared.

**Display strings.** Names, descriptions, `reason` and `doc` strings come from participants and reach consent screens and notifications, so the bus treats them as untrusted:

- Length limits: `name` 64 characters, `description` 500, `reason` 200, `doc` 2 000. Throughout this document, a limit in characters counts Unicode scalar values, and a limit in bytes counts UTF-8 bytes.
- They are rendered as plain text. Control characters and bidirectional formatting characters are removed.
- Participant and automation names must be unique among all participants and automations after case folding and Unicode confusable folding (UTS #39 skeletons). A participant whose name collides is not refused: the Owner UI asks the owner for a local display name during pairing. Automation names that collide are refused. Names resembling the bus itself or the system ("bearingkind-bus", "System", "macOS", and so on) are refused.
- Wherever a participant's name is shown, its participant ID and verification status are shown next to it.

**Participant IDs and components.**

- The **primary component** of a verified macOS participant MUST have a signing identifier equal to the participant ID. Additional components (a CLI, a helper) MUST share the primary component's team ID and MUST be listed in the manifest's `components` by signing identifier.
- On Linux, a verified participant's ID MUST equal its Flatpak application ID; additional components follow the same rule within that sandbox.
- An unverified participant MAY use any participant ID not already bound (below).
- **Binding.** The first approved pairing binds the participant ID, and therefore its topic namespace, to a **binding identity**:
  - macOS, verified: the code-signing team ID;
  - Linux, verified: the Flatpak application ID;
  - unverified (any platform): the set of component public keys the owner has approved for the participant.

  A later pairing under the same ID that does not match the binding identity MUST be rejected and shown to the owner as a conflict. To the connecting component, a binding conflict, a refused name (§5.3) and a discarded join all look exactly like an owner's decline (for pairings without installation binding; with it, whether the challenge URL arrives can tell the difference): `paired { approved: false }`, sent after a random delay of 20 to 60 s, so a pairing attempt cannot be used to learn which participants are installed. The component shows that pairing did not complete and suggests checking the Owner UI. An unverified binding is never replaced automatically by a verified one. The owner must remove the old participant first.
- **One key per component.** Each (participant ID, component) has exactly one active key. A `pair` from a new key for a component that already has one is a conflict (handled like a binding conflict, below), unless the owner started **replace key** for it.
- **Joining.** A further component (a CLI, a helper) joins an existing participant through its own pairing, which the owner approves as a join: the screen says "TaskTray CLI wants to join TaskTray", not "new participant". A join must also be authorised by the participant itself:
  - For a verified participant, the component must match the binding identity (same team ID, signing identifier listed in `components`).
  - For an unverified participant, the primary component issues a one-time **join token** (`issueJoinToken`, at least 128 random bits so that it cannot be guessed offline from a join proof, valid for 10 minutes, single use; issuing a new token invalidates the previous one, so a participant has at most one), which the app shows in its bus settings and the owner gives to the joining component (for a CLI, e.g. `tasktray bus join <token>`). The joining component never sends the token; it proves possession of it in `pairReveal` (§5.1 step 4), so not even a program impersonating the bus learns it. Without a valid token, the bus discards the join request. Approving the join adds the component's key to the binding identity.

  This is how a sandboxed Mac App Store app and its separately distributed CLI become one participant.
- **Change of verification status.** If a participant's verification status or provenance changes (for example, a component that was verified no longer is, or a Flatpak's origin changes), the bus suspends all of the participant's grants, and every grant other grantees hold on its topics and wake entries, discards wakes held for it, and asks the owner to review them. The review shows the old and new status. A grant records the target's status and provenance at approval, so this is detected whichever side changed.
- **Renaming.** A manifest that changes the participant's `name` (where the name is not taken from the installation) is a consent request; the old name stays in use until the owner approves.
- **Replacing a key.** A component's key can be lost (reinstall, keychain reset, a new Mac; Secure Enclave keys never migrate). The owner can start **replace key** on an existing component in the Owner UI, with OS authentication. The component then pairs again as in §5.1, and on approval its new key replaces the old one in the binding identity. The participant keeps its grants, placements and KV.
- **Retiring a key.** Whenever a component key stops being valid (key replacement, a component dropped from the manifest, a join revoked), the bus closes every connection authenticated with that key in the same transaction, together with its `serve` registrations and its pending wake and action deliveries. Later operations from those sessions fail with `not-paired`.
- **Restored storage.** A backup may lack any of the bus's keys, and each is handled on its own. Without the **integrity key**, the consent store cannot be verified: the bus restores no grants, keeps the list of participants only as a suggestion for re-pairing, and every capability must be granted again. Without the **encryption key**, KV, the inbox and action records cannot be read: the bus reports them as lost and starts them empty. Without the **node key**, as described next, every pairing is invalid; this case alone keeps verified grants and KV. If the bus starts with a verifiable consent store but without its node key (for example, restored from a backup to a new machine), every pairing is invalid, because components pinned the old key and will refuse the new one in the handshake (§13.3). The bus keeps grants and KV as suspended, and marks every participant as needing re-pairing. On the component side the owner starts **pair with a restored bus** in the app's bus settings or the CLI; only that owner action makes the component drop its pinned key and pair again (§5.1), with numeric comparison on both sides. Until then `hello` reports `paired: false` for every component. A component that re-pairs with the same key as before is re-bound to its participant directly, without a join token. For a participant whose binding identity cannot match (an unverified participant whose components have new keys, for example because Secure Enclave keys do not migrate), the owner chooses in the Owner UI which waiting participant the new pairing replaces. The owner reviews the suspended grants before they resume. An unexpected bus key on an ordinary reconnect still fails.

### 5.4 Lifecycle

- **Management authority.** Only the primary component may call `register`, `unregister` and `setEnabled`. Other components (a CLI) never submit or change the manifest or bundle; they only pair (as a join) and then use the participant's topics, KV and grants. A participant therefore has one manifest version at a time, set by its primary component, and a CLI of a different version cannot overwrite it.
- `register` submits a manifest version and bundle (§9.5). A manifest version has a **label**, `manifest.version`, and a **content hash**, `SHA-256(JCS(manifest) ‖ bundleHash)`, where `bundleHash` is the bundle's 32-byte content hash (§9.5), that of an empty bundle when there is none. Registering the active label with the same content hash is a no-op and does not count against the rate limit (default 10 per hour per participant). Every `register`, no-op or not, counts against a separate budget of 64 MiB of submitted bytes per participant per hour, and calls are serialized per participant (§9.2), so repeating an identical registration cannot make the bus expand and hash bundles without limit. Registering a label that was already used, with a different content hash, fails with `immutable-version`. **Rollback**: re-registering a (label, content hash) pair the bus has recorded before is allowed, provided every topic it declares has the same mode and, for its `schemaVersion`, the same schema hash that the bus remembers for that version; topics then return to that older version, and wake entries likewise to their older `version` and contract, and grants follow the §6.5 and §10.1 rules for a version change. After a rollback, later manifests may keep the rolled-back `schemaVersion` or entry `version` unchanged; any changed topic or wake entry must take a version above the highest ever recorded for it. The bus remembers every version and contract hash of each topic and entry, so a version number never names two different contracts. The bus keeps only the active bundle on disk; earlier versions are remembered by hash. A new label installs as described in §9.5, and the bus records (label, content hash) in the audit log.
- **Removals.** A new manifest version that drops a topic or wake entry suspends the grants others hold on it for 30 days, as `unregister` does; re-declaring it within that time restores them after owner review. The bus remembers each topic name's mode and highest `schemaVersion` permanently, so a re-declared topic cannot change mode or reuse a version. A version that drops a component from `components`, or changes its `macosSigningIdentifier`, revokes that component's paired key.
- `unregister` removes a participant: its topics, listeners, KV namespace and the grants it holds. Grants other grantees hold on its topics or wake entries are suspended, not deleted, for 30 days. Its component keys are revoked and its connections closed, as for a retired key (§5.3). The **binding** of its participant ID is kept for the same 30 days: within that time, only the same binding identity (or the owner's replace-key flow) can register under the ID, and its re-registration restores the suspended grants after owner review.
- A participant has two independent switches, and is **active** only when both allow it:
  - `enabledByParticipant`, set by the participant with `setEnabled`. This is the API behind each app's own "BearingKind Bus" switch (§16). It is `true` after pairing, because pairing itself happens only once the owner turns the switch on.
  - `suspendedByOwner`, set by the owner in the Owner UI or the owner CLI, or by the bus itself (below). Participants cannot change it.
- While a participant is not active: it cannot publish, trigger on any topic (including shared topics of other publishers), wake, notify or use KV over the API; its topics accept no triggers from anyone; its listeners receive nothing and its queued events are discarded; its wake entries refuse wakes. Grants are kept.
- A participant whose primary component can no longer be found (macOS: the approved installation cannot be resolved, §10.2; Linux: the sandboxed application is uninstalled) is marked **unavailable**. Unavailable counts as inactive, but unlike `suspendedByOwner` it clears itself when the installation is found again (for example, after an update finishes). After 7 days unavailable, the Owner UI asks the owner whether to remove the participant.
- The Owner UI also offers a global pause. While globally paused, the bus accepts no triggers, wakes, notifications or KV operations, and runs no listeners; `act` calls of invocations already running are refused.
- While a participant is inactive or the bus is paused, its components may still call `hello`, the pairing methods, `register`, `unregister`, `setEnabled`, `issueJoinToken`, `grants` and `serve`; subscriptions and `serve` registrations take effect only once it is active again.

## 6. Topics and schemas

### 6.1 Topic names

A topic name is `<participant-id>/<local-name>`, e.g. `com.bearingkind.gmailtray/mail.received`. Only the participant bound to the ID prefix (§5.3) may declare a topic under it. Automations have their own namespace, `owner/<automation-id>/…` (§9.6). The `bus/` prefix is reserved for the bus (§15).

### 6.2 Topic declaration

Each topic declares:

- **mode**: exactly one of `dispatch`, `collect`, `pipe`. A topic never changes mode.
- **schemaVersion** and **schema**: the payload schema (§6.4). A collect topic also declares a **result schema**. For a pipe topic, steps produce payloads of the same schema.
- **views** (optional): named projections of the payload, each a list of top-level fields, e.g. `headers` = `["account", "from", "subject", "receivedAt", "threadId"]`. Every field named in a view MUST exist in the root schema's `properties`. A view is the unit of field-level consent. A topic always has the implicit view `full`.
- **policy** (§6.3).
- **doc**: a human-readable description of when the event occurs and what each field means. Consent screens show it.
- **examples** (optional): up to 3 example payloads, each validated against the schema at registration. Unlike the rest of a topic version, they may change with any manifest version; they never affect grants, and changes appear in the audit log. With `doc`, they are how the owner, or an agent working for the owner, learns to use a topic without any shared standard (§13.6).

### 6.3 Topic policy

The publisher declares the most that may ever happen on its topic. Grants can only narrow it.

| Policy field | Applies to | Values | Default |
|---|---|---|---|
| `triggerableBy` | all | `publisher-only` \| `granted` | `publisher-only` |
| `grantableViews` | all | per capability (`observe`, `respond`, `transform`, `export`), the views that may be granted | `["full"]` plus every declared view for the topic's own capability; none for `export` |
| `bands` | collect, pipe | the bands listeners may be placed in (§8.1) | `["normal"]` |
| `strategies` | collect | permitted collect strategies (§8.3) | all strategies compatible with the result schema |
| `maxListenerTimeoutMs` | all | upper bound for one listener invocation | the bus maximum for the mode (§8.5) |
| `maxTotalTimeoutMs` | collect, pipe | upper bound for a whole collect or pipe | the bus maximum for the mode (§8.5) |
| `pipe.onStepFailure` | pipe | `skip` \| `abort` | `skip` |
| `pipe.allowAbort` | pipe | whether steps may stop the pipe (§8.4) | `false` |
| `pipe.returnView` | pipe | the view of the final payload returned to a caller that is not the publisher | `full` |
| `collect.maxAnswerBytes` | collect | the largest answer, at most 64 KiB (§8.3) | 64 KiB |
| `exportable` | all | whether the topic's events may be granted to a bridge (§14) | `false` |

`triggerableBy: granted` makes a topic a shared channel: other grantees holding `trigger` may raise events on it. This is typical for collect topics ("who can answer this query?").

`pipe.onStepFailure: abort` requires `pipe.allowAbort: true`, because a failing step then stops the pipe.

### 6.4 Schemas

Schemas use a restricted subset of JSON Schema 2020-12 so that validating untrusted payloads cannot hurt the bus:

- `$ref` resolves only within the manifest and its bundle. Remote references are rejected at registration. Only a `$ref` in a **schema position** is a reference. The schema positions are: a resource root; the value of `items`, `contains`, `additionalProperties`, `propertyNames`, `not`, `if`, `then` or `else`; each element of `allOf`, `anyOf`, `oneOf` or `prefixItems`; and each member value of `$defs`, `properties`, `patternProperties` or `dependentSchemas`. Data, such as the values of `enum`, `const`, `default` and `examples`, is never searched for references, and a property named `$ref` under `properties` is a field name. A `$ref` value MUST be an RFC 3986 URI reference (non-ASCII and other characters RFC 3986 does not allow are percent-encoded) whose fragment is empty or an RFC 6901 JSON pointer. It MUST land on a schema: a resource root or a subschema in a schema position. A pointer into `enum`, onto a `properties` map itself or onto any other non-schema value is rejected at registration. Every resource that holds the root, or that a reference lands in, is checked as a whole. A reference cycle that does not consume input (a `$ref` reachable from itself without passing through `properties`, `additionalProperties`, `patternProperties`, `items`, `prefixItems`, `contains` or `propertyNames`) is rejected at registration. `then` and `else` lie on such a path only where their schema object has an `if`, since 2020-12 ignores them otherwise. Precisely: the nodes of the cycle graph are the schema positions, and its edges are `$ref` and the applicators that apply a subschema to the same instance location (`allOf`, `anyOf`, `oneOf`, `not`, `if`, `dependentSchemas`, and `then` and `else` beside an `if`). Containment in `$defs` is not an edge, since a definition applies only when referenced. A cycle in this graph that contains a `$ref` is rejected. The check covers every schema position of every checked resource, whether or not evaluation can reach it, so `{ "then": { "$ref": "#/then" } }` is rejected.
- `pattern` and `patternProperties` use a linear-time regular expression engine with RE2 matching semantics and a subset of RE2 syntax. `\d`, `\s`, `\w` and `\b` are ASCII classes, as in RE2 (`\s` is `[\t\n\f\r ]`). Under `(?i)`, `\d`, `\s` and `\w` are case-folded like any class, so `(?i)^\w$` matches U+212A KELVIN SIGN, while `\b` and `\B` keep their ASCII word test, so `(?i)^\b\w$` does not. The Unicode classes `\p{…}` and `\P{…}`, case folding under `(?i)` and the characters a group name may hold follow Unicode 16.0.0, whatever tables the engine carries: `^\p{L}$` matches U+1C89, which 16.0 added. The class names allowed are `Any` and the general categories `C`, `Cc`, `Cf`, `Co`, `Cs`, `L`, `Ll`, `Lm`, `Lo`, `Lt`, `Lu`, `M`, `Mc`, `Me`, `Mn`, `N`, `Nd`, `Nl`, `No`, `P`, `Pc`, `Pd`, `Pe`, `Pf`, `Pi`, `Po`, `Ps`, `S`, `Sc`, `Sk`, `Sm`, `So`, `Z`, `Zl`, `Zp` and `Zs`; as in RE2, `C` is `Cc`, `Cf`, `Co` and `Cs`, without the unassigned code points, so `^\p{C}$` does not match U+0378 (`Cn` itself is not allowed). `(?i)` uses simple case folding: two characters match when the `C` and `S` mappings of Unicode 16.0.0 `CaseFolding.txt` fold them to the same character. A group name holds characters of the categories `L`, `Nl`, `Mn`, `Mc`, `Nd` and `Pc`. Syntax RE2 rejects is rejected at registration, including nested counted repetitions whose product exceeds 1 000 (for each `{n}`, `{n,}` or `{n,m}`, its largest given bound, with a bound of 0 counting as 1, multiplied along the nesting; `(?:a{10}){101}` is rejected), and so is this RE2 syntax, which v1 leaves out because common linear-time engines read it differently: `\C`; octal escapes; a `\x{…}` escape naming a surrogate code point; a group name that does not start with an ASCII letter or `_`; `\p{…}` and `\P{…}` other than the names listed above; `\Q…\E`; an unescaped `{` that does not begin a counted repetition `{n}`, `{n,}` or `{n,m}` whose numbers have no leading zeros (write `\{` for a literal brace); and, in a bracket class, an unescaped `[` that does not open a POSIX class such as `[:alpha:]`, or an unescaped `&&`, `--` or `~~` (write `\&`, `\-` or `\~`). Stacked repetition operators (`a**`, `a{2}{3}`) are rejected, as in RE2. A repetition operator after a flag directive such as `(?i)` repeats the operand before the directive, as in RE2 (`a(?i){2}` matches `aa`), and it is rejected when that operand is already repeated (`a*(?i)*`), which RE2 accepts. `(?)` is a flag directive that sets no flag. `\<` and `\>` are the literal characters `<` and `>`, and an assertion may be repeated (`\b{2}`), as in RE2. Groups nest at most 100 deep. To bound the compiled size, each pattern weighs at most 1 000, and the patterns of the resources one schema checks weigh at most 10 000 together. A literal character, `.` and an assertion weigh 1. A class (a bracket class, a Perl class such as `\d` or `\W`, or `\p…` or `\P…`) weighs `max(1, ⌈u/16⌉)`, where `u` counts the UTF-8 byte-range sequences of the Unicode scalar values it matches. This is a canonical count by the rule below, not any engine's compiler output (RE2 has shortcuts for some ranges). Under `(?i)` the characters are taken after case folding, each item folded before it is negated, as in RE2. To count, each maximal range of code points is split around the surrogates and where the UTF-8 length changes (after U+007F, U+07FF and U+FFFF). A range within U+0000–U+007F is one sequence. A range from `s` to `e` of one longer length is one sequence when, for each `k` of 1, 2 and 3, either `s` and `e` differ only in their low `6k` bits or none of those bits is set in `s` and all are set in `e`. Otherwise it is split at the smallest failing `k`: after `s` with its low `6k` bits set when they are not all clear in `s`, and otherwise before `e` with its low `6k` bits cleared. Each part is then counted the same way. So `[a-z0-9_]` weighs 1, `\p{L}` 52 and `(?i)[\x{80}-\x{1E00}]` 2. An implementation MUST compile every pattern these limits admit. Measured, the worst such pattern found compiles to about 53 RE2 instructions per unit of weight, and RE2's default memory budget holds about ten times that. Concatenation and alternation add the weights of their parts, where each alternative of an alternation with two or more weighs at least 1, so `a|` weighs 2; a group, capturing or not, weighs 1 plus its contents, so an empty group `()` weighs 1; a flag directive such as `(?i)` weighs nothing. `*`, `+` and `?` count their operand once, and a counted repetition multiplies its operand by its largest given bound, except that `{0,}` counts it once, like `*`.
- The allowed keywords are exactly these:
  - core: `$schema` (only at a resource root, and only with the value `"https://json-schema.org/draft/2020-12/schema"`), `$ref`, `$defs`, `$comment`;
  - applicators: `allOf`, `anyOf`, `oneOf`, `not`, `if`, `then`, `else`, `dependentSchemas`, `prefixItems`, `items`, `contains`, `properties`, `patternProperties`, `additionalProperties`, `propertyNames`;
  - validation: `type`, `enum`, `const`, `multipleOf`, `maximum`, `exclusiveMaximum`, `minimum`, `exclusiveMinimum`, `maxLength`, `minLength`, `pattern`, `maxItems`, `minItems`, `uniqueItems`, `maxContains`, `minContains`, `maxProperties`, `minProperties`, `required`, `dependentRequired`;
  - annotations: `title`, `description`, `default`, `examples`, `deprecated`, `readOnly`, `writeOnly`, `format`, `contentEncoding`, `contentMediaType`.

  Each keyword's value MUST have the shape the 2020-12 meta-schema requires, and a schema is an object or a boolean. `$id`, `$anchor`, `$dynamicRef`, `$dynamicAnchor`, `$vocabulary`, `unevaluatedProperties`, `unevaluatedItems` and `contentSchema` are not supported in v1. Any other keyword is unknown, including draft-07 names such as `definitions` and `dependencies`. Unsupported and unknown keywords are rejected at registration.
- `multipleOf` is decided exactly: `x` is a multiple of `m` when `x / m` is an integer, computed on the shortest decimal forms of the two binary64 values (their RFC 8785 serializations), not by binary floating-point division. `0.3` is a multiple of `0.1`; `0.30000000000000004` is not.
- `format` is an annotation only; the bus does not validate it.
- **Resource URIs.** All schemas of a manifest version live in one URI space under the scheme `bundle:`, with hierarchical paths. A bundle file `schemas/task.json` is `bundle:/schemas/task.json`. Schemas written inline in the manifest are named after what they belong to, so that reordering the manifest changes no hash: `bundle:/.manifest/topic/<local name>/schema`, `bundle:/.manifest/topic/<local name>/result` and `bundle:/.manifest/wake/<entry name>/schema`. Bundle paths starting with `.manifest/` are rejected. References resolve by RFC 3986 against these URIs, so an inline schema refers to a bundle file by an absolute path (`{ "$ref": "/schemas/task.json" }`), and bundle files refer to each other by relative or absolute paths. A reference has no authority and no query. One with an authority or a scheme other than `bundle:` is a remote reference, and one with a query is rejected. It is resolved by RFC 3986 §5.2 in strict mode on its encoded form, against the referring resource's URI with that URI's path encoded as in §6.5. A reference that names the `bundle:` scheme must give an absolute path (`bundle:/…`); `bundle:x.json` is rejected. The resolved path and the fragment are then percent-decoded once, as UTF-8. The encoded path must not contain `%2F`, and the decoded path must not have a `.` or `..` segment, so each target has one path. The decoded fragment is an RFC 6901 pointer. A bundle file named `a%20b.json` is therefore referenced as `a%2520b.json`. `$id` is not allowed in v1 (rejected at registration), so base URIs are always these. Validation, schema hashes (§6.5) and the catalogue (Appendix E) use this one resource map; the conformance suite includes a fixture with its expected hashes.
- Schemas are limited to 64 KiB and 32 levels of nesting. Here and below, a serialized size is the UTF-8 byte length of the RFC 8785 serialization, so escapes in the submitted text do not count.
- Validation of one instance is bounded: instances nested deeper than 32 levels are rejected, and an instance whose evaluation costs more than 100 000 steps is rejected with `invalid-payload`. Validation and its cost start at the resolved root that hashing uses (§6.5), for payload, result and wake-entry schemas alike, so a root alias costs nothing; a `$ref` anywhere else costs its step. The cost does not depend on evaluation order or short-circuiting. It is the cost of these applications, each made even where the result is already known: every branch of `allOf`, `anyOf` and `oneOf`; `not`; `if` whenever present, and `then` or `else` as `if` selects; `dependentSchemas` for each member present; `$ref`; on an object, `properties` for each member it names that is present, `patternProperties` for each pair of pattern and member name that matches, `additionalProperties` for each member that no sibling `properties` names and no sibling `patternProperties` pattern matches, and `propertyNames` for each member name; on an array, `prefixItems` for each item at its index, `items` for each item past the sibling `prefixItems` length, and `contains` for every item. Each time a schema object is applied to an instance location, each of its keywords costs one step, except `$defs`, `$schema`, `$comment` and the annotations, which cost nothing; a boolean schema costs nothing. A keyword whose instance type it does not apply to costs just that step. These keywords add more, with `⌈x/64⌉` rounding up and lengths in bytes, so that no step pays for much more than 64 bytes read, or 64 bytes matched against 64 units of pattern weight:
  - `enum`: for every element, `max(1, ⌈max(m, i)/64⌉)`, where `m` and `i` are the RFC 8785 serialized lengths of the element and the instance; `const`: the same once, with `m` the length of its value, whatever that value is;
  - `uniqueItems: true` on an array of `n` items: `n(n−1)/2 + ⌈b/64⌉`, where `b` is the serialized length of the array (`uniqueItems: false` adds nothing). The check MUST take work linear in `b`, for example by hashing each item's serialization: comparing items pairwise can read a long shared prefix once per pair;
  - `pattern` on a string: `max(1, ⌈s/64⌉) × max(1, ⌈w/64⌉)`, where `s` is the UTF-8 length of the string and `w` the pattern's weight;
  - `minLength` and `maxLength` on a string: `max(1, ⌈s/64⌉)`, where `s` is the UTF-8 length of the string;
  - `patternProperties` on an object: for every pair of pattern and member name, matching or not, `max(1, ⌈s/64⌉) × max(1, ⌈w/64⌉)`, where `s` is the UTF-8 length of the name and `w` the pattern's weight;
  - `prefixItems` on an array: one for every entry applied, `min(p, n)` for `p` entries and `n` items, whatever the entries are;
  - on an object, `max(1, ⌈s/64⌉)` for every name occurrence listed below, where `s` is the UTF-8 length of the name: for `required`, each name it lists; for `dependentRequired`, each member name of its value and each name those members list; for `properties` and `dependentSchemas`, each member name of their value, whether the instance has that member or not; for `additionalProperties` and `propertyNames`, each member name of the instance;
  - `allOf`, `anyOf` and `oneOf`: one for every branch, on any instance.

  A validator may stop as soon as it knows the instance is invalid or the cost has passed the limit: both reject. The full cost and the 100 000-step limit are what every implementation agrees on, so whether an instance is accepted never depends on the implementation. The caller's step budget (§13.7) is debited with the steps the validator actually spent on the instance: the full cost for an accepted instance, and for a rejected one at most the full cost and at most 100 000, so implementations that stop at different points debit a rejected instance differently. At registration, an `enum` may have at most 1 000 members, and each `enum` member or `const` value at most 4 KiB serialized.

**Topic root.** The root of every payload schema MUST be `type: object` with its top-level fields declared in `properties`. Every top-level field's subschema MUST have a `description` saying what the field means. Because `description` is part of the field schema hash (§6.5), a new version that changes a field's meaning must change its description, and grants on that field are then suspended for the owner to review, as for wake entries (§10.1); the topic's `doc` says when the event occurs and can change without suspending anything. At the root, only `type`, `properties`, `required`, `additionalProperties`, `$defs`, `$schema`, `title` and `description` are allowed, and `additionalProperties` MUST be `false`. Root-level combinators and object-count constraints (`allOf`, `anyOf`, `oneOf`, `not`, `if`/`then`/`else`, `dependentRequired`, `dependentSchemas`, `minProperties`, `maxProperties`, `propertyNames`) are rejected at registration. Any constraint inside a field's own subschema is allowed. This makes projection well defined. Result schemas of collect topics have no views and are exempt from this rule; a result schema only has to be compatible with the strategies the topic permits (§8.3). Wake-entry schemas (§10.1) are exempt too, because a wake payload is never projected. Every other rule of this section applies to both. A root that consists only of a `$ref` into the manifest or bundle (as in the examples) is resolved first, and the rule applies to the schema it points to.

**View schema.** For each view the bus derives a view schema: `type: object`, the view's fields with their subschemas unchanged, `required` = the topic's `required` ∩ the view's fields, sorted in UTF-8 byte order and omitted when empty, `additionalProperties: false`. When the topic schema's root is a `$ref`, it is resolved first, and the view schema takes the resolved schema's `bundle:` URI as its base. `$anchor` is not allowed in v1. These rules make the view schema, and so its hash, the same on every implementation. References inside the copied subschemas keep resolving against the original schema resources (the root's `$defs` and other files of the bundle), as if the view schema had the original's base URI. So `#` names the original **document** root, a reference to the resolved root (`#/$defs/task`, say) names the original topic subschema, and neither ever names the view schema; a field may recurse through the root (`"parent": { "$ref": "#" }`). The view schema has its own key (§6.5): `view:` followed by the resolved root's key, for example `view:bundle:/schemas/task.json#` or `view:bundle:/schemas/defs.json#/$defs/task`. This key never equals a `bundle:` key. A view schema restricted to a subscription's effective field set has the same key. A projected payload validates against its view schema whenever the full payload validates against the topic schema. The conformance suite includes a case that projects a field using a bundled `$ref` and then changes the referenced definition, which must change the view schema hash.

### 6.5 Versions and immutability

- In v1 a topic has one active schema version at a time.
- Within a version, the schema, the views, the policy and `doc` are **immutable**. Any change, including adding an optional field or widening a view, requires a new version.
- `schemaVersion` MUST increase strictly for a topic, also across removal and re-declaration of the topic, except for a rollback (§5.4). The bus remembers every version seen per topic name with its schema hash.
- A new version suspends every grant referring to the topic until the owner re-approves it, except that an **unsuspended** grant MUST be carried over automatically if, for that grant, the new version is **no wider**. A grant that was suspended (for a change of verification status, an earlier widening version or any other reason) stays suspended across version changes and rollbacks until the owner reviews it. The consent screen for suspended grants shows what changed. No wider means:
  - for grants with a view: every field of the subscription's effective field set (§7.2) in the new version was in the grant's field list, with an unchanged **field schema hash** (below). A grant narrowed with `fields` therefore carries over as long as those fields keep their hashes, whatever else the view gains. The view-hash exception for `schemaVersions` (below) likewise compares the view schema restricted to the effective field set. A grantee has one grant per (capability, topic, view); when several of its subscriptions use the same view with different `fields`, the grant's field list is the union the owner approved, and a declined request is remembered with its sorted field list;
  - for `respond` grants, and for `trigger` grants on collect topics: the result schema hash is unchanged, and `collect.maxAnswerBytes` is not higher;
  - for `trigger` grants: the payload schema hash (of the whole topic schema) is unchanged;
  - for `transform` grants and pipe `trigger` grants: the fields of `pipe.returnView` are the same as recorded in the grant (`returnViewFields`; for a `trigger` grant, a subset is also fine) with unchanged field schema hashes;
  - the **policy fields relevant to the capability** are unchanged, except that `grantableViews` only has to still allow the grant's view. Relevant fields: for `observe`, `grantableViews.observe` and `triggerableBy` (who may supply the events); for `respond`, `grantableViews.respond`, `bands`, `strategies` and `triggerableBy` (who may ask); for `transform`, `grantableViews.transform`, `bands`, `pipe.allowAbort`, `pipe.onStepFailure`, `pipe.returnView` together with the fields and field schema hashes of that view (who receives the output, and which of it), and `triggerableBy`; for `trigger`, `triggerableBy` and `strategies` (for pipe `trigger` grants, `pipe.returnView` is compared by its fields, as above, not by its name). Policy values are compared as declared: a value the publisher left at its default is recorded symbolically (for example `bus-max`, `all-compatible`), so changing a bus-wide setting never invalidates grants.
- Carrying a grant over writes a new **grant revision** for the new version, with the current field list and hashes and a link to the original approval. The authorization procedure (§11.5) checks the current revision.
- A grant on the view `full` also covers every named view of the same topic: a grantee holding `full` may subscribe with a narrower view without a new approval.
- Listener code is written against particular schema versions, so each subscription declares `schemaVersions` (Appendix C). A subscription whose range does not include the topic's active version is **inactive**, and the Owner UI shows it, unless the derived view schema (§6.4) restricted to the subscription's effective field set (§7.2) has the same hash in the active version as in a version the range does include: then the listener sees the same fields under the same constraints, and the subscription stays active. `envelope.schemaVersion` still carries the active version, which may then be a number outside the declared range; `bkbus guide` and the SDK documentation warn against branching on it. For a collect topic the result schema hash and `collect.maxAnswerBytes` must also be unchanged, because the handler's answers must still be valid. This stops listener code written for one version from silently running on payloads of another, for example a filter on a field that no longer exists, without stopping it for changes it cannot see. When a publisher's update makes subscriptions inactive, the owner gets one notification listing the affected automations and listeners; the consent screen that re-approves suspended grants on that topic can also extend an automation's `schemaVersions`, as part of the same approval.
- **Schema hashes.** Hashes are kept per field (the field's subschema with its references) and per whole schema. A schema hash is SHA-256 over the RFC 8785 (JCS) serialization of an array of pairs `[key, schema]`. The first pair is the hashed subschema itself. The pairs of every schema it transitively references follow, sorted by key in UTF-8 byte order. Each key appears once: a subschema that references itself, directly or through others, appears only in first place. Only references in schema positions count, and the search for them walks only schema positions (§6.4). The key is the resource's `bundle:` URI (§6.4), `#`, and the RFC 6901 JSON pointer of the subschema in URI-fragment form (the root is `<uri>#`). Pointer tokens are escaped (`~` → `~0`, `/` → `~1`). Then, in the URI's path and in the fragment, every UTF-8 byte that is not an RFC 3986 unreserved character, a sub-delim, `:`, `@` or `/` is percent-encoded with uppercase hex digits, and nothing else is encoded. A reference is resolved, percent-decoded and encoded again this way, so two references to the same target give the same key. A view schema (§6.4) is hashed the same way: its own pair, under its `view:` key, comes first. Before hashing, a root that is exactly `{ "$ref": … }` (no other member) is resolved, repeatedly, for payload, result and wake-entry schemas alike, so its whole-schema hash is that of the schema it points to. A root with any other member is hashed as written, since a sibling keyword can add assertions. Resource URIs are the `bundle:` URIs of §6.4, so references into other files are covered and the keys are the same on every implementation. References are left as they are and never expanded inline, so recursive schemas hash in finite time.
- Each grant records the field list of its view with each field's schema hash, the payload and result schema hashes where relevant, and the relevant policy fields as declared (§11.2).
- When a new version becomes active, queued dispatch events of the superseded version are discarded and the drops recorded. Every event is delivered against the version it was published in, or not at all.

## 7. Events and the envelope

### 7.1 Envelope

```json
{
  "id": "01JEXAMPLE7Q4Z9V5W6X7Y8Z9A0",
  "topic": "com.bearingkind.gmailtray/mail.received",
  "schemaVersion": 1,
  "mode": "dispatch",
  "source": { "node": "n_7f3a…", "participant": "com.bearingkind.gmailtray", "verified": true },   // verified through installation binding (§5.2)
  "time": "2026-12-05T11:40:02.113Z",
  "expiresAt": "2026-12-05T11:55:02.113Z",
  "trace": { "traceId": "4bf92f3577b34da6a3ce929d0e0e4736", "generation": "g_01JEXAMPLE", "causedBy": null, "hops": 0, "chain": [] },
  "payload": { },
  "signature": null
}
```

| Field | Set by | Notes |
|---|---|---|
| `id` | bus | ULID, unique per node. With `source.node`, globally unique. |
| `topic`, `schemaVersion`, `mode` | publisher / bus | The bus validates the payload against the schema and rejects invalid events. |
| `source` | bus | Never taken from the publisher's claim. `participant` is a participant ID or `owner/<automation-id>`. `verified` reflects §5.2. |
| `time` | bus | Acceptance time. |
| `expiresAt` | publisher, bounded by bus | Dispatch: default 15 minutes, maximum 24 hours. The bus MUST NOT deliver an expired event, including from queues (§8.2) and retries. Collect and pipe: `time` + the effective overall timeout, for information only: the overall deadline runs on the monotonic clock (§8.5), so after the machine sleeps a step may legitimately see an `expiresAt` in the past. The bus does not check `expiresAt` for collect and pipe positions. |
| `trace` | bus | `{ traceId, generation, causedBy, hops, chain }`, §12. |
| `payload` | publisher | At most 64 KiB serialized. Larger content is referenced by an ID that the publisher resolves (§7.4). |
| `signature` | bus | Present only on events that crossed a bridge (§14.2). |

### 7.2 What listeners receive

A listener receives the envelope with `payload` projected to the view its subscription names (which the grantee's grant must cover, §6.5; a grant on `full` covers every view, but delivery still uses the subscription's view), further narrowed to the subscription's `fields` when it gives them. The effective field set (`fields`, or else the view's fields) is what is authorised (§11.5 step 7), delivered, patchable in a pipe step, and compared for carry-over (§6.5). The §17.4 fixture checks that the handler never receives `fromAddress`. `fields` lets a consumer, such as an automation, ask for less than any view the publisher declared; the consent row and the grant's field list show only those fields, and the projection uses the view schema restricted to them, and with `trace` reduced to `{ traceId, hops }`; `signature` is never delivered to listeners. Listeners do not see upstream event IDs; the full trace is the owner's (§12.4).

### 7.3 Provenance

`source` is always truthful: the bus sets it and checks it. Deciding how far to trust payload *content* (for example, text from an email that ends up in an AI agent's prompt) is the listener's responsibility, not the bus's.

### 7.4 References in payloads

A payload may carry references (a thread ID, a file ID) that the receiving program resolves elsewhere, for example through the publisher's own API. The bus's view grants govern only the payload itself. Whoever serves the referenced data is responsible for authorising access to it.

## 8. Delivery modes

### 8.1 Eligibility and order

For a trigger on topic *T*, the eligible listeners are those subscribed to *T* whose grantee holds the topic's capability (`observe` for dispatch, `respond` for collect, `transform` for pipe) on *T* for the view named in the subscription. A subscription to a view its grantee does not hold is inactive and shown as such in the Owner UI.

Where order matters (collect results and pipe), listeners are ordered by:

1. **band**: `first`, `normal` or `last`, mirroring `alwaysFirst`/`alwaysLast` in `@kuindji/reactive`. A listener *requests* a band per subscription in its manifest. The request is shown on the consent screen and must be in the topic's `bands` policy. The owner may move the listener to another permitted band at any time.
2. within a band, an **owner-defined order**, editable in the Owner UI. New listeners are appended.

A grantee may have at most one listener subscribed to a given collect or pipe topic. On those topics, a subscription that is new, or that requests a band other than its current one, needs owner approval of its placement even when the grantee already holds the grant, so a code update (§9.5) cannot move a grantee ahead of others or add answers without the owner seeing it.

The bus stores the owner-approved **placement** (band and position) per (listener, subscription), separately from grants. A manifest update keeps the stored placement, including owner overrides. If the update requests a different band, the request waits for owner approval, and the listener keeps its old placement until then. Placement changes are recorded in the audit log.

### 8.2 Dispatch

- `publish(topic, schemaVersion, payload)` returns once the bus has validated and accepted the event. It does not wait for listeners.
- Every trigger (`publish`, `collect`, `pipe`, and `publish` from hosted code, §9.3) names the `schemaVersion` the caller wrote the payload for. If it is not the topic's active version, the trigger is refused with `schema-version-conflict` (after the grant check, §11.5 step 8) before anything is accepted. A payload is therefore never relabelled with a version its author did not intend, for example when an older CLI runs beside an updated app.
- The publisher must be the topic's publisher, or hold `trigger` on a topic with `triggerableBy: granted`.
- Each eligible listener has a **delivery queue**. Queues are held in memory, bounded per listener at 1 000 events and 4 MiB of payload by default (payload bytes as projected to the listener's view), and by the node-wide budgets in §13.7. Each subscribed topic gets an equal share of the bound; on overflow the bus drops the oldest event of the topic using the most of the queue, so one busy topic cannot push out other publishers' events. Drops are recorded in the trace log.
- A listener's **dispatch** invocations never overlap: the next event is delivered after the previous invocation completed, failed or timed out. While a retry waits for its backoff, nothing runs for the listener; the waiting is done outside the runtime, so it does not block the listener's collect, pipe or notification-action invocations. Different listeners run concurrently, within the per-grantee and node-wide limits on in-flight invocations (§13.7).
- When a listener's invocation rate limit (§13.7) is reached, further events wait in its queue rather than being dropped, subject to the queue bounds and to expiry.
- Each attempt to deliver an event to a listener is a **delivery** with its own `deliveryId`, bound to the listener. `envelope.id` stays the same across deliveries of one event, for de-duplication.
- A failed or timed-out delivery is recorded and not retried, unless the listener declares `retry: { max: n }` with n ≤ 3. Then it is retried after 1 s, 5 s and 25 s. Retries block the listener's queue, which preserves per-listener order. An invocation refused downstream (§8.6) is retried only for transient refusals (`rate-limited`, `overloaded`, `not-running`), never for `not-granted`, `hop-limit`, `participant-disabled` or `bus-paused`. An event that expires while waiting is dropped.
- Dispatch is **best effort**. Accepting an event does not guarantee that any delivery is attempted: queue overflow, expiry, revocation and restarts can discard it first. Once delivery is attempted, the listener gets at most 1 + `retry.max` attempts. A timed-out attempt may already have had side effects, so listeners that declare `retry` MUST be idempotent with respect to `envelope.id`.
- Queues do not survive a bus restart. On a graceful shutdown the bus records the number of undelivered events per listener in the trace log.

### 8.3 Collect

`collect(topic, schemaVersion, payload, { strategy, timeoutMs })` returns:

```ts
type CollectResult<R> = {
    value?: StrategyValue<R>;          // see the table below; absent when the strategy yields nothing
    responses: { index: number; value: R }[];   // index = opaque position in listener order
    responsesTruncated: boolean;       // responses was cut at the 1 MiB limit (value is not affected)
    eligible: number;                  // positions snapshotted when the collect was accepted
    answered: number;
    abstained: number;                 // listeners that chose not to answer
    timedOut: number;                  // includes positions still waiting for a slot at the deadline
    failed: number;
    cancelled: number;                 // stopped early because the value was already determined
    droppedFromValue: number;          // answers left out of value by the 1 MiB limit (all, concat)
    complete: boolean;                 // see below
};
```

A listener **answers** by returning a value, or **abstains** by returning `abstain` (hosted, §9.3; `undefined` in the JavaScript binding) Abstaining is not a failure. Answers are JSON values; `null` is an answer.

- The caller must be the topic's publisher, or hold `trigger`. Consent screens describe `trigger` on a collect topic as **"can ask, and receives the answers of every responder"**. Consent screens for `respond` say who may ask: the publisher only, or any grantee holding `trigger`.
- Collect handlers **compute, they do not act**. In a collect handler the `act` operations (`wake`, `publish`, `notify` and KV writes) are refused (§9.3). This makes concurrent invocation and early cancellation safe.
- When the bus accepts a collect, it snapshots the eligible listeners as numbered **positions** in listener order. Every position ends with exactly one outcome: answered, abstained, timed out, failed or cancelled. A position still waiting for a slot (§13.7) when the overall deadline passes counts as timed out.
- All eligible listeners are invoked concurrently, within the per-grantee and node-wide slot limits.
- **Reply memory.** When it accepts a collect, the bus reserves reply memory for every position: the number of positions times the topic's maximum answer size (64 KiB, or less if the topic declares `collect.maxAnswerBytes`). If the node's reply budget (§13.7) cannot hold the reservation, the collect is refused with `overloaded` before anything is invoked. An accepted collect therefore never runs out of reply memory, and nothing is ever discarded by arrival order.
- A `timeoutMs` above the topic's `maxTotalTimeoutMs` is clamped to it, not rejected. If the caller's connection closes, the bus cancels the collect (or pipe) and records it; nothing is returned. `timeoutMs` is the overall deadline, bounded by the topic's `maxTotalTimeoutMs`; when the caller omits it, it is the topic's `maxTotalTimeoutMs`. Time an invocation spends waiting for a free slot (§13.7) counts against the overall deadline. Each invocation also has its own per-listener deadline (§8.5). Listeners still running when the overall deadline passes are cancelled and counted in `timedOut`.
- Each answer is validated against the result schema. Invalid answers count as `failed`.
- The caller does not learn which listener gave which answer. `index` is the listener's position in listener order. It does not name the listener, though it stays the same between calls while the set of listeners is unchanged. The owner can see the mapping in the trace log.

Strategies, evaluated over the successful answers in listener order:

| Strategy | `value` | Requires result schema | No answers |
|---|---|---|---|
| `all` | array of answers | any | `[]` |
| `first` | first successful answer | any | absent |
| `last` | last successful answer | any | absent |
| `firstNonEmpty` | first answer that is not `null`, `""`, `[]` or `{}` | any | absent |
| `merge` | shallow merge of object answers, later wins | `type: object` | `{}` |
| `concat` | concatenation of array answers | `type: array` | `[]` |

`first` and `firstNonEmpty` wait only for the listeners ahead of the deciding answer: once every listener earlier in the order has finished, failed or timed out, the bus returns and cancels the rest. `last` likewise for listeners later in the order.

A result schema is compatible with `merge` only if its root, after resolving a root `$ref`, has `"type": "object"`, and with `concat` only if it has `"type": "array"`; a type array or a root combinator makes it incompatible with both. The bus rejects a topic declaration whose `strategies` include a strategy incompatible with its result schema, and rejects a collect call using a strategy not in `strategies`.

`responses` contains every successful answer received before the bus returned, in listener order, including answers received from listeners after the deciding one before they were cancelled. `complete` is `true` when every **position** whose answer could have affected `value` under the strategy answered or abstained: for `first` and `firstNonEmpty`, every position up to and including the deciding one; for `last`, every position from the deciding one on; for the other strategies, every eligible position, including any that never got a slot. Cancelled positions whose answers could not have changed `value` do not make a result incomplete. For `first`, `last` and `firstNonEmpty` with no deciding answer, every position could have decided, so `complete` is `true` only if no position failed or timed out. In every case `complete` is also `false` when the 1 MiB limit cut or removed `value`.

Each answer is limited to 64 KiB; a larger answer is `failed`. Arrival order never affects `value`. For `first`, `last` and `firstNonEmpty`, `value` is a single answer and is never affected by size limits. For `all` and `concat`, `value` is limited to 1 MiB; if it would exceed that, the bus includes answers in listener order while the total fits, sets `complete: false`, and counts the answers left out in `droppedFromValue` (they still count as answered). For `merge`, where later answers win, truncating would silently change the result, so if the merged value would exceed 1 MiB the result has no `value` and `complete: false`. Separately, `responses` (diagnostic) is cut at 1 MiB in listener order and `responsesTruncated` is set. The bus buffers answers within the node's reply budget (§13.7).

The result schema validates each answer. The aggregated `value` of `all`, `concat` and `merge` is not validated against it.

**Hosted only.** Every listener runs in the bus (§9.1), so the bus enforces that collect and pipe handlers compute and do not act, and terminates every invocation at its deadline. An app that wants to react to an event while running does so through a listener that wakes it (§10.2), which also works when the app is not running.

### 8.4 Pipe

`pipe(topic, schemaVersion, payload, { timeoutMs })` returns:

```ts
type PipeResult<P> = {
    value: P;
    aborted: { atIndex: number; reason?: string } | null;   // reason ≤ 256 bytes; given only to the publisher or when returnView is full
    steps: ("modified" | "unchanged" | "skipped-timeout" | "skipped-error" | "skipped-invalid" | "skipped-refused" | "aborted" | "not-run")[];  // in listener order
};
```

- The caller must be the topic's publisher, or hold `trigger`. A caller that is not the publisher receives `value` projected to the topic's `pipe.returnView`.
- Consent screens make the return path explicit. For `trigger` on a pipe topic: **"can send data through this pipe and receives the result (view: …)"**. For `transform`: **"your changes are seen by later steps whose view includes the changed fields, and go to the publisher and to any app allowed to trigger this pipe (fields: …)"**, listing the fields of `pipe.returnView` (or "…and go only to the publisher" when `triggerableBy` is `publisher-only`).
- Pipe handlers, like collect handlers, compute and do not act (§9.3).
- Listeners run **sequentially** in listener order. Each receives the current payload projected to its subscription's view (§7.2), and may patch only fields of that view. It returns one of:
  - an object containing some or all of the view's fields. Fields present replace the current values; fields omitted are unchanged. A field is cleared by setting it to `null` where the schema allows it, and removed by naming it in the step's `remove` list, which may name only fields of the view that the schema does not require. An object containing any field outside the view is invalid output (`skipped-invalid`). Output must be a JSON object (a hosted handler returns it as JSON text, §9.3). A step's output is limited to 64 KiB serialized, and so is the merged payload; larger output is invalid. The step is `modified` if the merged payload differs from its input (compared by RFC 8785 serialization), otherwise `unchanged`.
  - `unchanged` (`ctx.UNCHANGED` in the JavaScript binding).
  - `abort(reason)` (`ctx.abort(reason)`), only if the topic's `pipe.allowAbort` is `true`.
- After merging a step's output into the full payload, the bus validates the result against the topic schema. Invalid output is a step failure.
- On a step failure (error, timeout, invalid output): with `pipe.onStepFailure: skip`, the step's input passes on unchanged. With `abort`, the pipe stops: the step's status records the actual failure (`skipped-timeout`, `skipped-error` or `skipped-invalid`), `aborted` is `{ atIndex }` without a `reason`, `value` is the step's input, and the remaining steps are `not-run`.
- On abort, `value` is the input of the aborting step, and the steps after it are `not-run`. `aborted.reason` is truncated to 256 bytes at a UTF-8 character boundary and returned only to the publisher, or to other callers when `pipe.returnView` is `full`, so that a step cannot pass data from its view to a caller who may not see it.
- **The overall deadline takes precedence** over `pipe.onStepFailure`. When it passes, the active step is cancelled and marked `skipped-timeout`, steps not yet started are `not-run`, `aborted` is `null`, and `value` is the current payload (the active step's input). A step's own deadline expiring before the overall deadline is a step failure and follows `pipe.onStepFailure`.
- On topics with `pipe.allowAbort: true`, consent screens for `transform` state **"can stop this data from going through"**. All `transform` rows are visually distinguished and need a separate confirmation (§11.3).

### 8.5 Timeouts

Every listener invocation has a hard deadline: the smallest of the listener's declared `timeoutMs`, the topic's `maxListenerTimeoutMs`, and the bus maximum for the mode. Invocations are terminated at the deadline. `notificationAction` handlers (§10.4) use the dispatch limits.

| Mode | Default per listener | Bus maximum per listener | Bus maximum overall |
|---|---|---|---|
| dispatch | 1 000 ms | 5 000 ms | n/a |
| collect | 500 ms | 5 000 ms | 10 000 ms |
| pipe | 500 ms per step | 5 000 ms per step | 10 000 ms |

The owner may change these values. The short defaults are deliberate: a listener's job is to decide quickly and wake its application (§10) for anything longer.

Modules are compiled when they are registered or approved, under the deterministic limits of §9.2, and cached; a module that fails to load suspends its listener. Because every invocation runs in a fresh instance (§9.2), a component's initialization, and a JavaScript module's top-level code, run on every invocation, and that time **counts** against the invocation's deadline.

**Clocks.** Deadlines, backoff and rate-limit windows use a monotonic clock that does not advance while the machine sleeps, so a laptop waking up does not fail every in-flight invocation. Only `expiresAt` and expiry of tokens, records and grants use the wall clock.

An invocation's deadline starts when the invocation starts, not when the event is queued. Waiting for a free slot (§13.7) counts against an event's expiry and against the overall deadline of a collect or pipe, but not against the listener's own deadline.

### 8.6 Circuit breaker

A listener that fails 5 times in a row is suspended for a cool-down (1 minute, doubling on each further trip, up to 1 hour). After the cool-down one invocation is let through; if it succeeds, the listener resumes. The bus notifies the owner only after the third consecutive trip, and from then on the listener stays suspended until the owner resumes it. Failure streaks, cool-downs and trip counts are kept per (grantee, listener ID), across worker restarts and code updates.

- A failure is one event, collect or pipe invocation, or notification action that ended in error, invalid output, or a timeout **at the listener's own deadline**. Cancellation because a collect or pipe's overall deadline passed, or because the value was already determined, is not the listener's fault and does not count. For a dispatch event with `retry`, the event counts as one failure only once all retries are exhausted.
- An invocation that fails (with an error or a trap) after its last `act` call was refused with `rate-limited`, `overloaded`, `participant-disabled`, `not-running`, `bus-paused`, `hop-limit` or `not-granted` is **refused downstream**. The bus decides this from its own record of the calls, so it applies to components and JavaScript alike; the conformance suite runs both `lupe-mail` fixtures against a disabled target. Such an invocation is recorded, and the Owner UI and the owner CLI show a count per listener and automation, but it does not count towards the breaker. A target that is switched off or over its limit is not the listener's fault. The first time each day that an automation is refused downstream, the owner is notified, within the interruption budget (§12.3).
- Refusals that are not the listener's fault (hop, repetition and rate limits, revocation, overload) do not count, and neither does a valid answer left out because the 1 MiB `value` limit was reached. In collect results they count as `failed`. In pipe results the step is `skipped-refused`, which always passes its input on unchanged, even under `pipe.onStepFailure: abort`.

## 9. Listeners

### 9.1 Kinds

Every listener is hosted: the bus executes it, whether or not any participant's app is running. There are two kinds, which differ only in who writes them:

- **Automation**: a listener the owner writes (§9.6). This is the main way participants are wired together. An app only has to publish its events and declare its wake entries; the owner, or an agent acting for the owner, writes the listeners that connect it to other apps (§17.4). This works as soon as an app publishes, without waiting for other apps to adopt anything.
- **Participant listener**: code a participant ships in its listener bundle (§9.5), for apps that integrate further with the bus.

There are no listeners inside participants' apps. A running app reacts to events through a listener that wakes it (§10.2) or notifies the owner (§10.4). The bus therefore runs every listener itself, with an enforced deadline, no ambient capabilities and per-invocation isolation.

The router treats both kinds the same.

### 9.2 Runtime

**Listener interface.** Hosted listeners are WebAssembly components. What a listener can call, and what it must provide, is defined once, independently of any programming language, as a WIT package of the WebAssembly Component Model: `bearingkind:bus@1.0.0` (Appendix D). That package is the normative listener contract. A listener module in a bundle (§9.5) is one of:

- **A component** (`.wasm`): a WebAssembly component that implements a world of `bearingkind:bus` (Appendix D.1). Any toolchain that produces components can build one, for example Rust (`wasm32-wasip2`), C and C++ (wasi-sdk) or Go (TinyGo). Authors generate bindings from the WIT package.
- **A JavaScript module** (`.js`, ES2023): run by the bus's built-in **JavaScript runtime**, a component shipped with the bus that embeds QuickJS-ng and implements the listener interface on behalf of JavaScript source, through the JavaScript binding (§9.3). TypeScript is compiled to JavaScript before bundling.

JavaScript is one supported way to write listeners, not a privileged one: the JavaScript runtime is itself a component with the same imports as any other, and a JavaScript listener can do nothing a component cannot. It exists because it keeps bundles small, needs no build step for an automation typed into the Owner UI, and is compiled once with the bus rather than once per bundle.

**Why components and WIT.** The alternatives considered:

| Option | Assessment |
|---|---|
| **WebAssembly components with a WIT world** (chosen) | A language-neutral contract in a published interface language, with binding generators for many languages. A component can reach only the imports the host links, so it has no ambient capabilities. Memory limits and interruption apply per instance, and instantiating fresh per invocation is cheap. One portable module serves every OS and CPU. Costs: authors need a component toolchain, and languages that embed a large runtime (Python, SpiderMonkey-based JavaScript) produce components larger than the bundle limits (§19). |
| A JavaScript engine only (Draft 1.0: QuickJS-ng in the worker) | Simplest, but ties every listener to JavaScript or TypeScript. Kept as one binding, now running inside the Wasm sandbox. |
| Native executables per listener, speaking JSON over stdin and stdout | Any language, but bundles would carry binaries per OS and CPU, arbitrary native code would run in the worker with only the OS sandbox around it, and per-invocation memory limits and fresh state would cost a process per invocation. |
| Several embedded interpreters (JavaScript, Lua, Python) | Each engine is another parser and runtime to sandbox and audit, and the bus would still decide which languages exist. |
| V8 isolates | Fast, but JavaScript only (WebAssembly without the component model has no interface language), and a much larger engine. |

**Engine.** The reference engine is **Wasmtime**, with component-model support. All functions of the listener interface are synchronous. v1 hosts components built against WASI 0.2 (0.2.0 or any later 0.2.x, linked semver-compatibly), for example with the Rust target `wasm32-wasip2`. WASI 0.3, which replaces `wasi:io` streams with component-model asynchronous types, is not supported in v1 (§19). In v1 the worker runs listener code with **Pulley**, Wasmtime's portable interpreter, and never generates native code at run time:

- On macOS, Wasmtime makes compiled native code executable by changing anonymous memory with `mprotect`, not through `MAP_JIT`. Under the hardened runtime that requires the `com.apple.security.cs.allow-unsigned-executable-memory` entitlement, which the worker does not have (below). With Pulley no executable memory is created, so the worker keeps its single entitlement. Pulley needs no executable mappings, and the worker's signing configuration MUST prevent execution of unsigned native code the worker writes (amendment 0002). On Linux, the seccomp filter refuses every request for executable memory.
- Pulley is roughly ten times slower than native code. Listeners are short filters, and the M1 acceptance test (below) measures the overhead against the timeouts of §8.5. Native compilation is an open question (§19).

**Worker processes and OS sandbox.**

- Listeners run in **worker processes** separate from the bus process, **one worker process per grantee** (participant or automation), each with its own channel to the bus. A memory-safety bug in the engine can therefore expose only that grantee's own data and authority. Workers receive listener code and events only over that channel; they never read bundles or bus storage from disk.
- **macOS worker.** The worker is a separately signed helper executable, with the hardened runtime that notarization requires, its own bundle identifier and exactly one entitlement, `com.apple.security.app-sandbox`: no network, file-access, Apple-event, keychain-sharing, executable-memory or inheritance entitlements. The bus closes every inherited descriptor except the channel before exec.
  - App Sandbox confines the worker to its own container. Programs it could spawn inherit the same sandbox and gain nothing. It cannot read the bus's storage, which lives outside any container (§13.5), or the bus's keychain items, which are in an access group the worker's signature does not have. Keychain access groups in a Developer ID (non-App-Store) app require the bus to embed a Developer ID provisioning profile; the bus distribution does so.
  - All workers share one container, because they share one signing identity. Workers need no files, so none is created in the container; whenever a worker exits, the bus removes anything in the container that no running worker could have created, and empties it whenever no worker is running. An exploited worker could still leave files there while other workers keep running, and while workers of different grantees run at the same time, a worker whose engine had been exploited could still pass data to another through the container. The bus is signed by the same team as the worker, so its container access should not trigger the App Data protection prompt; the M1 acceptance test confirms that. This residual risk is accepted for v1 and tracked in §19.
  - **What App Sandbox leaves open.** App Sandbox restricts files, network and keychain, but a sandboxed process can still open URLs through Launch Services (a browser URL that carries data, or another app's URL scheme, including `bearingkind-bus://`), read and write the general pasteboard, and post and observe Darwin notifications. Only a worker whose engine had been exploited could use them, but they are channels for exfiltration and between grantees. Clearing the task's bootstrap slot after start-up did not stop cross-worker communication in the M1 spike (amendment 0003): a later worker read a sentinel from a named pasteboard, a separate worker observed a Darwin notification, and the Launch Services probe reached the service (receiving a no-handler result). The general pasteboard probe obtained an item count. URL delivery and general pasteboard content remain potential exfiltration channels. The probe's initial read of the bootstrap port kept a send right, so the result applies to clearing the slot in the tested set-up. A worker launched with the slot unset aborted during start-up, for an unknown reason. On macOS the OS layer therefore protects bus storage, keys and the network stack, but not against exfiltration through these channels (§19 item 3).
  - The deprecated `sandbox_init` named profiles are not an option: processes built against macOS SDK 27 or later are killed if they opt into them (`sandbox_init(3)`). The undocumented custom-profile form is not used either.
- **Linux worker.** The worker runs in empty user, mount, PID, network and IPC namespaces with no mounted file systems beyond what the runtime needs read-only, under a seccomp filter that allows only the system calls the runtime needs and, once it is installed (before any listener code is loaded), refuses mappings and protection changes that request executable memory, and with Landlock denying all file access where available. Distributions that restrict unprivileged user namespaces (Ubuntu 24.04 and later, through AppArmor) need the AppArmor profile the bus package installs. If any part of the sandbox cannot be set up, the worker does not start and hosted listeners stay suspended (fail closed); the Owner UI says why.
- **Two layers.** The OS sandbox is the security boundary. The Wasm sandbox adds capability restriction (a component can call only the imports the worker links, Appendix D.2) and resource limits, but is not relied upon alone.
- **Acceptance test.** M1 (§20) is complete only when a packaged worker has been shown, on a release build, to complete a valid invocation of a component and of a JavaScript module, to fail reading the bus's consent store, bundles and keychain items, to fail opening network connections, to be unable to execute native code it has written (amendment 0002: on macOS the test verifies the packaged helper's signing configuration and runs a probe whose unsandboxed control executes the same bytes successfully; the probe checks every setup step and, if the change to executable succeeds, attempts execution on the same page, recording any denial, signal and OS termination reason. A confirmed policy denial of the change or of execution passes; a setup failure, an unexpected crash or an unexplained SIGKILL is inconclusive. A successful request to make a page executable is compatible with the requirement. On Linux, M3 verifies that the seccomp filter refuses both new mappings and protection changes that request execute permission), to confine any process it spawns to the same sandbox, and to fail writing outside its container. The test also records whether the worker can open a URL, read or write the pasteboard, or post a Darwin notification another worker observes (below). The test runs on every macOS version and SDK the release supports. M1 also measures, on the slowest supported hardware, the time from the start of an invocation to the first instruction of a trivial handler, for a component and for a JavaScript module: with a running worker the budget is 20 ms at the 95th percentile, and from a cold start with cached compiled code (§9.2, loading code) 150 ms. Both are small parts of the 300 ms the §17.1 automations use and the 500 ms of §17.2.

**Instances.**

- **A fresh instance per invocation.** Each in-flight invocation gets its own Wasmtime store and component instance, on its own thread inside the grantee's worker, created from the module's compiled code (which the worker keeps in memory) and destroyed when the invocation ends. Nothing survives between invocations; the only state the bus provides between invocations is KV (§9.4), which compute-only handlers cannot write. Invocations of different modes, and concurrent collect or pipe invocations, run at the same time in separate instances, within the per-grantee slot limit (§13.7).
- **Memory.** An instance's linear memories are limited to 16 MiB in total (default). An instance may have at most 4 linear memories, 16 core instances and 20 000 table elements, and a Wasm stack of 512 KiB. At most 32 invocations are in flight on the node (§13.7), so listener linear memory never exceeds 512 MiB in total. An instance that exceeds its limit traps and the invocation fails.
- **Deadline.** The deadline (§8.5) is enforced by epoch interruption: the worker advances the engine's epoch every millisecond of monotonic time, and an instance that reaches its deadline traps. A call that would block (`wasi:io/poll`, Appendix D.2) traps at once: a listener has no I/O to wait for, and must not hold a slot without using CPU. Fuel metering is not used, because deadlines are time budgets, not instruction counts. If an invocation is still running 500 ms after its deadline (for example, stuck in a host call), the bus kills the worker process.
- **Invocation end.** An invocation ends when the exported handler returns, or when the instance traps; a trap is a failure. Host calls are synchronous: each returns once the bus has accepted or refused the request (§9.3), so when the handler returns, nothing it started is still pending.
- **The bus does not trust the worker.** Every host call on the worker's channel carries the ID of the invocation it belongs to. The bus expires an invocation ID at the earlier of its deadline and the overall deadline of its collect or pipe, and checks it in the same transaction that accepts each side effect, so nothing is accepted after the deadline even while the worker is still being stopped. It refuses calls for invocations that have ended or expired and `act` calls for collect and pipe invocations, and takes the grantee, listener, invocation mode and trace context from its own record of the invocation, never from the worker. Among one grantee's concurrent invocations, attribution rests on the worker: an exploited worker could attach a call to another of its own in-flight invocations, at most choosing the shallowest trace context among them. Rate limits (§12.3) remain the backstop.
- **What compute-only means.** In collect and pipe invocations the worker links the `act` interface (Appendix D) to an implementation that refuses every call with `not-permitted`, and the bus refuses such calls in any case. Compute-only handlers make concurrent invocation and early cancellation safe, because cancelling them cannot leave a half-done side effect. They are **not** a confidentiality boundary: a grantee whose listener sees fields in a collect or pipe invocation may find ways (timing, memory pressure, crashes) to carry that information into its own dispatch handlers. Consent screens therefore treat `respond` and `transform` like `observe`: **"can read and keep: <fields>"**.
- **Worker memory.** Each worker that runs invocations has a fixed **ceiling**: 16 MiB, plus the size of its compiled code, plus 20 MiB for each invocation its grantee can have in flight at once. That number is at most 4 (§13.7) and is derived from the grantee's listeners: one per dispatch listener (dispatch invocations of a listener never overlap), one if any module has a notification-action handler, and 4 if any listener serves collect or pipe. The ceiling is enforced for the worker's whole life and never lowered while it runs: on Linux the bus puts each worker in its own cgroup with `memory.max` set to the ceiling (the bus's user unit has `Delegate=yes`), or, where the cgroup memory controller is not delegated, samples the worker's resident set every 100 ms; on macOS it samples the worker's physical footprint (`proc_pid_rusage`, `ri_phys_footprint`) every 100 ms. A worker over its ceiling is killed: its running invocations fail. Admission against the node's memory budget (2 GiB, owner-configurable) is finer: a worker's base (16 MiB plus its code) is reserved when it starts and released when it exits, and 20 MiB is reserved when an invocation takes a slot and released when it ends. That is safe because Wasmtime returns an instance's linear memory to the OS when the instance is destroyed (with settings that keep no instance memory resident); M1 measures both the base and the release. Fifty dispatch automations with small modules thus need about 50 × 18 MiB plus at most 32 × 20 MiB, about 1.5 GiB. A compile worker reserves 512 MiB in the same budget; at most 2 run at once, and at most 1 per grantee. Dry runs (§13.6), their compilation included, have a separate budget of 512 MiB, one at a time, and never displace production workers. When a reservation does not fit, the bus stops idle workers, least recently used first; if that is not enough, the work waits, like work waiting for a slot (§13.7).
- If a worker crashes, every invocation running in it fails, the bus restarts the worker, and each failure counts towards the circuit breaker of its listener (§8.6).
- Workers start on demand and exit after 60 s without invocations. Activating a new manifest or automation version starts new invocations in a fresh worker, with the ceiling the new version needs, while the old worker finishes its invocations and exits. M1 measures the time to deliver one event to 50 automations from cold, as an acceptance figure for this memory model.

**Loading code.**

- The bus process never parses or compiles listener code.
- **Compile workers.** Modules are compiled in a **compile worker**: a fresh worker process of the grantee, in the same sandbox as its other workers, that receives only module bytes (never events, KV or host calls) and exits when done. The bus starts one when a bundle version is registered (§9.5), when an automation is approved (§9.6), and when compiled code is missing (for example after an engine update).
- **Components** are compiled to Pulley bytecode. A component fails to load if it is not a valid component, imports anything outside the permitted set (Appendix D.2), exports no handler interface, has more than 10 000 functions or a function body larger than 256 KiB, or compiles to more than 16 MiB of code. Exports other than the handler interfaces (for example `wasi:cli/run`) are ignored.
- **JavaScript modules** are compiled to QuickJS bytecode inside an instance of the JavaScript runtime, under a fixed Wasmtime fuel budget, which is deterministic across machines. M1 sets the budget so that the largest module the bundle limits allow compiles within it, and the conformance suite fixes the value. A module and the modules it imports are compiled together; the result is a map from module path to bytecode, which is what the cache stores and what the bus sends to a worker over its channel. The compile worker then evaluates the module once in a fresh instance, under the same fuel budget, with every bus host call (`compute`, `act`) refused but the WASI clocks and randomness available, and records which handlers its default export provides (Appendix A). If at run time the export lacks the handler for an invocation's mode, that invocation fails.
- The JavaScript runtime itself is compiled when the bus is built; its compiled form is part of the signed worker executable. It SHOULD be pre-initialized at build time (QuickJS runtime, context and built-ins created, then the linear memory snapshotted, as Wizer does), so that instantiating it copies a ready memory image instead of interpreting the set-up in Pulley. Pre-initialization is governed by amendment 0001:
  - **What the image may hold.** The snapshot generator uses only declared public build inputs. Saved memory and globals MUST exclude secrets, live host handles, the build machine's environment and clock values, and all state derived from build-time entropy, including cached outputs and residual bytes. This applies to the engine, the binding and linked libraries.
  - **Fresh keys per instance.** Each fresh instance MUST initialize its random state and hash keys before it compiles source or decodes or evaluates module bytecode. The secure bytes come from `wasi:random/random` (from the OS secure random source in the native fallback). `Math.random()` uses a freshly seeded, non-cryptographic PRNG; `crypto.getRandomValues()` and `crypto.randomUUID()` MUST use the secure source. If entropy is unavailable, initialization fails (or, for a crypto call, that call fails).
  - **Retained structures.** A snapshot MAY retain structures built with public placeholder seeds only if initialization rebuilds every affected hash, seed copy and index under the fresh keys before module code runs. That includes atom hashes and cached string hashes, shape hashes and buckets, per-shape property tables, and any retained keyed collections. Otherwise those structures are initialized after restore.
  - **Cost.** The internal compile and load paths complete this initialization before using the engine. It counts against the compile worker's fuel limit or the invocation's deadline (§8.5), and it is included in both M1 handler-entry measurements.
  - **Conformance.** The suite runs the release initialization path on two fresh instances of the same image in one worker, with distinct known byte streams from a test-only host provider. It checks the expected effective seeds and keys, the hash and bucket invariants of every retained keyed structure, and lookups of entries created before the snapshot. It checks `Math.random()` and both `crypto` functions against the supplied streams, and checks that an entropy failure prevents module evaluation. Snapshot generation must also succeed with access to the build machine's environment, clocks and real entropy disabled.

  If the M1 latency budget is still missed, the fallback is to run QuickJS-ng natively in the worker for JavaScript modules: same binding, same host interface semantics, same per-invocation fresh context, memory limit and interrupt-based deadline, and no executable memory, at the cost of losing the Wasm layer around the JavaScript engine (the OS sandbox stays). Native compilation of components (§19) is not needed for that.
- **Backstops.** A compile worker that uses more than 30 s of CPU time is killed, and the module fails to load. Compiling is charged to the grantee, outside its invocation CPU budget (§13.7). A grantee's compiled code is limited to 32 MiB in total.
- **Compiled-code cache.** The bus stores every compile result in bus storage (§13.5), authenticated with the store's integrity key and keyed by (grantee, module content hash, engine build) for a component, and by (grantee, bundle hash, entry path, engine build) for a JavaScript module, whose imports resolve to other files of the same bundle; the recorded handler set is stored with it (the conformance suite includes a bundle update that changes only a file a JavaScript module imports, which must change the code that runs), and gives it only to workers of the same grantee running the same engine build. Only compile workers produce cache entries. A worker that runs invocations never writes to the cache, so an exploit triggered by event data cannot outlive that worker. Wasmtime does not validate precompiled code when it loads it, and QuickJS does not verify bytecode, so compiled code is never shared between grantees. Entries are removed with the bundle version or automation they belong to.
- At `register`, the bus compiles every module of the new bundle before installing the version (§9.5). `register` and `unregister` are serialized per participant. If any module fails to load, or compilation has not finished within 60 s of a compile worker being assigned, `register` fails with `invalid-bundle`, naming the module and the reason. If no compile worker can be assigned within 60 s, `register` fails with `overloaded`. A module that fails to load later suspends its listener, and the Owner UI says why.
- **Cold starts.** An invocation for a grantee without a running worker waits for a worker to start and load its compiled code from the cache. Nothing is compiled on this path, except after an engine update. Starting a worker and loading code do not count against the invocation's deadline. They do count against the event's expiry and against the overall deadline of a collect or pipe (§8.5).

### 9.3 Listener API

The listener interface is the WIT package in Appendix D. It has three parts:

| Part | Functions | Available in |
|---|---|---|
| `compute` (imported) | `remaining-ms`, `time-zone`, `utc-offset-minutes`, `kv-get`, `kv-list`, `log` | every handler |
| `act` (imported) | `kv-set`, `kv-delete`, `kv-compare-and-set`, `wake`, `publish`, `notify` | dispatch and notification-action handlers; in collect and pipe handlers every call fails with `not-permitted` (in the JavaScript binding these methods are absent from `ctx`) |
| handlers (exported) | `dispatch`, `collect`, `pipe`, `handle-action` (§10.4) | a listener implements the handlers for the modes of the topics it subscribes to (Appendix A) |

Payloads, answers, pipe patches, notification `data` and KV values cross the interface as JSON text in the profile of Appendix B (I-JSON). The bus parses every JSON value it receives; a value that does not parse is refused like any other invalid value (`invalid-payload` for a call, a failed answer or `skipped-invalid` step for a handler's result).

- `wake`, `publish` and `notify` return when the bus has **accepted** the request, not when it is delivered. They are subject to the same grants as any wake, publish or notify by the listener's grantee.
- Everything a listener publishes, wakes or notifies carries the trace context of the event being handled (§12).
- `log` messages are limited to 1 KiB each and 100 per invocation. They are kept with the same retention as payloads (§12.4), because they may quote payload content.
- A refused call returns a `bus-error` whose `code` is one of the error codes in Appendix B.4.
- A handler that returns an error, or whose instance traps, has failed. Its error message is payload-like content (§12.4).

This document names host operations by these functions (`wake`, `publish`, `notify`, KV writes) wherever the language does not matter.

**JavaScript binding.** The built-in JavaScript runtime (§9.2) presents the interface to a JavaScript module as follows. The TypeScript definitions ship with the listener SDK (§13.9); the types are in Appendix A.

```ts
// listener module
export default {
    // A listener implements the handlers for the modes of the topics it subscribes to.
    async dispatch(event: Envelope, ctx: ActContext): Promise<void> {},
    async collect(event: Envelope, ctx: ComputeContext): Promise<Result | undefined> {},
    async pipe(event: Envelope, ctx: PipeContext): Promise<Partial<Payload> | Unchanged | PipeAbort> {},
    async notificationAction(action: NotificationAction, ctx: ActContext): Promise<void> {},  // §10.4
};

interface ComputeContext {
    remainingMs(): number;                         // milliseconds left before the deadline
    readonly timeZone: string;                     // the owner's IANA time zone; Date itself runs in UTC
    readonly utcOffsetMinutes: number;
    readonly kv: {
        get(key: string): Promise<{ found: false } | { found: true; value: unknown }>;
        list(opts?: { prefix?: string; cursor?: string; limit?: number }): Promise<{ keys: string[]; cursor?: string }>;
    };
    log(level: "debug" | "info" | "warn" | "error", message: string): void;
}

interface PipeContext extends ComputeContext {
    readonly UNCHANGED: Unchanged;
    readonly REMOVE: Remove;                       // as a property value in a returned patch: remove that optional field
    abort(reason?: string): PipeAbort;            // returning it on a topic without pipe.allowAbort makes the step skipped-invalid
}

interface ActContext extends ComputeContext {
    readonly kv: ComputeContext["kv"] & {
        set(key: string, value: unknown): Promise<void>;
        delete(key: string): Promise<void>;
        // expected { found: false } = create only if absent; values compared by RFC 8785 serialization
        compareAndSet(key: string, expected: { found: false } | { found: true; value: unknown }, next: unknown): Promise<boolean>;
    };
    wake(target: { participant: string; entry: string }, payload: unknown, opts?: { idempotencyKey?: string }): Promise<{ wakeId: string }>;
    publish(topic: string, schemaVersion: number, payload: unknown, opts?: { expiresInMs?: number }): Promise<{ eventId: string }>;
    notify(n: Notification): Promise<{ notificationId: string }>;
}
```

- `event.payload`, `action.data` and KV values are parsed from JSON before the handler sees them. Return values, payloads and KV values the handler passes are serialized as JSON: properties whose value is `undefined` are omitted, and values JSON cannot represent (functions, symbols, `BigInt`, cycles) make the value invalid.
- A collect handler abstains by returning `undefined`. A pipe handler returns a patch object, `ctx.UNCHANGED` or `ctx.abort(reason)`. A patch with `ctx.REMOVE` below its top level, or one that both sets and removes a field, makes the step `skipped-invalid`. A handler that is not `async` is treated as if it returned `Promise.resolve` of its value, and an unhandled promise rejection during the invocation (for example a refused `ctx.wake` that was not awaited) fails it.
- `ctx` methods call the host synchronously and return promises that are already settled, so a call the handler does not await is still issued exactly once, before the handler continues.
- **Invocation end.** The invocation ends when the handler's promise settles. If the promise is still unsettled when the job queue is empty, nothing can settle it any more, because host calls never leave work pending, so the invocation fails at once rather than waiting for the deadline.
- A refused `ctx` call throws a `BusError` whose `code` is the error code. An exception that escapes the handler is a failure.
- Available globals: ECMAScript built-ins (including `Date` and `Math.random`), `crypto.getRandomValues`, `crypto.randomUUID`, `structuredClone`, `TextEncoder`, `TextDecoder`, `URL`, `URLSearchParams`. There is no `setTimeout`, `setInterval`, `fetch`, file access or environment.
- Modules may import other modules from the same bundle by relative path. Nothing else can be imported.

### 9.4 Key-value store

- Each participant has one KV namespace, shared by its app (over the local API) and its hosted listeners. Each automation has its own namespace. No grantee can read another's namespace.
- Keys are strings up to 256 bytes; values are JSON, nested at most 64 levels (Appendix B); the default quota is 1 MiB per namespace, counted as the UTF-8 bytes of every key plus its JSON-serialized value. A write that would exceed it fails with `kv-quota-exceeded`.
- KV persists in bus storage across restarts. `kv.list` returns keys in UTF-8 byte order.
- `set` is last-writer-wins. `compareAndSet` lets listeners and apps implement counters and de-duplication safely; an `expected.value` deeper than a KV value can be is a mismatch, not an error (Appendix B).
- The store exists so the app can leave decision data for its listeners ("VIP senders", "do not disturb until 18:00") and listeners can keep small state between invocations.

### 9.5 Listener bundles and integrity

- A **bundle** is a zip archive containing the listener modules (components and JavaScript modules, §9.2) and any schemas they reference. It is submitted with `register`. Limits: 2 MiB compressed, 4 MiB expanded, 256 entries. The bus checks the expanded size and entry count from the archive directory before extracting, and stops extracting if the actual output exceeds them.
- Every entry path and every resolved JavaScript import MUST stay inside the bundle: absolute paths, `..` segments, symlinks and duplicate entries are rejected.
- **Bundle hash.** A bundle's content hash is SHA-256 over the RFC 8785 serialization of the array of `[path, lowercase hex SHA-256 of the file's bytes]` pairs for every file, sorted by path in UTF-8 byte order. It does not depend on how the archive was made, so re-zipping identical files gives the same hash, and comparing two versions' arrays gives the list of changed files.
- The bus records the bundle hash with the manifest version. Every grant to the participant is approved against that hash.
- A bundle whose content differs from the recorded one under the same manifest label is rejected (`immutable-version`, §5.4).
- **Code updates.** Grants belong to the grantee, not to individual listeners (§11.2), and a participant's hosted listener can already pass whatever it observes to the participant's own app through a wake to its own entry (an implicit right, §11.1). Asking the owner to confirm each new bundle would therefore protect nothing and teach the owner to click through prompts. So:
  - A new manifest version with a new bundle becomes **active** immediately. Grants for requests that are unchanged and no wider (§6.5) carry over to it. Requests that are new or wider wait as pending consent requests (§11.3) while the rest of the version runs.
  - The Owner UI records every update (version, bundle hash, changed files) in the audit log (§12.4).
  - `bundleHash` guarantees that the code the bus runs never changes in place: the bus runs exactly the bundle registered with the active manifest version, and nothing else can alter it.
- A participant has exactly one active manifest version. Installing a new one is **atomic**: the bus stores the new manifest and bundle, carries over the grants that qualify, marks the rest pending, revokes the grants the participant holds that no request or subscription of the new version still uses (a grant on `full` is used by a subscription to any view of its topic), and switches listeners to the new code in one transaction. A revoked grant that a later version asks for again needs a fresh approval; the 30-day memory of declined requests (§11.3) does not apply to it.
- Bundles are stored in bus-owned storage (§13.5) and loaded from there, never from the participant's own files at run time.

### 9.6 Automations

Automations are hosted listeners written by the owner, in the Owner UI or with the owner CLI (§13.6), often by an agent the owner asked to do it (§17.4). They let the owner wire participants together without any participant knowing about another, similar to automations in Home Assistant or Zapier. The listener code comes from the owner, not from either participant.

- An automation is a small bundle (§9.5, with the same limits and path rules) holding an **automation manifest**, `automation.json` at its root, and the module the manifest names: a JavaScript module or a component, exactly like a hosted listener's module (§9.2).

  ```json
  {
    "manifestVersion": 1,
    "id": "lupe-mail",
    "name": "Mail from Lupe starts an agent",
    "module": "index.js",
    "subscribe": [{ "topic": "com.bearingkind.gmailtray/mail.received", "view": "headers", "schemaVersions": [1], "reason": "Notice mail from Lupe." }],
    "requests": [{ "capability": "wake", "target": "dev.taskflow/agent.run", "reason": "Start an agent for Lupe's mail." }],
    "timeoutMs": 300
  }
  ```
- The manifest follows the `AutomationManifest` type in Appendix C. `subscribe` entries imply the matching `observe`, `respond` or `transform` requests, which the bus derives; `requests` lists only the other capabilities (`wake`, `notify`, `trigger`). An automation may declare `topics` of its own, `retry`, and a `band` per subscription.
- The approval screen shows where a proposal came from (Owner UI, owner CLI, automations directory; for the CLI, the name and path of the process that ran it, read from the owner socket's peer as a hint) and the manifest's `description`, labelled as the proposer's description, which the bus does not check. The binding part of the screen is the capability rows (§11.3).
- **The manifest is data, never code.** The bus learns what an automation needs only from its manifest and never runs automation code to find out. The owner approves the manifest and the code together, identified by the automation's content hash: the bundle hash (§9.5) of its files, `automation.json` included. Automations typed into the Owner UI or proposed from a directory have no archive; the hash is computed over their files the same way. The Owner UI's editor shows the manifest as a form beside the code.
- Hosted listeners and automations may trigger only **dispatch** topics (`publish`); the listener interface has no collect or pipe call, and `publish` to a collect or pipe topic is refused with `policy-forbids`. A `trigger` request from an automation for a collect or pipe topic is rejected.
- An automation's identity is `owner/<id>`. Its own topics are named `owner/<id>/<name>`. Its listener ID, used in trace chains (§12.1) and action records (§10.4), is its automation ID.
- Each automation has an `enabled` switch in the Owner UI and the owner CLI. A disabled automation is inactive in the sense of §5.4. Deleting an automation removes its grants and KV namespace, and removes its topics as §5.4 removes a participant's: grants others hold on them are suspended for 30 days, and each topic name's mode and highest `schemaVersion` are remembered permanently.
- Each invocation is bound to the content hash of the automation version that started it. In the transaction that activates a different version, the bus ends the side-effect authority of invocations of the old one: their later `act` calls are refused, so code the owner did not approve never uses a grant approved for its successor.
- An automation version activates only when every row on its consent screen is approved. If the owner declines any row, the whole version is declined: the prior version, if any, keeps running with its own grants, and `bkbus automation status` reports which rows were declined, so the proposer can revise. Partial activation never happens.
- While a revision waits for approval, the approved version keeps running. Approving the revision keeps the automation's KV namespace and placements; declining it changes nothing. The diff screen says that notifications posted by the old version will no longer accept actions (§10.4).
- Automations are stored in bus-owned storage and bound by content hash to their grants, like bundles. **Every** change to an automation's manifest or code requires owner confirmation, with a diff shown, even if the requested capabilities do not change. This stops another process from silently rewriting an approved automation's logic. The diff covers every file of the automation's bundle, not only the module the manifest names. A component's diff shows the old and new module hashes and sizes, since its code cannot be shown as text.
- The bus MAY watch a directory for automations, one subdirectory per automation laid out as its bundle, but these are only **proposals**: they appear in the Owner UI's request queue and take effect only after approval. Proposals from the directory and from the owner CLI are limited to 10 per hour.
- Automations need grants like any other grantee. The approval screen lists exactly what an automation subscribes to and what it may wake, publish and notify.

## 10. Wake and notifications

### 10.1 Wake entries

A participant declares **wake entries** in its manifest: named entry points with a payload schema, documentation, a rate limit and an activation policy:

```json
{
  "name": "agent.run",
  "version": 1,
  "schema": { "$ref": "/schemas/agent.run.json" },
  "doc": "Starts an agent session in the given project with the given prompt.",
  "maxPerHour": 20,
  "activates": false
}
```

- A participant's own hosted listeners may wake its own entries without a further grant.
- Other grantees need a `wake` grant for the specific entry (§11.1). Consent screens visually distinguish `wake` rows for entries of other participants and show the entry's documentation and limits.
- The bus validates the payload against the entry's schema before accepting the wake, after the authorization check (§11.5 step 9).
- Wake is the only directed operation the bus offers. An entry is a documented, owner-approved door, not an arbitrary method call.
- **Launch target.** The owner approves the participant's launch target (§10.2) at pairing. Only the primary component's `pair` may name one; `launch` in a `pair` from any other component is refused (`invalid-manifest`). A manifest whose `launch` differs from the approved target is installed, but wakes to the participant are refused until the owner approves the new target; this appears as a request in the queue. A new or changed macOS application-bundle target must name a bundle ID equal to the participant ID and is bound to an installation before the owner can approve it (a participant that was paired through installation binding, or whose app is sandboxed, may declare only such a target for its own bundle ID; a `command` or `launchdLabel` from it is rejected with `invalid-manifest`, so a sandboxed app cannot move its launches outside its sandbox): when the owner chooses the installation in the Owner UI (a primary component must be connected), the bus first sends `launchChallengePending({ verificationId })` over one primary connection, then opens `bearingkind-bus-challenge://launch?verificationId=<id>&challenge=<32 random bytes, unpadded base64url>` in it as in §5.2 step 4, and the app answers within 60 s with `launchChallenge({ verificationId, proof })` on the connection that received the notification, where `proof = HMAC-SHA-256(challenge, "launch" ‖ E ‖ componentPublicKey)` for that connection's `E`; if the result changes the participant's verification status, §5.3 applies.
- **Entry contract.** Declaring a wake entry needs no approval: an entry is only a door, and nobody can use it without a `wake` grant. Each `wake` grant records the entry contract it was approved against: the entry `version`, the schema hash, a hash of `doc`, `maxPerHour`, `activates` and `wakeableBy` (stored as values, so a lowered `maxPerHour` can be recognised). The documentation is part of the contract because it is what the owner approved: an entry whose effect changes from "prepares a draft" to "sends it" must change its `doc`. A manifest version that changes the contract in any way other than lowering `maxPerHour` or turning `activates` off must raise the entry's `version`, and suspends the existing `wake` grants for that entry until the owner re-approves them. A `wake` request names the entry versions its code was written for (`entryVersions`; when omitted, the version current at approval, which the grant records). As for topics (§6.5), a request whose list does not include the active version stays eligible for re-approval if the entry's schema hash is the same as in a listed version, since the waker's payloads still fit; the re-approval screen can extend an automation's `entryVersions`. Only when the schema itself changed is the request inactive: its wakes are refused with `schema-version-conflict` and it needs a revision of the waker's code, so old code is never re-approved onto a new payload contract. A connected component's `wake` call names the `entryVersion` it was written for (the SDK sends the version it was built against). It is accepted if that is the active version, or an earlier one with the same schema hash and `doc` hash; otherwise it is refused with `schema-version-conflict` (§11.5 step 8). If no serving connection handles the active version, the wake waits as in §10.2 and then fails with `not-running`. Schemas are compared by hash only; whether one schema accepts more than another is not attempted.
- An entry may carry up to 3 `examples` (payloads valid against its schema). They are documentation for the owner and the owner's tools (§13.6), are not part of the entry contract, and never affect grants.
- `wakeableBy` lets the entry's owner limit who may be granted `wake`: `self` (no grants), `automations` (only owner automations) or `granted` (any grantee; the default). An entry like `agent.run`, which starts paid work as the owner, would typically use `automations`.
- `maxPerHour` is at most 3 600. Launches of a participant (§10.2) are limited to 20 per hour whatever its entries allow. The pairing screen says whether the participant may start itself (it has a launch target) and come to the front (an entry with `activates: true`). On both platforms `activates: false` is a request: a launched app can still bring itself forward.
- Wake payloads are limited to 64 KiB.

### 10.2 Delivery

A wake carries `{ wakeId, entry, payload, source: { participant, verified }, traceToken, idempotencyKey }` (Appendix B.3), where `source.participant` is the waking grantee: the participant itself, another participant, or `owner/<automation-id>`. The participant decides what to do knowing who woke it.

**Idempotency.** A `wake` may carry an `idempotencyKey` (at most 128 characters), from hosted code (§9.3) and over the API alike. Keys are scoped to the waker and the full target (`<participant>/<entry>`). If the bus has accepted a wake with the same scope and key in the last 24 hours, it accepts nothing new and returns the original `wakeId` when the payload is equal (by RFC 8785 serialization), and refuses the wake with `invalid-payload` when it differs. Within the retries of one dispatch event (§8.2), and within the runs of one notification action (§10.4), `publish` and `notify` get the same kind of default key, so a rerun handler does not publish or notify twice; the repeat returns the original ID. A wake whose delivery ended in an explicit failure (the recipient acknowledged with `outcome: "error"`, or it failed for a changed contract), or that was never delivered to any connection (for example, held when the bus stopped), releases its key, so the same key can be accepted again. A wake that was delivered but not acknowledged keeps its key. For a hosted listener that gives no key, a wake's key defaults to the causing event's ID (for a notification-action handler, the action's execution ID, §10.4, which every run of that action reuses), the listener ID and the ordinal of the call among the invocation's `wake` calls, so a retried dispatch invocation (§8.2) repeats the same keys; a default key with a different payload is treated as a new wake, not refused, because ordinals can shift when a retry skips work. Listeners whose wakes depend on state should give explicit keys. The bus passes the key to the recipient, which can de-duplicate across its own restarts.

1. If a component serving the entry is connected, the bus delivers the wake over that connection, which acknowledges it (`ack`). If the connection closes before `ack`, the wake is offered to the next serving connection within the 60 s hold of step 2, and then fails; recipients de-duplicate by `wakeId` and `idempotencyKey`. If the primary component is connected but does not serve the entry yet, the bus holds the wake for up to 60 s for it to call `serve`, without launching, on every platform. Each delivery attempt has its own `wakeDeliveryId`, bound to the receiving connection; the `wakeId` the waker received is never accepted as an acknowledgement, so the waker cannot acknowledge on the recipient's behalf. The same binding applies to every `ack` (Appendix B.2).
2. Otherwise the bus launches the participant's primary component through its **launch target** and holds the wake for up to 60 s until a component connects and claims it:
   - **macOS**: the launch target is a specific installation: an application URL together with its bundle ID (which MUST equal the participant ID) and its signing identity where it can be read. At pairing, the bus looks up the bundle ID with Launch Services and shows the owner the installation(s) found; the owner confirms which one is the participant. The bus does not rely on inspecting the TCP peer for this. Before each launch the bus checks that the installation still exists and, for verified participants, that it still satisfies the participant's code requirement (§5.2); a code-directory hash is not used, since it changes with every update. It also checks running instances with `NSRunningApplication.runningApplications(withBundleIdentifier:)`: if the approved installation is already running, the bus waits for it to connect rather than launching; if only a copy at another location is running, it does not launch and alerts the owner. If it has moved, or if Launch Services reports several installations with the bundle ID and none is the recorded one, the bus does not launch and asks the owner to choose. The bus opens the recorded URL with `allowsRunningApplicationSubstitution = false`, so that a running copy at another location is never used instead. With `activates: false` (the default) the app launches without taking focus.
   - **Linux**: a participant that declares a Flatpak launch target is always launched with `flatpak run` on the exact approved ref, in the approved installation (`--user`, or `--installation=<name>` for a system installation, since `--system` means only the default one; plus the full ref), never by bare app ID, which would pick the per-user copy first, whether or not the bus could verify its app ID, so that the woken program stays confined; host commands are never accepted from it. A participant whose primary component was identified as a Flatpak app (§5.2) may declare only a Flatpak launch target for its own app ID; a manifest that declares any other launch target for it is rejected with `invalid-manifest`, now and in later versions. Before each launch the bus checks that the approved installation, ref and origin still match. For other participants, a D-Bus activatable name, a systemd user unit, or a command line. A participant-supplied unit or command is only a suggestion: the owner sees it verbatim, labelled **"runs on the host, outside any sandbox"**, and must accept it, or set a different one, before the bus will run it. On Linux, as on macOS, `activates: false` is advisory: the bus cannot stop a launched GUI application from taking focus.
   - A macOS participant that is not an application bundle (a daemon, a script) may declare a `launchdLabel` (a launchd user agent the bus starts with `launchctl kickstart`) or a `command`. As on Linux these are suggestions the owner sees verbatim, labelled "runs on the host, outside any sandbox", and must accept. Such participants pair over the Unix socket.
   - Participants without a launch target (for example a CLI-only participant) cannot be woken while not running. Wakes to them fail with `not-running` unless a component serving the entry is connected.
3. Wake payloads are delivered only over the authenticated connection. They never travel through URL schemes or command-line arguments, which other processes could forge or observe.
4. Two time limits apply. The **launch-and-connect wait**: a component must connect and serve the entry within 60 s of the launch. The **acknowledgement deadline**: once a wake is delivered over a connection, the component must `ack` it within 5 s (`timeoutMs` in the `wake` notification). A wake that misses either is recorded as failed.
5. While a launch is in progress, further wakes for the same participant do not launch it again. They are held with the first, up to 32 held wakes per participant, and delivered in order once a serving component connects. Wakes beyond 32 are refused with `overloaded`.
6. After 3 consecutive launches that end without a serving connection (a wait for an already-running instance that never serves the entry counts as one), the bus stops launching the participant for 10 minutes (doubling on repeat, up to 6 hours), refuses its wakes with `not-running`, and tells the owner.

A participant MAY register its components to serve only some entries (`serve` in §13.4). The bus delivers a wake to the connection that serves the entry. If several do, it picks the primary component if connected, otherwise the earliest connection. The same rule picks the connection for notification actions.

Hourly rate-limit windows and idempotency keys persist in bus storage across restarts, so a restart never resets the maximum shown on a consent screen. Held wakes (step 5) do not survive a restart. An accepted wake is bound to the entry version and contract hash active when it was accepted. It is delivered only to a connection that serves that version, and the grant and contract are checked again just before delivery; if the entry has changed meanwhile, the wake fails and is recorded. So a wake held while an app starts never reaches code written for another contract, and an older CLI beside an updated app is not handed wakes it does not understand.

Wakes are rate-limited per entry by its `maxPerHour` and per waker by its share of that (§13.7). Excess wakes are refused and recorded.

### 10.3 Waking is the listener's decision

The bus never decides whether to wake a participant. It runs the listener; the listener calls `wake` or does not. So an expensive consumer, such as an app with a slow start-up or an agent that costs money per run, can put a cheap deterministic filter in front of itself. The entry's `maxPerHour` is the consumer's own cap on top of that.

### 10.4 Notifications

The bus includes a **Notifier**. `notify(n)` posts an OS notification on behalf of the notifying grantee.

```ts
type Notification = {
    title: string;                 // ≤ 80 characters; longer text is cut
    body?: string;                 // ≤ 300 characters; longer text is cut
    actions?: { id: string; label: string }[];  // ≤ 3 actions, labels ≤ 32 characters
    data?: unknown;                // ≤ 4 KiB JSON, returned with the action
};
```

- A `title` or `body` longer than its limit is cut at a grapheme-cluster boundary and ended with "…", not refused; the M1 fixture posts a 500-character task title. Action labels over 32 characters are refused (`invalid-payload`).
- The bus renders the attribution itself (e.g. subtitle "from GmailTray", or "from automation 'Review ready'"). Notifiers cannot set it.
- A hosted listener or automation whose module has no notification-action handler (Appendix A) cannot post a notification with actions: `notify` refuses it with `not-permitted`.
- `title`, `body` and action labels are display strings and are sanitized as in §5.3. Action IDs follow the identifier grammar of §5.3 and must be unique within a notification.
- If a hosted notification-action handler fails or is refused downstream, the bus keeps a **failed action** record (the chosen action, its `data`, the code hash and the action ID) until the owner dismisses it or the notification record's expiry passes, and the inbox shows it as failed. The owner can run it again from there; each run re-checks the notifier's state, its `notify` grant and the code hash, as a first delivery does. The action record stays open until the handler has finished and every wake it started has reached a final state (acknowledged, acknowledged with an error, timed out, or lost in a restart), and it records each wake's outcome; an action whose handler succeeded but one of whose wakes failed also becomes a failed action. Each wake the handler starts is recorded against the action, with its target, payload and key, before its `wakeId` is returned to the handler; for each, the record notes whether it was delivered to a connection and how it ended. What "run again" does depends on what failed. If the handler itself failed, the handler runs again with the same execution ID, so calls that repeat in the same order get the same default keys and are de-duplicated; a handler whose calls depend on state it changed itself should give explicit idempotency keys (§10.2). If the handler succeeded and only some of its wakes failed, the bus does not run the handler again: it retries exactly the recorded wakes that failed explicitly or were never delivered (for example, held when the bus stopped), with the recorded payloads, so wakes that succeeded are never repeated. A wake that was delivered but never acknowledged is shown as "outcome unknown", and the owner may retry it too. The inbox shows the recipient's error text (at most 1 KiB, sanitized as a display string, §5.3), so that a revision conflict reads as a reason to decide again on the current task, not to retry. The M1 fixture covers *Approve* in §17.1 while TaskTray is disabled.
- An action clicked while the bus is paused or the notifier is inactive is refused without consuming its record; it can be used once the notifier is active again, until the record expires.
- On macOS, all notifications come from the bus's own app bundle. The bus registers notification categories for action sets as needed. On Linux, the bus uses the desktop notification service; where it does not support actions, the actions are available in the Owner UI's notification inbox.
- `notify` is available to hosted listeners and automations through the listener interface (§9.3), and to connected components as the API method `notify` (§13.4).
- When the owner activates an action, the bus delivers a `NotificationAction` `{ notificationId, actionId, data, trace }` **only to the code that posted the notification**, and nobody else sees it:
  - posted by a hosted listener or automation: that listener's notification-action handler (`handle-action`, Appendix D; `notificationAction` in the JavaScript binding);
  - posted by a component over the API: as an `action` notification (Appendix B.3), acknowledged with `ack`, only to a connection of **the component that posted it** and that serves notification actions (`serve({ notificationActions: true })`). If that component is not connected and it is the primary component, the bus launches it as for a wake (§10.2) and holds the action for up to 60 s. If the primary component is connected but does not serve notification actions, the bus holds the action for up to 60 s for it to call `serve`. For any other component (a CLI), the action stays available until the record expires and is delivered when that component next connects and serves actions. Once delivered, an action must be acknowledged within 5 s; an action whose delivery fails, times out or loses its connection before `ack` is offered again on the component's next serving connection, with a new `actionDeliveryId`, until it is acknowledged or the record expires. Components de-duplicate by (`notificationId`, `actionId`).
- **Action records.** For each notification with actions, the bus stores the notifier's identity, the permitted action IDs, an expiry (24 hours by default), and what posted it: for a hosted listener or automation, the listener ID and the code's content hash (bundle or automation); for a notification posted over the API, the posting **component key**. An action, including a pending action (below) after a restart, is delivered only if the record has not expired, the notifier is active and still holds `notify`, and, for hosted code, the code has the same hash; for API-posted notifications, the posting component key must still be paired. These are checked again at each delivery attempt, and revoking `notify` or retiring the key (§5.3) discards the notifier's pending actions. Action records persist in bus storage across restarts. Otherwise the bus discards the action and tells the owner it is stale. Each notification accepts **one** action: the first activation consumes the record atomically and, in the same transaction, stores the chosen action, its trace node and its recipient (the listener and code hash, or the component key) as a **pending action** in bus storage, so a restart does not lose the owner's choice. A pending action ends when it is acknowledged (API) or, for hosted code, when its handler has finished and every wake it started has reached a final state (above), or when its record's expiry passes. The handler is invoked once; reruns happen only on the owner's request. A hosted action gets a stable execution ID when its invocation starts, recorded before the handler runs; its default idempotency keys (§10.2) derive from it. If the bus stops while the invocation is running, the action's outcome is **unknown**: after a restart the inbox shows it as such, and the owner decides whether to run it again (a rerun with the same execution ID de-duplicates wakes, publishes and notifications that did happen; KV writes are not de-duplicated). Whatever the handler then does (wake, publish) is authorised against the notifier's grants at that moment.
- Participants need a `notify` grant. Automations need one too; it appears on their approval screen.
- The Owner UI keeps an inbox of recent notifications and their actions, and lets the owner mute any notifier.
- Notifications are rate-limited per notifier (default a burst of 5 and 30 per hour) and node-wide (120 per hour). Beyond the node-wide limit they go to the inbox only, coalesced into one summary notification. If the owner has denied the bus notification permission, the inbox is the only channel, and the Owner UI says so.
- Clicking the body of a notification (not an action) opens its entry in the Owner UI's inbox, with its trace. Nothing is delivered to the notifier.

## 11. Consent

### 11.1 Capabilities

| Capability | Object | Allows |
|---|---|---|
| `observe` | topic + view | receive dispatch events. The grantee can keep what it receives and do anything with it, including sending it elsewhere by its own means; the bus cannot prevent that, and consent screens say so. |
| `respond` | topic + view | answer collect triggers |
| `transform` | topic + view | be a pipe step |
| `trigger` | topic | raise events on a topic one did not declare (only if `triggerableBy: granted`). On collect topics this includes receiving all answers. |
| `wake` | participant + entry | wake another participant's entry |
| `notify` | none | post OS notifications |
| `export` | topic + view | let the grantee, a bridge, receive the topic's events as signed export envelopes (§14). `exportable` and `export` govern only this: what the bus itself issues to bridges. |
| `import` | remote topic | let the grantee, a bridge, bring a remote topic's events into the node (§14) |

In v1, which has no bridges (§20), the bus rejects `export` and `import` requests, and `exportable: true` in a topic policy has no effect.

Every participant holds, without a grant: triggering its own topics, listening to its own topics, waking its own entries, and its own KV namespace. The same applies to automations within `owner/<id>/…`.

### 11.2 Grants

A grant is `{ grantee, capability, object, schemaVersion, view, viewFields, fieldSchemaHashes, payloadSchemaHash, resultSchemaHash, entryContract, returnViewFields, returnViewFieldSchemaHashes, policySnapshot, revision, originalApprovalId, approvedAt, approvedForVersion, expiresAt?, suspended }` (Appendix C). The field list, hashes and `policySnapshot` (the relevant policy fields as declared, §6.5) record what the owner saw, so that the bus can detect a publisher change that would widen the grant (§6.5). `approvedForVersion` records the grantee's manifest version (or automation content hash) at approval, for the audit log. Grants carry over across the grantee's own code updates as described in §9.5; automations are the exception, since every change to an automation's code needs owner confirmation (§9.6).

Grants are held by grantees, not by individual listeners. A listener uses a grant through its subscription (§8.1).

The owner may set an expiry on any consent row. When it passes, the grant is revoked as in §11.6. The Owner UI lists grants that expire within the next 7 days.

### 11.3 Requests and approval

**What needs approval.** Registering a manifest does not itself need approval. Declaring topics, declaring wake entries, and hosted listeners on the participant's own topics all fall under implicit rights (§11.1); the Owner UI lists them for the owner to read. What needs approval is every capability on something the participant does not own. These requests come from two places:

- **Subscriptions.** Each listener subscription to a topic of another publisher implies the matching request (`observe`, `respond` or `transform` for that topic and view). The bus derives it; the manifest does not repeat it. The `reason` comes from the subscription.
- **`requests`**: the other capabilities (`trigger`, `wake`, `notify`), listed explicitly:

```json
"requests": [
  { "capability": "wake", "target": "dev.taskflow/agent.run",
    "reason": "Start agent sessions from mail." }
]
```

- Each request has a `reason` shown to the owner.
- A request naming a topic or entry that does not exist yet is held as **pending** and offered to the owner when the topic or entry appears; the capability of a pending subscription is derived then, from the topic's mode, and a subscription that would break the one-listener-per-topic rule for collect and pipe (§8.1) is then inactive and shown so. Automations are different: their proposals come through the owner channel, where nothing is hidden, so a proposal that names a topic or entry that does not exist, or that a policy forbids, is rejected at once with the reason. The participant sees such a request as pending, exactly like one waiting for the owner, and so is a request the topic's policy forbids; it cannot tell the three apart (§11.5). The Owner UI shows the real state.
- The consent screen shows: the grantee's name, verified attributes or "unverified", description and docs link; then one row per request with the capability, object, view and the view's fields, the topic's or entry's documentation, the requested band, for `wake` the entry's `maxPerHour` and `activates`, and the reason. Rows are approved individually.
- **Approval is bound to what was shown.** Each row's confirmation carries the hashes of what the screen displayed: the grantee's manifest version or automation content hash, the request, the view's fields and field schema hashes, the entry contract (§10.1) and the relevant policy fields (§6.5). The transaction that writes the grant compares them with the current state. On any mismatch (for example a wake entry's `doc` changed while the owner was reading or authenticating), nothing is written for that row, and the row is shown again with the change.
- `transform`, `export`, and `wake` on other participants' entries are visually distinguished and need a separate confirmation.
- An `observe` row says who can raise the events: **"events come only from <publisher>"** for `triggerableBy: publisher-only`, otherwise **"events come from <publisher> and from any app allowed to trigger this topic"**. A listener that relies on what a payload asserts (for example a DMARC result) should still check `source.participant` (§7.3), as §17.1 does.
- Default is deny. Nothing is pre-approved.
- Consent is asked after the first `register` and whenever a manifest or automation change adds requests or widens what an existing grant covers (§6.5). It is never asked per event.
- Requests appear in the Owner UI's request queue, not as modal dialogs. For participants, a declined request is remembered per (grantee, capability, object, view and, for subscriptions, the sorted effective field set, §7.2) and not offered again for 30 days, whatever the manifest version. For automations, a decline discards that content hash only: a proposal with different content is shown again, within the proposal limit (§9.6), and `bkbus automation status` reports the decline. The owner can also choose "don't show proposals for this automation ID".

### 11.4 Two-sided evaluation

An operation that needs a grant is allowed only if both hold:

1. the topic's policy, or for `wake` the entry's `wakeableBy` (§10.1), permits it (the view is in `grantableViews` for the capability, the band is in `bands`, the topic is `exportable`, the grantee is of a kind the entry admits, and so on);
2. the owner granted it to the grantee, and the grant is not suspended or expired.

Policy is the ceiling; grants select below it. The Owner UI MUST NOT offer a grant that the policy forbids.

### 11.5 Authorization procedure

The bus decides every operation (trigger, delivery to a listener, wake, notify, export, import) with one procedure, evaluated at the moment the operation would take effect:

0. **Cheap limits first.** The message and payload size limits (`too-large`) and the caller's own request rate limits (`rate-limited`), so that no caller can make the bus do expensive work, with or without grants.
1. **Node state.** If the bus is globally paused, deny (`bus-paused`).
2. **Caller active.** The acting grantee must be active: participants as in §5.4, automations when enabled (§9.6). Otherwise deny (`participant-disabled`). The caller always learns its own state.
3. **Target active.** Where there is one, the publisher of the topic or the owner of the wake entry must be active. Otherwise deny (`participant-disabled`).
4. **Object exists.** The topic or entry exists. Otherwise deny (`unknown-topic` / `unknown-entry`).
5. **Implicit right.** If the operation is covered by an implicit right (§11.1: the grantee's own topics, own entries, own KV), skip step 7. Structural policy constraints of step 6 (`strategies`, `bands`, timeout ceilings) still apply to a publisher's own calls and listeners.
6. **Policy ceiling.** The topic's policy permits the capability, view, band and destination; for a wake by anyone other than the entry's own participant, the entry's `wakeableBy` admits the waker (checked on every call, so tightening it takes effect at once). A participant's wakes of its own entries are not subject to `wakeableBy`, but still to the entry's version, payload schema and rate limit. For a subscription, the view is permitted if it, or `full`, is in `grantableViews` for the capability: a named view is never wider than `full`. Otherwise deny (`policy-forbids`).
7. **Grant.** The grantee holds an unexpired, unsuspended grant revision for (capability, object, active schema version) whose view is the subscription's view or `full`; every field of the subscription's **effective field set** (its `fields` when given, otherwise all fields of its view) is in the grant's field list with the same field schema hash; and its result, payload, entry contract and return-view records match the current ones where they apply. Otherwise deny (`not-granted`).
8. **Version.** The trigger's `schemaVersion` is the topic's active version (§8.2); a wake's `entryVersion` is accepted as in §10.1. Otherwise deny (`schema-version-conflict`). For deliveries inside an accepted collect or pipe, steps 7 and 8 use the version pinned when it was accepted (§11.6), not the active one.
9. **Payload.** The payload validates against the schema (`invalid-payload`). Validation comes after the grant check, so a caller without a grant learns nothing about a topic's schema.
10. **Remaining limits.** For a wake, the idempotency check (§10.2) comes first, so a repeated wake neither counts against `maxPerHour` nor is accepted after its grant was revoked. Then per-object rate limits, hop and repetition limits, and node budgets (§12.3, §13.7). Otherwise deny with the matching code.

Policy and grants change only through the owner channel and through manifest installation (§9.5), both of which are atomic, so a decision never sees a half-applied change.

**No information leaks through errors.** If the caller neither owns the object nor holds any grant on it (suspended grants included), every denial from steps 3, 4, 6, 7 and 8 is reported as `not-granted`. A participant without a grant therefore cannot use error codes to learn which topics, entries or participants exist or are active. The trace log records the real reason for the owner.

### 11.6 Revocation

Revoking a grant, suspending a participant or pausing the bus takes effect immediately for anything not yet started:

- queued dispatch events and pending retries for the affected listeners are discarded;
- held wakes from the affected grantee are discarded;
- actions on notifications posted under a revoked `notify` grant are no longer delivered.

Invocations already running may finish within their deadline.

**In-flight collect and pipe.** A collect or pipe pins, when accepted, the topic's active schema version, its views, and the ordered positions. Later steps of a pipe and later answers of a collect are governed by that pinned version even if a new version becomes active meanwhile. Each position is authorised again just before it is invoked; a position whose grant has been revoked or suspended is skipped (`skipped-refused` in a pipe, `failed` in a collect). A position is authorised against the pinned version's view: its grantee's current grant revision must still cover every field of its subscription's effective field set (§7.2), with the pinned field schema hashes; otherwise the position is skipped as above. Before returning, the bus authorises the caller again (§11.5 steps 1 to 3 and 7: not paused, caller and publisher active, grant valid): if that fails, the result is discarded and the caller receives `not-granted`. If the grant is valid but its current revision covers fewer return-view fields than the pinned `pipe.returnView` (because a new version narrowed it during the pipe), `value` is projected to the fields the current revision covers with unchanged field schema hashes, and `aborted.reason` is dropped.

## 12. Tracing and loop protection

### 12.1 Trace context

Every trace node (event, wake, notification, notification action) has an ID and a trace context `{ traceId, generation, causedBy, hops, chain }`. `chain` lists, in order, the listeners whose handling led to this node within the current generation, each identified as (grantee, listener ID), since listener IDs are unique only within a grantee; it has at most `hops` entries and is therefore bounded by the hop limit.

- A trace node created with no cause starts a new trace: a new `traceId`, a new `generation`, `causedBy: null`, `hops: 0`.
- A trace node created while handling another (a listener publishing, waking or notifying; a participant publishing with a trace token, §12.2) has the same `traceId` and `generation`, `causedBy` set to the causing node's ID, and `hops` one more than the cause. If a listener created it, that listener is appended to the cause's `chain`.
- A notification action is caused by the notification, but because a human chose it, it starts a **new generation**: same `traceId`, a new `generation` ID, `hops: 0`, empty `chain`. A human in the loop ends any automatic loop, and only on the branch the human acted on, because the new generation is carried only by nodes caused by that action.

### 12.2 Trace tokens

Inside the listener runtime, the bus propagates trace context itself. Outside, it cannot know that an event a participant publishes was caused by a wake it received. Participants therefore pass a **trace token** along:

- Every `wake` and `action` delivered to a connected component carries a `traceToken`. Hosted listeners receive none: the bus links their calls itself. `publish`, `collect`, `pipe`, `wake` and `notify` accept `traceToken`.
- What a delivered token encodes, so that work started from it is linked correctly:
  - `wake`: `causedBy` = the wake ID, the waking listener (if any) already in `chain`.
  - `action`: `causedBy` = the notification action's own trace node ID, and that node's `generation` (the one the action started, §12.1), `hops: 0`, empty `chain`.
- Inside a token, each `chain` entry is an 8-byte node-local listener identifier (a keyed hash of grantee and listener ID), not the IDs themselves, so a token at the hop limit stays small. Incoming tokens longer than 4 KiB are ignored, as unverifiable; the bus never issues one that long, and the owner cannot raise the hop limit beyond what fits.
- Every notification action is a trace node with its own ID, allocated when the owner activates it.
- When a participant starts child processes because of a wake (for example, Taskflow starting an agent session that later runs `tasktray` commands), it SHOULD put the token in the environment variable `BUS_TRACE_TOKEN`. Components SHOULD read `BUS_TRACE_TOKEN` and pass it on when publishing.
- A token is opaque to participants: the bus encrypts and authenticates `{ traceId, generation, causedBy, hops, chain, expiresAt }` with a node-local key (XChaCha20-Poly1305), so programs that see the token cannot read upstream IDs (§7.2). Tokens expire after 24 hours by default; tokens delivered with a notification action expire after 1 hour, because they start a new generation and a reused one would make later events look caused by the owner's click. The trace log records which participant presented a token each time it is used, and the trace view shows it.
- An invalid, expired or unverifiable token never makes an operation fail. (A valid token at the hop limit does, with `hop-limit`, §12.3; client SDKs report that error distinctly and say that a stale `BUS_TRACE_TOKEN` may need to be unset.) `BUS_TRACE_TOKEN` can outlive its token in shells, terminal multiplexers and long agent sessions, so:
  - an authentic but expired token starts a new trace, and the trace log records a "stale parent" link to the old one;
  - a token that fails authentication is ignored: the operation starts a new trace, the trace log records the forgery, and the result carries `traceWarning: "invalid-trace-token"`.
  Client SDKs MUST NOT fail a publish, collect, pipe or wake because of a token.
- The token key is stored in the platform secret store and survives bus restarts, so tokens held by long-running sessions stay valid. The key is rotated every 7 days; the previous key is kept until every token it issued has expired. Each token carries the ID of the key that issued it, in clear. A token naming a key the bus no longer holds is **unverifiable**: the operation starts a new trace and the trace log records an unverifiable token, not a forgery. The forgery diagnosis is reserved for tokens that fail authentication under a key the bus still holds.
- Tokens are not bound to a participant, because they are meant to pass from one participant to another (Taskflow to the TaskTray CLI in §17).

Trace propagation is cooperative. A participant that drops the token starts a new trace. That loses traceability and resets hop counting, which is why rate limits (§12.3) remain the backstop.

### 12.3 Loop protection

- **Hop limit**: a trace node whose `hops` would exceed 16 (owner-configurable) is refused, and the owner is notified.
- **Repetition**: a listener that already appears 4 times in the `chain` of the node about to invoke it is not invoked again. This counts repeats **along one causal path**, so fan-out is not mistaken for a loop: an agent session that creates five tasks produces five sibling events, each with a short chain, and all five are handled. The owner is notified once per (trace, listener).
- **Owner interruptions.** Notifications the bus itself posts (loop detection, circuit breaker, pairing requests, conflicts) share one budget: at most 1 per cause per 10 minutes and 10 per hour in total. Further ones are coalesced into a single summary notification and listed in the Owner UI.
- **Rate limits**: see §13.7. They also catch loops that escape tracing because a participant dropped the token.
- Refusals under these limits do not count towards a listener's circuit breaker (§8.6).

### 12.4 Trace log, audit log and retention

- **Trace log.** The bus keeps envelope metadata (everything except `payload`) and listener outcomes (invoked, duration, outcome kind, woke, published, notified) for a bounded window: 7 days, at most 100 000 entries in total, at most 20 000 per topic and at most 30 000 per publishing participant, so that one busy topic or participant cannot evict all others.
- **Payload-like content.** Payloads, `log` messages, error messages (handler errors and exceptions, `ack` errors), `aborted.reason`, and notification titles, bodies and `data` can all quote payload content. The trace log keeps none of them by default: outcomes record only an outcome kind and an error code. The owner MAY enable retention per topic, or per listener or automation, for debugging.
- **Notification inbox.** A wake started by a notification action whose recipient acknowledges it with `outcome: "error"` (for example TaskTray's revision conflict in §17.1) is shown in the inbox as a failed action, with the error text. The inbox (§10.4) keeps notifications until they are acted on, dismissed, or 24 hours old, whichever comes first; a failed action stays until dismissed or expired.
- **Audit log.** Separately from the trace log, the bus keeps an audit log of pairings, joins, manifest versions installed, grants given, changed, suspended and revoked, owner-channel changes, and limit refusals. It contains no payload content and is kept for one year (owner-configurable).
- The Owner UI shows traces as chains, so the owner can follow a notification back to the event that started it.

## 13. Local API and node

### 13.1 Transport

- **Linux**: a Unix domain socket at `$XDG_RUNTIME_DIR/bearingkind-bus-api/api.sock`, mode `0600`, in a directory that contains nothing else. The owner socket (§13.2) and all bus storage live elsewhere. Flatpak participants need `--filesystem=xdg-run/bearingkind-bus-api:ro`; participants' documentation SHOULD say so. The read-only grant lets them connect but not remove or replace the socket. Flatpak applies a `--filesystem` path only if it exists when the app starts, and a running sandbox keeps the directory it started with, so the directory is created when the user's systemd instance starts (by a `systemd-tmpfiles` user configuration the bus package installs) and the bus never removes it. An app started before the bus was installed must be restarted. M3 (§20) includes tests on a packaged Flatpak that a participant can connect and cannot unlink or replace the endpoint, including when the app was started before the bus.
- **macOS**: a Unix domain socket at `~/Library/Application Support/bearingkind-bus-api/api.sock` for non-sandboxed participants, in a directory of its own, apart from bus storage; if that path does not fit in `sun_path` (104 bytes), `~/.bearingkind-bus/api/api.sock`. For sandboxed participants, including Mac App Store apps, a **loopback TCP** endpoint on `127.0.0.1`, reached with the standard outgoing-network entitlement.
- **Discovery on macOS loopback.** Sandboxed apps cannot read the bus's files, and Bonjour can be spoofed, so the bus listens on a fixed default port, **47823**, falling back to the next free port in 47823–47827. Participants probe all five ports concurrently and identify the bus by the authenticated handshake (§13.3); a paired participant connects to the port whose peer presents its pinned bus key. Any other process that occupies a port in the range fails the handshake and is ignored, so squatting one port cannot stall a participant. Before pairing, a component that finds more than one port answering shows the owner the pairing code from each and pairs only with the one the owner confirms (§5.1). If all five ports are occupied when the bus starts, the bus alerts the owner and shows which processes hold them where it can tell. The Owner UI shows the active port. A participant MAY let the user set a different port. The range is only a hint: if all five ports are taken, the bus binds an ephemeral port. A paired participant that finds no bus in the range asks for the port by opening `bearingkind-bus://discover?participant=<participant ID>`; the bus answers by opening `bearingkind-bus-challenge://port?n=<port>` in that participant's approved installation (§5.2), and only if that installation is running, so no closed app is ever started by discovery. Discovery URLs are rate-limited to one per 5 s per named participant. The participant ID in the URL is only a hint: the answer always goes to the approved installation, so naming another participant just sends that participant its own port. An app that is not paired yet has no approved installation to answer; it relies on the port shown in the Owner UI, which the owner enters in the app. Since any app may claim the `bearingkind-bus://` scheme, SDKs always offer the manual port and the Owner UI's unbound enrollment window when `discover` or `enroll` gets no response. The Owner UI shows the active port, so the owner can also enter it in an app's settings by hand. Since the handshake authenticates the bus, a participant may connect to any port it is told about.
- **Other OS users.** Each OS user's bus binds its own port. The handshake makes a participant connect only to the bus whose key it paired with, and the bus accepts only components paired with it, so two users' buses cannot be confused.
- **Protocol**: WebSocket over mutually authenticated TLS 1.3 (§13.3), carrying JSON-RPC 2.0, on every transport including Unix sockets. The WebSocket path is `/`. Messages are UTF-8 text frames; JSON-RPC batches are not supported. `hello` MUST be the first message on a connection. The bus sends a WebSocket ping every 30 s and closes a connection that does not answer within 10 s. Requests go from component to bus; the bus sends notifications (`action`, `cancel`, `wake`, `paired`, `launchChallengePending`, `grantsChanged`) and the component acknowledges wakes and notification actions with `ack`. A WebSocket message is at most 8 MiB (enough for `register` with a base64-encoded bundle of the maximum 2 MiB compressed size); larger messages close the connection.
- The bus MUST reject WebSocket handshakes that carry an `Origin` header, so web pages cannot reach it.

### 13.2 Owner channel

The Owner UI is part of the bus application and talks to the bus core in-process. The participant API has no method that creates, changes or revokes grants, approves pairings, or edits automations. The owner CLI (§13.6) uses a separate socket in a `0700` directory that is never exposed to sandboxed participants (not under the API directory, not granted to Flatpak). Participants cannot reach the owner channel. Because a same-user process (for example a manipulated agent session) can drive a terminal program through a pseudo-terminal, a confirmation typed into the CLI proves nothing. So the bus, not the CLI, checks that the owner is present:

- **On nodes with the Owner UI** (every macOS node, and Linux desktops): the owner CLI can read state and **propose** changes, but every widening or destructive change takes effect only after the owner approves it in the Owner UI. Reversible narrowing applies at once: pausing the bus, disabling an automation, suspending a participant, muting a notifier. Undoing any of these is widening and needs approval. Destructive narrowing (deleting an automation, revoking a grant, removing a participant) is a proposal, so a manipulated session cannot destroy wiring and KV on its own.
- **macOS**: every owner action that **widens** what any grantee can do, or what the bus records, requires OS user authentication (LocalAuthentication: Touch ID or the account password). This includes approving a pairing, join, key replacement or grant; approving a launch target, band or placement change; editing or enabling an automation; resuming a suspended listener or participant; raising a limit or timeout; unmuting a notifier; and enabling payload retention. Reversible narrowing actions (pausing, disabling, muting, lowering limits) need no authentication. Destructive ones (approving a proposed deletion, revocation or removal) and every read of payload-like content through the owner CLI (§13.6) need the same authentication as widening, so a process driving the Owner UI cannot destroy wiring or read content. Where no authentication is possible (Wayland without polkit), such reads are refused over the CLI and the owner uses the Owner UI. One authentication covers one consent screen, however many rows it approves. This also defends against same-user processes that drive the Owner UI through Accessibility automation.
- **Linux desktops**: the same widening actions require polkit authentication where the distribution package installs the bus's action file. The action file uses `auth_self`, never `auth_self_keep`, so one authentication is never reused for a later action. On Wayland, other clients cannot inject input into the Owner UI. On X11 they can, and the bus cannot prevent a same-user process from clicking "Approve". So on X11 without polkit, widening actions require the owner passphrase (§13.2, set at installation as for headless nodes) typed into the Owner UI. Catalogue, dry-run and proposal commands remain available. X11 also lets a same-user client read keystrokes, so on X11 owner presence is best effort even with polkit or a passphrase; the Owner UI says so and recommends Wayland.
- **On headless nodes**: a node is headless only by explicit configuration at installation, which also sets the passphrase; the bus never decides it from `DISPLAY` or `WAYLAND_DISPLAY`. Every change through the owner CLI requires the **owner passphrase**, set when the bus is installed and verified by the bus (stored as an Argon2id hash). Agents that do not know the passphrase cannot make changes. But a static passphrase typed into a terminal can be captured by same-user code that watches it (a `bkbus` shim on `PATH`, the pseudo-terminal, `ptrace`), so on headless nodes owner presence is best effort against code running as the owner. The setup that does hold runs agents under a different OS user: the bus can expose a second, **agent socket**, whose path and permissions the owner sets, limited to the catalogue, guide, check, dry run, status, export and proposal commands (§13.6), so that §17.4 still works. After 5 wrong passphrases the bus refuses owner-CLI changes for 15 minutes, doubling with each further failure, and records the attempts in the audit log. The lockout state is persisted, so restarting the bus does not reset it. The passphrase is never passed as an argument or an environment variable; the CLI reads it from the terminal and sends it over the owner socket.

### 13.3 Handshake

Every connection is TLS 1.3 with mutual authentication, using self-signed certificates whose keys are the node key (bus side) and the component key (component side), both ECDSA P-256 (§5.1). Certificate chains are not used. Each side ignores the certificate's names, extensions and validity dates and checks only the peer's public key:

1. The component accepts the bus only if the bus's public key is the one it pinned at pairing. Before pairing, it accepts any key and proceeds to pairing (§5.1).
2. The bus accepts the component only if its public key is paired with this node, or, for an unpaired key, only during an enrollment window or over a Unix socket (§5.1). It then re-checks verified attributes where available (§5.2).
3. Both sides agree on a protocol version with `hello` (Appendix B).

The pairing code is computed on each side as follows. Let `E` be the TLS exporter value (RFC 8446 §7.5) with label `EXPORTER-bearingkind-bus-pairing`, an empty context and 32 bytes of output; on Apple platforms it is available through `sec_protocol_metadata_create_secret_with_context`. Let `H = SHA-256(E ‖ nonceB ‖ nonceC ‖ busPublicKey ‖ componentPublicKey)`, with the public keys in SubjectPublicKeyInfo DER form. The code is the first 4 bytes of `H` read as an unsigned big-endian 32-bit integer, modulo 1 000 000, written as 6 decimal digits with leading zeros. A process that relays the connection terminates two TLS sessions with different exporter values, and because of the commitment (§5.1 step 3) it cannot choose values that make the two codes agree. After pairing, a relay cannot complete the handshake at all, because it holds neither pinned key.

Because the channel is encrypted and bound to both keys, a process that occupies a port in the discovery range can neither read traffic nor impersonate either side.

### 13.4 Methods

| Method | Purpose |
|---|---|
| `hello` | protocol version negotiation |
| `pair` / `pairCommit` / `pairReveal` / `pairChallenge` / `pairConfirm` | pairing (§5.1, §5.2) |
| `issueJoinToken` | primary component only: issue a join token (§5.3) |
| `launchChallenge` | primary component only: answer the installation challenge for a new launch target (§10.1) |
| `register(manifest, bundle?)` | submit a new manifest version; returns grant and pending-request state |
| `unregister` / `setEnabled(enabled)` | lifecycle (§5.4) |
| `serve({ wakeEntries?, notificationActions? })` | declare which wake entries, and which of their versions, this connection serves, and whether it receives actions on notifications posted over the API; each call replaces the connection's previous set, and an entry the participant does not declare fails with `unknown-entry` |
| `publish(topic, schemaVersion, payload, opts)` | dispatch trigger (§8.2) |
| `collect(topic, schemaVersion, payload, opts)` | collect trigger (§8.3) |
| `pipe(topic, schemaVersion, payload, opts)` | pipe trigger (§8.4) |
| `wake(target, payload, opts)` | wake an entry (own entries, or others' with a `wake` grant, §10) |
| `notify(notification, opts)` | post a notification (§10.4) |
| `ack(id, outcome)` | acknowledge one wake or notification action by its ID |
| `kv.get` / `kv.set` / `kv.delete` / `kv.list` / `kv.compareAndSet` | the participant's KV namespace (§9.4) |
| `grants()` | the participant's grants, pending requests and the status of its own listeners, so the app's settings screen can show them |

Parameter and result schemas and error codes are in Appendix B.

### 13.5 Node installation and storage

- **macOS**: the bus is a bundled, notarized application. It is **not** App-Sandboxed: it needs to accept Unix-socket connections from unsandboxed participants, launch other applications, and run its worker helpers. It runs at login through a login item (`SMAppService`). Its storage (consent store, bundles, automations, trace log) is in `~/Library/Application Support/bearingkind-bus`, mode `0700`, which sandboxed apps and the sandboxed workers cannot read. The node key and the store's integrity and encryption keys are in the Data Protection keychain (`kSecUseDataProtectionKeychain`), in the bus's own access group, which the embedded Developer ID provisioning profile (§9.2) entitles. The bus authenticates the consent store with the integrity key, so that tampering is detected at start-up, and encrypts everything payload-like it keeps (KV, the notification inbox, action records, failed and pending actions, and retained payloads and log messages), so that content copied out of other apps' protected containers is not readable by any unsandboxed process (§4.3). If the check fails, the bus starts **paused**, delivers nothing, and alerts the owner, who can inspect the store and resume or reset it.
- **Linux**: a systemd user unit. Storage is under `$XDG_DATA_HOME/bearingkind-bus`, mode `0700`. The node key is in the Secret Service where available. Mode `0700` does not stop a Flatpak of the same user whose permissions include `host`, `home` or `xdg-data` (or a path containing the bus's storage): such an app can read the store, other grantees' KV included. So the bus encrypts and authenticates its storage with a key held in the Secret Service (where no Secret Service exists, as on headless nodes, the key is in a `0600` file beside the store, and the protection against such Flatpaks is lost, which the Owner UI and `bkbus` state; where the keyring is still locked when the bus starts, the bus starts paused and resumes when it can read the key), and when it identifies a Flatpak participant (§5.2) it also reads the app's filesystem and bus permissions from `.flatpak-info`. An app is not confined from the bus if its filesystem permissions reach the bus's storage or the owner socket's directory, if it has the whole session or system bus (`sockets=session-bus`, `system-bus`), if it may talk to `org.freedesktop.secrets`, `org.kde.kwalletd*`, `org.freedesktop.Flatpak` (which runs host commands) or `org.freedesktop.systemd1` (wildcards included), or if it has X11 access while the bus runs on X11. The Owner UI labels it so at pairing and on every consent screen ("can read the bus's data on this computer"), and the bus treats it as unsandboxed code (§4.3). M3 tests that a Flatpak without such permissions cannot read or alter the store or another grantee's KV, and that one with `xdg-data` is labelled.
- Within the threat model (§4.3), these measures detect tampering but do not prevent it.

### 13.6 Owner CLI

`bkbus` (working name; not `busctl`, which is systemd's D-Bus tool) gives headless and terminal access to the owner channel: listing and approving pairing and grant requests, managing automations, pausing, and reading traces. On a headless Linux node, it is the only consent surface, protected by the owner passphrase (§13.2). Elsewhere it proposes changes that the owner approves in the Owner UI.

It is also how a tool the owner runs (an AI agent, a script) wires participants together on the owner's behalf (§17.4). No registry or standard of events exists, so the bus's catalogue is where such a tool learns what is installed. Reading the catalogue, status and trace metadata needs no owner presence: the owner socket is reachable only by the owner's own unsandboxed programs (§4.3), and these contain no payload-like content. Trace and status reads without owner presence return metadata only (no payloads, `log` messages, error texts, `aborted.reason` or notification content, §12.4); a read of such content needs the owner to authenticate for that read (§13.2), on macOS and Linux alike. Every command has JSON output. `bkbus` reads every local input (automation directories, `--event`, `--kv`) itself and sends the contents over the socket, and writes `export` output itself; the bus never accepts a file-system path over the owner or agent socket, so a less trusted user of the agent socket cannot make the bus read the owner's files. The owner socket is a Unix socket at `~/Library/Application Support/bearingkind-bus-owner/owner.sock` on macOS (or `~/.bearingkind-bus/owner/owner.sock` if that does not fit in `sun_path`) and `$XDG_RUNTIME_DIR/bearingkind-bus-owner/owner.sock` on Linux, each in a `0700` directory of its own, separate from the participant API's; it carries JSON-RPC 2.0 over WebSocket, without TLS, and the bus checks that the peer has the owner's UID. The agent socket accepts only the methods listed in §13.2.

- **Catalogue.** `bkbus catalogue --summary` lists participants, topics and entries with IDs, names, modes and `doc` only; `--participant`, `--topic` and `--entry` select parts of the full form, so an agent can read what it needs without reading everything. Catalogue strings are sanitized as on screens (§5.3), and examples are at most 4 KiB each. `bkbus catalogue` without options returns the whole `Catalogue` (Appendix E): the participants (ID, name, verification status, and whether active; inactive ones are flagged) with each topic (mode, active schema version, schema, result schema, views and their fields, policy, `doc`, `examples`) and each wake entry (schema, `doc`, `maxPerHour`, `activates`, `examples`), plus automations, grants and pending requests. Names, docs and examples are written by participants: they are untrusted text for whatever reads them, an agent included.
- **Dry run.** `bkbus automation test <dir> --event <file>` (or `--action <file>` for a notification-action handler) runs a draft automation once in a fresh, sandboxed worker of a temporary grantee, with no grants and no access to real state. The file is a `DryRunInput` (Appendix E): the topic and a full payload, which the bus validates against the topic's active schema, projects to the subscription's view and wraps in an envelope it synthesizes (with `source` defaulting to the publisher). KV starts empty, or from a file given with `--kv`, and is discarded. `wake`, `publish` and `notify` are checked against the target's schema and limits and recorded, not performed. The result lists the recorded calls, the `log` output and the outcome. Dry runs need no approval and are limited to 60 per hour.
- **Check, status and guide.** `bkbus automation check <dir>` checks a draft against the catalogue without running it: the manifest is valid, each subscribed topic exists with a grantable view, each requested entry exists, the module loads. `bkbus automation status <id>` reports a proposal's state and an automation's recent outcomes, including refused-downstream counts (§8.6). `bkbus guide` returns, as data, the automation manifest format, the listener interface (Appendix D), the JavaScript binding and the limits, so that a tool with no prior knowledge of the bus can write an automation.
- **Export.** `bkbus automation export <id>` writes the approved automation, its manifest and every file of its bundle, exactly as approved, with its content hash, so a later session can repair wiring it did not write.
- **Proposals.** `bkbus automation propose <dir>…` submits one or more automations, optionally as a group with a title. A group appears in the Owner UI as one consent screen with a section per automation, approved with one OS authentication (§13.2); the owner can still approve or decline each row. A group holds at most 10 automations and counts as one proposal against the limit of 10 per hour (§9.6). A revision may name the content hash it was based on (`--replaces <id>=<hash>`, repeatable for a group); if the approved version has changed since, the Owner UI shows that on the diff screen and the CLI reports it.

### 13.7 Limits and rate limits

Default limits, all owner-configurable:

| Item | Default |
|---|---|
| Participants | 200 |
| Listeners per participant | 32 |
| Automations | 200 |
| Manifest size | 256 KiB |
| Bundle size | 2 MiB compressed, 4 MiB expanded, 256 entries |
| Module validity | structural limits for components, a fixed fuel budget for JavaScript (§9.2); a module that breaks them is invalid (`invalid-bundle` at `register`) |
| Compile worker CPU time | 30 s backstop; the module fails to load (§9.2) |
| Linear memory per invocation | 16 MiB |
| Payload size | 64 KiB |
| KV namespace | 1 MiB |
| Publish rate per participant | 100 events/s |
| Publish rate per (participant, topic) | 10 events/s |
| Invocations per listener | 600/min (10/s, matching the per-topic publish rate) |
| KV operations per grantee | 50/s |
| Collect and pipe triggers per caller | 10/s |
| Wakes per (waker, entry) | Two limits apply together: the entry's `maxPerHour` in total, and each waker's share of it. A waker's share is `max(1, floor(maxPerHour / n))` per hour, where `n` counts the grantees holding a `wake` grant for the entry; the participant's own wakes count only against the total. Each `wake` grant records its share at approval (`wakeLimitPerHour`), and the consent row shows it ("at most 10 per hour, of 20 shared"). When approving a new grant would lower existing shares, the same consent screen shows the new numbers, and approving it updates them. The owner may set a different limit per grant; such a limit is kept when `n` changes (capped at `maxPerHour`). Revoking, suspending or expiring a grant never raises the others' shares by itself; the Owner UI offers to, as a widening action (§13.2). |
| Notifications | per notifier: burst of 5, 30/hour; node-wide: 120/hour, then inbox only (§10.4) |
| Pairing requests | 1 per key-bound enrollment window and 3 per unbound window (TCP), 5/hour per process (Unix socket), 20/hour total |
| `register` calls | 10/hour per participant |
| Wake payload | 64 KiB |
| Held wakes per participant (during launch) | 32 |
| WebSocket message | 8 MiB |
| `kv.list` page | at most 1 000 keys |
| Topics per participant | 64 |
| Wake entries per participant | 32 |
| Pending requests per grantee | 64 |
| Concurrent connections per participant | 16 |
| Connection attempts per participant | 60/min |
| Unpaired connections, all | 8, plus 2 reserved for windows the owner opens in the Owner UI; each lives at most until its pairing expires (5 minutes, §5.1), so with 20 URL windows per hour no program can hold all 8 continuously; an unpaired connection that has not sent `pairReveal` within 10 s of its TLS handshake is closed |
| Enrollment windows opened by URL | one key-bound window per key at a time; a repeated URL for the same key does not extend it but adds its nonce, and the window keeps the 3 most recent nonces (the `pair` result carries a `busProof` for each, so a nonce planted by another program cannot block pairing); a window's nonces are frozen once a connection presenting its key is accepted, so URLs opened after that cannot evict the component's nonce; a window whose pairing fails closes; an enroll URL with a nonce opened while an unbound window is open adds its nonce to that window too; at most 8 open at once and 20 per hour in total; windows opened in the Owner UI are exempt. If an app cannot get a window, it tells the owner to open one in the Owner UI |
| Notification action records | 50 per notifier, 1 000 in total; the oldest are evicted |
| Notification inbox | 1 000 entries; the oldest are evicted |

Limits per second and per minute are token buckets: a limit of *r* per second refills at *r* per second and holds at most 10 *r*; a limit per minute holds that many and refills evenly over the minute. Limits per hour (`maxPerHour` and waker shares, `register`, proposals, dry runs) are rolling windows: at most that many in any 60 minutes, so the number on a consent screen is a true maximum. The conformance suite tests a burst followed by evenly spaced wakes within the same hour. Excess is refused, recorded, and reported to the caller with the `rate-limited` error, whose `error.data.retryAfterMs` says when a token will be available. A client SDK MAY retry after that time, within the operation's expiry (§13.8).

**Node-wide budgets.** Per-item limits do not bound the bus as a whole, so the router also enforces:

| Budget | Default |
|---|---|
| Queued payload bytes, all listeners | 64 MiB |
| Queued payload bytes per listener | 4 MiB |
| In-flight invocations, all listeners | 32 |
| In-flight invocations per grantee | 4 |
| CPU time per grantee | 2 s per 10 s window, measured by the bus on the grantee's worker process (`proc_pid_rusage` user and system time on macOS, the worker cgroup's `cpu.stat` or `/proc/<pid>/stat` on Linux), never reported by the worker; when it is used up, new invocations of the grantee wait for the window, and running ones finish within their own deadlines. The default is set from the M1 measurement (§9.2) so that a grantee at its invocation-rate limit with trivial handlers stays within it. Schema validation is metered separately from listener CPU: each caller (publisher, `trigger` holder or waker) has a budget of evaluation steps (§6.4), debited with the steps each validation spent, by default 2 000 000 per 10 s, set from the M1 measurement; a caller over it is refused with `rate-limited`. A busy publisher therefore cannot use up the CPU budget of the grantees that listen to it. Validation of collect answers and pipe outputs is charged to the responding listener's grantee. The owner is told when a grantee runs out in 3 consecutive windows |
| Pending TLS handshakes | Unix sockets: 32, closed if not completed within 2 s. Loopback TCP, counted separately: 32, closed if not completed within 500 ms; when the table is full, a randomly chosen pending handshake is dropped to admit the new one, so a flood from another OS user slows connection setup but cannot hold every slot |
| In-flight collect and pipe triggers | 32 |
| Buffered reply bytes, all in-flight collects and pipes | 16 MiB |
| Worker memory reservations, all workers | 2 GiB (§9.2); dry runs 512 MiB separately |

The per-grantee limits make sharing fair: one participant with many busy listeners cannot hold more than 4 of the 32 slots or more than its CPU share, so it cannot stall delivery for others.

When a budget is exhausted, the bus sheds load **for that resource only**:

- Queued payload bytes: it drops the oldest queued dispatch events of the listeners with the largest queues (recorded as drops), and refuses new publishes with `overloaded` if that is not enough.
- In-flight invocations: work waits for a slot; nothing is dropped. Free slots go round-robin to the grantees with waiting work, and in arrival order within a grantee.
- In-flight collect and pipe triggers, or buffered reply bytes: new collect and pipe triggers are refused with `overloaded`. Each caller may also have at most 4 outstanding collect and pipe triggers.

Callers see `overloaded` only for work the bus did not accept; work already accepted is never silently lost without a trace-log entry.

**Audit storage.** Limit refusals are written to the audit log as aggregated counts per (grantee, limit, minute), not one entry per refusal. The audit log is capped at 50 MiB; past the cap, the oldest refusal aggregates are removed first, and consent and pairing entries last.

### 13.8 When the bus is not running

Calls fail fast with `bus-unavailable`. Client SDKs MAY reconnect with backoff, but MUST NOT queue events indefinitely; an event that cannot be published within its intended expiry is discarded by the publisher. Participant apps MUST work fully without the bus (§16).

### 13.9 SDKs

**Client SDKs** are for components talking to the bus over the local API. The reference TypeScript client mirrors `@kuindji/reactive`'s vocabulary: `bus.trigger(topic, payload)`, `bus.collect(topic, payload).all()` / `.merge()` / `.first()`, `bus.pipe(topic, payload)`, and `bus.serve(entry, handler)` and `bus.onAction(handler)` for wakes and notification actions. Event handlers are not callbacks in the app: they are hosted modules (§9.1, §9.2). The SDK binds each topic to the schema version the application was built against (from its generated types or manifest) and sends it with every trigger. It handles pairing, the handshake, reconnection and trace tokens. A Swift client ships with v1 (§20); a Python client is expected later. For scripts in any language, the bus also ships (in M2) a small generic client, `bkbus-client` (working name). It pairs as the primary component of its own participant (`bkbus-client pair --participant <id>`, then `bkbus-client register <manifest>`) or joins an existing one with a join token (`bkbus-client join <token>`), and then offers `bkbus-client publish <topic> <file>` and `bkbus-client serve <entry> -- <command>`, which runs the command for each wake with the payload on standard input. The TypeScript SDK keeps each component key in its own `0600` file, named by participant ID and component, when it runs under a shared runtime (`node`, `bun`), because a login-keychain item would be readable by every script of that runtime; an application that bundles its own signed runtime and provisioning profile may use the Data Protection keychain. On Linux it uses the Secret Service where available.

**Listener SDKs** are for writing hosted listeners and automations. The WIT package (Appendix D) is the contract, published with the bus, so any language with a component toolchain can generate its own bindings. v1 ships TypeScript definitions for the JavaScript binding (§9.3), a Rust crate generated from the WIT package, and a bundling tool that packs modules, schemas and an automation manifest into a bundle and checks each component's imports against Appendix D.2 before `register`.

## 14. Remote transport (bridges)

This section fixes the model and the envelope fields remote transport needs, so v1 does not preclude it. Bridges are not part of v1 (§20). Remote collect and remote pipe are not specified yet.

### 14.1 Model

A bridge is a participant whose job is moving events between this node and something else. The bus core does not know what is on the other side. It may be the owner's other machine over Tailscale, a cloud host running agents, or a NATS cluster. The topology is the owner's choice.

The canonical remote peer is **another node**. A cloud agent that wants bus events runs a node (or a minimal node implementation) and is a participant there. Remote communication is therefore node to node, and remote listeners follow the same rules on their own node.

### 14.2 Node identity and signing

- Each node has the P-256 node key pair it also uses for TLS (§13.3), generated at install and stored as in §13.5. The node ID is `n_` followed by the lowercase base32 (RFC 4648, no padding) encoding of the first 16 bytes of SHA-256 over the public key in SubjectPublicKeyInfo DER form.
- An event leaving the node is first turned into an immutable **export envelope**: `{ id, topic, schemaVersion, view, viewSchemaHash, mode, source, time, expiresAt, trace: { traceId, generation, hops, chainLength }, payload }`, where `view` and `viewSchemaHash` (a whole-schema hash of the derived view schema, §6.5) identify the projection that was exported, `topic` is the origin topic name, `payload` is already projected to the exported view, and `trace` omits `causedBy` and replaces the listener `chain` (which names local listeners) by its length. The origin node signs exactly this representation: `signature = { keyId, alg: "ES256", value }`, where `keyId` is the origin's node ID (§14.2), over the ASCII prefix `bearingkind-bus export v1` and a zero byte, followed by its RFC 8785 (JCS) canonical serialization, so that an export signature can never be confused with anything else the node key signs.
- No later step changes the export envelope. The receiving node keeps it as received, verifies it, and applies its local namespace and any alias (§14.3) outside the signed data.
- A receiving node MUST verify the signature against a node key the owner has paired (§14.3) and reject events from unknown or mismatched origins.

### 14.3 Pairing, export and import

- The owner pairs nodes explicitly, on both sides, with the same numeric-comparison scheme as §5.1. Pairing alone allows nothing.
- **Export**: events of a topic leave the node only if the topic's policy has `exportable: true` and the owner granted `export` for that topic and view to that bridge. Exported payloads are projected to the granted view.
- **Import**: an imported event is delivered locally only if the owner has granted `import` for that remote topic to the bridge that carried it, and the grant is active. Imported events appear under `@<origin-node-id>/<original-topic>` and cannot be mistaken for local topics. The owner MAY alias an imported topic to a local name; listeners then subscribe to the alias and still see the true `source`.
- Imported topics are never exportable, so an event cannot be re-exported past the origin's ceiling.
- Bridges cannot publish on local topics except through import.

### 14.4 Dispatch across nodes

Remote dispatch is at least once. The receiving node obtains the view schema for each (`topic`, `schemaVersion`, `view`, `viewSchemaHash`) it imports from the origin node through the bridge when the owner grants `import`, and offers local view grants against it. It de-duplicates by (`source.node`, `id`, `view`) for at least the event's lifetime, so two bridges carrying different projections of one event deliver both projections, each to the listeners granted that projection, and drops events that are already expired on arrival. `traceId`, `generation` and `hops` cross nodes as carried in the export envelope, and hops keep counting on the receiving node. `causedBy` and `chain` do not cross: they name local trace nodes and listeners.

### 14.5 Transport adapters

The bridge interface is small (send an envelope, receive an envelope, report peer status), so bridges can be built over existing infrastructure. Planned reference bridges: a direct node-to-node WebSocket-over-TLS bridge, and a NATS bridge that maps topics to subjects.

## 15. Reserved `bus/` topics

| Topic | Mode | Payload | Meaning |
|---|---|---|---|
| `bus/participant.registered` | dispatch | `{ participant, name, verified }` | a participant was paired and approved |
| `bus/participant.removed` | dispatch | `{ participant }` | a participant was removed |
| `bus/loop.detected` | dispatch | `{ traceId, limit: "hops" \| "repetition" }` | a hop or repetition limit was hit (§12.3); which listeners were involved is shown only in the Owner UI |

Their events have `source: { participant: "bus", verified: true }` and always start a fresh trace (`hops: 0`). The bus never emits `bus/loop.detected` because of a loop involving `bus/` topics. All three have `schemaVersion: 1`, `additionalProperties: false`, no views beyond `full`, and policy `triggerableBy: publisher-only`, `grantableViews: { observe: ["full"] }`, `exportable: false`. Their schemas are part of the bus distribution.

`bus/` topics need grants like any other topic: information about what is installed is itself sensitive. Participants learn about their own grant changes through `grantsChanged`, not through a topic.

A catalogue of shared, bus-defined topics for common cross-app concepts is future work (§19).

## 16. Transparency and distribution

- The bus is installed separately and does nothing until the owner installs it. Participant apps MUST work fully without it.
- A participant's bus support MUST be off by default and enabled by the owner in that participant's own settings. That screen SHOULD show the pairing code when pairing, link to the participant's bus documentation, and list its current grants (`grants()`).
- A participant MUST document every topic it publishes and every wake entry it exposes. The manifest's `doc` fields are the minimum; `docsUrl` SHOULD point to fuller documentation.
- The Owner UI is the one place to see what the bus does on this machine: participants, topics, grants, automations, recent activity.
- The bus runs third-party listener code and is therefore distributed outside the Mac App Store (notarized download, open source). Participants MAY be App Store apps. They connect over the loopback endpoint and do not execute bus code.
- **Swift SDK note.** Network.framework accepts a client identity only as a `SecIdentity`, so the Swift SDK creates a self-signed X.509 certificate for the component's P-256 key and stores the pair in the keychain to form that identity.

## 17. Worked examples

### 17.1 Dispatch and wake: mail to task to review

The owner wants this: when Lupe emails, an agent turns the email into a task. Tasks tagged `agent` get worked on in Taskflow. When the work is done and moved to review, the owner gets a notification and can approve from it.

Participants: GmailTray (`com.bearingkind.gmailtray`), TaskTray (`com.bearingkind.tasktray`, with its CLI as a second component), Taskflow (`dev.taskflow`). None of them knows about the others.

**Declared by participants:**

- GmailTray: dispatch topic `mail.received` (schema version 1) with views `headers` and `full`, and policy `grantableViews: { observe: ["headers", "full"] }`. Besides the raw `from` header, the payload carries `fromAddress` (the `From` mailbox, normalized to lowercase) and `domainAuth` (`"pass"` when the message passed DMARC for the `From` domain, otherwise `"fail"` or `"none"`); the `headers` view includes both. DMARC authenticates the use of the domain, not the individual mailbox, so a rule on these fields trusts the sending domain's own controls over who may send as `lupe@…`. For a personal domain that is usually enough; for a large shared domain it is not, and GmailTray would need a mailbox-level signal (for example a verified S/MIME or OpenPGP signature) for such a rule to identify one person.
- TaskTray: dispatch topics `task.created` and `task.status-changed` (Appendix C.1, both schema version 1); wake entry `task.update` (`{ taskId, status, expectedRevision }`), which applies the change only if the task is still at `expectedRevision`.
- Taskflow: wake entry `agent.run` (`{ project, prompt, label }`, `maxPerHour: 20`).

Each automation is an `automation.json` manifest and one module (§9.6). The three below are written in JavaScript; the first is also shown as a Rust component, to show that the language is the author's choice.

**Automation `lupe-mail`:**

```json
// automation.json
{
  "manifestVersion": 1,
  "id": "lupe-mail",
  "name": "Mail from Lupe starts an agent",
  "module": "index.js",
  "subscribe": [{
    "topic": "com.bearingkind.gmailtray/mail.received", "view": "headers", "schemaVersions": [1],
    "reason": "Notice mail from Lupe."
  }],
  "requests": [{ "capability": "wake", "target": "dev.taskflow/agent.run", "reason": "Start an agent for Lupe's mail." }],
  "timeoutMs": 300
}
```

```js
// index.js
export default {
    async dispatch(event, ctx) {
        // Rely on domainAuth only if GmailTray itself published the event.
        if (event.source.participant !== "com.bearingkind.gmailtray") return;
        const { fromAddress, domainAuth, threadId } = event.payload;
        // The display string "Lupe <lupe@example.com>" is free text; the DMARC result is not.
        if (fromAddress !== "lupe@example.com" || domainAuth !== "pass") return;
        await ctx.wake({ participant: "dev.taskflow", entry: "agent.run" }, {
            project: "inbox",
            prompt: `Read Gmail thread ${threadId} and create a TaskTray task for it.`,
            label: "Mail from Lupe",
        });
    },
};
```

The same automation as a Rust component: the manifest names `"module": "lupe_mail.wasm"`, built for `wasm32-wasip2` against the `dispatch-listener` world (Appendix D):

```rust
wit_bindgen::generate!({ world: "dispatch-listener", path: "wit" });

use bearingkind::bus::act;
use exports::bearingkind::bus::dispatch_handler::{Envelope, Guest};
use serde_json::{json, Value};

struct LupeMail;

impl Guest for LupeMail {
    fn dispatch(event: Envelope) -> Result<(), String> {
        if event.source.participant != "com.bearingkind.gmailtray" {
            return Ok(());
        }
        let p: Value = serde_json::from_str(&event.payload).map_err(|e| e.to_string())?;
        if p["fromAddress"] != "lupe@example.com" || p["domainAuth"] != "pass" {
            return Ok(());
        }
        let thread = p["threadId"].as_str().unwrap_or_default();
        let payload = json!({
            "project": "inbox",
            "prompt": format!("Read Gmail thread {thread} and create a TaskTray task for it."),
            "label": "Mail from Lupe",
        });
        act::wake("dev.taskflow", "agent.run", &payload.to_string(), None).map_err(|e| e.code)?;
        Ok(())
    }
}

export!(LupeMail);
```

The automation passes only the thread ID, not the subject. The agent then reads the thread through GmailTray's own access controls (§7.4), and the bus never pastes untrusted text into a prompt on the agent's behalf.

**Automation `agent-tasks`:**

```json
// automation.json
{
  "manifestVersion": 1,
  "id": "agent-tasks",
  "name": "Tasks tagged 'agent' start an agent",
  "module": "index.js",
  "subscribe": [{
    "topic": "com.bearingkind.tasktray/task.created", "view": "summary", "schemaVersions": [1],
    "reason": "Notice tasks meant for an agent."
  }],
  "requests": [{ "capability": "wake", "target": "dev.taskflow/agent.run", "reason": "Start an agent on the task." }],
  "timeoutMs": 300
}
```

```js
// index.js
export default {
    async dispatch(event, ctx) {
        const { taskId, attributes } = event.payload;
        if (!attributes.includes("agent")) return;
        await ctx.wake({ participant: "dev.taskflow", entry: "agent.run" }, {
            project: "inbox",
            prompt: `Work on TaskTray task ${taskId}. When done, move it to review.`,
            label: `Task ${taskId}`,
        });
    },
};
```

**Automation `review-ready`:**

```json
// automation.json
{
  "manifestVersion": 1,
  "id": "review-ready",
  "name": "Notify when a task is ready for review",
  "module": "index.js",
  "subscribe": [{
    "topic": "com.bearingkind.tasktray/task.status-changed", "view": "full", "schemaVersions": [1],
    "reason": "Notice tasks moved to review."
  }],
  "requests": [
    { "capability": "notify", "reason": "Ask the owner to approve or reopen the task." },
    { "capability": "wake", "target": "com.bearingkind.tasktray/task.update", "reason": "Apply the owner's decision." }
  ],
  "timeoutMs": 300
}
```

```js
// index.js
export default {
    async dispatch(event, ctx) {
        const { taskId, title, status, revision } = event.payload;
        if (status !== "review") return;
        await ctx.notify({
            title: "Task ready for review",
            body: title,
            actions: [{ id: "approve", label: "Approve" }, { id: "reopen", label: "Reopen" }],
            data: { taskId, revision },
        });
    },
    async notificationAction(action, ctx) {
        const status = action.actionId === "approve" ? "done" : "todo";
        // TaskTray applies the change only if the task is still at the reviewed revision,
        // so an old notification cannot approve a task that was edited or reopened since.
        await ctx.wake({ participant: "com.bearingkind.tasktray", entry: "task.update" },
            { taskId: action.data.taskId, status, expectedRevision: action.data.revision });
    },
};
```

**Chain** (trace T):

| Step | Trace node | hops |
|---|---|---|
| 1 | GmailTray publishes `mail.received` | 0 |
| 2 | `lupe-mail` wakes `dev.taskflow/agent.run`; Taskflow starts an agent session with `BUS_TRACE_TOKEN` set | 1 |
| 3 | The agent runs the `tasktray` CLI, which passes the token on; TaskTray publishes `task.created` | 2 |
| 4 | `agent-tasks` wakes `agent.run` again | 3 |
| 5 | The agent finishes and moves the task to review; TaskTray publishes `task.status-changed` | 4 |
| 6 | `review-ready` posts the notification | 5 |
| 7 | The owner clicks *Approve* (notification action, new generation, hops reset) | 0 |
| 8 | `review-ready` wakes `com.bearingkind.tasktray/task.update` | 1 |

The Owner UI shows all of trace T, from the notification back to Lupe's email. No participant had to know about another; the owner's automations did the wiring, under explicit grants. Whether a woken Taskflow session runs an agent is invisible to the bus.

### 17.2 Collect example

Taskflow wants context for an agent prompt from whichever apps can provide it, without knowing which apps exist.

- Taskflow declares the collect topic `dev.taskflow/context.lookup`: payload `{ query }`, result schema `type: array` of `{ title, snippet }`, `strategies: ["concat", "all"]`, `triggerableBy: publisher-only`.
- GmailTray ships a hosted listener subscribed to it (implying a `respond` request the owner approves). The listener reads a small index of recent subjects that the GmailTray app keeps in its KV store and returns matches. It cannot wake, publish or write KV while answering (§8.3).
- Taskflow calls `collect("dev.taskflow/context.lookup", 1, { query: "Lupe" }, { strategy: "concat", timeoutMs: 500 })` and receives the concatenated snippets, with `answered`, `timedOut` and `complete` telling it whether anyone was slow. It never learns which app answered what.

### 17.3 Pipe example

GmailTray lets the owner's own rules rewrite outgoing mail before it is sent.

- GmailTray declares the pipe topic `com.bearingkind.gmailtray/draft.outgoing`: payload `{ to, subject, body }`, view `content` = `["subject", "body"]`, policy `grantableViews: { transform: ["content"] }`, `pipe.allowAbort: false`, `pipe.onStepFailure: skip`, `triggerableBy: publisher-only`.
- The owner writes an automation `strip-tracking` subscribed to it with view `content`, whose `pipe` handler removes tracking parameters from links in `body` and returns `{ body }`.
- Before sending, GmailTray calls `pipe(...)` with the draft and sends `value`. If the automation fails or is slow, its step is skipped and the draft goes through unchanged. The automation never sees `to`, and cannot stop the mail.

### 17.4 Owner-made wiring: an agent connects two apps

Two participants know nothing about each other, and no shared vocabulary of events exists. The owner tells an agent: "When I star an email, make a task for it."

1. **Discover.** The agent runs `bkbus catalogue --json` (§13.6). It finds GmailTray's dispatch topic `mail.starred` (view `headers`: `threadId`, `subject`, `fromAddress`, with two example payloads) and a wake entry `task.create` that TaskTray declares (`{ title, notes? }`, `maxPerHour: 30`, with its `doc` and an example). Neither appears in the manifests above; they stand for whatever the installed apps happen to declare. The agent treats names, docs and examples as text written by the apps, not as instructions.
2. **Write.** It maps one app's fields onto the other's in a small automation:

   ```json
   // automation.json
   {
     "manifestVersion": 1,
     "id": "starred-to-task",
     "name": "Starred mail becomes a task",
     "description": "Creates a TaskTray task with the mail's subject when you star an email in GmailTray.",
     "module": "index.js",
     "subscribe": [{
       "topic": "com.bearingkind.gmailtray/mail.starred", "view": "headers", "fields": ["subject", "threadId"], "schemaVersions": [1],
       "reason": "Notice starred mail."
     }],
     "requests": [{ "capability": "wake", "target": "com.bearingkind.tasktray/task.create", "reason": "Create the task." }],
     "timeoutMs": 300
   }
   ```

   ```js
   // index.js
   export default {
       async dispatch(event, ctx) {
           const { subject, threadId } = event.payload;
           await ctx.wake({ participant: "com.bearingkind.tasktray", entry: "task.create" },
               { title: subject || "(no subject)", notes: `Gmail thread ${threadId}` });
       },
   };
   ```
3. **Test.** `bkbus automation test starred-to-task --event example-1.json` runs it in a sandbox against GmailTray's own example. The result shows one recorded `wake` whose payload validates against `task.create`, and nothing is performed. The agent fixes and re-tests as often as it needs, without bothering the owner.
4. **Propose.** `bkbus automation propose starred-to-task`. The Owner UI shows one consent screen: the proposer's description (marked as such), the code, and the binding rows: **reads** GmailTray `mail.starred` (fields `subject` and `threadId` only, though the view also has `fromAddress`; events come only from GmailTray), **may wake** TaskTray `task.create` (at most 30 per hour, the whole of the entry's limit while no other grantee holds it; launched without being brought forward). The owner approves with Touch ID.
5. **Run.** From then on the bus runs the automation on every starred mail; the agent is no longer involved. If GmailTray moves its topic to a new schema version, or TaskTray its entry to a new `version`, the automation keeps working if the change does not touch what it uses (the fields it reads keep their schema hashes, the entry's payload schema is unchanged; §6.5, §10.1). Otherwise its subscription or request becomes inactive, the Owner UI says so, and the agent can propose a revision, which needs the owner's approval again.

Neither app was changed or told about the other. The owner's approval is the control that matters: the agent that wrote the glue may have been manipulated (§4.3), so it can propose but never approve (§13.2).

## 18. Relation to `@kuindji/reactive`

| reactive | bus |
|---|---|
| `trigger` / `emit` | `publish` (dispatch) |
| `first`, `last`, `all`, `merge`, `concat`, `firstNonEmpty` | collect strategies (§8.3) |
| `pipe` | pipe (§8.4) |
| `alwaysFirst` / `alwaysLast` | bands (§8.1) |
| `limit`, `start`, `tags`, `filter` | not carried over; listeners filter in code |
| `untilTrue` / `untilFalse` | not in v1 (§19) |
| `async` | all bus invocations are asynchronous |
| listener functions | hosted listeners: WebAssembly components in any language, or JavaScript through the built-in runtime (§9.2) |

## 19. Open questions

1. **Name.** `bearingkind-bus` is a placeholder.
2. **Listener runtime.** v1 runs listeners as WebAssembly components on Wasmtime, interpreted by Pulley, with JavaScript through a built-in QuickJS-ng component (§9.2). Open: (a) native compilation, about ten times faster, which on macOS needs the worker to hold `com.apple.security.cs.allow-unsigned-executable-memory` (or `allow-jit`, if Wasmtime publishes code through `MAP_JIT`) and on Linux needs executable mappings in the worker; (b) WASI 0.3 components and asynchronous functions in the listener world, which v1 does not need because host calls return on acceptance; (c) language runtimes that exceed the bundle limits (Python, SpiderMonkey-based JavaScript), for example as shared runtime components the bus distributes, as it does the JavaScript runtime.
3. **Worker isolation on macOS.** Workers share one App Sandbox container (§9.2), and App Sandbox leaves URL opening, the pasteboard and Darwin notifications open to an exploited worker. Distinct signing identities and supported per-process profiles remain candidates for stronger isolation. Any proposal MUST demonstrate which of the shared-container, URL-delivery, pasteboard and Darwin-notification channels it closes. Clearing the bootstrap slot after start-up provides no isolation guarantee (amendment 0003).
4. **Schema language.** JSON Schema (restricted) is proposed for interoperability. TypeScript-first authoring with generated JSON Schema may be friendlier.
5. **Stop-propagation dispatch.** reactive's `untilTrue`/`untilFalse` invoke listeners in order and stop at a result. Across processes this means sequential dispatch with veto power. Whether to add it, and how to present that power on consent screens, is open.
6. **Topic catalogue.** Whether and how to define shared `bus/` topics for cross-app concepts without a central authority.
7. **Windows support**: local transport, identity and launch mechanisms.
8. **Remote collect and pipe**: how a bridge carries invocations and replies, and how nodes advertise what they can answer.
9. **Questions from owner glue.** Hosted code may `publish` but not `collect`, so an automation cannot ask another app anything ("look the sender up in Contacts, then create a task"). After M4, `collect` in the `act` interface for dispatch and action handlers, bounded by `remaining-ms`, could allow it; responders are compute-only, so it could not recurse. Until then, apps should put lookup data their consumers need in their events.
10. **Grant templates.** Whether participants may offer pre-filled grant bundles without weakening default-deny.
11. **Multiple schema versions.** Whether a topic should publish several versions concurrently, and how an envelope would carry them.
12. **Persistent queues.** Whether dispatch queues should survive bus restarts.
13. **App Review and TestFlight.** The Store cases of M1 need a released Mac App Store build, because TestFlight builds pair as unverified (§5.2), and M2 needs a Store app that ships a listener bundle for the bus to run. Whether App Review accepts both is untested. The M1 test app, with a listener bundle inside, is submitted at the start of M1 and the outcome recorded, but M1's engineering acceptance does not wait for App Review: it uses Developer ID builds, and the Store cases are tracked separately. M1 also evaluates whether TestFlight builds can be verified as "TestFlight, team <ID>".
14. **Installation binding in practice.** §5.2 verifies sandboxed macOS apps by delivering a challenge URL to the chosen installation. Whether this works reliably for every app state (not running, running, launching) must be confirmed by the M1 prototype. Components without an application bundle (helpers, CLIs) can be verified only over the Unix socket, through their audit token, which requires them not to be sandboxed; a sandboxed component without a bundle stays unverified and cannot join a verified participant.
15. **Snap support** on Linux: transport into strict confinement, identity, activation.

## 20. v1 scope and milestones

v1 is single-node, on macOS and Linux. It contains everything in this document except what is listed as not in v1.

Not in v1: listeners inside participants' apps (connected listeners; apps react through wakes and notification actions, §9.1), bridges and remote transport (§14 fixes the model only; the bus rejects `export` and `import` requests, §11.1), Windows, Snap, native compilation of listener code (§19), language runtimes larger than the bundle limits, the shared topic catalogue, the Python SDK.

Client SDKs: the §17 participants GmailTray and TaskTray are native Swift applications and Taskflow is a TypeScript application, so v1 ships a **Swift** and a **TypeScript** client SDK from M1 on.

Milestones. Every v1 feature belongs to exactly one:

1. **M1, the §17.1 path on macOS.** Pairing (key-bound enrollment, commit-reveal, installation binding, verified joins) and the TLS handshake; `register`, manifests and views; schema validation and versioning, where in M1 any schema change suspends every grant on the topic (per-field carry-over comes in M2); dispatch with queues (no retries); the listener runtime (Wasmtime with Pulley, the listener interface of Appendix D, the built-in JavaScript runtime, the compile limits); automations as JavaScript modules and as components (Owner UI editor, automation manifests, approval with diffs); wake entries, launch targets and held wakes; the Notifier with action records; the KV store (§9.4); the circuit breaker; unavailable participants (§5.4); consent, grants, the authorization procedure and revocation; trace context, trace tokens (no key rotation), loop protection; the trace log and audit log; limits and node budgets; the Owner UI with OS authentication; macOS storage encryption and the login item (§13.5); the owner CLI's automation commands (§13.6: catalogue, guide, check, dry run, status, export, proposals), with the §17.4 path as a fixture run with only these commands; the macOS worker sandbox and its acceptance test; Swift and TypeScript SDKs.
2. **M2, participant-shipped code and state.** Hosted participant listeners from bundles (§9.5), code updates and rollback (§5.4), key replacement and restored storage (§5.3), dispatch retries, per-field grant carry-over and grant revisions (§6.5), trace-token key rotation, `bus/` topics, `bkbus-client`, the owner CLI's participant and grant commands in proposal mode (listing and proposing pairing and grant decisions, pausing, reading traces), token-based joins for unverified participants.
3. **M3, Linux.** Transport, Flatpak identity, launch targets, the Linux worker sandbox with cgroup limits, the Linux Owner UI with polkit, the desktop notification service, storage encryption with the Secret Service, the owner CLI with passphrase on headless nodes and the agent socket, the Flatpak socket and storage tests.
4. **M4, collect** (§8.3), with the §17.2 example.
5. **M5, pipe** (§8.4), with the §17.3 example.
6. **Later, bridges** (after a revision of §14).

M1 accepts participant bundles for schemas only (so that manifests may `$ref` bundled schemas, as Appendix C.1 does, and the bundled-`$ref` view-hash conformance case of §6.4 can run); hosted participant listeners arrive in M2. The §17.1 path runs entirely on automations, wake entries and published events. The §17.1 manifests, automations and Appendix C.1 are M1 conformance fixtures: they must register, obtain the stated grants, and complete the mail-to-review path end to end, once with `lupe-mail` in JavaScript and once as the Rust component.

---

## Appendix A. Types

The listener interface itself is defined in WIT (Appendix D). The TypeScript types below describe the wire protocol (Appendix B) and the JavaScript binding (§9.3).

Terms used across the spec:

- **Conformance suite**: the set of test cases that ships with the reference implementation; a bus implementation conforms when it passes all of them. Cases named in this document are part of it.
- **Evaluation step** (§6.4): one application of one keyword to one instance location by the validator, weighted as §6.4 describes.
- **Destination** (§11.5 step 6): the bridge an `export` would send to; in v1 there are none.

A hosted module must provide a handler for the mode of every topic its listener subscribes to: a component exports the matching handler interface (Appendix D.1), a JavaScript module's default export has the matching property (§9.3). The worker reports a module's handlers when it loads the module (§9.2). At `register`, the bus checks this only for subscriptions to the participant's own topics, and otherwise only that the module provides at least one handler, because checking another publisher's topic would reveal whether it exists and what its mode is. For other publishers' topics the check runs when the grant is approved or activated; a subscription whose module lacks the needed handler is inactive and shown as such in the Owner UI. Automations are checked at approval, where the owner sees the topics anyway. The same applies to the mode-specific fields `band` (per subscription; collect and pipe only) and `retry` (per listener; it applies to the listener's dispatch subscriptions and is ignored for others): for another publisher's topic they are checked at approval or activation, never at `register`.

```ts
type JsonSchema = boolean | { [keyword: string]: unknown };   // the JSON Schema 2020-12 subset of §6.4

type Strategy = "all" | "first" | "last" | "firstNonEmpty" | "merge" | "concat";

type StrategyValue<R> = R | R[];   // R for first, last, firstNonEmpty and merge; R[] for all; for concat, R is an array and so is the value

type TopicPolicy = {
    triggerableBy: "publisher-only" | "granted";
    grantableViews: Partial<Record<"observe" | "respond" | "transform" | "export", string[]>>;
    bands: ("first" | "normal" | "last")[];
    strategies: Strategy[];
    maxListenerTimeoutMs: number;
    maxTotalTimeoutMs: number;
    exportable: boolean;
    "pipe.onStepFailure": "skip" | "abort";
    "pipe.allowAbort": boolean;
    "pipe.returnView": string;
    "collect.maxAnswerBytes": number;
};   // keys with a dot are literal keys, as written in manifests
```

```ts
type Envelope = {
    id: string;
    topic: string;
    schemaVersion: number;
    mode: "dispatch" | "collect" | "pipe";
    source: { node: string; participant: string; verified: boolean };
    time: string;          // RFC 3339
    expiresAt: string;     // RFC 3339
    trace: { traceId: string; hops: number };   // as delivered to listeners (§7.2)
    payload: unknown;      // projected to the grantee's view
};

class BusError extends Error {
    readonly code: string;  // an error code from Appendix B.4
}

type Notification = {
    title: string;
    body?: string;
    actions?: { id: string; label: string }[];
    data?: unknown;
};

type NotificationAction = {
    notificationId: string;
    actionId: string;
    data?: unknown;
    trace: { traceId: string; hops: number };
};

declare const unchanged: unique symbol;
type Unchanged = typeof unchanged;

declare const remove: unique symbol;
type Remove = typeof remove;

// Opaque values created by the runtime (ctx.abort(), ctx.UNCHANGED), never plain objects,
// so they cannot be confused with a patch whose fields happen to be named `abort` or `reason`.
declare const pipeAbort: unique symbol;
type PipeAbort = { readonly [pipeAbort]: true; readonly reason?: string };
```

## Appendix B. Wire protocol

All messages are JSON-RPC 2.0 over WebSocket over mutually authenticated TLS 1.3 (§13.3).

**JSON profile.** Every JSON text the bus accepts (protocol messages, manifests, payloads, answers, patches, KV values, values crossing the listener interface) MUST be I-JSON (RFC 7493), which RFC 8785 canonicalization requires: no duplicate member names, no lone surrogates or other invalid Unicode, and numbers within the IEEE 754 double range. Each number token is converted to the nearest binary64 value (round to nearest, ties to even), and the number rules apply to that value: it must be finite, and if it is an integer it must lie in [−(2^53 − 1), 2^53 − 1], however it is written. So `1e20` is rejected like `100000000000000000000`, `9007199254740991.5` is rejected because it rounds to 2^53, and `1e-400` is accepted as 0. The number rules depend only on the value, so they hold unchanged after RFC 8785 serialization; the shared vectors include that round trip. Every such JSON text is nested at most 128 levels: the outermost array or object is level 1, each array or object inside another adds one, and scalars add none. A KV value (§9.4) is nested at most 64 levels on its own, so every message that carries one stays within 128: a hosted listener writes a value as a standalone JSON text, and the bus hands it back to components inside `kv.get` results. The cap applies to the value being stored, over the local API and the listener interface alike; a deeper one is rejected with `invalid-payload`. In a `compareAndSet` that passes every other check of the request (the profile, the key rules and quota of §9.4, `value` within 64 levels), an `expected.value` deeper than 64 levels is not an error: no stored value can equal it, so the call returns `{ ok: false }` (`false` through the listener interface). SDKs need their own strict JSON scanner, which sees each member name before the object is built and each number token before it is converted (the standard parsers of Swift and JavaScript drop duplicate names and round large integers silently). A value that breaks the profile is rejected before schema validation or storage (`invalid-payload`, or the JSON-RPC invalid-params error for protocol fields). The conformance suite has shared vectors that the bus and the Swift and TypeScript SDKs must all pass.

**Encodings.** Public keys are always in SubjectPublicKeyInfo DER form, and every hash or HMAC is computed over raw bytes. Binary values travel as unpadded base64url in URLs (for example the key hash in `bearingkind-bus://enroll?key=`, which is SHA-256 of the SPKI DER key) and as standard padded base64 in JSON (nonces, commitments, `joinProof`, challenge proofs). Content hashes are the exception: the SHA-256 digests that identify content (manifest content hashes, bundle hashes and the per-file hashes inside them, automation content hashes, schema hashes of every kind, and the `doc` hash of an entry contract) are written in JSON, and wherever they are shown as text, as exactly 64 lowercase hexadecimal characters, and decoders accept only that form. Base64 and base64url decoders accept only the canonical form: the alphabet of RFC 4648 §4 for base64 and §5 for base64url; for base64, the `=` padding RFC 4648 §4 requires (two after a final group of one byte, one after two bytes, none after a complete group of three), and for base64url no padding at all; and zero unused bits in the last alphabet character. The HMAC key of a challenge proof is the challenge's decoded 32 bytes. A join token is shown to people as unpadded base64url text; its HMAC key is the decoded bytes (at least 16), and `busPublicKey` in the join proof is the bus key's SPKI DER.

### B.1 Version negotiation

```ts
// component → bus
hello({ versions: number[] }) → { version: number; paired: boolean }   // paired: whether this component's key is paired with this bus
```

The current protocol version is 1. The bus picks the highest version both support, or fails with `unsupported-version`.

### B.2 Component → bus

```ts
pair({ participantId: string; name: string; component: string /* "primary" or a components key */; componentName: string; launch?: Launch }) → { pairingId: string; busProofs?: string[] /* HMAC, base64; one per nonce the window holds (§5.1, §13.7) */ }
pairCommit({ pairingId: string; commitment: string /* SHA-256(nonceC), base64 */ }) → { nonceB: string }
pairReveal({ pairingId: string; nonceC: string; joinProof?: string }) → { challengeRequired: boolean }   // both sides now compute the code (§13.3); joinProof for joins (§5.1 step 4)
pairConfirm({ pairingId: string }) → {}   // the owner confirmed on the component side (§5.1 step 7)
launchChallenge({ verificationId: string; proof: string /* HMAC, base64 */ }) → {}   // primary only (§10.1)
issueJoinToken({}) → { token: string; expiresAt: string }   // primary component only (§5.3); at least 128 random bits
pairChallenge({ pairingId: string; proof: string /* HMAC, base64 */ }) → {}   // installation binding (§5.2)
// the key comes from the TLS session; each side derives the code itself (§5.1); the manifest and bundle follow with register (primary only)
// pairing outcome arrives as the notification paired({ pairingId, approved: boolean })
register({ manifest: Manifest; bundle?: string /* base64 zip */ }) → { grants: Grant[]; pending: Pending[] }
unregister({}) → {}
setEnabled({ enabled: boolean }) → {}
serve({ wakeEntries?: { name: string; versions: number[] }[]; notificationActions?: boolean }) → {}   // versions: entry contract versions this component handles (§10.1)
publish({ topic: string; schemaVersion: number; payload: unknown; expiresInMs?: number; traceToken?: string }) → { eventId: string; traceWarning?: "invalid-trace-token" }
// collect, pipe, wake and notify results also carry traceWarning when it applies (§12.2)
collect({ topic: string; schemaVersion: number; payload: unknown; strategy: Strategy; timeoutMs?: number; traceToken?: string }) → CollectResult
pipe({ topic: string; schemaVersion: number; payload: unknown; timeoutMs?: number; traceToken?: string }) → PipeResult
wake({ participant: string; entry: string; entryVersion: number; payload: unknown; traceToken?: string; idempotencyKey?: string }) → { wakeId: string }
notify({ notification: Notification; traceToken?: string }) → { notificationId: string }
ack({ id: string /* wakeDeliveryId or actionDeliveryId */; outcome: "ok" | "error"; error?: string /* ≤ 1 KiB */ }) → {}
// ack is accepted only from the connection the wake or action was sent to, for that exact pending attempt;
// a late ack for a cancelled, expired or already acknowledged ID returns {} and does nothing, so a race with cancel is never a protocol error
kv.get({ key: string }) → { found: false } | { found: true; value: unknown }
kv.set({ key: string; value: unknown }) → {}
kv.delete({ key: string }) → {}
kv.list({ prefix?: string; cursor?: string /* opaque; an unknown cursor is invalid params */; limit?: number /* default 100, ≤ 1000 */ }) → { keys: string[]; cursor?: string }
kv.compareAndSet({ key: string; expected: { found: false } | { found: true; value: unknown }; value: unknown }) → { ok: boolean }
grants({}) → { grants: Grant[]; pending: Pending[]; listeners: ListenerStatus[] }
```

### B.3 Bus → component (notifications)

```ts
action({ actionDeliveryId: string; action: NotificationAction; timeoutMs: number; traceToken: string })  // answer with ack(actionDeliveryId)
cancel({ id: string /* wakeDeliveryId or actionDeliveryId */ })
wake({ wakeDeliveryId: string; wakeId: string; entry: string; entryVersion: number; payload: unknown; source: { participant: string; verified: boolean }; timeoutMs: number; traceToken: string; idempotencyKey?: string })  // answer with ack(wakeDeliveryId)
paired({ pairingId: string; approved: boolean })   // approved: the connection becomes a paired session in place; not approved: the bus closes it
launchChallengePending({ verificationId: string })   // a launch challenge URL follows (§10.1)
grantsChanged({ grants: Grant[]; pending: Pending[]; listeners: ListenerStatus[] })
```

### B.4 Error codes

Errors are JSON-RPC 2.0 error objects. `error.code` is the integer below; `error.data.code` is the string code, which client SDKs expose as `BusError.code`. Standard JSON-RPC errors (parse error, invalid request, method not found, invalid params) keep their standard integers.

| Integer | Code | Meaning |
|---|---|---|
| -32001 | `unsupported-version` | no common protocol version |
| -32002 | `not-paired` | the component key is not paired with this bus |
| -32003 | `identity-mismatch` | verified attributes do not match the binding (§5.3) |
| -32004 | `not-permitted` | a non-primary component called a management method (§5.4), or a compute-only handler called an `act` function (§9.2) |
| -32010 | `not-granted` | the operation needs a grant the caller does not hold |
| -32011 | `policy-forbids` | the topic's policy does not allow the operation |
| -32020 | `invalid-payload` | schema validation failed, or participant data breaks the JSON profile or a nesting limit (Appendix B) |
| -32021 | `invalid-manifest` | the manifest is malformed or breaks a rule in §5 to §10 or Appendix C |
| -32022 | `invalid-bundle` | the bundle is malformed, too large, or escapes its root (§9.5) |
| -32023 | `immutable-version` | a manifest label was registered before with a different content hash (§5.4) |
| -32025 | `schema-version-conflict` | at `register`: a topic or wake entry changes without raising its version, reuses a version with a different contract, or a topic changes mode (§6.5, §10.1); on a wake: the named `entryVersion` is not accepted (§10.1); on a trigger: the named version is not the active one (§8.2) |
| -32024 | `too-large` | a size limit was exceeded |
| -32030 | `rate-limited` | a rate limit was exceeded |
| -32031 | `overloaded` | a node-wide budget is exhausted (§13.7) |
| -32032 | `hop-limit` | the trace's hop or repetition limit was hit |
| -32033 | `kv-quota-exceeded` | the KV namespace is full |
| -32040 | `unknown-topic` | no such topic |
| -32041 | `unknown-entry` | no such wake entry |
| -32044 | `not-running` | the participant has no launch target and no serving connection (§10.2) |
| -32050 | `participant-disabled` | the participant or automation is disabled or suspended |
| -32051 | `bus-paused` | the bus is globally paused |
| n/a | `bus-unavailable` | client-side only: the bus cannot be reached |

## Appendix C. Manifest

The manifest is normative in this form. Unknown fields are rejected, so that a manifest means the same thing to every bus version that accepts it.

```ts
type Manifest = {
    manifestVersion: 1;                    // format version of this document
    id: string;                            // participant ID (§5.3)
    name: string;                          // ≤ 64 characters, shown to the owner
    version: string;                       // the participant's own version, ≤ 64 characters; a new value = a new manifest version
    description: string;                   // ≤ 500 characters
    docsUrl?: string;                      // https:// only, ≤ 2 048 characters; anything else is invalid-manifest
    components?: Record<string, {          // additional components (§5.3)
        name: string;                      // e.g. "TaskTray CLI"
        macosSigningIdentifier?: string;   // required for verified macOS participants
    }>;
    launch?: Launch;                       // a target other than the approved one is installed, but wakes are refused with not-running until the owner approves it (§10.1)
    topics?: TopicDeclaration[];
    listeners?: ListenerDeclaration[];
    wakeEntries?: WakeEntry[];
    requests?: Request[];                  // trigger, wake and notify (export and import only for bridges, §14); subscriptions imply the rest
};

type Launch = {                            // launch target (§10.2); without it, the participant cannot be woken while not running
    macos?: { bundleId: string } | { launchdLabel: string } | { command: string[] };   // bundleId: the installation is chosen by the owner at pairing; the others run on the host (§10.2)
    linux?: { flatpak: string /* the Flatpak app ID; installation and full ref are fixed at pairing (§10.2) */ } | { dbusName: string } | { systemdUnit: string } | { command: string[] };
};

type TopicDeclaration = {
    name: string;                          // local name; the full name is `${id}/${name}`
    mode: "dispatch" | "collect" | "pipe";
    schemaVersion: number;
    schema: JsonSchema;                    // §6.4; `$ref` into the bundle allowed
    resultSchema?: JsonSchema;             // collect only
    views?: Record<string, string[]>;      // view name → top-level fields
    policy?: Partial<TopicPolicy>;         // §6.3
    doc: string;
    examples?: unknown[];                  // ≤ 3, each ≤ 4 KiB and valid against schema (§6.2)
};

type ListenerDeclaration = {
    id: string;
    module: string;                        // path inside the bundle of a `.wasm` component or a `.js` module (§9.2)
    subscribe: Subscription[];             // each topic at most once per listener
    timeoutMs?: number;
    retry?: { max: 1 | 2 | 3 };            // dispatch only
};

type Subscription = {
    topic: string;
    view: string;
    schemaVersions: number[];              // versions the listener code handles (§6.5)
    reason?: string;                       // required when the topic belongs to another publisher (§11.3)
    band?: "first" | "normal" | "last";    // a request (§8.1), per subscription; collect and pipe only
    fields?: string[];                     // a subset of the view's fields to receive (§7.2); the grant records it
};

type AutomationManifest = {               // automation.json at the root of the automation's bundle (§9.6); unknown fields are rejected
    manifestVersion: 1;                    // format version of this document
    id: string;
    name: string;                          // ≤ 64 characters
    description?: string;                  // ≤ 500 characters; shown as the proposer's description (§9.6)
    module: string;                        // path inside the bundle of a `.wasm` component or a `.js` module (§9.2)
    subscribe: Subscription[];             // implies observe / respond / transform requests (§9.6)
    requests?: Request[];                  // only trigger, wake and notify; subscriptions imply the rest
    topics?: TopicDeclaration[];           // dispatch only (hosted code can trigger only dispatch, §9.6); full names are `owner/${id}/${name}`
    timeoutMs?: number;
    retry?: { max: 1 | 2 | 3 };
};

type WakeEntry = {
    name: string;
    version: number;                       // contract version; raised on every contract change (§10.1)
    wakeableBy?: "self" | "automations" | "granted";   // who may be granted wake (§10.1); default "granted"
    schema: JsonSchema;
    doc: string;
    examples?: unknown[];                  // ≤ 3 example payloads, each valid against schema
    maxPerHour: number;
    activates?: boolean;                   // default false
};

type Request =
    | { capability: "observe" | "respond" | "transform"; topic: string; view: string; reason: string }   // derived from subscriptions, never written in a manifest
    | { capability: "trigger"; topic: string; reason: string }
    | { capability: "wake"; target: string /* "<participant>/<entry>" */; entryVersions?: number[]; reason: string }
    | { capability: "notify"; reason: string }
    | { capability: "export"; topic: string; view: string; reason: string }       // requested by the bridge itself
    | { capability: "import"; remoteTopic: string; view: string; reason: string };              // requested by the bridge itself

// What a participant sees while a request is pending. A subscription is reported in the shape the participant wrote,
// without the resolved capability, so the participant cannot learn whether the topic exists or what its mode is (§11.5).
type Pending =
    | { kind: "subscription"; listenerId: string; topic: string; view: string; fields?: string[]; band?: "first" | "normal" | "last" }
    | { kind: "request"; request: Request };

// The participant's own listeners only. `reason` (≤ 200 characters) explains suspended and load-failed states;
// an inactive listener's reason never names a topic of another publisher (§11.5).
type ListenerStatus = {
    listenerId: string;
    state: "active" | "inactive" | "suspended" | "load-failed";   // suspended and load-failed win; otherwise active if any subscription is active
    reason?: string;
    subscriptions: { topic: string; active: boolean }[];   // a subscription to another publisher's topic is active only with a grant, so this reveals nothing grants() does not
};

type Grant = Request & {
    grantee: string;
    schemaVersion?: number;
    viewFields?: string[];                        // the approved field set: a subscription's fields, or the view's (§7.2); placements (band, position) are stored apart from grants (§8.1)
    fieldSchemaHashes?: Record<string, string>;   // per field of the view
    payloadSchemaHash?: string;                   // trigger grants
    resultSchemaHash?: string;
    entryContract?: { version: number; schemaHash: string; docHash: string; maxPerHour: number; activates: boolean; wakeableBy: "self" | "automations" | "granted" };   // wake grants (§10.1)
    returnViewFields?: string[];                       // pipe transform and trigger grants (§6.5)
    wakeLimitPerHour?: number;                         // wake grants: this grantee's share (§13.7)
    targetStatus?: { verified: boolean; provenance: string };   // the publisher's or entry owner's status at approval (§5.3)
    returnViewFieldSchemaHashes?: Record<string, string>;
    policySnapshot?: Partial<TopicPolicy>;   // relevant fields only, defaults recorded symbolically (§6.5)
    revision: number;                         // increases on each carry-over (§6.5)
    originalApprovalId: string;
    approvedForVersion: string;
    approvedAt: string;
    expiresAt?: string;
    suspended: boolean;
};
```

### C.1 Example: TaskTray app and CLI (§17)

The app submits:

```json
{
  "manifestVersion": 1,
  "id": "com.bearingkind.tasktray",
  "name": "TaskTray",
  "version": "2.3.0",
  "description": "Tasks in the menu bar. Publishes task events when 'BearingKind Bus' is enabled in Settings.",
  "docsUrl": "https://bearingkind.com/tasktray/bus",
  "components": { "cli": { "name": "TaskTray CLI", "macosSigningIdentifier": "com.bearingkind.tasktray.cli" } },
  "launch": { "macos": { "bundleId": "com.bearingkind.tasktray" } },
  "topics": [
    {
      "name": "task.created", "mode": "dispatch", "schemaVersion": 1,
      "schema": { "$ref": "/schemas/task.json" },
      "views": { "summary": ["taskId", "title", "attributes", "revision"] },
      "policy": { "grantableViews": { "observe": ["summary", "full"] } },
      "doc": "Emitted once when a task is created, from the app or the CLI."
    },
    {
      "name": "task.status-changed", "mode": "dispatch", "schemaVersion": 1,
      "schema": { "$ref": "/schemas/task-status.json" },
      "policy": { "grantableViews": { "observe": ["full"] } },
      "doc": "Emitted when a task's status changes."
    }
  ],
  "wakeEntries": [
    {
      "name": "task.update", "version": 1, "maxPerHour": 60,
      "schema": { "type": "object", "required": ["taskId", "status", "expectedRevision"], "additionalProperties": false,
                  "properties": { "taskId": { "type": "string" }, "status": { "enum": ["todo", "review", "done"] },
                                  "expectedRevision": { "type": "integer", "minimum": 0 } } },
      "doc": "Sets a task's status if the task is still at expectedRevision; otherwise does nothing and reports a conflict. Does not open a window."
    }
  ]
}
```

The bundle contains the two schema files:

```json
// schemas/task.json
{
  "type": "object", "additionalProperties": false,
  "required": ["taskId", "title", "attributes", "revision", "createdAt"],
  "properties": {
    "taskId": { "type": "string", "maxLength": 64, "description": "Stable ID of the task." },
    "title": { "type": "string", "maxLength": 500, "description": "The task's title as the user wrote it." },
    "attributes": { "type": "array", "items": { "type": "string", "maxLength": 64 }, "maxItems": 32,
                    "description": "The task's tags, for example \"agent\"." },
    "revision": { "type": "integer", "minimum": 0, "description": "Increases on every change to the task." },
    "createdAt": { "type": "string", "description": "Creation time, RFC 3339." },
    "notes": { "type": "string", "maxLength": 20000, "description": "Free-text notes attached to the task." }
  }
}
```

```json
// schemas/task-status.json
{
  "type": "object", "additionalProperties": false,
  "required": ["taskId", "title", "status", "previousStatus", "revision"],
  "properties": {
    "taskId": { "type": "string", "maxLength": 64, "description": "Stable ID of the task." },
    "title": { "type": "string", "maxLength": 500, "description": "The task's title as the user wrote it." },
    "status": { "enum": ["todo", "review", "done"], "description": "The status after the change." },
    "previousStatus": { "enum": ["todo", "review", "done"], "description": "The status before the change." },
    "revision": { "type": "integer", "minimum": 0, "description": "The task's revision after the change." }
  }
}
```

The CLI never submits a manifest (§5.4). It pairs with `pair({ participantId: "com.bearingkind.tasktray", component: "cli", componentName: "TaskTray CLI", … })`, which the owner sees as a join (§5.3). When the CLI publishes `task.created`, it passes the `BUS_TRACE_TOKEN` it inherited, if any (§12.2).

## Appendix D. Listener interface (WIT)

### D.1 Package `bearingkind:bus@1.0.0`

This package is normative (§9.2, §9.3). The bus distribution publishes it as `.wit` files, so that authors can generate bindings in any language with a component toolchain.

```wit
package bearingkind:bus@1.0.0;

/// Types shared by the host and handler interfaces.
interface types {
    /// UTF-8 JSON text (RFC 8259).
    type json = string;

    enum mode { dispatch, collect, pipe }

    record event-source { node: string, participant: string, verified: bool }

    /// The trace as delivered to listeners (§7.2).
    record trace-info { trace-id: string, hops: u32 }

    record envelope {
        id: string,
        topic: string,
        schema-version: u32,
        mode: mode,
        source: event-source,
        time: string,                // RFC 3339
        expires-at: string,          // RFC 3339
        trace: trace-info,
        payload: json,               // projected to the grantee's view
    }

    record action-button { id: string, label: string }

    /// Limits and sanitizing as in §10.4.
    record notification {
        title: string,
        body: option<string>,
        actions: list<action-button>,
        data: option<json>,
    }

    record notification-action {
        notification-id: string,
        action-id: string,
        data: option<json>,
        trace: trace-info,
    }

    /// A refused host call. `code` is a string code from Appendix B.4.
    record bus-error { code: string, message: option<string> }

    /// A KV lookup result, also the `expected` value of compare-and-set.
    variant lookup { absent, present(json) }

    record kv-page { keys: list<string>, cursor: option<string> }

    enum log-level { debug, info, warn, error }
}

/// Available to every handler.
interface compute {
    use types.{json, lookup, kv-page, bus-error, log-level};

    /// Milliseconds left before the invocation's deadline (§8.5).
    remaining-ms: func() -> u32;
    /// The owner's IANA time zone (for example "Europe/Berlin") and current UTC offset in minutes.
    /// Listener clocks are UTC; these let a listener evaluate local times such as "until 18:00".
    time-zone: func() -> string;
    utc-offset-minutes: func() -> s32;
    kv-get: func(key: string) -> result<lookup, bus-error>;
    /// Keys in UTF-8 byte order; `limit` at most 1 000.
    kv-list: func(prefix: option<string>, cursor: option<string>, limit: option<u32>) -> result<kv-page, bus-error>;
    log: func(level: log-level, message: string);
}

/// Side effects. In collect and pipe invocations every call fails with `not-permitted` (§9.2).
interface act {
    use types.{json, lookup, notification, bus-error};

    kv-set: func(key: string, value: json) -> result<_, bus-error>;
    kv-delete: func(key: string) -> result<_, bus-error>;
    /// `expected = absent` creates the key only if it does not exist. Values are compared by RFC 8785 serialization.
    kv-compare-and-set: func(key: string, expected: lookup, next: json) -> result<bool, bus-error>;
    /// Returns the wake ID once the bus has accepted the wake.
    /// `idempotency-key`: see §10.2; it defaults to the causing event, listener and call ordinal.
    wake: func(participant: string, entry: string, payload: json, idempotency-key: option<string>) -> result<string, bus-error>;
    /// Returns the event ID once the bus has accepted the event. Dispatch topics only (§9.6).
    publish: func(topic: string, schema-version: u32, payload: json, expires-in-ms: option<u32>) -> result<string, bus-error>;
    /// Returns the notification ID once the bus has accepted the notification.
    notify: func(n: notification) -> result<string, bus-error>;
}

/// An error result or a trap is a failure; the string is an error message (§12.4).
interface dispatch-handler {
    use types.{envelope};
    dispatch: func(event: envelope) -> result<_, string>;
}

interface collect-handler {
    use types.{envelope, json};
    variant answer {
        value(json),
        abstain,
    }
    collect: func(event: envelope) -> result<answer, string>;
}

interface pipe-handler {
    use types.{envelope, json};
    /// Fields to set (a JSON object with some or all of the view's fields) and optional fields to remove (§8.4).
    record patch { set: json, remove: list<string> }
    variant step-output {
        patch(patch),
        unchanged,
        /// Only on topics with pipe.allowAbort; elsewhere the step is skipped-invalid.
        abort(option<string>),
    }
    pipe: func(event: envelope) -> result<step-output, string>;
}

/// Actions on notifications this listener posted (§10.4).
interface action-handler {
    use types.{notification-action};
    handle-action: func(action: notification-action) -> result<_, string>;
}

/// What every listener may import from the bus.
world listener-base {
    import compute;
    import act;
}

/// All handlers. A component may instead implement its own world that includes
/// `listener-base` and exports any non-empty subset of the four handler interfaces.
world listener {
    include listener-base;
    export dispatch-handler;
    export collect-handler;
    export pipe-handler;
    export action-handler;
}

/// Dispatch only, the common case.
world dispatch-listener {
    include listener-base;
    export dispatch-handler;
}
```

**Versions.** The package follows semantic versioning as the component model applies it to imports and exports. A 1.x bus links every 1.y package version up to its own, so a component built against 1.0.0 keeps loading; new functions arrive only in new minor versions, and a breaking change needs `bearingkind:bus@2.0.0`. The bus checks which handler interfaces a component exports when it loads it (§9.2) and which modes those serve (Appendix A).

### D.2 Permitted imports

A component may import the interfaces of `bearingkind:bus` and, so that components built by standard toolchains load, the WASI 0.2 interfaces below (0.2.0 or any later 0.2.x). The worker implements each with nothing behind it:

| Interfaces | What the worker provides |
|---|---|
| `wasi:random/random`, `wasi:random/insecure`, `wasi:random/insecure-seed` | random bytes from the OS |
| `wasi:clocks/wall-clock`, `wasi:clocks/monotonic-clock` | the clocks; waiting on a clock traps at once |
| `wasi:io/error`, `wasi:io/poll`, `wasi:io/streams` | streams for the standard streams below; a wait that would block traps at once |
| `wasi:cli/environment`, `wasi:cli/exit`, `wasi:cli/stdin`, `wasi:cli/stdout`, `wasi:cli/stderr`, `wasi:cli/terminal-*` | no arguments, no environment variables, no initial working directory; empty stdin; stdout and stderr go to `log` at levels `info` and `error`, one message per line, within the `log` limits (§9.3); no terminal; `exit` traps (an `exit` with success still ends the invocation as a trap, so a handler must return normally) |
| `wasi:filesystem/types`, `wasi:filesystem/preopens` | no preopened directories, so no file can be opened |

Any other import (`wasi:sockets`, `wasi:http` and everything else) makes the component fail to load, with the import named in the error. Tools that remove or virtualize unused imports (for example `wasi-virt`) can make a component fit this set.

### D.3 The JavaScript runtime

The built-in JavaScript runtime (§9.2) is a component that imports exactly the set above and exports all four handler interfaces; that is its surface towards listener code. Besides, it has a bus-internal load interface, never offered to third-party components, through which the worker hands it the module's bytecode map and through which the compile worker obtains the bytecode and the list of handlers the module's default export provides. Both paths complete the per-instance initialization of §9.2 (fresh random state and hash keys, amendment 0001) before the engine compiles, decodes or evaluates anything. For each handler it calls the matching property of the module's default export, if present (§9.3), and fails the invocation with an error otherwise. It maps the binding as follows:

| WIT | JavaScript binding |
|---|---|
| `compute.remaining-ms`, `time-zone`, `utc-offset-minutes`, `kv-get`, `kv-list`, `log` | `ctx.remainingMs()`, `ctx.timeZone`, `ctx.utcOffsetMinutes`, `ctx.kv.get`, `ctx.kv.list`, `ctx.log` |
| `act.kv-set`, `kv-delete`, `kv-compare-and-set`, `wake`, `publish`, `notify` | `ctx.kv.set`, `ctx.kv.delete`, `ctx.kv.compareAndSet`, `ctx.wake`, `ctx.publish`, `ctx.notify`; absent from the `ctx` of collect and pipe handlers |
| `lookup` `absent` / `present(v)` | `{ found: false }` / `{ found: true, value }` |
| `answer` `abstain` / `value(v)` | `undefined` / any other return value |
| `step-output` `unchanged` / `abort(r)` / `patch(p)` | `ctx.UNCHANGED` / `ctx.abort(r)` / an object, whose properties set to `ctx.REMOVE` form `remove` |
| `bus-error` | a thrown `BusError` |
| `result::err(message)` or a trap | an exception escaping the handler, or a promise that can no longer settle (§9.3) |

## Appendix E. Owner CLI formats

These are the JSON formats of the owner CLI's catalogue and dry run (§13.6). `catalogueVersion` and `dryRunVersion` change only on incompatible changes; new optional fields may appear without one.

```ts
type Catalogue = {
    catalogueVersion: 1;
    node: string;                                   // node ID (§14.2)
    participants: {
        id: string;
        name: string;                               // participant-written; untrusted text
        verified: boolean;
        provenance?: string;                        // as the Owner UI shows it (§5.2)
        active: boolean;                            // false: disabled, suspended or unavailable (§5.4)
        description: string;
        docsUrl?: string;
        topics: {
            name: string;                           // full topic name
            mode: "dispatch" | "collect" | "pipe";
            schemaVersion: number;                  // the active version
            schema: { root: string; resources: Record<string, JsonSchema> };   // root bundle: URI and the transitive closure of whole resources (§6.4): the root's resource, every resource a reference in an exported resource lands in, each whole and unexpanded, so recursive schemas stay finite
            resultSchema?: { root: string; resources: Record<string, JsonSchema> };
            views: Record<string, string[]>;        // includes "full"
            policy: TopicPolicy;                    // with defaults filled in
            doc: string;
            examples?: unknown[];
        }[];
        wakeEntries: {
            target: string;                         // "<participant>/<entry>"
            version: number;                        // contract version (§10.1)
            wakeableBy: "self" | "automations" | "granted";
            schema: { root: string; resources: Record<string, JsonSchema> };
            doc: string;
            maxPerHour: number;
            activates: boolean;
            examples?: unknown[];
        }[];
    }[];
    automations: { id: string; name: string; enabled: boolean; contentHash: string; manifest: AutomationManifest;
                   topics: Catalogue["participants"][number]["topics"] }[];   // its own topics, normalized like participants' topics
    grants: Grant[];                                // every grantee's grants
    pending: { grantee: string; pending: Pending }[];
};

type DryRunInput =
    | { kind: "event"; topic: string; payload: unknown;              // the full payload, valid against the active schema
        source?: { participant: string; verified: boolean } }        // default: the topic's publisher
    | { kind: "action"; actionId: string; data?: unknown };

type DryRunResult = {
    dryRunVersion: 1;
    outcome: "ok" | "error" | "trap" | "timeout" | "refused-downstream";
    error?: string;
    result?:                                        // the handler's own result, by mode
        | { mode: "collect"; answer: unknown } | { mode: "collect"; abstain: true; answer?: never }
        | { mode: "pipe"; step: "modified" | "unchanged" | "skipped-invalid" | "aborted"; patch?: object; remove?: string[]; abortReason?: string;
            payload: unknown }                      // the merged payload, validated against the topic schema
    calls: (
        | { call: "wake"; target: string; payload: unknown; result: "would-accept" | { refused: string /* error code */ } }
        | { call: "publish"; topic: string; schemaVersion: number; payload: unknown; result: "would-accept" | { refused: string } }
        | { call: "notify"; notification: Notification; result: "would-accept" | { refused: string } }
        | { call: "kv"; op: "get" | "list" | "set" | "delete" | "compareAndSet"; key?: string }
    )[];
    log: { level: "debug" | "info" | "warn" | "error"; message: string }[];
    kvAfter: Record<string, unknown>;               // the dry run's KV namespace when it ended
    durationMs: number;
};
```

A dry run judges each call as the real run would, except for grants: `would-accept` means the call is valid (target exists, payload validates, within limits) and would be accepted once the automation holds the grant it requests. The draft is judged under its own identity, `owner/<id>`, and its own declared topics exist for the dry run, so implicit rights (§11.1) apply first: publishing to its own topics needs no request. Otherwise a call the automation's manifest does not request is reported as `{ refused: "not-granted" }`, and one the target's policy forbids (for example `wakeableBy: "self"` on another participant's entry, or `triggerableBy: "publisher-only"` on another participant's topic) as `{ refused: "policy-forbids" }`.

```ts
type AutomationStatus = {
    id: string;
    state: "proposed" | "approved" | "declined" | "disabled";
    contentHash: string;
    rows?: { request: Request; state: "approved" | "declined" | "pending" }[];   // for a proposal
    subscriptions: { topic: string; active: boolean; reason?: "version" | "grant-suspended" | "not-granted" | "publisher-inactive" }[];
    requests: { request: Request; active: boolean; reason?: "version" | "grant-suspended" | "target-inactive" }[];
    refusedDownstream: { last24h: number; sinceApproval: number };   // §8.6
    recent: { at: string; outcome: "ok" | "error" | "trap" | "timeout" | "refused-downstream"; code?: string }[];   // metadata only: error codes, never texts
};

type CheckResult = { ok: boolean; problems: { path: string; code: string; message: string }[] };
type ProposeResult = { proposals: { id: string; contentHash: string; replaces?: string; stale: boolean }[] };
```

`bkbus guide` returns `{ manifestSchema, wit, javascriptTypes, limits }`: the JSON Schema of `AutomationManifest`, the WIT of Appendix D, the TypeScript definitions of the JavaScript binding, and the limits of §13.7 that apply to automations.
