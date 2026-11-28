//! The choices in the print window, and what they mean to `lp`.
use std::collections::BTreeMap;

pub const PER_SHEET: [u32; 6] = [1, 2, 4, 6, 9, 16];
pub const SIDES: [&str; 3] = ["One side", "Both, long edge", "Both, short edge"];
pub const QUALITY: [&str; 3] = ["Draft", "Normal", "Best"];
pub const SCALING: [&str; 3] = ["Fit to page", "Actual size", "Fill the paper"];
pub const MARGIN_NAMES: [&str; 3] = ["None", "Normal", "Wide"];
pub const WHICH: [&str; 4] = ["All", "Odd only", "Even only", "A range"];

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub copies: u32,
    pub collate: bool,
    /// 0 all, 1 odd, 2 even, 3 the range
    pub which: usize,
    pub range: String,
    pub reverse: bool,
    pub paper: String,
    pub landscape: bool,
    pub sides: usize,
    pub mono: bool,
    pub quality: usize,
    pub per_sheet: usize,
    pub scaling: usize,
    pub margins: usize,
    /// The printer's own settings the user changed.
    pub extra: BTreeMap<String, String>,
}
impl Default for Options {
    fn default() -> Options {
        Options { copies: 1, collate: true, which: 0, range: String::new(), reverse: false, paper: crate::doc::usual_paper().into(), landscape: false, sides: 0, mono: false, quality: 1, per_sheet: 0, scaling: 0, margins: 1, extra: BTreeMap::new() }
    }
}

/// "1-3, 5, 8-" over `count` pages, in order and without repeats.
pub fn parse_range(text: &str, count: usize) -> Result<Vec<usize>, String> {
    let mut out = std::collections::BTreeSet::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let number = |s: &str, or: usize| -> Result<usize, String> { if s.trim().is_empty() { Ok(or) } else { s.trim().parse().map_err(|_| format!("\"{part}\" is not a page or a range")) } };
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (number(a, 1)?, number(b, count)?),
            None => {
                let n = number(part, 0)?;
                (n, n)
            }
        };
        if a == 0 || a > b {
            return Err(format!("\"{part}\" is not a page or a range"));
        }
        if a > count {
            return Err(format!("There are only {count} pages"));
        }
        out.extend(a..=b.min(count));
    }
    if out.is_empty() {
        return Err("Type the pages to print, such as 1-3, 5".into());
    }
    Ok(out.into_iter().collect())
}

impl Options {
    /// The pages that will be printed, in printing order.
    pub fn pages(&self, count: usize) -> Result<Vec<usize>, String> {
        let mut v: Vec<usize> = match self.which {
            3 => parse_range(&self.range, count)?,
            w => (1..=count).filter(|n| w == 0 || (w == 1) == (n % 2 == 1)).collect(),
        };
        if v.is_empty() {
            return Err("No pages to print".into());
        }
        if self.reverse {
            v.reverse();
        }
        Ok(v)
    }
    /// The `lp` command. `laid_out`: Glass made the PDF for this paper and orientation itself.
    pub fn lp(&self, printer: &str, title: &str, file: &str, count: usize, laid_out: bool) -> Result<Vec<String>, String> {
        if !crate::cups::valid_name(printer) {
            return Err("Choose a printer".into());
        }
        let pages = self.pages(count)?;
        let title: String = title.chars().filter(|c| !c.is_control()).take(120).collect();
        let mut v: Vec<String> = ["lp", "-d", printer, "-n", &self.copies.clamp(1, 999).to_string(), "-t", &title].iter().map(|s| s.to_string()).collect();
        let mut o = |s: String| {
            v.push("-o".into());
            v.push(s);
        };
        o(format!("media={}", self.paper));
        if self.landscape && !laid_out {
            o("orientation-requested=4".into());
        }
        o(format!("sides={}", ["one-sided", "two-sided-long-edge", "two-sided-short-edge"][self.sides.min(2)]));
        o(format!("print-color-mode={}", if self.mono { "monochrome" } else { "color" }));
        o(format!("print-quality={}", 3 + self.quality.min(2)));
        let per = PER_SHEET[self.per_sheet.min(5)];
        if per > 1 {
            o(format!("number-up={per}"));
        }
        o(format!("print-scaling={}", ["fit", "none", "fill"][self.scaling.min(2)]));
        if self.copies > 1 {
            o(format!("collate={}", self.collate));
        }
        match self.which {
            1 => o("page-set=odd".into()),
            2 => o("page-set=even".into()),
            3 => {
                let mut sorted = pages.clone();
                sorted.sort_unstable();
                o(format!("page-ranges={}", ranges(&sorted)));
            }
            _ => {}
        }
        if self.reverse {
            o("outputorder=reverse".into());
        }
        for (k, val) in &self.extra {
            if crate::cups::valid_name(k) && crate::cups::valid_name(val) {
                o(format!("{k}={val}"));
            }
        }
        v.push("--".into());
        v.push(file.into());
        Ok(v)
    }
}
/// [1,2,3,5] → "1-3,5"
pub fn ranges(sorted: &[usize]) -> String {
    let mut out: Vec<(usize, usize)> = vec![];
    for &n in sorted {
        match out.last_mut() {
            Some(r) if r.1 + 1 == n => r.1 = n,
            _ => out.push((n, n)),
        }
    }
    out.iter().map(|&(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") }).collect::<Vec<_>>().join(",")
}
