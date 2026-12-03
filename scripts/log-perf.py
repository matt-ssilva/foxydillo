#!/usr/bin/env python3
"""Summary of the per-frame statistics a run of the layer writes to its log
(`VICTORY_MIRROR_STATS=1`): the translation of list calls, the tables' fresh
and direct paths, the submitting threads, the card's busy share and the reuse
of fresh tables.

    python3 log-perf.py [--from SECONDS] [--to SECONDS] [--min-thin N] LOG...

A window is one line "table groups per frame" and the lines after it, up to
the next such line (about a second of play). Only the windows of a scene count:
`--min-thin` (default 30000) is the least list calls translated per frame.
`--from`/`--to` pick the part of the run by seconds since its first line
(use the same part of two runs to compare them: a scene's load changes with
the time since the start, and the first minutes stream textures).
Logs may carry ANSI colours (stripped here). All numbers are per frame,
summed over every thread, so µs per call and µs per group are the
comparable ones between runs; ms per frame are not, if the load differs.
"""
import argparse
import datetime
import re

ANSI = re.compile(r"\x1b\[[0-9;]*m")
STAMP = re.compile(r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d+)Z")
GROUPS = re.compile(
    r"(\d+) read direct \(([\d.]+) ms\); (\d+) fresh in all \(([\d.]+) ms\).*?"
    r"of the fresh, (\d+) made new, (\d+) found made in the list and skipped, (\d+) found made and read again; "
    r"new fresh tables took (\d+) slots"
)
ONE = {
    "thin": re.compile(r"list calls translated by threads of ours per frame.*?: (\d+) in ([\d.]+) ms"),
    "async": re.compile(r"that thread worked ([\d.]+) ms"),
    "busy": re.compile(r"the card about (\d+)% busy"),
    "prep": re.compile(r"preparing per frame, the submitting thread: ([\d.]+) ms"),
    "refresh": re.compile(r"refreshes ([\d.]+) in \d+ flushes"),
    "tex": re.compile(r"texture refreshes per frame, all threads: ([\d.]+) ms"),
    "present": re.compile(r"threads of the title waited [\d.]+ ms for room in the line, ([\d.]+) ms at presents"),
    "ready": re.compile(r"views brought up to date for draws per frame: (\d+), (\d+) of them already"),
    "mesh": re.compile(r"(\d+) groups asked per frame"),
}


def windows(path):
    start, cur = None, None
    for raw in open(path, errors="replace"):
        line = ANSI.sub("", raw)
        m = STAMP.match(line)
        t = datetime.datetime.fromisoformat(m[1]) if m else None
        if start is None and t:
            start = t
        if "table groups per frame" in line:
            if cur:
                yield cur
            g = GROUPS.search(line)
            cur = None
            if g and t:
                cur = dict(t=(t - start).total_seconds(), dn=int(g[1]), dms=float(g[2]), fn=int(g[3]), fms=float(g[4]),
                           new=int(g[5]), again=int(g[7]), slots=int(g[8]))
        elif cur is not None:
            for key, rx in ONE.items():
                m = rx.search(line)
                if m:
                    if key == "thin":
                        cur["tn"], cur["tms"] = int(m[1]), float(m[2])
                    elif key == "ready":
                        cur["ready"], cur["ready_hit"] = int(m[1]), int(m[2])
                    else:
                        cur[key] = float(m[1])
    if cur:
        yield cur


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--from", dest="lo", type=float, default=0)
    ap.add_argument("--to", dest="hi", type=float, default=1e9)
    ap.add_argument("--min-thin", type=int, default=30000)
    ap.add_argument("logs", nargs="+")
    a = ap.parse_args()
    for path in a.logs:
        ws = [w for w in windows(path) if w.get("tn", 0) >= a.min_thin and a.lo <= w["t"] <= a.hi]
        if not ws:
            print(f"{path}: no scene windows")
            continue
        n = len(ws)
        mean = lambda k: sum(w.get(k, 0) for w in ws) / n
        print(f"{path}: {n} windows, {ws[0]['t']:.0f}-{ws[-1]['t']:.0f} s")
        print(f"  list calls   {mean('tn'):7.0f} in {mean('tms'):5.0f} ms = {1000 * mean('tms') / mean('tn'):.2f} us/call")
        print(f"  fresh        {mean('fn'):7.0f} groups {mean('fms'):5.0f} ms = {1000 * mean('fms') / mean('fn'):.2f} us/group;"
              f" made new {mean('new'):.0f} ({mean('slots') / max(mean('new'), 1):.1f} slots each), found again {mean('again'):.0f}")
        print(f"  direct       {mean('dn'):7.0f} groups {mean('dms'):5.0f} ms = {1000 * mean('dms') / max(mean('dn'), 1):.2f} us/group")
        print(f"  tables       {1000 * (mean('fms') + mean('dms')) / mean('tn'):.2f} us per list call")
        print(f"  submitting   prepare {mean('prep'):.1f} ms (refreshes {mean('refresh'):.1f}), async thread {mean('async'):.1f} ms,"
              f" textures {mean('tex'):.1f} ms, card {mean('busy'):.0f}% busy, title waits {mean('present'):.1f} ms at presents")
        if mean("ready"):
            print(f"  ready views  {mean('ready'):.0f} asked, {100 * mean('ready_hit') / mean('ready'):.0f}% found up to date")


if __name__ == "__main__":
    main()
