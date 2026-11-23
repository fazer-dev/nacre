//! The default-browser helpers: the generated `xdg-open` shim sends web links to the chosen browser and everything
//! else to the real xdg-open. Runs the real scripts with fake browsers.
use glass_shell::apps::DesktopApp;
use glass_shell::links;
use glass_ui::Settings;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

fn app(id: &str, argv: &[&str], browser: bool) -> DesktopApp {
    DesktopApp { id: id.into(), name: id.trim_end_matches(".desktop").into(), wm_class: String::new(), argv: argv.iter().map(|s| s.to_string()).collect(), comment: String::new(), browser, ..Default::default() }
}
fn script(path: &std::path::Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn xdg_open_shim_routes_links_to_the_chosen_browser() {
    let root = std::env::temp_dir().join(format!("glass-links-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    let fakebin = root.join("fakebin");
    std::fs::create_dir_all(&fakebin).unwrap();
    let log = root.join("calls.log");
    // fake browsers and a fake "real" xdg-open each record how they were called
    script(&fakebin.join("fox"), &format!("echo \"fox $*\" >> {}", log.display()));
    script(&fakebin.join("bird"), &format!("echo \"bird $*\" >> {}", log.display()));
    script(&fakebin.join("xdg-open"), &format!("echo \"real $*\" >> {}", log.display()));
    // SAFETY: this integration test is single-threaded and owns these variables.
    unsafe {
        std::env::set_var("GLASS_DATA_DIR", &data);
    }
    let apps = vec![app("fox.desktop", &["fox", "--new-window"], true), app("bird.desktop", &["bird"], true), app("calc.desktop", &["calc"], false)];
    let mut s = Settings::default();

    // no preference: the first installed browser is used
    assert_eq!(links::chosen(&s, &apps).unwrap().id, "fox.desktop");
    s.default_browser = "bird.desktop".into();
    assert_eq!(links::chosen(&s, &apps).unwrap().id, "bird.desktop");
    links::install_helpers(&s, &apps).unwrap();
    assert!(data.join("bin/xdg-open").exists() && data.join("bin/glass-open-url").exists());
    assert_eq!(std::fs::read_to_string(data.join("default-browser")).unwrap(), "bird\n");

    let run = |prog: &str, arg: &str| {
        let mut cmd = Command::new(prog);
        cmd.arg(arg).env("PATH", format!("{}:/usr/bin:/bin", fakebin.display())).env("GLASS_DATA_DIR", &data);
        links::apply_env(&mut cmd); // what the session does for every app it starts
        assert!(cmd.status().unwrap().success(), "{prog} {arg}");
    };
    // programs find the shim as `xdg-open` because the session puts it first in PATH
    run("xdg-open", "https://example.org/a?b=1&c=2");
    // $BROWSER-style callers use the helper directly
    let helper = data.join("bin/glass-open-url");
    run(helper.to_str().unwrap(), "http://example.net/");
    // non-web things go to the real xdg-open
    run("xdg-open", "mailto:someone@example.org");
    run("xdg-open", "/home/user/Documents/report.pdf");
    // local HTML goes to the browser
    run("xdg-open", "/tmp/page.html");
    // switching the preference rewrites the file and the very next link follows it
    s.default_browser = "fox.desktop".into();
    links::install_helpers(&s, &apps).unwrap();
    run("xdg-open", "https://example.org/after-switch");
    let calls = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = calls.lines().collect();
    assert_eq!(
        lines,
        vec![
            "bird https://example.org/a?b=1&c=2",
            "bird http://example.net/",
            "real mailto:someone@example.org",
            "real /home/user/Documents/report.pdf",
            "bird /tmp/page.html",
            "fox --new-window https://example.org/after-switch",
        ]
    );
    // the helper only ever writes inside the Glass data dir
    assert!(!root.join("fakebin/default-browser").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn only_web_links_are_accepted_and_desktop_entries_are_classified() {
    assert!(links::is_web_url("https://example.org") && links::is_web_url("HTTP://EXAMPLE.ORG/x"));
    for bad in ["file:///etc/passwd", "javascript:alert(1)", "ftp://x", "https://a\nb", "", "example.org"] {
        assert!(!links::is_web_url(bad), "{bad}");
    }
    let ff = "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox %u\nMimeType=text/html;x-scheme-handler/http;x-scheme-handler/https;\n";
    let br = "[Desktop Entry]\nType=Application\nName=Other\nExec=other %U\nCategories=Network;WebBrowser;\n";
    let ed = "[Desktop Entry]\nType=Application\nName=Editor\nExec=ed %f\nMimeType=text/plain;\n";
    assert!(glass_shell::apps::parse_desktop(ff).unwrap().browser);
    assert!(glass_shell::apps::parse_desktop(br).unwrap().browser);
    assert!(!glass_shell::apps::parse_desktop(ed).unwrap().browser);
    // no browser installed: no command, and nothing is launched
    assert!(links::open_argv(&Settings::default(), &[], "https://example.org").is_none());
}
