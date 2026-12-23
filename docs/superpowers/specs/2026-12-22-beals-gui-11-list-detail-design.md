# beals-gui slice 11: lists with a detail pane

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-11-list-detail-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md). Needs slices 6 and 7.

## Intent

Profiles, devices, rules: repeated items, edited in a list with the chosen one's settings beside it, generated like everything else.

## What it draws

It is a control (`items`), chosen by the shape, so it works in every layout and can be extended or replaced like any other:

| Shape | Items |
|---|---|
| `List` of tables, with or without `id_key` | each entry |
| `List` of tagged tables (`kind_key`) | each entry; Add asks for the kind |
| `Map` of tables | each key; Add asks for the key |
| `Map` of plain values | rows of key and control, without a detail pane |
| a `Tagged` field on its own | no list: a dropdown for the kind, its fields below |

- **Wide** (640 px or more): the list at the left, the detail at the right. **Narrow:** the list, then the detail with a back button.
- The detail is the item's own `Tree` (`Controls::tree_at`) drawn with the same rows, groups and subsections as headings. So checks, errors, reset, hints and controls by path (`profiles.*.name`) are the same.
- A list inside an item opens in place of the detail, with the way back above it, never as a third column.
- A section whose only item is such a list gives it the whole page.

## What an item is called

`item_title = "name"` on the list's or map's field in the derive: a new hint, `Hints::item_title` (schema `x-item-title`). Without it: a field `name`, `title` or `label` that holds a text, then the id, then the map's key,
then the kind with its number ("Volume 2"). An empty title shows as the id or number, in the muted colour.

## Changing the list

Each writes the whole list or map with `Form::set`, so there is one path for checks, unsaved changes and saving.

| | How |
|---|---|
| Add | the item type's defaults (`default_value`), with required fields filled: the id made up and free (`profile-2`), a text empty, a number the nearest to 0 in its range, the first choice. What isn't valid yet shows as a problem in the open detail, and blocks saving. |
| Duplicate | a copy after it, with a free id or key |
| Remove | at once, with "Removed X. Undo" in the list until the next change there. No question asked: nothing is saved yet in `Draft` mode, and Undo covers `Each`. |
| Move | up and down buttons and Alt+Up / Alt+Down, for lists; a map has no order |
| Change the kind | keeps the fields both kinds have with the same shape |
| Change an id or key | by the id's own field, or for a map by a field "Name" on top of the detail; one that is taken or that `KeyRule` refuses is a problem there, and nothing is written |

What the shape forbids isn't offered: a `fixed` list has no Add, Duplicate, Remove; a map with `exactly_one` neither; a map with `all_keys` offers the keys that aren't there yet. A list with **`shipped`** items: `beals-config` reads a
missing one as "as shipped", so removing one is called Reset and brings the shipped item back.
The app can say no too: `Controls::list(path, ListOptions { add, remove, reorder, title })`, each `true` at first, `title` a function for an item's title.

**Another field that names an item by its id** ("active profile") isn't known to the shape. Renaming or removing doesn't change it, and an app that has one checks it in its type, so it shows as a problem. The follow-ups note it.

## What the shapes can't say (the brief asked)

The item's title (added here as a hint), whether adding and removing is allowed (an option), and which fields refer to an id (left out). Everything else is there.

## Search and filters

Search looks into items: by the settings' titles once ("Volume" finds the list), and by each item's title. A result opens the item. "Only changed" treats a list as one setting; for a map with
`missing_is_default` an entry with every default counts as not there, and for `shipped` items one equal to its shipped value counts as unchanged.

Selected items are kept by id or key, else by index, so that a reload doesn't switch to another one. If the selected one is gone, the next one is selected.
