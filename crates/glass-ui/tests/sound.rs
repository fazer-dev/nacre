//! A sound really reaches a player program: the file is written out and the command has the volume and the file.
use glass_ui::sound::{self, Sfx, Wanted};
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_sound_is_written_out_and_played() {
    let d = std::env::temp_dir().join(format!("glass-sound-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("config/sounds")).unwrap();
    let player = d.join("player.sh");
    std::fs::write(&player, "#!/bin/sh\necho \"$1 $2\" >> \"$(dirname \"$0\")/played\"\n").unwrap();
    std::fs::set_permissions(&player, std::fs::Permissions::from_mode(0o755)).unwrap();
    unsafe {
        // tools/check.sh switches sounds off for the whole run; this test needs them on
        std::env::remove_var("GLASS_SOUNDS");
        std::env::set_var("GLASS_CACHE_DIR", d.join("cache"));
        std::env::set_var("GLASS_CONFIG_DIR", d.join("config"));
        std::env::set_var("GLASS_SOUND_PLAYER", &player);
    }
    sound::configure(Wanted { on: true, volume: 0.5, hover: false, typing: false });
    // nothing is heard before a real program asks for output
    sound::play(Sfx::Pop);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!d.join("played").exists());
    sound::enable_output();
    sound::play(Sfx::Notify);
    // the user's own file replaces a built-in one
    std::fs::write(d.join("config/sounds/trash.wav"), b"RIFFmine").unwrap();
    sound::play(Sfx::Trash);
    let mut text = String::new();
    for _ in 0..200 {
        text = std::fs::read_to_string(d.join("played")).unwrap_or_default();
        if text.lines().count() >= 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(text.contains("0.250 ") && text.contains("notify.wav"), "{text}");
    assert!(text.contains(&d.join("config/sounds/trash.wav").display().to_string()), "{text}");
    let built = sound::file(Sfx::Notify).unwrap();
    assert!(std::fs::read(&built).unwrap().starts_with(b"RIFF") && built.starts_with(d.join("cache")));
    let _ = std::fs::remove_dir_all(d);
}
