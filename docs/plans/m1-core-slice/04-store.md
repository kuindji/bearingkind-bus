# 04. Store

**Goal:** `bkbus-store`, the SQLite store behind the router: **every table the slice persists** (09 and 07c add none), and typed repository methods on `WriteTx` and `ReadTx`. The store records and returns what the router (07a–c, 09) decides. It holds no policy, except two integrity guards that stop a version number from naming two contracts (Task 3); both reuse 03's hashes and `EntryContract::change_from`, so no rule is written twice.

**Crate:** `crates/bkbus-store` (depends on `bkbus-json`, `bkbus-proto`, `bkbus-manifest`; `rusqlite` 0.43 with `bundled`, `postcard`, `serde`, `thiserror`, `time`; dev: `tempfile`).

**Spec passages:** §5.3–5.4 (participants, components, bindings, renames, removal memory), §6.5 (versions remembered permanently), §9.4 (KV), §9.5–9.6 (bundles, automations), §10.1 (entry contracts, launch targets), §10.2 (idempotency keys and hourly windows persist; delivered vs never-delivered wakes), §10.4 (inbox, action records, pending actions, executions, failed actions), §11.2–11.3 (grants with expiry, requests, declines), §12.2 (token use records), §12.4 (trace log caps, audit log), §13.7 (rolling windows, audit refusal aggregates). Contracts in 00: "Contracts and versions", "Identity and consent lifecycle", "Actor work boundary", "Trace contexts and tokens", "Wake keys and the wake journal", "Action delivery"; 00 "Conventions", **Time** (the `RollingWindow` retry rule).

**Prerequisites:** 03 is merged (and therefore 01, 02 and 05a Task 1). Note the base commit with `git rev-parse HEAD`.

**Rules for every task:**
- All timestamps are wall-clock milliseconds since the Unix epoch (`i64`, column suffix `_ms`). Monotonic time never reaches the store.
- Columns holding payload-like content (§12.4, §13.5) are BLOBs written through `Sealer::seal` and read through `Sealer::open`. In the schema they are marked `-- sealed`.
- JSON columns hold `bkbus_json::canonical` text. Hashes are lowercase hex TEXT.
- `StoreError { Conflict(String), NotFound(String), Sealer(String), Corrupt(String), Sqlite(rusqlite::Error) }`. A method that returns `Conflict` writes nothing.
- Migration `0001` below is written in full in Task 1. A later task that finds a needed change amends `0001` in the same commit, since nothing is released before the slice ends; after 04 is merged, a change is a new migration `0002` with a row in 00's "Table ownership".

## Schema (migration `0001`)

```sql
CREATE TABLE meta (key TEXT PRIMARY KEY, value BLOB NOT NULL);
  -- schema_version, node_key_pkcs8 (sealed), node_id, trace_key (sealed), trace_key_id, paused,
  -- window_clock_ms (the WindowClock high-water mark: window_add raises it in the same transaction, gap #18)

-- §5.3-5.4: participants, components, bindings
CREATE TABLE participants (
  id TEXT PRIMARY KEY,
  approved_name TEXT NOT NULL,              -- the display name the owner approved; stays until a rename is confirmed (§5.3)
  pending_name TEXT,                        -- a manifest's different `name`, waiting for the owner (a rename row in dev_requests)
  local_name TEXT,                          -- the owner's local display name after a skeleton collision (§5.3)
  enabled_by_participant INTEGER NOT NULL DEFAULT 1, suspended_by_owner INTEGER NOT NULL DEFAULT 0,
  unavailable_since_ms INTEGER, active_label TEXT, active_content_hash TEXT,
  launch_json TEXT,                         -- the declared Launch (Appendix C); NULL when none. Inert in the slice
  launch_approved INTEGER NOT NULL DEFAULT 0,  -- always 0 in the slice; the launch plan approves targets
  removed_at_ms INTEGER,                    -- unregister: binding kept 30 days (§5.4); cleared when the same key re-binds
  created_at_ms INTEGER NOT NULL);
CREATE UNIQUE INDEX participants_id_ci ON participants(lower(id));
CREATE TABLE components (
  participant_id TEXT NOT NULL, component TEXT NOT NULL, name TEXT NOT NULL,
  key_spki BLOB NOT NULL, paired_at_ms INTEGER NOT NULL, retired_at_ms INTEGER);
CREATE UNIQUE INDEX components_active ON components(participant_id, component) WHERE retired_at_ms IS NULL;
CREATE UNIQUE INDEX components_key ON components(key_spki) WHERE retired_at_ms IS NULL;
CREATE TABLE pairing_declines (key_hash TEXT PRIMARY KEY, declined_at_ms INTEGER NOT NULL);   -- 30 days (§5.1)

-- §5.4, §6.5, §9.5, §10.1: manifests, bundles, topics, entries
CREATE TABLE manifest_versions (
  participant_id TEXT NOT NULL, label TEXT NOT NULL, content_hash TEXT NOT NULL, manifest_json TEXT NOT NULL,
  bundle_hash TEXT NOT NULL, installed_at_ms INTEGER NOT NULL, PRIMARY KEY (participant_id, label));
CREATE INDEX manifest_versions_bundle ON manifest_versions(bundle_hash);
CREATE TABLE bundles (hash TEXT PRIMARY KEY, files BLOB NOT NULL);       -- postcard BTreeMap<String, Vec<u8>>; deduplicated by hash,
                                                                          -- deleted only when no retained version references it (Task 3)
CREATE TABLE topics (
  name TEXT PRIMARY KEY, publisher TEXT NOT NULL, mode TEXT NOT NULL,    -- mode is permanent (§5.4)
  active_version INTEGER,                                                -- NULL while removed
  removed_at_ms INTEGER, examples_json TEXT);                             -- examples are outside the contract (§6.2)
CREATE TABLE topic_versions (                                             -- permanent (§6.5)
  topic TEXT NOT NULL, schema_version INTEGER NOT NULL,
  contract_hash TEXT NOT NULL,                                            -- ValidatedTopic::contract_hash (gap #9): the whole contract
  schema_hash TEXT NOT NULL, result_schema_hash TEXT,
  field_hashes_json TEXT NOT NULL,                                        -- field -> hash (§6.5)
  decl_json TEXT NOT NULL,                                                -- the declaration without examples, plus the exported schema
                                                                          -- resources (CompiledSchema::export), so an old version recompiles
  first_seen_ms INTEGER NOT NULL, PRIMARY KEY (topic, schema_version));
CREATE TABLE entries (
  target TEXT PRIMARY KEY,                                                -- "<participant>/<entry>"
  owner TEXT NOT NULL, active_version INTEGER, active_contract_hash TEXT, removed_at_ms INTEGER, examples_json TEXT);
CREATE TABLE entry_versions (                                             -- permanent (§10.1): every contract each version has had
  target TEXT NOT NULL, version INTEGER NOT NULL,
  seq INTEGER NOT NULL,                                                   -- 0 as first declared; each narrowing appends one
  contract_hash TEXT NOT NULL, contract_json TEXT NOT NULL,               -- EntryContract in the Appendix C entryContract shape
  schema_hash TEXT NOT NULL, doc_hash TEXT NOT NULL,
  decl_json TEXT NOT NULL, recorded_at_ms INTEGER NOT NULL,
  PRIMARY KEY (target, version, seq), UNIQUE (target, version, contract_hash));

-- §9.6: automations and proposals
CREATE TABLE automations (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, enabled INTEGER NOT NULL,
  active_content_hash TEXT, hide_proposals INTEGER NOT NULL DEFAULT 0, created_at_ms INTEGER NOT NULL);
CREATE TABLE automation_versions (
  id TEXT NOT NULL, content_hash TEXT NOT NULL, manifest_json TEXT NOT NULL, bundle_hash TEXT NOT NULL,
  state TEXT NOT NULL,                                                    -- proposed | approved | declined | superseded
  origin_json TEXT NOT NULL, replaces_hash TEXT, proposed_at_ms INTEGER NOT NULL, decided_at_ms INTEGER,
  rows_json TEXT,                                                         -- AutomationStatus.rows (Appendix E)
  PRIMARY KEY (id, content_hash));
CREATE INDEX automation_versions_bundle ON automation_versions(bundle_hash);
CREATE TABLE proposals (proposal_id TEXT PRIMARY KEY, group_title TEXT, members_json TEXT NOT NULL,
  origin_json TEXT NOT NULL,                                              -- the proposer hint as submitted (§9.6)
  created_at_ms INTEGER NOT NULL,
  state TEXT NOT NULL);                                                   -- open | approved | declined | superseded (a pending group replaced)
CREATE TABLE listeners (                                                  -- automations only in the slice
  grantee TEXT NOT NULL, listener_id TEXT NOT NULL, code_hash TEXT NOT NULL, module_path TEXT NOT NULL,
  timeout_ms INTEGER, handlers_json TEXT NOT NULL,
  loaded_version TEXT,                                                    -- the code hash that has loaded at least once (§9.2: initial vs later load failures)
  load_error TEXT,                                                        -- set: the listener is load-failed (Appendix C ListenerStatus)
  PRIMARY KEY (grantee, listener_id));
CREATE TABLE subscriptions (
  grantee TEXT NOT NULL, listener_id TEXT NOT NULL, topic TEXT NOT NULL, view TEXT NOT NULL, fields_json TEXT,
  schema_versions_json TEXT NOT NULL, reason TEXT, PRIMARY KEY (grantee, listener_id, topic));
CREATE INDEX subscriptions_topic ON subscriptions(topic);

-- §11.2-11.3: grants, requests, declines
CREATE TABLE grants (
  grant_id TEXT PRIMARY KEY, grantee TEXT NOT NULL, capability TEXT NOT NULL, object TEXT NOT NULL, view TEXT NOT NULL DEFAULT '',
  revision INTEGER NOT NULL, record_json TEXT NOT NULL,                   -- bkbus_proto::Grant (entryContract, policySnapshot, hashes)
  approved_contract_hash TEXT,                                            -- topic or entry contract hash the owner approved against; NULL for notify
  suspended INTEGER NOT NULL, suspended_reason TEXT, suspended_until_ms INTEGER,   -- removal suspensions end after 30 days
  expires_at_ms INTEGER,                                                  -- owner-set expiry; passing it is a revocation (§11.2)
  approved_at_ms INTEGER NOT NULL);
CREATE UNIQUE INDEX grants_key ON grants(grantee, capability, object, view);
CREATE INDEX grants_object ON grants(object);
CREATE INDEX grants_expiry ON grants(expires_at_ms) WHERE expires_at_ms IS NOT NULL;
CREATE TABLE grant_revisions (                                            -- every revision ever written (§6.5 carry-over, re-approval)
  grant_id TEXT NOT NULL, revision INTEGER NOT NULL, record_json TEXT NOT NULL,
  approved_contract_hash TEXT, expires_at_ms INTEGER, written_at_ms INTEGER NOT NULL,
  PRIMARY KEY (grant_id, revision));
CREATE TABLE requests (
  grantee TEXT NOT NULL, req_key TEXT NOT NULL, request_json TEXT NOT NULL,
  object TEXT,                                                            -- the topic or wake target the request names; NULL for notify
  state TEXT NOT NULL,                                                    -- pending | waiting-object | forbidden | approved | declined | deferred (spec-gaps #74) | review (grant suspended, awaiting the owner)
  reason TEXT,                                                            -- why the request is in its state (updated with the state)
  submitted_reason TEXT,                                                  -- the grantee's own §11.3 reason, as submitted; written only from the manifest or draft, never by a state change
  created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL, PRIMARY KEY (grantee, req_key));
CREATE INDEX requests_object ON requests(object);
CREATE TABLE request_declines (grantee TEXT NOT NULL, req_key TEXT NOT NULL, declined_at_ms INTEGER NOT NULL, PRIMARY KEY (grantee, req_key));

-- §9.4: KV
CREATE TABLE kv (namespace TEXT NOT NULL, key TEXT NOT NULL, value BLOB NOT NULL, -- sealed
  size INTEGER NOT NULL, PRIMARY KEY (namespace, key));
CREATE TABLE kv_usage (namespace TEXT PRIMARY KEY, bytes INTEGER NOT NULL);

-- §10.2: wake keys and the wake journal (00, contract "Wake keys and the wake journal")
CREATE TABLE wake_keys (                                                  -- the wake that currently holds each key
  waker TEXT NOT NULL, target TEXT NOT NULL,                              -- scope: (waker, "<participant>/<entry>")
  key_kind TEXT NOT NULL,                                                 -- 'explicit' | 'default'
  explicit_key TEXT NOT NULL DEFAULT '',                                  -- explicit keys only
  cause_id TEXT NOT NULL DEFAULT '', listener_id TEXT NOT NULL DEFAULT '', ordinal INTEGER NOT NULL DEFAULT -1,   -- default keys only
  wake_id TEXT NOT NULL, payload_hash TEXT NOT NULL,
  accepted_at_ms INTEGER NOT NULL,                                        -- live while now_ms < accepted_at_ms + 24 h
  released INTEGER NOT NULL DEFAULT 0,                                    -- 1: released; the key no longer holds a wake
  PRIMARY KEY (waker, target, key_kind, explicit_key, cause_id, listener_id, ordinal));
CREATE INDEX wake_keys_age ON wake_keys(accepted_at_ms);
CREATE TABLE wake_journal (                                               -- one row per accepted wake, keyed or keyless
  wake_id TEXT PRIMARY KEY,
  waker TEXT, target TEXT,                                                -- the key's scope; NULL for a keyless wake
  key_kind TEXT, explicit_key TEXT, cause_id TEXT, listener_id TEXT, ordinal INTEGER,   -- the key as in wake_keys; NULL when keyless
  state TEXT NOT NULL,                                                    -- accepted | held | delivered | final
  final_kind TEXT,                                                        -- WakeFinal kind (snake case) once state is final; NULL before
  ever_delivered INTEGER NOT NULL DEFAULT 0,                              -- set by the first move to delivered; never cleared
  accepted_at_ms INTEGER NOT NULL);
CREATE INDEX wake_journal_open ON wake_journal(state) WHERE state <> 'final';
CREATE INDEX wake_journal_age ON wake_journal(accepted_at_ms);

-- §13.7: rolling hour windows, weighted (count windows use weight 1, byte budgets the byte count)
CREATE TABLE window_events (bucket TEXT NOT NULL, at_ms INTEGER NOT NULL, weight INTEGER NOT NULL);
CREATE INDEX window_events_bucket ON window_events(bucket, at_ms);
CREATE INDEX window_events_at ON window_events(at_ms);

-- §10.4: inbox, action records, pending actions, executions
CREATE TABLE inbox (
  notification_id TEXT PRIMARY KEY, notifier TEXT NOT NULL,
  content BLOB NOT NULL,                                                  -- sealed: title, body, actions, data
  trace_json TEXT NOT NULL,                                               -- the notification node's TraceContext (metadata only)
  posted_at_ms INTEGER NOT NULL, expires_at_ms INTEGER NOT NULL,
  state TEXT NOT NULL,                                                    -- shown | acted | dismissed | stale | failed-action | outcome-unknown
                                                                          -- (stale: a delivery check failed at activation, 07c)
  failure BLOB);                                                          -- sealed: the recipient's error text (≤ 1 KiB) for failed-action
CREATE INDEX inbox_posted ON inbox(posted_at_ms);
CREATE TABLE action_records (
  notification_id TEXT PRIMARY KEY, notifier TEXT NOT NULL,
  poster_kind TEXT NOT NULL,                                              -- 'hosted' | 'component'
  listener_id TEXT, code_hash TEXT,                                       -- hosted: the posting listener and its code's content hash
  component_key BLOB,                                                     -- component: the posting component's key (SPKI DER)
  -- (poster_kind, listener_id, code_hash, component_key) together are the poster
  context_json TEXT NOT NULL,                                             -- the notification's context: its trace node ID and TraceContext
  action_ids_json TEXT NOT NULL, posted_at_ms INTEGER NOT NULL, expires_at_ms INTEGER NOT NULL, consumed INTEGER NOT NULL DEFAULT 0);
CREATE INDEX action_records_notifier ON action_records(notifier, posted_at_ms);
CREATE INDEX action_records_posted ON action_records(posted_at_ms);
CREATE TABLE pending_actions (                                            -- one per notification: the owner's consumed choice
  notification_id TEXT PRIMARY KEY, action_id TEXT NOT NULL, notifier TEXT NOT NULL,
  trace_node_id TEXT NOT NULL, trace_json TEXT NOT NULL,                  -- the action's own trace node (new generation, hops 0)
  poster_kind TEXT NOT NULL, listener_id TEXT, code_hash TEXT, component_key BLOB,      -- the poster, copied from the record: the only recipient (§10.4)
  data BLOB,                                                              -- sealed
  state TEXT NOT NULL,                                                    -- waiting | delivered | running | done | failed | unknown
  attempt_id TEXT,                                                        -- delivered: the current actionDeliveryId
  conn_id INTEGER,                                                        -- delivered: the ConnId it went to (process-local; cleared at start)
  attempts INTEGER NOT NULL DEFAULT 0,
  execution_id TEXT,                                                      -- hosted: the execution started for it
  hold_until_ms INTEGER,                                                  -- primary hold boundary (activation + 60 s, §10.4); NULL for none,
                                                                          -- cleared by the first delivered attempt; never moved by a restart
  created_at_ms INTEGER NOT NULL, expires_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL);
CREATE INDEX pending_actions_key ON pending_actions(component_key);
CREATE INDEX pending_actions_notifier ON pending_actions(notifier);
CREATE TABLE action_executions (                                          -- stable execution ID per activation (§10.4); reruns reuse it
  execution_id TEXT PRIMARY KEY, notification_id TEXT NOT NULL, action_id TEXT NOT NULL,
  grantee TEXT NOT NULL, listener_id TEXT NOT NULL, code_hash TEXT NOT NULL,   -- with execution_id, the identity of default keys
  runs INTEGER NOT NULL,                                                  -- 0 while pending; 1 for the first run
  state TEXT NOT NULL,                                                    -- pending | running | succeeded | failed | unknown
  handler_outcome TEXT, code TEXT,                                        -- OutcomeKind (Appendix E string) and the classified error code
                                                                          -- of the last run (07c, from on_action_ended); never error text
  handler_ended_at_ms INTEGER,                                            -- the last run's handler ended (record_action_handler_end); NULL while it runs
  started_at_ms INTEGER NOT NULL, ended_at_ms INTEGER);                   -- started_at_ms: activation, then the start of the last run
CREATE INDEX action_executions_notification ON action_executions(notification_id);
CREATE TABLE action_wakes (                                               -- per-wake intent, recorded before the wakeId reaches the handler
  execution_id TEXT NOT NULL,
  ordinal INTEGER NOT NULL,                                               -- ordinal of the call among the run's wake calls
  key_kind TEXT NOT NULL, explicit_key TEXT,                              -- the wake key: default (execution_id, listener_id, ordinal) or explicit
  target TEXT NOT NULL,                                                   -- "<participant>/<entry>"
  payload BLOB NOT NULL,                                                  -- sealed: kept for an exact retry of this wake
  wake_id TEXT NOT NULL, run INTEGER NOT NULL,                            -- the run that last recorded it
  delivered INTEGER NOT NULL,                                             -- handed to a connection at least once; set at insert from the
                                                                          -- acceptance's delivered_now, later by mark_action_wake_delivered
  final TEXT,                                                             -- WakeFinal kind (snake case) once final; NULL while open
  error_text BLOB,                                                        -- sealed: the recipient's ack error (≤ 1 KiB, sanitized)
  PRIMARY KEY (execution_id, ordinal));
CREATE UNIQUE INDEX action_wakes_wake ON action_wakes(wake_id);                -- one row per new wake: a repeat records no intent (round 3 #8)

-- §8.6, Appendix E: breaker and outcomes
CREATE TABLE breaker (
  grantee TEXT NOT NULL, listener_id TEXT NOT NULL,
  streak INTEGER NOT NULL,                                                -- consecutive failures
  trips INTEGER NOT NULL,                                                 -- consecutive trips; reset by a successful probe
  cooldown_until_ms INTEGER, owner_hold INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (grantee, listener_id));                                    -- no "last act" column: that belongs to the in-memory invocation (07b)
CREATE TABLE outcomes (                                                   -- the recent list, capped per listener (Appendix E `recent`)
  grantee TEXT NOT NULL, listener_id TEXT NOT NULL, at_ms INTEGER NOT NULL, outcome TEXT NOT NULL, code TEXT,
  delivery_id TEXT);                                                      -- the dispatch delivery ID or action execution ID
CREATE INDEX outcomes_by ON outcomes(grantee, listener_id, at_ms);
CREATE TABLE outcome_counters (                                           -- never capped
  grantee TEXT NOT NULL, listener_id TEXT NOT NULL, outcome TEXT NOT NULL,
  total INTEGER NOT NULL, since_approval INTEGER NOT NULL, PRIMARY KEY (grantee, listener_id, outcome));
CREATE TABLE outcome_minutes (                                            -- per-minute buckets for last24h (gap #38); pruned once a bucket ended 24 h ago
  grantee TEXT NOT NULL, listener_id TEXT NOT NULL, outcome TEXT NOT NULL,
  minute INTEGER NOT NULL,                                                -- at_ms / 60_000; the bucket covers [minute * 60_000, (minute + 1) * 60_000)
  count INTEGER NOT NULL, PRIMARY KEY (grantee, listener_id, outcome, minute));

-- §12.2, §12.4, §13.7: trace log and audit log
CREATE TABLE trace_log (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, at_ms INTEGER NOT NULL,
  trace_id TEXT NOT NULL, node_id TEXT NOT NULL, kind TEXT NOT NULL,
  generation TEXT, caused_by TEXT, hops INTEGER,
  chain_json TEXT,                                                        -- [{"key": hex ChainKey, "grantee", "listenerId"}]: names next to keys
  topic TEXT, publisher TEXT,
  presenter TEXT,                                                         -- the participant that presented a trace token (§12.2)
  token_status TEXT,                                                      -- valid | stale | forged | unverifiable | ignored; NULL without a token
  linked_trace_id TEXT,                                                   -- stale: the old trace ("stale parent" link)
  record_json TEXT NOT NULL);                                             -- other metadata; never payload-like content
CREATE INDEX trace_by_trace ON trace_log(trace_id, seq); CREATE INDEX trace_by_node ON trace_log(node_id);
CREATE TABLE chain_names (key BLOB PRIMARY KEY, grantee TEXT NOT NULL, listener_id TEXT NOT NULL, keep_until_ms INTEGER NOT NULL);  -- §12.2 ChainKey → names, kept until the last token naming the key expires (07b), independent of trace-log eviction
CREATE INDEX trace_by_topic ON trace_log(topic, seq); CREATE INDEX trace_by_publisher ON trace_log(publisher, seq);
CREATE INDEX trace_by_age ON trace_log(at_ms);
CREATE TABLE audit_log (seq INTEGER PRIMARY KEY AUTOINCREMENT, at_ms INTEGER NOT NULL, kind TEXT NOT NULL, record_json TEXT NOT NULL);
CREATE INDEX audit_by_kind ON audit_log(kind, at_ms);
CREATE TABLE audit_refusals (                                             -- §13.7: limit refusals aggregated per (grantee, limit, minute)
  grantee TEXT NOT NULL, limit_name TEXT NOT NULL, minute INTEGER NOT NULL, count INTEGER NOT NULL,
  PRIMARY KEY (grantee, limit_name, minute));
```

## Review focus

1. **A wake whose key row was replaced.** `release_wake_key` acts only when the key row still names the `wake_id`; otherwise it changes nothing and returns `false`. The old wake's own delivery and final outcome still go to its `wake_journal` row. Tests: `old_release_after_replacement_leaves_new_row`, `replaced_key_old_wake_delivered_and_finaled`, `replaced_key_then_crash_reconciles_both_wakes` (Task 7).
2. **Restart without shutdown.** `reconcile_wakes_at_start` and `reconcile_actions_at_start` work on a disk-backed store that was dropped and reopened with no other call in between, and the first finals every open journal row once, keyless ones included. Tests: `reconcile_wakes_after_reopen_without_shutdown`, `keyless_wake_reconciled`, `reconcile_actions_after_reopen_without_shutdown`.
3. **The 24 h key boundary.** `wake_key` and `prune_wake_keys` agree that a key accepted exactly 24 h ago is expired. Test: `key_expiry_boundary_agrees_with_prune`.
4. **A same-version change that keeps the schema hash** (a widened view, a policy or `doc` change) is a `Conflict` for topics; an entry may append a narrowing but nothing else. Tests in Task 3.
5. **A bundle shared by two retained versions** survives the upgrade of one of them. Test: `shared_bundle_kept_until_last_reference`.
6. **Counts that outlive the capped recent list.** `refusedDownstream.last24h` and `sinceApproval` come from counters and per-minute buckets, never from the 50-row list; `last24h` never omits an outcome of the trailing 24 h and includes at most one minute of older ones (gap #38). Tests: `outcome_counts_outlive_recent_cap`, `last24h_trailing_boundary`.

---

### Task 1: crate, open, migration `0001`, sealer, meta

**Files:** create `crates/bkbus-store/{Cargo.toml, src/lib.rs, src/schema.rs, src/sealer.rs, src/meta.rs}`, `crates/bkbus-store/tests/open.rs`. `schema.rs` holds the whole migration `0001` above.

**Interfaces (produces; from 00, verbatim):**
```rust
pub trait Sealer: Send + Sync { fn seal(&self, table: &str, plain: &[u8]) -> Vec<u8>; fn open(&self, table: &str, sealed: &[u8]) -> Result<Vec<u8>, StoreError>; }
pub struct PlainSealer;                                   // identity; the slice's only sealer
pub struct Store;                                          // Send + Sync
impl Store {
    pub fn open(path: &Path, sealer: Box<dyn Sealer>) -> Result<Store, StoreError>;   // creates dir 0700, file, WAL, migrates
    pub fn open_in_memory(sealer: Box<dyn Sealer>) -> Result<Store, StoreError>;      // tests
    pub fn write<T>(&self, f: impl FnOnce(&mut WriteTx) -> Result<T, StoreError>) -> Result<T, StoreError>; // BEGIN IMMEDIATE .. COMMIT; rollback on Err
    pub fn read<T>(&self, f: impl FnOnce(&ReadTx) -> Result<T, StoreError>) -> Result<T, StoreError>;
    pub fn reader(&self) -> Result<StoreReader, StoreError>;   // separate read-only connection (StoreReader::read as above)
}
// meta, on WriteTx / ReadTx:
fn meta_get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError>;   fn meta_put(&mut self, key: &str, v: &[u8]) -> Result<(), StoreError>;
fn sealed_meta_get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError>; fn sealed_meta_put(&mut self, key: &str, v: &[u8]) -> Result<(), StoreError>;
```
`ReadTx` methods are also available on `WriteTx` (`WriteTx: Deref<Target = ReadTx>`). In every later task, "WriteTx" methods take `&mut self` and "ReadTx" methods `&self`.

- [ ] **Step 1: tests** in `tests/open.rs`: `open_creates_0700_dir_and_migrates` (tempdir; `fs::metadata(dir).permissions().mode() & 0o777 == 0o700`; `meta_get("schema_version") == Some(b"1")`; `sqlite_master` lists every table of the schema above), `reopen_keeps_meta`, `write_rolls_back_on_error` (put then return `Err` → value absent), `sealed_meta_goes_through_sealer` (a test sealer that XORs 0x5a; a raw SQLite read shows a different byte string), `reader_sees_committed_writes`.
- [ ] **Step 2:** `cargo test -p bkbus-store` → fails (crate missing).
- [ ] **Step 3:** implement. Migrations are an ordered `&[&str]`, applied inside one transaction, and record `schema_version`. `PRAGMA journal_mode=WAL; foreign_keys=ON; busy_timeout=5000`. Add `tests/common/mod.rs` with `XorSealer` (XOR 0x5a, records the table names it was called with) and `disk_store(dir) -> Store`, used by later tasks.
- [ ] **Step 4:** tests pass. **Step 5:** commit `04: store skeleton, migration 0001, sealer`.

### Task 2: participants, components, pairing declines

**Files:** `src/participants.rs`, `tests/participants.rs`.

**Interfaces (produces):**
```rust
pub struct LaunchTarget { pub launch: bkbus_proto::Launch, pub approved: bool }   // approved is always false in the slice
pub struct ParticipantRow { pub id: String, pub approved_name: String, pub pending_name: Option<String>, pub local_name: Option<String>,
    pub enabled_by_participant: bool, pub suspended_by_owner: bool, pub unavailable_since_ms: Option<i64>,
    pub active_label: Option<String>, pub active_content_hash: Option<Hash>, pub launch: Option<LaunchTarget>, pub removed_at_ms: Option<i64> }
pub struct ComponentRow { pub participant_id: String, pub component: String, pub name: String, pub key_spki: Vec<u8>, pub paired_at_ms: i64, pub retired_at_ms: Option<i64> }
pub enum NameOwner { Participant(String), Automation(String) }
// WriteTx
fn insert_participant(&mut self, p: &ParticipantRow, at_ms: i64) -> Result<(), StoreError>;   // Conflict if lower(id) taken
fn update_participant_flags(&mut self, id: &str, enabled: Option<bool>, suspended: Option<bool>, unavailable_since_ms: Option<Option<i64>>) -> Result<(), StoreError>;
fn set_active_manifest(&mut self, id: &str, label: &str, content_hash: &Hash) -> Result<(), StoreError>;
fn set_pending_name(&mut self, id: &str, name: Option<&str>) -> Result<(), StoreError>;     // a manifest's new `name`; None withdraws it
fn confirm_rename(&mut self, id: &str) -> Result<String, StoreError>; // pending → approved, returns it; Conflict if none pending
fn set_local_name(&mut self, id: &str, local_name: Option<&str>) -> Result<(), StoreError>;
fn set_launch_target(&mut self, id: &str, launch: Option<&Launch>) -> Result<(), StoreError>; // Some: stored with launch_approved = false; None: cleared.
                                                                                            // The one launch writer: 07a's register and 08b's pairing both call it
fn mark_participant_removed(&mut self, id: &str, at_ms: i64) -> Result<(), StoreError>;    // also clears active_label/active_content_hash
fn restore_participant(&mut self, id: &str, approved_name: &str, local_name: Option<&str>) -> Result<(), StoreError>; // the same key re-binds within 30 days: clears removed_at_ms and pending_name, sets the names the owner approved at this pairing and the keys of the shown one
fn purge_removed_participants(&mut self, before_ms: i64) -> Result<Vec<String>, StoreError>;
    // deletes participants with removed_at_ms <= before_ms together with all their components (retired ones included); returns the IDs
fn insert_component(&mut self, c: &ComponentRow) -> Result<(), StoreError>;                // Conflict if active (participant, component) or key exists
fn retire_component_key(&mut self, key_spki: &[u8], at_ms: i64) -> Result<(), StoreError>;
fn record_pairing_decline(&mut self, key_hash: &Hash, at_ms: i64) -> Result<(), StoreError>;
fn prune_pairing_declines(&mut self, before_ms: i64) -> Result<u32, StoreError>;
// ReadTx
fn participant(&self, id: &str) -> Result<Option<ParticipantRow>, StoreError>;          // case-insensitive lookup
fn participants(&self) -> Result<Vec<ParticipantRow>, StoreError>;
fn removed_participants_before(&self, before_ms: i64) -> Result<Vec<String>, StoreError>;
fn component_by_key(&self, key_spki: &[u8]) -> Result<Option<ComponentRow>, StoreError>;  // active only
fn components_of(&self, participant_id: &str) -> Result<Vec<ComponentRow>, StoreError>;   // active only
fn component_keys_ever(&self, participant_id: &str) -> Result<Vec<ComponentRow>, StoreError>;  // retired ones included (08b: a removed participant's keys)
fn name_key_owners(&self, keys: &NameKeys) -> Result<Vec<NameOwner>, StoreError>;     // reads every shown name (participants: local_name if set, else approved_name, removed ones included until purged; automations: name) and returns the owners whose name collides, `keys.collides(&bkbus_manifest::name_keys(shown))` (03; the relation is pairwise, not a key, spec-gaps #73, so there is no index: at most a few hundred names)
fn pairing_declined_since(&self, key_hash: &Hash, since_ms: i64) -> Result<bool, StoreError>;
```
`Node::is_paired` (08b, 07a) calls `component_by_key` through `Store::reader()` (the read-only connection), never through the actor.

- [ ] **Step 1: tests:** `participant_ids_unique_case_insensitively` (insert `com.a.app`, then `COM.A.App` → `StoreError::Conflict`), `one_active_key_per_component` (a second key for (p, "primary") → Conflict; after `retire_component_key` the insert succeeds), `retired_key_not_found_by_key`, `pairing_decline_window` (declined at t; `pairing_declined_since(h, t - 30*86_400_000)` true, with `since = t + 1` false), `name_keys_shared_with_automations` (insert an automation named "Foo"; `name_key_owners(&name_keys("foo"))` names it, and so does `name_key_owners(&name_keys("FOO"))`; the keys are computed by the caller with `bkbus_manifest::name_keys`), `rename_waits_for_confirmation` (approved "TaskTray"; `set_pending_name("TaskTray Pro")`: `approved_name` is still "TaskTray"; `confirm_rename` → approved "TaskTray Pro", pending `None`, name keys updated; a second `confirm_rename` → Conflict), `launch_target_stored_unapproved` (C.1's `launch` → read back equal, `approved == false`; `None` clears it), `removed_participant_keeps_binding` (`mark_participant_removed` at t: the row stays, `removed_participants_before(t + 30 days + 1)` lists it, `before = t` does not), `rebind_within_30_days_clears_tombstone` (removed at t; `restore_participant(id, "Journal", None)` → `removed_at_ms == None`, `approved_name == "Journal"`, and `name_key_owners(&name_keys("Journal"))` names it while `name_keys("Notes")` (its old name) names nothing, and `removed_participants_before` no longer lists it), `removed_participant_keys_include_retired` (two components, one retired before removal: `component_keys_ever` returns both, `components_of` only the active one), `purge_deletes_old_tombstones_with_components` (P removed at t, Q removed at t + 10 days: `purge_removed_participants(t + 1)` returns `[P]`; P and all its component rows are gone, Q is untouched), `component_lookup_through_reader` (a component inserted and committed through `write` is found by `component_by_key` on `store.reader()`; a retired one is not).
- [ ] **Steps 2–5:** run (fail), implement, run (pass), commit `04: participants, components, names, launch targets`.

### Task 3: manifests, bundles, topics, entries, listeners

**Files:** `src/catalogue.rs`, `tests/catalogue.rs`.

**Interfaces (produces):**
```rust
pub struct TopicRow { pub name: String, pub publisher: String, pub mode: Mode, pub active_version: Option<ContractVersion>, pub removed_at_ms: Option<i64>, pub examples: Option<Value> }
pub struct TopicVersionRow { pub topic: String, pub schema_version: ContractVersion, pub contract_hash: Hash, pub schema_hash: Hash, pub result_schema_hash: Option<Hash>,
    pub field_hashes: BTreeMap<String, Hash>, pub decl: Value, pub first_seen_ms: i64 }
pub enum VersionWrite { Inserted, Unchanged }
pub struct EntryRow { pub target: String, pub owner: String, pub active_version: Option<ContractVersion>, pub active_contract_hash: Option<Hash>, pub removed_at_ms: Option<i64>, pub examples: Option<Value> }
pub struct EntryContractRow { pub target: String, pub version: ContractVersion, pub seq: u32, pub contract: EntryContract, pub contract_hash: Hash, pub decl: Value, pub recorded_at_ms: i64 }
pub enum ContractWrite { Inserted, Unchanged, Narrowed }
pub struct ListenerRow { pub grantee: String, pub listener_id: String, pub code_hash: Hash, pub module_path: String, pub timeout_ms: Option<u64> /* any positive JSON integer (03) */, pub handlers: HandlerSet,
    pub loaded_version: Option<Hash>, pub load_error: Option<String> /* Some: load-failed */ }
pub struct SubscriptionRow { pub grantee: String, pub listener_id: String, pub topic: String, pub view: String, pub fields: Option<Vec<String>>, pub schema_versions: Vec<ContractVersion>, pub reason: Option<String> }
// WriteTx
fn put_manifest_version(&mut self, participant: &str, label: &str, content_hash: &Hash, manifest: &Value, bundle_hash: &Hash, at_ms: i64) -> Result<(), StoreError>;
fn put_bundle(&mut self, hash: &Hash, files: &BTreeMap<String, Vec<u8>>) -> Result<(), StoreError>;   // idempotent
fn release_bundle(&mut self, hash: &Hash) -> Result<bool, StoreError>;     // deletes only if bundle_referenced is false; true if deleted
fn upsert_topic(&mut self, t: &TopicRow) -> Result<(), StoreError>;        // Conflict if the stored mode differs (§5.4: mode is permanent)
fn put_topic_version(&mut self, v: &TopicVersionRow) -> Result<VersionWrite, StoreError>;
    // new (topic, version): Inserted. Existing with the same contract_hash: Unchanged. Existing with another contract_hash: Conflict,
    // even when schema_hash is equal (a view, policy, result schema or doc changed).
    // 07a maps this Conflict, and put_entry_contract's, to `schema-version-conflict` (B.4 -32025), never `immutable-version`
    // (that code is for a manifest label reused with another content hash, §5.4).
fn upsert_entry(&mut self, e: &EntryRow) -> Result<(), StoreError>;
fn put_entry_contract(&mut self, target: &str, contract: &EntryContract, decl: &Value, at_ms: i64) -> Result<ContractWrite, StoreError>;
    // compares with the latest contract of (target, contract.version) through EntryContract::change_from (03):
    // none yet → Inserted (seq 0); Same → Unchanged; Narrowing → Narrowed (appended, seq + 1); Changed → Conflict.
    // contract_hash is contract.contract_hash() (03); the store never computes a hash of its own.
fn replace_listeners(&mut self, grantee: &str, listeners: &[ListenerRow], subs: &[SubscriptionRow]) -> Result<(), StoreError>;
    // delete + insert for the grantee; each listener keeps its stored loaded_version, and keeps load_error only if code_hash is unchanged
fn mark_listener_loaded(&mut self, grantee: &str, listener_id: &str, version: &Hash) -> Result<(), StoreError>;  // loaded_version = version, load_error cleared
fn set_listener_load_error(&mut self, grantee: &str, listener_id: &str, error: Option<&str>) -> Result<(), StoreError>;  // Some: load-failed
// ReadTx
fn manifest_version(&self, participant: &str, label: &str) -> Result<Option<(Hash, Value, Hash)>, StoreError>;   // (content, manifest, bundle)
fn bundle(&self, hash: &Hash) -> Result<Option<BTreeMap<String, Vec<u8>>>, StoreError>;
fn bundle_referenced(&self, hash: &Hash) -> Result<bool, StoreError>;
    // true while any of these names it: a non-removed participant's active manifest version, an automation's active version,
    // or an automation version in state `proposed`. Superseded, declined and inactive versions are remembered by hash only (§5.4).
fn topic(&self, name: &str) -> Result<Option<TopicRow>, StoreError>;
fn topics(&self) -> Result<Vec<TopicRow>, StoreError>;
fn topics_of(&self, publisher: &str) -> Result<Vec<TopicRow>, StoreError>;
fn topic_version(&self, name: &str, v: ContractVersion) -> Result<Option<TopicVersionRow>, StoreError>;
fn topic_versions(&self, name: &str) -> Result<Vec<TopicVersionRow>, StoreError>;          // ascending
fn topic_highest_version(&self, name: &str) -> Result<Option<ContractVersion>, StoreError>;
fn entry(&self, target: &str) -> Result<Option<EntryRow>, StoreError>;
fn entries_of(&self, owner: &str) -> Result<Vec<EntryRow>, StoreError>;
fn entry_contract(&self, target: &str, version: ContractVersion) -> Result<Option<EntryContractRow>, StoreError>;   // the latest of that version
fn entry_contracts(&self, target: &str) -> Result<Vec<EntryContractRow>, StoreError>;                 // history: by version, then seq
fn entry_highest_version(&self, target: &str) -> Result<Option<ContractVersion>, StoreError>;
fn listeners(&self) -> Result<Vec<ListenerRow>, StoreError>;
fn listeners_of(&self, grantee: &str) -> Result<Vec<ListenerRow>, StoreError>;
fn has_loaded(&self, grantee: &str, listener_id: &str, version: &Hash) -> Result<bool, StoreError>;   // loaded_version == version: a failure now is a later load (§9.2)
fn subscriptions_to(&self, topic: &str) -> Result<Vec<SubscriptionRow>, StoreError>;
fn subscriptions_of(&self, grantee: &str) -> Result<Vec<SubscriptionRow>, StoreError>;
```
The rows are built from 03's types by the router: `TopicVersionRow` from `ValidatedTopic` (`contract_hash`, `schema.hash()`, `result_schema.map(hash)`, `field_hashes()`, the declaration plus `schema.export()`); entry rows from `ValidatedEntry` (`contract`, `contract_hash`). Tests build them from `bkbus_manifest::testing::participant_fixture("tasktray")` (dev-dependency `bkbus-manifest` with feature `testing`), so the hashes are real.

- [ ] **Step 1: tests:**
  - `topic_version_memory_survives_topic_removal` (put v1, set `active_version = None, removed_at_ms`; `topic_versions` still returns v1 and `topic_highest_version == Some(1)`);
  - `topic_mode_is_permanent` (`upsert_topic` with another mode → Conflict);
  - `topic_version_same_contract_is_unchanged`;
  - `topic_version_other_contract_same_schema_conflicts` (C.1 `task.created` v1, then the same v1 with the `summary` view widened by `createdAt`: the schema hash is equal, the contract hash differs → Conflict, and `topic_version` still returns the first row);
  - `entry_contract_narrowings_append` (C.1 `task.update` v1 with `maxPerHour` 60 → Inserted; 30 → Narrowed; `activates` stays false; `entry_contracts` returns seq 0 and 1, and `entry_contract(target, 1)` the 30 one);
  - `entry_contract_same_is_unchanged`;
  - `entry_contract_doc_change_conflicts` (same version, new `doc` → Conflict, history unchanged);
  - `entry_contract_widening_back_conflicts` (60 → 30 → 60: the third is Conflict);
  - `entry_contract_new_version_inserted` (v2 with another schema → Inserted at seq 0 of v2; v1's history kept);
  - `bundle_roundtrip`;
  - `shared_bundle_kept_until_last_reference` (participants A and B, both active with manifest versions whose `bundle_hash` is h; A installs a version with bundle h2 and the caller calls `release_bundle(h)` → `false`, `bundle(h)` present; B is removed with `mark_participant_removed`; `release_bundle(h)` → `true`, gone; `release_bundle(h2)` → `false` while A is active);
  - `proposed_automation_keeps_its_bundle` (an automation version in state `proposed` with bundle h3: `release_bundle(h3)` → `false`; after `set_automation_version_state(.., Declined)` → `true`);
  - `replace_listeners_is_total` (replace with one listener, then with none → `subscriptions_of` empty);
  - `listener_load_marker_is_per_version` (on `disk_store`: `mark_listener_loaded(g, l, h1)`; reopen; `has_loaded(g, l, h1)` true and `has_loaded(g, l, h2)` false; `replace_listeners` with code hash h2 → `has_loaded(.., h2)` false until `mark_listener_loaded(.., h2)`; `set_listener_load_error(Some("x"))` → load-failed, cleared by the next `mark_listener_loaded`).
- [ ] **Steps 2–5**, commit `04: manifests, bundles, topic and entry contracts, listeners`.

### Task 4: automations and proposals

**Files:** `src/automations.rs`, `tests/automations.rs`.

**Interfaces (produces):**
```rust
pub enum AutomationVersionState { Proposed, Approved, Declined, Superseded }
pub struct AutomationRow { pub id: String, pub name: String, pub enabled: bool, pub active_content_hash: Option<Hash>, pub hide_proposals: bool }
pub struct AutomationVersionRow { pub id: String, pub content_hash: Hash, pub manifest: Value, pub bundle_hash: Hash, pub state: AutomationVersionState,
    pub origin: Value, pub replaces_hash: Option<Hash>, pub proposed_at_ms: i64, pub decided_at_ms: Option<i64>, pub rows: Option<Value> }
pub enum ProposalState { Open, Approved, Declined, Superseded }    // Superseded: a pending group replaced by a newer proposal (07a)
pub struct ProposalRow { pub proposal_id: String, pub title: Option<String>, pub members: Vec<(String, Hash)>, pub origin: Value, pub created_at_ms: i64, pub state: ProposalState }
// WriteTx
fn upsert_automation(&mut self, a: &AutomationRow, at_ms: i64) -> Result<(), StoreError>;
fn delete_automation(&mut self, id: &str) -> Result<(), StoreError>;          // versions kept as Superseded for status; KV removed by the caller
fn put_automation_version(&mut self, v: &AutomationVersionRow) -> Result<(), StoreError>;   // proposing the same (id, hash) again: Conflict
fn set_automation_version_state(&mut self, id: &str, hash: &Hash, s: AutomationVersionState, rows: Option<&Value>, at_ms: i64) -> Result<(), StoreError>;
fn put_proposal(&mut self, p: &ProposalRow) -> Result<(), StoreError>;
fn set_proposal_state(&mut self, proposal_id: &str, state: ProposalState) -> Result<(), StoreError>;
fn supersede_proposal(&mut self, proposal_id: &str, at_ms: i64) -> Result<Vec<(String, Hash)>, StoreError>;
    // one transaction: the proposal becomes Superseded and each member version still Proposed becomes Superseded; returns those members
// ReadTx
fn automation(&self, id: &str) -> Result<Option<AutomationRow>, StoreError>;
fn automations(&self) -> Result<Vec<AutomationRow>, StoreError>;
fn automation_version(&self, id: &str, hash: &Hash) -> Result<Option<AutomationVersionRow>, StoreError>;
fn automation_versions(&self, id: &str) -> Result<Vec<AutomationVersionRow>, StoreError>;    // newest first
fn proposal(&self, proposal_id: &str) -> Result<Option<ProposalRow>, StoreError>;      // includes the stored origin (TestNode::proposal_origin reads it here)
fn open_proposals(&self) -> Result<Vec<ProposalRow>, StoreError>;                             // state Open, oldest first
```
- [ ] **Step 1: tests:** `declined_hash_can_be_reproposed_with_new_content` (declined h1; put h2 ok; put h1 again → Conflict), `versions_listed_newest_first`, `proposal_members_and_origin_roundtrip`, `open_proposals_excludes_decided`, `superseded_group_leaves_open_list` (a two-member proposal; `supersede_proposal` → both member versions `Superseded`, the proposal `Superseded` and absent from `open_proposals`; a member already `Approved` stays `Approved`; `bundle_referenced` of a superseded member's bundle is false).
- [ ] **Steps 2–5**, commit `04: automations and proposals`.

### Task 5: grants, requests, declines

**Files:** `src/grants.rs`, `tests/grants.rs`.

**Interfaces (produces):**
```rust
pub struct GrantRow { pub grant_id: String, pub grant: bkbus_proto::Grant, pub approved_contract_hash: Option<Hash>,
    pub suspended_reason: Option<String>, pub suspended_until_ms: Option<i64>, pub expires_at_ms: Option<i64> }
impl RequestState { pub fn is_open(self) -> bool /* Pending | WaitingObject | Forbidden | Review: the one predicate for an occupied pending slot (spec-gaps #74) */; }
pub enum RequestState { Pending, WaitingObject, Forbidden, Approved, Declined, Deferred /* over the pending cap, not listed, promoted as slots open (spec-gaps #74) */, Review /* its grant is suspended and awaits the owner: an open slot, listed as SuspendedForReview or Incompatible */ }   // Declined: the owner's disposition, kept with the 30-day decline memory
pub struct GrantRevisionRow { pub grant_id: String, pub revision: u32, pub grant: bkbus_proto::Grant, pub approved_contract_hash: Option<Hash>,
    pub expires_at_ms: Option<i64>, pub written_at_ms: i64 }
pub struct RequestRow { pub grantee: String, pub req_key: String, pub request: Value /* Request or subscription-shaped Pending */,
    pub object: Option<String>, pub state: RequestState, pub reason: Option<String> /* state reason */,
    pub submitted_reason: Option<String> /* the grantee's §11.3 reason; the consent row and the grant take it from here */ }
// WriteTx
fn put_grant(&mut self, g: &GrantRow, at_ms: i64) -> Result<(), StoreError>;
    // replaces the row for (grantee, capability, object, view) and appends (grant_id, revision) to grant_revisions with the contract hash
    // and expiry; a revision number already recorded for that grant_id is a Conflict (a carry-over or re-approval is always revision + 1)
fn suspend_grant(&mut self, grant_id: &str, reason: &str, until_ms: Option<i64>) -> Result<(), StoreError>;
fn suspend_grants_on_object(&mut self, object: &str, reason: &str, until_ms: Option<i64>) -> Result<Vec<String>, StoreError>; // returns ids
fn delete_grant(&mut self, grant_id: &str) -> Result<(), StoreError>;
fn delete_grants_of(&mut self, grantee: &str) -> Result<Vec<String>, StoreError>;
fn put_request(&mut self, r: &RequestRow, at_ms: i64) -> Result<(), StoreError>;
fn set_request_state(&mut self, grantee: &str, req_key: &str, state: RequestState, reason: Option<&str>, at_ms: i64) -> Result<(), StoreError>;
fn delete_request(&mut self, grantee: &str, req_key: &str) -> Result<(), StoreError>;
fn record_request_decline(&mut self, grantee: &str, req_key: &str, at_ms: i64) -> Result<(), StoreError>;
fn prune_request_declines(&mut self, before_ms: i64) -> Result<Vec<(String, String)>, StoreError>;   // the (grantee, req_key) of each decline it deleted, so Tick re-resolves the surviving requests in the same transaction
// ReadTx
fn grant(&self, grantee: &str, capability: &str, object: &str, view: &str) -> Result<Option<GrantRow>, StoreError>;
fn grant_by_id(&self, grant_id: &str) -> Result<Option<GrantRow>, StoreError>;
fn grant_revisions(&self, grant_id: &str) -> Result<Vec<GrantRevisionRow>, StoreError>;   // ascending; kept after the grant is deleted (audit)
fn grants_of(&self, grantee: &str) -> Result<Vec<GrantRow>, StoreError>;
fn grants_on(&self, object: &str) -> Result<Vec<GrantRow>, StoreError>;
fn all_grants(&self) -> Result<Vec<GrantRow>, StoreError>;
fn grants_expired(&self, now_ms: i64) -> Result<Vec<GrantRow>, StoreError>;      // expires_at_ms <= now_ms (07a's expiry timer revokes them)
fn next_grant_expiry(&self) -> Result<Option<i64>, StoreError>;
fn requests_of(&self, grantee: &str) -> Result<Vec<RequestRow>, StoreError>;
fn requests_naming(&self, object: &str) -> Result<Vec<RequestRow>, StoreError>;  // every grantee; states pending, waiting-object, forbidden, deferred, declined (never approved or review)
fn request_declined_since(&self, grantee: &str, req_key: &str, since_ms: i64) -> Result<bool, StoreError>;
```
`req_key` and `object` are computed by the router (07a, `request_key`), never here. `approved_contract_hash` is the `contract_hash` of the topic version or entry contract the owner saw (00, contract "Contracts and versions"); 07a's `consent::contract_check` may take an equal hash as "covered" at once and otherwise runs the §6.5 or §10.1 comparison on the grant record.

- [ ] **Step 1: tests:** `one_grant_per_grantee_capability_object_view` (put twice with revision 1 then 2; `grant(..).grant.revision == 2`), `grant_revisions_keep_contract_and_expiry` (revision 1 with contract hash h1 and no expiry, revision 2 (a carry-over) with h2 and expiry t: `grant_revisions` returns both with their own hash and expiry; putting revision 2 again → Conflict; after `delete_grant` the revisions remain), `grant_keeps_approved_contract_hash` (a wake grant with the C.1 `task.update` contract hash and an observe grant with the `task.created` contract hash read back equal; a notify grant has `None`), `expired_grants_found_by_time` (three grants expiring at t, t + 1 and never: `grants_expired(t)` returns one, `next_grant_expiry()` is t), `suspend_on_object_returns_ids_and_flags`, `delete_grants_of_removes_only_that_grantee`, `requests_naming_finds_other_grantees` (grantees A and B each hold an open request naming `p/e`, one `waiting-object` and one `forbidden`, and A also has an approved one and one naming another object → `requests_naming("p/e")` returns exactly the two open ones), `decline_memory_30_days`, `declined_disposition_kept` (`set_request_state(.., Declined)` plus `record_request_decline`: `requests_of` shows it `Declined`, `requests_naming` lists it, `request_declined_since(t - 30 days)` is true); `requests_naming_states` (one request on the object in each state: `requests_naming` returns the `pending`, `waiting-object`, `forbidden`, `deferred` and `declined` ones and never `approved` or `review`).
- [ ] **Steps 2–5**, commit `04: grants and requests`.

### Task 6: KV

**Files:** `src/kv.rs`, `tests/kv.rs`.

**Interfaces (produces):**
```rust
pub enum KvWrite { Written, QuotaExceeded }
// WriteTx
fn kv_set(&mut self, ns: &str, key: &str, value_json: &str, quota: u64) -> Result<KvWrite, StoreError>;   // size = key bytes + value bytes (§9.4)
fn kv_delete(&mut self, ns: &str, key: &str) -> Result<(), StoreError>;
fn kv_cas(&mut self, ns: &str, key: &str, expected: Option<&str>, next_json: &str, quota: u64) -> Result<Option<KvWrite>, StoreError>; // None = mismatch; compare by canonical text
fn kv_drop_namespace(&mut self, ns: &str) -> Result<(), StoreError>;
// ReadTx
fn kv_get(&self, ns: &str, key: &str) -> Result<Option<String>, StoreError>;
fn kv_list(&self, ns: &str, prefix: Option<&str>, after: Option<&str>, limit: u32) -> Result<Vec<String>, StoreError>;  // UTF-8 byte order
fn kv_usage(&self, ns: &str) -> Result<u64, StoreError>;
```
Values arrive already canonicalized by the router, so CAS compares canonical text byte for byte. SQLite's default `BINARY` collation sorts in UTF-8 byte order.
- [ ] **Step 1: tests:** `quota_counts_key_plus_value_bytes` (quota 20: key `"ab"`, value `"\"0123456789abcdef\""` (18 bytes) → Written, total 20; another 1-byte key with value `1` → QuotaExceeded), `overwrite_recounts_size` (replacing a value with a shorter one frees bytes), `cas_absent_creates_only_if_missing`, `cas_mismatch_returns_none`, `list_byte_order_with_prefix_and_cursor` (keys `"a"`, `"B"`, `"é"`, `"aa"` → `["B", "a", "aa", "é"]`; `after = "a"` gives `["aa", "é"]`), `values_are_sealed`.
- [ ] **Steps 2–5**, commit `04: KV`.

### Task 7: wake keys and the wake journal

00's contract "Wake keys and the wake journal" is normative; this task is its storage half. 09 calls these methods from inside the actor (`RouterCtx.tx`). Two tables, kept apart: `wake_keys` says which wake holds a key now; `wake_journal` has one row per accepted wake, keyed or keyless, and every state change names the `wake_id` and goes there. So a wake whose key row was replaced (a default key with a new payload) still records its own delivery and final outcome.

**Files:** `src/wake_keys.rs`, `tests/wake_keys.rs`.

**Interfaces (produces):**
```rust
pub const DAY_MS: i64 = 86_400_000;                                          // the key lifetime (§10.2)
pub enum WakeFinalKind { Acked, AckedError, AckTimeout, HoldExpired, ContractChanged, Revoked, ConnectionLost, LostInRestart, NotRunning }
    // 00's WakeFinal without its data; as_str(): snake case ("acked", "acked_error", …, "lost_in_restart"), the stored form
pub struct WakeScope { pub waker: String, pub target: String }              // (waker grantee string, "<participant>/<entry>")
pub enum KeyName { Explicit(String), Default { cause_id: String, listener_id: String, ordinal: u32 } }   // separate columns: no explicit key is reserved
pub struct WakeKeyRow { pub scope: WakeScope, pub key: KeyName, pub wake_id: String, pub payload_hash: Hash, pub accepted_at_ms: i64 }
pub enum JournalState { Accepted, Held, Delivered, Final(WakeFinalKind) }
pub struct JournalRow { pub wake_id: String, pub scope_key: Option<(WakeScope, KeyName)> /* None: keyless */, pub state: JournalState,
    pub ever_delivered: bool, pub accepted_at_ms: i64 }
// WriteTx: keys
fn put_wake_key(&mut self, scope: &WakeScope, key: &KeyName, wake_id: &str, payload_hash: &Hash, now_ms: i64) -> Result<(), StoreError>;
    // inserts (released 0, accepted_at_ms = now_ms), replacing any row of the same (scope, key), released or not:
    // the router has already decided it may (09)
fn release_wake_key(&mut self, scope: &WakeScope, key: &KeyName, wake_id: &str) -> Result<bool, StoreError>;
    // sets released; false and no change unless the row exists, is unreleased and still names wake_id
fn prune_wake_keys(&mut self, before_ms: i64) -> Result<u32, StoreError>;
    // deletes rows with accepted_at_ms <= before_ms, released or not. 09 calls it with now_ms - DAY_MS, so a row exactly
    // 24 h old is deleted, the same rule wake_key applies
// WriteTx: journal
fn journal_accept(&mut self, wake_id: &str, scope_key: Option<(&WakeScope, &KeyName)>, state: JournalState, now_ms: i64) -> Result<(), StoreError>;
    // inserts the wake's row; state Accepted, Held or Delivered (Delivered sets ever_delivered). Final, or a wake_id already
    // in the journal: Conflict
fn journal_set(&mut self, wake_id: &str, state: JournalState) -> Result<bool, StoreError>;
    // moves an open row to Accepted, Held or Delivered (Delivered sets ever_delivered; nothing clears it). false and no change
    // if the row is absent or final. Final: Conflict (finals go through journal_final)
fn journal_final(&mut self, wake_id: &str, kind: WakeFinalKind, ever_delivered: bool) -> Result<bool, StoreError>;
    // state Final(kind); ever_delivered becomes the stored flag OR the argument. false and no change if the row is absent or
    // already final, so each wake is finaled once. Never touches wake_keys: 09 releases the key itself when its policy says so
fn reconcile_wakes_at_start(&mut self) -> Result<Vec<JournalRow /* before the change */>, StoreError>;
    // every open row (Accepted, Held, Delivered), keyless ones included, becomes Final(LostInRestart). For a row that was
    // never delivered (ever_delivered false), its key is released if the key row still names this wake_id; a delivered one keeps
    // its key (the wake may have arrived, §10.2). Returns the changed rows as they were. Final rows are untouched.
    // Needs no earlier shutdown call. 09 reports each returned row once through on_wake_final and sets its trace node's outcome
    // with trace_set_outcome (Task 10); this method writes no trace
fn prune_journal(&mut self, before_ms: i64) -> Result<u32, StoreError>;
    // deletes final rows with accepted_at_ms <= before_ms; open rows stay until they are finaled
// ReadTx
fn wake_key(&self, scope: &WakeScope, key: &KeyName, now_ms: i64) -> Result<Option<WakeKeyRow>, StoreError>;
    // the live row: unreleased and now_ms < accepted_at_ms + DAY_MS; otherwise None
fn journal_row(&self, wake_id: &str) -> Result<Option<JournalRow>, StoreError>;
```
`WakeFinalKind` lives in `bkbus-store` (00 names it in `journal_final`), so the store needs no `bkbus-core` type; 09 maps `WakeFinal` to it. It is stored as its snake-case `as_str()`, the same strings `finish_action_wake` writes to `action_wakes.final`; the error text of `AckedError` is not journaled (07c keeps it in `action_wakes`).

- [ ] **Step 1: tests** (each on `open_in_memory` unless named otherwise; `t` is any fixed time):
  - `explicit_and_default_keys_never_collide` (in one scope, `Explicit("~e1/l/0")` and `Default { "e1", "l", 0 }` are two rows with their own wake IDs; an explicit key starting with `~` is ordinary);
  - `scope_is_waker_and_target` (the same key under another waker or another target is absent);
  - `old_release_after_replacement_leaves_new_row` (put `k` → w1; put `k` again → w2, as a default key with a new payload does; `release_wake_key(k, "w1")` → `false`, `wake_key` returns w2; `release_wake_key(k, "w2")` → `true`, `wake_key` → `None`; a second `release_wake_key(k, "w2")` → `false`; `put_wake_key(k, "w3")` over the released row → `wake_key` returns w3);
  - `replaced_key_old_wake_delivered_and_finaled` (put `k` → w1 and `journal_accept(w1, Some(k), Held)`; put `k` → w2 and `journal_accept(w2, Some(k), Accepted)`; `journal_set(w1, Delivered)` → `true`; `journal_final(w1, Acked, false)` → `true`; `journal_row(w1)` is `Final(Acked)` with `ever_delivered` true; `wake_key(k)` still returns w2 and `journal_row(w2)` is still `Accepted`; a second `journal_final(w1, AckTimeout, true)` → `false`, `journal_set(w1, Held)` → `false`, both leave the row unchanged);
  - `journal_refuses_duplicates_and_final_states` (`journal_accept` of an existing wake ID → Conflict; `journal_accept(.., Final(Acked), ..)` → Conflict; `journal_set(w, Final(Acked))` → Conflict; `journal_set` and `journal_final` on an unknown ID → `false`);
  - `reconcile_wakes_after_reopen_without_shutdown` (on `disk_store(tempdir)`: keyed wakes w1 `Accepted`, w2 `Held`, w3 `Delivered`, w4 finaled `acked`, w6 moved `Delivered` then `Held` (re-offer pending), each with its own key; keyless w5 `Held`; drop the `Store` with no other call; `Store::open` the same path; `reconcile_wakes_at_start()` returns exactly w1 (`Accepted`), w2 (`Held`), w3 (`Delivered`), w5 (`Held`, `scope_key` `None`) and w6 (`Held`, `ever_delivered` true), in any order; all five are now `Final(LostInRestart)`; the keys of w1 and w2 are released (`wake_key` → `None`), those of w3 and w6 are kept; w4 and its key are unchanged; a second call returns nothing);
  - `replaced_key_then_crash_reconciles_both_wakes` (on `disk_store(tempdir)`: put `k` → w1, journal `Held`; put `k` → w2, journal `Accepted`, then `journal_set(w2, Delivered)`; drop and reopen; `reconcile_wakes_at_start()` returns w1 (`Held`) and w2 (`Delivered`); both are `Final(LostInRestart)`; `wake_key(k)` still returns w2, unreleased: w1's release named w1, and w2 was delivered);
  - `keyless_wake_reconciled` (on `disk_store(tempdir)`: `journal_accept(w, None, Accepted)`; drop and reopen; `reconcile_wakes_at_start()` returns one row with `scope_key` `None` and state `Accepted`; `journal_row(w)` is `Final(LostInRestart)`, `ever_delivered` false; no `wake_keys` row exists or is created);
  - `key_expiry_boundary_agrees_with_prune` (put `k` at `t`; `wake_key(k, t + DAY_MS - 1)` is `Some`, `wake_key(k, t + DAY_MS)` is `None`; at that same `now = t + DAY_MS`, `prune_wake_keys(now - DAY_MS)` returns 1 and the row is gone; a second key put at `t + 1` survives that prune and is still live at `now`);
  - `prune_journal_keeps_open_rows` (w1 finaled and w2 `Held`, both accepted at `t`; `prune_journal(t)` returns 1: w1 is gone, w2 stays; `prune_journal(t - 1)` deletes nothing).
- [ ] **Steps 2–5**, commit `04: wake keys and the wake journal`.

### Task 8: inbox, action records, pending actions, executions

00's contract "Action delivery" is normative; 07c calls these methods. The poster of a notification (hosted listener and code hash, or component key) is one typed value, `Poster`, stored in typed columns; it is also the only recipient of the action (§10.4).

**Files:** `src/notifications.rs`, `tests/notifications.rs`.

**Interfaces (produces):**
```rust
pub enum Poster { Hosted { listener_id: String, code_hash: Hash }, Component { component_key: Vec<u8> } }   // the notifier is its own field
pub enum InboxState { Shown, Acted, Dismissed, Stale, FailedAction, OutcomeUnknown }   // Stale: a delivery check failed at activation (07c)
pub struct InboxRow { pub notification_id: String, pub notifier: String, pub content: Value /* {title, body?, actions, data?} */,
    pub trace: Value, pub posted_at_ms: i64, pub expires_at_ms: i64, pub state: InboxState, pub failure: Option<String> }
pub struct ActionRecordRow { pub notification_id: String, pub notifier: String, pub poster: Poster,
    pub context: Value /* {"traceNodeId", "trace": the notification node's TraceContext} */, pub action_ids: Vec<String>, pub posted_at_ms: i64, pub expires_at_ms: i64 }
pub enum PendingState { Waiting, Delivered, Running, Done, Failed, Unknown }
    // component: Waiting (no current attempt) or Delivered (attempt_id and conn_id set); hosted: Waiting, Running, then Done, Failed or Unknown
pub struct PendingActionRow { pub notification_id: String, pub action_id: String, pub notifier: String, pub trace_node_id: String, pub trace: Value,
    pub poster: Poster, pub data: Option<Value>, pub state: PendingState, pub attempt_id: Option<String>, pub conn_id: Option<u64>, pub attempts: u32,
    pub execution_id: Option<String>, pub hold_until_ms: Option<i64> /* primary hold boundary (07c); None: no hold */,
    pub created_at_ms: i64, pub expires_at_ms: i64, pub updated_at_ms: i64 }
pub enum ExecutionState { Pending, Running, Succeeded, Failed, Unknown }
    // Pending: created at activation, not yet running (runs 0); Running: a run started; the other three end a run
pub struct ActionExecutionRow { pub execution_id: String, pub notification_id: String, pub action_id: String, pub grantee: String,
    pub listener_id: String, pub code_hash: Hash, pub runs: u32, pub state: ExecutionState, pub handler_outcome: Option<OutcomeKind>,
    pub code: Option<String>, pub handler_ended_at_ms: Option<i64>, pub started_at_ms: i64, pub ended_at_ms: Option<i64> }
pub struct ActionWakeRow { pub execution_id: String, pub ordinal: u32, pub key: KeyName, pub target: String, pub payload: Value,
    pub wake_id: String, pub run: u32, pub delivered: bool, pub final_kind: Option<String>, pub error_text: Option<String> }
pub struct ActionReconcile { pub resume: Vec<PendingActionRow>, pub unknown: Vec<PendingActionRow> }
// WriteTx: inbox and records
fn put_inbox(&mut self, n: &InboxRow, cap: u32) -> Result<(), StoreError>;                 // evicts oldest beyond cap (1 000)
fn set_inbox_state(&mut self, id: &str, state: InboxState, failure: Option<&str>) -> Result<(), StoreError>;
fn put_action_record(&mut self, r: &ActionRecordRow, per_notifier_cap: u32, total_cap: u32) -> Result<Vec<String>, StoreError>; // 50 / 1 000; returns evicted ids
fn consume_action_record(&mut self, id: &str, action_id: &str, now_ms: i64) -> Result<Option<ActionRecordRow>, StoreError>; // None if consumed, expired or action unknown
// WriteTx: pending actions (one per notification)
fn put_pending_action(&mut self, p: &PendingActionRow, at_ms: i64) -> Result<(), StoreError>;    // same transaction as consume_action_record (§10.4);
    // stores p.hold_until_ms as given (07c computes it); read back through pending_action / pending_actions / pending_actions_for_key
fn mark_action_delivered(&mut self, id: &str, attempt_id: &str, conn_id: u64, at_ms: i64) -> Result<(), StoreError>;
    // component, from Waiting: state Delivered with attempt_id and conn_id, attempts + 1, hold_until_ms cleared (the hold ends with the
    // first delivered attempt, 00 "Action delivery"), updated_at_ms = at_ms; Conflict from any other state
fn ack_pending_action(&mut self, id: &str, attempt_id: &str, conn_id: u64, at_ms: i64) -> Result<bool, StoreError>;
    // true only when the row is Delivered and both attempt_id and conn_id match the current delivery: state Done, updated_at_ms = at_ms;
    // otherwise false and no change. The 5 s deadline and record expiry are checked by 07c in the ack turn, before this call
fn withdraw_action_delivery(&mut self, id: &str, attempt_id: &str, at_ms: i64) -> Result<bool, StoreError>;
    // 5 s timeout or lost connection: back to Waiting (attempt and conn cleared) if attempt_id matches; false otherwise
fn set_pending_action_state(&mut self, id: &str, state: PendingState, execution_id: Option<&str>, at_ms: i64) -> Result<(), StoreError>;
fn delete_pending_action(&mut self, id: &str) -> Result<(), StoreError>;
// WriteTx: executions (hosted actions)
fn start_action_execution(&mut self, e: &ActionExecutionRow) -> Result<(), StoreError>;
    // at activation, in the turn that consumes the record: inserts the row with state Pending, runs 0, no outcome; Conflict if the ID exists
fn run_action_execution(&mut self, execution_id: &str, at_ms: i64) -> Result<u32, StoreError>;
    // a run starts: from Pending (the first run) or from Succeeded, Failed or Unknown (an owner rerun, same execution_id) → Running,
    // runs + 1, started_at_ms = at_ms, outcome, code, handler_ended_at_ms and ended_at_ms cleared; returns runs. Conflict from Running;
    // NotFound if absent
fn record_action_handler_end(&mut self, execution_id: &str, outcome: Option<OutcomeKind>, code: Option<&str>, at_ms: i64) -> Result<(), StoreError>;
    // the run's handler ended while the execution stays Running (its wakes are not all final yet): sets handler_outcome, code and
    // handler_ended_at_ms = at_ms. outcome is None for an end that stores no OutcomeKind (00: Expired; code names the class).
    // Conflict unless Running or if the handler end is already recorded for this run; NotFound if absent
fn record_action_wake(&mut self, w: &ActionWakeRow) -> Result<(), StoreError>;
    // before the wakeId reaches the handler; inserts with w.delivered as given (07c passes the acceptance's delivered_now, so a wake
    // delivered in its acceptance turn is never stored as undelivered); replaces (execution_id, ordinal). 07c calls it only for a new
    // wake (a repeat records no intent), so a wake_id is in at most one row: a wake_id already stored under another
    // (execution_id, ordinal) is a Conflict (never a silent REPLACE of that row)
fn mark_action_wake_delivered(&mut self, wake_id: &str) -> Result<bool, StoreError>;      // false if no row has that wake_id
fn finish_action_wake(&mut self, wake_id: &str, final_kind: &str, error_text: Option<&str>) -> Result<bool, StoreError>;   // false if absent or final
fn end_action_execution(&mut self, execution_id: &str, state: ExecutionState, outcome: Option<OutcomeKind>, code: Option<&str>, at_ms: i64) -> Result<(), StoreError>;
    // state Succeeded, Failed or Unknown (others: Conflict). outcome and code are what on_action_ended carried: 07c maps 00's
    // EndClass to the stored OutcomeKind and passes the classified error code; never error text. Works whether or not
    // record_action_handler_end was called for the run
// WriteTx: discards, expiry, restart
fn discard_actions_of_notifier(&mut self, notifier: &str) -> Result<Vec<String>, StoreError>;      // revoked notify: records and pending actions
fn discard_actions_of_component_key(&mut self, key_spki: &[u8]) -> Result<Vec<String>, StoreError>; // retired key (§10.4)
fn discard_action_records_of_version(&mut self, automation: &str, code_hash: &Hash) -> Result<Vec<String>, StoreError>;
    // activation of a new version (§9.6): the unconsumed records of notifier `owner/<automation>` posted by that code hash, and their
    // Waiting pending actions; other versions' records stay
fn expire_notifications(&mut self, now_ms: i64) -> Result<Vec<String>, StoreError>;
    // inbox rows and records past expiry, and the pending actions whose record expired (their action ends, §10.4); returns the notification ids
fn reconcile_actions_at_start(&mut self) -> Result<ActionReconcile, StoreError>;
    // Delivered → Waiting with attempt_id and conn_id cleared (connections died with the process) and returned in `resume`, with every
    // other Waiting row (a hosted one keeps its Pending execution; hold_until_ms is kept unchanged: 07c fails a passed hold at start);
    // Running → Unknown, its execution Unknown, its inbox row OutcomeUnknown, returned in `unknown`. No shutdown call needed.
// ReadTx
fn inbox(&self, limit: u32) -> Result<Vec<InboxRow>, StoreError>;
fn inbox_entry(&self, id: &str) -> Result<Option<InboxRow>, StoreError>;
fn action_record(&self, id: &str) -> Result<Option<ActionRecordRow>, StoreError>;
fn pending_action(&self, id: &str) -> Result<Option<PendingActionRow>, StoreError>;
fn pending_actions(&self) -> Result<Vec<PendingActionRow>, StoreError>;
fn pending_actions_for_key(&self, key_spki: &[u8]) -> Result<Vec<PendingActionRow>, StoreError>;
fn action_execution(&self, execution_id: &str) -> Result<Option<(ActionExecutionRow, Vec<ActionWakeRow>)>, StoreError>;
fn action_wake_by_wake_id(&self, wake_id: &str) -> Result<Option<ActionWakeRow>, StoreError>;   // at most one row (unique wake_id)
```
This task creates `src/outcomes.rs` holding only `OutcomeKind` (Task 9), because `ActionExecutionRow` uses it; Task 9 adds the rest of that file. `OutcomeKind` is the stored Appendix E outcome; the router's classification of an invocation end is `EndClass` in `bkbus-core` (00), which never reaches the store.

- [ ] **Step 1: tests:**
  - `action_record_consumed_once` (two `consume_action_record` calls: first Some, second None);
  - `consume_refuses_expired_and_unknown_action`;
  - `consume_and_pending_roll_back_together` (in one `write`: consume, `put_pending_action`, then return `Err` → the record is unconsumed and no pending row exists);
  - `per_notifier_cap_evicts_oldest` (51 records for one notifier → the first is gone and returned);
  - `inbox_cap_evicts_oldest`;
  - `inbox_content_and_failure_sealed` (`XorSealer` sees `inbox`; raw bytes differ);
  - `inbox_states_roundtrip` (`set_inbox_state` to each of `Shown`, `Acted`, `Dismissed`, `Stale`, `FailedAction` with a failure text, and `OutcomeUnknown`; `inbox_entry` reads each back, the failure only with `FailedAction`);
  - `record_keeps_poster_and_context` (a `Poster::Hosted { listener_id, code_hash }` record and a `Poster::Component { component_key }` record read back with their `Poster` and `context` equal; the pending action created from each copies the poster);
  - `component_delivery_bound_to_attempt_and_connection` (a `Component` pending action, `Waiting`, created at t0 with `hold_until_ms: Some(t0 + 60_000)`, which `pending_action` reads back; `mark_action_delivered(id, "a1", 7, t1)` → `Delivered`, attempts 1, `updated_at_ms == t1`, `hold_until_ms == None`; a second `mark_action_delivered` → Conflict; `ack_pending_action(id, "a0", 7, t2)` → `false`; `ack_pending_action(id, "a1", 8, t2)` (right attempt, other connection) → `false`, still `Delivered` with `updated_at_ms == t1`; `withdraw_action_delivery(id, "a1", t3)` → `Waiting`, attempt and conn cleared; `ack_pending_action(id, "a1", 7, t3)` on the `Waiting` row → `false`; `mark_action_delivered(id, "a2", 8, t4)`, `ack_pending_action(id, "a2", 8, t5)` → `true`, `Done`, `updated_at_ms == t5`);
  - `execution_pending_until_run` (`start_action_execution` → `Pending`, runs 0, no outcome; a second `start_action_execution` with the same ID → Conflict; `run_action_execution(id, t1)` → 1, `Running`; again while `Running` → Conflict; `end_action_execution(id, Failed, Some(Error), Some("not-running"), t2)` stores the outcome and code; `end_action_execution(id, Pending, ..)` → Conflict; `run_action_execution` on an unknown ID → NotFound);
  - `handler_end_recorded_while_running` (start and run an execution; `record_action_handler_end(id, Some(Ok), None, t2)` → state still `Running`, `handler_outcome == Some(Ok)`, `handler_ended_at_ms == Some(t2)`; a second call → Conflict; `end_action_execution(id, Succeeded, Some(Ok), None, t3)` ends it; on a `Pending` execution → Conflict; `run_action_execution` again (a rerun) clears `handler_ended_at_ms`; `record_action_handler_end(id, None, Some("expired"), t4)` stores no outcome and the code);
  - `execution_records_wake_intent` (start and run an execution; `record_action_wake` ordinal 0 with a default key, a payload and `delivered: false`, ordinal 1 with an explicit key and `delivered: true`; `mark_action_wake_delivered` on the first and `finish_action_wake` with `acked_error` and text "conflict"; a second `finish_action_wake` → `false`; `action_execution` returns both rows with their keys, targets, payloads and `delivered` true; `action_wake_by_wake_id` finds each; the payload and error text are sealed; `record_action_wake` at ordinal 2 with ordinal 0's `wake_id` → Conflict, and ordinal 0's row is unchanged);
  - `action_wake_delivered_flag_persists` (on `disk_store(tempdir)`: `record_action_wake` w1 with `delivered: true` (delivered in its acceptance turn) and w2 with `delivered: false`, no `mark_action_wake_delivered` call; drop and reopen; `action_wake_by_wake_id` gives w1 `delivered` true and w2 false);
  - `rerun_reuses_execution_id` (after run 1 ends `Succeeded` with one recorded wake, `run_action_execution` with the same ID returns 2, state `Running`, outcome and code cleared; the wake of run 1 is still there);
  - `retired_key_discards_its_actions` (records and pending actions of key K go, those of key L stay);
  - `old_version_records_discarded_at_activation` (automation `a` has records posted by code hash h1 and h2: `discard_action_records_of_version("a", &h1)` returns and removes only h1's; another automation's records with h1 stay);
  - `revoked_notify_discards_records_and_pending`;
  - `reconcile_actions_after_reopen_without_shutdown` (on `disk_store(tempdir)`: one `Delivered` component action, one `Waiting` component action with `hold_until_ms: Some(h)`, one `Waiting` hosted action with a `Pending` execution, one `Running` hosted action with its `Running` execution; drop and reopen; `reconcile_actions_at_start` puts the first three in `resume` (the first now `Waiting` with `attempt_id` and `conn_id` `None`; the second still with `hold_until_ms == Some(h)`; the third's execution still `Pending`), the fourth in `unknown`, with its execution `Unknown` and its inbox row `OutcomeUnknown`).
- [ ] **Steps 2–5**, commit `04: inbox, action records, pending actions, executions`.

### Task 9: rolling windows, breaker, outcomes

**Files:** `src/windows.rs`, `src/outcomes.rs` (created in Task 8), `tests/windows.rs`, `tests/outcomes.rs`.

**Interfaces (produces):**
```rust
// WriteTx: rolling windows (§13.7; wall-clock ms, gap #18)
fn window_add(&mut self, bucket: &str, weight: u64, now_ms: i64) -> Result<(), StoreError>;   // weight 1 for counts, bytes for byte budgets;
    // in the same transaction raises meta `window_clock_ms` to max(stored, now_ms): the persisted WindowClock high-water mark
fn window_prune(&mut self, before_ms: i64) -> Result<u32, StoreError>;                       // at_ms <= before_ms
// ReadTx
fn window_clock_ms(&self) -> Result<Option<i64>, StoreError>;                                // the high-water mark; 07a's WindowClock reads it at start
// Bucket names are the caller's. Known so far: `register:<p>` and `proposals` (weight 1), `register-bytes:<p>` and `proposal-bytes`
// (weight = submitted bytes, 64 MiB/h each, 07a), `notify:<grantee>` (07c), `wake:<target>` and `wake:<target>|<waker>` (09).
fn window_sum(&self, bucket: &str, since_ms: i64) -> Result<u64, StoreError>;                // sum of weights with at_ms > since_ms, future-dated rows included
fn window_oldest(&self, bucket: &str, since_ms: i64) -> Result<Option<i64>, StoreError>;     // oldest at_ms > since_ms
fn window_free_at(&self, bucket: &str, since_ms: i64, need: u64) -> Result<Option<i64>, StoreError>;
    // the at_ms of the event (oldest first, at_ms > since_ms, ties in insertion order) at which the cumulative weight reaches
    // `need`: once that event has left the window, at least `need` units have left it. need = 1 gives window_oldest; None when the
    // window holds less than `need`. The caller is 07a's RollingWindow (00 "Time"): for each refusing window
    // need = sum + weight - limit, and retryAfterMs is the latest free_at + 3_600_000 - now_ms over those windows.

pub enum OutcomeKind { Ok, Error, Trap, Timeout, RefusedDownstream }
    // the stored Appendix E outcome strings. The router classifies an invocation end as bkbus-core's EndClass (00);
    // 07b and 07c map an EndClass to an OutcomeKind (or record nothing, e.g. Expired) before calling the store
pub struct OutcomeCounts { pub total: u64, pub last24h: u64, pub since_approval: u64 }
pub struct BreakerRow { pub grantee: String, pub listener_id: String, pub streak: u32, pub trips: u32, pub cooldown_until_ms: Option<i64>, pub owner_hold: bool }
// WriteTx
pub struct OutcomeRow { pub at_ms: i64, pub kind: OutcomeKind, pub code: Option<String>, pub delivery_id: Option<String> }
fn add_outcome(&mut self, grantee: &str, listener_id: &str, at_ms: i64, kind: OutcomeKind, code: Option<&str>, delivery_id: Option<&str>, keep_last: u32) -> Result<(), StoreError>;
    // one call updates the recent list (trimmed to keep_last = 50 per listener), outcome_counters (total, since_approval) and
    // outcome_minutes (+1 on minute at_ms / 60_000).
    // delivery_id: the dispatch delivery ID (07b) or the action execution ID (07c). The refused_downstream counts are the
    // RefusedDownstream kind's counters: outcome_counts(.., RefusedDownstream, ..)
fn reset_outcomes_since_approval(&mut self, grantee: &str) -> Result<(), StoreError>;          // 07a calls it when a new automation version is approved
fn prune_outcome_minutes(&mut self, before_ms: i64) -> Result<u32, StoreError>;
    // deletes buckets whose minute end ((minute + 1) * 60_000) <= before_ms; called with now_ms - 86_400_000, the same rule last24h uses
fn put_breaker(&mut self, b: &BreakerRow) -> Result<(), StoreError>;
fn delete_breaker(&mut self, grantee: &str, listener_id: &str) -> Result<(), StoreError>;
// ReadTx
fn recent_outcomes(&self, grantee: &str, listener_id: Option<&str>, limit: u32) -> Result<Vec<OutcomeRow>, StoreError>; // newest first
fn outcome_counts(&self, grantee: &str, listener_id: Option<&str>, kind: OutcomeKind, now_ms: i64) -> Result<OutcomeCounts, StoreError>;
    // listener_id None sums the grantee's listeners (Appendix E is per automation). last24h = the sum of every minute bucket whose
    // end ((minute + 1) * 60_000) is > now_ms - 86_400_000: it never omits an outcome of the trailing 24 h and may include up to
    // one minute of older ones (gap #38: an approximation of at most one minute, on the inclusive side)
fn breaker(&self, grantee: &str, listener_id: &str) -> Result<Option<BreakerRow>, StoreError>;
fn breakers(&self) -> Result<Vec<BreakerRow>, StoreError>;                                     // loaded at start
```
The breaker row has no "last act" field. Whether a failed invocation is refused downstream depends on the outcome of its **last `act` call**, which 07b keeps on the in-memory invocation record and overwrites on every `act` (a successful `act` clears the refusal). Only the counts and the recent list reach the store.

- [ ] **Step 1: tests:**
  - `window_clock_is_high_water_mark` (`window_add` at t1 then at t0 < t1 → `window_clock_ms() == Some(t1)`; a `write` that adds at t2 > t1 and then returns `Err` leaves it at t1; survives `disk_store` reopen);
  - `window_sum_is_rolling` (weight-1 events at 0, 10 min and 59 min; at now = 60 min + 1 ms, `window_sum(b, now - 3_600_000)` → 2);
  - `window_weights_are_summed` (register-bytes bucket: 40 MiB at t0 and 20 MiB at t0 + 1 min → sum 60 MiB; `window_free_at(b, since, 16 MiB)` is t0, so a 20 MiB charge must wait until t0 + 60 min);
  - `window_free_at_counts_cumulatively` (weights 5, 5, 5 at t1 < t2 < t3: need 6 → t2, need 15 → t3, need 16 → `None`);
  - `window_free_at_after_narrowed_cap` (20 weight-1 events at t0 + i min, i = 0..19; now = t0 + 20 min; the cap was narrowed to 10, so one more needs `need = 20 + 1 - 10 = 11`: `window_free_at(b, now - 3_600_000, 11) == Some(t0 + 10 min)`, the 11th oldest, while `window_oldest` is t0; at now' = t0 + 70 min, `window_sum(b, now' - 3_600_000)` is 9, so 9 + 1 ≤ 10 admits; at now' - 1 ms the sum is still 10);
  - `window_charge_survives_failed_later_write` (`write` 1 adds 1 000 and commits; `write` 2 adds 5 000 then returns `Err`; the sum is 1 000: a charge made before decoding stays even when a later step fails, 00 "Actor work boundary");
  - `backward_clock_jump_keeps_events_counted` (events at t0 + 30 min; query with now = t0, so since = t0 − 60 min: the future-dated events are counted and `window_prune(t0 - 3_600_000)` keeps them);
  - `outcome_counts_outlive_recent_cap` (t0 a multiple of 60 000; 60 `RefusedDownstream` outcomes for one listener at t0 + i × 30 min, i = 0..59, plus 5 `Ok`; at now = t0 + 30 h: `recent_outcomes(.., 100)` has 50 rows; `total == 60`; `last24h == 48` (i = 12..59: minute end > t0 + 6 h); `since_approval == 60`; after `reset_outcomes_since_approval`, `since_approval == 0` and `total == 60`; `Ok` counts are separate);
  - `last24h_trailing_boundary` (t a multiple of 60 000; `RefusedDownstream` outcomes at t, t + 30 s and t + 23 h 59 min, one listener: at now = t + 24 h + 30 s, `last24h == 3` (t + 30 s is exactly 24 h old and is never omitted; t, 30 s older, rides with it: the inclusive error); at now = t + 24 h + 1 min − 1 ms, `last24h == 3`; at now = t + 24 h + 1 min, `last24h == 1` (minute t has ended 24 h ago); at now = t + 48 h − 1 ms, `last24h == 1`; at now = t + 48 h, `last24h == 0`; `prune_outcome_minutes(t + 1 min − 1 ms)` deletes nothing (returns 0); `prune_outcome_minutes(t + 1 min)` deletes the bucket of minute t only (returns 1) and `last24h` at t + 24 h + 1 min is still 1; `total == 3` throughout);
  - `outcome_row_keeps_delivery_id` (an outcome with `delivery_id: Some("d1")` comes back in `recent_outcomes` with it);
  - `outcome_counts_per_automation_sum_listeners` (two listeners of one grantee: `listener_id: None` sums them);
  - `outcomes_keep_no_text` (the `code` column holds only an error code string; the API takes no message);
  - `breaker_roundtrip_and_load` (put two rows; `breakers()` returns both; survives `disk_store` reopen).
- [ ] **Steps 2–5**, commit `04: rolling windows, breaker, outcome counters`.

### Task 10: trace log and audit log

**Files:** `src/logs.rs`, `tests/logs.rs`.

**Interfaces (produces):**
```rust
pub struct TraceCaps { pub total: u32 /* 100 000 */, pub per_topic: u32 /* 20 000 */, pub per_publisher: u32 /* 30 000 */, pub max_age_ms: i64 /* 7 days */ }
pub enum TokenStatus { Valid, Stale, Forged, Unverifiable, Ignored }
pub struct ChainNode { pub key: bkbus_proto::ChainKey, pub grantee: String, pub listener_id: String }   // names stored next to each key (§12.2, #9)
pub struct TraceRow { pub at_ms: i64, pub trace_id: String, pub node_id: String, pub kind: String /* event | wake | notification | action | invocation | drop | denial | token */,
    pub generation: Option<String>, pub caused_by: Option<String>, pub hops: Option<u32>, pub chain: Vec<ChainNode>,
    pub topic: Option<String>, pub publisher: Option<String>, pub presenter: Option<String>, pub token_status: Option<TokenStatus>,
    pub linked_trace_id: Option<String>, pub record: Value }
// WriteTx
fn trace_append(&mut self, row: &TraceRow, caps: &TraceCaps) -> Result<(), StoreError>;
fn chain_names_keep(&mut self, entries: &[(ChainKey, ChainEntry)], until_ms: i64) -> Result<(), StoreError>;   // upsert names; keep_until_ms = max(existing, until_ms), never lowered
fn chain_names_get(&self, keys: &[ChainKey]) -> Result<Vec<Option<ChainEntry>>, StoreError>;
fn purge_chain_names(&mut self, now_ms: i64) -> Result<u64, StoreError>;   // deletes rows with keep_until_ms < now_ms
fn trace_set_token(&mut self, node_id: &str, presenter: &str, status: TokenStatus, stale_parent: Option<(&str /* trace ID */, &str /* node ID */)>)
    -> Result<bool, StoreError>;   // 07b's log_token_use with Node(id): sets presenter and token_status on that node's row and, for a stale
                                   // parent, linked_trace_id and record.staleParent {traceId, nodeId}; false if no row has node_id (evicted)
fn trace_set_outcome(&mut self, node_id: &str, outcome: &str) -> Result<(), StoreError>;
    // sets record.outcome on the existing row of node_id, in place: same seq, at_ms and every other column and record key. A wake's
    // final outcome (09's kebab-case WakeFinal string), at normal finality and after reconcile_wakes_at_start; never a second row
    // with the same node_id (00 "Trace codec", round 3 #11). No row (evicted by the caps) changes nothing and is not an error, so a
    // wake final never fails its turn over a trimmed trace
fn audit_append(&mut self, at_ms: i64, kind: &str, record: &Value) -> Result<(), StoreError>;
fn audit_count_refusal(&mut self, at_ms: i64, grantee: &str, limit_name: &str) -> Result<(), StoreError>;   // +1 on (grantee, limit, at_ms / 60_000)
// ReadTx
fn trace(&self, trace_id: &str) -> Result<Vec<TraceRow>, StoreError>;            // seq order
fn trace_of_node(&self, node_id: &str) -> Result<Vec<TraceRow>, StoreError>;     // the whole trace containing that node (dev.trace by node ID)
fn trace_recent(&self, limit: u32) -> Result<Vec<TraceRow>, StoreError>;
fn audit_recent(&self, limit: u32) -> Result<Vec<(i64, String, Value)>, StoreError>;
fn audit_by_kind(&self, kind: &str, since_ms: i64) -> Result<Vec<(i64, Value)>, StoreError>;   // e.g. pairing-conflict for dev_requests (08b)
fn audit_refusals(&self, since_ms: i64) -> Result<Vec<(String, String, i64, u64)>, StoreError>; // (grantee, limit, minute start, count)
```
Audit kinds are plain strings chosen by their writers; the ones fixed so far: `pairing-request`, `pairing-conflict` and `pairing-approved` (08b, read back with `audit_by_kind`; 08b finds bindings past their 30 days with `removed_participants_before`), `manifest.installed` and `automation.approved` (07a).

A node is appended once with `trace_append`; later facts about it (`trace_set_token`, `trace_set_outcome`) update that row in place. `reconcile_wakes_at_start` (Task 7) writes no trace: 09 calls `trace_set_outcome(wake_id, "lost-in-restart")` for each row it returns, in the same transaction, as it does at normal finality.

Cap enforcement order on append: first the per-topic cap (delete that topic's oldest entries beyond it), then the per-publisher cap, then the total cap, then age. That way one busy topic or publisher evicts only its own entries first (§12.4). The caller guarantees that `record` holds no payload-like content. The store also rejects (`Corrupt`) any record with a top-level `payload`, `message`, `error`, `title`, `body` or `data` key, as a guard.

- [ ] **Step 1: tests:** `busy_topic_evicts_only_itself` (caps total 10, per-topic 4: 8 entries on topic A and 2 on B → A has 4, B has 2), `per_publisher_cap`, `age_cap`, `trace_rejects_payload_like_keys`, `trace_row_keeps_chain_names_and_presenter` (a row with two `ChainNode`s, `presenter: "com.bearingkind.tasktray"` and `token_status: Forged` reads back equal), `stale_token_links_old_trace` (`token_status: Stale` with `linked_trace_id`; `trace(new)` returns it), `trace_set_token_marks_node` (append a node without token fields; `trace_set_token(node, "com.a", Stale, Some(("T0", "W1")))` → `true`, the row reads back with `presenter`, `token_status: Stale`, `linked_trace_id: "T0"` and `record.staleParent == {traceId: "T0", nodeId: "W1"}`; an unknown node ID → `false`), `trace_set_outcome_updates_in_place` (append wake node `W1` with `caused_by`, hops 2, two `ChainNode`s and record `{ target: "p/e" }`, then `trace_set_token(W1, "com.a", Valid, None)`; `trace_set_outcome("W1", "acked")`; `trace_of_node("W1")` holds exactly one row with node ID `W1`, its original `seq`, `at_ms`, `caused_by`, hops, chain, presenter and token status, and `record == { target: "p/e", outcome: "acked" }`; `trace_set_outcome("W1", "lost-in-restart")` replaces the outcome on the same row; `trace_set_outcome("nope", "acked")` → `Ok`, no row added), `trace_of_node_returns_whole_trace` (three nodes of trace T and one of trace U: `trace_of_node(<T's second node>)` returns T's three in order), `refusals_aggregate_per_minute` (three refusals in one minute and one in the next → two rows with counts 3 and 1), `audit_by_kind_filters` (two `pairing-conflict` entries and one `pairing-approved`: `audit_by_kind("pairing-conflict", 0)` returns the two, oldest first), and in `tests/open.rs` `sealed_columns_only_through_sealer` (Section acceptance).
- [ ] **Steps 2–5**, commit `04: trace and audit logs`.

---

## Section acceptance

```bash
cargo test -p bkbus-store
cargo clippy -p bkbus-store --all-targets -- -D warnings
```
- Every table in the schema has at least one test that writes and reads it (`open_creates_0700_dir_and_migrates` lists them; each later task's tests cover its tables).
- No column marked `-- sealed` is ever written without the sealer: `sealed_columns_only_through_sealer` (in `tests/open.rs`, added in Task 10's commit) writes through every repository method that takes payload-like input with a sealer that records table names, then reads each sealed column raw and checks it differs from the plain bytes, for `kv`, `inbox` (content, failure), `pending_actions`, `action_wakes` (payload, error text) and the sealed meta keys.

## Sol review

```bash
ART=$(mktemp -d "${TMPDIR:-/tmp}/sol-04.XXXXXX")
git diff <base>..HEAD > "$ART/diff"
cat > "$ART/prompt.md" <<EOF
Review the diff in $ART/diff, which implements docs/plans/m1-core-slice/04-store.md (read it, and the store
parts and the "Cross-section contracts" of docs/plans/m1-core-slice/00-architecture.md) against docs/spec.md
§5.3-5.4, §6.5, §9.4-9.6, §10.1, §10.2, §10.4, §11.2-11.3, §12.2, §12.4 and §13.7. Work read-only. Look for:
a wake-key or action-delivery update that can change a row belonging to another wake_id or attempt; a wake
whose journal row is lost or finaled twice; wake_key and prune_wake_keys disagreeing at exactly 24 h; restart
reconciliation that depends on a graceful shutdown or misses a keyless wake; a same-version topic or entry
change the store accepts; a bundle deleted while a retained version still names it; counters derived from the
capped recent list; a last24h that omits an outcome of the trailing 24 h or includes more than one minute of older ones;
a trace node appended twice instead of updated in place; an action_wakes row for a repeated wake_id; window_free_at wrong for need > 1;
payload-like content written outside the sealer or into the trace log; SQL that is wrong under NULLs or
concurrent readers. Report numbered findings with severity, file:line, the problem and the fix.
EOF
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o "$ART/report.md" - < "$ART/prompt.md" > "$ART/log" 2>&1
```

Verify each finding. Record it as fixed or declined, with a reason, in `docs/plans/m1-core-slice/reviews/04-sol.md`, then commit the fixes.

## Handoff

Update `m1-core-slice/handoff.md` in the last commit: the commit range; that 07a is the only caller of `Store::write` (07b, 07c and 09 write through `RouterCtx.tx`); that `req_key` and request `object` are computed in 07a; the method names other units call (the Interfaces blocks above); and any change made to migration `0001` during review.
