# beals-config: library survey (as of 2026-12-15)

Versions, dates, pushed-dates and stars come from the crates.io and GitHub APIs [V]. Behaviour claims are tagged [V] (read in source, docs or issues) or [I] (inferred or from memory). I ran no code.

## A. Format-preserving TOML

| Crate | Latest (date) | Activity | Fit |
|---|---|---|---|
| toml_edit | 0.25.21 (2026-11-25) | Release every 1-3 weeks | The only mature in-place editor. TOML 1.1 [V] |
| toml_parser | 1.1.7 (2026-11-25) | Same repo | Push parser with **error recovery** and an `ErrorSink` trait [V]. Low level |
| toml | 1.2.3 (2026-11-25) | Same repo | One error with `span()`; spanned read-only `DeTable`/`DeValue` [V]. No editing |
| taplo | 0.14.0 (2025-05-22) | Repo pushed 2026-07, 254 open issues | rowan CST, lossless, many errors. README targets TOML 1.0 [V]. No release in 19 months |
| tombi | not published (placeholders only) [V] | Repo pushed 2026-12-14 | Version "0.0.0-dev", released by git tag [V]. Would be a git dependency with no API stability |
| toml-span | 0.7.2 (2026-10-02) | 9 stars | Spans, `DeserError` collects many errors [V]. Read-only |
| toml-spanner | 1.0.3 (2026-06-17) | 35 stars, one maintainer, heavy `unsafe` | Spans, multi-error with paths, own derive, TOML 1.1 [V]. `Formatting::preserved_from` re-serialises a value in the old document's style [V]; comment retention unverified. Not an in-place editor |
| toml_dom, documented-toml | 0.6.0, 0.4.0 (2026-08/09) | About 100 recent downloads each | New, unproven |

toml_edit, per your questions:
- **Comments.** No comment node. Comments are text inside `Decor` prefix/suffix `RawString`s on keys, values and table headers [V]. A comment above a key is that key's prefix. You must define ownership yourself (for example, a blank line breaks it). Decor splitting was already changed once (#791) [V].
- **Spans.** Only on the immutable `Document<S>`. `into_mut()` calls `despan()` [V]. Parse once for diagnostics, `into_mut()` to edit, and re-parse after edits before reporting positions.
- **Errors.** `Document::parse` keeps one error [V]. For all syntax errors, drive `toml_parser` with your own Vec sink [I: practical].
- **BOM.** Changelog: "Don't fail on UTF-8 BOM"; toml_parser skips it [V]. Whether toml_edit writes it back is unverified. Strip it yourself and re-add on write.
- **CRLF.** #1213 (open): CRLF input with a multi-line string prints back with mixed endings [V]. Edits probably insert "\n" [I]. Detect the newline style on load and test it.
- **Round-trip bug.** #1214 (open): dotted-key and header segments are re-rendered from the first definition, so `a . c` or `"a".c` may change spelling [V].
- **Arrays of tables.** `ArrayOfTables` has push, insert, replace, remove, retain, iter_mut; each table has its own decor [V]. #1083 (open): `Table::position` can detach children from their parent [V].

**Pick: toml_edit, plus toml_parser for the full syntax-error list.** Nothing else maintained edits in place; a rowan tree (taplo) is immutable, so you would hand-roll text edits.

## B. Schema from Rust types

| Crate | Latest | Fit |
|---|---|---|
| schemars | 1.2.3 (2026-10-12) | `///` docs become title/description; `extend` (for `x-group`), `transform`, `example`, `deprecated`, `inline` attributes; `range`/`length`/`pattern` via validator/garde syntax or `#[schemars]` [V]. Serde `default`/`rename`/`flatten`/tagging honoured [V]. Maps as `additionalProperties`, enum variants as `oneOf` with docs [I] |
| facet | 0.46.5 stable; 0.50.0-rc.7 (2026-08-20) | Active but pre-1.0 and churning. `Shape` carries fields, docs, attributes and map/list/option/enum defs [V]. Compile-checked custom attributes via `define_attr_grammar!` [V]. `facet-validate` min/max/length/regex [V]. `facet-diff` is two-way [V]. README says the website text is partly LLM-written and unreliable [V] |
| confique | 0.5.0 (2026-11-22) | Layered loader. Docs feed *template* output; `validate` and defaults [V]. Not a general shape API [I] |
| figment | 0.10.19 (2024-05-17) | No release in 19 months. Layering and error metadata. No schema |
| serde-reflection | 0.7.0 (2026-11-17) | Traces the serde model. No docs, defaults or ranges [I] |
| garde 0.23 / validator 0.21 / serde_valid 3.2 | 2026 | Value validation only, no spans. Useful as the attribute syntax schemars reads |
| documented 0.10.0 | 2026-07 | Doc comments as consts. Redundant with schemars |

Gotcha: schemars describes serde's JSON shape. Expect `$ref`/`$defs`, `Option` as `anyOf`/null and untagged enums, so convert once into your own Shape (keeping `x-*` hints). That pass also gives the map/list/variant identity a structural diff needs.

**Pick: schemars 1.x, converted into your own Shape.** It is stable and documented. Revisit facet at 1.0: it is the stronger model (it can read and write typed values through the shape) but too unstable now.

## C. Diagnostics and did-you-mean

| Crate | Latest | Notes |
|---|---|---|
| strsim | 0.11.1 (2024-04-02) | Tiny, complete, repo pushed 2026-12-13 [V]. Use Jaro-Winkler or Damerau-Levenshtein against the shape's known keys |
| annotate-snippets | 0.12.18 (2026-11-11) | rust-lang, actively released. Renders rustc-style output from plain data. 0.12 reshaped the API [I] |
| codespan-reporting | 0.13.1 (2025-10-22) | Stable, simple, byte-offset spans |
| miette | 7.6.0 (2025-04-27) | Derive-heavy, wants its own `Diagnostic` types; no release in 8 months |
| ariadne | 0.6.0 (2025-10-28) | **GitHub repo archived** [V]. Avoid |
| serde_path_to_error 0.1.20, serde_ignored 0.1.14 | 2025-09 | Path only, no spans. First error only (path_to_error); unknown keys by path (serde_ignored) [I] |

**Lenient multi-error reading with spans.** No serde combination does it. Instead:
1. Parse to `Document<String>` for spans, plus toml_parser for syntax errors.
2. Walk the tree against your Shape. Every node already has a span and key path, so one pass reports all type, range and unknown-key problems.
3. Suggest unknown-key fixes with strsim.
4. Convert to typed values only after the walk, or per field.

That makes serde_path_to_error and serde_ignored unnecessary. If you want a serde-free typed read, toml-spanner's accumulating `Context` [V] works, but it adds a second, unsafe-heavy parser. Decide whether columns count chars or bytes in your own diagnostic struct.

**Pick: strsim + your own Diagnostic struct (byte span, line/col, key path, hint) + annotate-snippets for text.**

## D. Existing TOML diff-patch or three-way merge

I found no structural three-way merge of a GUI draft onto a hand-edited file [V from crates.io search and descriptions].

| Crate | What it does | Why not |
|---|---|---|
| serde-toml-merge 0.3.12 | Merges `toml::Value`s | Two-way; loses comments and order |
| documented-toml 0.4.0 | Format-preserving merge of shipped defaults into a user file, with migrations and a report [V] | Two-way, marker-comment convention. Closest in spirit |
| toml-patch, tomato-toml, toml-merge | CLIs | Not libraries |
| merge3 0.2.1, diffy 0.5.2 | Line-based text merge | Not key-aware |
| json-patch 6.0.0, facet-diff | Value patch / structural diff | Two-way, no comment or format model |
| toml_dom 0.6.0 | Claims transactional edits | New, unproven |

**Verdict: write your own.** Diff base to draft and base to file over Shape-keyed paths, take list and map identity from the Shape, and apply with decor-aware toml_edit edits.

## Not verified
BOM round-trip in toml_edit; CRLF behaviour after the #1219 fix; how easily toml_parser takes a Vec sink; toml-spanner comment retention; schemars enum-variant docs and range output (memory plus attribute list); confique's `META`.
