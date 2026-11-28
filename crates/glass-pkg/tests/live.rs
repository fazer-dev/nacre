//! Read-only checks against this computer and the AUR: `cargo test -p glass-pkg --test live -- --ignored --nocapture`.
//! Nothing is installed or removed; fresh package lists go into a temporary folder.
use glass_pkg::*;

#[test]
#[ignore = "reads this computer and contacts the AUR, mirrors and Flathub"]
fn live_reads() {
    let s = Real;
    let all = installed(&s).unwrap();
    println!("installed: {} ({} chosen, {} from AUR/local)", all.len(), all.iter().filter(|p| p.explicit).count(), all.iter().filter(|p| p.source == Source::Aur).count());
    assert!(all.len() > 100);
    let r = search_repos(&s, "pacman").unwrap();
    println!("repo search: {} results, first {} {} [{}]", r.len(), r[0].name, r[0].version, r[0].origin);
    assert_eq!(r[0].name, "pacman");
    let d = details(&s, &r[0]).unwrap();
    println!("details: {:?}", &d[..3]);
    assert!(d.iter().any(|(k, _)| k == "Name"));
    println!("would remove with fzf-like check: {:?}", affected(&s, &Package { name: "zlib".into(), ..Default::default() }, true).map(|v| v.len()).map_err(|e| e.lines().next().unwrap_or("").to_string()));
    let a = search_aur(&s, "paru").unwrap();
    println!("AUR search: {} results, first {} ({} votes)", a.len(), a[0].name, a[0].votes);
    println!("PKGBUILD starts: {:?}", pkgbuild(&s, &a[0].name).unwrap().lines().next());
    let f = flatpak_installed(&s).unwrap();
    println!("flatpak installed: {}, remotes: {:?}", f.len(), flatpak_remotes(&s).unwrap().iter().map(|r| (r.0.clone(), r.2)).collect::<Vec<_>>());
    println!("flatpak search: {} results", flatpak_search(&s, "firefox").unwrap().len());
    let u = updates(&s, &std::env::temp_dir().join("glass-pkg-live-db"));
    println!("updates: {} ({} repo, {} AUR, {} flatpak); notes: {:?}", u.packages.len(), u.packages.iter().filter(|p| p.source == Source::Repo).count(), u.packages.iter().filter(|p| p.source == Source::Aur).count(), u.packages.iter().filter(|p| p.source == Source::Flatpak).count(), u.notes);
}
