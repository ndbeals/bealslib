# Second architecture review: session follow-ups

The 12 candidates and 35 bugs of the [second architecture review](2026-12-24-architecture-review-2.md) are worked in, bug 21 only in part. What each
crate left open is in its own follow-ups file (`2026-12-15-beals-{telemetry,ipc,instance-daemon}-followups.md`,
`2026-12-23-beals-widgets-followups.md`). This file is about what the session didn't check or cut short.

## To do

- [ ] **Run `mise run test`, `lint`, `build` and the doc tests once on the merged state, before a release.** The full test run was started twice and
  stopped both times, so it never finished. After the rebase onto v0.4.2 only `beals-ipc` and `beals-daemon` were linted and tested (241 pass).
  `beals-telemetry`, `beals-widgets` and `beals-gui` last passed on their own branches. Lint and the feature checks were clean on the
  state before that rebase.
- [ ] **Run `mise run vm test suite` again.** The one run (1534 of 1535 passed) was before the rebase and the last changes to the server. It can't
  build the GPUI crates, so the widgets' changes never ran on Windows: CI does that after a push.
- [ ] **Three sentences in `beals-ipc` are wrong** about a line over 1 MiB that gets past the client's check. Written in `54c2cbd` (its hash before
  the merge) without a test. The server answers with a null id, and by its code jsonrpsee's client then ends the connection
  (`process_single_response` gives `InvalidRequestId`), so all calls on it fail:
  - `src/rpc/client.rs`, `MembersFn`: "the server then refuses it";
  - `src/rpc/client.rs`, `check_size`: "the caller would wait in vain";
  - `README.md`, on members of notifications: "and it is not received".

  Try it in a test first. The behaviour itself is as before v0.4.2 for our client.
- [ ] **Bug 21 for subscriptions.** One that panics or returns before `accept` or `reject` answers nothing and keeps its slot. It is in jsonrpsee-core
  0.26.2, and only documented here.

## Not checked

- **Why Windows doesn't notice a client that leaves with an unread answer** and over 1 MiB of lines waiting. That a waiting write doesn't fail there is
  the likely reason, not a proven one, though the test's comment, the commit and the follow-ups say it as a fact. The test skips that case on
  Windows, and that it is noticed there once a call ends was not tried.
- **Code that no second model reviewed:** the merge of the reading ahead with the answer to long lines (`connection` and `answer` in
  `rpc/server.rs`), the last three commits of telemetry and of the daemon, and the last five of the widgets.
- **A line over 1 MiB that waits for a call slot** has no test of its own: the two changes were only tested apart.
- **That every `repro_*` test was taken over** is what the writers reported. Nobody compared the lists. The branch `review-repro` is deleted; its
  end was `49a16a1`, which git keeps for some weeks.
- **In a real window** only these were tried: a held Enter in a select and in a dialog, and Tab closing the select. The gallery's pictures are the same as
  before, so they don't show the changed looks.
- **macOS, a real collector, and the apps built against this.** Their code was only searched.

## Shortcuts

- **`gave_up` in `link/drive.rs` stays set for the whole connection,** also when the change has ended since. A missing pong is then told as `Lost`
  first and `NotAnswering` a second or more later. Counting the calls would be exact, and was taken out as too much code for that.
- **`press.rs` sends an Enter or Space again** when an earlier press may still be held, so an interceptor that lets the key through sees it twice. GPUI
  doesn't tell an interceptor whether a key is a repeat.
- **`graphify update .` was not run** after the changes.
