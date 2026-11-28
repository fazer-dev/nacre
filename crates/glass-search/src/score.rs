//! How well a name answers what was typed. Higher is better; `None` is no match at all.

/// The characters present in a (lowercase) text, as bits: a quick way to rule names out.
pub fn mask(lower: &str) -> u64 {
    lower.bytes().fold(0, |m, b| {
        m | match b {
            b'a'..=b'z' => 1u64 << (b - b'a'),
            b'0'..=b'9' => 1u64 << (26 + b - b'0'),
            b' ' => 0,
            // everything else shares the remaining bits
            _ => 1u64 << (36 + b % 28),
        }
    })
}

fn boundary(name: &[u8], at: usize) -> bool {
    at == 0 || !name[at - 1].is_ascii_alphanumeric()
}

/// `word` and `name` in lowercase.
pub fn word_score(word: &str, name: &str) -> Option<u32> {
    if word.is_empty() {
        return Some(0);
    }
    if name == word {
        return Some(1000);
    }
    if let Some(at) = name.find(word) {
        // the name without its ending
        if at == 0 && name[word.len()..].starts_with('.') && !name[word.len() + 1..].contains('.') {
            return Some(950);
        }
        if at == 0 {
            return Some(800);
        }
        // the best place it appears
        let starts_a_word = name.match_indices(word).any(|(i, _)| boundary(name.as_bytes(), i));
        return Some(if starts_a_word { 600 } else { 400 });
    }
    if word.len() < 2 {
        return None;
    }
    // the first letters of the words: "tm" finds "Task Manager"
    let initials: String = name.split(|c: char| !c.is_alphanumeric()).filter_map(|w| w.chars().next()).collect();
    if initials.starts_with(word) {
        return Some(350);
    }
    if word.len() < 3 {
        return None;
    }
    // the letters in order, close together: "scrnsht" finds "screenshot"
    let n = name.as_bytes();
    let mut at = 0;
    let (mut first, mut last, mut joined) = (None, 0, 0u32);
    for &b in word.as_bytes() {
        let found = at + n[at..].iter().position(|&c| c == b)?;
        if first.is_some() && found == last + 1 {
            joined += 1;
        }
        first.get_or_insert(found);
        last = found;
        at = found + 1;
    }
    let first = first?;
    let spread = last - first + 1;
    if !boundary(n, first) || spread > word.len() * 3 {
        return None;
    }
    Some(100 + joined * 8 + (word.len() * 40 / spread) as u32)
}

/// A whole question against a name and (for further words) where it is. Every word must be found in one of the two,
/// at least one of them in the name.
pub fn score(words: &[&str], name: &str, place: &str) -> Option<u32> {
    let mut total = 0;
    let mut in_name = false;
    for w in words {
        match word_score(w, name) {
            Some(s) => {
                in_name = true;
                total += s;
            }
            None if place.contains(w) => total += 60,
            None => return None,
        }
    }
    (in_name && !words.is_empty()).then(|| {
        // all the words together, as typed, is the best of all
        let whole = words.len() > 1 && name.contains(&words.join(" "));
        total / words.len() as u32 + if whole { 300 } else { 0 } + 60u32.saturating_sub(name.len() as u32)
    })
}

/// The words of a question, lowercased.
pub fn words(question: &str) -> Vec<String> {
    question.split_whitespace().map(str::to_lowercase).collect()
}
