//! A timeline of the start-up, written to the session log: when each step finished, counted from the program's start.
//! When signing in takes long, the steps with large gaps between them say where the time went.
use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();

/// Note that something finished (the first call starts the clock).
pub fn mark(what: &str) {
    let at = START.get_or_init(Instant::now).elapsed();
    println!("startup: {what} at {} ms", at.as_millis());
}

/// Run `f`, noting how long it took.
pub fn timed<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let v = f();
    println!("startup: {what} took {} ms", t.elapsed().as_millis());
    v
}
