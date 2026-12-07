# 08a. Local API: transport

**Goal:** participants reach the bus over the Unix socket: peer admission by UID, mutually authenticated TLS 1.3 with pinned P-256 keys, WebSocket and JSON-RPC 2.0 with the B.4 error mapping. A paired key (seeded through 07a's `TestNode`) gets a session; an unpaired key gets `paired: false`. Pairing itself is 08b.

**Crates:** `crates/bkbus-api` (new), `crates/bkbus-proto` (`paths`), `crates/bkbus-core` (`Node::is_paired` in `node.rs`), `conformance/vectors/paths/`, `docs/amendments/` (Task 0).

**Spec:** §13.1, §13.3, §13.7 (pending handshakes, unpaired connections), §14.2, §11.5 (masking), Appendix B (JSON profile, B.1, B.4); §5.1, §5.3 and §13.6 (the owner socket's tiers) for the amendment of Task 0. Amendment: one, for gaps #48 and #53, written in Task 0 with the next free number and Sol-reviewed before Task 1.

**Prerequisites:** 07c is merged (index). Read `handoff.md`, `00-architecture.md` (in particular "Router, Node and Session", "Processes", "Feature policy", and the contracts "Authorization" and "Identity and consent lifecycle") and this file. Note the unit's base commit with `git rev-parse HEAD`, for the review diff.

**Layering:** `bkbus-api` owns the wire: socket binding, peer admission, TLS, WebSocket, JSON-RPC framing and the per-connection task. 08b adds the pairing states of that task and the pairing state machine in `bkbus-core`. Nothing in 08a names an 08b type: the connection's unpaired state holds an opaque `PairingSlot` that 08a defines with no pairing behaviour and 08b fills (Task 5).

**Tech stack:** rustls 0.23 (`aws-lc-rs`, TLS 1.3 only), tokio-rustls, rcgen 0.14, x509-parser, p256 0.14 (`pkcs8`, `spki`), tokio-tungstenite 0.30, rand (`OsRng`), libc.

**Features:** `bkbus-api` has `testing` (the `TestClient`, `ApiServer::start_with_creds`, `ApiServer::stats`, `testing::FixedCreds`). Its tests take `bkbus-core` with `testing` as a dev-dependency. `bkbus-api/testing` enables no `bkbus-core` feature. Nothing in this unit enables `dev-approval`, and no test in this unit calls `approve_all` (which needs it).

## Global constraints (from the spec, verbatim values)

- Socket: `~/Library/Application Support/bearingkind-bus-api/api.sock`; if that path does not fit in `sun_path` (104 bytes including the NUL), `~/.bearingkind-bus/api/api.sock`; if neither fits, `/tmp/bkbus-<uid>/api/api.sock` (not in the spec: gap #48, amendment written in Task 0). Directory policy as in 00 "Processes" (`check_socket_dirs`). Socket mode `0600`, in a directory of its own that contains nothing else (§13.1). Linux (`$XDG_RUNTIME_DIR/bearingkind-bus-api/api.sock`) is M3 and only compiled here.
- Data dir `~/Library/Application Support/bearingkind-bus`, mode `0700` (§13.5).
- WebSocket path `/`. UTF-8 text frames only. No JSON-RPC batches. `hello` MUST be first. Ping every 30 s, close if no answer within 10 s. Message ≤ 8 MiB; larger closes the connection. Handshakes carrying an `Origin` header are rejected (§13.1).
- TLS 1.3 only, mutual, self-signed P-256 certificates. Each side checks only the peer's SubjectPublicKeyInfo (§13.3).
- Exporter: label `EXPORTER-bearingkind-bus-pairing`, empty context, 32 bytes. Code = first 4 bytes of `SHA-256(E ‖ nonceB ‖ nonceC ‖ busSPKI ‖ componentSPKI)` as a big-endian u32, mod 1 000 000, 6 digits with leading zeros (§13.3).
- Nonces are 32 bytes in standard padded base64. Commitment = `SHA-256(nonceC)`. Hashes are over raw bytes (§5.1, Appendix B "Encodings").
- Unpaired connection: only `hello`, `pair`, `pairCommit`, `pairReveal`, `pairChallenge`, `pairConfirm`, each ≤ 16 KiB, in that order. Anything out of order closes the connection; anything else fails with `not-paired`. One active `pair` per connection. Expiry 5 minutes. `paired { approved: true }` only after both confirmations arrive on the same live connection. A pairing request lives as long as its connection (§5.1).
- A decline, a binding conflict, a refused name and a discarded join all look the same to the component: `paired { approved: false }` after a random delay of 20–60 s. A binding conflict is shown to the owner as a conflict (§5.3). A declined key is not re-offered for 30 days (§5.1). After `unregister` the binding stays 30 days: only the same binding identity may pair under the ID (§5.4).
- Limits (§13.7): pending TLS handshakes on Unix sockets 32, closed if not completed within 2 s. Unpaired connections 8 (the 2 reserved for Owner UI windows do not apply to the Unix socket). An unpaired connection that has not sent `pairReveal` within 10 s of its TLS handshake is closed. Concurrent connections per participant 16. Connection attempts per participant 60/min (token bucket). Pairing requests 5/hour per process and 20/hour in total (rolling windows).
- Error objects (B.4): `error.code` = the integer; `error.data.code` = the string code. Parse error -32700, invalid request -32600, method not found -32601, invalid params -32602. A JSON-profile violation is `invalid-payload` inside participant data and invalid params in protocol fields (Appendix B).

The pairing constraints above are implemented in 08b; 08a only enforces the unpaired-connection cap, the reveal timer hook and the method whitelist for unpaired connections.

## Review focus

1. **Peer admission happens before TLS.** A foreign or unreadable peer credential never reaches the TLS or WebSocket upgrade, in the real accept loop. Test in Task 5.
2. **Stale sockets and directories.** `bind_unix` never unlinks a live endpoint and refuses a squatted directory. `check_socket_dirs` holds the tier's own directories to `0700` and only checks the ancestors, exactly as 00 "Processes" says: every component by `lstat` from `/`, ancestors before `Create` makes anything, and no symlink but the root-owned system aliases, whatever it points to. The tier choice and the policy match the shared vector. Tests in Task 1.
3. **Error mapping.** A masked denial is exactly `BusError::masked()` on the wire (code, message and data). A JSON-profile failure is rejected at decoding, before authorization, distinct from a schema failure. Test in Task 4 (08b Task 9 repeats it through sessions).

## Interfaces this unit produces (summary; 00 lists the shared ones)

- `bkbus_proto::paths` (re-exported as `bkbus_api::paths`): `SocketNames`, `API`, `Tier`, `SocketPath` (with `SocketPath::explicit`), the tier function `socket_path`, `short_root`, `api_socket_path(home, uid)`, `check_socket_dirs(&SocketPath, DirMode)`, `TRUSTED_ALIASES`, `data_dir(home)`, `fits_sun_path`. It lives in `bkbus-proto` so that `bkbus-cli`, which does not link `bkbus-api`, uses the same rule; 10b adds `OWNER` and `owner_socket_path` over the same tier function.
- `conformance/vectors/paths/socket-paths.json` (format in Task 1: tier `cases` and directory-policy `dirCases`; read by `bkbus-proto`'s test, 10b's and 11's).
- `docs/amendments/NNNN-socket-fallback-and-decline-delay.md` (Task 0).
- `bkbus_api::peer` (the one peer admission path; 10b reuses it for the owner socket): `PeerCred`, `CredSource`, `OsCreds`, `Admission`, `Refused`, `bind_unix`; `testing::FixedCreds`.
- `bkbus_api::{tls, rpc, server}`: `ApiConfig`, `ApiServer`, the TLS and JSON-RPC functions below.
- `bkbus_api::testing::TestClient` (feature `testing`) for 09, 10b and 11.
- `bkbus_core::pairing`: `PairingRequest`, `PairingConn`, `PairingHandle`, `PairingFault`, `PairingEvent`, `PendingPairing`, `PairingConflict`, and `pairing::crypto::{pairing_code, commitment, decode_nonce}`.
- `Node::{pairing_begin, is_paired, pending_pairings, confirm_pairing, pairing_conflicts, open_session, shutdown}`.
- `conformance/vectors/pairing/transcript.json` (normative for 11).
- `bkbusd` with the 00 "Processes" flags except `--owner-socket` (10b).

---

Of these, 08a produces the amendment, `bkbus_proto::paths` and its vector, `bkbus_api::peer`, `bkbus_api::{tls, rpc, server}`, the WebSocket parts of `TestClient`, the empty `PairingSlot` and `Node::is_paired`. `Node::open_session` is 07a's (00 "Router parts and hooks"); 08a calls it from `hello`. The rest is 08b's.

---

### Task 0: Amendment for the third socket tier and the capped decline delay (gaps #48, #53)

**Files:**
- Create: `docs/amendments/NNNN-socket-fallback-and-decline-delay.md`. `NNNN` is the next free number at the time: list `docs/amendments/` and search `spec-gaps.md` and the plan for numbers already reserved (0004 is reserved for 02's amendment even if its file does not exist yet; 0005 and 0006 exist; 07a, 07c, 09 and 10a take theirs the same way). Follow `docs/amendments/README.md`.
- Modify: `docs/spec.md` (§13.1 macOS bullet; the §13.6 sentence that lists the owner socket's paths; the §5.3 sentence on the 20–60 s delay; the status line's applied list), `docs/plans/m1-core-slice/spec-gaps.md` (rows #48 and #53: "amendment NNNN, written in 08a Task 0")

The amendment states two rules.
- **Third socket tier and directory policy (gap #48).** If neither §13.1 macOS path fits `sun_path` (byte length + 1 ≤ 104), the socket is `/tmp/bkbus-<uid>/api/api.sock`. The owner socket uses the same three tiers with its own names (§13.6: `~/Library/Application Support/bearingkind-bus-owner/owner.sock`, `~/.bearingkind-bus/owner/owner.sock`, `/tmp/bkbus-<uid>/owner/owner.sock`), so the §13.6 sentence that lists its two macOS paths gains the third. The tier is chosen by length only. The tier's own directories (tier 1 `bearingkind-bus-api/`; tier 2 `.bearingkind-bus/` and `api/`; tier 3 `bkbus-<uid>/` and `api/`; the owner names likewise; for a path set explicitly, the socket's parent) are real directories (no symlink), owned by the bus's UID, mode exactly `0700`; the bus creates a missing one, a client never does. The socket's directory holds nothing but the socket. Ancestors above them are checked before the bus creates anything, and never changed. Every component of the path is examined without following it (`lstat`), from `/` down: a directory owned by the UID must not be writable by group or others; a directory owned by another UID must be root-owned and, if group or others may write it, sticky; a symlink is accepted only if it is one of the system aliases `/tmp`, `/var` and `/etc` (to `private/tmp`, `private/var`, `private/etc`), is owned by root and sits in a root-owned directory not writable by group or others, and its target is then checked by the same rules. Any other symlink in the path is refused, whatever it points to. Bus and clients refuse anything else before binding or connecting. Text is 00 "Processes", "Directory policy" (round 3 #13).
- **Decline delay capped by the five-minute limit (gap #53).** The random 20–60 s delay before `paired { approved: false }` runs from the decision, but never past the pairing's five-minute limit (measured from the connection's TLS completion): at the limit the decline is delivered and the connection closed. A pairing with an undelivered decline does not expire silently.

- [ ] **Step 1: Write the amendment** in the README format: **Finding** (§13.1 has no path for a home whose fallback is too long; the plan review, Sol round 2 #18 and #19: three diverging directory policies; Sol round 3 #13: a symlink judged by its target; and gap #53's open-ended delay outliving §5.1's five-minute limit); **Change** (the two rules above as spec text, with the section of each edit); **Why** (a fixed root under `/tmp` keeps every home usable and is checked like any other tier; rejected: refusing to start, `$TMPDIR` (per-login, not stable for clients), an unchecked `/tmp` path; a symlink is refused rather than judged by its target, because whoever controls the link chooses the target: only root-owned system aliases in a root-owned directory are trusted; for the delay, rejected: delivering after the limit, which keeps an unpaired connection beyond §5.1's bound); **Review** ("pending Sol" until Step 3).
- [ ] **Step 2: Edit `docs/spec.md`** with the same text, keeping each edit to the sentences it touches (§13.1 for the API socket and the directory policy, §13.6 for the owner socket's third tier, §5.3 for the delay), and add `NNNN` to the status line's applied list. Update rows #48 and #53 of `spec-gaps.md`.
- [ ] **Step 3: Sol review of the amendment.** Run it in the background.

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-NNNN.XXXXXX")
git diff -- docs/spec.md docs/amendments > "$ART/diff"; cat docs/amendments/NNNN-socket-fallback-and-decline-delay.md >> "$ART/diff"
cat > "$ART/prompt.md" <<EOT
Review amendment NNNN (docs/amendments/NNNN-socket-fallback-and-decline-delay.md) and its spec edits in $ART/diff
against docs/spec.md §5.1, §5.3, §13.1, §13.2, §13.6 and §13.7, and docs/plans/m1-core-slice/00-architecture.md "Processes"
and "Pairing". Work read-only. Check that the tier choice gives one answer for every home (byte lengths, non-ASCII
homes), and is the same for the owner socket in §13.6; that the directory policy cannot be satisfied by a directory another
UID controls, or by a symlink judged by its target (only the root-owned /tmp, /var and /etc aliases may be symlinks); that
ancestors are checked before anything is created; that a client and the bus apply the same rule; and that the capped decline delay keeps declines indistinguishable from
conflicts, refused names and discarded joins. Report numbered findings with severity, the spec text, the problem and the fix.
EOT
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

- [ ] **Step 4: Verify each finding.** Fix the amendment, the spec text and this unit's tasks together. Record dispositions in `docs/plans/m1-core-slice/reviews/08a-amendment-sol.md`. Set the amendment's review line to `- **Review:** Sol (gpt-6.2-sol), <date>: accepted.` followed by a one-sentence summary.
- [ ] **Step 5: Commit** `08a: amendment NNNN (third socket tier, capped decline delay)`.

### Task 1: Crate scaffold, socket paths, directory policy, socket binding, peer admission

Starts after Task 0 Step 4: `grep -q '^- \*\*Review:\*\* Sol (gpt-6.2-sol), .*: accepted' docs/amendments/*-socket-fallback-and-decline-delay.md`. If it fails, stop.

**Files:**
- Create: `crates/bkbus-api/Cargo.toml` (`[features] testing = []`), `crates/bkbus-api/src/lib.rs`, `crates/bkbus-proto/src/paths.rs` (plus `pub mod paths;` in `bkbus-proto/src/lib.rs`, `libc` as a `bkbus-proto` dependency for `geteuid`, and `pub use bkbus_proto::paths;` in `bkbus-api`), `crates/bkbus-api/src/peer.rs`, `crates/bkbus-api/src/testing.rs`
- Create: `conformance/vectors/paths/socket-paths.json`
- Test: `crates/bkbus-proto/tests/paths.rs`, `crates/bkbus-api/tests/peer.rs`

**Interfaces (produces):**

```rust
// bkbus_proto::paths (00 "Processes")
pub struct SocketNames { pub spec_dir: &'static str, pub sub: &'static str, pub file: &'static str }
pub const API: SocketNames = SocketNames { spec_dir: "bearingkind-bus-api", sub: "api", file: "api.sock" };   // 10b adds OWNER
pub enum Tier { Spec = 1, SpecFallback = 2, Short = 3, Explicit = 0 }
pub struct SocketPath { pub path: PathBuf, pub tier: Tier, pub own_dirs: Vec<PathBuf> /* outermost first; the last is the socket's directory */ }
impl SocketPath { pub fn explicit(path: PathBuf) -> SocketPath; }        // --api-socket, BKBUS_*_SOCKET: Tier::Explicit, own_dirs = [parent]
/// The tier function. 1: <home>/Library/Application Support/<spec_dir>/<file>, own [<spec_dir>];
/// 2: <home>/.bearingkind-bus/<sub>/<file>, own [.bearingkind-bus, <sub>]; 3: <short_root>/<sub>/<file>, own [<short_root>, <sub>].
/// The first that fits_sun_path wins; tier 3 is not checked for length.
pub fn socket_path(names: &SocketNames, home: &Path, short_root: &Path) -> SocketPath;
pub fn short_root(uid: u32) -> PathBuf;                                 // "/tmp/bkbus-<uid>" (literal /tmp, not /private/tmp)
pub fn api_socket_path(home: &Path, uid: u32) -> SocketPath;            // socket_path(&API, home, &short_root(uid))
pub fn fits_sun_path(p: &Path) -> bool;                                 // p.as_os_str().len() + 1 <= 104 (bytes, not characters)
pub fn data_dir(home: &Path) -> PathBuf;
pub enum DirMode { Create, Verify }
pub const TRUSTED_ALIASES: &[(&str, &str)] = &[("/tmp", "private/tmp"), ("/var", "private/var"), ("/etc", "private/etc")];
/// 00 "Processes", "Directory policy", for the bus's UID (geteuid). Own directories (sp.own_dirs): each must be a real
/// directory by lstat, owned by the UID, mode exactly 0700; Create makes a missing one with 0700 (mkdir, then lstat
/// again), Verify never creates (missing → NotFound). The socket's directory holds nothing but sp.path's file name
/// (Verify: at most the socket; Create: empty, or only a socket of that name). Ancestors of the outermost own directory
/// are checked first, before Create makes anything: every component from "/" down is lstat'ed, never followed blindly.
/// "Writable by group or others" is one mask, mode & 0o022 != 0, used for all three checks (Rust and 11's TS alike,
/// round 4 #8). A directory owned by the UID must not be writable by group or others; a directory owned by another UID
/// must be root-owned, and sticky (0o1000) if writable by group or others; a symlink is accepted only if it is in
/// TRUSTED_ALIASES ("/tmp", "/var", "/etc", each to "private/<name>"), is root-owned and its parent is a root-owned
/// directory not writable by group or others; its target is then walked by the same rules. Any other symlink is refused, whatever its target (round 3 #13).
/// A missing ancestor is NotFound. Never changes an ancestor. Every error names the failing component as it is written
/// in sp.path (e.g. /tmp/x/link, not /private/tmp/x/link).
pub fn check_socket_dirs(sp: &SocketPath, mode: DirMode) -> io::Result<()>;
// peer.rs
pub struct PeerCred { pub uid: u32, pub pid: Option<i32> }
pub trait CredSource: Send + Sync + 'static { fn peer_cred(&self, s: &tokio::net::UnixStream) -> io::Result<PeerCred>; }
pub struct OsCreds;                                          // getpeereid; pid via getsockopt(SOL_LOCAL, LOCAL_PEERPID) on macOS, SO_PEERCRED on Linux
pub enum Refused { ForeignUid(u32), Unavailable }
pub struct Admission { /* creds, own_uid = geteuid(), refusal counters */ }
impl Admission {
    pub fn new(creds: Arc<dyn CredSource>) -> Self;
    /// The one admission check. Callers run it on each accepted stream before reading or writing any byte,
    /// and drop the stream on Err.
    pub fn admit(&self, s: &tokio::net::UnixStream) -> Result<PeerCred, Refused>;
    pub fn refused(&self) -> (u64 /* foreign uid */, u64 /* unavailable */);
}
/// check_socket_dirs(sp, Create), then bind. An existing path is unlinked only if it is a socket with no live endpoint
/// (connect refused); a live endpoint gives ErrorKind::AddrInUse and is left untouched; a non-socket is refused and
/// left in place. chmod 0600 after bind. 10b binds the owner socket through the same function.
pub fn bind_unix(sp: &SocketPath) -> io::Result<tokio::net::UnixListener>;
```

**Vector format** (normative for 08a, 10b and 11): `{ "version": 1, "cases": [ { "name", "socket": "api", "home", "uid", "path", "tier": 1 | 2 | 3, "ownDirs": [ … ] } ] }`. `path` and `ownDirs` are what `socket_path` with `short_root(uid)` gives; `ownDirs` outermost first. 10b appends cases with `"socket": "owner"`. Cases, with lengths in UTF-8 bytes: `tier1-typical` (`/Users/a`), `tier1-boundary` (a 46-byte home: the tier-1 path is exactly 103 bytes), `tier2-boundary-low` (47 bytes), `tier2-boundary-high` (73 bytes: tier-2 path exactly 103), `tier3-boundary` (74 bytes), `tier3-long` (200 bytes), `tier2-non-ascii` (a home of 47 bytes but fewer characters, using `é`: tier 2, not tier 1), `uid-zero` (uid 0, tier 3: `/tmp/bkbus-0/api/api.sock`). The file is written by hand in this task; the Rust test checks every case, so a wrong hand-computed length fails here first.

The same file holds the **directory-policy cases** (round 3 #13), in a second array `"dirCases": [ { "name", "socket": "api" | "owner", "setup": [ … ], "check": "<path>", "expect": "ok" | { "refused": "<path>" } } ]`. Every path is relative to the case root `R`, a fresh `0700` directory made with `mkdtemp` under the literal `/tmp` (so every walk passes the `/tmp` alias). `setup` steps run in order: `{ "mkdir": <path>, "mode": <octal string> }` (four octal digits, such as `"0700"` or `"0755"`, parsed base 8; the runner makes the directory, then `chmod`s it to that mode, so the umask does not matter), `{ "symlink": <path>, "to": <target> }` and `{ "bind": <path> }` (a Unix socket listening until the case ends). In `to` and `check`, `{root}` is `R`'s absolute path and `{rootName}` its last component. The runner then calls the Verify check on `check` as an explicit socket path (`SocketPath::explicit`; in TS, `ownFrom` is its parent): `"ok"` must pass; `{ "refused": p }` must fail with an error that names `R/p` as written (under `/tmp`, not `/private/tmp`) and is not NotFound. `socket` only records which socket the layout models.

**Runners** (round 4 #8; 10b and 11 follow this and do not restate it). Tier `cases` are filtered by `socket`: 08a's `socket_paths_match_shared_vector` and 11's `socket paths match the shared vector` take the `"api"` cases, 10b's `owner_socket_paths_match_shared_vector` the `"owner"` cases. `dirCases` are not filtered: every entry, whatever its `socket`, runs once in Rust (08a's `dir_policy_matches_shared_vector`) and once in TS (11's `directory policy matches the shared vector`), since the rule does not depend on the socket. No other test reads `dirCases`. 10b appends owner tier cases and owner `dirCases` entries; these two runners pick the entries up.

Cases written here:
- `tmp-alias-accepted`: `mkdir s 0700`, `bind s/api.sock`; check `s/api.sock` → `"ok"` (the walk crosses the `/tmp` → `private/tmp` alias).
- `user-symlink-to-sticky-root-dir`: `mkdir s 0700`, `bind s/api.sock`, `symlink link → /private/tmp`; check `link/{rootName}/s/api.sock` (it resolves to `s/api.sock` inside `R`) → `{ "refused": "link" }`. The link is the user's, so its target being root-owned and sticky proves nothing.
- `symlink-in-home`: `mkdir h 0755`, `mkdir real 0700`, `mkdir real/s 0700`, `bind real/s/api.sock`, `symlink h/Library → {root}/real`; check `h/Library/s/api.sock` → `{ "refused": "h/Library" }`.
- `symlinked-own-dir`: `mkdir real 0700`, `bind real/api.sock`, `symlink s → {root}/real`; check `s/api.sock` → `{ "refused": "s" }`.

- [ ] **Step 1: Write failing tests**

```rust
// crates/bkbus-proto/tests/paths.rs
#[test] fn socket_paths_match_shared_vector() { // §13.1, amendment NNNN; shared with 11
    for c in load("conformance/vectors/paths/socket-paths.json")["cases"].as_array().unwrap().iter().filter(|c| c["socket"] == "api") {
        let sp = api_socket_path(Path::new(s(c, "home")), c["uid"].as_u64().unwrap() as u32);
        assert_eq!(sp.path, PathBuf::from(s(c, "path")), "{}", s(c, "name"));
        assert_eq!(sp.tier as u8, c["tier"].as_u64().unwrap() as u8, "{}", s(c, "name"));
        assert_eq!(sp.own_dirs, strings(c, "ownDirs").map(PathBuf::from).collect::<Vec<_>>());
        assert!(fits_sun_path(&sp.path)); } }
#[test] fn vector_covers_every_tier() { /* tiers 1, 2 and 3 each appear; both boundaries of tier 2 appear */ }
#[test] fn explicit_path_owns_only_its_parent() {
    let sp = SocketPath::explicit("/x/y/api.sock".into()); assert_eq!(sp.own_dirs, vec![PathBuf::from("/x/y")]); }
// directory policy, real directories under tempfile::Builder::new().prefix("bk").tempdir_in("/tmp"):
// `home` is <tmp>/h with Library/Application Support created 0700 unless the test says otherwise
#[test] fn create_makes_own_dirs_0700() {
    let sp = socket_path(&API, &home, &root); check_socket_dirs(&sp, DirMode::Create).unwrap();
    for d in &sp.own_dirs { assert_eq!(mode(d) & 0o777, 0o700); } }
#[test] fn verify_never_creates() {
    assert_eq!(check_socket_dirs(&sp, DirMode::Verify).unwrap_err().kind(), io::ErrorKind::NotFound);
    assert!(!sp.own_dirs[0].exists()); }
#[test] fn owned_ancestor_0755_passes() { /* home chmod 0755: Create and then Verify succeed (home is an ancestor) */ }
#[test] fn own_dir_0755_refused() { /* bearingkind-bus-api pre-created 0755: Create fails naming it, mode left 0755 */ }
#[test] fn symlinked_own_dir_refused() { /* bearingkind-bus-api is a symlink to a 0700 dir: Create and Verify fail */ }
#[test] fn group_writable_owned_ancestor_refused() { /* home chmod 0775: fails naming home; nothing created */ }
#[test] fn tier2_both_own_dirs_checked() { /* tier-2 home: .bearingkind-bus 0700 but api/ 0711 → refused; .bearingkind-bus 0755 → refused */ }
#[test] fn tier3_root_is_own_dir() { /* socket_path with a long home and root <tmp>/r: own_dirs [<tmp>/r, <tmp>/r/api]; <tmp>/r pre-created 0755 → refused */ }
#[test] fn extra_entry_in_socket_dir_refused() { /* socket dir 0700 holding "other": Create and Verify fail */ }
#[test] fn dir_policy_matches_shared_vector() { // round 3 #13; the Rust runner of every dirCases entry (11 is the TS one)
    for c in load("conformance/vectors/paths/socket-paths.json")["dirCases"].as_array().unwrap() {
        let r = tempfile::Builder::new().prefix("bk").tempdir_in("/tmp").unwrap(); let _l = run_setup(r.path(), &c["setup"]);
        let res = check_socket_dirs(&SocketPath::explicit(r.path().join(subst(s(c, "check"), r.path()))), DirMode::Verify);
        match &c["expect"] { e if e == "ok" => res.unwrap(),
            e => { let err = res.unwrap_err(); assert_ne!(err.kind(), io::ErrorKind::NotFound, "{}", s(c, "name"));
                   assert!(err.to_string().contains(r.path().join(s(e, "refused")).to_str().unwrap()), "{}", s(c, "name")); } } } }
#[test] fn vector_has_the_symlink_cases() { /* dirCases holds tmp-alias-accepted, user-symlink-to-sticky-root-dir and symlink-in-home */ }
#[test] fn ancestors_checked_before_create() { // round 3 #13
    /* R/link → /private/tmp; Create on explicit R/link/<R's name>/new/api.sock fails naming R/link, and R/new does not exist afterwards;
       the same for a tier-3 SocketPath whose short root is R/link/<R's name>/r: R/r is not created */ }
#[test] fn untrusted_symlink_refused_whatever_its_target() { /* R/t → /tmp (a user-owned link to the alias): refused naming R/t */ }
// crates/bkbus-api/tests/peer.rs (real sockets in a short temp dir, same helpers)
#[tokio::test] async fn spec_fallback_binds_and_accepts() {
    let t = short_tmp(); let home = t.path().join(pad_to(t.path(), 60)); mkdir_home(&home);   // a real home of exactly 60 bytes
    let sp = socket_path(&API, &home, &t.path().join("r")); assert_eq!(sp.tier, Tier::SpecFallback);
    let l = bind_unix(&sp).unwrap(); let _c = tokio::net::UnixStream::connect(&sp.path).await.unwrap(); l.accept().await.unwrap();
    assert_eq!(mode(&sp.path) & 0o777, 0o600);
    for d in &sp.own_dirs { assert_eq!(mode(d) & 0o777, 0o700); } }
#[tokio::test] async fn short_root_binds_and_accepts() {
    let t = short_tmp(); let home = t.path().join(pad_to(t.path(), 80)); mkdir_home(&home);
    let sp = socket_path(&API, &home, &t.path().join("r")); assert_eq!(sp.tier, Tier::Short);   // never the real /tmp/bkbus-<uid>
    let l = bind_unix(&sp).unwrap(); let _c = tokio::net::UnixStream::connect(&sp.path).await.unwrap(); l.accept().await.unwrap();
    check_socket_dirs(&sp, DirMode::Verify).unwrap(); }                       // what a client checks passes after bind
#[tokio::test] async fn live_endpoint_is_not_unlinked() {
    let sp = sock_in(short_tmp()); let live = bind_unix(&sp).unwrap();
    assert_eq!(bind_unix(&sp).unwrap_err().kind(), io::ErrorKind::AddrInUse);
    let _c = tokio::net::UnixStream::connect(&sp.path).await.unwrap(); live.accept().await.unwrap(); }   // first listener still serves
#[tokio::test] async fn stale_socket_is_replaced() {
    let sp = sock_in(short_tmp()); drop(bind_unix(&sp).unwrap()); assert!(sp.path.exists());    // the file stays after close
    let l = bind_unix(&sp).unwrap(); let _c = tokio::net::UnixStream::connect(&sp.path).await.unwrap(); l.accept().await.unwrap(); }
#[test] fn non_socket_is_refused_and_kept() {
    let sp = sock_in(short_tmp()); check_socket_dirs(&sp, DirMode::Create).unwrap(); std::fs::write(&sp.path, b"x").unwrap();
    assert!(bind_unix(&sp).is_err()); assert_eq!(std::fs::read(&sp.path).unwrap(), b"x"); }
#[test] fn bind_refuses_what_check_refuses() { /* own dir 0755: bind_unix fails and no socket is created */ }
#[tokio::test] async fn admission_rules() {
    let (a, _b) = tokio::net::UnixStream::pair().unwrap();
    assert!(Admission::new(Arc::new(FixedCreds::uid(own_uid()))).admit(&a).is_ok());
    assert!(matches!(Admission::new(Arc::new(FixedCreds::uid(own_uid() + 1))).admit(&a), Err(Refused::ForeignUid(_))));
    assert!(matches!(Admission::new(Arc::new(FixedCreds::error())).admit(&a), Err(Refused::Unavailable))); }
#[tokio::test] async fn os_creds_report_own_uid_and_pid() {
    let (a, _b) = tokio::net::UnixStream::pair().unwrap();
    let c = OsCreds.peer_cred(&a).unwrap();
    assert_eq!(c.uid, unsafe { libc::geteuid() }); assert_eq!(c.pid, Some(std::process::id() as i32)); }
```

`sock_in(t)` is `SocketPath::explicit(t.path().join("s/api.sock"))`. `run_setup(root, steps)` performs a `dirCases` setup (`mkdir` parses `mode` with `u32::from_str_radix(m, 8)` and `chmod`s after creating) and returns the bound listeners, kept alive until dropped; `subst(p, root)` replaces `{root}` and `{rootName}`. `FixedCreds` (a `CredSource` returning a fixed `PeerCred` or an error) lives in `bkbus_api::testing`, so 10b's accept-loop test uses the same one.

- [ ] **Step 2: Run** `cargo test -p bkbus-proto --test paths && cargo test -p bkbus-api --features testing --test peer`. Expected: FAIL (items missing).
- [ ] **Step 3: Implement** `paths.rs` (the vector file too), `peer.rs` and `testing::FixedCreds`. `bind_unix` calls `check_socket_dirs(sp, DirMode::Create)` first, then probes an existing socket with a blocking `std::os::unix::net::UnixStream::connect`: success means live (`AddrInUse`), `ECONNREFUSED` means stale (unlink), any other error is returned. Declare `pub mod paths; pub mod peer;` (and `#[cfg(feature = "testing")] pub mod testing;`) in `lib.rs` in this commit.
- [ ] **Step 4: Run** the same command. Expected: PASS.
- [ ] **Step 5: Commit** `08a: api crate, socket paths and directory policy, bind_unix, peer admission`.

### Task 2: Node identity checks for TLS

07a creates the node key and node ID (`identity.rs`: `NodeIdentity { pub spki_der, pub node_id, pkcs8_der }`, `load_or_create(&Store)`, `pkcs8_der()`, `node_id_for`, `Node::identity()`; the PKCS#8 lives in 04's sealed meta key `node_key_pkcs8`). This task checks only what TLS needs from it, so that a later storage change can't break the API silently.

**Files:**
- Test: `crates/bkbus-api/tests/identity.rs`

**Interfaces:** consumes `NodeIdentity`, `node_id_for`, `Node::identity` (00). Produces nothing.

- [ ] **Step 1: Write the tests**

```rust
#[test] fn node_id_format() { // §14.2: "n_" + lowercase base32 (no padding) of the first 16 bytes of SHA-256(SPKI)
    let id = node_id_for(b"spki"); let h = bkbus_json::sha256(b"spki");
    assert_eq!(id, format!("n_{}", data_encoding::BASE32_NOPAD.encode(&h.0[..16]).to_lowercase())); assert_eq!(id.len(), 28); }
#[test] fn identity_usable_for_tls() {
    let t = tempfile::tempdir().unwrap();
    let a = NodeIdentity::load_or_create(&open_store(t.path())).unwrap();
    let b = NodeIdentity::load_or_create(&open_store(t.path())).unwrap();
    assert_eq!((a.spki_der.clone(), a.node_id.clone()), (b.spki_der, b.node_id));
    assert!(p256::PublicKey::from_public_key_der(&a.spki_der).is_ok());
    assert!(p256::SecretKey::from_pkcs8_der(a.pkcs8_der()).is_ok()); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --test identity`. Expected: PASS if 07a matches 00. If it fails, the fix belongs in 07a's `identity.rs`; make it in this task and say so in the commit message.
- [ ] **Step 3: Commit** `08a: node identity checks for TLS`.

### Task 3: TLS configuration, SPKI pinning, exporter

**Files:**
- Create: `crates/bkbus-api/src/tls.rs`
- Modify: `crates/bkbus-api/src/testing.rs` (feature `testing`, created in Task 1)
- Test: `crates/bkbus-api/tests/tls.rs`

**Interfaces (produces):**
- `pub fn self_signed_cert(pkcs8_der: &[u8]) -> Result<(CertificateDer<'static>, PrivateKeyDer<'static>)>` (rcgen, `PKCS_ECDSA_P256_SHA256`, any subject).
- `pub fn server_config(node: &NodeIdentity) -> Arc<rustls::ServerConfig>`: TLS 1.3 only; mandatory client auth through `AnyP256ClientVerifier`, which accepts any self-signed end-entity certificate whose SPKI is EC P-256, verifies the TLS 1.3 signature with `rustls::crypto::verify_tls13_signature`, and offers only `ECDSA_NISTP256_SHA256`. The paired or unpaired decision comes after the handshake.
- `pub fn client_config(pkcs8_der: &[u8], pin: Option<Vec<u8>>) -> Arc<rustls::ClientConfig>`: `PinnedServerVerifier` accepts the server only when its SPKI equals `pin`; with `None` it accepts any P-256 key.
- `pub fn peer_spki(certs: &[CertificateDer]) -> Result<Vec<u8>>` (x509-parser, raw SPKI DER).
- `pub fn exporter<C>(conn: &rustls::ConnectionCommon<C>) -> [u8; 32]`: label `b"EXPORTER-bearingkind-bus-pairing"`, context `Some(&[])`.
- `testing::TestClient::connect_tls(path: &Path, key_pkcs8: &[u8], pin: Option<Vec<u8>>) -> Result<TestClient>`, storing `bus_spki` and `exporter`.

- [ ] **Step 1: Write failing tests** (over `tokio::net::UnixStream::pair()` with tokio-rustls)

```rust
#[tokio::test] async fn mutual_tls_sees_both_keys_and_same_exporter() { // §13.3
    let (srv, cli) = handshake(node_key(), comp_key(), None).await.unwrap();
    assert_eq!(peer_spki(srv.peer_certificates().unwrap()).unwrap(), spki(&comp_key()));
    assert_eq!(peer_spki(cli.peer_certificates().unwrap()).unwrap(), spki(&node_key()));
    assert_eq!(exporter(&srv), exporter(&cli));
    assert_eq!(srv.protocol_version(), Some(rustls::ProtocolVersion::TLSv1_3)); }
#[tokio::test] async fn pinned_client_rejects_other_bus_key() {
    assert!(handshake(node_key(), comp_key(), Some(spki(&other_key()))).await.is_err()); }
#[tokio::test] async fn server_rejects_non_p256_client() { assert!(handshake_with_ed25519_client(node_key()).await.is_err()); }
#[tokio::test] async fn server_rejects_tls12_client() { assert!(handshake_tls12_only_client(node_key()).await.is_err()); }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing --test tls`. Expected: FAIL.
- [ ] **Step 3: Implement** `tls.rs` and `TestClient::connect_tls`. WebSocket and JSON-RPC parts of `TestClient` come in Task 5.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08a: TLS 1.3 with SPKI pinning and exporter`.

### Task 4: JSON-RPC framing and error mapping

**Files:**
- Create: `crates/bkbus-api/src/rpc.rs`
- Test: `crates/bkbus-api/tests/rpc.rs`

**Interfaces:**
- Consumes: `bkbus_json::parse`, `JsonError { kind, path }` (01); `ErrorCode::{as_str, rpc_code}`, `BusError`, `BusError::masked()`, `From<BusError> for (i32, String, Value)` (03).
- Produces:
  - `pub enum Incoming { Request { id: Value, method: String, params: Value }, Notification { method: String, params: Value } }`
  - `pub fn decode(text: &str) -> Result<Incoming, RpcFailure>` where `pub struct RpcFailure { pub id: Value /* null if unreadable */, pub error: RpcError }`
  - `pub enum RpcError { Parse, InvalidRequest, MethodNotFound, InvalidParams(String), Bus(BusError) }` with `fn to_json(&self, id: &Value) -> String`
  - `pub fn response_ok(id: &Value, result: &Value) -> String`, `pub fn notification(method: &str, params: &Value) -> String`
  - `pub fn payload_paths(method: &str) -> &'static [&'static str]`: the pointer prefixes holding participant data: `/params/payload` (publish, collect, pipe, wake), `/params/value` and `/params/expected/value` (kv.set, kv.compareAndSet; `expected.found` is a protocol field, so a profile violation there is `-32602`, test `cas_expected_found_profile_error_is_invalid_params`: `{"found": 1e20}` → `-32602`, `{"found": true, "value": 1e20}` → `invalid-payload`), `/params/notification/data` (notify), `/params/manifest` (register; Appendix B lists manifests among the texts whose profile failures are `invalid-payload`).

`RpcError::Bus(e).to_json` uses the triple from `From<BusError>` unchanged: `message` is `e.message` or the string code, and `data` is `{ "code": <string> }` merged with `e.data`. It adds nothing, so a masked error stays exactly `BusError::masked()` (00 contract "Authorization": masking replaces code, message and data).

**JSON-profile failures are rejected here, before step 0** (00 contract "Authorization"). A profile violation under a `payload_paths` prefix is `Bus(invalid-payload)` with the message `"payload breaks the JSON profile at <pointer>"`. Any other profile violation is `InvalidParams`. Schema failures are not decided here: they come from 07b's step 9 with the validator's message, so the two are distinguishable by where they arise and by message.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn batch_rejected() { assert!(matches!(decode("[]").unwrap_err().error, RpcError::InvalidRequest)); } // §13.1
#[test] fn parse_error() { assert!(matches!(decode("{").unwrap_err().error, RpcError::Parse)); }
#[test] fn missing_jsonrpc_is_invalid_request() { assert!(matches!(decode(r#"{"id":1,"method":"hello"}"#).unwrap_err().error, RpcError::InvalidRequest)); }
#[test] fn bus_error_shape() { // B.4
    let s = RpcError::Bus(BusError::new(ErrorCode::PolicyForbids, "view not grantable")).to_json(&json!(7));
    assert_eq!(bkbus_json::parse(&s).unwrap(), json!({"jsonrpc":"2.0","id":7,
        "error":{"code":-32011,"message":"view not grantable","data":{"code":"policy-forbids"}}})); }
#[test] fn masked_error_is_exactly_masked() { // §11.5, 00 "Authorization"
    let (code, msg, data) = BusError::masked().into();
    let v = bkbus_json::parse(&RpcError::Bus(BusError::masked()).to_json(&json!(1))).unwrap();
    assert_eq!(v["error"], json!({"code": code, "message": msg, "data": data}));
    assert_eq!(v["error"]["data"], json!({"code":"not-granted"})); }
#[test] fn rate_limited_keeps_retry_after() {
    let e = BusError { code: ErrorCode::RateLimited, message: None, data: Some(json!({"retryAfterMs": 250})) };
    let v = bkbus_json::parse(&RpcError::Bus(e).to_json(&json!(1))).unwrap();
    assert_eq!(v["error"]["data"], json!({"code":"rate-limited","retryAfterMs":250})); }
#[test] fn duplicate_key_in_payload_is_invalid_payload() { // Appendix B JSON profile
    let t = r#"{"jsonrpc":"2.0","id":1,"method":"publish","params":{"topic":"a.b/c","schemaVersion":1,"payload":{"x":1,"x":2}}}"#;
    let f = decode(t).unwrap_err(); assert_eq!(f.id, json!(1));
    match f.error { RpcError::Bus(e) => { assert_eq!(e.code, ErrorCode::InvalidPayload);
        assert!(e.message.unwrap().contains("JSON profile at /params/payload")); } r => panic!("{r:?}") } }
#[test] fn big_integer_in_kv_value_is_invalid_payload() {
    let t = r#"{"jsonrpc":"2.0","id":2,"method":"kv.set","params":{"key":"k","value":1e20}}"#;
    assert!(matches!(decode(t).unwrap_err().error, RpcError::Bus(e) if e.code == ErrorCode::InvalidPayload)); }
#[test] fn duplicate_key_in_protocol_field_is_invalid_params() {
    let t = r#"{"jsonrpc":"2.0","id":1,"method":"publish","params":{"topic":"a","topic":"b","schemaVersion":1,"payload":{}}}"#;
    assert!(matches!(decode(t).unwrap_err().error, RpcError::InvalidParams(_))); }
#[test] fn duplicate_key_in_manifest_is_invalid_payload() { /* register with {"manifest":{"id":"a","id":"b"}}: Bus(invalid-payload) */ }
```

- [ ] **Step 2: Run** `cargo test -p bkbus-api --test rpc`. Expected: FAIL.
- [ ] **Step 3: Implement.** If `parse` fails with a syntax error, return `Parse`. On a profile violation, read `method` and `id` with a lenient pre-scan of the top-level members, then classify by `path` as above. On any error the response `id` is the request's id if it could be read, otherwise `null`.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08a: JSON-RPC framing and B.4 error mapping`.

### Task 5: Listener, accept loop, WebSocket and connection loop

**Files:**
- Create: `crates/bkbus-api/src/server.rs`, `crates/bkbus-api/src/conn.rs`, `crates/bkbus-api/src/pairing_slot.rs`
- Modify: `crates/bkbus-api/src/testing.rs` (WebSocket, `connect`, `hello`, `call`, `next_notification`, `send_raw`, `is_closed`, `close_code`)
- Test: `crates/bkbus-api/tests/server.rs`

**Interfaces:**
- Consumes: `Node::identity`, `Node::open_session` (00; 07a's command over `session::open_in_actor`, the function `TestNode::participant(...).session()` uses; 08b Task 7 puts its connection limits behind it), `bkbus_core::testing::TestNode` (07a) for the node under test, `bind_unix` and `SocketPath` (Task 1).
- Adds to `node.rs` (00 signature): `Node::is_paired`, a lookup of an **active** component key through the store's read-only connection (`component_by_key(spki).map(|row| row.is_some())`: `Ok(true)` only for a found key, `Ok(false)` for none, and a store error stays `Err`, which refuses admission: the connection is closed (1011) before any permit or state, test `is_paired_store_error_refuses`), kept at 07a's `// ext(08b)` line for the `StoreReader`.
- Produces:
  - `pub struct ApiConfig { pub socket: SocketPath, pub ping_interval: Duration /* 30 s */, pub pong_timeout: Duration /* 10 s */, pub handshake_timeout: Duration /* 2 s */, pub max_pending_handshakes: usize /* 32 */, pub max_unpaired: usize /* 8 */, pub reveal_timeout: Duration /* 10 s */ }`, `Default` with the spec values; tests shorten them. Pairing expiry and the decline delay are the core's (08b Task 7), measured on the node's `Clock`.
  - `pub struct ApiServer`: `start(node: Node, cfg: ApiConfig) -> Result<ApiServer>` (uses `OsCreds`), `shutdown(self)`. With `testing`: `start_with_creds(node, cfg, creds: Arc<dyn CredSource>)` and `stats(&self) -> ServerStats { refused_foreign_uid, refused_unavailable, tls_started, unpaired_live }`.
  - `TestClient::{connect(path, key_pkcs8, pin) -> Result<TestClient>, hello(&mut self) -> Value, call(&mut self, method, params) -> Result<Value, Value /* error object */>, next_notification(&mut self, timeout) -> Option<(String, Value)>, send_raw(&mut self, Message), is_closed(&mut self) -> bool, close_code(&mut self) -> Option<u16>}` and the fields `key_pkcs8`, `bus_spki`, `exporter`.

The accept loop, in order:
1. Accept on the listener from `bind_unix` (Task 1), then `admission.admit(&stream)`. A refused peer is dropped before any byte is read or written, so `tls_started` does not move.
2. Take a pending-handshake permit with `try_acquire` from a semaphore of `max_pending_handshakes`; none free → drop the stream.
3. Under one `handshake_timeout`: increment `tls_started`, TLS accept, compute the exporter, WebSocket accept (`accept_hdr_async`: an `Origin` header → 403, a path other than `/` → 404; `max_message_size = max_frame_size = bkbus_proto::WS_MESSAGE_BYTES`). Release the permit.
4. `node.is_paired(spki)`: `Err` → close (1011); `Ok(false)` → take an unpaired permit (`try_acquire` from a semaphore of `max_unpaired`); none free → close the WebSocket (1008, "too many unpaired connections"). The permit is held by the connection task until the connection closes or becomes a session.
5. Allocate a `ConnId` from a process-wide `AtomicU64` and spawn the connection task with `ConnInfo { conn_id, component_key: spki, transport: Transport::UnixSocket, peer_pid }` and the exporter.

`conn.rs` is the per-connection task: a `tokio::select!` over incoming frames, session notifications, pairing-slot events, the ping timer and the reveal timer. States: `AwaitHello`, then `Unpaired(Unpaired)` or `Paired(Session)`, where `struct Unpaired { permit: OwnedSemaphorePermit, tls_done: Instant /* real time, stamped at TLS completion */, slot: PairingSlot }`. WebSocket control frames (Ping, Pong, Close) are handled by the protocol layer and never reach the method dispatch; a binary data message, an over-size message, or an `Incoming::Notification` from the component closes the connection (test `pong_answer_keeps_connection`: a seeded paired client answers the bus's Ping and receives the next Ping after the original Pong deadline, still connected; 08b's `pong_then_rpc_succeeds` adds the RPC once paired routing exists). For an unpaired key the size limit is 16 KiB (§5.1). The task knows from step 4 whether the key is paired (`AwaitHello { paired: bool }`), so the limit follows the key, not the state: for an unpaired key it is checked on the complete message in this loop before dispatch, `hello` included, and 08b's slot relies on the same check; a paired key's `hello` has the 8 MiB limit (tests `unpaired_hello_16384_bytes_ok`, `unpaired_hello_16385_bytes_closes`, `paired_hello_16385_bytes_ok`: a `hello` offering `[1]`, padded to each size). In `AwaitHello`, any method but `hello` gets `InvalidRequest` and the connection closes. `hello` answers `unsupported-version` when `versions` lacks 1. For a paired key it calls `open_session`; on `Err` it replies the error and closes, on `Ok` it becomes `Paired`. For an unpaired key it answers `{version: 1, paired: false}` and becomes `Unpaired` with `PairingSlot::new(node.clone(), conn_info, exporter, tls_done)`.

In `Unpaired`, a method outside the unpaired whitelist (§5.1) gets `not-paired` and the connection closes. A whitelisted pairing method is passed to `slot.request(method, params) -> SlotReply` (`SlotReply::{Reply(Value), Error(BusError) /* reply, then close */, Close}`); the select also awaits `slot.event() -> SlotEvent` (`SlotEvent::{Approved { session: Session, paired: Value }, Declined { paired: Value }, Closed}`): `Approved` → send the `paired` notification with those params, drop the unpaired permit, become `Paired(session)`; `Declined` → send `paired`, then close (1000); `Closed` → close (1000). The reveal timer is armed at TLS completion for every unpaired key (step 4), in `AwaitHello` as in `Unpaired`, fires `reveal_timeout` after `tls_done` and closes the connection unless a slot exists and `slot.revealed()` (test `silent_unpaired_closes_at_reveal_deadline`: no `hello` sent → closed at 10 s and the unpaired permit released). On exit the task calls `slot.close().await` before dropping the permit.

`pairing_slot.rs` is the opaque slot. In 08a it has no pairing behaviour: `request` returns `SlotReply::Close`, `event` never resolves (`std::future::pending`), `revealed` is `false`, `close` does nothing. 08b Task 8 replaces the body of this one file with the `PairingHandle`-based implementation; `conn.rs` does not change its use of the slot. No 08a type names an 08b type.

- [ ] **Step 1: Write failing tests** (a `TestNode` from 07a, then `ApiServer` on a socket in a short temp dir)

```rust
#[tokio::test] async fn hello_must_be_first() { // §13.1
    let mut c = client_unpaired().await;
    assert!(c.call("grants", json!({})).await.is_err()); assert!(c.is_closed().await); }
#[tokio::test] async fn hello_reports_paired_false_for_new_key() { // B.1
    assert_eq!(client_unpaired().await.call("hello", json!({"versions":[1]})).await.unwrap(), json!({"version":1,"paired":false})); }
#[tokio::test] async fn unsupported_version() {
    assert_eq!(client_unpaired().await.call("hello", json!({"versions":[2]})).await.unwrap_err()["code"], -32001); }
#[tokio::test] async fn hello_offer_with_unknown_large_version() {   // B.1 highest common version; offers decode as any JSON-profile integer (03)
    assert_eq!(client_unpaired().await.call("hello", json!({"versions":[1, 4294967296u64]})).await.unwrap(), json!({"version":1,"paired":false}));
    assert_eq!(client_unpaired().await.call("hello", json!({"versions":[4294967296u64]})).await.unwrap_err()["code"], -32001); }
#[tokio::test] async fn origin_header_rejected() { assert_eq!(ws_handshake_status(&sock, Some("https://evil.example")).await, 403); } // §13.1
#[tokio::test] async fn wrong_ws_path_rejected() { assert_eq!(ws_handshake_status_path(&sock, "/x").await, 404); }
#[tokio::test] async fn binary_frame_closes() {
    let mut c = client_unpaired().await; c.send_raw(Message::Binary(vec![1].into())).await; assert!(c.is_closed().await); }
#[tokio::test] async fn non_whitelisted_method_when_unpaired_is_not_paired() { // §5.1
    let mut c = client_unpaired().await; c.hello().await;
    assert_eq!(c.call("grants", json!({})).await.unwrap_err()["code"], -32002); assert!(c.is_closed().await); }
#[tokio::test] async fn reveal_timer_closes_unpaired() { // §13.7: 10 s from TLS completion, shortened to 200 ms
    let mut c = client_unpaired_cfg(cfg_reveal(200.ms())).await; c.hello().await;
    sleep(300.ms()).await; assert!(c.is_closed().await); assert_eq!(srv.stats().unpaired_live, 0); }
#[tokio::test] async fn pong_timeout_closes() { // ping 30 s / 10 s, shortened
    let mut c = client_no_pong(cfg_ping(50.ms(), 50.ms())).await; sleep(200.ms()).await; assert!(c.is_closed().await); }
#[tokio::test] async fn pending_handshake_limit_and_timeout() { // §13.7: 32 pending, 2 s (shortened to 200 ms)
    let _idle: Vec<_> = (0..32).map(|_| raw_unix_connect(&sock)).collect();
    assert!(tls_connect(&sock).await.is_err());                              // 33rd dropped at once
    sleep(cfg.handshake_timeout + 100.ms()).await; assert!(tls_connect(&sock).await.is_ok()); }
#[tokio::test] async fn foreign_uid_never_reaches_tls() { // §13.1, through the real accept loop
    let srv = ApiServer::start_with_creds(tn.node(), cfg(), Arc::new(FixedCreds::uid(own_uid() + 1))).await.unwrap();
    assert!(raw_unix_connect_then_read(&sock).await.is_eof());               // closed before any server byte
    assert!(TestClient::connect_tls(&sock, &comp_key(), None).await.is_err());
    let s = srv.stats(); assert_eq!((s.refused_foreign_uid, s.tls_started), (2, 0)); }
#[tokio::test] async fn unavailable_credentials_never_reach_tls() {
    let srv = ApiServer::start_with_creds(tn.node(), cfg(), Arc::new(FixedCreds::error())).await.unwrap();
    assert!(TestClient::connect_tls(&sock, &comp_key(), None).await.is_err());
    let s = srv.stats(); assert_eq!((s.refused_unavailable, s.tls_started), (1, 0)); }
#[tokio::test] async fn own_uid_reaches_tls() { /* FixedCreds::uid(own_uid()): hello works; tls_started == 1 (control) */ }
#[tokio::test] async fn unpaired_connections_capped_at_8() { // §13.7
    let mut cs = Vec::new(); for _ in 0..8 { let mut c = client_unpaired().await; c.hello().await; cs.push(c); }
    let mut ninth = client_unpaired().await; assert!(ninth.is_closed().await); assert_eq!(ninth.close_code().await, Some(1008));
    let mut p = client_paired_key_seeded(&tn).await; assert_eq!(p.hello().await["paired"], true);   // paired keys are not counted
    drop(cs.pop()); settle().await;
    let mut again = client_unpaired().await; assert_eq!(again.hello().await["paired"], false); }   // a slot came free
```

`client_paired_key_seeded` uses a key seeded through `TestNode::participant` (07a, which binds a key directly), so this test does not depend on 08b. Other limits have headroom: 10 handshakes (< 32), no `pair` sent (no pairing rate limit), one paired connection (< 16 per participant).

The 8 MiB message limit is tested in 08b Task 9 (`message_over_8_mib_closes`), which has a client paired over the wire; 08a configures the limit here (`max_message_size`).

- [ ] **Step 2: Run** `cargo test -p bkbus-api --features testing --test server`. Expected: FAIL.
- [ ] **Step 3: Implement** `server.rs`, `conn.rs`, `pairing_slot.rs`, `Node::is_paired`, and the `TestClient` WebSocket parts.
- [ ] **Step 4: Run.** Expected: PASS.
- [ ] **Step 5: Commit** `08a: accept loop with peer admission, WebSocket, connection loop, unpaired cap`.


## Section acceptance

Runs only code that exists at the end of 08a. No test is `#[ignore]`d for a later unit.

```bash
grep -q '^- \*\*Review:\*\* Sol (gpt-6.2-sol), .*: accepted' docs/amendments/*-socket-fallback-and-decline-delay.md
cargo test -p bkbus-proto --test paths
cargo test -p bkbus-api --features testing
cargo clippy -p bkbus-proto -p bkbus-api --all-targets --features bkbus-api/testing -- -D warnings
```

## Sol review

Same command shape as 08b's (below in `08b-pairing-sessions.md`), with this file as the brief and the focus: peer credentials checked after TLS or not at all; stale-socket handling that could unlink a live endpoint; a directory policy that differs from 00 "Processes" (own directories vs ancestors, a symlink judged by its target instead of refused unless it is a root-owned system alias, Create making a directory before the ancestors are checked, Create vs Verify) or a tier choice that differs from the vector; TLS pinning or exporter mistakes; error objects that leak more than `BusError::masked()`; JSON-profile failures that reach authorization; handshake and unpaired-connection limit bypasses. Record findings in `docs/plans/m1-core-slice/reviews/08a-sol.md`.

## Handoff

Update `handoff.md` in the unit's last commit: the commit range; the amendment number from Task 0; `bkbus_proto::paths` (`SocketPath`, `socket_path`, `check_socket_dirs`, `TRUSTED_ALIASES`) and the vector `socket-paths.json` with its `cases` and `dirCases` (10b adds `OWNER` and owner cases of both kinds; `dirCases` run once in Rust, here, and once in TS, in 11); `bkbus_api::peer::{Admission, bind_unix, CredSource, OsCreds}` and `testing::FixedCreds` (the peer admission path 08b and 10b reuse); `pairing_slot.rs`, the one file 08b Task 8 replaces; the `TestClient` WebSocket API; any change made to 00's signatures in this unit.
