//! Scripted input for a headless session, so that a program can be used the way a person would and looked at:
//! `glass-session --headless --script steps.txt --spawn PROGRAM`. One command a line (`#` starts a comment):
//!
//! ```text
//! wait 2000              # milliseconds
//! move 640 400           # the pointer, in screen pixels
//! click 640 400          # also: rclick, dclick (double), mclick
//! down | up | rdown | rup
//! drag 600 400 700 450 500    # from, to, over so many milliseconds (left button)
//! rdrag x0 y0 x1 y1 ms        # with the right button, mdrag with the middle one
//! scroll 3               # wheel lines, positive scrolls down
//! keys ctrl+o            # a chord: modifiers and one key (names below), also `key a`
//! type Hello             # text typed into the focused program
//! shot name              # a picture of the screen, name.png in the --shots folder
//! say text               # a line in the output
//! exit                   # end the session
//! ```
//! Keys: a-z, 0-9, enter, esc, tab, space, backspace, delete, up, down, left, right, home, end, pageup, pagedown,
//! f1-f12, period, comma, minus, equal, slash, and the modifiers ctrl, shift, alt, super. (`type` swaps the keymap
//! for the text, which some toolkits ignore: `keys` sends real key codes.)
use crate::Compositor;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Wait(u64),
    Move(f32, f32),
    Button(u32, bool),
    Scroll(f32),
    Key(u32, bool),
    Type(String),
    Shot(String),
    Say(String),
    Exit,
}

const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;
const MIDDLE: u32 = 0x112;

fn key_code(name: &str) -> Option<u32> {
    let letters = "qwertyuiop";
    let rows = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)];
    let _ = letters;
    if name.len() == 1 {
        let c = name.chars().next()?;
        for (row, first) in rows {
            if let Some(i) = row.find(c) {
                return Some(first + i as u32);
            }
        }
        if c.is_ascii_digit() {
            return Some(if c == '0' { 11 } else { 2 + (c as u32 - '1' as u32) });
        }
    }
    Some(match name {
        "esc" | "escape" => 1,
        "backspace" => 14,
        "tab" => 15,
        "enter" | "return" => 28,
        "ctrl" | "control" => 29,
        "shift" => 42,
        "alt" => 56,
        "space" => 57,
        "super" | "meta" | "win" => 125,
        "period" | "dot" => 52,
        "comma" => 51,
        "minus" => 12,
        "equal" => 13,
        "slash" => 53,
        "home" => 102,
        "up" => 103,
        "pageup" => 104,
        "left" => 105,
        "right" => 106,
        "end" => 107,
        "down" => 108,
        "pagedown" => 109,
        "delete" => 111,
        f if f.starts_with('f') && f[1..].parse::<u32>().is_ok_and(|n| (1..=12).contains(&n)) => {
            let n: u32 = f[1..].parse().ok()?;
            if n <= 10 { 58 + n } else { 76 + n }
        }
        _ => return None,
    })
}

/// The steps a script means.
pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut out = vec![];
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (word, rest) = line.split_once(char::is_whitespace).map_or((line, ""), |(w, r)| (w, r.trim()));
        let at = |m: &str| format!("line {}: {m}", n + 1);
        let nums = |k: usize| -> Result<Vec<f32>, String> {
            let v: Vec<f32> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if v.len() < k { Err(at(&format!("{word} needs {k} numbers"))) } else { Ok(v) }
        };
        let press = |out: &mut Vec<Step>, code: u32, extra: u64| {
            out.extend([Step::Button(code, true), Step::Wait(70 + extra), Step::Button(code, false), Step::Wait(70)]);
        };
        match word {
            "wait" => out.push(Step::Wait(nums(1)?[0] as u64)),
            "move" => {
                let v = nums(2)?;
                out.push(Step::Move(v[0], v[1]));
            }
            "click" | "rclick" | "mclick" | "dclick" => {
                let v = nums(2)?;
                let code = match word { "rclick" => RIGHT, "mclick" => MIDDLE, _ => LEFT };
                out.extend([Step::Move(v[0], v[1]), Step::Wait(120)]);
                press(&mut out, code, 0);
                if word == "dclick" {
                    press(&mut out, code, 0);
                }
            }
            "down" => out.push(Step::Button(LEFT, true)),
            "up" => out.push(Step::Button(LEFT, false)),
            "rdown" => out.push(Step::Button(RIGHT, true)),
            "rup" => out.push(Step::Button(RIGHT, false)),
            "drag" | "rdrag" | "mdrag" => {
                let v = nums(4)?;
                let ms = v.get(4).copied().unwrap_or(400.0).max(40.0);
                let code = match word { "rdrag" => RIGHT, "mdrag" => MIDDLE, _ => LEFT };
                out.extend([Step::Move(v[0], v[1]), Step::Wait(120), Step::Button(code, true), Step::Wait(80)]);
                let steps = (ms / 20.0).ceil() as u32;
                for i in 1..=steps {
                    let f = i as f32 / steps as f32;
                    out.extend([Step::Move(v[0] + (v[2] - v[0]) * f, v[1] + (v[3] - v[1]) * f), Step::Wait(20)]);
                }
                out.extend([Step::Wait(80), Step::Button(code, false), Step::Wait(80)]);
            }
            "scroll" => out.push(Step::Scroll(nums(1)?[0])),
            "key" | "keys" => {
                let names: Vec<&str> = rest.split('+').map(str::trim).filter(|s| !s.is_empty()).collect();
                let codes: Result<Vec<u32>, String> = names.iter().map(|n| key_code(&n.to_lowercase()).ok_or_else(|| at(&format!("no key called {n}")))).collect();
                let codes = codes?;
                if codes.is_empty() {
                    return Err(at("keys needs a key"));
                }
                out.extend(codes.iter().map(|c| Step::Key(*c, true)));
                out.push(Step::Wait(60));
                out.extend(codes.iter().rev().map(|c| Step::Key(*c, false)));
                out.push(Step::Wait(60));
            }
            "type" => out.push(Step::Type(rest.to_string())),
            "shot" => out.push(Step::Shot(if rest.is_empty() { format!("shot-{}", out.len()) } else { rest.to_string() })),
            "say" => out.push(Step::Say(rest.to_string())),
            "exit" => out.push(Step::Exit),
            other => return Err(at(&format!("unknown command {other}"))),
        }
    }
    Ok(out)
}

pub struct Script {
    steps: VecDeque<Step>,
    resume: Instant,
    pub shots: PathBuf,
}

impl Script {
    pub fn new(steps: Vec<Step>, shots: PathBuf) -> Script {
        Script { steps: steps.into(), resume: Instant::now(), shots }
    }
    pub fn done(&self) -> bool {
        self.steps.is_empty()
    }
    /// Do what is due. `shot` saves a picture of the screen to a path. True: the script says to end the session.
    pub fn step(&mut self, comp: &mut Compositor, shot: &mut dyn FnMut(&mut Compositor, &std::path::Path)) -> bool {
        while Instant::now() >= self.resume {
            let Some(step) = self.steps.pop_front() else { return false };
            match step {
                Step::Wait(ms) => self.resume = Instant::now() + Duration::from_millis(ms),
                Step::Move(x, y) => comp.pointer_move(x, y),
                Step::Button(code, down) => match code {
                    LEFT => comp.pointer_button(down),
                    RIGHT => comp.pointer_button_right(down),
                    c => comp.pointer_button_code(c, down),
                },
                Step::Scroll(lines) => comp.wheel(lines),
                Step::Key(code, down) => comp.key_event(code, down),
                Step::Type(s) => comp.type_text(&s),
                Step::Shot(name) => {
                    let _ = std::fs::create_dir_all(&self.shots);
                    shot(comp, &self.shots.join(format!("{name}.png")));
                }
                Step::Say(s) => println!("script: {s}"),
                Step::Exit => return true,
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_script_becomes_steps() {
        let s = parse("# a comment\nclick 10 20\nkeys ctrl+shift+o\ntype hi there\nscroll -3\nshot a\ndrag 0 0 100 0 100\nexit\n").unwrap();
        assert_eq!(s[0], Step::Move(10.0, 20.0));
        assert!(s.contains(&Step::Button(0x110, true)) && s.contains(&Step::Button(0x110, false)));
        assert!(s.windows(3).any(|w| w == [Step::Key(29, true), Step::Key(42, true), Step::Key(24, true)]), "modifiers go down first");
        assert!(s.contains(&Step::Type("hi there".into())) && s.contains(&Step::Scroll(-3.0)) && s.contains(&Step::Shot("a".into())));
        assert_eq!(s.last(), Some(&Step::Exit));
        let drags = s.iter().filter(|x| matches!(x, Step::Move(..))).count();
        assert!(drags >= 5, "a drag moves in small steps");
        assert!(parse("jump 1 2").is_err() && parse("click 1").is_err() && parse("keys ctrl+nokey").is_err());
        assert_eq!(key_code("a"), Some(30));
        assert_eq!(key_code("f11"), Some(87));
        assert_eq!(key_code("0"), Some(11));
        assert_eq!(key_code("z"), Some(44));
    }
}
