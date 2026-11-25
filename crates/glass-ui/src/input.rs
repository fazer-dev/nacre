//! Keyboard and pointer settings turned into what the compositor applies: an xkb description and per-device libinput
//! options. Pure functions, so the mapping is tested without a keyboard or a mouse.
use crate::Settings;

/// What xkb needs (`layout` and `options` are comma separated lists; `variant` belongs to the first layout).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XkbSpec {
    pub layout: String,
    pub variant: String,
    pub options: String,
}

pub fn xkb_spec(s: &Settings) -> XkbSpec {
    let mut opts: Vec<&str> = vec![];
    if s.kb_layouts.len() > 1 {
        opts.push(["grp:alt_shift_toggle", "grp:ctrl_shift_toggle", "grp:win_space_toggle", "grp:caps_toggle"][s.kb_switch.min(3) as usize]);
    }
    match s.kb_caps {
        1 => opts.push("caps:escape"),
        2 => opts.push("ctrl:nocaps"),
        3 => opts.push("caps:none"),
        _ => {}
    }
    match s.kb_compose {
        1 => opts.push("compose:ralt"),
        2 => opts.push("compose:menu"),
        _ => {}
    }
    // the variant applies to the first layout only: "us,de" with variant "intl" needs "intl,"
    let variant = if s.kb_variant.is_empty() { String::new() } else { format!("{}{}", s.kb_variant, ",".repeat(s.kb_layouts.len().saturating_sub(1))) };
    XkbSpec { layout: s.kb_layouts.join(","), variant, options: opts.join(",") }
}

/// Options for one libinput device class. `None` = leave the device's own default alone.
#[derive(Clone, Debug, PartialEq)]
pub struct PointerCfg {
    /// -1..1.
    pub speed: f64,
    /// true = flat profile (no acceleration).
    pub flat: bool,
    pub natural_scroll: bool,
    pub left_handed: bool,
    pub tap: Option<bool>,
    pub dwt: Option<bool>,
    /// true = two-finger scrolling, false = edge scrolling.
    pub two_finger: Option<bool>,
    /// true = clickfinger (1/2/3 fingers = left/right/middle), false = button areas.
    pub finger_click: Option<bool>,
}

pub fn mouse_cfg(s: &Settings) -> PointerCfg {
    PointerCfg { speed: s.mouse_speed as f64, flat: s.mouse_flat, natural_scroll: s.mouse_natural, left_handed: s.mouse_left, tap: None, dwt: None, two_finger: None, finger_click: None }
}
pub fn touchpad_cfg(s: &Settings) -> PointerCfg {
    PointerCfg { speed: s.tp_speed as f64, flat: false, natural_scroll: s.tp_natural, left_handed: s.mouse_left, tap: Some(s.tp_tap), dwt: Some(s.tp_dwt), two_finger: Some(s.tp_two_finger), finger_click: Some(s.tp_finger_click) }
}

/// The layouts xkb knows, as (code, description), from the system's rules file (a small built-in list if it is missing).
pub fn available_layouts() -> Vec<(String, String)> {
    for p in ["/usr/share/X11/xkb/rules/base.lst", "/usr/share/xkeyboard-config-2/rules/base.lst"] {
        if let Ok(text) = std::fs::read_to_string(p) {
            let v = parse_layouts(&text);
            if !v.is_empty() {
                return v;
            }
        }
    }
    [("us", "English (US)"), ("gb", "English (UK)"), ("de", "German"), ("fr", "French"), ("es", "Spanish"), ("it", "Italian"), ("pt", "Portuguese"), ("ru", "Russian"), ("jp", "Japanese"), ("kr", "Korean")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}
pub fn parse_layouts(text: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut in_layout = false;
    for l in text.lines() {
        if l.starts_with('!') {
            in_layout = l.trim() == "! layout";
            continue;
        }
        if in_layout {
            let t = l.trim();
            if let Some((code, name)) = t.split_once(char::is_whitespace) {
                out.push((code.to_string(), name.trim().to_string()));
            }
        }
    }
    out.sort_by(|a, b| (a.0 != "us").cmp(&(b.0 != "us")).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xkb_spec_from_the_settings() {
        let mut s = Settings::default();
        assert_eq!(xkb_spec(&s), XkbSpec { layout: "us".into(), variant: "".into(), options: "".into() });
        s.kb_layouts = vec!["us".into(), "de".into()];
        s.kb_variant = "intl".into();
        s.kb_switch = 2;
        s.kb_caps = 1;
        s.kb_compose = 1;
        assert_eq!(xkb_spec(&s), XkbSpec { layout: "us,de".into(), variant: "intl,".into(), options: "grp:win_space_toggle,caps:escape,compose:ralt".into() });
        s.kb_layouts = vec!["fr".into()];
        s.kb_variant = String::new();
        s.kb_caps = 3;
        s.kb_compose = 0;
        assert_eq!(xkb_spec(&s).options, "caps:none", "no switching option for a single layout");
    }
    #[test]
    fn bad_values_are_cleaned_up_when_loading() {
        let mut s = Settings { kb_layouts: vec!["".into(), "us; rm -rf".into(), "de".into(), "de".into()], kb_variant: "x y".into(), kb_repeat_delay: 5, kb_repeat_rate: 9999, mouse_speed: 7.0, tp_speed: f32::NAN, kb_caps: 9, ..Default::default() };
        s.sanitize();
        assert_eq!(s.kb_layouts, vec!["de"], "only plain xkb names survive");
        assert_eq!(s.kb_variant, "xy");
        assert_eq!((s.kb_repeat_delay, s.kb_repeat_rate, s.kb_caps), (150, 60, 3));
        assert_eq!((s.mouse_speed, s.tp_speed), (1.0, 0.0));
        let mut e = Settings { kb_layouts: vec![], ..Default::default() };
        e.sanitize();
        assert_eq!(e.kb_layouts, vec!["us"], "never ends up without a layout");
    }
    #[test]
    fn mouse_and_touchpad_options() {
        let s = Settings { mouse_speed: 0.4, mouse_flat: true, mouse_natural: true, tp_tap: false, tp_two_finger: false, ..Default::default() };
        let (m, t) = (mouse_cfg(&s), touchpad_cfg(&s));
        assert!(m.flat && m.natural_scroll && m.tap.is_none() && (m.speed - 0.4).abs() < 1e-6);
        assert_eq!((t.tap, t.two_finger, t.dwt), (Some(false), Some(false), Some(true)));
        assert!(t.natural_scroll, "touchpads default to natural scrolling");
        assert!(!mouse_cfg(&Settings::default()).natural_scroll, "mice default to classic scrolling");
    }
    #[test]
    fn layout_list_is_read_from_the_rules_file() {
        let text = "! model
  pc105  Generic
\n! layout
  us   English (US)
  de   German
  al   Albanian
\n! variant
  intl  us: English (intl)
";
        let v = parse_layouts(&text.replace("\\n", "\n"));
        assert_eq!(v[0].0, "us", "US first");
        assert!(v.iter().any(|(c, n)| c == "de" && n == "German") && !v.iter().any(|(c, _)| c == "intl"), "{v:?}");
        assert!(available_layouts().len() > 5);
    }
}
