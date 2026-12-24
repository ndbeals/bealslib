# Windows thread priorities under load

How late a thread that mostly sleeps wakes up, for each priority, process class and MMCSS task. It is the evidence
for `Urgency` in `beals-platform`. Measured on 2026-12-23 on **one PC**; full tables:
[windows-thread-priorities-tables.md](windows-thread-priorities-tables.md).

Each statement is marked **[M]** measured here, **[D]** documented by Microsoft, or **[I]** inferred.

**Not run yet** (a person must start them, see [Run it again](#run-it-again)): the keyboard hook,
elevated runs, REALTIME.

## In short

- **Every CPU at 100% with normal-priority threads: `TIME_CRITICAL` is best.** None of its event wake-ups was over 0.5 ms
  late. With MMCSS about 1 in 5 was, by up to 3 ms. [M]
- **With a free CPU, the choice makes no practical difference.** [M]
- **MMCSS holds back every thread it has**, also one that only waits: 2 ms in every 10 at priority 1 to 4. [M]
- **Load at 16 or above (MMCSS "Games") turns that around:** `TIME_CRITICAL` events were up to 9 ms late, MMCSS "Pro Audio"
  ones rarely over 1 ms. [M]
- **Load at 15 on most CPUs is the worst case for `TIME_CRITICAL`:** up to 0.2 s for events, seconds for posted
  messages. [M]
- **HIGHEST in the HIGH class did as well as `TIME_CRITICAL`**, and the class made no difference to `TIME_CRITICAL`. [M]

## Verdicts

| # | Hypothesis | Verdict | Evidence |
|--:|---|---|---|
| 1 | MMCSS lowers a thread for about `SystemResponsiveness`% of a fixed period, even if it used almost no CPU | **Confirmed**, except the link to the setting | [M] All 72 traces of MMCSS threads: a dip of 2.0 ms every 10.0 ms (18 to 20% of the time), whether waiting or spinning, busy or idle. The setting is 20 here and was not varied, so that it sets the share is [I]. |
| 2 | Every core busy with normal-priority threads: `TIME_CRITICAL` has the shorter tail | **Confirmed** | [M] Better in all 5 runs under `full`, `double`, `memory` and `disk`, for events and timers, and for messages where there were enough samples. |
| 3 | Load at 16 or above: `TIME_CRITICAL` loses that lead | **Confirmed** | [M] Pro Audio was better under steady Games load (events) and Games bursts (all three). Against Pro Audio load both are late: events over 1 ms 56.50% and 52.23%. |
| 4 | In HIGH, HIGHEST and `TIME_CRITICAL` perform the same | **Confirmed** | [M] No difference seen in every comparison that had enough samples. |
| 5 | Other threads at 15 delay a `TIME_CRITICAL` one | **Confirmed for load on most CPUs, not seen for alt-tab's case** | [M] Bursts at 15 on every CPU it may use: 18.00% over 1 ms. One busy HIGHEST thread in the same process: 0.00%. |
| 6 | For `TIME_CRITICAL`, NORMAL or HIGH class makes no difference | **Confirmed** | [M] No difference seen in every comparison that had enough samples. |
| 7 | Elevation changes nothing without REALTIME | **Unclear** | Not run yet. `plan baseline` is the run to compare it with. |
| 8 | REALTIME without the privilege gives HIGH | **Unclear** | Not run yet. |
| 9 | When the CPU is idle the choice makes no practical difference | **Confirmed** | [M] Event p99 under 0.13 ms for all. The middle MMCSS wake-up took 4 µs, against 36 µs for the others. |
| 10 | MMCSS limits a spinning thread, `TIME_CRITICAL` lets it take a core | **Confirmed on a busy CPU** | [M] With every CPU busy, MMCSS threads got 76 to 81% of a core and `TIME_CRITICAL` 100%. On an idle PC both got 100%: a lowered thread still runs if nothing else wants the CPU. |

## Results

**Read "over 1 ms" with care.** [M] The signaller wakes on Windows' 1 ms timer tick, so late MMCSS wake-ups clump at 0.5, 1.0 and
2.0 ms, and many land right on the 1 ms line. Under `full`, with Pro Audio critical, 20.1% of events were over 0.5 ms late, 17.4% over 0.9,
16.0% over 1.0 and 8.0% over 1.1. The 20% is the solid figure: it is the share of the time that MMCSS lowers the thread. Real input doesn't
follow that tick.

**Repeated with signals at truly random moments** (`plan baseline`, 5 runs of 12 s each): the delays spread evenly over the 2 ms. [M]

| Events later than, under `full` | 0.1 ms | 0.5 ms | 1.0 ms | 1.5 ms | max |
|---|--:|--:|--:|--:|--:|
| Pro Audio critical (HIGH) | 19.4% | 14.6% | 10.4% | 4.8% | 2.5 ms |
| TIME_CRITICAL (HIGH) | 0.32% | 0.02% | 0% | 0% | 0.7 ms |

Under `games`, 53% of `TIME_CRITICAL` events were over 1 ms late (max 8.5 ms), against 0.28% with Pro Audio critical (max 2.5 ms). In the last
of the 5 rounds something else was compiling on the PC, so three of its four "idle" runs had 80 to 100% CPU use and don't count as idle.

**By the worst delay instead of the share**, the order can turn around. [M] Longest event delay:

| CPUs busy with | TIME_CRITICAL (HIGH) | Pro Audio critical (HIGH) |
|---|--:|--:|
| normal threads (`full`, `double`, `memory`, `disk`) | 0.7 ms | 2.9 ms |
| Games threads (`games`) | 8.5 ms | 8.0 ms |
| threads at 15 (`p15`) | 208 ms | 2.5 ms |

Each cell: share of wake-ups over 1 ms, p99, max. All runs of a combination together: 5 runs of 14 s.

### Event

| load | NORMAL | HIGHEST (HIGH) | TIME_CRITICAL (HIGH) | TIME_CRITICAL (NORMAL) | Pro Audio critical | Pro Audio, then TIME_CRITICAL | Games |
|---|--:|--:|--:|--:|--:|--:|--:|
| idle | 0.00%, 123 µs, 865 µs | 0.00%, 125 µs, 222 µs | 0.00%, 118 µs, 177 µs | 0.00%, 119 µs, 228 µs | 0.00%, 34 µs, 139 µs | 0.01%, 85 µs, 1.0 ms | 0.00%, 36 µs, 132 µs |
| half | 0.03%, 16 µs, 2.5 ms | 0.00%, 23 µs, 231 µs | 0.00%, 19 µs, 95 µs | 0.00%, 20 µs, 152 µs | 0.07%, 43 µs, 2.0 ms | 0.03%, 43 µs, 1.0 ms | 0.15%, 44 µs, 2.5 ms |
| full | 0.01%, 22 µs, 1.9 ms | 0.03%, 14 µs, 11.0 ms | 0.00%, 9 µs, 140 µs | 0.00%, 8 µs, 100 µs | 15.96%, 2.0 ms, 2.5 ms | 17.00%, 2.0 ms, 2.5 ms | 16.57%, 2.0 ms, 2.5 ms |
| double | 0.02%, 16 µs, 2.5 ms | 0.00%, 9 µs, 64 µs | 0.00%, 22 µs, 239 µs | 0.00%, 11 µs, 37 µs | 16.48%, 2.0 ms, 2.6 ms | 16.68%, 2.0 ms, 2.5 ms | 15.82%, 2.0 ms, 2.5 ms |
| memory | 0.06%, 63 µs, 189.8 ms | 0.00%, 32 µs, 149 µs | 0.00%, 29 µs, 354 µs | 0.00%, 37 µs, 197 µs | 13.25%, 2.0 ms, 2.9 ms | 13.43%, 2.1 ms, 2.9 ms | 13.47%, 2.0 ms, 2.6 ms |
| disk | 0.04%, 38 µs, 67.3 ms | 0.00%, 9 µs, 33 µs | 0.00%, 9 µs, 39 µs | 0.00%, 9 µs, 52 µs | 16.48%, 2.0 ms, 2.5 ms | 15.98%, 2.0 ms, 2.6 ms | 16.72%, 2.0 ms, 2.6 ms |
| p15 | 99.38%, –, 7859.8 ms | 98.92%, 159.0 ms, 184.0 ms | 23.78%, 154.1 ms, 208.0 ms | 34.11%, 142.0 ms, 184.6 ms | 16.84%, 2.0 ms, 2.5 ms | 16.09%, 2.0 ms, 2.5 ms | 16.10%, 2.0 ms, 2.5 ms |
| games | 51.42%, 8.2 ms, 71.8 ms | 36.45%, 8.0 ms, 8.5 ms | 48.81%, 8.0 ms, 8.5 ms | 49.84%, 8.0 ms, 8.6 ms | 0.04%, 162 µs, 8.0 ms | 0.51%, 510 µs, 2.1 ms | 35.17%, 7.5 ms, 8.6 ms |
| pro-audio | 32.86%, 8.0 ms, 8.6 ms | 45.01%, 8.0 ms, 8.5 ms | 56.50%, 8.0 ms, 8.5 ms | 45.44%, 8.0 ms, 8.5 ms | 52.23%, 7.6 ms, 10.0 ms | 65.57%, 34.5 ms, 64.1 ms | 71.17%, 27.1 ms, 88.7 ms |
| p15-burst |  | 17.47%, 4.4 ms, 4.9 ms | 18.00%, 4.6 ms, 4.9 ms |  | 0.04%, 39 µs, 2.0 ms | 6.58%, 4.1 ms, 4.9 ms | 0.00%, 36 µs, 163 µs |
| games-burst |  | 2.63%, 3.3 ms, 4.8 ms | 2.18%, 3.3 ms, 4.9 ms |  | 0.00%, 34 µs, 115 µs | 0.36%, 113 µs, 4.8 ms | 0.56%, 245 µs, 4.8 ms |
| pro-audio-burst |  | 2.65%, 4.0 ms, 4.9 ms | 3.27%, 4.0 ms, 5.0 ms |  | 0.92%, 811 µs, 4.8 ms | 0.87%, 612 µs, 4.7 ms | 1.32%, 1.7 ms, 4.7 ms |
| own-busy |  | 0.00%, 70 µs, 231 µs | 0.00%, 72 µs, 205 µs |  | 0.00%, 61 µs, 528 µs |  |  |
| own-busy-full |  | 0.00%, 29 µs, 58 µs | 0.00%, 11 µs, 28 µs |  | 16.18%, 2.0 ms, 2.5 ms |  |  |

### Posted message

| load | NORMAL | HIGHEST (HIGH) | TIME_CRITICAL (HIGH) | TIME_CRITICAL (NORMAL) | Pro Audio critical | Pro Audio, then TIME_CRITICAL | Games |
|---|--:|--:|--:|--:|--:|--:|--:|
| idle | 0.00%, 369 µs, 1.1 ms | 0.00%, 395 µs, 1.3 ms | 0.01%, 387 µs, 2.2 ms | 0.01%, 377 µs, 1.2 ms | 0.00%, 361 µs, 1.1 ms | 0.00%, 378 µs, 1.4 ms | 0.00%, 333 µs, 1.2 ms |
| half | 0.00%, 152 µs, 472 µs | 0.00%, 170 µs, 223.9 ms | 0.00%, 177 µs, 875 µs | 0.01%, 192 µs, 1.8 ms | 0.09%, 181 µs, 3.0 ms | 0.03%, 177 µs, 1.0 ms | 0.11%, 195 µs, 3.1 ms |
| full | 0.00%, 164 µs, 233.8 ms | 0.18%, 199 µs, 1495.8 ms | 0.00%, 158 µs, 276.5 ms | 0.02%, 169 µs, 2434.7 ms | 16.92%, 2.0 ms, 143.6 ms | 17.47%, 2.1 ms, 2007.7 ms | 17.22%, 2.0 ms, 403.3 ms |
| double | 0.20%, 186 µs, 6600.1 ms | 0.00%, 150 µs, 129.9 ms | 0.10%, 171 µs, 3434.6 ms | 0.01%, 155 µs, 1488.5 ms | 17.35%, 2.0 ms, 455.2 ms | 17.65%, 2.0 ms, 1933.5 ms | 17.16%, 2.0 ms, 1700.3 ms |
| memory | 0.23%, 892 µs, 1769.0 ms | 0.05%, 710 µs, 308.0 ms | 0.03%, 693 µs, 193.0 ms | 0.04%, 661 µs, 216.8 ms | 16.03%, 2.2 ms, 320.6 ms | 15.73%, 2.2 ms, 1433.0 ms | 15.72%, 2.2 ms, 454.7 ms |
| disk | 0.12%, 201 µs, 1672.4 ms | 0.00%, 157 µs, 436.3 ms | 0.02%, 152 µs, 1097.4 ms | 0.04%, 176 µs, 556.6 ms | 16.68%, 2.0 ms, 790.4 ms | 16.77%, 2.0 ms, 2023.4 ms | 16.45%, 2.1 ms, 1540.5 ms |
| p15 | 100.00%, –, 25660.9 ms | 97.12%, –, 13071.1 ms | 99.16%, –, 10565.7 ms | 97.06%, –, 8142.5 ms | 17.77%, 17.0 ms, 3831.9 ms | 17.05%, 95.6 ms, 7443.6 ms | 17.48%, 53.6 ms, 8295.6 ms |
| games | 42.95%, 8.4 ms, 21.3 ms | 30.69%, 8.1 ms, 15.1 ms | 33.04%, 8.1 ms, 12.1 ms | 47.20%, 8.5 ms, 9.7 ms | 0.97%, 8.1 ms, 17.2 ms | 0.57%, 8.0 ms, 31.4 ms | 30.48%, 8.3 ms, 30.4 ms |
| pro-audio | 50.63%, 8.5 ms, 9.9 ms | 38.04%, 8.3 ms, 18.7 ms | 21.98%, 8.4 ms, 20.1 ms | 34.26%, 8.5 ms, 18.1 ms | 36.49%, 8.5 ms, 19.0 ms | 30.31%, 29.0 ms, 85.2 ms | 41.37%, 31.1 ms, 137.6 ms |
| p15-burst |  | 16.81%, 4.5 ms, 5.9 ms | 17.71%, 4.6 ms, 5.1 ms |  | 0.04%, 540 µs, 5.7 ms | 6.04%, 4.2 ms, 6.0 ms | 0.03%, 602 µs, 8.8 ms |
| games-burst |  | 2.72%, 3.7 ms, 5.2 ms | 1.99%, 3.5 ms, 5.6 ms |  | 0.01%, 481 µs, 5.5 ms | 0.24%, 520 µs, 5.3 ms | 0.49%, 643 µs, 6.0 ms |
| pro-audio-burst |  | 2.49%, 4.0 ms, 5.1 ms | 3.30%, 4.1 ms, 5.4 ms |  | 1.10%, 2.0 ms, 5.3 ms | 0.79%, 1.3 ms, 5.8 ms | 1.23%, 1.9 ms, 6.2 ms |
| own-busy |  | 0.00%, 315 µs, 31.8 ms | 0.00%, 346 µs, 29.2 ms |  | 0.01%, 316 µs, 23.9 ms |  |  |
| own-busy-full |  | 0.01%, 131 µs, 184.2 ms | 0.01%, 144 µs, 247.4 ms |  | 17.08%, 2.0 ms, 2.6 ms |  |  |

### High-resolution timer

| load | NORMAL | HIGHEST (HIGH) | TIME_CRITICAL (HIGH) | TIME_CRITICAL (NORMAL) | Pro Audio critical | Pro Audio, then TIME_CRITICAL | Games |
|---|--:|--:|--:|--:|--:|--:|--:|
| idle | 4.68%, 1.1 ms, 4.2 ms | 4.76%, 1.1 ms, 1.8 ms | 4.50%, 1.1 ms, 1.5 ms | 4.75%, 1.1 ms, 1.5 ms | 4.46%, 1.1 ms, 1.5 ms | 4.52%, 1.1 ms, 1.5 ms | 3.55%, 1.1 ms, 1.5 ms |
| half | 1.03%, 1.0 ms, 3.2 ms | 0.91%, 1.0 ms, 1.4 ms | 0.92%, 1.0 ms, 1.1 ms | 0.71%, 998 µs, 1.1 ms | 1.28%, 1.0 ms, 1.5 ms | 1.25%, 1.0 ms, 1.5 ms | 1.36%, 1.0 ms, 2.3 ms |
| full | 0.52%, 994 µs, 1.4 ms | 0.59%, 994 µs, 1.1 ms | 0.64%, 996 µs, 1.1 ms | 0.57%, 996 µs, 1.0 ms | 10.49%, 2.0 ms, 2.9 ms | 11.00%, 2.0 ms, 3.0 ms | 10.63%, 2.0 ms, 2.8 ms |
| double | 0.74%, 997 µs, 13.7 ms | 0.52%, 996 µs, 1.0 ms | 0.55%, 994 µs, 1.1 ms | 0.61%, 996 µs, 1.4 ms | 10.83%, 2.0 ms, 3.0 ms | 10.61%, 2.0 ms, 2.9 ms | 10.78%, 2.0 ms, 3.0 ms |
| memory | 3.50%, 187.7 ms, 471.4 ms | 1.73%, 1.0 ms, 1.2 ms | 1.70%, 1.0 ms, 1.2 ms | 1.98%, 1.0 ms, 1.3 ms | 12.32%, 2.0 ms, 3.1 ms | 12.25%, 2.0 ms, 2.8 ms | 12.26%, 2.0 ms, 3.0 ms |
| disk | 0.80%, 999 µs, 6.3 ms | 0.62%, 996 µs, 1.1 ms | 0.58%, 995 µs, 1.0 ms | 0.57%, 994 µs, 1.1 ms | 10.80%, 2.0 ms, 3.4 ms | 10.41%, 2.0 ms, 3.0 ms | 10.46%, 2.0 ms, 4.8 ms |
| p15 | 0.40%, 994 µs, 1.0 ms | 0.38%, 994 µs, 1.0 ms | 1.78%, 60.5 ms, 212.6 ms | 8.92%, 81.5 ms, 168.1 ms | 10.09%, 2.0 ms, 4.3 ms | 9.71%, 2.2 ms, 3.9 ms | 10.44%, 2.0 ms, 3.9 ms |
| games | 4.22%, 4.3 ms, 11.8 ms | 20.15%, 7.7 ms, 8.5 ms | 9.13%, 7.4 ms, 9.0 ms | 10.13%, 7.3 ms, 8.9 ms | 1.41%, 1.0 ms, 2.8 ms | 10.10%, 2.0 ms, 3.0 ms | 11.15%, 2.0 ms, 8.1 ms |
| pro-audio | 22.93%, 7.8 ms, 16.3 ms | 20.56%, 7.8 ms, 9.8 ms | 33.95%, 8.0 ms, 12.6 ms | 34.21%, 8.0 ms, 9.2 ms | 20.30%, 7.5 ms, 9.7 ms | 14.46%, 23.2 ms, 97.6 ms | 11.05%, 2.1 ms, 8.1 ms |
| p15-burst |  | 21.01%, 4.7 ms, 5.8 ms | 20.35%, 4.9 ms, 5.8 ms |  | 4.03%, 1.1 ms, 2.0 ms | 10.96%, 4.1 ms, 6.2 ms | 3.41%, 1.1 ms, 1.6 ms |
| games-burst |  | 9.96%, 4.3 ms, 5.9 ms | 11.20%, 4.3 ms, 5.8 ms |  | 3.51%, 1.1 ms, 1.5 ms | 5.66%, 2.1 ms, 5.3 ms | 7.40%, 3.3 ms, 5.7 ms |
| pro-audio-burst |  | 9.34%, 4.2 ms, 5.8 ms | 11.80%, 4.4 ms, 5.7 ms |  | 8.83%, 3.3 ms, 5.7 ms | 8.37%, 4.0 ms, 6.0 ms | 9.87%, 3.7 ms, 5.7 ms |
| own-busy |  | 3.10%, 1.1 ms, 1.6 ms | 3.03%, 1.0 ms, 1.5 ms |  | 3.05%, 1.1 ms, 1.6 ms |  |  |
| own-busy-full |  | 0.53%, 994 µs, 1.0 ms | 0.52%, 994 µs, 1.1 ms |  | 11.00%, 2.0 ms, 3.0 ms |  |  |

About 4.5% of timers were over 1 ms late even on an idle PC, for every setting, and the middle one was 0.4 ms late: [I] the
timer itself fires in steps of about 1 ms. Only differences between settings mean something here.

### Current priority over time

3 runs of 10 s each, HIGH class, idle and with 12 and 24 normal spinners.

| setting | priority | time lowered | lowered to | CPU share when spinning, every CPU busy |
|---|--:|--:|--:|--:|
| HIGHEST | 15 | 0% | | 100% |
| TIME_CRITICAL | 15 | 0% | | 100% |
| Games | 17 | 18 to 20% | 1 (briefly 2) | 78 to 80% |
| Pro Audio | 24 | 18 to 20% | 1 (briefly 2) | 77 to 80% |
| Pro Audio critical | 26 | 18 to 20% | 2 (briefly 3) | 79 to 81% |
| Pro Audio, then TIME_CRITICAL | 15, then 24 | 18 to 20% | 1 (briefly 2) | 76 to 80% |

## Also found

- **`SetThreadPriority(TIME_CRITICAL)` on an MMCSS thread doesn't last.** [M] It reads back as 15, and then MMCSS puts the
  thread back at 24 and goes on lowering it. In 8 of the 60 latency runs, all with a CPU that was mostly idle, it was still at 15
  at the end. So this combination has the drawback of MMCSS when every CPU is busy.
- **`GetThreadPriority` does show an MMCSS dip.** [M] It gave -12 or -11 in the HIGH class (-7 or -6 in NORMAL) while the thread
  was lowered.
- **A plain NORMAL thread that waits is quick too, but has rare long waits.** [M] With every CPU busy its event p99 was 22 µs.
  Under the `memory` load, though, single events took up to 190 ms and 1.6% of timers were over 5 ms. [D] Windows
  boosts a thread whose wait ends. [M] With that boost off, 99% of events were over 1 ms late.
- **No priority protects against rare long waits for posted messages.** [M] Even with only normal-priority load, single messages to a
  `TIME_CRITICAL` thread took from 0.2 to 3.4 s, about 1 in 1,000 to 1 in 10,000. Events to such a thread never did. [I] The likely cause is a lock
  inside the window system, held by a normal thread that gets no CPU. Hooks and `SendInput` go through the window
  system too, so expect the same there until it is measured.
- **Under steady load, luck decides.** [M] With load at 15 or above on 10 of 12 CPUs, whole runs of the same setting were either
  almost all late or not late at all. [I] A woken thread waits for the CPU Windows picked for it, though another would
  take it at once. The bursts, which leave no such CPU, are the more reliable comparison.

## The figures in commit `cb8d840`

- **"17% over 1 ms with MMCSS, 0.5% with `TIME_CRITICAL`"**: **not reproduced.** That was `SendInput` calls, a poor
  measure of priority: a call also waits for other apps' keyboard hooks. [D] Windows waits up to 1 s for one. In a trial with such apps
  running and load at 15, the one call timed per setting took 1.0 to 3.0 s at all four settings. [M] That a hook caused it is [I]. For wake-ups the
  figures here are 15.96% and 0.00% (event, `full`), so the MMCSS figure is plausible. The code of
  the first test is lost.
- **"`SystemResponsiveness` (20% by default)"**: 20 is the value on this PC. [D] It is the share of CPU guaranteed to low-priority
  tasks. I found no Microsoft page that gives the default.
- **"holds its threads back for that share of the time"**: seen here at 20 only. [M]

## What it means for `beals-platform`

No API change is proposed. The input and elevated runs could still change that.

- **Does `Throttled` still have a use?** Yes: for a thread that may do real work, since it can't take a whole core, and for one
  that must beat games and audio.
- **Should the focus watch keep it?** Yes. It runs the app's callback, which may be slow. The price is up to about 3 ms
  when every CPU is busy, which no one notices in a focus change. [I]
- **Should `raise_process` keep its calling thread below 15?** Not needed: one busy thread at 15 caused no late wake-ups. [M] The
  docs now say that the two tie.
- **Is `TIME_CRITICAL` the right fallback when MMCSS refuses?** Yes: it was the better one against normal-priority load. MMCSS never refused in
  these runs. [M]
- **Another option for load at 16 or above?** No: `Throttled` is that option.

## What each app should change

- **alt-tab** (v0.3.11, MMCSS for the `hook` and `mask` threads): **wait for the hook runs.** It must work when a game takes the whole
  CPU, so its worst delay counts more than a delay of 3 ms that no one notices. By events alone that favours `Throttled`.
- **tavo** (v0.3.13): the same question, so no change to the code yet. Its mouse events and virtual HID driver aren't measured. The comment in `crates/tavo-daemon/src/priority.rs` ("stalled 1 press in 5 for 2 ms")
  should say what was measured: with every CPU busy, about 1 wake-up in 5 was 0.5 to 3 ms late.
- **lghub-rs** (its own `priority_win.rs`, MMCSS): for `sendinput`, whatever tavo ends up with. Its `runtime` call raises Tokio's
  workers, which do all kinds of work: give the button path a thread of its own first, as tavo did with `hotpath`, and leave the workers
  at normal. `focus-hook` can stay on MMCSS.
- **PCPanel-rs** (v0.3.2, only the focus watch): nothing to change.

## Method

The tool is `crates/beals-platform/examples/priority_bench/`.

- **Lateness.** A signaller stamps the time just before (`t0`) and after (`t1`) its signal, and the waiter stamps when it
  runs (`t2`). If the signaller is interrupted mid-signal, the lateness is only known to be between `t2 - t1` and `t2 - t0`. Shares over a
  limit count only what is surely over it, and the full tables show the rest as "unsure"; percentiles and max use the upper figure. Unit
  tests add a delay before the signal, during it and in the waiter, and only the last counts as late.
- **The signaller has the last logical CPU**, where nothing at 15 or above runs but itself. In a trial without this it starved
  too, and hid most of the late wake-ups.
- **Gaps** between samples are random, 0.5 to 10.5 ms, but the sleep that made them ended on the 1 ms timer tick (see Results).
  The tool now waits out the last 2 ms on the clock. All figures are from before that fix, unless they name `plan baseline`.
- **Three waiters per run**: event, posted message, timer. An early pilot with one at a time (before the signaller had its own CPU) gave the same: 15.6% against 15.4% of
  events over 1 ms with MMCSS, and none with `TIME_CRITICAL`.
- **Runs**: 146 combinations, 5 rounds, each in a new random order; each run a new process, with its load in another. 730 runs and 108
  traces, none failed.
- **Loads**: `half`, `full`, `double`: 6, 12 and 24 normal spinners. `memory`, `disk`: the same with memory or disk work. `p15`, `games`,
  `pro-audio`: threads at that level on 10 of the 12 logical CPUs, normal spinners on the other two. `-burst`: on 11, 5 ms on and 15 ms
  off, with the waiter kept off the twelfth. `own-busy`: one busy HIGHEST thread in the same process, alone or with `full`.
- **Rule for a difference**, set before the first run: every run of one setting is worse than every run of the other, by 0.1 ms at p99 or
  twice the share over 1 ms. A percentile needs 10 samples above it. Combinations that were too late to give enough samples have no verdict.
- **Controls**: a NORMAL thread without boosts was over 1 ms late in 99.39% of events under `full` and 0.01% when idle.
- **Read back** in every run: class, `GetThreadPriority`, current priority, elevation (none), and CPU use.

## The PC

Windows 10 22H2 (10.0.19045.6456). Intel Core i5-11600K, 6 cores, 12 logical CPUs, one kind of core. Power plan "Ultimate Performance". Timer
resolution 0.5 to 1 ms. `SystemResponsiveness` 20. Normal desktop apps were open: 4 to 16% CPU use in the idle runs.

## Limits

- One PC and one Windows build. Nothing here says how Windows 11, or a CPU with mixed core types, behaves.
- The load at 15 or above never had every CPU all the time, for safety, so the worst case may be worse.
- Under steady load at 15 or above, 5 runs are few, because whole runs differ. "No difference seen" there is weak.
- The current priority was read every 20 µs or so, not traced with ETW.
- The posted-message waits point at a lock, but nothing here looked at one.

## Run it again

It makes the desktop stutter. From the repo's root, in PowerShell:

```powershell
cargo build --release -p beals-platform --features priority --example priority_bench
$bench = "target/release/examples/priority_bench.exe"
& $bench plan main 5 14     # 3 h 20 min
& $bench plan trace 3 10    # 20 min

& $bench plan baseline      # 12 min: the match for `elevated`

# Sends a harmless key release and hooks the keyboard: 20 min, more if runs stall. Close apps with their own keyboard hook first, and
# don't type: under the heaviest loads keys can be late.
# overnight.ps1 (next to the tool) does this and all below by itself.
$env:BEALS_LIVE_INPUT = "1"; & $bench plan input; $env:BEALS_LIVE_INPUT = $null
& $bench realtime           # at once: what REALTIME gives without admin rights
& $bench plan elevated      # 15 min, in an administrator's PowerShell

& $bench summarize target/priority-bench/<folder>
```

`charts.py` (next to the tool) draws every raw sample into `target/priority-bench/charts.html`.
