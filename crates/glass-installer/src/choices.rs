//! The time zones and languages the installer offers (read from the system, with a built-in list as a fallback).
use std::path::Path;

/// (value, label) pairs. Time zones: "UTC" first, then every zone alphabetically.
pub fn timezones() -> Vec<(String, String)> {
    let mut v: Vec<String> = std::fs::read_to_string("/usr/share/zoneinfo/zone1970.tab")
        .or_else(|_| std::fs::read_to_string("/usr/share/zoneinfo/zone.tab"))
        .map(|t| t.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split('\t').nth(2).map(str::to_string)).collect())
        .unwrap_or_default();
    if v.is_empty() {
        v = ["Africa/Cairo", "Africa/Johannesburg", "America/Chicago", "America/Denver", "America/Los_Angeles", "America/New_York", "America/Sao_Paulo", "America/Toronto", "Asia/Dubai", "Asia/Kolkata", "Asia/Shanghai", "Asia/Tokyo", "Australia/Sydney", "Europe/Berlin", "Europe/London", "Europe/Madrid", "Europe/Moscow", "Europe/Paris", "Pacific/Auckland"].iter().map(|s| s.to_string()).collect();
    }
    v.retain(|z| z != "UTC" && Path::new(z).is_relative());
    v.sort();
    v.dedup();
    std::iter::once("UTC".to_string()).chain(v).map(|z| (z.clone(), z.replace('_', " "))).collect()
}

const LANGUAGES: [(&str, &str); 38] = [("af", "Afrikaans"), ("ar", "Arabic"), ("bg", "Bulgarian"), ("bn", "Bengali"), ("ca", "Catalan"), ("cs", "Czech"), ("da", "Danish"), ("de", "German"), ("el", "Greek"), ("en", "English"), ("es", "Spanish"), ("et", "Estonian"), ("fa", "Persian"), ("fi", "Finnish"), ("fr", "French"), ("he", "Hebrew"), ("hi", "Hindi"), ("hr", "Croatian"), ("hu", "Hungarian"), ("id", "Indonesian"), ("it", "Italian"), ("ja", "Japanese"), ("ko", "Korean"), ("lt", "Lithuanian"), ("lv", "Latvian"), ("nb", "Norwegian"), ("nl", "Dutch"), ("pl", "Polish"), ("pt", "Portuguese"), ("ro", "Romanian"), ("ru", "Russian"), ("sk", "Slovak"), ("sr", "Serbian"), ("sv", "Swedish"), ("th", "Thai"), ("tr", "Turkish"), ("uk", "Ukrainian"), ("zh", "Chinese")];
const COUNTRIES: [(&str, &str); 44] = [("AE", "United Arab Emirates"), ("AR", "Argentina"), ("AT", "Austria"), ("AU", "Australia"), ("BE", "Belgium"), ("BR", "Brazil"), ("CA", "Canada"), ("CH", "Switzerland"), ("CL", "Chile"), ("CN", "China"), ("CO", "Colombia"), ("CZ", "Czechia"), ("DE", "Germany"), ("DK", "Denmark"), ("EG", "Egypt"), ("ES", "Spain"), ("FI", "Finland"), ("FR", "France"), ("GB", "United Kingdom"), ("GR", "Greece"), ("HK", "Hong Kong"), ("HU", "Hungary"), ("ID", "Indonesia"), ("IE", "Ireland"), ("IL", "Israel"), ("IN", "India"), ("IT", "Italy"), ("JP", "Japan"), ("KR", "South Korea"), ("MX", "Mexico"), ("NL", "Netherlands"), ("NO", "Norway"), ("NZ", "New Zealand"), ("PL", "Poland"), ("PT", "Portugal"), ("RO", "Romania"), ("RU", "Russia"), ("SA", "Saudi Arabia"), ("SE", "Sweden"), ("TR", "Türkiye"), ("TW", "Taiwan"), ("UA", "Ukraine"), ("US", "United States"), ("ZA", "South Africa")];

/// "de_AT.UTF-8" -> "German (Austria) — de_AT.UTF-8"; unknown codes stay as codes.
pub fn locale_label(code: &str) -> String {
    let base = code.split(['.', '@']).next().unwrap_or(code);
    let (l, c) = base.split_once('_').unwrap_or((base, ""));
    let lang = LANGUAGES.iter().find(|x| x.0 == l).map(|x| x.1);
    let country = COUNTRIES.iter().find(|x| x.0 == c).map(|x| x.1);
    match (lang, country) {
        (Some(l), Some(c)) => format!("{l} ({c})  ·  {code}"),
        (Some(l), None) => format!("{l}  ·  {code}"),
        _ => code.to_string(),
    }
}

/// Every UTF-8 locale the system can generate.
pub fn locales() -> Vec<(String, String)> {
    let mut v: Vec<String> = std::fs::read_to_string("/usr/share/i18n/SUPPORTED")
        .map(|t| t.lines().filter_map(|l| { let mut it = l.split_whitespace(); let (name, charset) = (it.next()?, it.next()?); (charset == "UTF-8" && name.ends_with(".UTF-8")).then(|| name.to_string()) }).collect())
        .unwrap_or_default();
    if v.is_empty() {
        v = ["ar_EG", "cs_CZ", "da_DK", "de_AT", "de_CH", "de_DE", "en_AU", "en_CA", "en_GB", "en_IE", "en_IN", "en_US", "es_ES", "es_MX", "fi_FI", "fr_CA", "fr_FR", "hi_IN", "hu_HU", "it_IT", "ja_JP", "ko_KR", "nb_NO", "nl_NL", "pl_PL", "pt_BR", "pt_PT", "ru_RU", "sv_SE", "tr_TR", "uk_UA", "zh_CN", "zh_TW"].iter().map(|s| format!("{s}.UTF-8")).collect();
    }
    v.sort();
    v.dedup();
    v.into_iter().map(|c| { let l = locale_label(&c); (c, l) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lists_are_usable_and_every_value_is_accepted() {
        let z = timezones();
        assert!(z.len() > 15 && z[0].0 == "UTC", "{}", z.len());
        assert!(z.iter().all(|(v, _)| glass_installer::valid_timezone(v).is_ok()), "{:?}", z.iter().find(|(v, _)| glass_installer::valid_timezone(v).is_err()));
        let l = locales();
        assert!(l.iter().any(|(v, n)| v == "en_US.UTF-8" && n.starts_with("English (United States)")), "{:?}", l.iter().take(3).collect::<Vec<_>>());
        assert!(l.iter().all(|(v, _)| glass_installer::valid_locale(v).is_ok()), "{:?}", l.iter().find(|(v, _)| glass_installer::valid_locale(v).is_err()));
    }
}
