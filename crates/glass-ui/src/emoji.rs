//! The emoji list (names from Unicode's emoji-test.txt; see tools/make_emoji_list.py).
use std::collections::HashSet;
use std::sync::OnceLock;

const LIST: &str = include_str!("../assets/emoji.txt");

pub struct Group {
    pub name: &'static str,
    /// (emoji, name)
    pub items: Vec<(&'static str, &'static str)>,
}

pub fn groups() -> &'static [Group] {
    static GROUPS: OnceLock<Vec<Group>> = OnceLock::new();
    GROUPS.get_or_init(|| {
        let mut out: Vec<Group> = vec![];
        for line in LIST.lines() {
            if let Some(name) = line.strip_prefix('#').filter(|_| !line.contains('\t')) {
                out.push(Group { name, items: vec![] });
            } else if let (Some((e, n)), Some(g)) = (line.split_once('\t'), out.last_mut()) {
                g.items.push((e, n));
            }
        }
        out
    })
}

/// Emoji whose name has every word of the query (names starting with it first).
pub fn search(query: &str, limit: usize) -> Vec<(&'static str, &'static str)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut found: Vec<(&str, &str)> = groups().iter().flat_map(|g| g.items.iter().copied()).filter(|(_, n)| {
        let n = n.to_lowercase();
        words.iter().all(|w| n.contains(w))
    }).collect();
    found.sort_by_key(|(_, n)| !n.to_lowercase().starts_with(&q));
    found.truncate(limit);
    found
}

/// Is this single character shown as a picture without being asked to ("☕", not "❤" which needs a selector)?
pub fn pictured_by_default(c: char) -> bool {
    static SET: OnceLock<HashSet<char>> = OnceLock::new();
    SET.get_or_init(|| {
        groups().iter().flat_map(|g| g.items.iter()).filter_map(|(e, _)| {
            let mut it = e.chars();
            match (it.next(), it.next()) {
                (Some(c), None) if c as u32 >= 0x2300 => Some(c),
                _ => None,
            }
        }).collect()
    }).contains(&c)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_list_loads_and_searches() {
        assert_eq!(groups().len(), 9);
        assert!(groups().iter().map(|g| g.items.len()).sum::<usize>() > 1800);
        assert_eq!(search("rocket", 5)[0].0, "🚀");
        assert!(search("red heart", 9).iter().any(|e| e.0 == "❤\u{fe0f}"));
        assert!(search("  ", 5).is_empty() && search("zzzzqq", 5).is_empty());
        assert!(pictured_by_default('☕') && pictured_by_default('😀') && !pictured_by_default('a') && !pictured_by_default('❤'));
    }
}
