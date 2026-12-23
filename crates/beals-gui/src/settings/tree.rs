//! Which settings there are, from a config type's shape. Plain data, without GPUI's types.

use std::rc::Rc;

use beals_config::{Field, Hints, KeyPath, Presence, Seg, Shape, TableShape};

use super::values::resolved;

/// The settings of a shape: sections, with subsections, groups and items.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub sections: Vec<Section>,
}

/// A table, or a group in the root.
#[derive(Clone, Debug)]
pub struct Section {
    /// Stable: the path as text, `group:<name>` for a group in the root, or `group:` for "General" (the root may
    /// have a table `general`).
    pub id: String,
    pub path: KeyPath,
    pub title: String,
    pub doc: String,
    pub icon: Option<&'static str>,
    pub advanced: bool,
    pub groups: Vec<Group>,
    pub sections: Vec<Section>,
}

/// Items under one heading, or under none.
#[derive(Clone, Debug)]
pub struct Group {
    pub title: Option<&'static str>,
    pub items: Vec<Rc<Item>>,
}

/// One setting.
#[derive(Clone, Debug)]
pub struct Item {
    pub path: KeyPath,
    pub title: String,
    pub doc: String,
    pub icon: Option<&'static str>,
    /// Never [`Shape::Named`].
    pub shape: Shape,
    /// The name of the [`Shape::Named`] it was.
    pub type_name: Option<&'static str>,
    pub presence: Presence,
    pub custom: Option<&'static str>,
    pub hints: Hints,
}

/// What the app changes from outside the struct.
#[allow(
    clippy::type_complexity,
    reason = "each closure is explained by its field"
)]
#[derive(Default)]
pub struct TreeOptions<'a> {
    /// Tables to keep as one item, by path and type name.
    pub whole: Option<&'a dyn Fn(&KeyPath, Option<&'static str>) -> bool>,
    pub hints: Option<&'a dyn Fn(&KeyPath, &mut Hints)>,
    /// Sections to keep without a setting to show, by [`Section::id`]: a table with only secrets, or "General".
    pub keep: Option<&'a dyn Fn(&str) -> bool>,
}

impl Tree {
    /// The settings of a whole config type.
    #[must_use]
    pub fn new(shape: &Shape) -> Tree {
        Tree::with(shape, &KeyPath::default(), &TreeOptions::default())
    }

    /// `shape` is a table (or a named or tagged one's variant table), `prefix` the path all paths in the tree start
    /// with. Anything else gives an empty tree.
    #[must_use]
    pub fn with(shape: &Shape, prefix: &KeyPath, options: &TreeOptions) -> Tree {
        let Shape::Table(table) = resolved(shape).0 else {
            return Tree::default();
        };
        let mut builder = Builder {
            options,
            open: names(shape),
        };
        let mut general = Vec::new();
        let mut sections: Vec<Section> = Vec::new();
        for (index, field) in table.fields.iter().enumerate() {
            match builder.part(field, prefix, false) {
                None => {}
                Some(Part::Section(section)) => sections.push(section),
                Some(Part::Item(item)) => match table.group(index) {
                    None => general.push(item),
                    Some(group) => {
                        let id = format!("group:{group}");
                        match sections.iter_mut().find(|section| section.id == id) {
                            Some(section) => add(&mut section.groups, None, item),
                            None => {
                                let mut section = root_section(id, group, prefix);
                                add(&mut section.groups, None, item);
                                sections.push(section);
                            }
                        }
                    }
                },
            }
        }
        if !general.is_empty() || options.keep.is_some_and(|keep| keep("group:")) {
            let mut section = root_section("group:".to_owned(), "General", prefix);
            for item in general {
                add(&mut section.groups, None, item);
            }
            sections.insert(0, section);
        }
        Tree { sections }
    }

    /// Every item with its section, depth first: a section's groups, then its subsections.
    pub fn items(&self) -> impl Iterator<Item = (&Section, &Rc<Item>)> {
        let mut stack: Vec<&Section> = self.sections.iter().rev().collect();
        let sections = std::iter::from_fn(move || {
            let section = stack.pop()?;
            stack.extend(section.sections.iter().rev());
            Some(section)
        });
        sections.flat_map(|section| {
            let items = section.groups.iter().flat_map(|group| &group.items);
            items.map(move |item| (section, item))
        })
    }
}

/// A named shape: its name and function together tell one type from another.
type Named = (&'static str, fn() -> Shape);

/// What a field is in a tree.
enum Part {
    Item(Rc<Item>),
    Section(Section),
}

struct Builder<'a> {
    options: &'a TreeOptions<'a>,
    /// The named types around the field at hand. One of them again would never end.
    open: Vec<Named>,
}

impl Builder<'_> {
    /// `None` if there is nothing to show. `advanced` is that of the section around it.
    fn part(&mut self, field: &Field, prefix: &KeyPath, advanced: bool) -> Option<Part> {
        let mut path = prefix.clone();
        path.0.push(Seg::Key(field.name.to_owned()));
        let mut hints = field.labels.hints.clone();
        if let Some(change) = self.options.hints {
            change(&path, &mut hints);
        }
        if hints.hidden {
            return None;
        }
        hints.advanced |= advanced;

        let (shape, type_name) = resolved(&field.shape);
        let table = match &shape {
            Shape::Table(table) => Some(table),
            _ => None,
        };
        let labels = &field.labels;
        let own = table.map(|table| &table.labels);
        let title = labels.title.as_ref().or_else(|| own?.title.as_ref());
        let title = title.cloned().unwrap_or_else(|| words(field.name));
        let doc = match table {
            Some(table) if field.doc.is_empty() => table.doc.clone(),
            _ => field.doc.clone(),
        };
        let icon = labels.icon.or_else(|| own?.icon);
        let custom = labels.custom.or_else(|| own?.custom);

        if let Some(table) = table
            && custom.is_none()
        {
            let names = names(&field.shape);
            let is_open = names.iter().any(|&(name, make)| {
                let mut open = self.open.iter();
                open.any(|&(other, with)| name == other && std::ptr::fn_addr_eq(make, with))
            });
            let whole = self.options.whole;
            if !is_open && !whole.is_some_and(|whole| whole(&path, type_name)) {
                let depth = self.open.len();
                self.open.extend(names);
                let section = Section {
                    id: path.to_string(),
                    path,
                    title,
                    doc,
                    icon,
                    advanced: hints.advanced,
                    groups: Vec::new(),
                    sections: Vec::new(),
                };
                let section = self.fill(table, section);
                self.open.truncate(depth);
                return section.map(Part::Section);
            }
        }

        if !matches!(shape, Shape::Int(_) | Shape::Float(_)) {
            hints.unit = None;
            hints.step = None;
        }
        Some(Part::Item(Rc::new(Item {
            path,
            title,
            doc,
            icon,
            shape,
            type_name,
            presence: field.presence.clone(),
            custom,
            hints,
        })))
    }

    /// Puts a table's fields in its section. `None` if none of them shows and it isn't one to keep.
    fn fill(&mut self, table: &TableShape, mut section: Section) -> Option<Section> {
        for (index, field) in table.fields.iter().enumerate() {
            match self.part(field, &section.path, section.advanced) {
                None => {}
                Some(Part::Section(inner)) => section.sections.push(inner),
                // Only the fields before the first group have none, so the untitled items come first.
                Some(Part::Item(item)) => add(&mut section.groups, table.group(index), item),
            }
        }
        let is_empty = section.groups.is_empty() && section.sections.is_empty();
        let keep = self.options.keep.is_some_and(|keep| keep(&section.id));
        (!is_empty || keep).then_some(section)
    }
}

/// Puts `item` under the heading `title`, a new one after the others.
fn add(groups: &mut Vec<Group>, title: Option<&'static str>, item: Rc<Item>) {
    match groups.iter_mut().find(|group| group.title == title) {
        Some(group) => group.items.push(item),
        None => groups.push(Group {
            title,
            items: vec![item],
        }),
    }
}

/// A section for items right in the root.
fn root_section(id: String, title: &str, path: &KeyPath) -> Section {
    Section {
        id,
        path: path.clone(),
        title: title.to_owned(),
        doc: String::new(),
        icon: None,
        advanced: false,
        groups: Vec::new(),
        sections: Vec::new(),
    }
}

/// Every name the shape has.
fn names(shape: &Shape) -> Vec<Named> {
    let mut names = Vec::new();
    let mut shape = shape.clone();
    while let Shape::Named(name, make) = shape {
        names.push((name, make));
        shape = make();
    }
    names
}

/// `theme_mode` or `theme-mode` as "Theme mode", for a field without a title.
pub(super) fn words(name: &str) -> String {
    let mut words = name.replace(['_', '-'], " ");
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    words
}

#[cfg(test)]
mod tests {
    use beals_config::{
        Field, FileType, Hints, KeyPath, Labels, Layout, Presence, Seg, Shape, TableShape,
    };

    use super::{Section, Tree, TreeOptions, words};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Server {
        port: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Font {
        size: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Look {
        colour: String,
        #[file(group = "Size")]
        width: i64,
        fonts: Font,
        height: i64,
        #[file(group = "Text")]
        bold: bool,
        #[file(group = "Size")]
        gap: i64,
    }

    /// The tree as lines, indented by depth.
    fn outline(tree: &Tree) -> Vec<String> {
        fn mark(advanced: bool) -> &'static str {
            if advanced { " (advanced)" } else { "" }
        }
        fn walk(lines: &mut Vec<String>, section: &Section, pad: &str) {
            let Section { title, id, .. } = section;
            lines.push(format!("{pad}{title} [{id}]{}", mark(section.advanced)));
            for group in &section.groups {
                if let Some(title) = group.title {
                    lines.push(format!("{pad}  -- {title}"));
                }
                for item in &group.items {
                    lines.push(format!("{pad}  {}{}", item.path, mark(item.hints.advanced)));
                }
            }
            for inner in &section.sections {
                walk(lines, inner, &format!("{pad}  "));
            }
        }
        let mut lines = Vec::new();
        for section in &tree.sections {
            walk(&mut lines, section, "");
        }
        lines
    }

    #[test]
    fn sections_and_groups_are_in_field_order() {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            name: String,
            general: Server,
            #[file(group = "Timing")]
            delay: i64,
            look: Look,
            #[file(group = "Files")]
            folder: String,
            #[file(group = "Timing")]
            repeat: i64,
        }
        let tree = Tree::new(&App::shape());
        assert_eq!(
            outline(&tree),
            [
                "General [group:]",
                "  name",
                "General [general]",
                "  general.port",
                "Timing [group:Timing]",
                "  delay",
                "  repeat",
                "Look [look]",
                "  look.colour",
                "  -- Size",
                "  look.width",
                "  look.height",
                "  look.gap",
                "  -- Text",
                "  look.bold",
                "  Fonts [look.fonts]",
                "    look.fonts.size",
                "Files [group:Files]",
                "  folder",
            ]
        );
        let items = tree
            .items()
            .map(|(section, item)| format!("{} {}", section.id, item.path));
        assert_eq!(
            items.collect::<Vec<_>>(),
            [
                "group: name",
                "general general.port",
                "group:Timing delay",
                "group:Timing repeat",
                "look look.colour",
                "look look.width",
                "look look.height",
                "look look.gap",
                "look look.bold",
                "look.fonts look.fonts.size",
                "group:Files folder",
            ]
        );
        assert!(Tree::new(&Shape::Bool).sections.is_empty());
    }

    #[test]
    fn labels_are_the_fields_then_the_types_then_its_name() {
        /// # Type title
        ///
        /// Type doc.
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        #[file(icon = "type-icon")]
        struct Titled {
            x: i64,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Labelled {
            /// Field doc.
            #[file(title = "Field title", icon = "field-icon")]
            own: Titled,
            typed: Titled,
            some_table: Server,
            kept: Titled,
            theme_mode: bool,
        }
        let options = TreeOptions {
            whole: Some(&|path, _| path.to_string() == "kept"),
            ..TreeOptions::default()
        };
        let tree = Tree::with(&Labelled::shape(), &KeyPath::default(), &options);
        let sections = tree.sections.iter();
        let sections = sections.map(|s| (s.title.as_str(), s.doc.as_str(), s.icon));
        assert_eq!(
            sections.collect::<Vec<_>>(),
            [
                ("General", "", None),
                ("Field title", "Field doc.", Some("field-icon")),
                ("Type title", "Type doc.", Some("type-icon")),
                ("Some table", "", None),
            ]
        );
        let items = tree.items().take(2);
        let items = items.map(|(_, i)| (i.title.as_str(), i.doc.as_str(), i.icon));
        assert_eq!(
            items.collect::<Vec<_>>(),
            [
                ("Type title", "Type doc.", Some("type-icon")),
                ("Theme mode", "", None),
            ]
        );
        assert_eq!(words("theme_mode"), "Theme mode");
        assert_eq!(words("theme-mode"), "Theme mode");
    }

    #[test]
    fn advanced_reaches_inside_and_hidden_things_are_gone() {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Expert {
            #[file(hidden)]
            inside: Server,
            deep: Font,
            count: i64,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Secrets {
            #[file(hidden)]
            key: String,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            #[file(advanced)]
            expert: Expert,
            #[file(hidden)]
            gone: Expert,
            empty: Secrets,
            shown: i64,
        }
        assert_eq!(
            outline(&Tree::new(&App::shape())),
            [
                "General [group:]",
                "  shown",
                "Expert [expert] (advanced)",
                "  expert.count (advanced)",
                "  Deep [expert.deep] (advanced)",
                "    expert.deep.size (advanced)",
            ]
        );
    }

    /// A table with a table of its own type in it, which no derived type here can be.
    fn node() -> Shape {
        let child = Field {
            name: "child",
            doc: String::new(),
            shape: Shape::Named("Node", node),
            presence: Presence::Optional,
            labels: Labels::default(),
            layout: Layout::Auto,
        };
        Shape::Table(TableShape {
            fields: vec![child],
            ..TableShape::default()
        })
    }

    #[test]
    fn some_tables_are_one_item() {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        #[file(custom = "picker")]
        struct Picked {
            red: i64,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            #[file(custom = "mine")]
            own: Server,
            typed: Picked,
            asked: Server,
            other: Server,
        }
        let options = TreeOptions {
            whole: Some(&|path, name| path.to_string() == "asked" && name == Some("Server")),
            ..TreeOptions::default()
        };
        let tree = Tree::with(&App::shape(), &KeyPath::default(), &options);
        assert_eq!(
            outline(&tree),
            [
                "General [group:]",
                "  own",
                "  typed",
                "  asked",
                "Other [other]",
                "  other.port",
            ]
        );
        let custom: Vec<_> = tree.items().map(|(_, item)| item.custom).collect();
        assert_eq!(custom, [Some("mine"), Some("picker"), None, None]);

        let tree = Tree::new(&Shape::Named("Node", node));
        assert_eq!(outline(&tree), ["General [group:]", "  child"]);
        let Shape::Table(mut head) = node() else {
            unreachable!()
        };
        head.fields[0].name = "head";
        let tree = Tree::new(&Shape::Table(head));
        assert_eq!(outline(&tree), ["Head [head]", "  head.child"]);
    }

    #[test]
    fn only_numbers_keep_a_unit_and_the_app_changes_hints() {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        enum Mode {
            #[default]
            Fast,
            Slow,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            #[file(unit = "ms", step = 5)]
            delay: i64,
            #[file(unit = "ms", step = 5)]
            mode: Mode,
        }
        let options = TreeOptions {
            hints: Some(&|path: &KeyPath, hints: &mut Hints| {
                hints.advanced = path.to_string() == "delay";
            }),
            ..TreeOptions::default()
        };
        let tree = Tree::with(&App::shape(), &KeyPath::default(), &options);
        let hints = tree.items().map(|(_, item)| &item.hints);
        let hints = hints.map(|h| (h.unit, h.step, h.advanced));
        assert_eq!(
            hints.collect::<Vec<_>>(),
            [(Some("ms"), Some(5.0), true), (None, None, false)]
        );
    }

    #[test]
    fn a_prefix_starts_every_path_and_id() {
        let prefix = KeyPath(vec![Seg::Key("looks".to_owned()), Seg::Index(2)]);
        let tree = Tree::with(&Look::shape(), &prefix, &TreeOptions::default());
        assert_eq!(
            outline(&tree),
            [
                "General [group:]",
                "  looks[2].colour",
                "Size [group:Size]",
                "  looks[2].width",
                "  looks[2].height",
                "  looks[2].gap",
                "Fonts [looks[2].fonts]",
                "  looks[2].fonts.size",
                "Text [group:Text]",
                "  looks[2].bold",
            ]
        );
        assert_eq!(tree.sections[0].path, prefix);
        assert_eq!(tree.sections[1].path, prefix);
    }

    #[test]
    fn an_optional_table_is_a_section_and_a_flattened_one_is_not() {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            #[file(flatten)]
            server: Server,
            spare: Option<Font>,
        }
        assert_eq!(
            outline(&Tree::new(&App::shape())),
            [
                "General [group:]",
                "  port",
                "Spare [spare]",
                "  spare.size",
            ]
        );
    }
}
