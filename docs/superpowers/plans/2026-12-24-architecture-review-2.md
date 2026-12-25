# Second architecture review: candidates and likely bugs

2026-12-24, on `ae38d5f`. What the [first review](2026-12-24-architecture-review-report.md) left out: `beals-telemetry` (deepest),
`beals-daemon`, `beals-ipc` and the insides of `beals-widgets`, without `pending.rs` and `beals-otlp-file`. **All of it is done now**: see [What was done](#what-was-done). The rest of this file is the
review as it was written before.

- **12 candidates**, seven of them strong. **35 likely bugs**: 32 reproduced, one in part, two only read.
- The pattern is that of the first review: where one rule is written several times, a fix reached some of the copies.
- Each reproduced bug had a failing test (`repro_*`, run on Linux only). The fixes took them over under other names.
- Words: a **module** is anything with an interface; it is **deep** when a lot sits behind a small one. A **seam** is where an interface
  lives. **Locality**: a change or bug is in one place. **Leverage**: many callers gain from it.

**First choice: D1.** One rule was mended in four commits, three reproduced bugs are left in it, and no app uses `Supervisor` yet, so
it is cheapest now. In telemetry, take T1 first.

## What was done

One writer per area, tests first, and a review of each by another model, whose findings were worked in. What the apps will notice is in the
[upgrade notes](2026-12-17-upgrade-notes.md), and what is left open in the crates' `*-followups.md` files.

| | Outcome |
|---|---|
| T1 | `beals-telemetry/src/files/` owns names, clocks, the day change and what is deleted. `max_log_files` isn't used any more. |
| T2 | `delivery::Plan` decides send, leave or delete, and each row of the README's table is a test. `no_delivery.rs` stands in without the feature. |
| T3 | `flush` and the panic hook share one way to wait for the log's lines. The metrics are written beside it, so neither can cost the other. |
| D1 | `beals-daemon/src/holder.rs` knows who holds the lock and whether that one has gone. |
| D2 | The supervisor counts a crash once, pauses between tries and runs on Tokio's clock. `CrashLoop` stays public, on the standard clock. |
| C1 | `rpc/answer.rs` says what a call told about the daemon: given, refused, gone or hung. `compatible_within` asks a daemon with a limit, for `Supervisor` and `Link`. |
| I1 | A server connection is over when its client has gone, whatever its calls do: it reads on while they take every slot. |
| I2 | One sequence for `connect`, `connect_async` and `ask`. |
| W1 | `beals-widgets/src/press.rs` knows whose press a held key is. |
| W2 | `control.rs` is one frame for press, focus and fading. |
| W3 | The popover owns what is open, and Tab closes a select, menu or colour picker. |
| W4 | The picker takes its lit row from `rows.rs`, as the select does. |

Decided on the way:

- **Bug 2:** a token or an endpoint that no request can use costs no batches. White space around them is ignored, the process that sends warns
  once, and the spool keeps the files.
- **Bug 18:** a link doesn't ask the daemon on a second connection whether it hangs. That was built and taken out again: it ran the app's
  whole connect every 10 s during a long call. After a change was given up, a missing pong is `Lost`, and the next attempt tells.
- **Bug 20:** a client may take as long as it likes to read while its connection lives, so one in a debugger isn't cut. Only what is left once the
  connection is over has a limit.
- **Bug 24:** members are counted as they will be written, not with a flat 4 KiB. Notifications keep the 4 KiB.
- **Bug 29:** Tab closes the three widgets, not an app's own `Popover`.

Tests that held a wrong rule in place were changed: `readable_keeps_today_and_14_days` and `how_many_daily_files_are_kept_can_be_chosen`
(bug 3) and one key press in a picker's test (bug 33).

## Candidates

### Telemetry

#### T1. One owner for the log files on disk (strong)

- **Files:** `daily.rs` (`on_new_day`, `prune`, `prune_files`), `run.rs` (`writer_at`, `prune`), `readable.rs` (`open`, 378-419),
  `pipeline.rs` (264-272, `LocalFiles::open`, `daily`)
- **Problem:** "keep so many days" exists three times and means three things. OTLP files go by the day in their exact name, run folders by
  their newest file, and the readable log of `Files::Daily` by `tracing-appender`'s count of files that start with the prefix, by creation time.
  Three places match on `Files` to work out folder, name and clock.
- **Evidence:** bugs 3 and 4. `prune_keeps_14_days_of_this_service_only` guards the OTLP files against what the readable log then does.
  `readable_keeps_today_and_14_days` holds the wrong rule in place: its files are from 2020, and 14 of them stay.
- **Change:** one module knows which files a run writes, what they are called, when a new one starts and which old ones go. The pipeline
  and the readable log ask it for a writer.
- **Gain:** locality for retention; the day change of the readable log gets a clock that tests can set.
- **Tests that stay:** those of `daily.rs` and `run.rs`. `readable_keeps_today_and_14_days` changes.
- **Against:** the smallest fix is to stop using `max_log_files` and prune by name, without a new module. The UTC names of the daily log have
  to stay, or the apps' old files are never deleted.

#### T2. Delivery decides what a run does with the spool (strong)

- **Files:** `pipeline.rs` (258-307, 373-376, `can_send`, `is_https`, `keeps_unsent`, `purge_spool`), `delivery/mod.rs` (`is_nowhere`, `purge`,
  `Sending`), `delivery/install.rs`
- **Problem:** send, leave alone or delete is one decision (the README has a table for it), but `start_with` puts it together from five
  helpers and the order of its lines. The `delivery` feature shows in 17 `cfg`s in `pipeline.rs`. "No data folder" is checked in four
  places and missing in two.
- **Evidence:** `b1e3dd8`, `b54d98d` and `007abf1` each mended one case. Bugs 2 and 5.
- **Change:** delivery gets the options and gives back either sinks and attributes, or nothing, having dealt with the spool. Whether the
  endpoint and the token can be used is settled there too. A build without the feature has the same call with nothing behind it.
- **Gain:** the README's table can be tested without a pipeline, and `start_with` only builds exporters.
- **Tests that stay:** all of `pipeline::tests::delivery`.
- **Against:** the order matters (an unusable log folder must stop the start before anything is made), so the seam needs two steps.

#### T3. One way to drain the log's own thread (worth exploring)

- **Files:** `flush.rs` (`shut_down`, `export`, `start_export`), `readable.rs` (`OffThread`, `Mark`, `Answering`)
- **Problem:** the panic hook waits for the queued lines with a mark and the caller's limit. The final `flush` drops the guard, which gives up
  after about a second whatever its limit is.
- **Evidence:** `698422c`, `5b0691b` and `eb98a01` made the panic's way reliable; the other never got it. Bug 1.
- **Change:** the off-thread writer has one "drain within this time", and both use it. Deadline, order and helper thread are shared as well.
- **Gain:** `Flushed` means what its doc says.
- **Tests that stay:** all of `flush.rs` and `panic.rs`.
- **Against:** the fix may be five lines (wait for the marks, then drop the guards). Sharing more than that has to earn its place.

### Daemon and IPC

#### D1. One owner for "who holds the daemon's lock now" (strong)

- **Files:** `beals-daemon/src/client.rs` (`connect_or_start`, `wait_free`, `stop_daemon`), `supervise.rs` (`ended`, 172-186), `force.rs` (128-168)
- **Problem:** start, stop, force-stop and the supervisor each find out in their own way whether a daemon has gone. None compares the
  holder's PID, though `LockState::Held` has it, so a new daemon is taken for the old one.
- **Evidence:** `63801b2`, `fb0e468`, `792c366` and `dafd7ee` mended it place by place. After a failed kill, `force_stop` looks at the lock; after a
  failed shutdown request, `stop_daemon` doesn't. Bugs 8, 10 and 11. PCPanel-rs's tray has a copy of its own (`may_hold_lock`).
- **Change:** one module knows the lock, who holds it and the deadline. It answers "has that daemon gone?" and "is another one there?".
- **Gain:** three bugs are one fix, and the races can be tested with a lock taken in the test, without a daemon.
- **Tests that stay:** `tests/lifecycle.rs` and the supervisor's.
- **Against:** exit code 3 settles the race in the kernel and has to stay. `7d63017` removed the lock's name from `StartOptions` on purpose,
  as nothing read it; this may need it again.

#### D2. The supervisor owns what counts as a crash, on Tokio's clock (worth exploring)

- **Files:** `supervise.rs` (`CrashLoop`, 141-178), `client.rs` (its `Instant`s)
- **Problem:** `CrashLoop` is tested by itself, and the bugs are in when it is called: twice for one crash, and with no pause between tries.
  Deadlines use the standard clock and sleeps Tokio's, so a test with a paused clock can't show either.
- **Evidence:** bugs 9, 12 and 13. `plan/` uses one clock, and its tests cover time exactly.
- **Change:** a crash is counted once however often the step is called again, tries have a pause, and all of it runs on Tokio's clock.
- **Gain:** the 60 s window and the pauses are tested through the supervisor, in milliseconds.
- **Tests that stay:** all. The one of `CrashLoop` alone is then covered twice.
- **Against:** `CrashLoop` is public and `run_restarting` isn't async, so the standard type stays there. It may be three small fixes.

#### C1. One answer to "what state is the daemon in": gone, hung or refused (strong)

- **Files:** `beals-ipc/src/rpc/daemon.rs` (`closed_by_server`, `shutdown`), `link/call.rs` (81-93), `link/events.rs` (73-98), `link/drive.rs`
  (81-89, 182-193, 304-321, 364), `link/mod.rs` (`check`), `beals-daemon/src/supervise.rs` (`check`, `restart`)
- **Problem:** errors and silence are turned into a reason in three places of `beals-ipc` and once more in `Supervisor`, with four results.
- **Evidence:** `c47bb1a` made a hang-up during shutdown a success for one shape of the error; a connection reset is the same event in another
  and still fails. A hung daemon is `NotAnswering` for `Link`, but `GaveUp` for `Supervisor`, whose `restart` then doesn't stop it.
  Bugs 14, 19, 22 and 23.
- **Change:** one place turns what a call gave, or didn't give in time, into gone, hung, refused or answered. Shutdown, calls, events, the link
  and the supervisor ask it.
- **Gain:** the next odd error is handled once, and one table of tests covers all shapes.
- **Tests that stay:** `link/tests.rs`, the shutdown tests of `RpcDaemon`, the supervisor's.
- **Against:** each copy is short, a tray and a window want different policies, and the crates meet only at the `Daemon` trait, so the
  shared part has to live below both.

#### I1. One end for a server connection (strong)

- **Files:** `beals-ipc/src/rpc/server.rs` (`connection`, `answer`), `link/drive.rs` (20-21), `testing.rs` (`serve_for_test`)
- **Problem:** reading, call slots and writing end by rules of their own. Only the reader notices that a client has left, and it stops
  reading while every slot is taken. The writer is limited only if the shutdown came first. `Link` picks its number of reads from the
  server's 16 slots, which an app can change.
- **Evidence:** bugs 18, 20 and 21. No row of earlier fixes here.
- **Change:** a connection is over when its client has gone, its writer is stuck or the server stops, whatever the slots do.
- **Gain:** `Peer::closed`, the count of connections and the abort of calls hold always. Seven tests that start a server by hand can use the
  helper.
- **Tests that stay:** all of `rpc/server.rs`.
- **Against:** not reading is the simplest back-pressure; reading on means holding at least one line.

#### I2. Connecting is one sequence (worth exploring)

- **Files:** `beals-ipc/src/connect.rs` (`connect`, `connect_by`, `connect_async`, `open`, `open_async`)
- **Problem:** try, check that it really connected, check the owner and name the error: three functions, with different steps left out.
- **Evidence:** `95921f3` and `053ca33` (who serves the endpoint) had to go into two of them. `f16a92a` handles a full queue in one only. Bug 25.
- **Change:** one sequence; blocking and async differ only in how they wait.
- **Gain:** a check for security is added once.
- **Tests that stay:** those of `connect.rs` and `message.rs`.
- **Against:** the steps are functions already, and the missing one is about five lines.

### Widgets

#### W1. Whose press is this Enter? (strong)

- **Files:** `dialog.rs` (225-297, 413-416, 481-508), `select.rs` (965-987), `menu.rs` (768), `picker.rs` (456-473), `key_recorder.rs`
- **Problem:** "a key that went down before this had the focus does nothing here" is written five times in four ways. Lists and pickers import
  it from `dialog.rs`.
- **Evidence:** `51732ed`, `fed8f96` and `140136a` each mended it for one more place. All guard the opening and none the return of the focus:
  that is bug 27, and the known limit that a held Enter opens a list again.
- **Change:** one module per window knows which key is down and what had the focus when it went down. Widgets ask it.
- **Gain:** a new widget gets the rule by asking, and the known limit can go.
- **Tests that stay:** all tests of held keys; they send real key events.
- **Against:** a text field turns Enter into an action that doesn't say it is a repeat, so this needs a look at every key of the window, and has
  to cope with releases that never come (Win+D).

#### W2. One frame for a control: press, focus, fading (strong)

- **Files:** `style.rs` (`FocusRing`, `on_press`), and its callers `button.rs`, `switch.rs`, `checkbox.rs`, `tag.rs`, `select.rs`, `colour_picker.rs`,
  `input.rs`, `slider.rs`, `segmented.rs`
- **Problem:** each control has to do the same four steps itself, and nothing says so when one is missing.
- **Evidence:** a tag never colours its border, a switch's label never handles the press, text fields never ask `is_dimmed`: bugs 30 to 32.
  `f135464`, `22d5748` and `51732ed` mended rings and presses one widget at a time.
- **Change:** one place makes the frame from look and state; a widget puts its content in it.
- **Gain:** one table of tests runs every rule over every control, as was done for pending input.
- **Tests that stay:** `tests/looks/plain.rs`, the tests of presses and of dimming.
- **Against:** the kit's button, switch, checkbox and input take focus and style in different ways. It could end as a list of options.

#### W3. The popover owns what is open (worth exploring)

- **Files:** `popover.rs`, `select.rs` (206-286, 554-575), `menu.rs` (171-216, 478-510), `colour_picker.rs` (254-342, 667-694)
- **Problem:** select, menu and colour picker each keep their own "open" beside the popover's and the kit's, and pass it back and forth.
- **Evidence:** `c95eaf6`, `6e1acf4` and `140136a` mended telling and closing. None says what happens when the focus leaves: bug 29.
- **Change:** the popover owns content whose state is made at opening and dropped at closing.
- **Gain:** closing, leaving and telling follow one rule in four widgets.
- **Tests that stay:** those of `popover.rs`.
- **Against:** these tests already hold the present form together, and the kit's own state stays a second owner.

#### W4. One lit row (speculative)

- **Files:** `rows.rs`, `select.rs` (829-866, 977-996), `menu.rs` (218-282, 752-795), `picker.rs` (349-426)
- **Problem:** `rows.rs` has the pure steps, tested alone; who lights a row, and what Enter takes, is written three times.
- **Evidence:** `6cacc12` gave the select one lit row. The picker came later without it: bug 33.
- **Change:** one module holds the lit row and answers pointer, keys, search and Enter.
- **Gain:** the picker gets the select's rules.
- **Tests that stay:** those of the keys in lists and menus.
- **Against:** a menu's light is a path that opens submenus, so only select and picker are left. Moving the picker onto the select's list
  may be simpler.

## Likely bugs

**Reproduced**: a test in `review-repro` fails because of it. **Read**: only seen in the code. The most serious come first in each crate. The last
line of each names the test and the candidate that would take it in; "small" means a fix of its own.

### beals-telemetry

1. **`flush` says `Flushed` while lines of the log are still waiting.** With `off_thread`, it waits about a second for them, whatever its limit
   is. With a slow writer it returned after 1.0 s of 30, with 194 of 600 lines written; a process that ends then loses the rest.
   *Reproduced:* `repro_flush_gives_up_on_the_log_before_its_limit`. T3.
2. **A token or endpoint that can't be used stops delivery without a word.** A line break at its end is enough (a CI secret, say). Every
   request fails before it is sent, which counts as "no network": no warning, no metric, and the spool grows to its 1 GiB. Then batches are lost.
   *Reproduced:* `repro_token_with_a_newline`, `repro_endpoint_with_a_newline`, `repro_endpoint_that_is_no_url`. T2.
3. **`keep_days` counts files, not days, for the readable log of `Files::Daily`.** The docs say days. Old files stay for as long as there are
   fewer than 15. With 15, a second start on the same day deletes one more than it should, and with `Some(0)` every start deletes today's log, the one of
   a crash included.
   *Reproduced:* `repro_old_readable_files_stay`, `repro_restart_on_the_same_day_drops_a_day`, `repro_restart_with_keep_0_deletes_todays_log`. T1.
4. **The readable log deletes files that aren't its own**, if their names start with its prefix: `Readable::new("app")` deleted
   `app-notes-0.txt`, and would delete `app-traces-…` or `appd.log.…`. alt-tab and PCPanel-rs end the prefix with `.log`, which avoids it.
   *Reproduced:* `repro_prefix_deletes_other_files`. T1.
5. **`mark_notice_seen` writes into the current folder when there is no data folder**, which `Options::data_dir` rules out; `notice_pending`
   looks there. `b54d98d` mended the other functions.
   *Reproduced:* `repro_notice_in_the_current_folder`. T2.
6. **Two batches that the server keeps failing slow down all the others.** Two failures in a row back off even if the round sent others, so the
   wait doubles up to 300 s and stays there. The decision on record is about one such batch.
   *Reproduced:* `repro_two_bad_bodies_slow_the_good_ones` (waits of 1, 2, 4 … 300, 300 s, with five good ones sent each time). Small.
7. **The crate's own warnings are taken if `target_prefix` matches them** (`beals`, or an empty one), though the docs say never. No app has such a
   prefix. *Reproduced:* `repro_own_lines_with_a_prefix_that_matches_them`. Small.

### beals-daemon

8. **`force_stop` says that the daemon didn't exit, after it killed it**, if another one takes the lock within 100 ms, as a tray's `Supervisor` does.
   It fails after 5 s. *Reproduced:* `repro_force_stop_takes_the_next_daemon_for_the_old_one`. D1.
9. **One crash counts several times.** The docs allow dropping `Supervisor::ended` and calling it again. Each call counts the crash, so one crash and
   two clicks end in `GaveUp`. *Reproduced:* `repro_a_dropped_step_counts_one_crash_again`. D2.
10. **The supervisor waits 10 s for a healthy daemon to exit**, if only the connection ended or another client was quicker to start a new one.
    *Reproduced:* `repro_a_healthy_daemon_is_waited_for`. D1.
11. **`stop_daemon` fails if the daemon is already going.** The request meets a closed connection, and nobody looks at the lock. Two stops at once
    are enough; bug 19 is the same event in `beals-ipc`. How often is a guess. *Reproduced* with a made-up daemon:
    `repro_a_stop_that_meets_a_daemon_on_its_way_out`. D1.
12. **Three failed starts take a moment, not a while.** While an update replaces the daemon's file, the supervisor gave up after 156 ms and starts
    nothing until the user asks. *Reproduced:* `repro_failed_starts_have_no_pause`. D2.
13. **With a start timeout of 30 s or more the supervisor never gives up**: the first failure is a minute old at the third. The default is 5 s.
    *Reproduced* for `CrashLoop` alone: `repro_a_long_start_timeout_never_gives_up`. D2.
14. **`Supervisor::stop` can take far longer than "its default limit"**: the shutdown request to a hung daemon isn't limited. In part documented
    in `StopOptions`. *Read.* C1.
15. **A shutdown stage whose value panics as it is dropped at its limit ends the whole plan**, so later stages, such as saving, don't run.
    *Reproduced:* `repro_a_drop_that_panics_ends_the_plan`. Small.
16. **A dropped start leaves a dead process entry on Unix** until the client ends. *Reproduced:* `repro_a_dropped_start_leaves_a_zombie`. Small.
17. **`autostart` on Linux checks the arguments for line breaks, but not the program's path**, which could add a line to the `.desktop` file.
    *Read.* Small.

### beals-ipc

18. **A client that leaves while all its call slots are taken is never noticed.** Its calls, its socket and `Peer::closed` stay as they are until a
    call ends. Through `Link` with a `CHANGE_LIMIT`, 16 stuck changes also leave every later one without an answer, from a daemon that is fine.
    *Reproduced:* `repro_a_client_that_leaves_with_every_slot_taken`, `repro_stuck_changes_make_a_live_daemon_look_hung`. I1.
19. **`RpcDaemon::shutdown` fails with "connection reset"** if the daemon closes before it has read the request. `c47bb1a` chose that only a clean
    hang-up is success; its reason covers this too. *Reproduced:* `repro_shutdown_of_a_daemon_that_is_closing`. C1.
20. **`serve` may never return**, if a client that doesn't read sent a bad line before the shutdown.
    *Reproduced:* `repro_serve_hangs_on_a_client_that_does_not_read` (not within 5 s). I1.
21. **A method that panics answers nothing**, so its caller waits for the client's own limit. The jsonrpsee default of 60 s was read, not timed.
    *Reproduced:* `repro_a_method_that_panics_answers_nothing`. I1.
22. **A renewed subscription has no limit.** If the daemon hangs then, the window shows old state as current.
    *Reproduced:* `repro_a_renewed_subscription_without_an_answer` (nothing told in 80 times the patience). C1.
23. **After a failed attempt a window is never told that the daemon isn't running.** It goes on showing a transport error. Hiding it is meant for a
    failed start only. *Reproduced:* `repro_not_running_after_a_failed_attempt`. C1.
24. **A batch just under 1 MiB, with members, still closes the connection**: the check allows 4 KiB for members, and they are added to every entry.
    No app sends batches. *Reproduced:* `repro_a_batch_with_members_over_the_limit`. Small.
25. **`connect_async` gives an `Io` error, not `Busy`, when the listener's queue is full on Linux.** It takes thousands of waiting connections.
    *Reproduced:* `repro_a_full_queue_is_busy_for_connect_async`. I2.

### beals-widgets

26. **A dialog opened by another one's confirm button doesn't get the keys.** Escape closes the lower one and leaves the upper; Enter would press the
    lower one's confirm again. *Reproduced* with Escape: `repro_a_dialog_opened_by_a_confirm_gets_the_keys`. Small.
27. **An Enter held on after it confirmed the upper dialog confirms the lower one too**, once.
    *Reproduced:* `repro_an_enter_held_past_the_upper_dialog`. W1.
28. **Dialogs on top of each other share one scroll position**: a short one sends a long one below it back to its top.
    *Reproduced:* `repro_a_short_dialog_over_a_scrolled_one`. Small.
29. **Tab leaves an open select or menu open, without the keys.** Escape doesn't close it any more. The kit's select closes.
    *Reproduced:* `repro_tab_leaves_the_list_open`, `repro_tab_leaves_the_menu_open`. W3.
30. **A press on a switch's label leaves the focus where it was** in PCPanel-rs's look, so a field that saves when it is left doesn't.
    *Reproduced:* `repro_a_press_on_a_switchs_label_and_the_focus`. W2.
31. **A clickable tag shows no focus if the theme has focus rings off.** *Reproduced:* `repro_a_focused_tag_without_rings`. W2.
32. **A disabled number field in a `Dimmed` part is faded twice** in the plain look.
    *Reproduced:* `repro_a_disabled_number_field_is_dimmed_twice`. W2.
33. **A picker's Enter takes the row lit by the keys, not the one under the pointer**, and both look lit.
    *Reproduced* for Enter (`repro_the_pointer_and_the_keys_light_two_rows`); that both are lit was only *read*: the test didn't find the fills. W4.
34. **A value that comes back late overwrites what was typed since in a rule's row.** Only for an app that applies edits later; none uses the editor
    yet. *Reproduced* by giving it an old value: `repro_a_late_value_takes_a_letter`. Small.
35. **Of two key recorders, the upper one gives the focus to the lower one**, not back to the field that had it.
    *Reproduced:* `repro_two_recorders_and_the_focus`. Small.

## Looked at and found sound

- **Telemetry:** names and order in the spool, its cap with several threads, root's folder check, marks in a full queue, retention of run folders,
  taking and passing `TRACEPARENT`, the panic hook's deadline.
- **Daemon:** finding the executable, the proof before a kill, reasons and holds of the shutdown, the plan's check at compile time.
- **IPC:** the link's order of events and answers, closing it, `claim_window`, `bind`, `ask` and `answer`, the schema.
- **Widgets:** `per_window`, `around`, `dimmed`, the popover's telling, submenus, `middle_scroll`, the diagram, slider, notice and button.

## Not covered

- Nothing was run on Windows or macOS, and the code for them was only read. Unsafe code wasn't reviewed again.
- Telemetry was read in full by the reviewer who ran the tests. The other three crates were read by one agent each; their bugs were then run, but
  their "sound" lists and line numbers were only checked in places.
- No bug was tried in a real window or with a real collector.
- How often bugs 8, 10 and 11 happen is an estimate.
