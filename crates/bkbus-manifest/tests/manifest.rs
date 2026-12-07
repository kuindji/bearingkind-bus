#![cfg(feature = "testing")]

use std::collections::BTreeMap;

use bkbus_manifest::testing::*;
use bkbus_manifest::*;
use bkbus_proto::{BusError, ErrorCode, Launch, MacLaunch};
use serde_json::{Value, json};

fn c1() -> (Value, Bundle) {
    participant_fixture("tasktray")
}

fn with_files(b: &Bundle, extra: &[(&str, &[u8])]) -> Bundle {
    let mut files = b.files().clone();
    for (p, d) in extra {
        files.insert((*p).to_owned(), d.to_vec());
    }
    Bundle::from_files(files, &BundleLimits::default()).unwrap()
}

fn err(m: &Value, b: &Bundle) -> BusError {
    match validate_manifest(m, b.clone(), &ManifestLimits::default()) {
        Ok(_) => panic!("must be rejected: {m}"),
        Err(e) => e,
    }
}

fn manifest_err(m: &Value, b: &Bundle) -> String {
    let e = err(m, b);
    assert_eq!(e.code, ErrorCode::InvalidManifest, "{e}");
    e.message.unwrap()
}

fn field(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}

/// A minimal participant with one topic of the given mode.
fn one_topic(mode: &str, extra: Value) -> Value {
    let mut topic = json!({
        "name": "t", "mode": mode, "schemaVersion": 1,
        "schema": {"type": "object", "additionalProperties": false, "properties": {"q": field("Query."), "r": field("R.")}},
        "views": {"just-q": ["q"]},
        "doc": "A topic."
    });
    for (k, v) in extra.as_object().unwrap() {
        topic[k] = v.clone();
    }
    json!({"manifestVersion": 1, "id": "com.example.app", "name": "App", "version": "1", "description": "d", "topics": [topic]})
}

fn ok_one(mode: &str, extra: Value) -> ValidatedManifest {
    validate_manifest(&one_topic(mode, extra), Bundle::default(), &ManifestLimits::default()).unwrap()
}

#[test]
fn c1_validates() {
    let (m, b) = c1();
    let v = validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
    assert_eq!(v.topics.len(), 2);
    assert_eq!(v.entries.len(), 1);
    let created = &v.topics[0];
    assert_eq!(created.full_name, "com.bearingkind.tasktray/task.created");
    assert_eq!(created.views["summary"], ["taskId", "title", "attributes", "revision"]);
    let mut full = created.views["full"].clone();
    full.sort();
    assert_eq!(full, ["attributes", "createdAt", "notes", "revision", "taskId", "title"]);
    assert_eq!(v.entries[0].contract.max_per_hour, 60);
    assert!(!v.entries[0].contract.activates);
    assert_eq!(v.manifest.id, "com.bearingkind.tasktray");
}

#[test]
fn c1_launch_kept_inert() {
    let (m, b) = c1();
    let v = validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
    assert_eq!(
        v.launch,
        Some(Launch { macos: Some(MacLaunch::BundleId { bundle_id: "com.bearingkind.tasktray".into() }), linux: None })
    );
}

#[test]
fn fixture_hashes_frozen() {
    let read = |p: std::path::PathBuf| bkbus_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap();
    let mut checked = 0;
    for kind in ["participants", "automations"] {
        let mut names: Vec<_> = std::fs::read_dir(fixtures_dir().join(kind))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        for name in names {
            let exp = fixtures_dir().join(kind).join(&name).join("expected.json");
            if !exp.exists() {
                continue;
            }
            let want = read(exp);
            if kind == "participants" {
                let (m, b) = participant_fixture(&name);
                assert_eq!(b.hash().to_string(), want["bundleHash"], "{name} bundle hash");
                let v = validate_manifest(&m, b, &ManifestLimits::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(v.content_hash.to_string(), want["contentHash"], "{name} content hash");
            } else {
                assert_eq!(automation_fixture(&name).hash().to_string(), want["contentHash"], "{name}");
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 11, "5 participants and 6 automations carry expected.json");
}

#[test]
fn c1_schema_matches_schema_vector() {
    let dir = fixtures_dir();
    let a = std::fs::read(dir.join("participants/tasktray/schemas/task.json")).unwrap();
    let b = std::fs::read(dir.join("../vectors/schema/c1/task.json")).unwrap();
    assert_eq!(a, b);
    let (m, _) = c1();
    let update = bkbus_json::parse_bytes(&std::fs::read(dir.join("../vectors/schema/c1/task.update.json")).unwrap()).unwrap();
    assert_eq!(m["wakeEntries"][0]["schema"], update);
}

#[test]
fn missing_bundle_schema() {
    let (m, _) = c1();
    let msg = manifest_err(&m, &Bundle::default());
    assert!(msg.contains("bundle:/schemas/task.json"), "{msg}");
}

#[test]
fn unreferenced_malformed_json_accepted() {
    let (m, b) = c1();
    let base = validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap().content_hash;
    let b2 = with_files(&b, &[("notes/broken.json", br#"{"a":"#)]);
    let v = validate_manifest(&m, b2, &ManifestLimits::default()).unwrap();
    assert!(v.bundle.files().contains_key("notes/broken.json"));
    assert_ne!(v.content_hash, base, "the file counts in the content hash");
}

#[test]
fn referenced_malformed_json_rejected() {
    let (m, b) = c1();
    let b2 = with_files(&b, &[("schemas/task.json", br#"{"type":"#)]);
    let e = err(&m, &b2);
    assert_eq!(e.code, ErrorCode::InvalidBundle, "{e}");
    assert!(e.message.unwrap().contains("schemas/task.json"));
}

#[test]
fn schema_file_without_json_suffix() {
    let (mut m, b) = c1();
    m["topics"][0]["schema"] = json!({"$ref": "/schemas/task.schema"});
    let task = b.get("schemas/task.json").unwrap().to_vec();
    let v = validate_manifest(&m, with_files(&b, &[("schemas/task.schema", &task)]), &ManifestLimits::default()).unwrap();
    assert_eq!(v.topics[0].schema.field_names().len(), 6);
}

#[test]
fn listeners_rejected_in_slice() {
    let (mut m, b) = c1();
    m["listeners"] = json!([{"id": "l", "module": "a.js", "subscribe": []}]);
    let msg = manifest_err(&m, &b);
    assert!(msg.contains("M2"), "{msg}");
}

#[test]
fn export_request_rejected() {
    let (mut m, b) = c1();
    m["requests"] = json!([{"capability": "export", "topic": "a.b/c", "view": "full", "reason": "r"}]);
    manifest_err(&m, &b);
    m["requests"] = json!([{"capability": "import", "remoteTopic": "a.b/c", "view": "full", "reason": "r"}]);
    manifest_err(&m, &b);
}

#[test]
fn observe_request_rejected() {
    let (mut m, b) = c1();
    m["requests"] = json!([{"capability": "observe", "topic": "a.b/c", "view": "full", "reason": "r"}]);
    let msg = manifest_err(&m, &b);
    assert!(msg.contains("derived"), "{msg}");
}

#[test]
fn requests_checked() {
    let (mut m, b) = c1();
    m["requests"] = json!([
        {"capability": "trigger", "topic": "com.x.y/t", "reason": "r"},
        {"capability": "wake", "target": "dev.taskflow/agent.run", "entryVersions": [1, 2], "reason": "r"},
        {"capability": "wake", "target": "dev.taskflow/other.run", "entryVersions": [1, 1], "reason": "r"},
        {"capability": "notify", "reason": "r"}
    ]);
    // A repeated version is membership, not an error (Sol 03 round 30 #3).
    validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap();
    for bad in [
        json!({"capability": "wake", "target": "owner/x/y", "reason": "r"}),
        json!({"capability": "wake", "target": "a.b/c", "entryVersions": [], "reason": "r"}),
        json!({"capability": "wake", "target": "a.b/c", "entryVersions": [0], "reason": "r"}),
        json!({"capability": "trigger", "topic": "nope", "reason": "r"}),
        json!({"capability": "notify", "reason": "x".repeat(201)}),
        json!({"capability": "notify"}),
    ] {
        m["requests"] = json!([bad]);
        manifest_err(&m, &b);
    }
}

#[test]
fn view_unknown_field() {
    let (mut m, b) = c1();
    m["topics"][0]["views"]["summary"] = json!(["taskId", "nope"]);
    let msg = manifest_err(&m, &b);
    assert!(msg.contains("nope"), "{msg}");
}

#[test]
fn view_named_full_rejected() {
    let (mut m, b) = c1();
    m["topics"][0]["views"]["full"] = json!(["taskId"]);
    manifest_err(&m, &b);
}

#[test]
fn grantable_views_default_recorded() {
    let (mut m, b) = c1();
    m["topics"][0].as_object_mut().unwrap().remove("policy");
    let v = validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
    let form = v.topics[0].policy.declared_form();
    // Omitted fixed defaults are recorded symbolically (§6.5); the effective value is still applied.
    assert_eq!(form["grantableViews"], json!("default"));
    assert_eq!(form["triggerableBy"], json!("default"));
    assert_eq!(form["exportable"], json!("default"));
    let effective = &v.topics[0].policy.grantable_views;
    assert_eq!(serde_json::to_value(effective).unwrap(), json!({"observe": ["full", "summary"]}));
    // A grantableViews entry for another capability than the topic's own (or export) is refused.
    let (mut m, b) = c1();
    m["topics"][0]["policy"]["grantableViews"] = json!({"respond": ["full"]});
    manifest_err(&m, &b);
    m["topics"][0]["policy"]["grantableViews"] = json!({"observe": ["nope"]});
    manifest_err(&m, &b);
    m["topics"][0]["policy"]["grantableViews"] = json!({"observe": ["full"], "export": ["summary"]});
    validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
}

#[test]
fn timeouts_default_bus_max() {
    let (m, b) = c1();
    let v = validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
    let form = v.topics[0].policy.declared_form();
    assert_eq!(form["maxListenerTimeoutMs"], json!("bus-max"));
    assert!(form.get("maxTotalTimeoutMs").is_none(), "not a dispatch key");
    let collect = ok_one("collect", json!({"resultSchema": {"type": "array"}}));
    let form = collect.topics[0].policy.declared_form();
    assert_eq!(form["maxTotalTimeoutMs"], json!("bus-max"));
    assert_eq!(form["strategies"], json!("all-compatible"));
    assert_eq!(form["bands"], json!("default"));
    assert_eq!(form["collect.maxAnswerBytes"], json!("default"));
    // §6.3: only an upper bound; an explicit 0 is kept and shown as declared.
    let zero = ok_one("collect", json!({"resultSchema": {"type": "array"}, "policy": {"collect.maxAnswerBytes": 0}}));
    assert_eq!(zero.topics[0].policy.collect_max_answer_bytes, Some(0));
    assert_eq!(zero.topics[0].policy.declared_form()["collect.maxAnswerBytes"], json!(0));
    manifest_err(&one_topic("collect", json!({"resultSchema": {"type": "array"}, "policy": {"collect.maxAnswerBytes": 65537}})), &Bundle::default());
    assert_eq!(collect.topics[0].policy.bands, vec![bkbus_proto::Band::Normal]);
    let declared = ok_one("dispatch", json!({"policy": {"maxListenerTimeoutMs": 300}}));
    assert_eq!(declared.topics[0].policy.declared_form()["maxListenerTimeoutMs"], json!(300));
    // Declared timeouts are caps; the bus maximum (§8.5) is applied at run time and may be raised.
    manifest_err(&one_topic("dispatch", json!({"policy": {"maxListenerTimeoutMs": 0}})), &Bundle::default());
    let big = ok_one("dispatch", json!({"policy": {"maxListenerTimeoutMs": 5001}}));
    assert_eq!(big.topics[0].policy.declared_form()["maxListenerTimeoutMs"], json!(5001));
    ok_one("pipe", json!({"policy": {"maxTotalTimeoutMs": 10001}}));
    ok_one("dispatch", json!({"policy": {"maxListenerTimeoutMs": 4294967296u64}}));
    manifest_err(&one_topic("pipe", json!({"policy": {"maxTotalTimeoutMs": 0}})), &Bundle::default());
}

#[test]
fn strategies_merge_needs_object_result() {
    let m = one_topic("collect", json!({"resultSchema": {"type": "array"}, "policy": {"strategies": ["merge"]}}));
    let msg = manifest_err(&m, &Bundle::default());
    assert!(msg.contains("merge"), "{msg}");
    ok_one("collect", json!({"resultSchema": {"type": "array"}, "policy": {"strategies": ["concat", "all"]}}));
    ok_one("collect", json!({"resultSchema": {"type": "object"}, "policy": {"strategies": ["merge", "first"]}}));
    for result in [
        json!({"type": "object", "anyOf": [{"required": ["a"]}, {"required": ["b"]}]}),
        json!({"type": ["object", "null"]}),
    ] {
        let m = one_topic("collect", json!({"resultSchema": result, "policy": {"strategies": ["merge"]}}));
        manifest_err(&m, &Bundle::default());
    }
    // a root alias is resolved first (§8.3)
    let m = one_topic(
        "collect",
        json!({"resultSchema": {"$ref": "/schemas/r.json"}, "policy": {"strategies": ["concat"]}}),
    );
    let b = Bundle::from_files(BTreeMap::from([("schemas/r.json".to_owned(), br#"{"type":"array"}"#.to_vec())]), &BundleLimits::default()).unwrap();
    validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
    // a collect topic needs a result schema, and only a collect topic may have one
    manifest_err(&one_topic("collect", json!({})), &Bundle::default());
    manifest_err(&one_topic("dispatch", json!({"resultSchema": {"type": "array"}})), &Bundle::default());
}

#[test]
fn abort_needs_allow_abort() {
    let m = one_topic("pipe", json!({"policy": {"pipe.onStepFailure": "abort"}}));
    let msg = manifest_err(&m, &Bundle::default());
    assert!(msg.contains("allowAbort"), "{msg}");
    let v = ok_one("pipe", json!({"policy": {"pipe.onStepFailure": "abort", "pipe.allowAbort": true, "pipe.returnView": "just-q"}}));
    let form = v.topics[0].policy.declared_form();
    assert_eq!(form["pipe.returnView"], json!("just-q"));
    let v = ok_one("pipe", json!({}));
    let form = v.topics[0].policy.declared_form();
    assert_eq!((&form["pipe.onStepFailure"], &form["pipe.allowAbort"], &form["pipe.returnView"]), (&json!("default"), &json!("default"), &json!("default")));
    let p = &v.topics[0].policy;
    assert_eq!((p.pipe_on_step_failure, p.pipe_allow_abort, p.pipe_return_view.as_deref()), (Some(bkbus_proto::OnStepFailure::Skip), Some(false), Some("full")));
    manifest_err(&one_topic("pipe", json!({"policy": {"pipe.returnView": "nope"}})), &Bundle::default());
}

#[test]
fn pipe_key_on_dispatch_rejected() {
    for policy in [
        json!({"pipe.allowAbort": false}),
        json!({"bands": ["normal"]}),
        json!({"strategies": ["all"]}),
        json!({"collect.maxAnswerBytes": 10}),
        json!({"maxTotalTimeoutMs": 10}),
    ] {
        let m = one_topic("dispatch", json!({"policy": policy}));
        manifest_err(&m, &Bundle::default());
    }
    // An optional member is absent, never null.
    let msg = manifest_err(&one_topic("pipe", json!({"resultSchema": null})), &Bundle::default());
    assert!(msg.starts_with("/topics/0/resultSchema"), "{msg}");
    let (mut m, b) = c1();
    m["docsUrl"] = Value::Null;
    manifest_err(&m, &b);
    // null inside schema data is a value
    let m = one_topic("dispatch", json!({"schema": {"type": "object", "additionalProperties": false,
        "properties": {"q": {"enum": ["a", null], "description": "Q."}, "r": field("R.")}}, "examples": [{"q": null}]}));
    validate_manifest(&m, Bundle::default(), &ManifestLimits::default()).unwrap();
    manifest_err(&one_topic("pipe", json!({"policy": {"strategies": ["all"]}})), &Bundle::default());
    manifest_err(&one_topic("collect", json!({"resultSchema": {"type": "array"}, "policy": {"pipe.allowAbort": true}})), &Bundle::default());
}

#[test]
fn example_must_validate() {
    let (mut m, b) = c1();
    m["wakeEntries"][0]["examples"] = json!([{"taskId": "t", "status": "done", "expectedRevision": 3}]);
    validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap();
    m["wakeEntries"][0]["examples"] = json!([{"taskId": "t", "status": "lost", "expectedRevision": 3}]);
    let msg = manifest_err(&m, &b);
    assert!(msg.contains("/wakeEntries/0/examples/0"), "{msg}");
    let (mut m, b) = c1();
    m["topics"][1]["examples"] = json!([{"taskId": "t"}]);
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    let ok = json!({"taskId": "t", "status": "done", "expectedRevision": 0});
    m["wakeEntries"][0]["examples"] = json!([ok, ok, ok, ok]);
    manifest_err(&m, &b);
}

#[test]
fn example_over_4kib_rejected() {
    let (mut m, b) = c1();
    // 4 096 bytes serialized is allowed, 4 097 is not.
    let overhead = bkbus_json::serialized_len(&json!({"taskId": "", "status": "done", "expectedRevision": 0}));
    let at = |n: usize| json!({"taskId": "x".repeat(n - overhead), "status": "done", "expectedRevision": 0});
    m["wakeEntries"][0]["examples"] = json!([at(4096)]);
    validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap();
    m["wakeEntries"][0]["examples"] = json!([at(4097)]);
    let msg = manifest_err(&m, &b);
    assert!(msg.contains("4097"), "{msg}");
}

#[test]
fn max_per_hour_3601_rejected() {
    let (mut m, b) = c1();
    for ok in [3600, 0] {
        // §10.1: "at most 3 600"; 0 stops new wakes while keeping the entry.
        m["wakeEntries"][0]["maxPerHour"] = json!(ok);
        validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap();
    }
    for bad in [json!(3601), json!(-1), json!(1.5)] {
        m["wakeEntries"][0]["maxPerHour"] = json!(bad);
        manifest_err(&m, &b);
    }
}

#[test]
fn launch_bundle_id_must_equal_id() {
    let (mut m, b) = c1();
    m["launch"] = json!({"macos": {"bundleId": "com.bearingkind.other"}});
    manifest_err(&m, &b);
    m["launch"] = json!({"macos": {"launchdLabel": "com.bearingkind.tasktray.agent"}, "linux": {"flatpak": "com.bearingkind.TaskTray"}});
    let v = validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
    assert!(v.launch.unwrap().linux.is_some());
}

#[test]
fn launch_empty_command_rejected() {
    let (mut m, b) = c1();
    for bad in [
        json!({"macos": {"command": []}}),
        json!({"macos": {"command": [""]}}),
        json!({"linux": {"command": ["", "x"]}}),
        json!({"linux": {"systemdUnit": ""}}),
        json!({"linux": {"dbusName": "x".repeat(257)}}),
    ] {
        m["launch"] = bad;
        manifest_err(&m, &b);
    }
    m["launch"] = json!({"linux": {"command": ["/usr/bin/tasktray", "--bus"]}});
    validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
}

#[test]
fn docs_url_http_rejected() {
    let (mut m, b) = c1();
    for bad in [
        json!("http://bearingkind.com/x"),
        json!("https://"),
        json!("https://?x"),
        json!("https:///path"),
        json!("https://bearingkind.com@evil.example/"),
        json!("https://\\docs.example/"),
        json!("https://docs.example\\@evil.example/"),
        json!("https://docs.example:8443x/"),
        json!("https://docs.example:99999/"),
        json!("https://[::1]x/"),
        json!("https://docs.example:/"),
        json!("https://user@docs.example/"),
        json!("https://docs.example:443:443/"),
        json!("https://[::1/"),
        json!("https://%64ocs.example/"),
        json!("https://0x7f.1/"),
        json!("https://127.1/"),
        json!("https://\u{ff44}ocs.example/"),
        json!("https://\u{0430}pple.com/"),
        json!("https://\u{0430}\u{0440}\u{0440}\u{04cf}\u{0435}.com/"),
        json!("https://\u{0422}\u{0415}\u{0421}\u{0422}.example/"),
        json!("https://xn--bcher-kva.example\u{3002}/"),
        json!("https:///docs.example/"),
        json!("https://a b"),
        json!(format!("https://{}", "a".repeat(2041))),
    ] {
        m["docsUrl"] = bad;
        manifest_err(&m, &b);
    }
    for good in [format!("https://{}", "a".repeat(2040)), "https://Docs.Example/x?y#z".into(), "https://docs.example:443/".into(), "https://docs.example:8443/".into(),
        "https://[2001:0db8:0:0:0:0:0:1]/guide".into(), "https://docs.example:0443/guide".into(), "https://127.0.0.1/".into(),
        "https://docs.example:000443/guide".into(), "https://b\u{fc}cher.example/".into(), "https://[::1]:8443/".into(),
"https://bu\u{308}cher.example/".into(), "https://J\u{30c}urnal.example/".into(), "https://B\u{dc}CHER.xn--wgv71a.example/".into(), "https://\u{0394}\u{039f}\u{039a}\u{0399}\u{039c}\u{0397}\u{03a3}-1.example/".into(), "https://xn--bcher-kva.example/".into(), "https://B\u{fc}cher.example/".into(), "https://\u{043f}\u{0440}\u{0438}\u{043c}\u{0435}\u{0440}.example/".into(), "https://\u{65e5}\u{672c}.example/".into()] {
        m["docsUrl"] = json!(good);
        validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap_or_else(|e| panic!("{good}: {e}"));
    }
}

#[test]
fn name_65_rejected() {
    let (mut m, b) = c1();
    m["name"] = json!("é".repeat(64));
    validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap();
    m["name"] = json!("é".repeat(65));
    let msg = manifest_err(&m, &b);
    assert!(msg.starts_with("/name"), "{msg}");
    let (mut m, b) = c1();
    m["description"] = json!("d".repeat(501));
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    m["topics"][0]["doc"] = json!("d".repeat(2001));
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    m["version"] = json!("");
    manifest_err(&m, &b);
    m["version"] = json!("v".repeat(65));
    manifest_err(&m, &b);
}

#[test]
fn manifest_over_256kib_too_large() {
    let (mut m, b) = c1();
    m["description"] = json!("d".repeat(300_000));
    assert_eq!(err(&m, &b).code, ErrorCode::TooLarge);
}

#[test]
fn header_and_component_rules() {
    let (mut m, b) = c1();
    m["manifestVersion"] = json!(2);
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    m["id"] = json!("tasktray");
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    m["components"]["primary"] = json!({"name": "x"});
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    m["components"]["CLI"] = json!({"name": "x"});
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    m["extra"] = json!(1);
    let msg = manifest_err(&m, &b);
    assert!(msg.contains("extra"), "{msg}");
    let (mut m, b) = c1();
    m["topics"][0]["views"]["summary"] = json!(["taskId", "taskId"]);
    manifest_err(&m, &b);
}

#[test]
fn topic_and_entry_names() {
    let (mut m, b) = c1();
    m["topics"][1]["name"] = json!("task.created");
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    m["topics"][0]["name"] = json!("Task");
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    let e = m["wakeEntries"][0].clone();
    m["wakeEntries"] = json!([e, e]);
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    m["topics"][0]["schemaVersion"] = json!(0);
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    m["wakeEntries"][0]["version"] = json!(0);
    manifest_err(&m, &b);
}

#[test]
fn topic_root_rule_applies_to_payloads_only() {
    // C.1's wake entry has fields without descriptions: fine for a wake entry (amendment 0004) ...
    let (m, b) = c1();
    validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
    // ... but not for a topic.
    let m = one_topic("dispatch", json!({"schema": {"type": "object", "additionalProperties": false, "properties": {"q": {"type": "string"}}}, "views": {}}));
    manifest_err(&m, &Bundle::default());
}

#[test]
fn too_many_topics() {
    let topics: Vec<Value> = (0..65).map(|i| one_topic("dispatch", json!({"name": format!("t{i}")}))["topics"][0].clone()).collect();
    let mut m = one_topic("dispatch", json!({}));
    m["topics"] = Value::Array(topics[..64].to_vec());
    validate_manifest(&m, Bundle::default(), &ManifestLimits::default()).unwrap();
    m["topics"] = Value::Array(topics);
    manifest_err(&m, &Bundle::default());
}

#[test]
fn empty_view_allowed() {
    // §6.2 only requires that every named field exists.
    let v = ok_one("dispatch", json!({"views": {"none": []}}));
    assert_eq!(v.topics[0].views["none"], Vec::<String>::new());
}

#[test]
fn catalogue_policy_fills_every_field() {
    let v = ok_one("dispatch", json!({"policy": {"maxListenerTimeoutMs": 300}}));
    let p = serde_json::to_value(v.topics[0].catalogue_policy(5000, 10000)).unwrap();
    assert_eq!(p, json!({
        "triggerableBy": "publisher-only", "grantableViews": {"observe": ["full", "just-q"]},
        "bands": ["normal"], "strategies": [], "maxListenerTimeoutMs": 300, "maxTotalTimeoutMs": 10000,
        "exportable": false, "pipe.onStepFailure": "skip", "pipe.allowAbort": false, "pipe.returnView": "full",
        "collect.maxAnswerBytes": 65536
    }));
    let c = ok_one("collect", json!({"resultSchema": {"type": "array"}}));
    let p = c.topics[0].catalogue_policy(4000, 9000);
    assert_eq!(serde_json::to_value(&p.strategies).unwrap(), json!(["all", "first", "last", "firstNonEmpty", "concat"]));
    assert_eq!((p.max_listener_timeout_ms, p.max_total_timeout_ms), (4000, 9000));
}

#[test]
fn explicit_default_is_a_policy_change() {
    // §6.5: "compared as declared": writing a default out changes the declared policy.
    let (m, b) = c1();
    let omitted = validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap().topics.remove(1);
    let mut m2 = m.clone();
    m2["topics"][1]["policy"]["triggerableBy"] = json!("publisher-only");
    let explicit = validate_manifest(&m2, b, &ManifestLimits::default()).unwrap().topics.remove(1);
    assert_eq!(omitted.policy.triggerable_by, explicit.policy.triggerable_by);
    assert_ne!(omitted.policy.declared_form(), explicit.policy.declared_form());
    assert_ne!(omitted.contract_hash, explicit.contract_hash);
}

#[test]
fn catalogue_keeps_empty_bands() {
    let v = ok_one("collect", json!({"resultSchema": {"type": "array"}, "policy": {"bands": []}}));
    assert!(v.topics[0].catalogue_policy(5000, 10000).bands.is_empty());
}

#[test]
fn positional_arrays_are_not_objects() {
    let msg = manifest_err(&json!([1, "com.example.app", "Example", "1", "Description"]), &Bundle::default());
    assert!(msg.contains("object"), "{msg}");
    let mut m = one_topic("dispatch", json!({}));
    m["topics"][0] = json!(["t", "dispatch", 1, {"type": "object"}, null, null, null, "doc"]);
    let msg = manifest_err(&m, &Bundle::default());
    assert!(msg.starts_with("/topics/0"), "{msg}");
    let (mut m, b) = c1();
    m["launch"]["macos"] = json!(["com.bearingkind.tasktray"]);
    manifest_err(&m, &b);
    let (mut m, b) = c1();
    m["topics"][0]["policy"] = json!([]);
    manifest_err(&m, &b);
}

#[test]
fn null_member_pointer_is_escaped() {
    let mut m = one_topic("dispatch", json!({}));
    m["topics"][0]["views"] = json!({"a/b~c": null});
    let msg = manifest_err(&m, &Bundle::default());
    assert!(msg.starts_with("/topics/0/views/a~1b~0c"), "{msg}");
    m["topics"][0]["views"] = json!({"a/b~c": []});
    let msg = manifest_err(&m, &Bundle::default());
    assert!(msg.starts_with("/topics/0/views/a~1b~0c"), "identifier check: {msg}");
}

#[test]
fn launch_rules_callable_alone() {
    // 08b checks a pairing's launch target with the same function.
    let ok: bkbus_proto::Launch = serde_json::from_value(json!({"macos": {"bundleId": "com.example.app"}})).unwrap();
    validate_launch("com.example.app", &ok).unwrap();
    let other: bkbus_proto::Launch = serde_json::from_value(json!({"macos": {"bundleId": "com.example.other"}})).unwrap();
    assert_eq!(validate_launch("com.example.app", &other).unwrap_err().code, bkbus_proto::ErrorCode::InvalidManifest);
}

#[test]
fn launch_command_may_pass_empty_arguments() {
    // Appendix C: `string[]`; only the program must be named.
    let (mut m, b) = c1();
    m["launch"] = json!({"macos": {"command": ["/opt/example/consumer", "--label", ""]}});
    validate_manifest(&m, b, &ManifestLimits::default()).unwrap();
}

#[test]
fn manifest_size_limit_is_the_callers() {
    // §13.7: owner-configurable. A manifest over the default passes a raised limit.
    // 32 topics with three ~3 KB examples each: about 290 KB, over the 256 KiB default.
    let mut m = one_topic("dispatch", json!({}));
    let topic = m["topics"][0].clone();
    let example = json!({"q": "x".repeat(3000)});
    m["topics"] = (0..32)
        .map(|i| {
            let mut t = topic.clone();
            t["name"] = json!(format!("t{i}"));
            t["examples"] = json!([example, example, example]);
            t
        })
        .collect();
    let size = serde_json::to_vec(&m).unwrap().len();
    assert!(size > MAX_MANIFEST_BYTES, "{size}");
    let err = validate_manifest(&m, Bundle::default(), &ManifestLimits::default()).unwrap_err();
    assert_eq!(err.code, bkbus_proto::ErrorCode::TooLarge);
    validate_manifest(&m, Bundle::default(), &ManifestLimits { max_manifest_bytes: 512 * 1024, ..Default::default() }).unwrap();
}

#[test]
fn topic_count_limit_is_the_callers() {
    // §13.7: 64 topics per participant by default, owner-configurable.
    let mut m = one_topic("dispatch", json!({}));
    let topic = m["topics"][0].clone();
    m["topics"] = (0..65)
        .map(|i| {
            let mut t = topic.clone();
            t["name"] = json!(format!("t{i}"));
            t
        })
        .collect();
    let msg = manifest_err(&m, &Bundle::default());
    assert!(msg.starts_with("/topics"), "{msg}");
    let raised = ManifestLimits { max_topics: 128, ..Default::default() };
    assert_eq!(validate_manifest(&m, Bundle::default(), &raised).unwrap().topics.len(), 65);
}

#[test]
fn null_is_refused_under_a_member_named_like_data() {
    // A component keyed `schema` is a component, not schema data.
    let (mut m, b) = c1();
    m["components"] = json!({"schema": {"name": "CLI", "macosSigningIdentifier": null}});
    let msg = manifest_err(&m, &b);
    assert!(msg.starts_with("/components/schema/macosSigningIdentifier"), "{msg}");
    // Schema data keeps its nulls (a const or enum may be null).
    let v = ok_one("dispatch", json!({"schema": {"type": "object", "additionalProperties": false,
        "properties": {"q": {"enum": ["a", null], "description": "Q."}}}, "views": {}}));
    assert_eq!(v.topics.len(), 1);
}

#[test]
fn wake_entry_count_limit_is_the_callers() {
    let (mut m, b) = c1();
    let entry = m["wakeEntries"][0].clone();
    m["wakeEntries"] = (0..33)
        .map(|i| {
            let mut e = entry.clone();
            e["name"] = json!(format!("e{i}"));
            e
        })
        .collect();
    let msg = manifest_err(&m, &b);
    assert!(msg.starts_with("/wakeEntries"), "{msg}");
    let raised = ManifestLimits { max_wake_entries: 64, ..Default::default() };
    assert_eq!(validate_manifest(&m, b, &raised).unwrap().entries.len(), 33);
}

#[test]
fn versions_capped_at_u32() {
    // Appendix D.1 types versions u32, so u32::MAX is the largest version and
    // the next integer is refused (spec-gaps #72; Sol 03 rounds 35-36).
    let max = u32::MAX as u64;
    let (mut m, b) = c1();
    m["topics"][0]["schemaVersion"] = json!(max);
    m["wakeEntries"][0]["version"] = json!(max);
    m["requests"] = json!([{"capability": "wake", "target": "a.b/c", "entryVersions": [max], "reason": "r"}]);
    let v = validate_manifest(&m, b.clone(), &ManifestLimits::default()).unwrap();
    assert_eq!(v.topics[0].decl.schema_version, u32::MAX);
    assert_eq!(v.entries[0].contract.version, u32::MAX);
    for (path, val) in [("schemaVersion", 0), ("version", 1), ("entryVersions", 2)] {
        let (mut m, b) = c1();
        match val {
            0 => m["topics"][0][path] = json!(max + 1),
            1 => m["wakeEntries"][0][path] = json!(max + 1),
            _ => m["requests"] = json!([{"capability": "wake", "target": "a.b/c", "entryVersions": [max + 1], "reason": "r"}]),
        }
        manifest_err(&m, &b);
    }
}
