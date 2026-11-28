//! What happens to an idle computer: the screen dims, turns off (and locks), then the computer sleeps, with separate
//! times on mains and on battery; and what closing a laptop's lid does. Only a session that runs the screen itself does
//! this (a Glass window on another desktop leaves power to that desktop).
use super::*;
use crate::services::PowerAction;

/// How long before the screen turns off it is dimmed.
const DIM_BEFORE_MS: f32 = 20_000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    On,
    Dimmed,
    Off,
}

/// What closing the lid does (`Settings::lid_close`).
pub const LID_SLEEP: u8 = 0;
pub const LID_SCREEN_OFF: u8 = 1;
pub const LID_NOTHING: u8 = 2;
pub const LID_NAMES: [&str; 3] = ["Sleep", "Screen off", "Nothing"];

/// The choices offered for "after how long", in minutes (0: never).
pub const MINUTES: [u32; 9] = [0, 1, 2, 5, 10, 15, 30, 60, 120];
pub fn minutes_label(m: u32) -> String {
    match m {
        0 => "Never".into(),
        1 => "1 minute".into(),
        60 => "1 hour".into(),
        120 => "2 hours".into(),
        m => format!("{m} minutes"),
    }
}

#[derive(Default)]
pub struct Power {
    /// This session runs the screen (and so may turn it off and put the computer to sleep).
    pub managed: bool,
    pub screen: Screen,
    pub lid_closed: bool,
    /// Sleep was asked for and nothing has happened since.
    asleep: bool,
    /// Holds logind's lid handling while Nacre does something else than sleeping.
    lid_hold: Option<zbus::zvariant::OwnedFd>,
    lid_held_for: Option<u8>,
}

/// Ask logind to leave the lid switch to us while the returned descriptor is open.
fn hold_lid_switch() -> Option<zbus::zvariant::OwnedFd> {
    let conn = zbus::blocking::connection::Builder::system().ok()?.method_timeout(std::time::Duration::from_secs(2)).build().ok()?;
    let reply = conn.call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1", Some("org.freedesktop.login1.Manager"), "Inhibit", &("handle-lid-switch", "Nacre", "The lid setting in Nacre", "block")).ok()?;
    reply.body().deserialize().ok()
}

impl Desktop {
    /// Nothing should be drawn or sent to the screen.
    pub fn screen_off(&self) -> bool {
        self.power.screen == Screen::Off
    }
    /// Someone is there: full brightness and the idle count starts over. True if the screen was off, in which case the
    /// key or click that woke it must do nothing else.
    pub fn wake(&mut self) -> bool {
        let was_off = self.screen_off();
        self.power.screen = Screen::On;
        self.power.asleep = false;
        self.idle_ms = 0.0;
        was_off
    }
    pub fn on_battery(&self) -> bool {
        matches!(self.sys.battery, Some((_, false)))
    }
    /// (screen off, sleep) in minutes for the current power source.
    pub fn idle_times(&self) -> (u32, u32) {
        let s = &self.settings;
        if self.on_battery() { (s.battery_screen_off_min, s.battery_sleep_min) } else { (s.screen_off_min, s.sleep_min) }
    }
    /// Run after the idle count was updated: move to the screen state it calls for. `busy`: a video or game wants the
    /// screen to stay on.
    pub(super) fn idle_power(&mut self, busy: bool) {
        if !self.power.managed || self.kiosk {
            self.power.screen = Screen::On;
            return;
        }
        let closed_dark = self.power.lid_closed && self.settings.lid_close == LID_SCREEN_OFF;
        if closed_dark {
            self.turn_screen_off();
            return;
        }
        if busy {
            self.power.screen = Screen::On;
            return;
        }
        let (off, sleep) = self.idle_times();
        let idle = self.idle_ms;
        let off_at = off as f32 * 60_000.0;
        self.power.screen = if off > 0 && idle >= off_at {
            if self.power.screen != Screen::Off {
                self.turn_screen_off();
            }
            Screen::Off
        } else if off > 0 && self.settings.dim_before_off && idle >= off_at - DIM_BEFORE_MS {
            Screen::Dimmed
        } else if self.power.screen == Screen::Off {
            // turned off by hand or by the lid: stays off until someone is there
            Screen::Off
        } else {
            Screen::On
        };
        if sleep > 0 && idle >= sleep as f32 * 60_000.0 && !self.power.asleep {
            self.power.asleep = true;
            self.run_power(PowerAction::Suspend);
        }
    }
    pub fn turn_screen_off(&mut self) {
        if self.power.screen != Screen::Off {
            self.power.screen = Screen::Off;
            if self.settings.lock_on_screen_off && !self.locked {
                self.lock_now();
            }
        }
    }
    /// The laptop's lid moved.
    pub fn set_lid(&mut self, closed: bool) {
        if closed == self.power.lid_closed || !self.power.managed {
            return;
        }
        self.power.lid_closed = closed;
        if closed {
            // with an external screen attached the work goes on there
            let docked = self.monitors.len() > 1;
            match self.settings.lid_close {
                LID_SCREEN_OFF if !docked => self.turn_screen_off(),
                // logind does the sleeping; lock first if asked
                LID_SLEEP if !docked && self.settings.lock_before_suspend => self.lock_now(),
                _ => {}
            }
        } else {
            self.wake();
        }
    }
    /// Keep logind's lid handling in step with the setting (real sessions).
    pub(super) fn follow_lid_setting(&mut self) {
        if !self.power.managed || self.power.lid_held_for == Some(self.settings.lid_close) {
            return;
        }
        self.power.lid_held_for = Some(self.settings.lid_close);
        self.power.lid_hold = None;
        if self.settings.lid_close != LID_SLEEP {
            self.power.lid_hold = hold_lid_switch();
            if self.power.lid_hold.is_none() {
                self.notify("Lid setting", "The system did not let Nacre handle the lid; closing it may still sleep.");
            }
        }
    }
    /// The darkening over everything while dimmed (its own layer).
    pub(super) fn draw_dim(&mut self, c: &mut Canvas) {
        if self.power.screen == Screen::Dimmed {
            let all = Rect::new(0.0, 0.0, self.w, self.h);
            c.begin_layer(all, 1.0);
            c.fill_rrect(all, 0.0, [0, 0, 0, 140]);
            c.end_layer();
        }
    }
}
