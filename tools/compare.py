#!/usr/bin/env python3
"""Compare the output of two figurehead binaries.

Usage:
    tools/compare.py OLD NEW [--show N] [--variants] [--stable RUNS] [--mermaid DIR]
    just compare OLD NEW

OLD and NEW are paths to `figurehead` binaries, for example a copy of
`target/release/figurehead` before and after a change.

The inputs are:
  - the diagrams in the Mermaid docs (DIR/packages/mermaid/src/docs/syntax/*.md),
  - the diagrams in the Mermaid demos (DIR/demos/*.html),
  - the files in samples/.
DIR is the `mermaid/` folder of the repository. Git does not track it. To get
it, run `git clone --depth 1 https://github.com/mermaid-js/mermaid mermaid`.

The script runs `convert` for each input in 4 styles, with each binary. It
compares the exit code, stdout and stderr. Some flowcharts give a different
drawing on each run. For a difference, the script thus runs each binary 12
more times, and it counts the job as equal if the two sets of results overlap.

The report counts two kinds of difference: a different stdout or exit code,
and a difference only in stderr (for example a log line). For each diagram
type it gives the number of changed drawings, the total canvas area
(rows x columns) before and after, and each drawing that grew more than 25 %.
Then it shows diffs: all of them if there are fewer than 30, else the largest
10 and 20 random ones (fixed seed).

Options:
  --show N        Show at most N diffs (default: 30).
  --variants      Also run each sample with a comment line at each position,
                  with frontmatter, with a directive and with CRLF line ends.
  --stable RUNS   Also run NEW RUNS times on each job (with --variants) and
                  list each job that gives more than one result.
  --mermaid DIR   Use DIR as the Mermaid repository (default: mermaid/).

The exit code is 0 if the binaries give equal output, else 1. It is 2 if an
argument is not correct or the Mermaid docs are missing.
"""

import argparse
import collections
import difflib
import glob
import html
import os
import random
import re
import subprocess
import sys
import unicodedata
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
STYLES = ("unicode", "ascii", "unicode-math", "compact")
RETRIES = 12
GROWTH = 1.25


def collect_cases(mermaid, variants):
    """Return (name, text) for each input diagram."""
    cases = []
    docs = sorted(glob.glob(os.path.join(mermaid, "packages/mermaid/src/docs/syntax/*.md")))
    fence = re.compile(r"^[ \t]*```(mermaid-example|mermaid)[^\n]*\n(.*?)^[ \t]*```", re.S | re.M)
    for f in docs:
        for i, m in enumerate(fence.finditer(open(f, encoding="utf8").read())):
            cases.append((f"docs/{os.path.basename(f)}#{i}", m.group(2)))
    pre = re.compile(r'<pre[^>]*class="mermaid[^"]*"[^>]*>(.*?)</pre\s*>', re.S)
    for f in sorted(glob.glob(os.path.join(mermaid, "demos/*.html"))):
        for i, m in enumerate(pre.finditer(open(f, encoding="utf8").read())):
            cases.append((f"demo/{os.path.basename(f)}#{i}", html.unescape(m.group(1))))
    for f in sorted(glob.glob(os.path.join(ROOT, "samples/*.mmd"))):
        t = open(f, encoding="utf8").read()
        n = os.path.basename(f)
        cases.append((n, t))
        if variants:
            lines = t.rstrip("\n").split("\n")
            cases += [
                (n + "+top", "%% top\n\n" + t),
                (n + "+fm", "---\ntitle: Z\n---\n" + t),
                (n + "+dir", '%%{init:\n {"theme":"dark"}\n}%%\n' + t),
                (n + "+crlf", t.replace("\n", "\r\n")),
            ]
            cases += [
                (f"{n}+mid{i}", "\n".join(lines[:i] + ["  %% mid"] + lines[i:]))
                for i in range(1, len(lines) + 1)
            ]
    return cases


def run(binary, args, text):
    """Run the binary. Return (exit code, stdout, stderr without times and colors)."""
    try:
        r = subprocess.run([binary, *args], input=text.encode(), capture_output=True, timeout=20)
    except subprocess.TimeoutExpired:
        return ("TIMEOUT", "", "")
    err = r.stderr.decode("utf8", "replace")
    err = re.sub(r"\x1b\[[0-9;]*m", "", err)
    err = re.sub(r"\d{4}-\d\d-\d\dT[\d:.]+Z", "", err)
    err = re.sub(r"thread .main. \(\d+\)", "thread main", err)
    return r.returncode, r.stdout.decode("utf8", "replace"), err


def convert(binary, text, style):
    return run(binary, ["convert", "--color", "never", "--style", style], text)


def diagram_type(binary, text):
    """The type name that `validate` prints, or "unknown"."""
    m = re.search(r"[Vv]alid (\S+) diagram", run(binary, ["validate", "-i", "-"], text)[1])
    return m.group(1) if m else "unknown"


def area(output):
    """Rows times columns of a drawing. A wide character takes 2 columns."""
    lines = output[1].split("\n") if output[0] == 0 else []
    width = max(
        (sum(2 if unicodedata.east_asian_width(c) in "WF" else 1 for c in line) for line in lines),
        default=0,
    )
    return len([line for line in lines if line]) * width


def compare(old, new, jobs):
    """Return (number of equal jobs, unstable job names, [(job, old, new)])."""

    def one(job):
        _, text, style = job
        return job, convert(old, text, style), convert(new, text, style)

    same, unstable, diffs = 0, set(), []
    with ThreadPoolExecutor(os.cpu_count()) as ex:
        for job, a, b in ex.map(one, jobs):
            if a != b:
                _, text, style = job
                olds = {convert(old, text, style) for _ in range(RETRIES)} | {a}
                news = {convert(new, text, style) for _ in range(RETRIES)} | {b}
                if olds & news:
                    unstable.add(job[0])
                    a = b
            if a == b:
                same += 1
            else:
                diffs.append((job, a, b))
    return same, unstable, diffs


def unified(a, b):
    return list(
        difflib.unified_diff((a[1] + a[2]).split("\n"), (b[1] + b[2]).split("\n"), lineterm="", n=1)
    )


def stderr_only(diff):
    _, a, b = diff
    return a[:2] == b[:2]


def report(new, diffs, show):
    """Print the area and growth report for each type, then the chosen diffs."""
    texts = {job[0]: job[1] for job, _, _ in diffs}
    with ThreadPoolExecutor(os.cpu_count()) as ex:
        types = dict(zip(texts, ex.map(lambda text: diagram_type(new, text), texts.values())))
    by_type = collections.defaultdict(list)
    for d in diffs:
        by_type[types[d[0][0]]].append(d)
    for kind, group in sorted(by_type.items()):
        logs = sum(map(stderr_only, group))
        group = [d for d in group if not stderr_only(d)]
        before = sum(area(a) for _, a, _ in group)
        after = sum(area(b) for _, _, b in group)
        print(
            f"type {kind}: changed {len(group)}, area before {before}, after {after},"
            f" stderr only {logs}"
        )
        for (name, _, style), a, b in group:
            if area(a) and area(b) > GROWTH * area(a):
                print(f"  grew {100 * area(b) // area(a) - 100} %: {name} {style}")
    chosen = sorted(diffs, key=lambda d: -len(unified(d[1], d[2])))
    if len(chosen) >= 30:
        chosen = chosen[:10] + random.Random(0).sample(chosen[10:], min(20, len(chosen) - 10))
    for (name, _, style), a, b in chosen[:show]:
        print("=====", name, style, a[0], "->", b[0])
        print("\n".join(unified(a, b)[:30]))


def stability(binary, jobs, runs):
    """List each job that gives more than one result in RUNS runs."""

    def results(job):
        _, text, style = job
        return job, {convert(binary, text, style) for _ in range(runs)}

    with ThreadPoolExecutor(os.cpu_count()) as ex:
        bad = [job for job, found in ex.map(results, jobs) if len(found) > 1]
    print(f"stable check: {len(jobs)} jobs, {runs} runs each, unstable jobs {len(bad)}")
    for name, _, style in bad:
        print(f"  unstable: {name} {style}")
    return bad


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter, usage=argparse.SUPPRESS
    )
    parser.add_argument("old")
    parser.add_argument("new")
    parser.add_argument("--show", type=int, default=30)
    parser.add_argument("--variants", action="store_true")
    parser.add_argument("--stable", type=int, metavar="RUNS")
    parser.add_argument("--mermaid", default=os.path.join(ROOT, "mermaid"))
    args = parser.parse_args()
    for binary in (args.old, args.new):
        if not os.access(binary, os.X_OK):
            parser.error(f"not an executable file: {binary}")
    if not os.path.isdir(os.path.join(args.mermaid, "packages/mermaid/src/docs/syntax")):
        parser.error(
            f"no Mermaid docs in {args.mermaid}. To get them, run in the repository:"
            " git clone --depth 1 https://github.com/mermaid-js/mermaid mermaid"
        )

    cases = collect_cases(args.mermaid, args.variants or args.stable)
    jobs = [(name, text, style) for name, text in cases for style in STYLES]
    same, unstable, diffs = compare(args.old, args.new, jobs)
    logs = sum(map(stderr_only, diffs))
    print(f"inputs {len(cases)}, jobs {len(jobs)}, equal {same}")
    print(f"different stdout or exit code {len(diffs) - logs}, different stderr only {logs}")
    print(f"unstable jobs with an equal result: {len(unstable)}")
    report(args.new, diffs, args.show)
    bad = stability(args.new, jobs, args.stable) if args.stable else []
    sys.exit(1 if diffs or bad else 0)


if __name__ == "__main__":
    main()
