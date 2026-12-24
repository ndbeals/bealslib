"""Draws every raw sample of the priority_bench runs into target/priority-bench/charts.html, about 35 MB.

Run from the repo root: uv run --no-project python crates/beals-platform/examples/priority_bench/charts.py
It reads the folders of the plans main, baseline, input and elevated, and the newest trace.
"""
import array, base64, glob, gzip, json, os
ROOT = "target/priority-bench"
NAMES = {"normal": "NORMAL", "normal-no-boost": "NORMAL, boost off", "highest": "HIGHEST", "time-critical": "TIME_CRITICAL",
         "pro-audio": "MMCSS Pro Audio", "pro-audio-critical": "MMCSS Pro Audio critical", "games": "MMCSS Games",
         "pro-audio-then-tc": "MMCSS Pro Audio, then TIME_CRITICAL"}
groups, busy = {}, {}
for folder in sorted(glob.glob(ROOT + "/*-main") + glob.glob(ROOT + "/*-baseline") + glob.glob(ROOT + "/*-input") + glob.glob(ROOT + "/*-elevated")):
    for path in sorted(glob.glob(folder + "/*_*.txt")):
        head, kind, data = {}, None, {}
        with open(path, encoding="utf-8") as f:
            for line in f:
                if ": " in line:
                    k, v = line.rstrip("\n").split(": ", 1); head[k] = v
                elif line.startswith("samples "):
                    kind = line.split()[1]; data[kind] = []
                elif kind:
                    data[kind].append(tuple(map(int, line.split())))
        name = NAMES[head["level"]] + ", " + head["class"].upper() + " class" + (" (elevated)" if head["elevated"] == "true" else "")
        busy.setdefault(head["load"], []).append(float(head["cpu_busy"]))
        for kind, samples in data.items():
            groups.setdefault((head["load"], kind, name, folder.endswith("-main")), []).append(samples)
cells = []
groups = {(l, k, n + (" (old signal timing)" if old and (l, k, n, False) in groups else "")): v for (l, k, n, old), v in groups.items()}
def share(v, limit): return sum(x > limit for x in v) / len(v)
for (load, kind, name), runs in groups.items():
    # Per sample: run, ms into the run, and the least and most it can be late, in units of 100 ns.
    run, at, least, most = array.array("B"), array.array("H"), array.array("I"), array.array("I")
    for i, samples in enumerate(runs):
        start = samples[0][0] if samples else 0
        for t0, t1, t2 in samples:
            run.append(i); at.append(min(65535, max(0, (t0 - start) // 1_000_000)))
            least.append(max(0, t2 - t1) // 100); most.append(max(0, t2 - t0) // 100)
    raw = most.tobytes() + least.tobytes() + at.tobytes() + run.tobytes()
    cells.append({"load": load, "kind": kind, "name": name, "n": len(most), "runs": len(runs),
                  "over": [share(least, x) for x in (1000, 5000, 9000, 11000, 15000, 25000)] if least else [],
                  "data": base64.b64encode(gzip.compress(raw, 6)).decode()})
    if load in ("full",) and kind == "event": print(name, [round(100 * x, 2) for x in cells[-1]["over"]], ">1ms", round(100 * share(least, 10000), 2))
traces = {}
for level in ("time-critical", "pro-audio-critical", "games"):
    path = sorted(glob.glob(ROOT + "/*-trace/0-*_high_" + level + "_full_trace-wait.txt"))[-1]
    text = open(path).read().split("changes\n")[1].split("\n")
    traces[level] = [[int(a) / 1e6, int(b)] for a, b in (l.split() for l in text if l) if int(a) < 160e6]
page = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "charts.template.html"), encoding="utf-8").read()
data = json.dumps({"cells": cells, "traces": traces, "busy": {k: [min(v), max(v)] for k, v in busy.items()}})
open(ROOT + "/charts.html", "w", encoding="utf-8").write(page.replace("/*DATA*/null", data))
print(len(cells), "cells", sum(c["n"] for c in cells), "samples", os.path.getsize(ROOT + "/charts.html") // 1_000_000, "MB")
