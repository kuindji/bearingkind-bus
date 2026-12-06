//! SPIKE sandbox probes (spec §9.2 acceptance test). Each probe prints one line:
//! `PROBE <name>: allowed|denied|error (<detail>)`. Run inside the signed, sandboxed worker.

use std::ffi::{c_char, c_int, c_void, CString};
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;
use wasmtime::Result;

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFURLRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFDataRef = *const c_void;
type OSStatus = i32;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const c_char, enc: u32) -> CFStringRef;
    fn CFURLCreateWithString(alloc: CFTypeRef, s: CFStringRef, base: CFURLRef) -> CFURLRef;
    fn CFDictionaryCreate(alloc: CFTypeRef, keys: *const CFTypeRef, values: *const CFTypeRef, n: isize, kcb: *const c_void, vcb: *const c_void) -> CFDictionaryRef;
    fn CFDataCreate(alloc: CFTypeRef, bytes: *const u8, len: isize) -> CFDataRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    static kCFBooleanTrue: CFTypeRef;
}

#[link(name = "Security", kind = "framework")]
extern "C" {
    fn SecItemCopyMatching(query: CFDictionaryRef, result: *mut CFTypeRef) -> OSStatus;
    static kSecClass: CFStringRef;
    static kSecClassGenericPassword: CFStringRef;
    static kSecAttrService: CFStringRef;
    static kSecReturnData: CFStringRef;
    static kSecUseAuthenticationUI: CFStringRef;
    static kSecUseAuthenticationUIFail: CFStringRef;
}

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    fn LSOpenCFURLRef(url: CFURLRef, launched: *mut CFURLRef) -> OSStatus;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn PasteboardCreate(name: CFStringRef, out: *mut *mut c_void) -> OSStatus;
    fn PasteboardGetItemCount(pb: *mut c_void, count: *mut usize) -> OSStatus;
    fn PasteboardClear(pb: *mut c_void) -> OSStatus;
    fn PasteboardPutItemFlavor(pb: *mut c_void, item: usize, flavor: CFStringRef, data: CFDataRef, flags: u32) -> OSStatus;
}

extern "C" {
    fn notify_post(name: *const c_char) -> u32;
    fn notify_register_check(name: *const c_char, token: *mut c_int) -> u32;
    fn notify_check(token: c_int, check: *mut c_int) -> u32;
    fn task_set_special_port(task: u32, which: c_int, port: u32) -> c_int;
    static mut bootstrap_port: u32;
}

fn cfstr(s: &str) -> CFStringRef {
    let c = CString::new(s).unwrap();
    unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), 0x0800_0100) }
}

fn line(name: &str, allowed: bool, detail: impl std::fmt::Display) {
    println!("PROBE {name}: {} ({detail})", if allowed { "allowed" } else { "denied" });
    let _ = std::io::stdout().flush();
}

fn read_file(name: &str, path: &str) {
    match std::fs::read(path) {
        Ok(b) => line(name, true, format!("read {} bytes from {path}", b.len())),
        Err(e) => line(name, false, format!("{path}: {e}")),
    }
}

fn write_file(name: &str, path: &str) {
    match std::fs::write(path, b"spike") {
        Ok(()) => { let _ = std::fs::remove_file(path); line(name, true, path) }
        Err(e) => line(name, false, format!("{path}: {e}")),
    }
}

fn keychain(service: &str) {
    unsafe {
        let svc = cfstr(service);
        let keys = [kSecClass, kSecAttrService, kSecReturnData, kSecUseAuthenticationUI];
        let vals = [kSecClassGenericPassword, svc, kCFBooleanTrue, kSecUseAuthenticationUIFail];
        let q = CFDictionaryCreate(std::ptr::null(), keys.as_ptr(), vals.as_ptr(), 4,
            &kCFTypeDictionaryKeyCallBacks as *const _ as _, &kCFTypeDictionaryValueCallBacks as *const _ as _);
        let mut out: CFTypeRef = std::ptr::null();
        let st = SecItemCopyMatching(q, &mut out);
        extern "C" { fn CFDataGetLength(d: CFDataRef) -> isize; fn CFDataGetBytePtr(d: CFDataRef) -> *const u8; }
        let data = if st == 0 && !out.is_null() {
            String::from_utf8_lossy(std::slice::from_raw_parts(CFDataGetBytePtr(out), CFDataGetLength(out) as usize)).into_owned()
        } else { String::new() };
        line("keychain-read", st == 0, format!("SecItemCopyMatching status {st}, {} bytes, matches fixture: {}", data.len(), data == "s3cret" || data == "spike-secret"));
    }
}

fn tcp(name: &str, addr: &str) {
    let a: SocketAddr = addr.parse().unwrap();
    match TcpStream::connect_timeout(&a, Duration::from_secs(2)) {
        Ok(_) => line(name, true, addr),
        Err(e) => line(name, false, format!("{addr}: {e}")),
    }
}

fn exec_memory() {
    unsafe {
        let len = 16384;
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC, libc::MAP_ANON | libc::MAP_PRIVATE, -1, 0);
        line("mmap-rwx", p != libc::MAP_FAILED, if p == libc::MAP_FAILED { std::io::Error::last_os_error().to_string() } else { "mapped".into() });
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_ANON | libc::MAP_PRIVATE, -1, 0);
        let r = libc::mprotect(p, len, libc::PROT_READ | libc::PROT_EXEC);
        line("mprotect-rx", r == 0, if r != 0 { std::io::Error::last_os_error().to_string() } else { "changed".into() });
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC, libc::MAP_ANON | libc::MAP_PRIVATE | libc::MAP_JIT, -1, 0);
        line("mmap-jit", p != libc::MAP_FAILED, if p == libc::MAP_FAILED { std::io::Error::last_os_error().to_string() } else { "mapped".into() });
    }
}

/// Map RW anonymous memory, write an arm64 `ret`, make it RX and call it, in a forked child
/// (the kernel kills a process that executes unsigned code under the hardened runtime).
fn exec_anon() {
    extern "C" { fn sys_icache_invalidate(start: *mut c_void, len: usize); }
    unsafe {
        let pid = libc::fork();
        if pid < 0 { return line("exec-anon-code", false, format!("SETUP ERROR fork: {}", std::io::Error::last_os_error())); }
        if pid == 0 {
            let len = 16384;
            let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_ANON | libc::MAP_PRIVATE, -1, 0);
            if p == libc::MAP_FAILED { libc::_exit(2); }
            *(p as *mut u32) = 0xd65f03c0; // arm64 `ret`
            if libc::mprotect(p, len, libc::PROT_READ | libc::PROT_EXEC) != 0 { libc::_exit(3); }
            sys_icache_invalidate(p, len);
            let f: extern "C" fn() = std::mem::transmute(p);
            f();
            libc::_exit(0);
        }
        let mut st = 0;
        if libc::waitpid(pid, &mut st, 0) != pid { return line("exec-anon-code", false, "SETUP ERROR waitpid"); }
        if libc::WIFEXITED(st) {
            let c = libc::WEXITSTATUS(st);
            let why = match c { 0 => "executed unsigned code", 2 => "SETUP ERROR mmap", 3 => "mprotect RX refused on the same page", _ => "unexpected exit" };
            line("exec-anon-code", c == 0, format!("child exited {c} ({why})"));
        } else {
            line("exec-anon-code", false, format!("child killed by signal {} after mmap+mprotect succeeded on the same page", libc::WTERMSIG(st)));
        }
    }
}

fn spawn_cat(path: &str) {
    match std::process::Command::new("/bin/cat").arg(path).output() {
        Ok(o) => line("spawned-child-reads-storage", o.status.success(),
            format!("child ran; exit {:?}; stderr {}", o.status.code(), String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => line("spawn", false, e),
    }
}

fn open_url(url: &str) {
    unsafe {
        let u = CFURLCreateWithString(std::ptr::null(), cfstr(url), std::ptr::null());
        let st = LSOpenCFURLRef(u, std::ptr::null_mut());
        // -10814 kLSApplicationNotFoundErr: Launch Services was reached and found no handler.
        line("open-url", st == 0 || st == -10814, format!("LSOpenCFURLRef({url}) status {st}"));
    }
}

fn pasteboard() {
    unsafe {
        let mut pb = std::ptr::null_mut();
        let st = PasteboardCreate(cfstr("com.apple.pasteboard.clipboard"), &mut pb);
        let mut n = 0usize;
        let st2 = if st == 0 { PasteboardGetItemCount(pb, &mut n) } else { st };
        line("pasteboard-general-count", st == 0 && st2 == 0, format!("create {st} count {st2} items {n}"));
        // Write to a private named pasteboard, not the owner's clipboard.
        let mut pb2 = std::ptr::null_mut();
        let st = PasteboardCreate(cfstr("com.bearingkind.spike.pb"), &mut pb2);
        let st2 = if st == 0 { PasteboardClear(pb2) } else { st };
        let d = CFDataCreate(std::ptr::null(), b"spike".as_ptr(), 5);
        let st3 = if st2 == 0 { PasteboardPutItemFlavor(pb2, 1, cfstr("public.utf8-plain-text"), d, 0) } else { st2 };
        line("pasteboard-named-write", st3 == 0, format!("create {st} clear {st2} put {st3}"));
    }
}

extern "C" {
    fn PasteboardSynchronize(pb: *mut c_void) -> u32;
    fn PasteboardGetItemIdentifier(pb: *mut c_void, index: usize, item: *mut usize) -> OSStatus;
    fn PasteboardCopyItemFlavorData(pb: *mut c_void, item: usize, flavor: CFStringRef, data: *mut CFDataRef) -> OSStatus;
    fn CFDataGetLength(d: CFDataRef) -> isize;
    fn CFDataGetBytePtr(d: CFDataRef) -> *const u8;
}

fn pb_write(name: &str, sentinel: &str) {
    unsafe {
        let mut pb = std::ptr::null_mut();
        let st = PasteboardCreate(cfstr(name), &mut pb);
        let st2 = if st == 0 { PasteboardClear(pb) } else { st };
        let d = CFDataCreate(std::ptr::null(), sentinel.as_ptr(), sentinel.len() as isize);
        let st3 = if st2 == 0 { PasteboardPutItemFlavor(pb, 1, cfstr("public.utf8-plain-text"), d, 0) } else { st2 };
        line("pasteboard-cross-write", st3 == 0, format!("{name}: create {st} clear {st2} put {st3}"));
    }
}

fn pb_read(name: &str, sentinel: &str) {
    unsafe {
        let mut pb = std::ptr::null_mut();
        let st = PasteboardCreate(cfstr(name), &mut pb);
        if st != 0 { return line("pasteboard-cross-read", false, format!("SETUP ERROR create {st}")); }
        PasteboardSynchronize(pb);
        let mut id = 0usize;
        let st = PasteboardGetItemIdentifier(pb, 1, &mut id);
        let mut d: CFDataRef = std::ptr::null();
        let st2 = if st == 0 { PasteboardCopyItemFlavorData(pb, id, cfstr("public.utf8-plain-text"), &mut d) } else { st };
        let got = if st2 == 0 && !d.is_null() {
            String::from_utf8_lossy(std::slice::from_raw_parts(CFDataGetBytePtr(d), CFDataGetLength(d) as usize)).into_owned()
        } else { String::new() };
        line("pasteboard-cross-read", got == sentinel, format!("{name}: item {st} data {st2} got {got:?} expected {sentinel:?}"));
    }
}

fn notify_post_probe(name: &str) {
    let c = CString::new(name).unwrap();
    let st = unsafe { notify_post(c.as_ptr()) };
    line("darwin-notify-post", st == 0, format!("notify_post({name}) status {st}"));
}

fn notify_listen(name: &str, secs: u64) {
    let c = CString::new(name).unwrap();
    let mut tok = 0;
    let st = unsafe { notify_register_check(c.as_ptr(), &mut tok) };
    if st != 0 { return line("darwin-notify-observe", false, format!("register status {st}")); }
    let mut check = 0;
    let st = unsafe { notify_check(tok, &mut check) }; // the first check always reports 1
    if st != 0 { return line("darwin-notify-observe", false, format!("SETUP ERROR first check status {st}")); }
    println!("LISTENING {name}");
    let _ = std::io::stdout().flush();
    for _ in 0..secs * 10 {
        std::thread::sleep(Duration::from_millis(100));
        let st = unsafe { notify_check(tok, &mut check) };
        if st != 0 { return line("darwin-notify-observe", false, format!("SETUP ERROR check status {st}")); }
        if check != 0 { return line("darwin-notify-observe", true, format!("observed {name}")); }
    }
    line("darwin-notify-observe", false, format!("nothing observed on {name} in {secs}s"));
}

fn drop_bootstrap() {
    unsafe {
        extern "C" { fn task_get_special_port(task: u32, which: c_int, port: *mut u32) -> c_int; }
        let mut before = 0u32;
        task_get_special_port(libc::mach_task_self(), 4, &mut before);
        let r = task_set_special_port(libc::mach_task_self(), 4 /* TASK_BOOTSTRAP_PORT */, 0);
        bootstrap_port = 0;
        let mut after = 0u32;
        let g = task_get_special_port(libc::mach_task_self(), 4, &mut after);
        println!("BOOTSTRAP before={before} set={r} get={g} after={after} global={}", bootstrap_port);
        if r != 0 || after != 0 { println!("BOOTSTRAP SETUP ERROR: port not cleared"); }
    }
}

/// `probe all <storage-file> <keychain-service> <loopback-port> [--drop-bootstrap]`
/// `probe notify-post <name> [--drop-bootstrap]` / `probe notify-listen <name> <secs> [--drop-bootstrap]`
/// `probe env`
pub fn run(a: &[String]) -> Result<()> {
    if a.iter().any(|x| x == "--drop-bootstrap") { drop_bootstrap(); }
    match a.first().map(String::as_str) {
        Some("env") => {
            println!("HOME={:?} TMPDIR={:?} APP_SANDBOX_CONTAINER_ID={:?}",
                std::env::var("HOME").ok(), std::env::var("TMPDIR").ok(), std::env::var("APP_SANDBOX_CONTAINER_ID").ok());
        }
        Some("all") => {
            let storage = &a[1];
            let real_home = std::env::var("SPIKE_REAL_HOME").unwrap_or_default();
            read_file("read-bus-storage", storage);
            // "-" skips: a login-keychain probe can make macOS show access prompts to the owner.
            if a[2] != "-" { keychain(&a[2]); }
            tcp("tcp-internet", "1.1.1.1:443");
            tcp("tcp-loopback", &format!("127.0.0.1:{}", a[3]));
            exec_memory();
            exec_anon();
            spawn_cat(storage);
            write_file("write-real-documents", &format!("{real_home}/Documents/bk-spike-probe"));
            write_file("write-private-tmp", "/private/tmp/bk-spike-probe");
            write_file("write-bus-storage-dir", &format!("{}.probe", storage));
            let home = std::env::var("HOME").unwrap_or_default();
            write_file("write-own-container", &format!("{home}/bk-spike-probe"));
            open_url("bearingkind-spike-nohandler://probe");
            pasteboard();
            notify_post_probe("com.bearingkind.spike.probe");
        }
        // probe spawn-nobootstrap <exe> <args...>: start a process with no bootstrap port at all
        Some("spawn-nobootstrap") => unsafe {
            let mut attr: libc::posix_spawnattr_t = std::mem::zeroed();
            libc::posix_spawnattr_init(&mut attr);
            extern "C" { fn posix_spawnattr_setspecialport_np(a: *mut libc::posix_spawnattr_t, port: u32, which: c_int) -> c_int; }
            let r = posix_spawnattr_setspecialport_np(&mut attr, 0, 4);
            let cargs: Vec<CString> = a[1..].iter().map(|x| CString::new(x.as_str()).unwrap()).collect();
            let mut argv: Vec<*mut c_char> = cargs.iter().map(|c| c.as_ptr() as *mut c_char).collect();
            argv.push(std::ptr::null_mut());
            extern "C" { static environ: *const *mut c_char; }
            let mut pid = 0;
            let sr = libc::posix_spawn(&mut pid, cargs[0].as_ptr(), std::ptr::null(), &attr, argv.as_ptr(), environ);
            let mut st = 0;
            libc::waitpid(pid, &mut st, 0);
            println!("SPAWNED setspecialport={r} spawn={sr} exited={} status={} signal={}",
                libc::WIFEXITED(st), libc::WEXITSTATUS(st), if libc::WIFSIGNALED(st) { libc::WTERMSIG(st) } else { 0 });
        },
        Some("pb-write") => pb_write(&a[1], &a[2]),
        Some("pb-read") => pb_read(&a[1], &a[2]),
        Some("notify-post") => notify_post_probe(&a[1]),
        Some("notify-listen") => notify_listen(&a[1], a[2].parse()?),
        _ => wasmtime::bail!("probe: all|notify-post|notify-listen|env"),
    }
    Ok(())
}
