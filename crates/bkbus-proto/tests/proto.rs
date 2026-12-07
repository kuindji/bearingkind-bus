use std::path::PathBuf;
use std::str::FromStr;

use bkbus_proto::*;
use serde_json::{Value, json};

fn fixture(rel: &str) -> Value {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/fixtures").join(rel);
    bkbus_json::parse_bytes(&std::fs::read(&p).unwrap()).unwrap()
}

const B4: [(ErrorCode, &str, i32); 21] = [
    (ErrorCode::UnsupportedVersion, "unsupported-version", -32001),
    (ErrorCode::NotPaired, "not-paired", -32002),
    (ErrorCode::IdentityMismatch, "identity-mismatch", -32003),
    (ErrorCode::NotPermitted, "not-permitted", -32004),
    (ErrorCode::NotGranted, "not-granted", -32010),
    (ErrorCode::PolicyForbids, "policy-forbids", -32011),
    (ErrorCode::InvalidPayload, "invalid-payload", -32020),
    (ErrorCode::InvalidManifest, "invalid-manifest", -32021),
    (ErrorCode::InvalidBundle, "invalid-bundle", -32022),
    (ErrorCode::ImmutableVersion, "immutable-version", -32023),
    (ErrorCode::TooLarge, "too-large", -32024),
    (ErrorCode::SchemaVersionConflict, "schema-version-conflict", -32025),
    (ErrorCode::RateLimited, "rate-limited", -32030),
    (ErrorCode::Overloaded, "overloaded", -32031),
    (ErrorCode::HopLimit, "hop-limit", -32032),
    (ErrorCode::KvQuotaExceeded, "kv-quota-exceeded", -32033),
    (ErrorCode::UnknownTopic, "unknown-topic", -32040),
    (ErrorCode::UnknownEntry, "unknown-entry", -32041),
    (ErrorCode::NotRunning, "not-running", -32044),
    (ErrorCode::ParticipantDisabled, "participant-disabled", -32050),
    (ErrorCode::BusPaused, "bus-paused", -32051),
];

#[test]
fn error_codes_match_b4() {
    for (code, s, n) in B4 {
        assert_eq!(code.as_str(), s);
        assert_eq!(code.rpc_code(), n, "{s}");
        assert_eq!(ErrorCode::from_str(s).unwrap(), code);
        assert_eq!(serde_json::to_value(code).unwrap(), json!(s));
    }
    let mut all: Vec<_> = ErrorCode::ALL.to_vec();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 21);
    assert!(ErrorCode::from_str("bus-unavailable").is_err(), "client-side only, never sent by the bus");
}

#[test]
fn masked_error_is_fixed() {
    let triple: (i32, String, Value) = BusError::masked().into();
    assert_eq!(triple, (-32010, "not granted".to_owned(), json!({"code": "not-granted"})));
    assert_eq!(BusError::masked().data, None);
}

#[test]
fn error_triple_keeps_data() {
    let e = BusError::new(ErrorCode::RateLimited, "slow down").with_data("retryAfterMs", json!(500));
    let (n, m, d): (i32, String, Value) = e.into();
    assert_eq!((n, m.as_str()), (-32030, "slow down"));
    assert_eq!(d, json!({"code": "rate-limited", "retryAfterMs": 500}));
}

#[test]
fn error_wire_round_trip() {
    for (code, _, _) in B4 {
        let e = BusError::new(code, format!("m-{}", code.as_str()));
        let back = BusError::from_wire(BusErrorWire::from(&e));
        assert_eq!((back.code, back.message), (code, e.message.clone()));
    }
    let odd = BusError::from_wire(BusErrorWire { code: "made-up".into(), message: None });
    assert_eq!(odd.code, ErrorCode::NotPermitted);
    assert_eq!(odd.data, Some(json!({"wireCode": "made-up"})));
}

#[test]
fn manifest_rejects_unknown_field() {
    let mut m = fixture("participants/tasktray/manifest.json");
    m["extra"] = json!(1);
    assert!(serde_json::from_value::<Manifest>(m).is_err());

    // Every manifest type is deny_unknown_fields.
    let base = fixture("participants/tasktray/manifest.json");
    let mut topic = base.clone();
    topic["topics"][0]["extra"] = json!(1);
    assert!(serde_json::from_value::<Manifest>(topic).is_err(), "TopicDeclaration");
    let mut entry = base.clone();
    entry["wakeEntries"][0]["extra"] = json!(1);
    assert!(serde_json::from_value::<Manifest>(entry).is_err(), "WakeEntry");
    let mut launch = base.clone();
    launch["launch"]["extra"] = json!(1);
    assert!(serde_json::from_value::<Manifest>(launch).is_err(), "Launch");
    let mut policy = base.clone();
    policy["topics"][0]["policy"]["extra"] = json!(1);
    assert!(serde_json::from_value::<Manifest>(policy).is_err(), "PartialTopicPolicy");

    let mut auto = fixture("automations/lupe-mail-js/automation.json");
    assert!(serde_json::from_value::<AutomationManifest>(auto.clone()).is_ok());
    auto["subscribe"][0]["extra"] = json!(1);
    assert!(serde_json::from_value::<AutomationManifest>(auto).is_err(), "Subscription");
    let mut auto = fixture("automations/lupe-mail-js/automation.json");
    auto["extra"] = json!(1);
    assert!(serde_json::from_value::<AutomationManifest>(auto).is_err(), "AutomationManifest");
    let mut req = fixture("automations/lupe-mail-js/automation.json");
    req["requests"][0]["extra"] = json!(1);
    assert!(serde_json::from_value::<AutomationManifest>(req).is_err(), "Request");

    let listener = json!({"id": "l", "module": "m.js", "subscribe": [], "extra": 1});
    assert!(serde_json::from_value::<ListenerDeclaration>(listener).is_err(), "ListenerDeclaration");
}

#[test]
fn c1_round_trips() {
    let v = fixture("participants/tasktray/manifest.json");
    let m: Manifest = serde_json::from_value(v.clone()).unwrap();
    let back = serde_json::to_value(&m).unwrap();
    assert_eq!(bkbus_json::canonical(&back), bkbus_json::canonical(&v));
    assert_eq!(
        m.launch.unwrap().macos,
        Some(MacLaunch::BundleId { bundle_id: "com.bearingkind.tasktray".into() })
    );
}

#[test]
fn launch_variants() {
    let l: Launch = serde_json::from_value(json!({"macos": {"command": ["/usr/local/bin/x"]}})).unwrap();
    assert_eq!(l.macos, Some(MacLaunch::Command { command: vec!["/usr/local/bin/x".into()] }));
    let l: Launch = serde_json::from_value(json!({"linux": {"flatpak": "com.example.App"}})).unwrap();
    assert_eq!(l.linux, Some(LinuxLaunch::Flatpak { flatpak: "com.example.App".into() }));
    let l: Launch = serde_json::from_value(json!({"macos": {"launchdLabel": "a.b"}, "linux": {"dbusName": "a.b"}})).unwrap();
    assert_eq!(l.macos, Some(MacLaunch::LaunchdLabel { launchd_label: "a.b".into() }));
    assert_eq!(l.linux, Some(LinuxLaunch::DbusName { dbus_name: "a.b".into() }));
    assert!(serde_json::from_value::<Launch>(json!({"macos": {"bundleId": "a.b", "command": ["x"]}})).is_err());
    assert!(serde_json::from_value::<Launch>(json!({"macos": {}})).is_err());
    assert!(serde_json::from_value::<Launch>(json!({"linux": {"bundleId": "a.b"}})).is_err());
}

#[test]
fn dotted_policy_keys() {
    let p: PartialTopicPolicy =
        serde_json::from_value(json!({"pipe.onStepFailure": "abort", "pipe.allowAbort": true})).unwrap();
    assert_eq!(p.pipe_on_step_failure, Some(OnStepFailure::Abort));
    assert_eq!(p.pipe_allow_abort, Some(true));
    let p: PartialTopicPolicy = serde_json::from_value(json!({
        "triggerableBy": "publisher-only", "grantableViews": {"observe": ["a"], "export": []},
        "strategies": ["firstNonEmpty", "concat"], "collect.maxAnswerBytes": 10, "pipe.returnView": "v"
    }))
    .unwrap();
    assert_eq!(p.triggerable_by, Some(TriggerableBy::PublisherOnly));
    assert_eq!(p.strategies, Some(vec![Strategy::FirstNonEmpty, Strategy::Concat]));
    assert_eq!(p.grantable_views.unwrap().keys().copied().collect::<Vec<_>>(), vec![Capability::Observe, Capability::Export]);
    assert!(serde_json::from_value::<PartialTopicPolicy>(json!({"pipeOnStepFailure": "abort"})).is_err());
}

#[test]
fn request_variants() {
    let r: Request =
        serde_json::from_value(json!({"capability": "wake", "target": "dev.taskflow/agent.run", "reason": "x"})).unwrap();
    assert_eq!(r, Request::Wake { target: "dev.taskflow/agent.run".into(), entry_versions: None, reason: "x".into() });
    let r: Request =
        serde_json::from_value(json!({"capability": "observe", "topic": "a.b/c", "view": "full", "reason": "x"})).unwrap();
    assert_eq!(r.capability(), Capability::Observe);
    let r: Request = serde_json::from_value(json!({"capability": "import", "remoteTopic": "t", "view": "v", "reason": "x"})).unwrap();
    assert_eq!(r.capability(), Capability::Import);
    let r: Request = serde_json::from_value(json!({"capability": "wake", "target": "a.b/c", "entryVersions": [1, 2], "reason": "x"})).unwrap();
    assert_eq!(serde_json::to_value(&r).unwrap()["entryVersions"], json!([1, 2]));
    assert!(serde_json::from_value::<Request>(json!({"capability": "notify"})).is_err(), "reason is required");
    assert!(serde_json::from_value::<Request>(json!({"capability": "launch", "reason": "x"})).is_err());
}

#[test]
fn wake_delivery_shape() {
    let mut d = WakeDeliveryParams {
        wake_delivery_id: "d".into(),
        wake_id: "w".into(),
        entry: "agent.run".into(),
        entry_version: 1,
        payload: json!({"a": 1}),
        source: EventSource { participant: "owner/lupe-mail".into(), verified: true },
        timeout_ms: 1000,
        trace_token: "t".into(),
        idempotency_key: None,
    };
    let keys = |v: Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    let mut want = vec!["entry", "entryVersion", "payload", "source", "timeoutMs", "traceToken", "wakeDeliveryId", "wakeId"];
    assert_eq!(keys(serde_json::to_value(&d).unwrap()), want);
    d.idempotency_key = Some("k".into());
    want.insert(2, "idempotencyKey");
    assert_eq!(keys(serde_json::to_value(&d).unwrap()), want);

    let w = WakeParams {
        participant: "dev.taskflow".into(),
        entry: "agent.run".into(),
        entry_version: 1,
        payload: json!({}),
        trace_token: Some("t".into()),
        idempotency_key: Some("k".into()),
    };
    assert_eq!(
        keys(serde_json::to_value(&w).unwrap()),
        vec!["entry", "entryVersion", "idempotencyKey", "participant", "payload", "traceToken"]
    );
}

#[test]
fn action_delivery_data_is_json() {
    let a = NotificationAction {
        notification_id: "n".into(),
        action_id: "approve".into(),
        data: Some("{\"a\":1}".into()),
        trace: TraceInfo { trace_id: "T".into(), hops: 0 },
    };
    let wire = WireNotificationAction::try_from(&a).unwrap();
    let p = ActionDeliveryParams { action_delivery_id: "ad".into(), action: wire, timeout_ms: 5000, trace_token: "t".into() };
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!(v["action"]["data"], json!({"a": 1}));
    assert_eq!(v["action"]["trace"], json!({"traceId": "T", "hops": 0}));
    assert_eq!(v["actionDeliveryId"], json!("ad"));

    let none = NotificationAction { data: None, ..a.clone() };
    let v = serde_json::to_value(WireNotificationAction::try_from(&none).unwrap()).unwrap();
    assert!(v.get("data").is_none());
    let null = NotificationAction { data: Some("null".into()), ..a.clone() };
    let w = WireNotificationAction::try_from(&null).unwrap();
    assert_eq!(w.data, Some(Value::Null));
    let back: WireNotificationAction = serde_json::from_value(serde_json::to_value(&w).unwrap()).unwrap();
    assert_eq!(back.data, Some(Value::Null), "null data survives the round trip");
    let bad = NotificationAction { data: Some("{".into()), ..a };
    assert!(WireNotificationAction::try_from(&bad).is_err());
}

#[test]
fn trace_warning_wire_value() {
    let p = PublishResult { event_id: "e".into(), trace_warning: Some(TraceWarning::InvalidTraceToken) };
    assert_eq!(serde_json::to_value(&p).unwrap(), json!({"eventId": "e", "traceWarning": "invalid-trace-token"}));
    let p = PublishResult { event_id: "e".into(), trace_warning: None };
    assert_eq!(serde_json::to_value(&p).unwrap(), json!({"eventId": "e"}));
    let w = WakeResult { wake_id: "w".into(), trace_warning: Some(TraceWarning::InvalidTraceToken) };
    assert_eq!(serde_json::to_value(&w).unwrap(), json!({"wakeId": "w", "traceWarning": "invalid-trace-token"}));
    let w = WakeResult { wake_id: "w".into(), trace_warning: None };
    assert_eq!(serde_json::to_value(&w).unwrap(), json!({"wakeId": "w"}));
    let n = NotifyResult { notification_id: "n".into(), trace_warning: Some(TraceWarning::InvalidTraceToken) };
    assert_eq!(serde_json::to_value(&n).unwrap(), json!({"notificationId": "n", "traceWarning": "invalid-trace-token"}));
    let n = NotifyResult { notification_id: "n".into(), trace_warning: None };
    assert_eq!(serde_json::to_value(&n).unwrap(), json!({"notificationId": "n"}));
}

#[test]
fn trace_context_postcard_round_trip() {
    let t = TraceContext {
        trace_id: "T".into(),
        generation: "G".into(),
        caused_by: Some("W".into()),
        hops: 3,
        chain: vec![ChainKey([1; 8]), ChainKey([2; 8]), ChainKey([3, 4, 5, 6, 7, 8, 9, 10])],
    };
    let bytes = postcard::to_allocvec(&t).unwrap();
    assert_eq!(postcard::from_bytes::<TraceContext>(&bytes).unwrap(), t);
}

#[test]
fn reexports_are_types_crate() {
    let _: bkbus_types::DeliveredEnvelope = bkbus_proto::DeliveredEnvelope {
        id: "e".into(),
        topic: "a.b/c".into(),
        schema_version: 1,
        mode: TopicMode::Dispatch,
        source: bkbus_proto::EnvelopeSource { node: "n_x".into(), participant: "a.b".into(), verified: false },
        time: "t".into(),
        expires_at: "t".into(),
        trace: bkbus_proto::TraceInfo { trace_id: "T".into(), hops: 0 },
        payload: "{}".into(),
    };
    let _: bkbus_types::BusErrorWire = bkbus_proto::BusErrorWire { code: "x".into(), message: None };
    let _: Option<bkbus_types::NotificationAction> = None::<bkbus_proto::NotificationAction>;
}

#[test]
fn kv_expected_null_is_a_value() {
    let e: KvExpected = serde_json::from_value(json!({"found": true, "value": null})).unwrap();
    assert_eq!(e, KvExpected::Found(Value::Null));
    assert_eq!(serde_json::from_value::<KvExpected>(json!({"found": false})).unwrap(), KvExpected::NotFound);
    assert!(serde_json::from_value::<KvExpected>(json!({"found": true})).is_err());
    assert!(serde_json::from_value::<KvExpected>(json!({"found": false, "value": 1})).is_err());
    assert_eq!(serde_json::to_value(KvExpected::Found(Value::Null)).unwrap(), json!({"found": true, "value": null}));
    assert_eq!(serde_json::to_value(KvExpected::NotFound).unwrap(), json!({"found": false}));
}

#[test]
fn grant_flattens_request() {
    let g = json!({
        "capability": "wake", "target": "dev.taskflow/agent.run", "reason": "r",
        "grantee": "owner/lupe-mail",
        "entryContract": {"version": 1, "schemaHash": "00".repeat(32), "docHash": "11".repeat(32),
                          "maxPerHour": 20, "activates": false, "wakeableBy": "automations"},
        "revision": 1, "originalApprovalId": "a", "approvedForVersion": "22".repeat(32), "approvedAt": "t", "suspended": false
    });
    let grant: Grant = serde_json::from_value(g.clone()).unwrap();
    assert_eq!(grant.request.capability(), Capability::Wake);
    assert_eq!(grant.entry_contract.as_ref().unwrap().wakeable_by, WakeableBy::Automations);
    assert_eq!(serde_json::to_value(&grant).unwrap(), g);
    let mut upper = g.clone();
    upper["entryContract"]["schemaHash"] = json!("AA".repeat(32));
    assert!(serde_json::from_value::<Grant>(upper).is_err(), "hashes are lowercase hex only (amendment 0008)");
}

#[test]
fn dry_run_shapes() {
    let input: DryRunInput = serde_json::from_value(fixture("participants/gmailtray-starred/example-1.json")).unwrap();
    assert!(matches!(input, DryRunInput::Event { ref topic, source: None, .. } if topic == "com.bearingkind.gmailtray/mail.starred"));
    let a: DryRunInput = serde_json::from_value(json!({"kind": "action", "actionId": "approve"})).unwrap();
    assert_eq!(a, DryRunInput::Action { action_id: "approve".into(), data: None });

    let call = DryRunCall::Wake {
        target: "com.bearingkind.tasktray/task.create".into(),
        payload: json!({"title": "Re: invoice"}),
        result: CallJudgement::WouldAccept,
    };
    let v = serde_json::to_value(&call).unwrap();
    assert_eq!(v, json!({"call": "wake", "target": "com.bearingkind.tasktray/task.create",
                         "payload": {"title": "Re: invoice"}, "result": "would-accept"}));
    assert_eq!(serde_json::from_value::<DryRunCall>(v).unwrap(), call);
    let refused = DryRunCall::Kv { op: KvOpName::CompareAndSet, key: Some("n".into()) };
    assert_eq!(serde_json::to_value(&refused).unwrap(), json!({"call": "kv", "op": "compareAndSet", "key": "n"}));
    let j: CallJudgement = serde_json::from_value(json!({"refused": "not-granted"})).unwrap();
    assert_eq!(j, CallJudgement::Refused("not-granted".into()));
    assert!(serde_json::from_value::<CallJudgement>(json!("maybe")).is_err());

    let abstain = DryRunHandlerResult::CollectAbstain;
    assert_eq!(serde_json::to_value(&abstain).unwrap(), json!({"mode": "collect", "abstain": true}));
    let null_answer = DryRunHandlerResult::CollectAnswer(Value::Null);
    let v = serde_json::to_value(&null_answer).unwrap();
    assert_eq!(v, json!({"mode": "collect", "answer": null}));
    assert_eq!(serde_json::from_value::<DryRunHandlerResult>(v).unwrap(), null_answer);
    for bad in [
        json!({"mode": "collect"}),
        json!({"mode": "collect", "answer": 1, "abstain": true}),
        json!({"mode": "collect", "abstain": false}),
        json!({"mode": "collect", "answer": 1, "step": "modified"}),
        json!({"mode": "pipe", "step": "modified", "patch": 1, "payload": {}}),
        json!({"mode": "pipe", "step": "modified"}),
        json!({"mode": "pipe", "step": "modified", "payload": {}, "answer": 1}),
        json!({"mode": "pipe", "step": "modified", "patch": null, "payload": {}}),
        json!({"mode": "collect", "answer": 1, "abstain": null}),
    ] {
        assert!(serde_json::from_value::<DryRunHandlerResult>(bad.clone()).is_err(), "{bad}");
    }
    let pipe = json!({"mode": "pipe", "step": "modified", "patch": {"body": "x"}, "remove": ["a"], "payload": {"body": "x"}});
    let p: DryRunHandlerResult = serde_json::from_value(pipe.clone()).unwrap();
    assert_eq!(serde_json::to_value(&p).unwrap(), pipe);
    let s = AutomationStatus {
        id: "a".into(),
        state: AutomationState::Proposed,
        content_hash: bkbus_json::sha256(b""),
        rows: None,
        subscriptions: vec![],
        requests: vec![],
        refused_downstream: RefusedDownstreamCounts { last_24h: 1, since_approval: 2 },
        recent: vec![],
    };
    assert_eq!(serde_json::to_value(&s).unwrap()["refusedDownstream"], json!({"last24h": 1, "sinceApproval": 2}));
}

#[test]
fn decode_requires_objects() {
    // Serde alone would read these structs from arrays of their fields.
    let positional = json!({"wakeEntries": [["task.update", [1]]]});
    assert!(serde_json::from_value::<ServeParams>(positional.clone()).is_ok(), "the hole decode closes");
    let e = decode::<ServeParams>(&positional).unwrap_err();
    assert_eq!(e.path, "/wakeEntries/0");
    assert!(decode::<ServeParams>(&json!({"wakeEntries": [{"name": "task.update", "versions": [1]}]})).is_ok());
    assert!(decode::<HelloParams>(&json!([[1]])).is_err());
    let cas = json!({"key": "k", "expected": [true, 1], "value": 2});
    assert_eq!(decode::<KvCompareAndSetParams>(&cas).unwrap_err().path, "/expected");
    let req = json!({"capability": "wake", "target": "a.b/c", "reason": "r"});
    let m = json!({"manifestVersion": 1, "id": "a.b", "name": "n", "version": "1", "description": "d",
                   "requests": [["wake", "a.b/c", null, "r"]]});
    assert_eq!(decode::<Manifest>(&m).unwrap_err().path, "/requests/0");
    let mut m2 = m.clone();
    m2["requests"] = json!([req]);
    assert!(decode::<Manifest>(&m2).is_ok());
}

#[test]
fn dry_run_input_source_is_closed() {
    let ok = json!({"kind": "event", "topic": "a.b/c", "payload": {}, "source": {"participant": "a.b", "verified": true}});
    let d: DryRunInput = decode(&ok).unwrap();
    assert!(matches!(d, DryRunInput::Event { source: Some(DryRunSource { verified: true, .. }), .. }));
    let mut extra = ok.clone();
    extra["source"]["node"] = json!("n");
    assert!(decode::<DryRunInput>(&extra).is_err());
    let mut positional = ok.clone();
    positional["source"] = json!(["a.b", true]);
    assert_eq!(decode::<DryRunInput>(&positional).unwrap_err().path, "/source");
    let mut null = ok;
    null["source"] = Value::Null;
    assert!(decode::<DryRunInput>(&null).is_err());
}

#[test]
fn dry_run_result_shape() {
    let base = json!({"dryRunVersion": 1, "outcome": "ok", "calls": [], "log": [], "kvAfter": {}, "durationMs": 3});
    assert!(decode::<DryRunResult>(&base).is_ok());
    let mut null = base.clone();
    null["result"] = Value::Null;
    assert!(decode::<DryRunResult>(&null).is_err(), "result is an object when present");
    let mut positional = base.clone();
    positional["result"] = json!(["collect", 1]);
    assert_eq!(decode::<DryRunResult>(&positional).unwrap_err().path, "/result");
    let mut calls = base.clone();
    calls["calls"] = json!([
        {"call": "wake", "target": "a.b/c", "payload": {}, "result": "would-accept"},
        {"call": "notify", "notification": {"title": "t", "actions": [{"id": "x", "label": "X"}]}, "result": {"refused": "not-permitted"}}
    ]);
    decode::<DryRunResult>(&calls).unwrap();
    calls["calls"][1]["notification"]["actions"][0] = json!(["x", "X"]);
    assert_eq!(decode::<DryRunResult>(&calls).unwrap_err().path, "/calls/1/notification/actions/0");
    // A missing member inside a tagged call: serde's path stops at the call (tagged content is buffered).
    calls["calls"][1]["notification"]["actions"][0] = json!({"id": "x"});
    assert!(decode::<DryRunResult>(&calls).unwrap_err().path.starts_with("/calls/1"));
    let mut answer = base;
    answer["result"] = json!({"mode": "collect", "answer": null});
    let r: DryRunResult = decode(&answer).unwrap();
    assert_eq!(r.result, Some(DryRunHandlerResult::CollectAnswer(Value::Null)));
}

#[test]
fn envelope_has_full_trace_and_signature() {
    // §7.1's example, as the bus holds it.
    let v = json!({
        "id": "01JEXAMPLE7Q4Z9V5W6X7Y8Z9A0", "topic": "com.bearingkind.gmailtray/mail.received", "schemaVersion": 1,
        "mode": "dispatch", "source": {"node": "n_7f3a", "participant": "com.bearingkind.gmailtray", "verified": true},
        "time": "2026-12-05T11:40:02.113Z", "expiresAt": "2026-12-05T11:55:02.113Z",
        "trace": {"traceId": "4bf92f3577b34da6a3ce929d0e0e4736", "generation": "g_01JEXAMPLE", "causedBy": null, "hops": 0, "chain": []},
        "payload": {}, "signature": null
    });
    let e: Envelope = decode(&v).unwrap();
    assert_eq!(serde_json::to_value(&e).unwrap(), v, "causedBy and signature are written as null");
    let mut chained = v.clone();
    chained["trace"]["chain"] = json!([{"grantee": "owner/agent-tasks", "listenerId": "main"}]);
    decode::<Envelope>(&chained).unwrap();
    assert_eq!(e.signature, None, "null is no signature");
    assert_eq!(e.trace.caused_by, None);
    let mut no_sig = v.clone();
    no_sig.as_object_mut().unwrap().remove("signature");
    assert!(decode::<Envelope>(&no_sig).is_err(), "signature is required");
    let mut no_cause = v.clone();
    no_cause["trace"].as_object_mut().unwrap().remove("causedBy");
    assert!(decode::<Envelope>(&no_cause).is_err(), "causedBy is required");
    let mut signed = v.clone();
    signed["signature"] = json!({"keyId": "n_abc", "alg": "ES256", "value": "c2ln"});
    let e: Envelope = decode(&signed).unwrap();
    assert_eq!(e.signature.as_ref().map(|s| s.alg), Some(SignatureAlg::Es256));
    assert_eq!(serde_json::to_value(&e).unwrap(), signed);
    for bad in [json!("sig"), json!(["n_abc", "ES256", "c2ln"]), json!({"keyId": "n", "alg": "ES384", "value": "v"}),
                json!({"keyId": "n", "alg": "ES256", "value": "v", "x": 1})] {
        let mut b = v.clone();
        b["signature"] = bad.clone();
        assert!(decode::<Envelope>(&b).is_err(), "{bad}");
    }
}

#[test]
fn envelope_mode_is_closed() {
    // Appendix A: mode is "dispatch" | "collect" | "pipe", on the bus's
    // envelope and on the listener's projection alike.
    let v = json!({
        "id": "e", "topic": "a.b/c", "schemaVersion": 1, "mode": "dispatch",
        "source": {"node": "n_x", "participant": "a.b", "verified": false},
        "time": "t", "expiresAt": "t",
        "trace": {"traceId": "T", "generation": "g", "causedBy": null, "hops": 0, "chain": []},
        "payload": {}, "signature": null
    });
    for (m, mode) in [("dispatch", TopicMode::Dispatch), ("collect", TopicMode::Collect), ("pipe", TopicMode::Pipe)] {
        let mut ok = v.clone();
        ok["mode"] = json!(m);
        assert_eq!(decode::<Envelope>(&ok).unwrap().mode, mode);
    }
    for bad in ["event", "Dispatch", "action", ""] {
        let mut b = v.clone();
        b["mode"] = json!(bad);
        assert!(decode::<Envelope>(&b).is_err(), "{bad}");
    }
    let d = bkbus_proto::DeliveredEnvelope {
        id: "e".into(), topic: "a.b/c".into(), schema_version: 1, mode: TopicMode::Collect,
        source: bkbus_proto::EnvelopeSource { node: "n_x".into(), participant: "a.b".into(), verified: false },
        time: "t".into(), expires_at: "t".into(),
        trace: bkbus_proto::TraceInfo { trace_id: "T".into(), hops: 0 }, payload: "{}".into(),
    };
    assert_eq!(serde_json::to_value(&d).unwrap()["mode"], json!("collect"));
}

#[test]
fn notification_is_closed() {
    let ok = json!({"title": "t", "actions": [{"id": "a", "label": "A"}], "data": {"any": [1]}});
    decode::<Notification>(&ok).unwrap();
    let mut extra = ok.clone();
    extra["sound"] = json!(true);
    assert!(decode::<Notification>(&extra).is_err());
    let mut extra = ok.clone();
    extra["actions"][0]["url"] = json!("x");
    assert!(decode::<Notification>(&extra).is_err());
    let mut positional = ok;
    positional["actions"][0] = json!(["a", "A"]);
    assert_eq!(decode::<Notification>(&positional).unwrap_err().path, "/actions/0");
    assert!(decode::<Notification>(&json!(["t"])).is_err());
    // body and actions are absent or typed, never null; data may be null.
    assert!(decode::<Notification>(&json!({"title": "t", "body": null})).is_err());
    assert!(decode::<Notification>(&json!({"title": "t", "actions": null})).is_err());
    assert_eq!(decode::<Notification>(&json!({"title": "t", "data": null})).unwrap().data, Some(Value::Null));
}

#[test]
fn judgement_forms() {
    let j = |v: Value| serde_json::from_value::<CallJudgement>(v);
    assert_eq!(j(json!("would-accept")).unwrap(), CallJudgement::WouldAccept);
    assert!(matches!(j(json!({"refused": "not-granted"})).unwrap(), CallJudgement::Refused(c) if c == "not-granted"));
    assert!(j(json!(["not-granted"])).is_err(), "positional refusal");
    assert!(j(json!("accepted")).is_err());
    assert!(j(json!({"refused": "x", "extra": 1})).is_err());
}

#[test]
fn pointer_keys_are_escaped() {
    // RFC 6901: `~` is `~0`, `/` is `~1`.
    let m = json!({"manifestVersion": 1, "id": "a.b", "name": "n", "version": "1", "description": "d",
                   "topics": [{"name": "t", "mode": "dispatch", "schemaVersion": 1, "schema": {}, "doc": "d",
                               "views": {"a/b~c": 5}}]});
    let e = decode::<Manifest>(&m).unwrap_err();
    assert_eq!(e.path, "/topics/0/views/a~1b~0c", "{e}");
}

#[test]
fn hello_offers_cover_json_integers() {
    // Negotiation sees every offered version (B.1), so an unknown large one
    // does not fail the decode (Sol 03 round 41 #2).
    let h: HelloParams = decode(&json!({"versions": [1, 4294967296u64]})).unwrap();
    assert_eq!(h.versions, vec![1, 4294967296]);
    let h: HelloParams = decode(&json!({"versions": [9007199254740991u64, -3]})).unwrap();
    assert_eq!(h.versions, vec![9007199254740991, -3]);
}

#[test]
fn requested_versions_cover_json_integers() {
    // A request's version is compared at authorization, not refused at decode
    // (§8.2 schema-version-conflict; Sol 03 round 37 #3).
    let big = 9_007_199_254_740_991i64; // 2^53 - 1
    for v in [json!(4294967296u64), json!(big), json!(-1), json!(0)] {
        let n = v.as_i64().unwrap();
        let p: PublishParams = decode(&json!({"topic": "a.b/c", "schemaVersion": v, "payload": {}})).unwrap();
        assert_eq!(p.schema_version, n);
        let c: CollectParams = decode(&json!({"topic": "a.b/c", "schemaVersion": v, "payload": {}, "strategy": "all"})).unwrap();
        assert_eq!(c.schema_version, n);
        let p: PipeParams = decode(&json!({"topic": "a.b/c", "schemaVersion": v, "payload": {}})).unwrap();
        assert_eq!(p.schema_version, n);
        let w: WakeParams = decode(&json!({"participant": "a.b", "entry": "c", "entryVersion": v, "payload": {}})).unwrap();
        assert_eq!(w.entry_version, n);
    }
}

#[test]
fn durations_cover_json_integers() {
    let p: PublishParams = decode(&json!({"topic": "a.b/c", "schemaVersion": 1, "payload": {}, "expiresInMs": 4294967296u64})).unwrap();
    assert_eq!(p.expires_in_ms, Some(4294967296));
}

#[test]
fn typed_optional_params_refuse_null() {
    // B.2: an optional member, when present, has its type; `null` is not "absent".
    let publish = json!({"topic": "a.b/c", "schemaVersion": 1, "payload": null});
    assert_eq!(decode::<PublishParams>(&publish).unwrap().payload, Value::Null, "payload is any JSON");
    for (k, v) in [("expiresInMs", Value::Null), ("traceToken", Value::Null)] {
        let mut p = publish.clone();
        p[k] = v;
        assert_eq!(decode::<PublishParams>(&p).unwrap_err().path, format!("/{k}"));
    }
    assert!(decode::<RegisterParams>(&json!({"manifest": {}, "bundle": null})).is_err());
    assert!(decode::<RegisterParams>(&json!({"manifest": {}})).unwrap().bundle.is_none());
    assert!(decode::<ServeParams>(&json!({"wakeEntries": null})).is_err());
    assert!(decode::<KvListParams>(&json!({"limit": null})).is_err());
}

#[test]
fn status_reasons_are_per_field() {
    // Appendix E: a subscription's reason and a request's reason are different closed sets.
    for r in ["version", "grant-suspended", "not-granted", "publisher-inactive"] {
        let v = json!({"topic": "a.b/c", "active": false, "reason": r});
        let s: SubscriptionActivity = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap(), v);
    }
    assert!(serde_json::from_value::<SubscriptionActivity>(json!({"topic": "a.b/c", "active": false, "reason": "target-inactive"})).is_err());
    let request = json!({"capability": "wake", "target": "dev.taskflow/agent.run", "reason": "r"});
    for r in ["version", "grant-suspended", "target-inactive"] {
        let v = json!({"request": request, "active": false, "reason": r});
        let q: RequestActivity = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&q).unwrap(), v);
    }
    for r in ["not-granted", "publisher-inactive"] {
        assert!(serde_json::from_value::<RequestActivity>(json!({"request": request, "active": false, "reason": r})).is_err(), "{r}");
    }
}

#[test]
fn ws_message_bytes_is_8_mib() {
    assert_eq!(WS_MESSAGE_BYTES, 8_388_608);
}
