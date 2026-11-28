//! "10 km in miles", "72 f to c", "2.5 GB in MB".

/// (names, kind, how many of the kind's base unit, offset for temperatures)
const UNITS: &[(&[&str], u8, f64)] = &[
    // length, metres
    (&["mm", "millimetre", "millimeter", "millimetres", "millimeters"], 1, 0.001),
    (&["cm", "centimetre", "centimeter", "centimetres", "centimeters"], 1, 0.01),
    (&["m", "metre", "meter", "metres", "meters"], 1, 1.0),
    (&["km", "kilometre", "kilometer", "kilometres", "kilometers"], 1, 1000.0),
    (&["in", "inch", "inches", "\""], 1, 0.0254),
    (&["ft", "foot", "feet", "'"], 1, 0.3048),
    (&["yd", "yard", "yards"], 1, 0.9144),
    (&["mi", "mile", "miles"], 1, 1609.344),
    // mass, grams
    (&["mg", "milligram", "milligrams"], 2, 0.001),
    (&["g", "gram", "grams"], 2, 1.0),
    (&["kg", "kilogram", "kilograms", "kilo", "kilos"], 2, 1000.0),
    (&["t", "tonne", "tonnes"], 2, 1_000_000.0),
    (&["oz", "ounce", "ounces"], 2, 28.349523125),
    (&["lb", "lbs", "pound", "pounds"], 2, 453.59237),
    (&["st", "stone"], 2, 6350.29318),
    // volume, litres
    (&["ml", "millilitre", "milliliter", "millilitres", "milliliters"], 3, 0.001),
    (&["l", "litre", "liter", "litres", "liters"], 3, 1.0),
    (&["tsp", "teaspoon", "teaspoons"], 3, 0.00492892159375),
    (&["tbsp", "tablespoon", "tablespoons"], 3, 0.01478676478125),
    (&["cup", "cups"], 3, 0.2365882365),
    (&["pt", "pint", "pints"], 3, 0.473176473),
    (&["qt", "quart", "quarts"], 3, 0.946352946),
    (&["gal", "gallon", "gallons"], 3, 3.785411784),
    // speed, metres per second
    (&["m/s"], 4, 1.0),
    (&["km/h", "kmh", "kph"], 4, 1.0 / 3.6),
    (&["mph"], 4, 0.44704),
    (&["knot", "knots", "kn"], 4, 0.514444),
    // data, bytes
    (&["b", "byte", "bytes"], 5, 1.0),
    (&["kb"], 5, 1e3),
    (&["mb"], 5, 1e6),
    (&["gb"], 5, 1e9),
    (&["tb"], 5, 1e12),
    (&["kib"], 5, 1024.0),
    (&["mib"], 5, 1_048_576.0),
    (&["gib"], 5, 1_073_741_824.0),
    (&["tib"], 5, 1_099_511_627_776.0),
    // time, seconds
    (&["ms", "millisecond", "milliseconds"], 6, 0.001),
    (&["s", "sec", "secs", "second", "seconds"], 6, 1.0),
    (&["min", "mins", "minute", "minutes"], 6, 60.0),
    (&["h", "hr", "hrs", "hour", "hours"], 6, 3600.0),
    (&["day", "days"], 6, 86_400.0),
    (&["week", "weeks"], 6, 604_800.0),
    (&["year", "years"], 6, 31_557_600.0),
    // area, square metres
    (&["m2", "m²", "sqm"], 7, 1.0),
    (&["km2", "km²"], 7, 1e6),
    (&["ha", "hectare", "hectares"], 7, 1e4),
    (&["acre", "acres"], 7, 4046.8564224),
    (&["ft2", "ft²", "sqft"], 7, 0.09290304),
    // temperature (handled apart)
    (&["c", "°c", "celsius"], 8, 1.0),
    (&["f", "°f", "fahrenheit"], 8, 2.0),
    (&["k", "kelvin"], 8, 3.0),
];

fn unit(name: &str) -> Option<(&'static str, u8, f64)> {
    UNITS.iter().find(|u| u.0.contains(&name)).map(|u| (u.0[0], u.1, u.2))
}
fn round(v: f64) -> String {
    if !v.is_finite() {
        return "?".into();
    }
    if v != 0.0 && (v.abs() >= 1e12 || v.abs() < 1e-6) {
        return format!("{v:.4e}");
    }
    // up to six digits after the point, without trailing noughts
    let decimals = (6 - (v.abs().max(1.0).log10() as i32)).clamp(2, 6) as usize;
    let s = format!("{v:.decimals$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".into() } else { s.to_string() }
}
fn symbol(u: &str) -> &str {
    match u {
        "c" => "°C",
        "f" => "°F",
        "k" => "K",
        "gb" => "GB",
        "mb" => "MB",
        "kb" => "kB",
        "tb" => "TB",
        "gib" => "GiB",
        "mib" => "MiB",
        "kib" => "KiB",
        "tib" => "TiB",
        "b" => "B",
        other => other,
    }
}

/// The answer to a conversion question, as "10 km = 6.213712 mi", and the number alone.
pub fn convert(question: &str) -> Option<(String, String)> {
    let q = question.trim().to_lowercase();
    let mut words: Vec<String> = q.split_whitespace().map(str::to_string).collect();
    // "10km" is a number and a unit
    if let Some(first) = words.first().cloned() {
        let cut = first.find(|c: char| !(c.is_ascii_digit() || ".,-+".contains(c)));
        if let Some(at) = cut.filter(|&a| a > 0) {
            words.splice(0..1, [first[..at].to_string(), first[at..].to_string()]);
        }
    }
    let [value, from, joiner, to] = words.as_slice() else { return None };
    if !["in", "to", "as", "="].contains(&joiner.as_str()) {
        return None;
    }
    let value: f64 = value.replace(',', "").parse().ok()?;
    let (a, kind_a, ka) = unit(from)?;
    let (b, kind_b, kb) = unit(to)?;
    if kind_a != kind_b {
        return None;
    }
    let out = if kind_a == 8 {
        let celsius = match ka as u8 {
            2 => (value - 32.0) * 5.0 / 9.0,
            3 => value - 273.15,
            _ => value,
        };
        match kb as u8 {
            2 => celsius * 9.0 / 5.0 + 32.0,
            3 => celsius + 273.15,
            _ => celsius,
        }
    } else {
        value * ka / kb
    };
    let result = round(out);
    Some((format!("{} {} = {result} {}", round(value), symbol(a), symbol(b)), result))
}
