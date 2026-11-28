//! The back and forward buttons on the side of a mouse: through the pages of the desktop's own windows, and out of
//! menus and pop-ups. Applications get the buttons themselves.
use super::*;

#[derive(Default)]
pub struct PageHistory {
    seen: usize,
    back: Vec<usize>,
    forward: Vec<usize>,
}

impl Desktop {
    /// Start the histories afresh (tests).
    #[cfg(test)]
    pub(crate) fn page_history_forget(&mut self) {
        self.page_history.clear();
    }

    /// Notice which page each of the desktop's windows shows (called every frame).
    pub(super) fn track_pages(&mut self) {
        let windows = &self.windows;
        self.page_history.retain(|id, _| windows.iter().any(|w| w.id == *id));
        for w in &self.windows {
            let h = self.page_history.entry(w.id).or_insert_with(|| PageHistory { seen: w.page, ..Default::default() });
            if h.seen != w.page {
                h.back.push(h.seen);
                h.back.drain(..h.back.len().saturating_sub(50));
                h.forward.clear();
                h.seen = w.page;
            }
        }
    }
    /// A side button was pressed. True: the desktop used it. False: it belongs to the application under the pointer.
    pub fn pointer_nav(&mut self, forward: bool) -> bool {
        if self.locked {
            return true;
        }
        // a question that needs an answer is not answered by a side button
        if self.polkit_dialog.is_some() || self.share_ask.is_some() || !self.bt_ui.prompts.is_empty() {
            return true;
        }
        let overlay = self.add_ui.is_some() || self.dropdown.is_some() || self.font_ui.is_some() || self.crop_ui.is_some() || self.tray_popup_open() || self.bt_ui.popup || self.ctx.is_some() || self.overview || self.switcher.is_some() || self.calendar_open || self.qs_open || self.power_open || self.launcher_open;
        if overlay {
            // "back" closes what is in front, as Escape does
            if !forward {
                self.key_escape();
            }
            return true;
        }
        let (x, y) = (self.ui.mx, self.ui.my);
        if self.external_under(x, y).is_some() {
            return false;
        }
        if self.widgets.edit {
            if !forward {
                self.toggle_widget_edit();
            }
            return true;
        }
        // the window under the pointer, otherwise the one in front
        let shown = |w: &&Window| !w.minimized && !w.closing;
        let Some(i) = self.windows.iter().rposition(|w| shown(&w) && w.rect.contains(x, y)).or_else(|| self.windows.iter().rposition(|w| shown(&w))) else { return true };
        if matches!(self.windows[i].app, AppKind::External(_)) {
            return true;
        }
        self.track_pages();
        let settings = self.windows[i].app == AppKind::Settings;
        if settings && !forward && !self.set_query.is_empty() {
            self.set_query.clear();
            self.set_search_focus = false;
            return true;
        }
        let page = self.windows[i].page;
        let h = self.page_history.entry(self.windows[i].id).or_default();
        let (from, to) = if forward { (&mut h.forward, &mut h.back) } else { (&mut h.back, &mut h.forward) };
        // (opened straight on a page: "back" still goes up to its parent)
        let next = from.pop().or_else(|| (!forward && settings).then(|| settings_pages::PAGES[page].parent).flatten());
        if let Some(next) = next {
            to.push(page);
            h.seen = next;
            self.windows[i].page = next;
            self.dropdown = None;
        }
        true
    }
}
