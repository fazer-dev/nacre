//! "Send with Bluetooth": paired devices that accept files (from BlueZ) and sending through obexd.
//! `GLASS_BLUEZ_BUS` / `GLASS_OBEX_BUS` give other bus addresses (tests).
use crate::ops::{Done, Observer, Progress, Report};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const OBEX: &str = "org.bluez.obex";
/// Object Push: "accepts files".
const OPP: &str = "00001105";

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub address: String,
    pub name: String,
}

fn connect(var: &str, system: bool) -> Result<Connection, String> {
    match std::env::var(var) {
        Ok(a) => zbus::blocking::connection::Builder::address(a.as_str()),
        Err(_) if system => zbus::blocking::connection::Builder::system(),
        Err(_) => zbus::blocking::connection::Builder::session(),
    }
    .and_then(|b| b.method_timeout(Duration::from_secs(40)).build())
    .map_err(|e| format!("no bus: {e}"))
}

/// Paired devices that accept files.
pub fn targets() -> Result<Vec<Target>, String> {
    let c = connect("GLASS_BLUEZ_BUS", true)?;
    type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;
    let objects: Objects = c.call_method(Some("org.bluez"), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).and_then(|m| m.body().deserialize()).map_err(|_| "Bluetooth is not available".to_string())?;
    let mut v: Vec<Target> = objects
        .values()
        .filter_map(|i| i.get("org.bluez.Device1"))
        .filter_map(|p| {
            let text = |k: &str| match p.get(k).map(|v| &**v) {
                Some(Value::Str(s)) => s.chars().filter(|c| !c.is_control()).take(64).collect::<String>(),
                _ => String::new(),
            };
            let paired = matches!(p.get("Paired").map(|v| &**v), Some(Value::Bool(true)));
            let accepts = matches!(p.get("UUIDs").map(|v| &**v), Some(Value::Array(a)) if a.iter().any(|u| matches!(u, Value::Str(s) if s.to_lowercase().starts_with(OPP))));
            (paired && accepts).then(|| Target { address: text("Address"), name: Some(text("Alias")).filter(|n| !n.is_empty()).unwrap_or_else(|| text("Address")) })
        })
        .collect();
    v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(v)
}

fn words(e: zbus::Error) -> String {
    let t = e.to_string();
    if t.contains("Unable to find service record") || t.contains("Connection refused") || t.contains("Host is down") || t.contains("Timed out") || t.contains("NoReply") {
        "the device could not be reached (is Bluetooth on there?)".into()
    } else if t.contains("ServiceUnknown") {
        "file transfer is not installed (bluez-obex)".into()
    } else if t.contains("Forbidden") {
        "the device refused".into()
    } else {
        t.rsplit(':').next().unwrap_or("it failed").trim().to_string()
    }
}

/// Send the files one after another, reporting progress; Stop cancels the running transfer.
pub fn send(files: &[PathBuf], to: &Target, obs: &mut dyn Observer) -> (Done, Report) {
    let mut report = Report::default();
    let sizes: Vec<u64> = files.iter().map(|f| std::fs::metadata(f).map(|m| m.len()).unwrap_or(0)).collect();
    let mut progress = Progress { total_bytes: sizes.iter().sum(), total_items: files.len() as u64, current: format!("Connecting to {}…", to.name), ..Default::default() };
    obs.progress(&progress);
    let result = (|| -> Result<(), String> {
        let c = connect("GLASS_OBEX_BUS", false)?;
        let args: HashMap<&str, Value<'_>> = HashMap::from([("Target", Value::from("opp"))]);
        let session: OwnedObjectPath = c.call_method(Some(OBEX), "/org/bluez/obex", Some("org.bluez.obex.Client1"), "CreateSession", &(to.address.as_str(), args)).and_then(|m| m.body().deserialize()).map_err(words)?;
        let mut before = 0;
        let outcome = (|| -> Result<(), String> {
            for (file, &size) in files.iter().zip(&sizes) {
                if obs.cancelled() {
                    return Ok(());
                }
                progress.current = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                obs.progress(&progress);
                let (transfer, _): (OwnedObjectPath, HashMap<String, OwnedValue>) = c.call_method(Some(OBEX), session.as_str(), Some("org.bluez.obex.ObjectPush1"), "SendFile", &(file.to_string_lossy().as_ref(),)).and_then(|m| m.body().deserialize()).map_err(words)?;
                let get = |k: &str| c.call_method(Some(OBEX), transfer.as_str(), Some("org.freedesktop.DBus.Properties"), "Get", &("org.bluez.obex.Transfer1", k)).ok().and_then(|m| m.body().deserialize::<OwnedValue>().ok());
                let started = Instant::now();
                loop {
                    if obs.cancelled() {
                        let _ = c.call_method(Some(OBEX), transfer.as_str(), Some("org.bluez.obex.Transfer1"), "Cancel", &());
                        return Ok(());
                    }
                    if let Some(Value::U64(n)) = get("Transferred").as_deref() {
                        progress.done_bytes = before + n;
                        obs.progress(&progress);
                    }
                    match get("Status").as_deref() {
                        Some(Value::Str(s)) if s.as_str() == "complete" => break,
                        Some(Value::Str(s)) if s.as_str() == "error" => return Err("the device refused it or the connection broke".into()),
                        // a finished transfer's object is removed
                        None if started.elapsed() > Duration::from_secs(1) => break,
                        _ => {}
                    }
                    std::thread::sleep(Duration::from_millis(150));
                }
                before += size;
                progress.done_bytes = before;
                progress.done_items += 1;
                obs.progress(&progress);
            }
            Ok(())
        })();
        let _ = c.call_method(Some(OBEX), "/org/bluez/obex", Some("org.bluez.obex.Client1"), "RemoveSession", &(&session,));
        outcome
    })();
    if let Err(e) = result {
        report.errors.push(format!("Could not send to {}: {e}", to.name));
    }
    report.cancelled = obs.cancelled();
    (Done::Nothing, report)
}
