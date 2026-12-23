//! Which settings are on the page: those that fit the search and the switches. Plain data, without GPUI's types.

use std::rc::Rc;

use beals_config::KeyPath;

use super::search::Query;
use super::{Group, Item, Section};

/// All of its parts have to fit.
pub(super) struct Filter<'a> {
    pub query: &'a Query,
    /// Whether advanced settings are shown. A search finds them in any case.
    pub advanced: bool,
    /// Which settings count as changed, to show only those.
    pub changed: Option<&'a dyn Fn(&KeyPath) -> bool>,
    /// What the items of a list are called.
    pub entries: &'a dyn Fn(&Item) -> Vec<String>,
}

impl Filter<'_> {
    fn rank(&self, titles: &[&str], group: Option<&str>, item: &Item) -> Option<u8> {
        let shown = self.advanced || !self.query.is_empty() || !item.hints.advanced;
        let changed = self.changed.is_none_or(|changed| changed(&item.path));
        if !shown || !changed {
            return None;
        }
        if self.query.is_empty() {
            return Some(0);
        }
        self.query.rank(titles, group, item, &(self.entries)(item))
    }
}

/// What is left of the sections. One goes when nothing in it or inside it is left, and `has_rows` says that the app
/// added nothing to it that is.
pub(super) fn visible(
    sections: &[Section],
    filter: &Filter,
    has_rows: &dyn Fn(&Section) -> bool,
) -> Vec<Section> {
    inside(sections, &mut Vec::new(), filter, has_rows)
}

fn inside<'a>(
    sections: &'a [Section],
    titles: &mut Vec<&'a str>,
    filter: &Filter,
    has_rows: &dyn Fn(&Section) -> bool,
) -> Vec<Section> {
    let mut left = Vec::new();
    for section in sections {
        titles.push(&section.title);
        let groups = section.groups.iter().map(|group| {
            let items = group.items.iter();
            let items = items.filter(|item| filter.rank(titles, group.title, item).is_some());
            Group {
                title: group.title,
                items: items.cloned().collect(),
            }
        });
        let groups: Vec<Group> = groups.filter(|group| !group.items.is_empty()).collect();
        let sections = inside(&section.sections, titles, filter, has_rows);
        titles.pop();
        let hidden = section.advanced && !filter.advanced && filter.query.is_empty();
        let rows = !hidden && filter.changed.is_none() && has_rows(section);
        if !groups.is_empty() || !sections.is_empty() || rows {
            left.push(Section {
                id: section.id.clone(),
                path: section.path.clone(),
                title: section.title.clone(),
                doc: section.doc.clone(),
                icon: section.icon,
                advanced: section.advanced,
                groups,
                sections,
            });
        }
    }
    left
}

/// A setting that was found, and the titles of the sections it is in.
pub(super) struct Found {
    pub titles: Vec<String>,
    pub item: Rc<Item>,
}

/// The settings in one list, the best first, and otherwise in the tree's order.
pub(super) fn results(sections: &[Section], filter: &Filter) -> Vec<Found> {
    let mut found = Vec::new();
    collect(sections, &mut Vec::new(), filter, &mut found);
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, found)| found).collect()
}

fn collect<'a>(
    sections: &'a [Section],
    titles: &mut Vec<&'a str>,
    filter: &Filter,
    found: &mut Vec<(u8, Found)>,
) {
    for section in sections {
        titles.push(&section.title);
        for group in &section.groups {
            for item in &group.items {
                if let Some(rank) = filter.rank(titles, group.title, item) {
                    let titles = titles.iter().map(|&title| title.to_owned()).collect();
                    let item = item.clone();
                    found.push((rank, Found { titles, item }));
                }
            }
        }
        collect(&section.sections, titles, filter, found);
        titles.pop();
    }
}

#[cfg(test)]
mod tests {
    use beals_config::{FileType, KeyPath};

    use super::{Filter, results, visible};
    use crate::settings::search::Query;
    use crate::settings::{Section, Tree};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Deep {
        size: i64,
        /// How wide the size is.
        width: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Look {
        deep: Deep,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Settings {
        start: bool,
        #[file(advanced)]
        trace: bool,
        look: Look,
        #[file(advanced)]
        expert: Deep,
    }

    struct Case {
        query: &'static str,
        advanced: bool,
        changed: Option<&'static [&'static str]>,
    }

    impl Case {
        fn run<R>(&self, run: impl Fn(&[Section], &Filter) -> R) -> R {
            let query = Query::new(self.query);
            let changed = |path: &KeyPath| {
                let changed = self.changed.unwrap_or_default();
                changed.contains(&path.to_string().as_str())
            };
            let filter = Filter {
                query: &query,
                advanced: self.advanced,
                changed: self.changed.map(|_| &changed as _),
                entries: &|_| Vec::new(),
            };
            run(&Tree::new(&Settings::shape()).sections, &filter)
        }

        fn visible(&self) -> Vec<String> {
            self.run(|sections, filter| {
                let sections = visible(sections, filter, &|_| false);
                let tree = Tree { sections };
                tree.items()
                    .map(|(_, item)| item.path.to_string())
                    .collect()
            })
        }

        fn results(&self) -> Vec<String> {
            self.run(|sections, filter| {
                let results = results(sections, filter).into_iter();
                results
                    .map(|found| format!("{} {}", found.titles.join("/"), found.item.path))
                    .collect()
            })
        }
    }

    const ALL: Case = Case {
        query: "",
        advanced: true,
        changed: None,
    };

    #[test]
    fn each_filter_and_two_together() {
        let basic = Case {
            advanced: false,
            ..ALL
        };
        assert_eq!(
            basic.visible(),
            ["start", "look.deep.size", "look.deep.width"]
        );
        assert_eq!(ALL.visible().len(), 6);
        let changed = Some(["trace", "look.deep.size"].as_slice());
        let only_changed = Case { changed, ..ALL };
        assert_eq!(only_changed.visible(), ["trace", "look.deep.size"]);
        let both = Case {
            advanced: false,
            ..only_changed
        };
        assert_eq!(both.visible(), ["look.deep.size"]);
        let searched = Case {
            query: "trace",
            ..both
        };
        assert_eq!(
            searched.visible(),
            ["trace"],
            "a search finds advanced ones"
        );
    }

    #[test]
    fn a_section_stays_for_what_is_inside_it() {
        let case = Case {
            query: "look width",
            ..ALL
        };
        case.run(|sections, filter| {
            let sections = visible(sections, filter, &|_| false);
            assert_eq!(sections.len(), 1);
            assert_eq!((&*sections[0].id, sections[0].groups.len()), ("look", 0));
            assert_eq!(sections[0].sections[0].id, "look.deep");
        });
    }

    #[test]
    fn an_apps_rows_keep_their_section() {
        let kept = |advanced, changed| {
            let case = Case {
                advanced,
                changed,
                ..ALL
            };
            case.run(|sections, filter| {
                let sections = visible(sections, filter, &|section| section.id == "expert");
                sections.iter().any(|section| section.id == "expert")
            })
        };
        assert!(kept(true, None));
        assert!(!kept(false, None), "it is an advanced section");
        assert!(!kept(true, Some(&[])), "a row has no default");
    }

    #[test]
    fn the_best_results_are_first() {
        let case = Case {
            query: "size",
            ..ALL
        };
        let expected = [
            "Look/Deep look.deep.size",
            "Expert expert.size",
            "Look/Deep look.deep.width",
            "Expert expert.width",
        ];
        assert_eq!(case.results(), expected);
    }
}
