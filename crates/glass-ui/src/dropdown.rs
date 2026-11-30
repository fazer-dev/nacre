//! A drop-down list with type-to-search, used by Settings and the installer. The owner keeps a [`Dropdown`] while it is open,
//! hides pointer and keys from the controls underneath, calls [`Dropdown::draw`] last and acts on the [`Outcome`].
use crate::caret::{Caret, Style};
use crate::edit::{Key, Mods};
use crate::tokens::Tokens;
use crate::{Canvas, Rect};

const ROW: f32 = 30.0;
/// Lists longer than this get a search field.
const SEARCH_FROM: usize = 9;

#[derive(Clone, Copy, Default, Debug)]
pub struct Input {
    pub mx: f32,
    pub my: f32,
    /// The pointer button went down this frame.
    pub clicked: bool,
    /// Wheel movement in lines since the last frame.
    pub wheel: f32,
    pub up: bool,
    pub down: bool,
    pub enter: bool,
    pub escape: bool,
    pub backspace: bool,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Open,
    /// The option with this index (into the full list) was chosen.
    Pick(usize),
    Close,
}

#[derive(Clone, Debug)]
pub struct Dropdown {
    pub options: Vec<String>,
    pub selected: usize,
    /// The control it drops from.
    pub anchor: Rect,
    pub query: String,
    caret: Caret,
    highlight: usize,
    scroll: usize,
    fresh: bool,
    always_search: bool,
    /// Where the pointer was last frame: only a moving pointer takes the highlight from the keyboard.
    pointer: Option<(f32, f32)>,
    /// Rows drawn last frame: (option index, rect).
    pub rows: Vec<(usize, Rect)>,
}

impl Dropdown {
    pub fn new(options: Vec<String>, selected: usize, anchor: Rect) -> Dropdown {
        let selected = selected.min(options.len().saturating_sub(1));
        Dropdown { options, selected, anchor, query: String::new(), caret: Caret::default(), highlight: selected, scroll: 0, fresh: true, always_search: false, pointer: None, rows: vec![] }
    }
    pub fn searchable(&self) -> bool {
        self.always_search || self.options.len() > SEARCH_FROM
    }
    /// Show the search field however short the list is.
    pub fn with_search(mut self) -> Dropdown {
        self.always_search = true;
        self
    }
    /// Indices of the options matching the search.
    pub fn matches(&self) -> Vec<usize> {
        let q = self.query.to_lowercase();
        self.options.iter().enumerate().filter(|(_, o)| q.split_whitespace().all(|w| o.to_lowercase().replace('_', " ").contains(w))).map(|(i, _)| i).collect()
    }
    pub fn type_text(&mut self, s: &str) {
        if self.searchable() {
            let before = self.query.len();
            self.caret.insert(&mut self.query, s, 40);
            if self.query.len() != before {
                self.searched();
            }
        }
    }
    fn searched(&mut self) {
        self.highlight = self.matches().first().copied().unwrap_or(0);
        self.scroll = 0;
    }
    /// A key that moves about in the search, or takes from it.
    pub fn key(&mut self, key: Key, m: Mods) {
        if self.searchable() {
            let before = self.query.clone();
            self.caret.key(&mut self.query, key, m, 40, false);
            if self.query != before {
                self.searched();
            }
        }
    }
    /// The popup's rectangle in a `w` x `h` screen: under the control, or above it when there is more room there.
    fn rect(&self, c: &mut Canvas, w: f32, h: f32) -> (Rect, usize) {
        let n = self.matches().len().max(1);
        let widest = self.options.iter().map(|o| c.text_width(o, 13.5, false)).fold(0.0f32, f32::max);
        let pw = (widest + 56.0).max(self.anchor.w).min(w - 16.0);
        let head = if self.searchable() { 40.0 } else { 0.0 };
        let below = h - self.anchor.bottom() - 12.0;
        let above = self.anchor.y - 12.0;
        let room = below.max(above).max(ROW + head + 12.0);
        let vis = (((room - head - 12.0) / ROW).floor() as usize).clamp(1, 11).min(n);
        let ph = head + vis as f32 * ROW + 12.0;
        let x = (self.anchor.right() - pw).clamp(8.0, (w - pw - 8.0).max(8.0));
        let y = if ph <= below || below >= above { self.anchor.bottom() + 4.0 } else { self.anchor.y - ph - 4.0 };
        (Rect::new(x, y.clamp(4.0, (h - ph - 4.0).max(4.0)), pw, ph), vis)
    }
    pub fn draw(&mut self, c: &mut Canvas, t: &Tokens, w: f32, h: f32, i: Input) -> Outcome {
        let (r, vis) = self.rect(c, w, h);
        let shown = self.matches();
        // keys
        let mut pos = shown.iter().position(|&k| k == self.highlight).unwrap_or(0);
        if i.down && pos + 1 < shown.len() {
            pos += 1;
        }
        if i.up {
            pos = pos.saturating_sub(1);
        }
        self.highlight = shown.get(pos).copied().unwrap_or(0);
        if i.backspace {
            self.caret.backspace(&mut self.query, false);
            self.scroll = 0;
        }
        // keep the highlighted row visible after opening or moving with the keys; the wheel scrolls freely
        let max_scroll = shown.len().saturating_sub(vis);
        if self.fresh || i.up || i.down {
            if pos < self.scroll {
                self.scroll = pos;
            } else if pos >= self.scroll + vis {
                self.scroll = pos + 1 - vis;
            }
        }
        if i.wheel != 0.0 {
            self.scroll = (self.scroll as i64 + (i.wheel * 2.0).round() as i64).max(0) as usize;
        }
        self.scroll = self.scroll.min(max_scroll);
        self.fresh = false;
        c.soft_shadow(r, 12.0, 18.0, 0.7);
        c.fill_rrect(r, 12.0, if t.dark { [t.opaque_card[0], t.opaque_card[1], t.opaque_card[2], 250] } else { [250, 250, 253, 252] });
        c.stroke_rrect(r.inset(0.5), 12.0, 1.0, t.wash(60));
        let mut y = r.y + 6.0;
        if self.searchable() {
            let f = Rect::new(r.x + 8.0, y, r.w - 16.0, 30.0);
            c.fill_rrect(f, 8.0, t.wash(22));
            if i.clicked && f.contains(i.mx, i.my) {
                self.caret.press(&self.query, i.mx, false);
                self.caret.release();
            }
            self.caret.draw(c, Rect::new(f.x + 10.0, f.y, f.w - 20.0, f.h), &self.query, &Style::new(t, 13.5, "Type to search"), true);
            y += 40.0;
        }
        let moved = self.pointer.is_some_and(|p| p != (i.mx, i.my));
        self.pointer = Some((i.mx, i.my));
        self.rows.clear();
        let mut out = Outcome::Open;
        if shown.is_empty() {
            c.text(r.x + 14.0, y + 20.0, "Nothing matches", 13.0, false, t.text_dim);
        }
        for &k in shown.iter().skip(self.scroll).take(vis) {
            let row = Rect::new(r.x + 6.0, y, r.w - 12.0, ROW);
            self.rows.push((k, row));
            let hov = row.contains(i.mx, i.my);
            if hov && (moved || i.clicked) {
                self.highlight = k;
            }
            if self.highlight == k {
                c.fill_rrect(row, 7.0, [t.accent[0], t.accent[1], t.accent[2], 220]);
            }
            let col = if self.highlight == k { [255, 255, 255, 255] } else { t.text };
            if k == self.selected {
                c.polyline(&[(row.x + 8.0, row.y + 15.0), (row.x + 12.0, row.y + 19.0), (row.x + 19.0, row.y + 10.0)], 1.8, col);
            }
            let label = c.ellipsize(&self.options[k], 13.5, false, row.w - 36.0);
            c.text(row.x + 26.0, row.y + 20.0, &label, 13.5, false, col);
            if hov && i.clicked {
                out = Outcome::Pick(k);
            }
            y += ROW;
        }
        if max_scroll > 0 {
            let th = vis as f32 * ROW;
            let kh = (th * vis as f32 / shown.len() as f32).max(18.0);
            let ky = y - th + (th - kh) * self.scroll as f32 / max_scroll as f32;
            c.fill_rrect(Rect::new(r.right() - 5.0, ky, 3.0, kh), 1.5, t.wash(90));
        }
        if i.enter && !shown.is_empty() {
            out = Outcome::Pick(self.highlight);
        }
        if i.escape || (i.clicked && !r.contains(i.mx, i.my) && out == Outcome::Open) {
            out = Outcome::Close;
        }
        out
    }
}

/// The closed control: the current choice with up/down chevrons.
pub fn button(c: &mut Canvas, t: &Tokens, r: Rect, text: &str, hovered: bool, focused: bool) {
    c.cursor_area(r, "pointer");
    c.fill_rrect(r, 8.0, if hovered { t.control_hover } else { t.control_fill });
    c.stroke_rrect(r.inset(0.5), 8.0, 1.0, t.wash(34));
    if focused {
        c.stroke_rrect(r.inset(-1.5), 9.5, 2.0, t.text);
    }
    let s = c.ellipsize(text, 13.0, false, r.w - 36.0);
    c.text(r.x + 11.0, r.y + r.h / 2.0 + 4.5, &s, 13.0, false, t.text);
    let (x, y) = (r.right() - 15.0, r.y + r.h / 2.0);
    c.polyline(&[(x - 4.0, y - 3.0), (x, y - 7.0), (x + 4.0, y - 3.0)], 1.5, t.text_dim);
    c.polyline(&[(x - 4.0, y + 3.0), (x, y + 7.0), (x + 4.0, y + 3.0)], 1.5, t.text_dim);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn list(n: usize) -> Dropdown {
        Dropdown::new((0..n).map(|i| format!("Europe/City_{i:02}")).collect(), 3, Rect::new(300.0, 100.0, 160.0, 30.0))
    }
    #[test]
    fn pick_search_keys_and_dismiss() {
        let t = Tokens::from_settings(&crate::Settings::default());
        let mut c = Canvas::new(800, 600);
        let mut d = list(40);
        assert!(d.searchable());
        assert_eq!(d.draw(&mut c, &t, 800.0, 600.0, Input { mx: -1.0, my: -1.0, ..Default::default() }), Outcome::Open);
        assert!(d.rows.iter().any(|(k, _)| *k == 3), "the chosen option is in view");
        // every row is on screen
        assert!(d.rows.iter().all(|(_, r)| r.y >= 0.0 && r.bottom() <= 600.0));
        d.type_text("city 27");
        d.draw(&mut c, &t, 800.0, 600.0, Input::default());
        assert_eq!(d.matches(), vec![27]);
        // a click in the search puts the cursor there, and the list stays open
        let x = d.rows[0].1.x + 12.0 + c.text_width("city ", 13.5, false);
        let y = d.rows[0].1.y - 25.0;
        assert_eq!(d.draw(&mut c, &t, 800.0, 600.0, Input { mx: x, my: y, clicked: true, ..Default::default() }), Outcome::Open);
        d.type_text("_");
        assert_eq!(d.query, "city _27");
        d.key(Key::Backspace, Mods::default());
        assert_eq!(d.draw(&mut c, &t, 800.0, 600.0, Input { enter: true, ..Default::default() }), Outcome::Pick(27));
        let mut d = list(5);
        d.draw(&mut c, &t, 800.0, 600.0, Input::default());
        assert_eq!(d.draw(&mut c, &t, 800.0, 600.0, Input { down: true, ..Default::default() }), Outcome::Open);
        let (k, r) = d.rows[1];
        assert_eq!(d.draw(&mut c, &t, 800.0, 600.0, Input { mx: r.x + 5.0, my: r.y + 5.0, clicked: true, ..Default::default() }), Outcome::Pick(k));
        assert_eq!(d.draw(&mut c, &t, 800.0, 600.0, Input { mx: 5.0, my: 590.0, clicked: true, ..Default::default() }), Outcome::Close);
        assert_eq!(d.draw(&mut c, &t, 800.0, 600.0, Input { escape: true, ..Default::default() }), Outcome::Close);
        // a pointer resting on the list does not override what was typed; moving it does
        let mut d = list(40);
        d.draw(&mut c, &t, 800.0, 600.0, Input::default());
        let rest = d.rows[2].1;
        let at = Input { mx: rest.x + 5.0, my: rest.y + 5.0, ..Default::default() };
        d.draw(&mut c, &t, 800.0, 600.0, at);
        d.type_text("city 31");
        d.draw(&mut c, &t, 800.0, 600.0, at);
        assert_eq!(d.draw(&mut c, &t, 800.0, 600.0, Input { enter: true, ..at }), Outcome::Pick(31));
        // near the bottom of the screen it opens upwards
        let mut low = Dropdown::new(vec!["a".into(), "b".into(), "c".into()], 0, Rect::new(300.0, 560.0, 100.0, 30.0));
        low.draw(&mut c, &t, 800.0, 600.0, Input::default());
        assert!(low.rows.iter().all(|(_, r)| r.bottom() <= 560.0));
    }
}
