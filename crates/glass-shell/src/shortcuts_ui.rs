//! Shortcuts on the desktop (a widget that starts an application or opens a web address), and the dialog that sets
//! them up or gives an application another icon.
use super::*;
use super::widgets::{Widget, WidgetAction, WidgetCtx};
use glass_ui::edit::Key;
use glass_ui::field::Field;
use glass_ui::glyphs;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shortcut {
    /// A web address rather than an application.
    pub web: bool,
    /// The application's desktop id, or the address.
    pub target: String,
    /// Shown under the icon (empty: the application's name, or the address's site).
    pub label: String,
    /// A Nacre icon ("star:blue"); empty: the application's own, or a globe.
    pub icon: String,
}

fn escape(s: &str) -> String {
    s.replace('%', "%25").replace(';', "%3B").replace('\n', " ")
}
fn unescape(s: &str) -> String {
    s.replace("%3B", ";").replace("%25", "%")
}

/// A typed web address as it will be opened (a missing "https://" is added); `None` if it is not one.
pub fn web_address(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || t.contains(char::is_whitespace) || t.len() > 2000 {
        return None;
    }
    let u = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    let host = u.split("://").nth(1)?.split(['/', '?', '#']).next().unwrap_or("");
    (crate::links::is_web_url(&u) && (host.contains('.') || host.starts_with("localhost"))).then_some(u)
}
fn site(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or("").trim_start_matches("www.").to_string()
}

pub struct ShortcutWidget {
    pub s: Shortcut,
    pub card: bool,
}
impl Widget for ShortcutWidget {
    fn kind(&self) -> &'static str {
        "shortcut"
    }
    fn title(&self) -> &'static str {
        "Shortcut"
    }
    fn about(&self) -> &'static str {
        "Open an app or a website"
    }
    fn sizes(&self) -> &'static [(u8, u8)] {
        &[(1, 1), (2, 2), (2, 1)]
    }
    fn min_size(&self) -> (f32, f32) {
        (76.0, 76.0)
    }
    fn config(&self) -> String {
        format!("card={};web={};target={};label={};icon={}", u8::from(self.card), u8::from(self.s.web), escape(&self.s.target), escape(&self.s.label), self.s.icon)
    }
    fn set_config(&mut self, c: &str) {
        for part in c.split(';') {
            match part.split_once('=') {
                Some(("card", v)) => self.card = v != "0",
                Some(("web", v)) => self.s.web = v == "1",
                Some(("target", v)) => self.s.target = unescape(v),
                Some(("label", v)) => self.s.label = unescape(v),
                Some(("icon", v)) => self.s.icon = v.to_string(),
                _ => {}
            }
        }
    }
    fn bare(&self) -> bool {
        !self.card
    }
    fn card_choice(&self) -> bool {
        true
    }
    fn shortcut(&self) -> Option<&Shortcut> {
        Some(&self.s)
    }
    fn draw(&mut self, _c: &mut Canvas, _r: Rect, _size: usize, _cx: &WidgetCtx) -> Option<WidgetAction> {
        None
    }
}

/// What the dialog is setting.
#[derive(Clone, Debug, PartialEq)]
pub enum Editing {
    /// The shortcut widget at this place in the list.
    Shortcut(usize),
    /// The icon of an installed application.
    AppIcon(String),
}

pub struct ShortcutDialog {
    pub what: Editing,
    pub draft: Shortcut,
    pub search: Field,
    pub url: Field,
    pub name: Field,
    /// 0 search / address, 1 name
    pub focus: usize,
    pub scroll: usize,
    pub error: Option<String>,
    /// A widget just added: giving up removes it.
    pub new: bool,
}

const ROW: f32 = 34.0;
const SHOWN: usize = 5;

impl Desktop {
    fn app_name(&self, id: &str) -> String {
        if let Some(a) = bar_items::builtin_of(id) {
            return APPS[a].name.to_string();
        }
        self.installed.iter().find(|a| a.id == id).map_or_else(|| id.trim_end_matches(".desktop").to_string(), |a| a.name.clone())
    }
    /// Set up (or change) the shortcut widget `i`.
    pub fn edit_shortcut(&mut self, i: usize, new: bool) {
        let Some(s) = self.widgets.items.get(i).and_then(|p| p.w.shortcut()).cloned() else { return };
        let url = if s.web { s.target.clone() } else { String::new() };
        self.shortcut_dialog = Some(ShortcutDialog { what: Editing::Shortcut(i), url: Field::new(&url, false), name: Field::new(&s.label, false), search: Field::new("", false), focus: 0, scroll: 0, error: None, new, draft: s });
    }
    /// Choose another icon for an installed application.
    pub fn choose_app_icon(&mut self, id: &str) {
        let draft = Shortcut { target: id.to_string(), icon: glyphs::chosen(&format!("app:{id}")).unwrap_or_default(), ..Default::default() };
        self.shortcut_dialog = Some(ShortcutDialog { what: Editing::AppIcon(id.to_string()), draft, search: Field::new("", false), url: Field::new("", false), name: Field::new("", false), focus: 0, scroll: 0, error: None, new: false });
    }
    /// The applications the search matches, by name.
    fn shortcut_matches(&self) -> Vec<(String, String)> {
        let Some(d) = &self.shortcut_dialog else { return vec![] };
        let q = d.search.text().to_lowercase();
        let mut v: Vec<(String, String)> = self.installed.iter().filter(|a| q.is_empty() || a.name.to_lowercase().contains(&q)).map(|a| (a.id.clone(), a.name.clone())).collect();
        v.sort_by_key(|a| a.1.to_lowercase());
        v
    }
    pub fn close_shortcut_dialog(&mut self) {
        if let Some(d) = self.shortcut_dialog.take() {
            if let (Editing::Shortcut(i), true) = (d.what, d.new) {
                if self.widgets.items.get(i).and_then(|p| p.w.shortcut()).is_some_and(|s| s.target.is_empty()) {
                    self.widgets.items.remove(i);
                    self.widgets_save();
                }
            }
        }
    }
    /// "Done": keep what the dialog shows.
    pub fn apply_shortcut_dialog(&mut self) {
        let Some(d) = self.shortcut_dialog.as_mut() else { return };
        match d.what.clone() {
            Editing::AppIcon(id) => {
                let icon = d.draft.icon.clone();
                self.shortcut_dialog = None;
                if let Err(e) = glyphs::choose(&format!("app:{id}"), Some(&icon).filter(|i| !i.is_empty()).map(String::as_str)) {
                    self.notify("The icon could not be saved", &e.to_string());
                }
            }
            Editing::Shortcut(i) => {
                let mut s = d.draft.clone();
                s.label = d.name.text().trim().to_string();
                if s.web {
                    match web_address(d.url.text()) {
                        Some(u) => s.target = u,
                        None => {
                            d.error = Some("That is not a web address (for example example.org)".into());
                            return;
                        }
                    }
                } else if !self.installed.iter().any(|a| a.id == s.target) {
                    d.error = Some("Pick an application from the list".into());
                    return;
                }
                if let Some(p) = self.widgets.items.get_mut(i) {
                    let card = u8::from(!p.w.bare());
                    let w = ShortcutWidget { s, card: card == 1 };
                    p.w.set_config(&w.config());
                }
                self.shortcut_dialog = None;
                self.widgets_save();
            }
        }
    }
    /// Start what a shortcut points at.
    pub fn run_shortcut(&mut self, i: usize) {
        let Some(s) = self.widgets.items.get(i).and_then(|p| p.w.shortcut()).cloned() else { return };
        if s.target.is_empty() {
            return self.edit_shortcut(i, false);
        }
        if s.web {
            self.open_url(&s.target);
        } else {
            match self.installed.iter().position(|a| a.id == s.target) {
                Some(k) => {
                    let argv = crate::apps::launch_argv(&self.installed[k]);
                    self.events.push(ShellEvent::Launch { argv });
                }
                None => {
                    self.notify("Shortcut", "That application is not installed any more.");
                }
            }
        }
    }
    /// The picture for a shortcut or an application, in `r`.
    fn draw_target_icon(&mut self, c: &mut Canvas, r: Rect, s: &Shortcut) {
        if !s.icon.is_empty() && glyphs::parse(&s.icon).is_some() {
            return glyphs::tile(c, r, &s.icon);
        }
        if s.web {
            return glyphs::tile(c, r, "globe:blue");
        }
        match self.installed.iter().position(|a| a.id == s.target) {
            Some(k) => {
                if let Some(pm) = self.installed_icon(k) {
                    glass_ui::icons::themed_icon(c, r, &pm);
                } else if let Some(i) = glass_ui::icons::for_app(&s.target) {
                    app_icon(c, r, i);
                } else {
                    app_icon(c, r, Icon::Generic);
                }
            }
            None => glyphs::tile(c, r, "link:gray"),
        }
    }
    /// A shortcut widget's contents (called with its layer open by the widgets).
    pub(super) fn draw_shortcut(&mut self, c: &mut Canvas, i: usize, r: Rect, live: bool) {
        let Some((s, bare)) = self.widgets.items.get(i).and_then(|p| p.w.shortcut().cloned().map(|s| (s, p.w.bare()))) else { return };
        let t = self.tokens.clone();
        let hover = live && r.contains(self.ui.mx, self.ui.my);
        if hover {
            c.fill_rrect(r.inset(3.0), t.rad(15.0), t.wash(22));
        }
        let label = if !s.label.is_empty() {
            s.label.clone()
        } else if s.target.is_empty() {
            "Set up".to_string()
        } else if s.web {
            site(&s.target)
        } else {
            self.app_name(&s.target)
        };
        let named = r.h >= 70.0;
        let side = (r.w - 24.0).min(r.h - if named { 34.0 } else { 16.0 }).clamp(24.0, 128.0);
        let icon = Rect::new(r.x + (r.w - side) / 2.0, r.y + (r.h - side - if named { 20.0 } else { 0.0 }) / 2.0, side, side);
        self.draw_target_icon(c, icon, &s);
        if named {
            let text = c.ellipsize(&label, 12.0, true, r.w - 10.0);
            let w = c.text_width(&text, 12.0, true);
            let (x, y) = (r.x + (r.w - w) / 2.0, icon.bottom() + 16.0);
            if bare {
                for (dx, dy) in [(0.0, 1.2), (1.0, 1.8), (-1.0, 1.8)] {
                    c.text(x + dx, y + dy, &text, 12.0, true, [0, 0, 0, 130]);
                }
            }
            c.text(x, y, &text, 12.0, true, if bare { [255, 255, 255, 250] } else { t.text });
        }
        if live && hover && self.ui.clicked {
            self.ui.clicked = false;
            self.run_shortcut(i);
        }
    }
    pub(super) fn shortcut_key_text(&mut self, text: &str) {
        if let Some(d) = self.shortcut_dialog.as_mut() {
            if matches!(d.what, Editing::Shortcut(_)) {
                let field = if d.focus == 1 { &mut d.name } else if d.draft.web { &mut d.url } else { &mut d.search };
                field.paste(text);
                d.scroll = 0;
                d.error = None;
            }
        }
    }
    pub(super) fn shortcut_key(&mut self, key: Key) {
        let m = self.key_mods;
        let Some(d) = self.shortcut_dialog.as_mut() else { return };
        match key {
            Key::Enter => self.apply_shortcut_dialog(),
            Key::Tab => d.focus = 1 - d.focus,
            _ => {
                let field = if d.focus == 1 { &mut d.name } else if d.draft.web { &mut d.url } else { &mut d.search };
                let out = field.key(key, m);
                d.scroll = 0;
                d.error = None;
                self.clipboard_of(out);
            }
        }
    }
    pub(super) fn shortcut_wheel(&mut self, lines: f32) -> bool {
        let n = self.shortcut_matches().len();
        let Some(d) = self.shortcut_dialog.as_mut() else { return false };
        d.scroll = (d.scroll as i64 + (lines * 2.0).round() as i64).clamp(0, n.saturating_sub(SHOWN) as i64) as usize;
        true
    }
    pub(super) fn draw_shortcut_dialog(&mut self, c: &mut Canvas) {
        let Some(d) = &self.shortcut_dialog else { return };
        let (what, web, target, icon, focus, scroll, error) = (d.what.clone(), d.draft.web, d.draft.target.clone(), d.draft.icon.clone(), d.focus, d.scroll, d.error.clone());
        let t = self.tokens.clone();
        let is_shortcut = matches!(what, Editing::Shortcut(_));
        let matches = self.shortcut_matches();
        c.fill_rrect(Rect::new(0.0, 0.0, self.w, self.h), 0.0, [0, 0, 0, 140]);
        let p = self.primary();
        let (cw, ch) = ((p.w - 40.0).min(560.0), (p.h - 30.0).min(if is_shortcut { 660.0 } else { 440.0 }));
        let card = Rect::new(p.x + (p.w - cw) / 2.0, p.y + (p.h - ch) / 2.0, cw, ch);
        c.soft_shadow(card, 22.0, 28.0, 0.8);
        c.glass(card, t.rad(22.0), &t);
        let title = match &what {
            Editing::Shortcut(_) => "Shortcut".to_string(),
            Editing::AppIcon(id) => format!("Icon for {}", self.app_name(id)),
        };
        let title = c.ellipsize(&title, 18.0, true, card.w - 52.0);
        c.text(card.x + 24.0, card.y + 36.0, &title, 18.0, true, t.text);
        let (x, w) = (card.x + 24.0, card.w - 48.0);
        let mut y = card.y + 52.0;
        let mut pick: Option<String> = None;
        let mut set_web = None;
        let mut set_focus = None;
        if is_shortcut {
            for (k, label) in ["Application", "Web address"].iter().enumerate() {
                let b = Rect::new(x + k as f32 * 128.0, y, 122.0, 30.0);
                self.reg_crop(&format!("shortcut tab:{label}"), b);
                if self.ui.button(c, &t, 9980 + k as u32, b, label, web == (k == 1)) {
                    set_web = Some(k == 1);
                }
            }
            y += 40.0;
            let field_rect = Rect::new(x, y, w, 34.0);
            self.reg_crop("shortcut main field", field_rect);
            if self.ui.clicked && field_rect.contains(self.ui.mx, self.ui.my) {
                set_focus = Some(0);
            }
            let (mx, my, clicked, down) = (self.ui.mx, self.ui.my, self.ui.clicked, self.ui.down);
            if let Some(d) = self.shortcut_dialog.as_mut() {
                let field = if web { &mut d.url } else { &mut d.search };
                field.draw(c, &t, field_rect, if web { "example.org/page" } else { "Search applications" }, focus == 0);
                if down && field_rect.contains(mx, my) {
                    field.point(mx, my, !clicked);
                }
            }
            y += 42.0;
            if !web {
                for (k, (id, name)) in matches.iter().enumerate().skip(scroll).take(SHOWN) {
                    let r = Rect::new(x, y + (k - scroll) as f32 * ROW, w, ROW - 2.0);
                    self.reg_crop(&format!("shortcut app:{id}"), r);
                    let hover = r.contains(self.ui.mx, self.ui.my);
                    if *id == target {
                        c.fill_rrect(r, 8.0, [t.accent[0], t.accent[1], t.accent[2], 80]);
                    } else if hover {
                        c.fill_rrect(r, 8.0, t.wash(20));
                    }
                    let s = Shortcut { target: id.clone(), ..Default::default() };
                    self.draw_target_icon(c, Rect::new(r.x + 8.0, r.y + 4.0, 24.0, 24.0), &s);
                    let name = c.ellipsize(name, 13.5, false, r.w - 50.0);
                    c.text(r.x + 42.0, r.y + 21.0, &name, 13.5, false, t.text);
                    if hover && self.ui.clicked {
                        pick = Some(id.clone());
                        self.ui.clicked = false;
                    }
                }
                if matches.is_empty() {
                    c.text(x + 4.0, y + 22.0, "No application matches.", 13.0, false, t.text_dim);
                }
                y += SHOWN as f32 * ROW + 6.0;
            }
            c.text(x, y + 12.0, "Name (optional)", 12.0, true, t.text_dim);
            let name_rect = Rect::new(x, y + 18.0, w, 32.0);
            self.reg_crop("shortcut name field", name_rect);
            if self.ui.clicked && name_rect.contains(self.ui.mx, self.ui.my) {
                set_focus = Some(1);
            }
            let (mx, my, clicked, down) = (self.ui.mx, self.ui.my, self.ui.clicked, self.ui.down);
            if let Some(d) = self.shortcut_dialog.as_mut() {
                d.name.draw(c, &t, name_rect, "Shown under the icon", focus == 1);
                if down && name_rect.contains(mx, my) {
                    d.name.point(mx, my, !clicked);
                }
            }
            y += 60.0;
        }
        c.text(x, y + 14.0, "Icon", 12.0, true, t.text_dim);
        let default = Rect::new(x + w - 150.0, y - 4.0, 150.0, 26.0);
        self.reg_crop("shortcut default icon", default);
        let mut new_icon = None;
        if self.ui.button(c, &t, 9983, default, if web { "Default (globe)" } else { "The app's own" }, icon.is_empty()) {
            new_icon = Some(String::new());
        }
        let area = Rect::new(x, y + 28.0, w, (card.bottom() - 62.0 - (y + 28.0)).max(40.0));
        let current = (!icon.is_empty()).then_some(icon.as_str());
        let (hits, _) = glyphs::picker(c, &t, area, current, (self.ui.mx, self.ui.my));
        for (name, r) in &hits {
            self.reg_crop(&format!("shortcut {name}"), *r);
            if r.contains(self.ui.mx, self.ui.my) && self.ui.clicked {
                new_icon = glyphs::picked(current, name);
                self.ui.clicked = false;
            }
        }
        if let Some(e) = error {
            let e = c.ellipsize(&e, 12.5, false, w - 220.0);
            c.text(x, card.bottom() - 26.0, &e, 12.5, false, t.danger);
        }
        let done = Rect::new(card.right() - 24.0 - 96.0, card.bottom() - 48.0, 96.0, 34.0);
        let cancel = Rect::new(done.x - 104.0, done.y, 96.0, 34.0);
        self.reg_crop("shortcut done", done);
        self.reg_crop("shortcut cancel", cancel);
        let ok = self.ui.button(c, &t, 9984, done, "Done", true);
        let no = self.ui.button(c, &t, 9985, cancel, "Cancel", false);
        if let Some(d) = self.shortcut_dialog.as_mut() {
            if let Some(v) = set_web {
                if d.draft.web != v {
                    d.draft.web = v;
                    d.draft.target.clear();
                    d.focus = 0;
                    d.error = None;
                }
            }
            if let Some(id) = pick {
                d.draft.target = id;
                d.error = None;
            }
            if let Some(f) = set_focus {
                d.focus = f;
            }
            if let Some(i) = new_icon {
                d.draft.icon = i;
            }
        }
        if ok {
            self.apply_shortcut_dialog();
        } else if no {
            self.close_shortcut_dialog();
        }
        self.settings_busy = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn web_addresses_and_saved_choices() {
        assert_eq!(web_address(" example.org/a?b=1 ").as_deref(), Some("https://example.org/a?b=1"));
        assert_eq!(web_address("http://localhost:8080").as_deref(), Some("http://localhost:8080"));
        for bad in ["", "hello", "two words.com", "file:///etc/passwd", "javascript:alert(1)", "ftp://x.org"] {
            assert_eq!(web_address(bad), None, "{bad}");
        }
        assert_eq!(site("https://www.example.org/x"), "example.org");
        let s = Shortcut { web: true, target: "https://e.org/a;b=%2F".into(), label: "A; = b".into(), icon: "star:red".into() };
        let a = ShortcutWidget { s: s.clone(), card: false };
        let mut b = ShortcutWidget { s: Shortcut::default(), card: true };
        b.set_config(&a.config());
        assert_eq!((b.s, b.card), (s, false));
    }
}
