# 04. Store

**Goal:** `bkbus-store`, the SQLite store behind the router: every table the slice persists, and typed repository methods on `WriteTx` and `ReadTx`. The store holds no policy. It records and returns what the router (07, 09) decides.

**Crate:** `crates/bkbus-store` (depends on `bkbus-json`, `bkbus-proto`; `rusqlite` 0.43 with `bundled`, `postcard`, `serde`, `thiserror`, `time`).

**Spec passages:** §5.3–5.4 (participants, components, bindings, removal memory), §6.5 (versions remembered permanently), §9.4 (KV), §9.5–9.6 (bundles, automations), §10.2 (idempotency and hourly windows persist), §10.4 (inbox, action records, pending actions), §11.2–11.3 (grants, requests, declines), §12.4 (trace log caps, audit log), §13.7 (rolling windows).

**Prerequisites:** sections 01 and 03 merged.

**Rules for every task:**
- All timestamps are wall-clock milliseconds since the Unix epoch (`i64`, column suffix `_ms`). Monotonic time never reaches the store.
- Columns holding payload-like content (§12.4, §13.5) are BLOBs written through `Sealer::seal` and read through `Sealer::open`. In this schema they are marked `-- sealed`.
- JSON columns hold `bkbus_json::canonical` text.

## Schema (migration `0001`)

```sql
CREATE TABLE meta (key TEXT PRIMARY KEY, value BLOB NOT NULL);           -- schema_version, node_key_pkcs8 (sealed), node_id, trace_key (sealed), trace_key_id, paused
CREATE TABLE participants (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, local_name TEXT, name_skeleton TEXT NOT NULL,
  enabled_by_participant INTEGER NOT NULL DEFAULT 1, suspended_by_owner INTEGER NOT NULL DEFAULT 0,
  unavailable_since_ms INTEGER, active_label TEXT, active_content_hash TEXT,
  removed_at_ms INTEGER,                                                 -- unregister: binding kept 30 days (§5.4)
  created_at_ms INTEGER NOT NULL);
CREATE UNIQUE INDEX participants_id_ci ON participants(lower(id));
CREATE TABLE components (
  participant_id TEXT NOT NULL, component TEXT NOT NULL, name TEXT NOT NULL,
  key_spki BLOB NOT NULL, paired_at_ms INTEGER NOT NULL, retired_at_ms INTEGER);
CREATE UNIQUE INDEX components_active ON components(participant_id, component) WHERE retired_at_ms IS NULL;
CREATE UNIQUE INDEX components_key ON components(key_spki) WHERE retired_at_ms IS NULL;
CREATE TABLE pairing_declines (key_hash TEXT PRIMARY KEY, declined_at_ms INTEGER NOT NULL);   -- 30 days (§5.1)
CREATE TABLE manifest_versions (
  participant_id TEXT NOT NULL, label TEXT NOT NULL, content_hash TEXT NOT NULL, manifest_json TEXT NOT NULL,
  bundle_hash TEXT NOT NULL, installed_at_ms INTEGER NOT NULL, PRIMARY KEY (participant_id, label));
CREATE TABLE bundles (hash TEXT PRIMARY KEY, files BLOB NOT NULL);       -- postcard BTreeMap<String, Vec<u8>>; only active ones kept
CREATE TABLE topics (
  name TEXT PRIMARY KEY, publisher TEXT NOT NULL, mode TEXT NOT NULL, active_version INTEGER,   -- NULL while removed
  removed_at_ms INTEGER, examples_json TEXT);
CREATE TABLE topic_versions (                                            -- permanent (§6.5)
  topic TEXT NOT NULL, schema_version INTEGER NOT NULL, schema_hash TEXT NOT NULL, decl_json TEXT NOT NULL,
  first_seen_ms INTEGER NOT NULL, PRIMARY KEY (topic, schema_version));
CREATE TABLE entries (target TEXT PRIMARY KEY, owner TEXT NOT NULL, active_version INTEGER, removed_at_ms INTEGER);
CREATE TABLE entry_versions (                                            -- permanent (§10.1)
  target TEXT NOT NULL, version INTEGER NOT NULL, contract_hash TEXT NOT NULL, contract_json TEXT NOT NULL,
  decl_json TEXT NOT NULL, PRIMARY KEY (target, version));
CREATE TABLE automations (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, name_skeleton TEXT NOT NULL, enabled INTEGER NOT NULL,
  active_content_hash TEXT, hide_proposals INTEGER NOT NULL DEFAULT 0, created_at_ms INTEGER NOT NULL);
CREATE TABLE automation_versions (
  id TEXT NOT NULL, content_hash TEXT NOT NULL, manifest_json TEXT NOT NULL, bundle_hash TEXT NOT NULL,
  state TEXT NOT NULL,                                                   -- proposed | approved | declined | superseded
  origin_json TEXT NOT NULL, replaces_hash TEXT, proposed_at_ms INTEGER NOT NULL, decided_at_ms INTEGER,
  rows_json TEXT,                                                        -- AutomationStatus.rows (Appendix E)
  PRIMARY KEY (id, content_hash));
CREATE TABLE proposals (proposal_id TEXT PRIMARY KEY, group_title TEXT, members_json TEXT NOT NULL, created_at_ms INTEGER NOT NULL, state TEXT NOT NULL);
CREATE TABLE listeners (                                                 -- automations only in the slice
  grantee TEXT NOT NULL, listener_id TEXT NOT NULL, code_hash TEXT NOT NULL, module_path TEXT NOT NULL,
  timeout_ms INTEGER, handlers_json TEXT NOT NULL, load_error TEXT, PRIMARY KEY (grantee, listener_id));
CREATE TABLE subscriptions (
  grantee TEXT NOT NULL, listener_id TEXT NOT NULL, topic TEXT NOT NULL, view TEXT NOT NULL, fields_json TEXT,
  schema_versions_json TEXT NOT NULL, reason TEXT, PRIMARY KEY (grantee, listener_id, topic));
CREATE INDEX subscriptions_topic ON subscriptions(topic);
CREATE TABLE grants (
  grant_id TEXT PRIMARY KEY, grantee TEXT NOT NULL, capability TEXT NOT NULL, object TEXT NOT NULL, view TEXT NOT NULL DEFAULT '',
  revision INTEGER NOT NULL, record_json TEXT NOT NULL,                  -- bkbus_proto::Grant
  suspended INTEGER NOT NULL, suspended_reason TEXT, suspended_until_ms INTEGER,   -- removal suspensions end after 30 days
  expires_at_ms INTEGER, approved_at_ms INTEGER NOT NULL);
CREATE UNIQUE INDEX grants_key ON grants(grantee, capability, object, view);
CREATE INDEX grants_object ON grants(object);
CREATE TABLE requests (
  grantee TEXT NOT NULL, req_key TEXT NOT NULL, request_json TEXT NOT NULL,
  state TEXT NOT NULL,                                                   -- pending | waiting-object | forbidden | approved | declined
  reason TEXT, created_at_ms INTEGER NOT NULL, PRIMARY KEY (grantee, req_key));
CREATE TABLE request_declines (grantee TEXT NOT NULL, req_key TEXT NOT NULL, declined_at_ms INTEGER NOT NULL, PRIMARY KEY (grantee, req_key));
CREATE TABLE kv (namespace TEXT NOT NULL, key TEXT NOT NULL, value BLOB NOT NULL, -- sealed
  size INTEGER NOT NULL, PRIMARY KEY (namespace, key));
CREATE TABLE kv_usage (namespace TEXT PRIMARY KEY, bytes INTEGER NOT NULL);
CREATE TABLE wake_keys (                                                  -- §10.2 idempotency, 24 h
  waker TEXT NOT NULL, target TEXT NOT NULL, key TEXT NOT NULL, payload_hash TEXT NOT NULL, wake_id TEXT NOT NULL,
  accepted_at_ms INTEGER NOT NULL, released INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (waker, target, key));
CREATE TABLE window_events (bucket TEXT NOT NULL, at_ms INTEGER NOT NULL);        -- rolling hour windows (§13.7)
CREATE INDEX window_events_bucket ON window_events(bucket, at_ms);
CREATE TABLE inbox (
  notification_id TEXT PRIMARY KEY, notifier TEXT NOT NULL, content BLOB NOT NULL, -- sealed: title, body, actions, data
  trace_json TEXT NOT NULL, posted_at_ms INTEGER NOT NULL, expires_at_ms INTEGER NOT NULL, state TEXT NOT NULL); -- shown | acted | dismissed | failed-action
CREATE TABLE action_records (
  notification_id TEXT PRIMARY KEY, notifier TEXT NOT NULL, listener_id TEXT, code_hash TEXT, component_key BLOB,
  action_ids_json TEXT NOT NULL, expires_at_ms INTEGER NOT NULL, consumed INTEGER NOT NULL DEFAULT 0);
CREATE TABLE pending_actions (
  notification_id TEXT PRIMARY KEY, action_id TEXT NOT NULL, trace_node_id TEXT NOT NULL, execution_id TEXT,
  recipient_json TEXT NOT NULL, data BLOB,                               -- sealed
  state TEXT NOT NULL, outcome_json TEXT, created_at_ms INTEGER NOT NULL); -- pending | running | done | failed | unknown
CREATE TABLE breaker (grantee TEXT NOT NULL, listener_id TEXT NOT NULL, streak INTEGER NOT NULL, trips INTEGER NOT NULL,
  cooldown_until_ms INTEGER, owner_hold INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (grantee, listener_id));
CREATE TABLE outcomes (grantee TEXT NOT NULL, listener_id TEXT NOT NULL, at_ms INTEGER NOT NULL, outcome TEXT NOT NULL, code TEXT);
CREATE INDEX outcomes_by ON outcomes(grantee, listener_id, at_ms);
CREATE TABLE trace_log (seq INTEGER PRIMARY KEY AUTOINCREMENT, at_ms INTEGER NOT NULL, trace_id TEXT NOT NULL, node_id TEXT NOT NULL,
  kind TEXT NOT NULL, topic TEXT, publisher TEXT, record_json TEXT NOT NULL);    -- never payload-like content
CREATE INDEX trace_by_trace ON trace_log(trace_id); CREATE INDEX trace_by_topic ON trace_log(topic, seq);
CREATE INDEX trace_by_publisher ON trace_log(publisher, seq);
CREATE TABLE audit_log (seq INTEGER PRIMARY KEY AUTOINCREMENT, at_ms INTEGER NOT NULL, kind TEXT NOT NULL, record_json TEXT NOT NULL);
```

---

### Task 1: crate, open, migrations, sealer, meta

**Files:** create `crates/bkbus-store/{Cargo.toml, src/lib.rs, src/schema.rs, src/sealer.rs, src/meta.rs}`, `crates/bkbus-store/tests/open.rs`.

**Interfaces (produces):**
```rust
pub trait Sealer: Send + Sync { fn seal(&self, table: &str, plain: &[u8]) -> Vec<u8>; fn open(&self, table: &str, sealed: &[u8]) -> Result<Vec<u8>, StoreError>; }
pub struct PlainSealer;                                   // identity
pub struct Store;                                          // Send + Sync
impl Store {
    pub fn open(path: &Path, sealer: Box<dyn Sealer>) -> Result<Store, StoreError>;   // creates dir 0700, file, WAL, migrates
    pub fn open_in_memory(sealer: Box<dyn Sealer>) -> Result<Store, StoreError>;      // tests
    pub fn write<T>(&self, f: impl FnOnce(&mut WriteTx) -> Result<T, StoreError>) -> Result<T, StoreError>; // BEGIN IMMEDIATE .. COMMIT; rollback on Err
    pub fn read<T>(&self, f: impl FnOnce(&ReadTx) -> Result<T, StoreError>) -> Result<T, StoreError>;
    pub fn reader(&self) -> Result<StoreReader, StoreError>;   // separate read-only connection, for reads outside the actor (the catalogue itself uses 07's in-memory NodeSnapshot)
}
// meta, on WriteTx / ReadTx:
fn meta_get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError>;   fn meta_put(&mut self, key: &str, v: &[u8]) -> Result<(), StoreError>;
fn sealed_meta_get(&self, key: &str) -> ...; fn sealed_meta_put(&mut self, key: &str, v: &[u8]) -> ...;
```
`ReadTx` methods are also available on `WriteTx` (`WriteTx: Deref<Target = ReadTx>`).

- [ ] **Step 1: tests** in `tests/open.rs`: `open_creates_0700_dir_and_migrates` (tempdir; `fs::metadata(dir).permissions().mode() & 0o777 == 0o700`; `meta_get("schema_version") == Some(b"1")`), `reopen_keeps_meta`, `write_rolls_back_on_error` (put then return `Err` → value absent), `sealed_meta_goes_through_sealer` (a test sealer that XORs 0x5a; raw SQLite read shows a different byte string).
- [ ] **Step 2:** `cargo test -p bkbus-store` → fails (crate missing).
- [ ] **Step 3:** implement. Migrations are an ordered `&[&str]`, applied inside one transaction, and record `schema_version`. `PRAGMA journal_mode=WAL; foreign_keys=ON; busy_timeout=5000`.
- [ ] **Step 4:** tests pass. **Step 5:** commit `04: store skeleton, migrations, sealer`.

### Task 2: participants, components, pairing declines

**Files:** `src/participants.rs`, `tests/participants.rs`.

**Interfaces (produces):**
```rust
pub struct ParticipantRow { pub id: String, pub name: String, pub local_name: Option<String>, pub enabled_by_participant: bool,
    pub suspended_by_owner: bool, pub unavailable_since_ms: Option<i64>, pub active_label: Option<String>,
    pub active_content_hash: Option<Hash>, pub removed_at_ms: Option<i64> }
pub struct ComponentRow { pub participant_id: String, pub component: String, pub name: String, pub key_spki: Vec<u8>, pub paired_at_ms: i64 }
// WriteTx
fn insert_participant(&mut self, p: &ParticipantRow, name_skeleton: &str) -> Result<(), StoreError>;   // Conflict if lower(id) taken
fn update_participant_flags(&mut self, id: &str, enabled: Option<bool>, suspended: Option<bool>) -> Result<(), StoreError>;
fn set_active_manifest(&mut self, id: &str, label: &str, content_hash: &Hash) -> Result<(), StoreError>;
fn mark_participant_removed(&mut self, id: &str, at_ms: i64) -> Result<(), StoreError>;
fn insert_component(&mut self, c: &ComponentRow) -> Result<(), StoreError>;             // Conflict if active (participant, component) or key exists
fn retire_component_key(&mut self, key_spki: &[u8], at_ms: i64) -> Result<(), StoreError>;
fn record_pairing_decline(&mut self, key_hash: &Hash, at_ms: i64) -> Result<(), StoreError>;
// ReadTx
fn participant(&self, id: &str) -> Result<Option<ParticipantRow>, StoreError>;
fn participants(&self) -> Result<Vec<ParticipantRow>, StoreError>;
fn component_by_key(&self, key_spki: &[u8]) -> Result<Option<ComponentRow>, StoreError>;  // active only
fn components_of(&self, participant_id: &str) -> Result<Vec<ComponentRow>, StoreError>;
fn name_skeleton_taken(&self, skeleton: &str) -> Result<bool, StoreError>;  // participants and automations
fn pairing_declined_since(&self, key_hash: &Hash, since_ms: i64) -> Result<bool, StoreError>;
```
- [ ] **Step 1: tests:** `participant_ids_unique_case_insensitively` (insert `com.a.app`, then `COM.A.App` → `StoreError::Conflict`), `one_active_key_per_component` (a second key for (p, "primary") → Conflict; after `retire_component_key` the insert succeeds), `retired_key_not_found_by_key`, `pairing_decline_window` (declined at t; `pairing_declined_since(h, t - 30*86_400_000)` true, with `since = t + 1` false), `name_skeleton_shared_with_automations` (insert an automation named "Foo"; `name_skeleton_taken(skeleton("foo"))` true; the skeleton is computed by the caller).
- [ ] **Steps 2–5:** run (fail), implement, run (pass), commit `04: participants and components`.

### Task 3: manifests, bundles, topics, entries, listeners

**Files:** `src/catalogue.rs`, `tests/catalogue.rs`.

**Interfaces (produces):**
```rust
pub struct TopicRow { pub name: String, pub publisher: String, pub mode: Mode, pub active_version: Option<u32>, pub removed_at_ms: Option<i64>, pub examples: Option<Value> }
pub struct TopicVersionRow { pub topic: String, pub schema_version: u32, pub schema_hash: Hash, pub decl: Value /* TopicDeclaration + resolved resources */ }
pub struct EntryRow { pub target: String, pub owner: String, pub active_version: Option<u32>, pub removed_at_ms: Option<i64> }
pub struct EntryVersionRow { pub target: String, pub version: u32, pub contract_hash: Hash, pub contract: Value, pub decl: Value }
pub struct ListenerRow { pub grantee: String, pub listener_id: String, pub code_hash: Hash, pub module_path: String, pub timeout_ms: Option<u32>, pub handlers: HandlerSetJson, pub load_error: Option<String> }
pub struct SubscriptionRow { pub grantee: String, pub listener_id: String, pub topic: String, pub view: String, pub fields: Option<Vec<String>>, pub schema_versions: Vec<u32>, pub reason: Option<String> }
// WriteTx
fn put_manifest_version(&mut self, participant: &str, label: &str, content_hash: &Hash, manifest: &Value, bundle_hash: &Hash, at_ms: i64) -> Result<(), StoreError>;
fn put_bundle(&mut self, hash: &Hash, files: &BTreeMap<String, Vec<u8>>) -> Result<(), StoreError>;   // idempotent
fn delete_bundle(&mut self, hash: &Hash) -> Result<(), StoreError>;
fn upsert_topic(&mut self, t: &TopicRow) -> Result<(), StoreError>;
fn put_topic_version(&mut self, v: &TopicVersionRow, at_ms: i64) -> Result<(), StoreError>;           // Conflict on same (topic, version) with another hash
fn upsert_entry(&mut self, e: &EntryRow) -> Result<(), StoreError>;
fn put_entry_version(&mut self, v: &EntryVersionRow) -> Result<(), StoreError>;
fn replace_listeners(&mut self, grantee: &str, listeners: &[ListenerRow], subs: &[SubscriptionRow]) -> Result<(), StoreError>; // delete + insert for the grantee
// ReadTx
fn manifest_version(&self, participant: &str, label: &str) -> Result<Option<(Hash, Value, Hash)>, StoreError>;
fn bundle(&self, hash: &Hash) -> Result<Option<BTreeMap<String, Vec<u8>>>, StoreError>;
fn topic(&self, name: &str) -> Result<Option<TopicRow>, StoreError>;
fn topics_of(&self, publisher: &str) -> Result<Vec<TopicRow>, StoreError>;
fn topic_version(&self, name: &str, v: u32) -> Result<Option<TopicVersionRow>, StoreError>;
fn topic_versions(&self, name: &str) -> Result<Vec<TopicVersionRow>, StoreError>;
fn entry(&self, target: &str) -> Result<Option<EntryRow>, StoreError>;
fn entry_versions(&self, target: &str) -> Result<Vec<EntryVersionRow>, StoreError>;
fn listeners(&self) -> Result<Vec<ListenerRow>, StoreError>;
fn subscriptions_to(&self, topic: &str) -> Result<Vec<SubscriptionRow>, StoreError>;
fn subscriptions_of(&self, grantee: &str) -> Result<Vec<SubscriptionRow>, StoreError>;
```
- [ ] **Step 1: tests:** `topic_version_memory_survives_topic_removal` (put v1, set `active_version = None, removed_at_ms`; `topic_versions` still returns v1), `topic_version_reuse_with_other_hash_conflicts`, `bundle_roundtrip_and_delete`, `replace_listeners_is_total` (replace with one listener, then with none → `subscriptions_of` empty).
- [ ] **Steps 2–5**, commit `04: manifests, topics, entries, listeners`.

### Task 4: automations and proposals

**Files:** `src/automations.rs`, `tests/automations.rs`.

**Interfaces (produces):**
```rust
pub enum AutomationVersionState { Proposed, Approved, Declined, Superseded }
pub struct AutomationRow { pub id: String, pub name: String, pub enabled: bool, pub active_content_hash: Option<Hash>, pub hide_proposals: bool }
pub struct AutomationVersionRow { pub id: String, pub content_hash: Hash, pub manifest: Value, pub bundle_hash: Hash, pub state: AutomationVersionState,
    pub origin: Value, pub replaces_hash: Option<Hash>, pub proposed_at_ms: i64, pub decided_at_ms: Option<i64>, pub rows: Option<Value> }
// WriteTx
fn upsert_automation(&mut self, a: &AutomationRow, name_skeleton: &str) -> Result<(), StoreError>;
fn delete_automation(&mut self, id: &str) -> Result<(), StoreError>;          // versions kept as Superseded for status; KV removed by caller
fn put_automation_version(&mut self, v: &AutomationVersionRow) -> Result<(), StoreError>;   // proposing the same (id, hash) again: Conflict
fn set_automation_version_state(&mut self, id: &str, hash: &Hash, s: AutomationVersionState, rows: Option<&Value>, at_ms: i64) -> Result<(), StoreError>;
fn put_proposal(&mut self, proposal_id: &str, title: Option<&str>, members: &[(String, Hash)], at_ms: i64) -> Result<(), StoreError>;
fn set_proposal_state(&mut self, proposal_id: &str, state: &str) -> Result<(), StoreError>;
// ReadTx
fn automation(&self, id: &str) -> Result<Option<AutomationRow>, StoreError>;
fn automations(&self) -> Result<Vec<AutomationRow>, StoreError>;
fn automation_version(&self, id: &str, hash: &Hash) -> Result<Option<AutomationVersionRow>, StoreError>;
fn automation_versions(&self, id: &str) -> Result<Vec<AutomationVersionRow>, StoreError>;    // newest first
fn proposal(&self, proposal_id: &str) -> Result<Option<(Option<String>, Vec<(String, Hash)>, String)>, StoreError>;
```
- [ ] **Step 1: tests:** `declined_hash_can_be_reproposed_with_new_content` (declined h1; put h2 ok; put h1 again → Conflict), `versions_listed_newest_first`, `proposal_members_roundtrip`.
- [ ] **Steps 2–5**, commit `04: automations and proposals`.

### Task 5: grants, requests, declines

**Files:** `src/grants.rs`, `tests/grants.rs`.

**Interfaces (produces):**
```rust
pub struct GrantRow { pub grant_id: String, pub grant: bkbus_proto::Grant, pub suspended_reason: Option<String>, pub suspended_until_ms: Option<i64>, pub expires_at_ms: Option<i64> }
pub enum RequestState { Pending, WaitingObject, Forbidden, Approved, Declined }
pub struct RequestRow { pub grantee: String, pub req_key: String, pub request: Value /* Request or subscription-shaped Pending */, pub state: RequestState, pub reason: Option<String> }
// WriteTx
fn put_grant(&mut self, g: &GrantRow) -> Result<(), StoreError>;           // replaces the row for (grantee, capability, object, view)
fn suspend_grant(&mut self, grant_id: &str, reason: &str, until_ms: Option<i64>) -> Result<(), StoreError>;
fn suspend_grants_on_object(&mut self, object: &str, reason: &str, until_ms: Option<i64>) -> Result<Vec<String>, StoreError>; // returns ids
fn delete_grant(&mut self, grant_id: &str) -> Result<(), StoreError>;
fn delete_grants_of(&mut self, grantee: &str) -> Result<Vec<String>, StoreError>;
fn put_request(&mut self, r: &RequestRow, at_ms: i64) -> Result<(), StoreError>;
fn delete_request(&mut self, grantee: &str, req_key: &str) -> Result<(), StoreError>;
fn record_request_decline(&mut self, grantee: &str, req_key: &str, at_ms: i64) -> Result<(), StoreError>;
// ReadTx
fn grant(&self, grantee: &str, capability: &str, object: &str, view: &str) -> Result<Option<GrantRow>, StoreError>;
fn grants_of(&self, grantee: &str) -> Result<Vec<GrantRow>, StoreError>;
fn grants_on(&self, object: &str) -> Result<Vec<GrantRow>, StoreError>;
fn all_grants(&self) -> Result<Vec<GrantRow>, StoreError>;
fn requests_of(&self, grantee: &str) -> Result<Vec<RequestRow>, StoreError>;
fn requests_waiting_for(&self, object: &str) -> Result<Vec<RequestRow>, StoreError>;     // state WaitingObject, by the topic or target in request_json
fn request_declined_since(&self, grantee: &str, req_key: &str, since_ms: i64) -> Result<bool, StoreError>;
```
`req_key` is computed by the router (07, `request_key`), never here.
- [ ] **Step 1: tests:** `one_grant_per_grantee_capability_object_view` (put twice with revision 1 then 2; `grant(..).grant.revision == 2`), `suspend_on_object_returns_ids_and_flags`, `delete_grants_of_removes_only_that_grantee`, `requests_waiting_for_object`, `decline_memory_30_days`.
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

### Task 7: inbox, action records, pending actions

**Files:** `src/notifications.rs`, `tests/notifications.rs`.

**Interfaces (produces):**
```rust
pub struct InboxRow { pub notification_id: String, pub notifier: String, pub content: Value /* {title, body?, actions, data?} */, pub trace: Value, pub posted_at_ms: i64, pub expires_at_ms: i64, pub state: String }
pub struct ActionRecordRow { pub notification_id: String, pub notifier: String, pub listener_id: Option<String>, pub code_hash: Option<Hash>, pub component_key: Option<Vec<u8>>, pub action_ids: Vec<String>, pub expires_at_ms: i64 }
pub struct PendingActionRow { pub notification_id: String, pub action_id: String, pub trace_node_id: String, pub execution_id: Option<String>, pub recipient: Value, pub data: Option<Value>, pub state: String, pub outcome: Option<Value> }
// WriteTx
fn put_inbox(&mut self, n: &InboxRow, cap: u32) -> Result<(), StoreError>;                 // evicts oldest beyond cap (1 000)
fn set_inbox_state(&mut self, id: &str, state: &str) -> Result<(), StoreError>;
fn put_action_record(&mut self, r: &ActionRecordRow, per_notifier_cap: u32, total_cap: u32) -> Result<(), StoreError>; // 50 / 1 000, oldest evicted
fn consume_action_record(&mut self, id: &str, action_id: &str, now_ms: i64) -> Result<Option<ActionRecordRow>, StoreError>; // atomic; None if consumed, expired or action unknown
fn put_pending_action(&mut self, p: &PendingActionRow, at_ms: i64) -> Result<(), StoreError>;
fn update_pending_action(&mut self, id: &str, state: &str, execution_id: Option<&str>, outcome: Option<&Value>) -> Result<(), StoreError>;
fn discard_action_records_of(&mut self, notifier: &str) -> Result<u32, StoreError>;
fn expire_notifications(&mut self, now_ms: i64) -> Result<u32, StoreError>;               // inbox and records past expiry
// ReadTx
fn inbox(&self, limit: u32) -> Result<Vec<InboxRow>, StoreError>;
fn action_record(&self, id: &str) -> Result<Option<ActionRecordRow>, StoreError>;
fn pending_actions(&self) -> Result<Vec<PendingActionRow>, StoreError>;
```
- [ ] **Step 1: tests:** `action_record_consumed_once` (two `consume_action_record` calls: first Some, second None), `consume_refuses_expired_and_unknown_action`, `per_notifier_cap_evicts_oldest` (51 records for one notifier → the first is gone), `inbox_cap_evicts_oldest`, `inbox_content_sealed`.
- [ ] **Steps 2–5**, commit `04: inbox and action records`.

### Task 8: wake keys, rolling windows, breaker, outcomes

**Files:** `src/runtime_state.rs`, `tests/runtime_state.rs`.

**Interfaces (produces):**
```rust
pub struct WakeKeyRow { pub waker: String, pub target: String, pub key: String, pub payload_hash: Hash, pub wake_id: String, pub accepted_at_ms: i64, pub released: bool }
pub struct BreakerRow { pub grantee: String, pub listener_id: String, pub streak: u32, pub trips: u32, pub cooldown_until_ms: Option<i64>, pub owner_hold: bool }
// WriteTx
fn put_wake_key(&mut self, k: &WakeKeyRow) -> Result<(), StoreError>;
fn release_wake_key(&mut self, waker: &str, target: &str, key: &str) -> Result<(), StoreError>;
fn prune_wake_keys(&mut self, older_than_ms: i64) -> Result<u32, StoreError>;
fn window_add(&mut self, bucket: &str, at_ms: i64) -> Result<(), StoreError>;
fn window_prune(&mut self, older_than_ms: i64) -> Result<u32, StoreError>;
fn put_breaker(&mut self, b: &BreakerRow) -> Result<(), StoreError>;
fn add_outcome(&mut self, grantee: &str, listener_id: &str, at_ms: i64, outcome: &str, code: Option<&str>, keep_last: u32) -> Result<(), StoreError>;  // keep_last = 50
// ReadTx
fn wake_key(&self, waker: &str, target: &str, key: &str) -> Result<Option<WakeKeyRow>, StoreError>;
fn window_count(&self, bucket: &str, since_ms: i64) -> Result<u32, StoreError>;
fn window_oldest(&self, bucket: &str, since_ms: i64) -> Result<Option<i64>, StoreError>;  // for retryAfterMs
fn breaker(&self, grantee: &str, listener_id: &str) -> Result<Option<BreakerRow>, StoreError>;
fn outcomes(&self, grantee: &str, listener_id: &str, since_ms: i64) -> Result<Vec<(i64, String, Option<String>)>, StoreError>;
```
- [ ] **Step 1: tests:** `window_count_is_rolling` (events at 0, 10 min, 59 min; `window_count(b, 60 min - 3_600_000 + 1)` with `since = now - 3_600_000` where now = 60 min + 1 ms → 2), `window_oldest_gives_retry_point`, `wake_key_release_flag`, `outcomes_keep_last_50`, `breaker_roundtrip`.
- [ ] **Steps 2–5**, commit `04: wake keys, windows, breaker, outcomes`.

### Task 9: trace log and audit log

**Files:** `src/logs.rs`, `tests/logs.rs`.

**Interfaces (produces):**
```rust
pub struct TraceCaps { pub total: u32 /* 100 000 */, pub per_topic: u32 /* 20 000 */, pub per_publisher: u32 /* 30 000 */, pub max_age_ms: i64 /* 7 days */ }
// WriteTx
fn trace_append(&mut self, at_ms: i64, trace_id: &str, node_id: &str, kind: &str, topic: Option<&str>, publisher: Option<&str>, record: &Value, caps: &TraceCaps) -> Result<(), StoreError>;
fn audit_append(&mut self, at_ms: i64, kind: &str, record: &Value) -> Result<(), StoreError>;
// ReadTx
fn trace(&self, trace_id: &str) -> Result<Vec<(i64, String, String, Value)>, StoreError>;   // (at, node_id, kind, record) in seq order
fn trace_recent(&self, limit: u32) -> Result<Vec<(i64, String, String, Value)>, StoreError>;
fn audit_recent(&self, limit: u32) -> Result<Vec<(i64, String, Value)>, StoreError>;
```
Cap enforcement order on append: first the per-topic cap (delete that topic's oldest entries beyond it), then the per-publisher cap, then the total cap, then age. That way one busy topic or publisher evicts only its own entries first (§12.4). The caller guarantees that `record` holds no payload-like content. The store also rejects any record with a top-level `payload`, `message`, `error`, `title`, `body` or `data` key, as a guard.
- [ ] **Step 1: tests:** `busy_topic_evicts_only_itself` (caps total 10, per-topic 4: 8 entries on topic A and 2 on B → A has 4, B has 2), `per_publisher_cap`, `age_cap`, `trace_rejects_payload_like_keys`.
- [ ] **Steps 2–5**, commit `04: trace and audit logs`.

---

## Section acceptance

- `cargo test -p bkbus-store` is green, and `cargo clippy -p bkbus-store -- -D warnings` is clean.
- Every table in the schema has at least one test that writes and reads it.
- No column marked `-- sealed` is ever written without the sealer: a test sealer that panics on unexpected tables proves this for KV, the inbox, pending actions and the sealed meta keys.

## Sol review

```bash
ART=$(mktemp -d); { echo "Review section 04 (store) of the M1 core slice. Brief: docs/plans/m1-core-slice/04-store.md; architecture: docs/plans/m1-core-slice/00-architecture.md; spec: docs/spec.md (§5.3-5.4, §6.5, §9.4-9.6, §10.2, §10.4, §11.2-11.3, §12.4, §13.7). Diff: git diff <section-start>..HEAD -- crates/bkbus-store. Report numbered findings with severity, file:line, problem, fix."; } > $ART/p.md
codex exec -m gpt-6.2-sol -s read-only -C "$PWD" -o $ART/report.md - < $ART/p.md
```
Verify each finding, then fix it or decline it in `m1-core-slice/reviews/04-sol.md`.

## Handoff

Update `m1-core-slice/handoff.md`: the commit range, that the router (07) is the only writer, the `req_key` contract (computed in 07), and any table changes made during review.
