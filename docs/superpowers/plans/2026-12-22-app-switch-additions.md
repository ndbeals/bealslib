# Five additions an app needs to switch: design and plan

The requirements came from the owner on 2026-12-22, after comparing `../PCPanel-rs` with `v0.1.13`.
Earlier options: [the design](../specs/2026-12-22-app-switch-options-design.md). One commit per feature,
tests first, README and doc comments in the same commit.

## 1. beals-daemon: a wrong path in the variable is an error

- `daemon_exe_from`: not elevated and the variable set and not empty: that path or an error. No sibling, no `PATH`.
- New `ExeError::NotAtVariable { var, path }`, since `NotFound { tried }` can't name the variable. `exe_error` maps it
  to `StartError::Spawn` with kind `NotFound`. An exhaustive `match` on `ExeError` needs the new arm.

## 2. beals-daemon: `until` in `stop_plan!`

- `name (min, until t, after [..])`. `Shape` gets `until: Option<Duration>`, measured from the start of `run`.
- Run time: `max(min, until - elapsed)`. The compile-time check keeps every end within the limit, as for the fixed times.
  `tokio::time::timeout` polls the future before the clock, so a stage with no time left is still polled once.
- Worst end: `max(worst start + min, until)`. When `until` sets the end, the message's chain starts at that stage
  ("hid until 3000 ms -> store"), because what came before it doesn't matter.
- Refused: `until` past the limit or `LOGOFF_LIMIT`; `until` with `rest_of_limit`, in either order.

## 3. beals-telemetry

**Panics.** The SDK (0.33.1) gives `force_flush` a fixed 5 s for spans and logs and no limit for metrics, so the hook
exports on a helper thread and waits for it until `flush_limit`.

- Order: ask the readable log's threads to drain, then logs (the panic's record), spans, the drain's answer, metrics.
- The off-thread log can be drained with its guard kept: the writer that `tracing-appender`'s thread calls is wrapped, and
  a marker sent through the queue is not written but answered. Everything queued before it is then written.
- No recursion: a panic on a helper thread or in the final `flush` is logged and exports nothing. On an SDK export thread
  (telemetry is suppressed there) only the readable log is drained, since that thread can't answer.
- Exporters that stay stuck can't pile up threads: past 16 helpers at once the hook only gets the readable log
  written, which the panicking thread waits for itself. The metrics are written at most every 10 s, by one helper
  at a time.
- `FLUSHED` is untouched, so the final `flush` works as if there had been no panic.

**Withheld messages.** `withhold_panic_messages(f)`: a thread-local flag that a guard restores.

## 4. beals-config: a key that decides what the rest allows

- Pattern: a marker `On<M>`, one generic `impl<M: Model> FileType<On<M>> for Profile`, and a hand-written local file type
  with `Shape::Tagged`. An `AnyModel` marker (every model's keys) reads the rest when `model` is missing or unknown, so
  the other mistakes are still reported.
- Fix found on the way: `file_shape` adds `version` only to a `Shape::Table`. It goes in each variant of a `Tagged` too.
- `MapOptions::all_keys: Option<fn() -> Vec<String>>`. The schema lists each key with the shape `value_for` gives it and
  `additionalProperties: false`; a listed key that `value_for` refuses panics there. `Shape::map_value`, `read_map_with`
  and the derive refuse a key that isn't listed, so the reader can't allow more than the schema. A reader on the bare
  `read_map` doesn't see the options: documented.
- Derive: `#[file(all_keys = path)]`.

## 5. beals-config: shipped list items

- `Shape::List { shipped: Option<fn() -> Vec<Value>> }`. The merge fills the three lists (shipped first), merges by id, and
  leaves out what equals the shipped item. A list that's missing altogether is an empty one.
- Paths in notes stay indexes in the lists that were given, not in the filled ones.
- Refused, with a panic when the shape is first used (merge, patch, schema, `check_field`): no `id_key`, or `fixed`.
- No derive attribute. A derived `Vec` field reads only what the file lists, so the merge leaving out a shipped item would
  delete it from the app's value. The list needs a field kind of its own (`with = ..`), whose `describe` sets `shipped`.

## Finish

Follow-ups, upgrade notes, `mise run lint`, `mise run test` and the path guard once.
