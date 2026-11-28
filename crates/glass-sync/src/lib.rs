//! Cloud Sync.
pub mod app;
pub mod engine;
pub mod model;
pub mod schedule;

use std::io::Write;
use std::path::Path;

/// Run one task, keeping its log and how it went. What the timer and the "Run now" button both do.
pub fn run_task(config: &Path, cache: &Path, tools: &engine::Tools, id: u32, dry: bool, mut tell: impl FnMut(&str)) -> Result<String, String> {
    let task = model::Book::load(config)?.task(id).cloned().ok_or("There is no such sync")?;
    let logs = cache.join("sync-logs");
    std::fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
    // never the same task twice at once (the timer and the button)
    let lock = std::fs::File::create(logs.join(format!("{id}.lock"))).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "It is already running".to_string())?;
    let mut file = std::fs::File::create(logs.join(format!("{id}.log"))).map_err(|e| e.to_string())?;
    let mut written = 0usize;
    let result = engine::run(tools, &task, config, dry, &mut |line| {
        tell(line);
        if written < 4 << 20 {
            written += line.len() + 1;
            let _ = writeln!(file, "{line}");
        }
    });
    let words = match &result {
        Ok(r) => r.words(dry),
        Err(e) => e.clone(),
    };
    let _ = writeln!(file, "{words}");
    if !dry {
        let outcome = model::Outcome { at: chrono::Utc::now().timestamp(), ok: result.is_ok(), words: words.clone() };
        let _ = std::fs::write(model::outcome_file(config, id), serde_json::to_vec(&outcome).unwrap_or_default());
    }
    result.map(|_| words)
}
