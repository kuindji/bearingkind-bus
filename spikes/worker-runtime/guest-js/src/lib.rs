// Spike: the built-in JavaScript runtime of spec §9.2 / Appendix D.3, as a component
// embedding QuickJS-NG through rquickjs.
wit_bindgen::generate!({ world: "js-runtime", path: "../wit" });

use bearingkind::bus::{act, compute};
use bearingkind::bus::types::{LogLevel, Lookup, Notification, ActionButton};
use exports::bearingkind::bus::{action_handler, dispatch_handler, js_load};
use rquickjs::{prelude::Opt, CatchResultExt, Context, Ctx, Function, Module, Object, Promise, Runtime, Value, WriteOptions};
use rquickjs::promise::PromiseState;
use std::cell::RefCell;

const PRELUDE: &str = include_str!("prelude.js");
const MEMORY_LIMIT: usize = 12 * 1024 * 1024;

struct State { rt: Runtime, ctx: Context }
thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

fn ok_json(v: serde_json::Value) -> String { serde_json::json!({ "ok": v }).to_string() }
fn err_json(e: bearingkind::bus::types::BusError) -> String {
    serde_json::json!({ "err": { "code": e.code, "message": e.message } }).to_string()
}
fn raw(v: &str) -> serde_json::Value { serde_json::from_str(v).unwrap_or(serde_json::Value::Null) }

fn install_host(ctx: &Ctx) -> rquickjs::Result<()> {
    let h = Object::new(ctx.clone())?;
    h.set("remainingMs", Function::new(ctx.clone(), || compute::remaining_ms())?)?;
    h.set("timeZone", Function::new(ctx.clone(), || compute::time_zone())?)?;
    h.set("utcOffsetMinutes", Function::new(ctx.clone(), || compute::utc_offset_minutes())?)?;
    h.set("log", Function::new(ctx.clone(), |level: String, msg: String| {
        let l = match level.as_str() { "debug" => LogLevel::Debug, "warn" => LogLevel::Warn, "error" => LogLevel::Error, _ => LogLevel::Info };
        compute::log(l, &msg);
    })?)?;
    h.set("kvGet", Function::new(ctx.clone(), |key: String| match compute::kv_get(&key) {
        Ok(Lookup::Absent) => ok_json(serde_json::json!({ "found": false })),
        Ok(Lookup::Present(v)) => ok_json(serde_json::json!({ "found": true, "value": raw(&v) })),
        Err(e) => err_json(e),
    })?)?;
    h.set("kvList", Function::new(ctx.clone(), |opts: String| {
        let o = raw(&opts);
        let s = |k: &str| o[k].as_str().map(str::to_owned);
        match compute::kv_list(s("prefix").as_deref(), s("cursor").as_deref(), o["limit"].as_u64().map(|n| n as u32)) {
            Ok(p) => ok_json(serde_json::json!({ "keys": p.keys, "cursor": p.cursor })),
            Err(e) => err_json(e),
        }
    })?)?;
    h.set("kvSet", Function::new(ctx.clone(), |key: String, value: String| match act::kv_set(&key, &value) {
        Ok(()) => ok_json(serde_json::Value::Null), Err(e) => err_json(e),
    })?)?;
    h.set("kvDelete", Function::new(ctx.clone(), |key: String| match act::kv_delete(&key) {
        Ok(()) => ok_json(serde_json::Value::Null), Err(e) => err_json(e),
    })?)?;
    h.set("wake", Function::new(ctx.clone(), |p: String, e: String, payload: String, key: Opt<Option<String>>| {
        match act::wake(&p, &e, &payload, key.0.flatten().as_deref()) { Ok(id) => ok_json(id.into()), Err(e) => err_json(e) }
    })?)?;
    h.set("publish", Function::new(ctx.clone(), |t: String, v: u32, payload: String, exp: Opt<Option<u32>>| {
        match act::publish(&t, v, &payload, exp.0.flatten()) { Ok(id) => ok_json(id.into()), Err(e) => err_json(e) }
    })?)?;
    h.set("notify", Function::new(ctx.clone(), |n: String| {
        let v = raw(&n);
        let note = Notification {
            title: v["title"].as_str().unwrap_or_default().to_owned(),
            body: v["body"].as_str().map(str::to_owned),
            actions: v["actions"].as_array().map(|a| a.iter().map(|b| ActionButton {
                id: b["id"].as_str().unwrap_or_default().to_owned(),
                label: b["label"].as_str().unwrap_or_default().to_owned(),
            }).collect()).unwrap_or_default(),
            data: v.get("data").map(|d| d.to_string()),
        };
        match act::notify(&note) { Ok(id) => ok_json(id.into()), Err(e) => err_json(e) }
    })?)?;
    ctx.globals().set("__host", h)?;
    ctx.eval::<(), _>(PRELUDE)?;
    Ok(())
}

fn new_state() -> Result<State, String> {
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(MEMORY_LIMIT);
    let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
    ctx.with(|c| install_host(&c).catch(&c).map_err(|e| e.to_string()))?;
    Ok(State { rt, ctx })
}


fn drain(c: &Ctx) -> Result<(), String> {
    // rquickjs 0.15 has no public job runner on Runtime; call QuickJS directly.
    unsafe {
        let rt = rquickjs::qjs::JS_GetRuntime(c.as_raw().as_ptr());
        loop {
            let mut pctx = std::ptr::null_mut();
            match rquickjs::qjs::JS_ExecutePendingJob(rt, &mut pctx) {
                0 => return Ok(()),
                n if n > 0 => continue,
                _ => return Err("job failed".into()),
            }
        }
    }
}

fn settle<'js>(c: &Ctx<'js>, v: Value<'js>) -> Result<(), String> {
    if let Some(p) = v.as_promise() {
        let p: Promise = p.clone();
        drain(c)?;
        match p.state() {
            PromiseState::Resolved => Ok(()),
            PromiseState::Rejected => Err(match p.result::<Value>() {
                Some(Err(e)) => format!("{:?}", rquickjs::CaughtError::from_error(c, e)),
                _ => "rejected".into(),
            }),
            PromiseState::Pending => Err("handler promise can no longer settle".into()),
        }
    } else {
        drain(c)
    }
}

fn with_state<T>(f: impl FnOnce(&State) -> Result<T, String>) -> Result<T, String> {
    STATE.with(|s| {
        let s = s.borrow();
        let st = s.as_ref().ok_or("runtime not loaded")?;
        f(st)
    })
}

struct Rt;

impl Guest for Rt {
    /// Pre-initialization entry point for Wizer: create runtime, context and binding at build time.
    fn wizer_initialize() {
        STATE.with(|s| *s.borrow_mut() = Some(new_state().expect("init")));
    }
}

impl js_load::Guest for Rt {
    fn compile(source: String) -> Result<Vec<u8>, String> {
        let st = new_state()?;
        st.ctx.with(|c| {
            let m = Module::declare(c.clone(), "index.js", source).catch(&c).map_err(|e| e.to_string())?;
            m.write(WriteOptions { strip_source: true, ..Default::default() }).map_err(|e| e.to_string())
        })
    }
    fn load(bytecode: Vec<u8>) -> Result<(), String> {
        STATE.with(|s| -> Result<(), String> {
            if s.borrow().is_none() { *s.borrow_mut() = Some(new_state()?); }
            Ok(())
        })?;
        with_state(|st| st.ctx.with(|c| {
            let m = unsafe { Module::load(c.clone(), &bytecode) }.catch(&c).map_err(|e| e.to_string())?;
            let (m, p) = m.eval().catch(&c).map_err(|e| e.to_string())?;
            settle(&c, p.into_value())?;
            let d: Object = m.get("default").catch(&c).map_err(|e| e.to_string())?;
            c.globals().set("__default", d).map_err(|e| e.to_string())?;
            Ok(())
        }))
    }
}

fn envelope_json(e: &dispatch_handler::Envelope) -> String {
    let mode = match e.mode { bearingkind::bus::types::Mode::Dispatch => "dispatch", bearingkind::bus::types::Mode::Collect => "collect", bearingkind::bus::types::Mode::Pipe => "pipe" };
    serde_json::json!({
        "id": e.id, "topic": e.topic, "schemaVersion": e.schema_version, "mode": mode,
        "source": { "node": e.source.node, "participant": e.source.participant, "verified": e.source.verified },
        "time": e.time, "expiresAt": e.expires_at,
        "trace": { "traceId": e.trace.trace_id, "hops": e.trace.hops },
        "payload": raw(&e.payload),
    }).to_string()
}

fn invoke(handler: &str, arg_json: String, act: bool) -> Result<(), String> {
    with_state(|st| st.ctx.with(|c| {
        let d: Object = c.globals().get("__default").map_err(|e| e.to_string())?;
        let f: Option<Function> = d.get(handler).map_err(|e| e.to_string())?;
        let f = f.ok_or_else(|| format!("module has no {handler} handler"))?;
        let make: Function = c.globals().get("__makeCtx").map_err(|e| e.to_string())?;
        let cx: Value = make.call((act,)).map_err(|e| e.to_string())?;
        let arg = c.json_parse(arg_json).map_err(|e| e.to_string())?;
        let r: Value = f.call((arg, cx)).catch(&c).map_err(|e| e.to_string())?;
        settle(&c, r)
    }))
}

impl dispatch_handler::Guest for Rt {
    fn dispatch(event: dispatch_handler::Envelope) -> Result<(), String> {
        invoke("dispatch", envelope_json(&event), true)
    }
}

impl action_handler::Guest for Rt {
    fn handle_action(a: action_handler::NotificationAction) -> Result<(), String> {
        let j = serde_json::json!({ "notificationId": a.notification_id, "actionId": a.action_id,
            "data": a.data.as_deref().map(raw), "trace": { "traceId": a.trace.trace_id, "hops": a.trace.hops } });
        invoke("notificationAction", j.to_string(), true)
    }
}

export!(Rt);
