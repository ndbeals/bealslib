//! An app's palette from the `colors` of a theme file. No files, no windows.

use std::fmt;

use gpui_kit::Hsla;
use gpui_kit::component::{try_parse_background, try_parse_color};
use serde_json::{Map, Value};

/// A colour's name, which is its key after the prefix, and where it is in the palette.
pub type Field<P> = (&'static str, fn(&mut P) -> &mut Hsla);

/// Which keys of a theme set which colours of an app's palette `P`. Meant as a `const`.
pub struct Keys<P: 'static> {
    /// What the app's own keys start with, with its dot: `"myapp."`.
    pub prefix: &'static str,
    /// The palette's colours.
    pub fields: &'static [Field<P>],
    /// A field, and the gpui-kit key that sets it when the app's own key doesn't.
    pub slots: &'static [(&'static str, &'static str)],
    /// The fields that follow another when the theme sets only that one.
    pub follows: &'static [Follow],
}

/// `field` takes the colour of `source` if the theme sets `source` and not `field`.
#[derive(Clone, Copy, Debug)]
pub struct Follow {
    pub field: &'static str,
    /// Set by a key of its own: a field that itself only follows isn't followed.
    pub source: &'static str,
    pub alpha: Alpha,
}

/// The alpha of a field that follows another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alpha {
    /// The source's.
    Source,
    /// The one the field has in the base palette.
    Base,
    /// This one, of 255.
    Fixed(u8),
}

/// A key in a theme's `colors` that was skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyProblem {
    /// A key with the app's prefix that names none of its fields.
    Unknown(String),
    /// Not a colour the kit can read.
    BadColor { key: String, value: String },
}

/// Which key it is, and what is wrong with it. Long ones are cut off: a file can hold anything.
impl fmt::Display for KeyProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let short = |text: &str| match text.char_indices().nth(60) {
            Some((end, _)) => format!("{}…", &text[..end]),
            None => text.to_owned(),
        };
        match self {
            KeyProblem::Unknown(key) => write!(f, "no colour is called {}", short(key)),
            KeyProblem::BadColor { key, value } => {
                write!(f, "{} = {} isn't a colour", short(key), short(value))
            }
        }
    }
}

impl<P: Clone> Keys<P> {
    /// Puts a theme's `colors` over `base`. Each field takes its own key, or else its kit key, the field it
    /// follows, or `base`. Skipped keys come back as problems.
    ///
    /// # Panics
    ///
    /// In a debug build, if `slots` or `follows` name something that isn't in `fields`. Otherwise that is a warning in
    /// the log, and the entry does nothing.
    #[must_use]
    pub fn resolve(&self, base: &P, colors: &Map<String, Value>) -> (P, Vec<KeyProblem>) {
        let follows = self.follows.iter().flat_map(|f| [f.field, f.source]);
        for name in self.slots.iter().map(|(field, _)| *field).chain(follows) {
            if !self.fields.iter().any(|(field, _)| *field == name) {
                tracing::warn!(name, prefix = self.prefix, "not a field of the palette");
                debug_assert!(false, "`{name}` is not a field of the palette");
            }
        }
        let mut palette = base.clone();
        let mut problems: Vec<KeyProblem> = colors
            .keys()
            .filter(|key| {
                key.strip_prefix(self.prefix)
                    .is_some_and(|name| !self.fields.iter().any(|(field, _)| *field == name))
            })
            .map(|key| KeyProblem::Unknown(key.clone()))
            .collect();
        let mut set: Vec<(&str, Hsla)> = Vec::new();
        for (name, get) in self.fields {
            let own = read(colors, &format!("{}{name}", self.prefix), &mut problems);
            let colour = own.or_else(|| {
                let (_, slot) = self.slots.iter().find(|(field, _)| field == name)?;
                read(colors, slot, &mut problems)
            });
            if let Some(colour) = colour {
                *get(&mut palette) = colour;
                set.push((name, colour));
            }
        }
        for (name, get) in self.fields {
            if set.iter().any(|(field, _)| field == name) {
                continue;
            }
            let Some(follow) = self.follows.iter().find(|follow| follow.field == *name) else {
                continue;
            };
            // A source the theme leaves alone is the base's, and so is what follows it.
            let Some((_, source)) = set.iter().find(|(field, _)| *field == follow.source) else {
                continue;
            };
            let colour = get(&mut palette);
            let a = match follow.alpha {
                Alpha::Source => source.a,
                Alpha::Base => colour.a,
                Alpha::Fixed(alpha) => f32::from(alpha) / 255.,
            };
            *colour = Hsla { a, ..*source };
        }
        (palette, problems)
    }
}

/// `colors[key]`: `None` when absent or bad (a bad one is added to `problems`).
fn read(colors: &Map<String, Value>, key: &str, problems: &mut Vec<KeyProblem>) -> Option<Hsla> {
    let value = colors.get(key)?;
    let colour = value.as_str().and_then(parse_color);
    if colour.is_none() {
        problems.push(KeyProblem::BadColor {
            key: key.to_string(),
            value: value.as_str().map_or_else(|| value.to_string(), Into::into),
        });
    }
    colour
}

fn parse_color(text: &str) -> Option<Hsla> {
    // A gradient counts as its first colour, as in the kit.
    if let Some((_, stops)) = text.split_once('(') {
        try_parse_background(text).ok()?;
        return stops
            .split(',')
            .filter_map(|stop| stop.split_whitespace().next())
            .find_map(parse_color);
    }
    // The kit's parser drops a scale or opacity that isn't a number ("blue-ish" is blue-500). It reads the
    // scale as a whole number and the opacity as a decimal one, of which it lets negative ones and "NaN" through.
    let (name, opacity) = text
        .split_once('/')
        .map_or((text, None), |(name, opacity)| (name, Some(opacity)));
    let junk = !text.starts_with('#')
        && (name
            .split_once('-')
            .is_some_and(|(_, scale)| scale.parse::<usize>().is_err())
            || opacity.is_some_and(|opacity| {
                !opacity
                    .parse()
                    .is_ok_and(|o: f32| (0. ..=100.).contains(&o))
            }));
    (!junk).then(|| try_parse_color(text).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::try_parse_color;
    use gpui_kit::{Hsla, Rgba};
    use serde_json::{Map, Value, json};

    use super::{Alpha, Follow, KeyProblem, Keys};

    #[derive(Clone, Debug, PartialEq)]
    struct Palette {
        accent: Hsla,
        /// Follows with the source's alpha.
        line: Hsla,
        /// Follows with its own alpha.
        glow: Hsla,
        /// Follows with a fixed alpha.
        tint: Hsla,
    }

    const KEYS: Keys<Palette> = Keys {
        prefix: "app.",
        fields: &[
            ("accent", |p| &mut p.accent),
            ("line", |p| &mut p.line),
            ("glow", |p| &mut p.glow),
            ("tint", |p| &mut p.tint),
        ],
        slots: &[
            ("accent", "primary.background"),
            ("tint", "list.active.background"),
        ],
        follows: &[
            Follow {
                field: "line",
                source: "accent",
                alpha: Alpha::Source,
            },
            Follow {
                field: "glow",
                source: "accent",
                alpha: Alpha::Base,
            },
            Follow {
                field: "tint",
                source: "accent",
                alpha: Alpha::Fixed(0x22),
            },
        ],
    };

    fn colour(text: &str) -> Hsla {
        try_parse_color(text).unwrap()
    }

    fn base() -> Palette {
        Palette {
            accent: colour("#7aa2f7"),
            line: colour("#292e42"),
            glow: colour("#7aa2f755"),
            tint: colour("#7aa2f711"),
        }
    }

    fn over_base(colors: Value) -> (Palette, Vec<KeyProblem>) {
        KEYS.resolve(&base(), colors.as_object().unwrap())
    }

    fn bytes(colour: Hsla) -> [u8; 4] {
        let c = Rgba::from(colour);
        [c.r, c.g, c.b, c.a].map(|v| (v * 255.).round() as u8)
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_name_that_is_no_field_fails_a_debug_build() {
        let slots = Keys {
            slots: &[("acent", "primary.background")],
            ..KEYS
        };
        let follows = Keys {
            follows: &[Follow {
                field: "line",
                source: "acent",
                alpha: Alpha::Source,
            }],
            ..KEYS
        };
        for keys in [slots, follows] {
            let resolved = std::panic::catch_unwind(|| keys.resolve(&base(), &Map::new()));
            assert!(resolved.is_err());
        }
    }

    #[test]
    fn nothing_set_gives_the_base() {
        assert_eq!(over_base(json!({})), (base(), vec![]));
    }

    #[test]
    fn an_own_key_beats_the_kits() {
        let kit = json!({"primary.background": "#000001"});
        assert_eq!(bytes(over_base(kit).0.accent), [0, 0, 1, 255]);
        let both = json!({"primary.background": "#000001", "app.accent": "#000002"});
        let (palette, problems) = over_base(both);
        assert_eq!(bytes(palette.accent), [0, 0, 2, 255]);
        assert_eq!(problems, []);
    }

    #[test]
    fn a_field_follows_with_the_alpha_it_asks_for() {
        let (palette, _) = over_base(json!({"app.accent": "#01020380"}));
        assert_eq!(bytes(palette.line), [1, 2, 3, 0x80]);
        assert_eq!(bytes(palette.glow), [1, 2, 3, 0x55]);
        assert_eq!(bytes(palette.tint), [1, 2, 3, 0x22]);
    }

    #[test]
    fn a_field_that_is_set_does_not_follow() {
        let colors = json!({
            "app.accent": "#010203", "app.line": "#040506", "list.active.background": "#070809",
        });
        let (palette, _) = over_base(colors);
        assert_eq!(bytes(palette.line), [4, 5, 6, 255]);
        assert_eq!(bytes(palette.tint), [7, 8, 9, 255]);
        assert_eq!(bytes(palette.glow), [1, 2, 3, 0x55]);
    }

    #[test]
    fn a_source_left_alone_leaves_its_followers_alone() {
        let (palette, _) = over_base(json!({"app.line": "#040506"}));
        let line = palette.line;
        assert_eq!(palette, Palette { line, ..base() });
        // A bad colour doesn't set the source.
        assert_eq!(over_base(json!({"app.accent": "blue?"})).0, base());
    }

    #[test]
    fn bad_colours_are_reported_and_skipped() {
        // The kit's parser alone reads "blue-ish" as its blue-500.
        for bad in [
            json!("blue?"),
            json!("blue-ish"),
            json!("pink/lots"),
            json!("blue/NaN"),
            json!("blue/-5"),
            json!("blue/200"),
            json!("#12"),
            json!("#\u{20ac}\u{20ac}"),
            json!("rgb(1, 2, 3)"),
            json!("linear-gradient(180deg, #010203)"),
            json!(7),
        ] {
            let value = bad.as_str().map_or_else(|| bad.to_string(), Into::into);
            let key = "app.accent".into();
            let problem = KeyProblem::BadColor { key, value };
            assert_eq!(
                over_base(json!({"app.accent": bad})),
                (base(), vec![problem])
            );
        }
        // Named colours the kit documents still work.
        for good in ["blue-600/50", "blue-600/12.5", "blue/12.5"] {
            let (palette, problems) = over_base(json!({"app.accent": good}));
            assert_eq!(problems, [], "{good}");
            assert_eq!(palette.accent, colour(good), "{good}");
        }
    }

    #[test]
    fn only_unknown_keys_of_our_own_are_reported() {
        let (palette, problems) = over_base(json!({"app.acent": "#000002", "not.ours": "x"}));
        assert_eq!(palette, base());
        assert_eq!(problems, [KeyProblem::Unknown("app.acent".into())]);
    }

    #[test]
    fn a_gradient_is_its_first_colour() {
        for good in [
            "linear-gradient(180deg, #010203, #040506)",
            "linear-gradient(to right, #010203 25%, blue-600 75%)",
            "linear-gradient(#010203, #040506)",
        ] {
            let (palette, problems) = over_base(json!({"primary.background": good}));
            assert_eq!(bytes(palette.accent), [1, 2, 3, 255], "{good}");
            assert_eq!(problems, [], "{good}");
        }
    }
}
