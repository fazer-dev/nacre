//! The keyring with a real libsecret client (`secret-tool`) on a private session bus: the host's own keyring and bus are
//! never touched, and the keyring's files go to a temporary folder.
use std::process::Command;

fn have(program: &str) -> bool {
    Command::new("sh").args(["-c", &format!("command -v {program} >/dev/null")]).status().is_ok_and(|s| s.success())
}

#[test]
fn programs_store_and_find_passwords_through_libsecret() {
    if !have("secret-tool") || !have("dbus-run-session") {
        eprintln!("[SKIP] secret-tool or dbus-run-session is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nacre-secret-tool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let daemon = env!("CARGO_BIN_EXE_glass-keyring");
    // one script on one private bus: start the keyring, use it, stop it, start it again
    let script = format!(
        r#"
set -u
start() {{ "{daemon}" --daemon > "$KR/daemon.log" 2>&1 & echo $! > "$KR/pid"; for i in $(seq 1 50); do grep -q serving "$KR/daemon.log" 2>/dev/null && return 0; sleep 0.1; done; cat "$KR/daemon.log"; exit 90; }}
stop() {{ kill "$(cat "$KR/pid")"; wait "$(cat "$KR/pid")" 2>/dev/null; }}
start
printf 's3cr3t-p4ss' | secret-tool store --label='Nacre test' application nacre user ada || exit 91
echo "found: $(secret-tool lookup application nacre user ada)"
printf 'second' | secret-tool store --label='Other' application nacre user bob || exit 92
echo "search: $(secret-tool search --all application nacre 2>&1 | grep -c '^\[')"
printf 'changed' | secret-tool store --label='Nacre test' application nacre user ada || exit 93
echo "replaced: $(secret-tool lookup application nacre user ada)"
stop
start
echo "after restart: $(secret-tool lookup application nacre user ada)"
secret-tool clear application nacre user ada || exit 94
secret-tool lookup application nacre user ada && echo "still there" || echo "cleared"
echo "bob: $(secret-tool lookup application nacre user bob)"
stop
"#
    );
    let out = Command::new("dbus-run-session")
        .args(["--", "sh", "-c", &script])
        .env("KR", &dir)
        .env("GLASS_KEYRING_DIR", &dir)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    println!("{text}");
    assert!(text.contains("found: s3cr3t-p4ss"), "{text}");
    assert!(text.contains("search: 2"), "{text}");
    assert!(text.contains("replaced: changed"), "{text}");
    assert!(text.contains("after restart: changed"), "what was stored is still there after a restart: {text}");
    assert!(text.contains("cleared") && text.contains("bob: second"), "{text}");
    let file = std::fs::read_to_string(dir.join("login.keyring")).unwrap();
    assert!(!file.contains("s3cr3t") && !file.contains("changed") && !file.contains("Nacre test"), "nothing readable on disk");
    let _ = std::fs::remove_dir_all(&dir);
}
