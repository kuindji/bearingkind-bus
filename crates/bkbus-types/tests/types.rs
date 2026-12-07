//! 05a Task 1: every type round-trips through postcard; the modes, the
//! reason texts and the code limits are as 00 and §9.2 pin them.

use bkbus_types::*;
use serde::{Serialize, de::DeserializeOwned};

fn roundtrip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
    let bytes = postcard::to_stdvec(v).unwrap();
    let back: T = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(&back, v);
}

fn trace() -> TraceInfo {
    TraceInfo {
        trace_id: "01J0000000000000000000000T".into(),
        hops: 2,
    }
}

fn envelope() -> DeliveredEnvelope {
    DeliveredEnvelope {
        id: "01J0000000000000000000000E".into(),
        topic: "com.example.task".into(),
        schema_version: 3,
        mode: TopicMode::Dispatch,
        source: EnvelopeSource {
            node: "n_abcdefghijklmnopqrstuvwxyz".into(),
            participant: "com.example.app".into(),
            verified: true,
        },
        time: "2026-12-07T10:00:00Z".into(),
        expires_at: "2026-12-08T10:00:00Z".into(),
        trace: trace(),
        payload: r#"{"title":"x"}"#.into(),
    }
}

fn action() -> NotificationAction {
    NotificationAction {
        notification_id: "n1".into(),
        action_id: "done".into(),
        data: Some("[1]".into()),
        trace: trace(),
    }
}

#[test]
fn postcard_roundtrip_every_type() {
    roundtrip(&BusErrorWire {
        code: "invalid-payload".into(),
        message: Some("m".into()),
    });
    roundtrip(&BusErrorWire {
        code: "overloaded".into(),
        message: None,
    });
    for l in [
        LogLevel::Debug,
        LogLevel::Info,
        LogLevel::Warn,
        LogLevel::Error,
    ] {
        roundtrip(&l);
    }
    for k in [ModuleKind::Component, ModuleKind::JavaScript] {
        roundtrip(&k);
    }
    roundtrip(&HandlerSet {
        dispatch: true,
        collect: false,
        pipe: true,
        action: false,
    });
    for m in [
        HandlerMode::Dispatch,
        HandlerMode::Action,
        HandlerMode::Collect,
        HandlerMode::Pipe,
    ] {
        roundtrip(&m);
    }
    roundtrip(&trace());
    roundtrip(&envelope().source);
    roundtrip(&envelope());
    roundtrip(&action());
    roundtrip(&NotificationAction {
        data: None,
        ..action()
    });
    for h in [
        Handler::Dispatch(envelope()),
        Handler::Action(action()),
        Handler::Collect(envelope()),
        Handler::Pipe(envelope()),
    ] {
        roundtrip(&h);
    }
    let steps = [
        StepOutput::Patch {
            set: r#"{"a":1}"#.into(),
            remove: vec!["b".into()],
        },
        StepOutput::Unchanged,
        StepOutput::Abort(Some("why".into())),
        StepOutput::Abort(None),
    ];
    for s in &steps {
        roundtrip(s);
    }
    let results = [
        HandlerResult::None,
        HandlerResult::Answer(Some("1".into())),
        HandlerResult::Answer(None),
        HandlerResult::Step(steps[0].clone()),
    ];
    for r in &results {
        roundtrip(r);
    }
    for o in [
        InvocationOutcome::Ok(results[1].clone()),
        InvocationOutcome::Error("e".into()),
        InvocationOutcome::Trap("t".into()),
        InvocationOutcome::Timeout,
    ] {
        roundtrip(&o);
    }
    for e in load_errors().into_iter().map(|(e, _)| e) {
        roundtrip(&e);
    }
    for (kind, entry) in [
        (ModuleKind::Component, None),
        (ModuleKind::JavaScript, Some(2)),
    ] {
        roundtrip(&CompiledModule {
            kind,
            code: vec![0, 1, 2, 255],
            entry,
            handlers: HandlerSet {
                dispatch: true,
                collect: true,
                pipe: false,
                action: true,
            },
            engine_build: "wasmtime-x/0123456789abcdef/nojsrt".into(),
        });
    }
    let acts = [
        ActCall::KvSet {
            key: "k".into(),
            value: "1".into(),
        },
        ActCall::KvDelete { key: "k".into() },
        ActCall::KvCompareAndSet {
            key: "k".into(),
            expected: None,
            next: "2".into(),
        },
        ActCall::KvCompareAndSet {
            key: "k".into(),
            expected: Some("1".into()),
            next: "2".into(),
        },
        ActCall::Wake {
            participant: "p".into(),
            entry: "e".into(),
            payload: "{}".into(),
            idempotency_key: Some("i".into()),
        },
        ActCall::Publish {
            topic: "t".into(),
            schema_version: 1,
            payload: "{}".into(),
            expires_in_ms: Some(1_000),
        },
        ActCall::Notify {
            notification: r#"{"title":"t"}"#.into(),
        },
    ];
    for a in &acts {
        roundtrip(a);
    }
    for r in [
        ActReply::Unit,
        ActReply::Bool(true),
        ActReply::Id("x".into()),
    ] {
        roundtrip(&r);
    }
    for c in [
        HostCall::KvGet { key: "k".into() },
        HostCall::KvList {
            prefix: Some("a/".into()),
            cursor: None,
            limit: Some(10),
        },
        HostCall::Act(acts[4].clone()),
    ] {
        roundtrip(&c);
    }
    for r in [
        HostReply::KvGet(Some("v".into())),
        HostReply::KvGet(None),
        HostReply::KvList {
            keys: vec!["a".into()],
            cursor: Some("c".into()),
        },
        HostReply::Act(ActReply::Bool(false)),
    ] {
        roundtrip(&r);
    }
}

#[test]
fn may_act_by_mode() {
    assert!(HandlerMode::Dispatch.may_act());
    assert!(HandlerMode::Action.may_act());
    assert!(!HandlerMode::Collect.may_act());
    assert!(!HandlerMode::Pipe.may_act());
}

#[test]
fn handler_mode_matches_variant() {
    assert_eq!(Handler::Dispatch(envelope()).mode(), HandlerMode::Dispatch);
    assert_eq!(Handler::Action(action()).mode(), HandlerMode::Action);
    assert_eq!(Handler::Collect(envelope()).mode(), HandlerMode::Collect);
    assert_eq!(Handler::Pipe(envelope()).mode(), HandlerMode::Pipe);
}

/// Every variant with the reason text 05a's table pins.
fn load_errors() -> Vec<(LoadError, &'static str)> {
    vec![
        (
            LoadError::InvalidComponent("bad magic".into()),
            "not a valid component: bad magic",
        ),
        (
            LoadError::ForbiddenImport("wasi:sockets/tcp".into()),
            "imports wasi:sockets/tcp, which is not permitted",
        ),
        (LoadError::NoHandler, "exports no handler interface"),
        (
            LoadError::TooManyFunctions(10_001),
            "has 10001 functions (limit 10000)",
        ),
        (
            LoadError::FunctionTooLarge {
                index: 7,
                bytes: 300_000,
            },
            "function 7 has a body of 300000 bytes (limit 262144)",
        ),
        (
            LoadError::CodeTooLarge(40_000_000),
            "compiles to 40000000 bytes of code (limit 16777216 for a component, 33554432 for a grantee's code in total)",
        ),
        (LoadError::JsSyntax("x".into()), "syntax error: x"),
        (LoadError::JsImport("y".into()), "import error: y"),
        (
            LoadError::JsEvaluation("z".into()),
            "top-level evaluation failed: z",
        ),
        (LoadError::FuelExhausted, "compile fuel budget exhausted"),
        (LoadError::Engine("w".into()), "engine error: w"),
    ]
}

#[test]
fn load_error_display() {
    for (e, text) in load_errors() {
        assert_eq!(e.to_string(), text, "{e:?}");
    }
}

#[test]
fn code_limits() {
    assert_eq!(MAX_CODE_BYTES, 16 << 20);
    assert_eq!(MAX_GRANTEE_CODE_BYTES, 32 << 20);
    assert_eq!(FRAME_OVERHEAD, 1 << 20);
}

#[test]
fn grantee_code_too_large() {
    assert_eq!(
        check_grantee_code_size(MAX_GRANTEE_CODE_BYTES + 1),
        Err(LoadError::CodeTooLarge(MAX_GRANTEE_CODE_BYTES + 1))
    );
    assert_eq!(check_grantee_code_size(MAX_GRANTEE_CODE_BYTES), Ok(()));
    assert_eq!(
        check_grantee_code_size(MAX_CODE_BYTES + 1),
        Ok(()),
        "the component limit does not apply here"
    );
}
