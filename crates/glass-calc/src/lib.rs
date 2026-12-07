//! Calculator. `eval` is the arithmetic (numbers, `+ - × ÷ ^ %`, brackets, `!`, constants and functions); `App` is the window.
use glass_app::{Button, Program, Request};
use glass_ui::edit::{Key, Mods};
use glass_ui::{Canvas, Rect, Settings, Tokens};
use std::time::Duration;

// ------------------------------------------------------------------ arithmetic
/// The value of an expression. Radians unless `degrees`.
pub fn eval(text: &str, degrees: bool) -> Result<f64, String> {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).map(|c| match c {
        '×' | '·' => '*',
        '÷' => '/',
        '−' | '–' => '-',
        ',' => '.',
        c => c,
    }).collect();
    if chars.is_empty() {
        return Err("Nothing to work out".into());
    }
    let mut p = Parser { c: chars, i: 0, degrees };
    let v = p.expr()?;
    if p.i < p.c.len() {
        return Err(format!("Unexpected \"{}\"", p.c[p.i]));
    }
    if !v.is_finite() {
        return Err("That is not a number".into());
    }
    // twelve significant digits: sin(30) is 0.5, not 0.49999999999999994
    Ok(format!("{v:.11e}").parse().unwrap_or(v))
}

struct Parser {
    c: Vec<char>,
    i: usize,
    degrees: bool,
}
impl Parser {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn expr(&mut self) -> Result<f64, String> {
        let mut v = self.term()?;
        while let Some(op @ ('+' | '-')) = self.peek() {
            self.i += 1;
            let r = self.term()?;
            v = if op == '+' { v + r } else { v - r };
        }
        Ok(v)
    }
    fn term(&mut self) -> Result<f64, String> {
        let mut v = self.unary()?;
        loop {
            match self.peek() {
                Some('*') => {
                    self.i += 1;
                    v *= self.unary()?;
                }
                Some('/') => {
                    self.i += 1;
                    let r = self.unary()?;
                    if r == 0.0 {
                        return Err("Cannot divide by zero".into());
                    }
                    v /= r;
                }
                Some('%') if self.c.get(self.i + 1).is_some_and(|c| c.is_ascii_digit() || *c == '(' || *c == '.') => {
                    // a remainder: 7 % 3
                    self.i += 1;
                    let r = self.unary()?;
                    if r == 0.0 {
                        return Err("Cannot divide by zero".into());
                    }
                    v %= r;
                }
                // a number or bracket straight after one: 2(3), 2π
                Some(c) if c.is_ascii_alphabetic() && v.is_finite() && self.i > 0 && !self.c[self.i - 1].is_ascii_alphabetic() || c == '(' && self.i > 0 && (self.c[self.i - 1].is_ascii_digit() || self.c[self.i - 1] == ')') => {
                    v *= self.power()?;
                }
                _ => return Ok(v),
            }
        }
    }
    fn power(&mut self) -> Result<f64, String> {
        let base = self.postfix()?;
        if self.peek() == Some('^') {
            self.i += 1;
            let e = self.unary_power()?;
            return Ok(base.powf(e));
        }
        Ok(base)
    }
    /// The exponent: right-associative, and may carry a sign.
    fn unary_power(&mut self) -> Result<f64, String> {
        if self.peek() == Some('-') {
            self.i += 1;
            return Ok(-self.power()?);
        }
        self.power()
    }
    fn postfix(&mut self) -> Result<f64, String> {
        let mut v = self.atom()?;
        loop {
            match self.peek() {
                Some('!') => {
                    self.i += 1;
                    if v < 0.0 || v.fract() != 0.0 || v > 170.0 {
                        return Err("A factorial needs a whole number from 0 to 170".into());
                    }
                    v = (1..=v as u64).fold(1.0, |a, b| a * b as f64);
                }
                // 50% is a fraction when nothing follows it that could be a remainder's right side
                Some('%') if !self.c.get(self.i + 1).is_some_and(|c| c.is_ascii_digit() || *c == '(' || *c == '.') => {
                    self.i += 1;
                    v /= 100.0;
                }
                _ => return Ok(v),
            }
        }
    }
    /// A sign applies after the power: -2^2 is -4, as in school.
    fn unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some('-') => {
                self.i += 1;
                Ok(-self.unary()?)
            }
            Some('+') => {
                self.i += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }
    fn atom(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some('(') => {
                self.i += 1;
                let v = self.expr()?;
                if self.peek() != Some(')') {
                    return Err("A bracket is not closed".into());
                }
                self.i += 1;
                Ok(v)
            }
            Some('√') => {
                self.i += 1;
                let v = self.postfix()?;
                if v < 0.0 {
                    return Err("There is no square root of a negative number".into());
                }
                Ok(v.sqrt())
            }
            Some('π') => {
                self.i += 1;
                Ok(std::f64::consts::PI)
            }
            Some(c) if c.is_ascii_digit() || c == '.' => {
                let start = self.i;
                while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                    self.i += 1;
                }
                // 1e5
                if self.peek() == Some('e') && self.c.get(self.i + 1).is_some_and(|c| c.is_ascii_digit() || *c == '-' || *c == '+') {
                    self.i += 1;
                    if matches!(self.peek(), Some('-' | '+')) {
                        self.i += 1;
                    }
                    while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        self.i += 1;
                    }
                }
                let s: String = self.c[start..self.i].iter().collect();
                s.parse().map_err(|_| format!("\"{s}\" is not a number"))
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let start = self.i;
                while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                    self.i += 1;
                }
                let name: String = self.c[start..self.i].iter().collect::<String>().to_lowercase();
                match name.as_str() {
                    "pi" => return Ok(std::f64::consts::PI),
                    "e" => return Ok(std::f64::consts::E),
                    _ => {}
                }
                if self.peek() != Some('(') {
                    return Err(format!("\"{name}\" needs brackets: {name}(…)"));
                }
                self.i += 1;
                let x = self.expr()?;
                if self.peek() != Some(')') {
                    return Err("A bracket is not closed".into());
                }
                self.i += 1;
                let (to_rad, from_rad) = if self.degrees { (std::f64::consts::PI / 180.0, 180.0 / std::f64::consts::PI) } else { (1.0, 1.0) };
                Ok(match name.as_str() {
                    "sin" => (x * to_rad).sin(),
                    "cos" => (x * to_rad).cos(),
                    "tan" => (x * to_rad).tan(),
                    "asin" => x.asin() * from_rad,
                    "acos" => x.acos() * from_rad,
                    "atan" => x.atan() * from_rad,
                    "ln" => x.ln(),
                    "log" => x.log10(),
                    "sqrt" => x.sqrt(),
                    "abs" => x.abs(),
                    "exp" => x.exp(),
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    "round" => x.round(),
                    other => return Err(format!("Unknown function \"{other}\"")),
                })
            }
            Some(c) => Err(format!("Unexpected \"{c}\"")),
            None => Err("The calculation ends too soon".into()),
        }
    }
}

/// A number as it is shown: no needless zeros, and large or tiny ones in powers of ten.
pub fn show(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if !(1e-9..1e15).contains(&a) {
        let s = format!("{v:.10e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = if m.contains('.') { m.trim_end_matches('0').trim_end_matches('.') } else { m };
        return format!("{m}e{e}");
    }
    let s = format!("{v:.10}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

// ------------------------------------------------------------------ the window
const KEYS: [[&str; 5]; 6] = [
    ["sin", "cos", "tan", "ln", "log"],
    ["(", ")", "π", "^", "⌫"],
    ["7", "8", "9", "÷", "C"],
    ["4", "5", "6", "×", "√"],
    ["1", "2", "3", "−", "!"],
    ["0", ".", "%", "+", "="],
];

pub struct App {
    /// What is being written.
    pub entry: String,
    /// The answer to what was last worked out (or a complaint).
    pub answer: Option<Result<f64, String>>,
    /// Past calculations: (what was written, the answer shown), newest last.
    pub history: Vec<(String, String)>,
    pub degrees: bool,
    hits: Vec<(String, Rect)>,
    mouse: (f32, f32),
    tokens: Tokens,
    requests: Vec<Request>,
}

impl Default for App {
    fn default() -> App {
        App::new()
    }
}

impl App {
    pub fn new() -> App {
        App { entry: String::new(), answer: None, history: vec![], degrees: true, hits: vec![], mouse: (-1.0, -1.0), tokens: Tokens::from_settings(&Settings::default()), requests: vec![] }
    }
    pub fn control(&self, name: &str) -> Option<Rect> {
        self.hits.iter().rev().find(|h| h.0 == name).map(|h| h.1)
    }
    /// A key of the keypad (or its keyboard twin).
    pub fn press_key(&mut self, k: &str) {
        match k {
            "C" => (self.entry, self.answer) = (String::new(), None),
            "⌫" => {
                // a function's name goes at once, not letter by letter
                let trimmed = self.entry.trim_end_matches(|c: char| c.is_ascii_alphabetic());
                if trimmed.len() < self.entry.len() && self.entry.ends_with('(') {
                    self.entry.pop();
                }
                let t = self.entry.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len();
                if t < self.entry.len() && !self.entry.ends_with('(') {
                    self.entry.truncate(t);
                } else {
                    self.entry.pop();
                }
                self.answer = None;
            }
            "=" => self.equals(),
            "sin" | "cos" | "tan" | "ln" | "log" => self.add(&format!("{k}(")),
            "√" => self.add("√("),
            other => self.add(other),
        }
    }
    fn add(&mut self, s: &str) {
        // after an answer, a number starts afresh and an operator carries on from it
        if let Some(Ok(v)) = self.answer.take() {
            let starts_new = s.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '.' || c == '(' || c == 'π' || c == '√' || c.is_ascii_alphabetic());
            self.entry = if starts_new { String::new() } else { show(v) };
        }
        self.entry.push_str(s);
    }
    pub fn equals(&mut self) {
        if self.entry.trim().is_empty() {
            return;
        }
        // brackets left open are closed
        let open = self.entry.matches('(').count().saturating_sub(self.entry.matches(')').count());
        let text = format!("{}{}", self.entry, ")".repeat(open));
        let r = eval(&text, self.degrees);
        if let Ok(v) = &r {
            self.history.push((text.clone(), show(*v)));
            if self.history.len() > 50 {
                self.history.remove(0);
            }
            self.entry = text;
        }
        self.answer = Some(r);
    }
    /// What is on the display now: the live answer to what is written, when it can be worked out.
    pub fn preview(&self) -> Option<String> {
        match &self.answer {
            Some(Ok(v)) => Some(show(*v)),
            Some(Err(e)) => Some(e.clone()),
            None => {
                let open = self.entry.matches('(').count().saturating_sub(self.entry.matches(')').count());
                let text = format!("{}{}", self.entry, ")".repeat(open));
                (self.entry.chars().any(|c| "+-×÷^%!(−*/".contains(c)) || self.entry.chars().any(|c| c.is_ascii_alphabetic())).then(|| eval(&text, self.degrees).ok().map(show)).flatten()
            }
        }
    }
    fn draw(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let (w, h) = c.logical_size();
        self.hits.clear();
        // the display
        let disp = Rect::new(16.0, 16.0, w - 32.0, 124.0);
        c.fill_rrect(disp, 16.0, t.wash(16));
        c.stroke_rrect(disp.inset(0.5), 16.0, 1.0, t.wash(22));
        if let Some((e, a)) = self.history.last().filter(|_| self.entry.is_empty() && self.answer.is_none()) {
            let line = c.ellipsize(&format!("{e} = {a}"), 13.0, false, disp.w - 32.0);
            c.text(disp.x + 16.0, disp.y + 28.0, &line, 13.0, false, t.text_dim);
        }
        let entry = if self.entry.is_empty() { "0".to_string() } else { self.entry.clone() };
        let size = if c.text_width(&entry, 30.0, false) > disp.w - 32.0 { 20.0 } else { 30.0 };
        let shown = c.ellipsize(&entry, size, false, disp.w - 32.0);
        let ww = c.text_width(&shown, size, false);
        c.text(disp.right() - 16.0 - ww, disp.y + 66.0, &shown, size, false, t.text);
        if let Some(p) = self.preview() {
            let bad = matches!(self.answer, Some(Err(_)));
            let line = c.ellipsize(&p, 22.0, true, disp.w - 32.0);
            let pw = c.text_width(&line, 22.0, true);
            c.text(disp.right() - 16.0 - pw, disp.y + 102.0, &line, 22.0, true, if bad { t.danger } else { t.accent });
        }
        // degrees or radians
        let mode = Rect::new(disp.x + 12.0, disp.bottom() - 34.0, 64.0, 24.0);
        c.fill_rrect(mode, 12.0, t.wash(20));
        c.cursor_area(mode, "pointer");
        let label = if self.degrees { "DEG" } else { "RAD" };
        let lw = c.text_width(label, 11.5, true);
        c.text(mode.x + (mode.w - lw) / 2.0, mode.y + 16.0, label, 11.5, true, t.text_dim);
        self.hits.push(("mode".into(), mode));
        // the keys
        let (top, gap) = (disp.bottom() + 14.0, 8.0);
        let (kw, kh) = ((w - 32.0 - gap * 4.0) / 5.0, ((h - top - 16.0) - gap * 5.0) / 6.0);
        for (r, row) in KEYS.iter().enumerate() {
            for (col, key) in row.iter().enumerate() {
                let rect = Rect::new(16.0 + col as f32 * (kw + gap), top + r as f32 * (kh + gap), kw, kh);
                let operator = matches!(*key, "÷" | "×" | "−" | "+" | "^" | "%" | "!");
                let function = matches!(*key, "sin" | "cos" | "tan" | "ln" | "log" | "(" | ")" | "π" | "√");
                let hov = rect.contains(self.mouse.0, self.mouse.1);
                let fill = match *key {
                    "=" => t.accent,
                    "C" | "⌫" => if hov { [t.danger[0], t.danger[1], t.danger[2], 90] } else { [t.danger[0], t.danger[1], t.danger[2], 60] },
                    _ if operator => if hov { t.wash(42) } else { t.wash(30) },
                    _ if function => if hov { t.control_hover } else { t.wash(18) },
                    _ => if hov { t.wash(34) } else { t.wash(22) },
                };
                c.fill_rrect(rect, 12.0, fill);
                c.cursor_area(rect, "pointer");
                let size = if key.chars().count() > 1 && !matches!(*key, "⌫") { 14.0 } else { 19.0 };
                let kwid = c.text_width(key, size, *key == "=");
                c.text(rect.x + (rect.w - kwid) / 2.0, rect.y + rect.h / 2.0 + size * 0.34, key, size, *key == "=", if *key == "=" { t.accent_text } else { t.text });
                self.hits.push((format!("key:{key}"), rect));
            }
        }
    }
}

impl Program for App {
    fn app_id(&self) -> &'static str {
        "glass-calc"
    }
    fn title(&self) -> String {
        "Calculator".into()
    }
    fn initial_size(&self) -> (f32, f32) {
        (380.0, 580.0)
    }
    fn theme(&mut self, settings: &Settings) {
        self.tokens = Tokens::from_settings(settings);
    }
    fn render(&mut self, c: &mut Canvas) {
        c.clear();
        self.draw(c);
    }
    fn pointer_move(&mut self, x: f32, y: f32) {
        self.mouse = (x, y);
    }
    fn press(&mut self, button: Button, x: f32, y: f32, _mods: Mods) {
        if button != Button::Left {
            return;
        }
        let Some(hit) = self.hits.iter().rev().find(|h| h.1.contains(x, y)).map(|h| h.0.clone()) else { return };
        if hit == "mode" {
            self.degrees = !self.degrees;
            self.answer = None;
        } else if let Some(k) = hit.strip_prefix("key:") {
            self.press_key(k);
        }
    }
    fn release(&mut self, _button: Button, _x: f32, _y: f32) {}
    fn wheel(&mut self, _lines: f32, _sideways: f32, _mods: Mods) {}
    fn key(&mut self, key: Key, mods: Mods) {
        match key {
            Key::Enter => self.press_key("="),
            Key::Backspace => self.press_key("⌫"),
            Key::Escape => self.press_key("C"),
            Key::Char('c') if mods.ctrl => {
                if let Some(Ok(v)) = &self.answer {
                    self.requests.push(Request::Copy(show(*v)));
                } else if let Some(p) = self.preview() {
                    self.requests.push(Request::Copy(p));
                }
            }
            Key::Char('v') if mods.ctrl => self.requests.push(Request::Paste),
            Key::Char(ch) if !mods.ctrl && !mods.alt => match ch {
                '0'..='9' | '.' | '(' | ')' | '^' | '%' | '!' | '+' => self.add(&ch.to_string()),
                ',' => self.add("."),
                '-' => self.add("−"),
                '*' | 'x' | 'X' => self.add("×"),
                '/' => self.add("÷"),
                '=' => self.press_key("="),
                'c' | 'C' => self.press_key("C"),
                // letters are a function's name; the keypad's own names (sin, cos...) are typed whole
                'a'..='z' | 'A'..='Z' => self.add(&ch.to_ascii_lowercase().to_string()),
                _ => {}
            },
            _ => {}
        }
    }
    fn paste(&mut self, text: Option<String>) {
        if let Some(t) = text {
            for ch in t.chars().filter(|c| !c.is_control()) {
                self.key(Key::Char(ch), Mods::default());
            }
        }
    }
    fn tick(&mut self) -> (bool, Duration) {
        (false, Duration::from_millis(1000))
    }
    fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arithmetic_follows_the_usual_rules() {
        let v = |s: &str| eval(s, true).unwrap();
        assert_eq!(v("2+3×4"), 14.0);
        assert_eq!(v("(2+3)×4"), 20.0);
        assert_eq!(v("2^3^2"), 512.0);
        assert_eq!(v("-2^2"), -4.0, "the sign applies after the power, as in school");
        assert_eq!(v("7%3"), 1.0);
        assert_eq!(v("50%"), 0.5);
        assert_eq!(v("5!"), 120.0);
        assert_eq!(v("2(3+4)"), 14.0);
        assert!((v("sin(30)") - 0.5).abs() < 1e-12 && (v("cos(60)") - 0.5).abs() < 1e-12);
        assert!((eval("sin(pi/2)", false).unwrap() - 1.0).abs() < 1e-12);
        assert!((v("ln(e)") - 1.0).abs() < 1e-12 && (v("log(1000)") - 3.0).abs() < 1e-12);
        assert_eq!(v("√(16)"), 4.0);
        assert_eq!(v("1e3+1"), 1001.0);
        assert!((v("0.1+0.2") - 0.3).abs() < 1e-12);
        assert!(eval("1/0", true).is_err() && eval("2+", true).is_err() && eval("(2", true).is_err() && eval("foo(1)", true).is_err() && eval("√(-4)", true).is_err());
        assert_eq!(show(0.1 + 0.2), "0.3");
        assert_eq!(show(14.0), "14");
        assert_eq!(show(1e20), "1e20");
        assert_eq!(show(-0.0), "0");
    }

    #[test]
    fn the_keypad_and_the_keyboard_work_a_calculation() {
        let mut a = App::new();
        for k in ["1", "2", "+", "3", "×", "4"] {
            a.press_key(k);
        }
        assert_eq!(a.entry, "12+3×4");
        assert_eq!(a.preview().as_deref(), Some("24"), "the answer is shown as you write");
        a.press_key("=");
        assert_eq!(a.answer, Some(Ok(24.0)));
        a.press_key("+");
        assert_eq!(a.entry, "24+", "an operator carries on from the answer");
        a.press_key("1");
        a.press_key("=");
        assert_eq!(a.answer, Some(Ok(25.0)));
        a.press_key("7");
        assert_eq!(a.entry, "7", "a number starts afresh");
        a.press_key("sin");
        assert!(a.entry.ends_with("sin("));
        a.press_key("3");
        a.press_key("0");
        a.press_key("=");
        assert_eq!(a.answer, Some(Ok(3.5)), "7sin(30) with the bracket closed for you: 7 × 0.5");
        assert_eq!(a.history.len(), 3);
        a.press_key("C");
        a.key(Key::Char('5'), Mods::default());
        a.key(Key::Char('/'), Mods::default());
        a.key(Key::Char('0'), Mods::default());
        a.key(Key::Enter, Mods::default());
        assert!(matches!(&a.answer, Some(Err(e)) if e.contains("zero")));
    }

    #[test]
    fn the_window_draws_its_keys() {
        let mut a = App::new();
        let mut c = Canvas::new(380, 580);
        a.render(&mut c);
        assert!(a.control("key:7").is_some() && a.control("key:=").is_some() && a.control("mode").is_some());
        let r = a.control("key:9").unwrap();
        a.press(Button::Left, r.x + 5.0, r.y + 5.0, Mods::default());
        assert_eq!(a.entry, "9");
        let m = a.control("mode").unwrap();
        a.press(Button::Left, m.x + 5.0, m.y + 5.0, Mods::default());
        assert!(!a.degrees);
        if let Ok(dir) = std::env::var("GLASS_SHOTS") {
            for k in ["3", "×", "(", "4", "+", "5"] {
                a.press_key(k);
            }
            a.render(&mut c);
            c.pm.save_png(std::path::Path::new(&dir).join("calculator.png")).ok();
        }
    }
}
