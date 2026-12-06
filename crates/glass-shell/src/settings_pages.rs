//! The Settings tree: every page, where it lives and what draws it. Adding a page means adding one entry to [`PAGES`] (and
//! its id); the sidebar, the links on the parent page, the back button, search and the keyboard follow from it.
use super::*;
use glass_ui::icons::SettingsGlyph as G;

pub const P_NETWORK: usize = 0;
pub const P_BLUETOOTH: usize = 1;
pub const P_SOUND: usize = 2;
pub const P_POWER: usize = 3;
pub const P_GENERAL: usize = 4;
pub const P_APPEARANCE: usize = 5;
pub const P_GLASS: usize = 6;
pub const P_TASKBAR: usize = 7;
pub const P_NOTIFICATIONS: usize = 8;
pub const P_ACCESSIBILITY: usize = 9;
pub const P_SOFTWARE: usize = 10;
pub const P_DISPLAYS: usize = 11;
pub const P_WIDGETS: usize = 12;
pub const P_ACCOUNTS: usize = 13;
pub const P_SECURITY: usize = 14;
pub const P_LOCKSCREEN: usize = 15;
pub const P_KEYBOARD: usize = 16;
pub const P_MOUSE: usize = 17;
pub const P_ABOUT: usize = 18;
pub const P_DATETIME: usize = 19;
pub const P_DEFAULTS: usize = 20;
pub const P_RESET: usize = 21;
pub const P_WALLPAPER: usize = 22;
pub const P_FONTS: usize = 23;
pub const P_WINDOWS: usize = 24;
pub const P_CONTROLLERS: usize = 25;
pub const P_ICONS: usize = 26;
pub const P_ANIMATIONS: usize = 27;
pub const P_GRAPHICS: usize = 28;
pub const P_SHORTCUTS: usize = 29;
pub const P_UPDATES: usize = 30;
pub const P_PRINTERS: usize = 31;
pub const P_DRIVES: usize = 32;
pub const P_THEMES: usize = 33;
pub const P_NET_DETAILS: usize = 34;
pub const P_NET_SAVED: usize = 35;
pub const P_NET_VPN: usize = 36;
pub const P_HOME: usize = 37;
pub const N_PAGES: usize = 38;

pub struct PageDef {
    pub id: usize,
    pub title: &'static str,
    /// One line under the page's link on its parent.
    pub about: &'static str,
    pub glyph: G,
    /// The page it is opened from; `None` = it is in the sidebar (see [`GROUPS`]).
    pub parent: Option<usize>,
    pub(super) draw: fn(&mut Desktop, &mut Canvas, usize),
}

macro_rules! pages {
    ($( $id:ident, $title:literal, $about:literal, $glyph:ident, $parent:expr, $draw:expr; )*) => {
        &[$( PageDef { id: $id, title: $title, about: $about, glyph: G::$glyph, parent: $parent, draw: $draw } ),*]
    };
}

/// Listed by id (`PAGES[p].id == p`). The order of sub-pages on their parent follows the order here.
pub static PAGES: &[PageDef] = pages![
    P_NETWORK, "Wi-Fi & Network", "Wireless networks", Network, None, |d, c, i| d.page_network(c, i);
    P_BLUETOOTH, "Bluetooth", "Devices", Bluetooth, None, |d, c, _| d.page_bluetooth(c);
    P_SOUND, "Sound", "Volume and output", Sound, None, |d, c, _| d.page_sound(c);
    P_POWER, "Power & Battery", "Battery, brightness, session", Power, None, |d, c, _| d.page_power(c);
    P_GENERAL, "General", "About, software, date, default apps", General, None, |d, c, _| d.page_general_tools(c);
    P_APPEARANCE, "Appearance", "Light and dark, colours", Appearance, None, |d, c, _| d.page_appearance(c);
    P_GLASS, "Glass", "The material: frost, lens and highlights", Glass, Some(P_APPEARANCE), |d, c, _| d.page_glass(c);
    P_TASKBAR, "Desktop & Taskbar", "Taskbar style, size and desktops", Taskbar, None, |d, c, _| d.page_taskbar(c);
    P_NOTIFICATIONS, "Notifications", "Pop-ups and do not disturb", Notifications, None, |d, c, _| d.page_notifications(c);
    P_ACCESSIBILITY, "Accessibility", "Text size, contrast, motion", Accessibility, None, |d, c, _| d.page_accessibility(c);
    P_SOFTWARE, "Software", "Installed applications", Software, Some(P_GENERAL), |d, c, _| d.page_software(c);
    P_DISPLAYS, "Displays", "Resolution and scale", Displays, None, |d, c, _| d.page_displays(c);
    P_WIDGETS, "Widgets", "Clock, calendar and more on the desktop", Widgets, Some(P_TASKBAR), |d, c, _| d.page_widgets(c);
    P_ACCOUNTS, "Users & Accounts", "People on this computer", Accounts, None, |d, c, _| d.page_accounts(c);
    P_SECURITY, "Privacy & Security", "Screen lock and signing in", Security, None, |d, c, _| d.page_security(c);
    P_LOCKSCREEN, "Lock Screen", "Look and idle lock", LockScreen, None, |d, c, _| d.page_lockscreen(c);
    P_KEYBOARD, "Keyboard", "Layouts, keys, repeat", Keyboard, None, |d, c, _| d.page_keyboard(c);
    P_MOUSE, "Mouse & Touchpad", "Pointer speed and gestures", Mouse, None, |d, c, _| d.page_mouse(c);
    P_ABOUT, "About", "This computer and Nacre", General, Some(P_GENERAL), |d, c, _| d.page_about(c);
    P_DATETIME, "Date & Time", "Clock format and date", LockScreen, Some(P_GENERAL), |d, c, _| d.page_datetime(c);
    P_DEFAULTS, "Default Apps", "What opens links, videos, pictures and files", Software, Some(P_GENERAL), |d, c, _| d.page_defaults(c);
    P_RESET, "Reset", "Restore the default settings", Power, Some(P_GENERAL), |d, c, _| d.page_reset(c);
    P_WALLPAPER, "Wallpaper", "Pictures, cropping, animation", Appearance, None, |d, c, _| d.page_wallpaper(c);
    P_FONTS, "Fonts", "Interface font and font themes", Keyboard, Some(P_APPEARANCE), |d, c, _| d.page_fonts(c);
    P_WINDOWS, "Windows", "Title bars, buttons, corners and borders", Displays, Some(P_TASKBAR), |d, c, _| d.page_windows(c);
    P_CONTROLLERS, "Game Controllers", "Connected controllers and a button test", Widgets, None, |d, c, _| d.controllers_section(c);
    P_ICONS, "Icons", "Tinted, clear or dark app icons", Widgets, Some(P_APPEARANCE), |d, c, _| d.page_icons(c);
    P_ANIMATIONS, "Animations", "Packs, window effects, speed and hover", Power, Some(P_APPEARANCE), |d, c, _| d.page_animations(c);
    P_GRAPHICS, "Graphics", "Graphics cards, drivers and readiness for games", Displays, Some(P_DISPLAYS), |d, c, _| d.page_graphics(c);
    P_SHORTCUTS, "Shortcuts", "Change every system keyboard shortcut", Keyboard, Some(P_KEYBOARD), |d, c, _| d.page_shortcuts(c);
    P_UPDATES, "Software Updates", "New versions of the system and applications", Software, None, |d, c, _| d.page_updates(c);
    P_PRINTERS, "Printers", "Printers, their settings and the queue", Printer, None, |d, c, _| d.page_printers(c);
    P_DRIVES, "Drives", "Sticks, cards and external disks", Software, None, |d, c, _| d.page_drives(c);
    P_THEMES, "Themes", "One choice for wallpaper, glass, taskbar, font and widgets", Appearance, Some(P_APPEARANCE), |d, c, _| d.page_themes(c);
    P_NET_DETAILS, "Connection Details", "Addresses, DNS, metering and private hardware address", Network, Some(P_NETWORK), |d, c, _| d.page_net_details(c);
    P_NET_SAVED, "Saved Networks", "Forget a network or join a hidden one", Network, Some(P_NETWORK), |d, c, _| d.page_net_saved(c);
    P_NET_VPN, "VPN", "WireGuard, other VPNs and Tailscale", Network, Some(P_NETWORK), |d, c, _| d.page_net_vpn(c);
    P_HOME, "Home", "Your computer at a glance", General, None, |d, c, i| d.page_home(c, i);
];

/// The sidebar, grouped like macOS System Settings: connectivity, attention, the system and its look, people, input.
pub const GROUPS: [&[usize]; 6] = [
    &[P_HOME],
    &[P_NETWORK, P_BLUETOOTH],
    &[P_NOTIFICATIONS, P_SOUND],
    &[P_GENERAL, P_UPDATES, P_APPEARANCE, P_WALLPAPER, P_TASKBAR, P_DISPLAYS, P_ACCESSIBILITY, P_POWER],
    &[P_LOCKSCREEN, P_SECURITY, P_ACCOUNTS],
    &[P_KEYBOARD, P_MOUSE, P_CONTROLLERS, P_PRINTERS, P_DRIVES],
];

pub fn page_title(p: usize) -> &'static str {
    PAGES[p.min(N_PAGES - 1)].title
}
/// The sidebar page a page belongs to (itself for a sidebar page).
pub fn page_root(mut p: usize) -> usize {
    while let Some(up) = PAGES[p.min(N_PAGES - 1)].parent {
        p = up;
    }
    p
}
/// The sub-pages opened from `p`, in the order they are listed.
pub fn page_children(p: usize) -> impl Iterator<Item = &'static PageDef> {
    let mut v: Vec<&'static PageDef> = PAGES.iter().filter(|d| d.parent == Some(p)).collect();
    // the order on the parent page where it differs from the order of the list
    v.sort_by_key(|d| match d.id {
        P_ABOUT | P_THEMES => 0,
        P_SOFTWARE => 1,
        id => id + 2,
    });
    v.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_tree_is_complete_and_every_page_is_reachable() {
        assert_eq!(PAGES.len(), N_PAGES);
        for (i, d) in PAGES.iter().enumerate() {
            assert_eq!(d.id, i, "{} is out of place", d.title);
            let root = page_root(i);
            assert_eq!(GROUPS.iter().flat_map(|g| g.iter()).filter(|&&p| p == root).count(), 1, "{} is not reachable from the sidebar exactly once", d.title);
            assert!(d.parent.is_none() == GROUPS.iter().any(|g| g.contains(&i)), "{}: sidebar pages have no parent, sub-pages are not in the sidebar", d.title);
        }
        let mut titles: Vec<&str> = PAGES.iter().map(|d| d.title).collect();
        titles.sort();
        titles.dedup();
        assert_eq!(titles.len(), N_PAGES, "page titles are unique");
    }
}
