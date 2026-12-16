# beals-config regex research (as of 2026-12-15)
[V] = checked on crates.io, GitHub or docs. [I] = inferred.

## A. Runtime engines
- **regex** 1.13.2 (2026-11-19): reference engine, linear time, Unicode `\d \w \b \p{}`. [V]
- **regex-lite** 0.1.9 (2026-11-19): same syntax, but `\d \w \s \b` are ASCII-only, no `\p{}`, ASCII-only case folding, no class set ops. About 94KB vs 565KB binary growth (regex 1.9, `std` only) and about half the compile time. [V]
- **fancy-regex** 0.21.0 (2026-12-03): wraps regex, adds backrefs and lookaround. Still Rust-flavored, not ECMA. [I]
- **regress** 0.12.0 (2026-08-23, edition 2024): backtracking engine targeting ECMAScript (ES2018 plus `v` flag), lookaround, backrefs, `u` flag, few deps. Fewer guarantees than regex, so no linear-time bound. [V]
- onig/pcre2: C bindings, not ECMA, awkward on Windows. [I]

**Pick A: regress.** The pattern is exported verbatim to an ECMA consumer, so an ECMA engine is the only way runtime and schema agree. Use `regex` if you prefer Rust semantics, `regex-lite` if size matters. [I]

## B. Compile-time options
- **proc-macro-regex** 1.1.0 (2022-06): DFA as a fn, pins syn 1 and regex-syntax 0.6, abandoned. [V]
- **ctreg** 1.0.3 (2025-02): compile-time syntax check, but still depends on regex-automata at runtime. [V]
- **lazy-regex** 3.6.2 (2026-10): proc-macros use syn 3 and check with `regex`. They emit a hard-coded `lazy_regex::Lazy` path, so the user crate needs lazy-regex directly. Rust dialect only. [V]
- **regex-automata** dense DFA: serialize at expansion, `DFA::from_bytes` at runtime with only `dfa-search` (no regex crate). Needs alignment and endianness care, Unicode tables get big, Rust dialect only. Feasible inside a derive but bespoke. [V for API, I for effort]

**Pick B:** validate at expansion only. The derive parses with regress and emits `syn::Error` at the literal's span. garde does the same with `regex::Regex::new` ("invalid regex: .."). [V]

## C. Dialect
JSON Schema 2020-12: patterns SHOULD be ECMA-262, built with the `u` flag, never implicitly anchored. Authors are advised to stick to literals, classes, `* + ?`, `{x,y}`, `^ $`, groups and `|`. [V] Differences:
- `\d \w \b`: Unicode in Rust regex, ASCII in ECMA. [V for the regex-lite side, I for ECMA]
- Rust-only: `[[:alpha:]]` (silently a different class in ECMA), `\A \z`, inline `(?i)`/`(?x)`, `[a&&b]`, `(?P<n>`. [I]
- ECMA-only: lookaround, backrefs (Rust rejects them). [I]
- `\p{Greek}` is Rust; ECMA needs `\p{Script=Greek}`. [I]
- `.` also excludes \r, \u2028, \u2029 in ECMA. [I]
- ECMA `u` mode rejects identity escapes like `\#`; Rust allows them. [I]
- `^#[0-9a-fA-F]{6}$` means the same in both.

regress is the ECMA checker (`Regex::with_flags(p, "u")`; exact API [I]). With regress at runtime there is no cross-dialect gap. If you use regex instead, parse with both and fail on either.

## D. Cargo mechanics
- A proc-macro cannot enable a feature. Cargo resolves features from manifests (union across the graph) before rustc runs the macro. [V for unification, I for the conclusion]
- **garde**: `regex = ["dep:regex","dep:once_cell","garde_derive?/regex"]`, `pattern` is an alias. With it off, the derive emits compile_error at the span: "regex feature must be enabled to use literal patterns". With it on, the derive checks at expansion and emits a static lazy matcher. [V]
- **validator**: no literal. `regex(path = *RE)` takes the user's own static, so the derive never touches a regex crate. [V]
- **schemars**: `regex(pattern=..)`/`pattern(..)` only sets JSON Schema `pattern`; no engine. [V]

## Recommendation
Feature `pattern` on beals-config (default off), forwarded as `beals-config-derive?/pattern`, with an optional regress dep. Without the feature, the derive emits a garde-style compile_error naming the feature. The derive validates at expansion with regress. It emits a lazily compiled `regress::Regex` (re-exported from beals-config's private module) plus the verbatim string for the schema. Auto-enable is impossible; if the manual step annoys you, make regress an unconditional dep (it is small). Skip bespoke DFA codegen for now.

Not checked: regress binary size and compile time, exact regress API, and the ECMA-vs-Rust edge cases (inferred, not run).
