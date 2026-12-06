// Spike guest: the lupe-mail automation of spec §17.1 as a Rust component.
// The first thing the handler does is a host call (remaining-ms), which the
// host timestamps as "first instruction of the handler".
wit_bindgen::generate!({ world: "dispatch-listener", path: "../wit" });

use bearingkind::bus::{act, compute};
use exports::bearingkind::bus::dispatch_handler::{Envelope, Guest};
use serde_json::{json, Value};

struct LupeMail;

impl Guest for LupeMail {
    fn dispatch(event: Envelope) -> Result<(), String> {
        let _ = compute::remaining_ms();
        if event.source.participant != "com.bearingkind.gmailtray" {
            return Ok(());
        }
        let p: Value = serde_json::from_str(&event.payload).map_err(|e| e.to_string())?;
        if p["fromAddress"] != "lupe@example.com" || p["domainAuth"] != "pass" {
            return Ok(());
        }
        let thread = p["threadId"].as_str().unwrap_or_default();
        let payload = json!({
            "project": "inbox",
            "prompt": format!("Read Gmail thread {thread} and create a TaskTray task for it."),
            "label": "Mail from Lupe",
        });
        act::wake("dev.taskflow", "agent.run", &payload.to_string(), None).map_err(|e| e.code)?;
        Ok(())
    }
}

export!(LupeMail);
