# Quiet `mise run test`: session follow-ups

What was left on 2026-12-22, after `a65ed2c` made `mise run test` print only failures and summaries.

## Open

- [ ] **`templates/rust` is still noisy**, so the apps that use it are too. The part to copy is `[profile.default]`
  in `.config/nextest.toml`, and `--cargo-quiet` in the template's `test` task.
- [ ] **A failing run may not list every failure:** nextest stops starting tests after the first one. `--no-fail-fast`
  on the two nextest lines in `mise.toml` would list them all. The second line (`beals`) and the doc tests would
  still not run after a failure in the first.

## Not verified

- **The full passing run overlapped another session's merge into `main`** (`8d52753`, `beals try` shelved), so it may
  have tested a mix of old and new code. No full run has finished since.
- **Failure output was only seen in a scratch crate** with the same nextest settings, not through `mise run test`.
- **CI has not run with these settings.** It uses the same task, so its logs get shorter too: they no longer name the
  tests that passed.

## Decided

- The remaining output, about 160 lines, stays: the path-guard test's `ok:` lines, mise's line per `features`
  command and the doc tests' summaries. A wrapper script that hid them was tried and dropped at the owner's word.
