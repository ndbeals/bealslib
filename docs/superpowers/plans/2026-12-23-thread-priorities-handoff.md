# Handoff: Windows thread priorities

For the session that picks this up. Read `docs/research/windows-thread-priorities.md` first: it has the method, the results and
the limits. This file has only what is left, and what is easy to get wrong.

## Start here

The user runs `crates/beals-platform/examples/priority_bench/overnight.ps1` overnight. Look for the newest
`target/priority-bench/overnight-*/`:

- **None:** the script hasn't run. Ask the user; don't run it yourself.
- **`overnight.log`, `elevated.log`:** each step, its exit code, and which apps with a possible keyboard hook were left open.
- **Results** are in folders beside it, made after it started: `*-input` (hook, 10 rounds), `*-baseline`, `*-elevated`.
  A run that failed is named with its reason in the folder's `failures.txt`.

Then `target/release/examples/priority_bench.exe summarize <folder>`, and `charts.py` for the graphs (the user wants to see raw values,
not only summaries).

## What is left

1. **alt-tab: `Throttled` (MMCSS) or `Unthrottled` (`TIME_CRITICAL`) for its hook thread?** The user's need: alt-tab must work when a
   game takes the whole CPU. So judge by the worst delay, not by how often a wake-up is 1 to 3 ms late.
   - For events, load at 15 delayed `TIME_CRITICAL` by up to 208 ms, and MMCSS by up to 2.5 ms. If the hook shows the same, alt-tab
     stays on MMCSS, though that is worse in the common case of a CPU full of normal threads.
   - If both are as bad for the hook, something else holds it up (a lock, another hook), and priority isn't the answer.
   - Failed runs under `p15` are likely the worst cases. Count them, don't drop them.
   - Under steady load whole runs differ, so look at each run.
2. **Hypothesis 7** (elevation alone changes nothing): compare `*-elevated` with the new `*-baseline`, load by load. Not with `*-main`, whose
   signals fell on the timer tick, nor with the first baseline (1798068069), whose last round ran during a build.
3. **Hypothesis 8** (REALTIME without the right gives HIGH): the `realtime` line in `overnight.log`. `elevated.log` has the same as administrator.
4. **REALTIME with `TIME_CRITICAL`:** in `*-elevated`. Add it to the API only if the results make a strong case.
5. **Update** the report (verdicts, "What each app should change"), the README's "Which `Urgency`?", and
   `2026-12-15-beals-platform-followups.md`. Propose an API change to the user before making one.
6. **tavo**, if the user wants to go on: its mouse events and its virtual HID driver aren't measured and need a test in tavo. An idea not
   tried: signal two threads, one of each kind, and let the first to wake do the work. It can't work for a hook, which Windows calls on the
   thread that installed it.

## Easy to get wrong

- **"Normal load" confused the user.** Say "every CPU at 100% with normal-priority threads". On an idle or half-busy PC the choice makes no
  practical difference.
- **The "16% over 1 ms" for MMCSS is out of date.** With signals at random moments it is 10.4%, and 19.4% over 0.1 ms.
- **`SendInput` calls are left out on purpose.** They also wait for other apps' hooks. In one trial each took 1 to 3 s under load at 15,
  at every setting. That a hook caused it is a guess.
- **`*-input-trial*` folders** are trials, not results. `1798071967-11716-input-trial-apps-open` ran with alt-tab, tavo and PowerToys open.
- **MMCSS isn't a CPU budget:** a thread that only waits is lowered as much as one that spins, 2 ms in every 10.

## Rules

- Ask before a run that loads the CPU, and say how long it takes. Never set `BEALS_LIVE_INPUT`, elevate, or ask for REALTIME.
- Don't build or test while the user's runs are going: it loads the CPU and spoils them.
- Commit locally, don't push. Don't edit the app repos: the report lists what each should change.
- The raw data is only in `target/priority-bench/`, so no `cargo clean` until the report is final.
