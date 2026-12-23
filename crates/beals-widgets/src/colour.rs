//! The maths of the colour picker.

use gpui_kit::{Hsla, Rgba};

/// A colour with 8 bits a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    /// An opaque colour.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// 3 or 6 hex digits, or 4 or 8 with an alpha, with or without `#`. `None` for anything else.
    #[must_use]
    pub fn parse_hex(text: &str) -> Option<Self> {
        let text = text.trim();
        let digits = text.strip_prefix('#').unwrap_or(text);
        // `from_str_radix` alone would take a sign.
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        // Each short digit stands for two: `f80` is `ff8800`.
        let short = |shift: u32| (value >> shift & 0xF) * 0x11;
        let value = match digits.len() {
            3 => short(8) << 24 | short(4) << 16 | short(0) << 8 | 0xFF,
            4 => short(12) << 24 | short(8) << 16 | short(4) << 8 | short(0),
            6 => value << 8 | 0xFF,
            8 => value,
            _ => return None,
        };
        let [r, g, b, a] = value.to_be_bytes();
        Some(Self { r, g, b, a })
    }

    /// Upper case, without `#`: 8 digits with the alpha, or 6.
    #[must_use]
    pub fn hex(self, alpha: bool) -> String {
        let Self { r, g, b, a } = self;
        if alpha {
            format!("{r:02X}{g:02X}{b:02X}{a:02X}")
        } else {
            format!("{r:02X}{g:02X}{b:02X}")
        }
    }
}

impl From<Rgba8> for Hsla {
    fn from(color: Rgba8) -> Self {
        let [r, g, b, a] = [color.r, color.g, color.b, color.a].map(|c| f32::from(c) / 255.);
        Rgba { r, g, b, a }.into()
    }
}

/// `h` is 0 to 360, `s` and `v` are 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hsv {
    pub h: f32,
    pub s: f32,
    pub v: f32,
}

impl Hsv {
    /// A grey has hue 0, and black saturation 0 too. The alpha is left out.
    #[must_use]
    pub fn of(color: Rgba8) -> Self {
        let [r, g, b] = [color.r, color.g, color.b].map(|c| f32::from(c) / 255.);
        let max = r.max(g).max(b);
        let range = max - r.min(g).min(b);
        let sixth = if range == 0. {
            0.
        } else if max == r {
            ((g - b) / range).rem_euclid(6.)
        } else if max == g {
            (b - r) / range + 2.
        } else {
            (r - g) / range + 4.
        };
        Self {
            h: sixth * 60.,
            s: if max == 0. { 0. } else { range / max },
            v: max,
        }
    }

    /// `color`, with what it doesn't tell kept from `self`: the hue of a grey, and the saturation of black.
    #[must_use]
    pub fn moved_to(self, color: Rgba8) -> Self {
        let mut to = Self::of(color);
        if to.s == 0. {
            to.h = self.h;
        }
        if to.v == 0. {
            to.s = self.s;
        }
        to
    }

    /// The colour, with this alpha.
    #[must_use]
    pub fn rgba(self, a: u8) -> Rgba8 {
        // How far each channel falls from `v`, by the hue's distance from it.
        let [r, g, b] = [5., 3., 1.].map(|n| {
            let k = (n + self.h / 60.) % 6.;
            let fall = k.min(4. - k).clamp(0., 1.);
            ((self.v - self.v * self.s * fall) * 255.).round() as u8
        });
        Rgba8 { r, g, b, a }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Hsla, black, white};

    use super::{Hsv, Rgba8};

    #[test]
    fn colours_survive_hsv() {
        let steps = || (0..=255u8).step_by(5);
        for r in steps() {
            for g in steps() {
                for b in steps() {
                    let color = Rgba8 { r, g, b, a: r };
                    assert_eq!(Hsv::of(color).rgba(r), color);
                }
            }
        }
    }

    #[test]
    fn hues_are_true() {
        let pure = |h| Hsv { h, s: 1., v: 1. }.rgba(255);
        assert_eq!(pure(0.), Rgba8::rgb(255, 0, 0));
        assert_eq!(pure(60.), Rgba8::rgb(255, 255, 0));
        assert_eq!(pure(240.), Rgba8::rgb(0, 0, 255));
        assert_eq!(pure(360.), Rgba8::rgb(255, 0, 0));
        assert_eq!(Hsv::of(Rgba8::rgb(255, 0, 255)).h, 300.);
    }

    #[test]
    fn grey_keeps_the_hue_and_black_the_saturation_too() {
        let teal = Hsv {
            h: 180.,
            s: 0.5,
            v: 0.5,
        };
        let grey = teal.moved_to(Rgba8::rgb(51, 51, 51));
        assert_eq!((grey.h, grey.s, grey.v), (180., 0., 0.2));
        let black = teal.moved_to(Rgba8::rgb(0, 0, 0));
        assert_eq!((black.h, black.s, black.v), (180., 0.5, 0.));
        let red = Rgba8::rgb(255, 0, 0);
        assert_eq!(teal.moved_to(red), Hsv::of(red));
    }

    #[test]
    fn hex_is_read_and_written() {
        let orange = Rgba8::rgb(0xFF, 0xAA, 0x00);
        for text in ["#FFAA00", "ffaa00", "#fa0", "FA0", " #fa0f ", "ffaa00ff"] {
            assert_eq!(Rgba8::parse_hex(text), Some(orange), "{text}");
        }
        let clear = Rgba8::parse_hex("#01020380").unwrap();
        assert_eq!((clear.r, clear.g, clear.b, clear.a), (1, 2, 3, 0x80));
        assert_eq!(clear.hex(true), "01020380");
        assert_eq!(clear.hex(false), "010203");
    }

    #[test]
    fn what_is_no_colour_is_refused() {
        for bad in [
            "",
            "#",
            "##fa0",
            "#GG0000",
            "nope",
            "#12345",
            "+12345",
            "-fa",
            "#+FFFFF",
            "ff aa0",
            "é0000",
            "ffaa00ff0",
        ] {
            assert_eq!(Rgba8::parse_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn black_and_white_are_gpuis() {
        assert_eq!(Hsla::from(Rgba8::rgb(0, 0, 0)), black());
        assert_eq!(Hsla::from(Rgba8::rgb(255, 255, 255)), white());
    }
}
