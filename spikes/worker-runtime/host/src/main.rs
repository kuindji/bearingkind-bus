//! SPIKE worker: measures Wasmtime + Pulley latency for listener components and the
//! QuickJS runtime component, and (in `probe`) what the macOS sandbox allows.
//! Throwaway code; see docs/spikes/worker-runtime.md.

use wasmtime::error::Context as _;
use wasmtime::{bail, format_err as anyhow, Result};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use wasmtime::component::{Component, HasSelf, InstancePre, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

mod probe;

wasmtime::component::bindgen!({ world: "js-runtime", path: "../wit" });

use bearingkind::bus::types::{BusError, EventSource, Lookup, Mode, Notification, TraceInfo, KvPage, LogLevel};
use exports::bearingkind::bus::{dispatch_handler, js_load};

// ---------- clocks ----------

/// System-wide monotonic nanoseconds, comparable across processes (for cold-start timing).
extern "C" {
    fn clock_gettime_nsec_np(clock: libc::clockid_t) -> u64;
}
pub fn uptime_ns() -> u64 {
    unsafe { clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW) }
}

pub fn phys_footprint() -> u64 {
    unsafe {
        let mut info: libc::rusage_info_v2 = std::mem::zeroed();
        let r = libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V2,
            &mut info as *mut _ as *mut libc::rusage_info_t,
        );
        if r == 0 { info.ri_phys_footprint } else { 0 }
    }
}

// ---------- store data ----------

struct Host {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
    deadline: Instant,
    first_call_ns: Option<u64>,
    calls: Vec<String>,
    kv: BTreeMap<String, String>,
    act_allowed: bool,
}

impl WasiView for Host {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView { ctx: &mut self.wasi, table: &mut self.table }
    }
}

impl Host {
    fn new(timeout: Duration) -> Self {
        Host {
            wasi: WasiCtx::builder().build(),
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new()
                .memory_size(16 << 20)
                .memories(4)
                .instances(16)
                .table_elements(20_000)
                .trap_on_grow_failure(true)
                .build(),
            deadline: Instant::now() + timeout,
            first_call_ns: None,
            calls: Vec::new(),
            kv: BTreeMap::new(),
            act_allowed: true,
        }
    }
    /// Handler-entry marker: only `remaining-ms`, which both fixtures call first and the JS binding never calls during setup.
    fn mark(&mut self) {
        if self.first_call_ns.is_none() {
            self.first_call_ns = Some(uptime_ns());
        }
    }
    fn act(&mut self) -> Result<(), BusError> {
        
        if self.act_allowed { Ok(()) } else { Err(BusError { code: "not-permitted".into(), message: None }) }
    }
}

impl bearingkind::bus::types::Host for Host {}

impl bearingkind::bus::compute::Host for Host {
    fn remaining_ms(&mut self) -> u32 {
        self.mark();
        self.deadline.saturating_duration_since(Instant::now()).as_millis() as u32
    }
    fn time_zone(&mut self) -> String {  "Europe/Berlin".into() }
    fn utc_offset_minutes(&mut self) -> i32 {  60 }
    fn kv_get(&mut self, key: String) -> Result<Lookup, BusError> {
        
        Ok(match self.kv.get(&key) { Some(v) => Lookup::Present(v.clone()), None => Lookup::Absent })
    }
    fn kv_list(&mut self, prefix: Option<String>, _cursor: Option<String>, limit: Option<u32>) -> Result<KvPage, BusError> {
        
        let p = prefix.unwrap_or_default();
        let keys = self.kv.keys().filter(|k| k.starts_with(&p)).take(limit.unwrap_or(100) as usize).cloned().collect();
        Ok(KvPage { keys, cursor: None })
    }
    fn log(&mut self, level: LogLevel, message: String) {
        
        self.calls.push(format!("log {level:?} {message}"));
    }
}

impl bearingkind::bus::act::Host for Host {
    fn kv_set(&mut self, key: String, value: String) -> Result<(), BusError> {
        self.act()?;
        self.kv.insert(key, value);
        Ok(())
    }
    fn kv_delete(&mut self, key: String) -> Result<(), BusError> {
        self.act()?;
        self.kv.remove(&key);
        Ok(())
    }
    fn kv_compare_and_set(&mut self, key: String, expected: Lookup, next: String) -> Result<bool, BusError> {
        self.act()?;
        let cur = self.kv.get(&key).cloned();
        let ok = match (&expected, &cur) {
            (Lookup::Absent, None) => true,
            (Lookup::Present(e), Some(c)) => e == c,
            _ => false,
        };
        if ok { self.kv.insert(key, next); }
        Ok(ok)
    }
    fn wake(&mut self, participant: String, entry: String, payload: String, _key: Option<String>) -> Result<String, BusError> {
        self.act()?;
        self.calls.push(format!("wake {participant}/{entry} {payload}"));
        Ok(format!("w_{}", self.calls.len()))
    }
    fn publish(&mut self, topic: String, v: u32, payload: String, _exp: Option<u32>) -> Result<String, BusError> {
        self.act()?;
        self.calls.push(format!("publish {topic}@{v} {payload}"));
        Ok(format!("e_{}", self.calls.len()))
    }
    fn notify(&mut self, n: Notification) -> Result<String, BusError> {
        self.act()?;
        self.calls.push(format!("notify {}", n.title));
        Ok(format!("n_{}", self.calls.len()))
    }
}

// ---------- engine ----------

fn engine() -> Result<Engine> {
    let mut c = Config::new();
    c.target("pulley64")?;
    c.epoch_interruption(true);
    c.max_wasm_stack(512 << 10);
    // Keep no instance memory resident after an instance is dropped.
    c.memory_init_cow(false);
    Engine::new(&c)
}

fn start_epoch_ticker(engine: &Engine) {
    let e = engine.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1));
        e.increment_epoch();
    });
}

fn linker(engine: &Engine) -> Result<Linker<Host>> {
    let mut l = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut l)?;
    JsRuntime::add_to_linker::<Host, HasSelf<Host>>(&mut l, |h| h)?;
    Ok(l)
}

struct Loaded {
    engine: Engine,
    pre: InstancePre<Host>,
    dispatch: dispatch_handler::GuestIndices,
    js: Option<(js_load::GuestIndices, Vec<u8>)>,
}

/// Code comes from files, or, with `cwasm == "-"`, from stdin as `[u32 LE len][component][js bytecode]`
/// (a sandboxed worker cannot read the spike's files; the real worker gets code over its channel).
fn load(cwasm: &str, js_bc: Option<&str>) -> Result<Loaded> {
    let engine = engine()?;
    let (component, js_bytes) = if cwasm == "-" {
        use std::io::Read;
        let mut all = Vec::new();
        std::io::stdin().read_to_end(&mut all)?;
        let n = u32::from_le_bytes(all[..4].try_into().unwrap()) as usize;
        let c = unsafe { Component::deserialize(&engine, &all[4..4 + n]) }.context("deserialize")?;
        let rest = all[4 + n..].to_vec();
        (c, if rest.is_empty() { None } else { Some(rest) })
    } else {
        let c = unsafe { Component::deserialize_file(&engine, cwasm) }.context("deserialize")?;
        (c, match js_bc { Some(p) => Some(std::fs::read(p)?), None => None })
    };
    let pre = linker(&engine)?.instantiate_pre(&component)?;
    let dispatch = dispatch_handler::GuestIndices::new(&pre)?;
    let js = match js_bytes {
        Some(b) => Some((js_load::GuestIndices::new(&pre)?, b)),
        None => None,
    };
    Ok(Loaded { engine, pre, dispatch, js })
}

fn envelope(lupe: bool) -> dispatch_handler::Envelope {
    let from = if lupe { "lupe@example.com" } else { "someone@example.com" };
    dispatch_handler::Envelope {
        id: "01JEXAMPLE7Q4Z9V5W6X7Y8Z9A0".into(),
        topic: "com.bearingkind.gmailtray/mail.received".into(),
        schema_version: 1,
        mode: Mode::Dispatch,
        source: EventSource { node: "n_spike".into(), participant: "com.bearingkind.gmailtray".into(), verified: true },
        time: "2026-12-06T11:40:02.113Z".into(),
        expires_at: "2026-12-06T11:55:02.113Z".into(),
        trace: TraceInfo { trace_id: "4bf92f3577b34da6a3ce929d0e0e4736".into(), hops: 0 },
        payload: format!(
            r#"{{"account":"me@example.com","from":"Lupe <{from}>","fromAddress":"{from}","domainAuth":"pass","subject":"Hello","receivedAt":"2026-12-06T11:40:00Z","threadId":"t_123"}}"#
        ),
    }
}

struct Sample {
    first_ns: u64,
    total_ns: u64,
    calls: usize,
}

/// One invocation in a fresh store and instance. `t0` is when the invocation started.
fn invoke(l: &Loaded, t0: u64, lupe: bool) -> Result<Sample> {
    let mut store = Store::new(&l.engine, Host::new(Duration::from_millis(300)));
    store.limiter(|h| &mut h.limits);
    store.set_epoch_deadline(300);
    store.epoch_deadline_trap();
    let inst = l.pre.instantiate(&mut store)?;
    if let Some((idx, bc)) = &l.js {
        let g = idx.load(&mut store, &inst)?;
        g.call_load(&mut store, bc)?.map_err(|e| anyhow!("js load: {e}"))?;
    }
    let g = l.dispatch.load(&mut store, &inst)?;
    g.call_dispatch(&mut store, &envelope(lupe))?.map_err(|e| anyhow!("dispatch: {e}"))?;
    let end = uptime_ns();
    let h = store.data();
    let first = h.first_call_ns.ok_or_else(|| anyhow!("handler made no host call"))?;
    Ok(Sample { first_ns: first - t0, total_ns: end - t0, calls: h.calls.len() })
}

fn pct(v: &mut Vec<u64>, p: f64) -> f64 {
    v.sort_unstable();
    let i = ((v.len() as f64 - 1.0) * p).round() as usize;
    v[i] as f64 / 1e6
}

fn report(name: &str, s: &[Sample]) {
    let mut f: Vec<u64> = s.iter().map(|x| x.first_ns).collect();
    let mut t: Vec<u64> = s.iter().map(|x| x.total_ns).collect();
    println!(
        "{name}: n={} first-instr ms p50={:.2} p95={:.2} max={:.2} | total ms p50={:.2} p95={:.2} max={:.2}",
        s.len(), pct(&mut f, 0.5), pct(&mut f, 0.95), pct(&mut f, 1.0), pct(&mut t, 0.5), pct(&mut t, 0.95), pct(&mut t, 1.0)
    );
}

fn arg<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("");
    match cmd {
        // worker compile <in.wasm> <out.cwasm>
        "compile" => {
            let t = Instant::now();
            let bytes = std::fs::read(&args[2])?;
            let out = engine()?.precompile_component(&bytes)?;
            std::fs::write(&args[3], &out)?;
            println!("compiled {} -> {} bytes in {:?}", bytes.len(), out.len(), t.elapsed());
        }
        // worker jscompile <jsrt.cwasm> <src.js> <out.bc>
        "jscompile" => {
            let l = load(&args[2], None)?;
            let src = std::fs::read_to_string(&args[3])?;
            let mut store = Store::new(&l.engine, Host::new(Duration::from_secs(30)));
            store.limiter(|h| &mut h.limits);
            store.set_epoch_deadline(u64::MAX);
            let inst = l.pre.instantiate(&mut store)?;
            let g = js_load::GuestIndices::new(&l.pre)?.load(&mut store, &inst)?;
            let bc = g.call_compile(&mut store, &src)?.map_err(|e| anyhow!("compile: {e}"))?;
            std::fs::write(&args[4], &bc)?;
            println!("bytecode {} bytes", bc.len());
        }
        // worker bench <cwasm> [--js <bc>] [-n N]
        "bench" => {
            let fp0 = phys_footprint();
            let l = load(&args[2], arg(&args, "--js"))?;
            start_epoch_ticker(&l.engine);
            let fp1 = phys_footprint();
            let n: usize = arg(&args, "-n").unwrap_or("1000").parse()?;
            // Warm-up excluded from statistics.
            for _ in 0..20 { invoke(&l, uptime_ns(), true)?; }
            let mut s = Vec::with_capacity(n);
            for i in 0..n { s.push(invoke(&l, uptime_ns(), i % 2 == 0)?); }
            let fp2 = phys_footprint();
            report("warm", &s);
            println!("wakes recorded in lupe runs: {}", s[0].calls);
            println!("footprint MiB: start={:.1} loaded={:.1} after {n} invocations={:.1}", fp0 as f64 / 1048576.0, fp1 as f64 / 1048576.0, fp2 as f64 / 1048576.0);
        }
        // worker once <cwasm> [--js <bc>] --t0 <ns>: one cold invocation; prints ns since t0
        "once" => {
            let t0: u64 = arg(&args, "--t0").ok_or_else(|| anyhow!("--t0"))?.parse()?;
            let main_ns = uptime_ns() - t0;
            let l = load(&args[2], arg(&args, "--js"))?;
            start_epoch_ticker(&l.engine);
            let loaded_ns = uptime_ns() - t0;
            let s = invoke(&l, t0, true)?;
            println!("{} {} {} {}", main_ns, loaded_ns, s.first_ns, s.total_ns);
        }
        // worker cold <cwasm> [--js <bc>] [-n N]
        "cold" => {
            let n: usize = arg(&args, "-n").unwrap_or("50").parse()?;
            let exe = match arg(&args, "--exe") { Some(e) => e.into(), None => std::env::current_exe()? };
            let comp = std::fs::read(&args[2])?;
            let mut feed = (comp.len() as u32).to_le_bytes().to_vec();
            feed.extend_from_slice(&comp);
            if let Some(js) = arg(&args, "--js") { feed.extend_from_slice(&std::fs::read(js)?); }
            let (mut m, mut ld, mut f, mut t) = (vec![], vec![], vec![], vec![]);
            for _ in 0..n {
                use std::io::Write as _;
                let t0 = uptime_ns();
                let mut child = std::process::Command::new(&exe)
                    .args(["once", "-", "--t0", &t0.to_string()])
                    .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped())
                    .spawn()?;
                child.stdin.take().unwrap().write_all(&feed)?;
                let out = child.wait_with_output()?;
                if !out.status.success() { bail!("once failed: {}", String::from_utf8_lossy(&out.stderr)); }
                let v: Vec<u64> = String::from_utf8(out.stdout)?.split_whitespace().map(|x| x.parse().unwrap()).collect();
                m.push(v[0]); ld.push(v[1]); f.push(v[2]); t.push(v[3]);
            }
            println!(
                "cold: n={n} ms p50/p95 | to main {:.1}/{:.1} | code loaded {:.1}/{:.1} | first-instr {:.1}/{:.1} | done {:.1}/{:.1}",
                pct(&mut m.clone(), 0.5), pct(&mut m, 0.95), pct(&mut ld.clone(), 0.5), pct(&mut ld, 0.95),
                pct(&mut f.clone(), 0.5), pct(&mut f, 0.95), pct(&mut t.clone(), 0.5), pct(&mut t, 0.95)
            );
        }
        // worker wizer <in.wasm> <out.wasm>: pre-initialize the JS runtime component
        "wizer" => {
            let bytes = std::fs::read(&args[2])?;
            let engine = Engine::new(&Config::new())?;
            let l = linker(&engine)?;
            let mut store = Store::new(&engine, Host::new(Duration::from_secs(60)));
            let (out, _) = pollster::block_on(wasmtime_wizer::Wizer::new().keep_init_func(true).run_component(
                &mut store,
                &bytes,
                async |store, component| l.instantiate_async(store, component).await,
            ))?;
            std::fs::write(&args[3], &out)?;
            println!("pre-initialized {} -> {} bytes", bytes.len(), out.len());
        }
        // worker calls <cwasm> [--js <bc>]: run 3 invocations, print recorded host calls
        "calls" => {
            let l = load(&args[2], arg(&args, "--js"))?;
            start_epoch_ticker(&l.engine);
            for _ in 0..3 {
                let mut store = Store::new(&l.engine, Host::new(Duration::from_millis(300)));
                store.limiter(|h| &mut h.limits);
                store.set_epoch_deadline(300);
                store.epoch_deadline_trap();
                let inst = l.pre.instantiate(&mut store)?;
                if let Some((idx, bc)) = &l.js {
                    idx.load(&mut store, &inst)?.call_load(&mut store, bc)?.map_err(|e| anyhow!("js load: {e}"))?;
                }
                let r = l.dispatch.load(&mut store, &inst)?.call_dispatch(&mut store, &envelope(true));
                println!("result={r:?} calls={:?}", store.data().calls);
            }
        }
        "probe" => probe::run(&args[2..])?,
        _ => bail!("usage: worker compile|jscompile|bench|once|cold|probe ..."),
    }
    Ok(())
}
