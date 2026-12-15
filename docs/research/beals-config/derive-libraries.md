# beals-config-derive: library research (2026-12-15)
[V] = read from crates.io / GitHub API today. [I] = inferred or from memory.

## Key finding
syn 3 is out (3.0.10, 2026-11-09) [V]; syn 2 is at 2.0.119 (2026-07-15) [V]. darling 0.24, structmeta 0.4, attribute-derive 0.11, manyhow 0.14 and schemars_derive 1.2.3 all depend on syn ^3 [V]. deluxe 0.5.0 and proc-macro-error2 2.0.1 stay on syn 2 [V]. Your crate emits a schemars impl but does not link schemars_derive, so a syn split would be harmless [I]; still, one major version is cleaner. syn 3 renames some tree types (Type::BareFn became FnPtr) [V]. MSRV 1.71 [V], far below yours.

## A. Parsing and codegen
- **syn 3.0.10 / quote 1.0.47 / proc-macro2 1.0.107** (2026-11-09 / 2026-07-19) [V]. dtolnay, pushed 2026-12-10 [V]. Full AST. It parses `1..=50` as Expr::Range, doc comments as Meta::NameValue, and every node has a Span, so Error::new_spanned points at the attribute [I].
- **venial 0.6.1** (2025-02-01) [V]. Last push 2025-02 [V]. Item-only parser, faster to build, but attributes stay as raw tokens, no Expr parser, and no helper crate works with it. Too weak for your attribute set. Skip.
- **unsynn 0.3.0** (2025-11-17) [V]. Pre-1.0, thin ecosystem, no attribute helpers. Skip.

### Attribute helpers
- **darling 0.24.1** (2026-08-20), MSRV 1.88, syn 3 [V]. Active, 1.3k stars, 322M recent downloads [V]. Derives FromDeriveInput / FromField / FromVariant / FromMeta. It supports rename, default (a path, or a closure since 0.22), skip, flatten, with = fn, multiple, and shape checks for struct and enum variants (`supports`), forward_attrs(doc) for doc comments, and an error accumulator that gives several spanned errors in one pass [V from changelog, rest I]. For `range = 1..=50`, write a small newtype with FromMeta::from_expr that matches Expr::Range, so the error lands on the expression [I]. Gotchas: you model the input as a mirror struct, then convert to your own IR. Unknown-field errors list alternatives (0.21+) [V].
- **structmeta 0.4.0** (2026-07-22), syn 3 [V]. Active (pushed 2026-11-14) [V]. Parse and StructMeta derives; fewer hooks for enum variants, flatten and validation, small community [I].
- **attribute-derive 0.11.0** (2026-09-12), syn 3 [V]. Active but tiny (19 stars) [V]. FromAttr plus manyhow integration. Weaker on variants and flatten [I].
- **deluxe 0.5.0** (2023-03-28), syn 2 only [V]. Last push 2024-06 [V]. Close to darling in features, but stale. Avoid in a foundation crate.
- **bae 0.1.7** (2021-12-05) [V]. Dead, name = literal only. No.

### Error helpers
- **syn::Error alone**: new_spanned plus combine for accumulation, then to_compile_error() [I]. Enough for you, and darling::Error converts to it [I].
- **proc-macro-error2 2.0.1** (2024-09-06), repo archived [V], syn 2. Skip.
- **manyhow 0.14.1** (2026-10-13), syn 3, optional darling_core integration [V]. Maintained but small (17 stars) [V]. Nice-to-have, not needed.

### Picks (A)
- Base: **syn 3 + quote + proc-macro2**. The maintained line, and the one darling and schemars_derive already use.
- Attributes: **darling 0.24.1**. The only helper that covers structs, unit and tagged enums, flatten, defaults, doc forwarding and multi-error accumulation, with active maintenance.
- Errors: **syn::Error / darling::Error accumulator**. Spanned, no extra dependency.

## B. Property testing
- **proptest 1.12.0** (2026-10-10), MSRV 1.88 [V]. Active, 100M recent downloads [V]. Composable strategies (ranges, regex, prop_map, prop_flat_map), shrinking that respects the strategy's constraints, failure persistence files, proptest-derive [I]. Fits config round-trips with range-limited values. Gotcha: heavier compile, persistence files.
- **quickcheck 1.1.0** (2026-02-10) [V]. Low activity (last push 2026-04) [V]. Type-driven, shrinking by type only, so ranged values need newtypes. Less powerful.
- **bolero 0.13.7** (2026-10-03) [V]. Active (pushed 2026-11-10) [V]. One harness for property tests and fuzzing (libfuzzer, AFL, honggfuzz, kani). Fuzz engines are mostly Linux or macOS [I]. Add later for a parser fuzz target, not as the main tool.
- **arbitrary 1.5.0** (2026-10-06) [V], **arbtest 0.3.2** (2024-12-18, quiet since 2025-04) [V]. Byte-driven generation, fast to compile, crude shrinking, no strategy layer [I].

### Pick (B)
**proptest**. It is what the sibling crate already uses, and it has the most expressive generators plus constraint-aware shrinking.

## Not checked
Compile times (not measured), the work to move darling code from syn 2 to syn 3, and bolero's Windows engine support (inferred).
