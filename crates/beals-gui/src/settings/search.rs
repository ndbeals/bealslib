//! Which settings a search finds. Plain data, without GPUI's types.

use beals_config::{Seg, Shape};

use super::values::resolved;
use super::{Item, Tree};

/// The words of a search. Each has to start a word of what is found, in any order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Query(Vec<String>);

impl Query {
    pub fn new(text: &str) -> Query {
        Query(words(text))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `None`: not found. Lower is better: 0 in the title, 1 in the keywords or the key, 2 anywhere else. The word
    /// that fits worst counts. `entries` are the names of what is in a list.
    pub fn rank(
        &self,
        sections: &[&str],
        group: Option<&str>,
        item: &Item,
        entries: &[String],
    ) -> Option<u8> {
        let key = match item.path.0.last() {
            Some(Seg::Key(key)) => key.as_str(),
            _ => "",
        };
        let title = words_of([&*item.title]);
        let keywords = words_of(item.hints.keywords.iter().copied().chain([key]));
        let choices = choices(&item.shape);
        let rest = sections.iter().copied().chain(group).chain([&*item.doc]);
        let inside = inside(&item.shape);
        let more = choices.iter().chain(&inside).chain(entries);
        let rest = words_of(rest.chain(more.map(String::as_str)));
        let places = [title, keywords, rest];
        let best = |word: &String| {
            let place = places.iter().position(|place| starts_any(word, place))?;
            u8::try_from(place).ok()
        };
        self.0
            .iter()
            .try_fold(0, |worst, word| Some(best(word)?.max(worst)))
    }

    /// Whether these texts together have every word.
    pub fn matches<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> bool {
        let words = words_of(texts);
        self.0.iter().all(|word| starts_any(word, &words))
    }
}

fn starts_any(start: &str, words: &[String]) -> bool {
    words.iter().any(|word| word.starts_with(start))
}

/// The words that a search can find in these texts: their words, and whole each one that capitals split, so that
/// `GitHub` is found as "github" too.
fn words_of<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let found = texts.into_iter().flat_map(|text| {
        let runs = text.split(|letter: char| !letter.is_alphanumeric());
        let wholes = runs.filter_map(|run| {
            let parts = words(run);
            (parts.len() > 1).then(|| parts.concat())
        });
        words(text).into_iter().chain(wholes)
    });
    found.collect()
}

/// What a setting can be set to, or a list of them can have.
fn choices(shape: &Shape) -> Vec<String> {
    match shape {
        Shape::Choice { choices, .. } => {
            let texts = choices
                .iter()
                .map(|(choice, doc)| format!("{choice} {doc}"));
            texts.collect()
        }
        Shape::List { item, .. } => match resolved(item).0 {
            // One level: a type can have a list of itself.
            list @ Shape::Choice { .. } => choices(&list),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The titles of the settings that each item of a list or map of tables has.
fn inside(shape: &Shape) -> Vec<String> {
    let each = match shape {
        Shape::List { item, .. } => item,
        Shape::Map { value, .. } => value,
        _ => return Vec::new(),
    };
    let tables = match resolved(each).0 {
        table @ Shape::Table(_) => vec![table],
        Shape::Tagged { variants, .. } => {
            let tables = variants.into_iter().map(|(_, table)| Shape::Table(table));
            tables.collect()
        }
        _ => Vec::new(),
    };
    let trees = tables.iter().map(Tree::new);
    let titles = trees.flat_map(|tree| {
        let titles = tree.items().map(|(_, item)| item.title.clone());
        titles.collect::<Vec<_>>()
    });
    titles.collect()
}

/// In lower case and without accents. A capital after a small letter starts a word: `themeMode` has two.
fn words(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_small = false;
    for letter in text.chars() {
        if !letter.is_alphanumeric() || (letter.is_uppercase() && after_small) {
            words.push(String::new());
        }
        after_small = letter.is_lowercase();
        if letter.is_alphanumeric() {
            let word = words.last_mut().expect("it starts with one");
            word.extend(letter.to_lowercase().map(plain));
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

/// A small Latin letter without its accent.
fn plain(letter: char) -> char {
    match letter {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĺ' | 'ļ' | 'ľ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ț' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use beals_config::{Hints, Presence, Shape};

    use super::{Query, words};
    use crate::settings::{Item, key_path};

    fn item() -> Item {
        Item {
            path: key_path("look.theme_mode"),
            title: "Colour theme".to_owned(),
            doc: "Follows the système.".to_owned(),
            icon: None,
            shape: Shape::Choice {
                choices: vec![("dark", String::new()), ("light", "Bright.".to_owned())],
                ignore_case: false,
            },
            type_name: None,
            presence: Presence::Required,
            custom: None,
            hints: Hints {
                keywords: &["appearance"],
                ..Hints::default()
            },
        }
    }

    fn rank(query: &str) -> Option<u8> {
        Query::new(query).rank(
            &["Look and feel"],
            Some("Colours"),
            &item(),
            &["Kitchen lamp".to_owned()],
        )
    }

    #[test]
    fn a_word_is_found_in_each_place() {
        for (query, expected) in [
            ("theme", 0),
            ("appearance", 1),
            ("mode", 1),
            ("systeme", 2),
            ("feel", 2),
            ("colours", 2),
            ("light", 2),
            ("bright", 2),
            ("kitchen", 2),
        ] {
            assert_eq!(rank(query), Some(expected), "{query}");
        }
    }

    #[test]
    fn every_word_is_needed_in_any_order_and_the_worst_counts() {
        assert_eq!(rank("theme colour"), Some(0));
        assert_eq!(rank("app theme"), Some(1));
        assert_eq!(rank("dark theme"), Some(2));
        assert_eq!(rank("theme nothing"), None);
        assert_eq!(rank(" "), Some(0), "an empty search finds all");
    }

    #[test]
    fn only_the_start_of_a_word_is_found() {
        assert_eq!(rank("ark"), None);
        assert_eq!(rank("dar"), Some(2));
    }

    #[test]
    fn words_split_at_signs_and_capitals() {
        assert_eq!(words("theme_mode"), ["theme", "mode"]);
        assert_eq!(words("themeMode"), ["theme", "mode"]);
        assert_eq!(words("a-b.c  D"), ["a", "b", "c", "d"]);
        assert_eq!(words("RGB value"), ["rgb", "value"]);
        assert_eq!(words("Élève"), ["eleve"]);
        assert_eq!(words("設定 Größe"), ["設定", "große"]);
        assert!(words(" _ ").is_empty());
    }

    #[test]
    fn a_word_in_mixed_case_is_found_whole_and_by_its_parts() {
        let found = |query, text| Query::new(query).matches([text]);
        for query in ["github", "git", "hub", "GitHub"] {
            assert!(found(query, "A GitHub token"), "{query}");
        }
        for query in ["theme", "mode", "thememode"] {
            assert!(found(query, "themeMode"), "{query}");
        }
        assert!(found("wifi", "WiFi"));
        assert!(found("openrgb", "(OpenRGB)"));
        assert!(!found("atoken", "A token"), "only capitals are joined");
        let item = Item {
            title: "GitHub".to_owned(),
            ..item()
        };
        assert_eq!(Query::new("github").rank(&[], None, &item, &[]), Some(0));
    }

    #[test]
    fn words_can_be_spread_over_texts() {
        let query = Query::new("tok look");
        assert!(query.matches(["Token", "Look"]));
        assert!(!query.matches(["Token"]));
    }
}
