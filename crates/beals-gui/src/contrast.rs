//! Whether a colour reads as text on another.

use gpui_kit::Hsla;

/// The contrast that WCAG 2 asks for in normal text.
const READS: f32 = 4.5;

/// `preferred` if it reads as text on `background` (a contrast of 4.5 or more), or else whichever of
/// `preferred` and `fallback` reads better. For a colour that a theme picks, such as its accent.
#[must_use]
pub fn readable(preferred: Hsla, background: Hsla, fallback: Hsla) -> Hsla {
    let mine = contrast(preferred, background);
    if mine >= READS || mine >= contrast(fallback, background) {
        preferred
    } else {
        fallback
    }
}

/// The WCAG 2 contrast ratio of two colours, from 1 to 21. Alpha is ignored.
#[must_use]
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn luminance(colour: Hsla) -> f32 {
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let rgb = colour.to_rgb();
    0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Hsla, rgb};

    use super::{contrast, readable};

    fn colour(hex: u32) -> Hsla {
        rgb(hex).into()
    }

    #[test]
    fn contrast_goes_from_1_to_21() {
        let (black, white) = (colour(0x000000), colour(0xffffff));
        assert!((contrast(black, white) - 21.0).abs() < 0.01);
        assert!((contrast(white, black) - 21.0).abs() < 0.01);
        assert!((contrast(white, white) - 1.0).abs() < 0.01);
        // WCAG's own example of a grey that just passes.
        assert!((contrast(colour(0x767676), white) - 4.54).abs() < 0.01);
    }

    #[test]
    fn a_colour_that_reads_stays_and_one_that_does_not_is_swapped() {
        let (night, blue) = (colour(0x1a1b26), colour(0x7aa2f7));
        assert_eq!(readable(blue, night, colour(0xc0caf5)), blue);
        let (black, red, white) = (colour(0x000000), colour(0x7f0000), colour(0xffffff));
        assert_eq!(readable(red, black, white), white);
        // Neither reads: the better one.
        assert_eq!(readable(colour(0x888888), colour(0x777777), black), black);
    }
}
