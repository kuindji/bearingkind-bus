//! `validate_manifest` (§5.3, §5.4, §6.2–§6.5, §10.1, §11.3, Appendix C), and
//! the topic, entry, request and schema-resource checks automations share.

use std::collections::{BTreeMap, BTreeSet};

use bkbus_json::{Hash, check_value, serialized_len};
use bkbus_proto::{
    Band, BusError, EntryContract, Inbound, ErrorCode, Launch, LinuxLaunch, MacLaunch, Manifest, OnStepFailure, Request,
    Strategy, TopicDeclaration, TopicMode, TopicPolicy, WakeEntry, WakeableBy,
};
use bkbus_schema::{CompiledSchema, ResourceMap, RootKind, SchemaError, StepMeter};
use serde_json::Value;

use crate::bundle::Bundle;
use crate::contract::{content_hash, doc_hash, topic_contract_hash};
use crate::display::{MAX_DESCRIPTION, MAX_DOC, MAX_NAME, MAX_REASON, check_display};
use crate::ident::{IdKind, check_identifier, is_local_name, shown};
use crate::policy::{EffectivePolicy, MAX_ANSWER_BYTES, Sym, compatible, resolve};

/// The default manifest-size limit (§13.7); the node passes its configured one.
pub const MAX_MANIFEST_BYTES: usize = 262_144;
/// The default topic count per participant (§13.7).
pub const MAX_TOPICS: usize = 64;
/// The default wake-entry count per participant (§13.7).
pub const MAX_WAKE_ENTRIES: usize = 32;

/// The §13.7 limits validation applies, all owner-configurable. The node
/// passes its configured values (07a `Limits`); `Default` is §13.7's table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManifestLimits {
    /// Serialized manifest (or `automation.json`) size.
    pub max_manifest_bytes: usize,
    /// Topics per participant (and per automation).
    pub max_topics: usize,
    /// Wake entries per participant.
    pub max_wake_entries: usize,
}

impl Default for ManifestLimits {
    fn default() -> Self {
        ManifestLimits { max_manifest_bytes: MAX_MANIFEST_BYTES, max_topics: MAX_TOPICS, max_wake_entries: MAX_WAKE_ENTRIES }
    }
}
pub const MAX_EXAMPLES: usize = 3;
pub const MAX_EXAMPLE_BYTES: usize = 4_096;
pub const MAX_PER_HOUR: u32 = 3_600;
pub const MAX_DOCS_URL: usize = 2_048;
pub const MAX_VERSION_LABEL: usize = 64;
pub const MAX_LAUNCH_FIELD: usize = 256;
/// Validation steps per instance (§6.4).
pub const STEPS_PER_INSTANCE: u64 = 100_000;

/// A topic version as the router installs it.
#[derive(Debug, Clone)]
pub struct ValidatedTopic {
    pub decl: TopicDeclaration,
    pub full_name: String,
    pub schema: CompiledSchema,
    pub result_schema: Option<CompiledSchema>,
    /// Every view, `"full"` (every field) included.
    pub views: BTreeMap<String, Vec<String>>,
    pub policy: EffectivePolicy,
    /// The whole immutable contract of the version (gap #9).
    pub contract_hash: Hash,
}

impl ValidatedTopic {
    /// The policy as the catalogue shows it (Appendix E): defaults filled in,
    /// the bus-dependent ones from the bus's current maxima (§8.5).
    pub fn catalogue_policy(&self, bus_max_listener_ms: u64, bus_max_total_ms: u64) -> TopicPolicy {
        let p = &self.policy;
        let ms = |v: &Sym<u64>, bus: u64| match v {
            Sym::Declared(ms) => *ms,
            _ => bus,
        };
        let strategies = match (&p.strategies, &self.result_schema) {
            (Sym::Declared(list), _) => list.clone(),
            (_, Some(result)) => Strategy::ALL.into_iter().filter(|s| compatible(*s, result)).collect(),
            (_, None) => Vec::new(),
        };
        TopicPolicy {
            triggerable_by: p.triggerable_by,
            grantable_views: p.grantable_views.clone(),
            // Dispatch has no bands; it shows the §6.3 default. Collect and pipe keep theirs, even `[]`.
            bands: if p.mode == TopicMode::Dispatch { vec![Band::Normal] } else { p.bands.clone() },
            strategies,
            max_listener_timeout_ms: ms(&p.max_listener_timeout_ms, bus_max_listener_ms),
            max_total_timeout_ms: ms(&p.max_total_timeout_ms, bus_max_total_ms),
            exportable: p.exportable,
            pipe_on_step_failure: p.pipe_on_step_failure.unwrap_or(OnStepFailure::Skip),
            pipe_allow_abort: p.pipe_allow_abort.unwrap_or(false),
            pipe_return_view: p.pipe_return_view.clone().unwrap_or_else(|| "full".to_owned()),
            collect_max_answer_bytes: p.collect_max_answer_bytes.unwrap_or(MAX_ANSWER_BYTES),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ValidatedEntry {
    pub decl: WakeEntry,
    pub schema: CompiledSchema,
    pub contract: EntryContract,
    pub contract_hash: Hash,
}

#[derive(Debug, Clone)]
pub struct ValidatedManifest {
    pub manifest: Manifest,
    pub bundle: Bundle,
    pub content_hash: Hash,
    pub topics: Vec<ValidatedTopic>,
    pub entries: Vec<ValidatedEntry>,
    /// Stored inertly in the slice: nothing approves or uses it.
    pub launch: Option<Launch>,
}

pub(crate) fn bad(at: &str, msg: impl std::fmt::Display) -> BusError {
    BusError::new(ErrorCode::InvalidManifest, if at.is_empty() { msg.to_string() } else { format!("{at}: {msg}") })
}

/// Re-labels an identifier or display error with its JSON path.
pub(crate) fn at_path(at: &str) -> impl Fn(BusError) -> BusError + '_ {
    move |e| BusError { message: Some(format!("{at}: {}", e.message.unwrap_or_default())), ..e }
}

/// The positions that hold data, where `null` is a value: schemas and
/// examples. Matched by position, never by member name alone, so a component
/// keyed `schema` is still checked. `*` is any array element.
const DATA_POSITIONS: &[&[&str]] = &[
    &["topics", "*", "schema"],
    &["topics", "*", "resultSchema"],
    &["topics", "*", "examples"],
    &["wakeEntries", "*", "schema"],
    &["wakeEntries", "*", "examples"],
];

/// Appendix C has no `null` member: an optional member is absent, never
/// `null` (serde would read `null` as absent). Data positions are not searched.
fn reject_null_members(v: &Value, at: &str, path: &mut Vec<String>) -> Result<(), BusError> {
    let is_data = |path: &[String]| {
        DATA_POSITIONS.iter().any(|p| {
            p.len() == path.len()
                && p.iter().zip(path).all(|(want, got)| *want == "*" && got.parse::<usize>().is_ok() || *want == got)
        })
    };
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                let xat = format!("{at}/{}", bkbus_proto::decode::escape(k));
                if x.is_null() {
                    return Err(bad(&xat, "null is not a value here; leave the member out"));
                }
                path.push(k.clone());
                if !is_data(path) {
                    reject_null_members(x, &xat, path)?;
                }
                path.pop();
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                path.push(i.to_string());
                reject_null_members(x, &format!("{at}/{i}"), path)?;
                path.pop();
            }
        }
        _ => {}
    }
    Ok(())
}

/// Deserializes a manifest-shaped value through `bkbus_proto::decode` (object
/// positions, then serde), with the JSON path of the failing member in the message.
pub(crate) fn deserialize<T: Inbound>(v: &Value) -> Result<T, BusError> {
    reject_null_members(v, "", &mut Vec::new())?;
    bkbus_proto::decode(v).map_err(|e| bad(&e.path, e.message))
}

/// The schema resources of one manifest version (§6.4): every bundle file
/// that parses under the JSON profile, whatever its suffix, plus the inline
/// schemas. A file that does not parse is kept as opaque data, and is an
/// error only when a reference reaches it (gap #10).
pub(crate) struct Resources {
    map: ResourceMap,
    unparsed: BTreeMap<String, String>,
}

impl Resources {
    pub(crate) fn from_bundle(bundle: &Bundle) -> Resources {
        let mut map = ResourceMap::new();
        let mut unparsed = BTreeMap::new();
        for (path, bytes) in bundle.files() {
            match bkbus_json::parse_bytes(bytes) {
                Ok(v) => map.insert(&format!("bundle:/{path}"), v).expect("a checked bundle path is a resource URI"),
                Err(e) => {
                    unparsed.insert(path.clone(), e.to_string());
                }
            }
        }
        Resources { map, unparsed }
    }

    /// `path` is the raw resource path, `.manifest/topic/<name>/schema` etc.
    pub(crate) fn insert_inline(&mut self, path: &str, schema: &Value) {
        self.map.insert(&format!("bundle:/{path}"), schema.clone()).expect("an inline path is a resource URI");
    }

    pub(crate) fn compile(&self, at: &str, path: &str, kind: RootKind) -> Result<CompiledSchema, BusError> {
        bkbus_schema::compile(&self.map, &format!("bundle:/{path}"), kind).map_err(|e| match e {
            SchemaError::UnresolvedRef { reference, path } => match self.unparsed.get(&path) {
                Some(err) => BusError::new(
                    ErrorCode::InvalidBundle,
                    format!("{at}: reference {} reaches bundle file {}, which is not JSON: {err}", shown(&reference), shown(&path)),
                ),
                None => bad(at, format!("unresolved reference {}: no schema at {}", shown(&reference), shown(&format!("bundle:/{path}")))),
            },
            other => bad(at, other),
        })
    }
}

fn check_examples(at: &str, examples: Option<&Vec<Value>>, schema: &CompiledSchema) -> Result<(), BusError> {
    let Some(examples) = examples else { return Ok(()) };
    if examples.len() > MAX_EXAMPLES {
        return Err(bad(&format!("{at}/examples"), format!("{} examples; at most {MAX_EXAMPLES}", examples.len())));
    }
    for (i, ex) in examples.iter().enumerate() {
        let eat = format!("{at}/examples/{i}");
        let n = serialized_len(ex);
        if n > MAX_EXAMPLE_BYTES {
            return Err(bad(&eat, format!("{n} bytes serialized; the limit is {MAX_EXAMPLE_BYTES}")));
        }
        schema
            .validate(ex, &mut StepMeter::new(STEPS_PER_INSTANCE))
            .map_err(|e| bad(&eat, format!("does not validate against the schema: {e}")))?;
    }
    Ok(())
}

/// Names first: they become resource paths. Checks the grammar, uniqueness
/// and count of topic names, and inserts the inline schemas.
pub(crate) fn add_topic_schemas(res: &mut Resources, topics: &[TopicDeclaration], max: usize) -> Result<(), BusError> {
    if topics.len() > max {
        return Err(bad("/topics", format!("{} topics; at most {max}", topics.len())));
    }
    let mut seen = BTreeSet::new();
    for (i, t) in topics.iter().enumerate() {
        let at = format!("/topics/{i}/name");
        check_identifier(IdKind::LocalName, &t.name).map_err(at_path(&at))?;
        if !seen.insert(t.name.as_str()) {
            return Err(bad(&at, format!("topic {} is declared twice", shown(&t.name))));
        }
        res.insert_inline(&format!(".manifest/topic/{}/schema", t.name), &t.schema);
        if let Some(r) = &t.result_schema {
            res.insert_inline(&format!(".manifest/topic/{}/result", t.name), r);
        }
    }
    Ok(())
}

/// Validates topic declarations (§6.2–§6.5). `prefix` forms the full name
/// (`<participant ID>/` or `owner/<automation ID>/`). Call `add_topic_schemas` first.
pub(crate) fn validate_topics(
    res: &Resources,
    topics: &[TopicDeclaration],
    prefix: &str,
    dispatch_only: bool,
) -> Result<Vec<ValidatedTopic>, BusError> {
    let mut out = Vec::with_capacity(topics.len());
    for (i, t) in topics.iter().enumerate() {
        let at = format!("/topics/{i}");
        if dispatch_only && t.mode != TopicMode::Dispatch {
            return Err(bad(&format!("{at}/mode"), "an automation declares dispatch topics only (§9.6)"));
        }
        if t.schema_version < 1 {
            return Err(bad(&format!("{at}/schemaVersion"), "must be at least 1"));
        }
        let schema = res.compile(&format!("{at}/schema"), &format!(".manifest/topic/{}/schema", t.name), RootKind::Payload)?;
        let result_schema = match (t.mode, &t.result_schema) {
            (TopicMode::Collect, Some(_)) => Some(res.compile(
                &format!("{at}/resultSchema"),
                &format!(".manifest/topic/{}/result", t.name),
                RootKind::Result,
            )?),
            (TopicMode::Collect, None) => return Err(bad(&at, "a collect topic declares a resultSchema")),
            (_, Some(_)) => return Err(bad(&format!("{at}/resultSchema"), "only a collect topic has a result schema")),
            (_, None) => None,
        };

        let fields = schema.field_names();
        let mut views = BTreeMap::new();
        for (name, list) in t.views.iter().flatten() {
            let vat = format!("{at}/views/{}", bkbus_proto::decode::escape(name));
            check_identifier(IdKind::LocalName, name).map_err(at_path(&vat))?;
            if name == "full" {
                return Err(bad(&vat, "`full` is the implicit view and cannot be declared (§5.3)"));
            }
            let mut seen = BTreeSet::new();
            for f in list {
                if !seen.insert(f) {
                    return Err(bad(&vat, format!("field {} is listed twice", shown(f))));
                }
                if !fields.contains(f) {
                    return Err(bad(&vat, format!("no top-level field {} in the schema", shown(f))));
                }
            }
            views.insert(name.clone(), list.clone());
        }
        views.insert("full".to_owned(), fields);

        check_display("doc", &t.doc, MAX_DOC).map_err(at_path(&format!("{at}/doc")))?;
        check_examples(&at, t.examples.as_ref(), &schema)?;
        let policy = resolve(&format!("{at}/policy"), t.mode, t.policy.as_ref(), &views, result_schema.as_ref())?;
        let contract_hash = topic_contract_hash(
            t.mode,
            &schema.hash(),
            result_schema.as_ref().map(|r| r.hash()).as_ref(),
            &views,
            &policy,
            &t.doc,
        );
        out.push(ValidatedTopic {
            decl: t.clone(),
            full_name: format!("{prefix}{}", t.name),
            schema,
            result_schema,
            views,
            policy,
            contract_hash,
        });
    }
    Ok(out)
}

fn add_entry_schemas(res: &mut Resources, entries: &[WakeEntry], max: usize) -> Result<(), BusError> {
    if entries.len() > max {
        return Err(bad("/wakeEntries", format!("{} wake entries; at most {max}", entries.len())));
    }
    let mut seen = BTreeSet::new();
    for (i, e) in entries.iter().enumerate() {
        let at = format!("/wakeEntries/{i}/name");
        check_identifier(IdKind::LocalName, &e.name).map_err(at_path(&at))?;
        if !seen.insert(e.name.as_str()) {
            return Err(bad(&at, format!("wake entry {} is declared twice", shown(&e.name))));
        }
        res.insert_inline(&format!(".manifest/wake/{}/schema", e.name), &e.schema);
    }
    Ok(())
}

fn validate_entries(res: &Resources, entries: &[WakeEntry]) -> Result<Vec<ValidatedEntry>, BusError> {
    let mut out = Vec::with_capacity(entries.len());
    for (i, e) in entries.iter().enumerate() {
        let at = format!("/wakeEntries/{i}");
        if e.version < 1 {
            return Err(bad(&format!("{at}/version"), "must be at least 1"));
        }
        let schema = res.compile(&format!("{at}/schema"), &format!(".manifest/wake/{}/schema", e.name), RootKind::WakeEntry)?;
        check_display("doc", &e.doc, MAX_DOC).map_err(at_path(&format!("{at}/doc")))?;
        check_examples(&at, e.examples.as_ref(), &schema)?;
        // §10.1 sets only the upper bound: 0 keeps the entry and accepts no wakes.
        if e.max_per_hour > MAX_PER_HOUR {
            return Err(bad(&format!("{at}/maxPerHour"), format!("{} is over {MAX_PER_HOUR}", e.max_per_hour)));
        }
        let contract = EntryContract {
            version: e.version,
            schema_hash: schema.hash(),
            doc_hash: doc_hash(&e.doc),
            max_per_hour: e.max_per_hour,
            activates: e.activates.unwrap_or(false),
            wakeable_by: e.wakeable_by.unwrap_or(WakeableBy::Granted),
        };
        let contract_hash = contract.contract_hash();
        out.push(ValidatedEntry { decl: e.clone(), schema, contract, contract_hash });
    }
    Ok(out)
}

/// `requests` (§11.3): only `trigger`, `wake` and `notify` are written;
/// `observe`/`respond`/`transform` are derived from subscriptions, and
/// `export`/`import` are rejected in v1 (§11.1).
pub(crate) fn validate_requests(requests: Option<&Vec<Request>>) -> Result<(), BusError> {
    for (i, r) in requests.into_iter().flatten().enumerate() {
        let at = format!("/requests/{i}");
        check_display("reason", r.reason(), MAX_REASON).map_err(at_path(&format!("{at}/reason")))?;
        match r {
            Request::Trigger { topic, .. } => {
                check_identifier(IdKind::TopicName, topic).map_err(at_path(&format!("{at}/topic")))?;
            }
            Request::Wake { target, entry_versions, .. } => {
                check_identifier(IdKind::WakeTarget, target).map_err(at_path(&format!("{at}/target")))?;
                if let Some(v) = entry_versions {
                    let vat = format!("{at}/entryVersions");
                    if v.is_empty() {
                        return Err(bad(&vat, "lists at least one version"));
                    }
                    if v.contains(&0) {
                        return Err(bad(&vat, "versions start at 1"));
                    }
                    if v.iter().collect::<BTreeSet<_>>().len() != v.len() {
                        return Err(bad(&vat, "a version is listed twice"));
                    }
                }
            }
            Request::Notify { .. } => {}
            Request::Observe { .. } | Request::Respond { .. } | Request::Transform { .. } => {
                return Err(bad(
                    &format!("{at}/capability"),
                    format!("{} is derived from subscriptions and never written in a manifest", r.capability().as_str()),
                ));
            }
            Request::Export { .. } | Request::Import { .. } => {
                return Err(bad(
                    &format!("{at}/capability"),
                    format!("{} is for bridges, which v1 does not have (§11.1)", r.capability().as_str()),
                ));
            }
        }
    }
    Ok(())
}

fn launch_field(at: &str, s: &str) -> Result<(), BusError> {
    let n = s.chars().count();
    if n == 0 || n > MAX_LAUNCH_FIELD {
        return Err(bad(at, format!("must be 1 to {MAX_LAUNCH_FIELD} characters")));
    }
    Ok(())
}

fn launch_command(at: &str, command: &[String]) -> Result<(), BusError> {
    if command.is_empty() {
        return Err(bad(at, "the command names a program"));
    }
    // Appendix C: `string[]`. The program is named; later arguments may be
    // empty (an empty option value is still an argument).
    if command[0].is_empty() {
        return Err(bad(at, "the command names a program"));
    }
    Ok(())
}

/// §10.1. Accepted inertly in the slice: validated and returned, used for nothing.
/// The §10.1 launch-target rules, for a manifest's `launch` and for the
/// target a primary component declares when pairing (08b).
pub fn validate_launch(id: &str, launch: &Launch) -> Result<(), BusError> {
    match &launch.macos {
        Some(MacLaunch::BundleId { bundle_id }) if bundle_id != id => {
            return Err(bad("/launch/macos/bundleId", "an application bundle target names a bundle ID equal to the participant ID (§10.1)"));
        }
        Some(MacLaunch::LaunchdLabel { launchd_label }) => launch_field("/launch/macos/launchdLabel", launchd_label)?,
        Some(MacLaunch::Command { command }) => launch_command("/launch/macos/command", command)?,
        _ => {}
    }
    match &launch.linux {
        Some(LinuxLaunch::Flatpak { flatpak }) => launch_field("/launch/linux/flatpak", flatpak)?,
        Some(LinuxLaunch::DbusName { dbus_name }) => launch_field("/launch/linux/dbusName", dbus_name)?,
        Some(LinuxLaunch::SystemdUnit { systemd_unit }) => launch_field("/launch/linux/systemdUnit", systemd_unit)?,
        Some(LinuxLaunch::Command { command }) => launch_command("/launch/linux/command", command)?,
        None => {}
    }
    Ok(())
}

/// `docsUrl` (Appendix C: https only). The string is kept as written (it is
/// in the content hash) and shown to the owner, so the host it shows must be
/// the host it opens, written in a canonical form: no spaces, controls or
/// backslashes (WHATWG parsing turns `\\` into `/`), and the authority as
/// written is `host[:port]` with a decimal port naming the URL's port, where
/// the host is one of:
/// - the parser's ASCII host, up to ASCII case (`Docs.Example`, `127.0.0.1`);
/// - per label, the parser's ASCII label up to ASCII case (an `xn--` label
///   included: it is shown literally, so it cannot pass for another name), or
///   the Unicode form of the parser's punycode label, compared after NFC and
///   per-character lowercasing (IDNA maps `Σ` to `σ`, not final `ς`), the
///   written and the decoded label each in one script and neither with an
///   all-ASCII UTS #39 skeleton (`BÜCHER.xn--wgv71a.example`; not a
///   Cyrillic/Latin mix, nor `аррӏе` or `ТЕСТ`, which read as ASCII words);
/// - an IPv6 literal naming the parser's address (`[2001:0db8::1]`).
///
/// So userinfo, percent-encoding, non-canonical IPv4 (`0x7f.1`), and IDNA
/// mapping (full-width or other characters that fold to something else) are
/// refused: each would let the shown host differ from the opened one.
fn docs_url_ok(url: &str) -> bool {
    use std::net::Ipv6Addr;
    use unicode_normalization::UnicodeNormalization;
    use url::Host;
    if url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // The port follows the first `:` after an IPv6 literal, if any.
    let host_end = authority.rfind(']').map_or(0, |i| i + 1);
    let (host, port) = match authority[host_end..].find(':') {
        Some(i) => (&authority[..host_end + i], Some(&authority[host_end + i + 1..])),
        None => (authority, None),
    };
    let port = match port {
        None => 443,
        Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            match p.trim_start_matches('0').parse::<u32>() {
                Ok(n) if n <= u16::MAX as u32 => n as u16,
                Err(_) if p.bytes().all(|b| b == b'0') => 0,
                _ => return false,
            }
        }
        Some(_) => return false,
    };
    let Ok(parsed) = url::Url::parse(url) else { return false };
    if parsed.scheme() != "https" || parsed.port_or_known_default() != Some(port) || host.is_empty() {
        return false;
    }
    match parsed.host() {
        Some(Host::Ipv6(addr)) => {
            host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).and_then(|h| h.parse::<Ipv6Addr>().ok()) == Some(addr)
        }
        Some(Host::Ipv4(addr)) => host == addr.to_string(),
        Some(Host::Domain(ascii)) => {
            let written: String = host.nfc().collect();
            let labels: Vec<&str> = written.split('.').collect();
            let parsed: Vec<&str> = ascii.split('.').collect();
            labels.len() == parsed.len() && labels.iter().zip(&parsed).all(|(w, a)| docs_label_ok(w, a))
        }
        None => false,
    }
}

/// One host label of `docsUrl`: `written` as in the URL (NFC), `ascii` as the
/// parser produced it.
fn docs_label_ok(written: &str, ascii: &str) -> bool {
    use unicode_normalization::UnicodeNormalization;
    use unicode_security::MixedScript;
    if written.is_ascii() {
        return written.eq_ignore_ascii_case(ascii);
    }
    let not_ascii_lookalike =
        |l: &str| l.is_single_script() && !unicode_security::skeleton(l).all(|c| c.is_ascii());
    let (unicode, errors) = idna::domain_to_unicode(ascii);
    // Lowercase per character (IDNA maps `Σ` to `σ`), then NFC again: lowercasing
    // can make a composable pair (`J` + caron → `j` + caron → `ǰ`).
    let lower: String = written.chars().flat_map(char::to_lowercase).nfc().collect();
    errors.is_ok() && lower == unicode && not_ascii_lookalike(written) && not_ascii_lookalike(&unicode)
}

/// Validates a participant manifest and its bundle (Task 5 of unit 03).
/// `limits` are the node's configured §13.7 limits (`ManifestLimits::default()`
/// is the spec's table).
pub fn validate_manifest(manifest_json: &Value, bundle: Bundle, limits: &ManifestLimits) -> Result<ValidatedManifest, BusError> {
    let max_manifest_bytes = limits.max_manifest_bytes;
    let size = serialized_len(manifest_json);
    if size > max_manifest_bytes {
        return Err(BusError::new(
            ErrorCode::TooLarge,
            format!("the manifest is {size} bytes serialized; the limit is {max_manifest_bytes}"),
        ));
    }
    check_value(manifest_json).map_err(|e| bad("", format!("not I-JSON: {e}")))?;
    let manifest: Manifest = deserialize(manifest_json)?;

    if manifest.manifest_version != 1 {
        return Err(bad("/manifestVersion", "must be 1"));
    }
    check_identifier(IdKind::ParticipantId, &manifest.id).map_err(at_path("/id"))?;
    check_display("name", &manifest.name, MAX_NAME).map_err(at_path("/name"))?;
    let label = manifest.version.chars().count();
    if label == 0 || label > MAX_VERSION_LABEL {
        return Err(bad("/version", format!("must be 1 to {MAX_VERSION_LABEL} characters")));
    }
    check_display("description", &manifest.description, MAX_DESCRIPTION).map_err(at_path("/description"))?;
    if let Some(url) = &manifest.docs_url {
        let ok = url.chars().count() <= MAX_DOCS_URL && docs_url_ok(url);
        if !ok {
            return Err(bad("/docsUrl", format!("an https:// URL with a host, at most {MAX_DOCS_URL} characters")));
        }
    }
    for (key, c) in manifest.components.iter().flatten() {
        let at = format!("/components/{}", bkbus_proto::decode::escape(key));
        if !is_local_name(key) || key == "primary" {
            return Err(bad(&at, "a component key is a lowercase name other than `primary` (§5.3)"));
        }
        check_display("name", &c.name, MAX_NAME).map_err(at_path(&format!("{at}/name")))?;
    }
    if let Some(launch) = &manifest.launch {
        validate_launch(&manifest.id, launch)?;
    }
    if manifest.listeners.as_ref().is_some_and(|l| !l.is_empty()) {
        return Err(bad("/listeners", "hosted participant listeners arrive in M2 (§20)"));
    }

    let topics = manifest.topics.as_deref().unwrap_or_default();
    let entries = manifest.wake_entries.as_deref().unwrap_or_default();
    let mut res = Resources::from_bundle(&bundle);
    add_topic_schemas(&mut res, topics, limits.max_topics)?;
    add_entry_schemas(&mut res, entries, limits.max_wake_entries)?;
    let topics = validate_topics(&res, topics, &format!("{}/", manifest.id), false)?;
    let entries = validate_entries(&res, entries)?;
    validate_requests(manifest.requests.as_ref())?;

    Ok(ValidatedManifest {
        content_hash: content_hash(manifest_json, &bundle.hash()),
        launch: manifest.launch.clone(),
        manifest,
        bundle,
        topics,
        entries,
    })
}
