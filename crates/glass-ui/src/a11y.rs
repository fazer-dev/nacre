//! WCAG 2.x helpers: relative luminance and contrast ratio (sRGB).
fn lin(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
pub fn luminance(rgb: [u8; 3]) -> f32 {
    0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2])
}
/// Contrast ratio between two colours, 1.0 (none) to 21.0 (black on white). AA needs 4.5 for body text, 3.0 for large text.
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}
/// Straight-alpha blend of `top` over `bottom` in sRGB space (how the renderer composites).
pub fn mix(bottom: [u8; 3], top: [u8; 3], a: f32) -> [u8; 3] {
    std::array::from_fn(|i| (bottom[i] as f32 * (1.0 - a) + top[i] as f32 * a).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_ratios() {
        assert!((contrast([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 0.01);
        assert!((contrast([255, 255, 255], [255, 255, 255]) - 1.0).abs() < 1e-4);
        // the classic #767676 on white is the AA boundary: 4.54:1
        assert!((contrast([0x76, 0x76, 0x76], [255, 255, 255]) - 4.54).abs() < 0.02);
    }
}
