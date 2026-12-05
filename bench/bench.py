#!/usr/bin/env python3
"""Benchmark spellr-rs against spellr-iyi and the Ruby original.

Corpora are directories to check. Pass them as label=path; the Ruby
repository next to this crate is the default corpus.

    python3 bench/bench.py --corpus ruby=../spellr \
        --corpus synth300=/tmp/synth300 --corpus synth1200=/tmp/synth1200
"""

import argparse
import statistics
import subprocess
import time
from pathlib import Path


def measure(command, cwd, runs):
    subprocess.run(command, cwd=cwd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    times = []
    for _ in range(runs):
        start = time.perf_counter()
        subprocess.run(command, cwd=cwd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        times.append((time.perf_counter() - start) * 1000)
    return min(times), statistics.median(times)


def main():
    root = Path(__file__).resolve().parent.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", type=int, default=11)
    parser.add_argument(
        "--corpus",
        action="append",
        default=[],
        metavar="LABEL=PATH",
        help="a directory to check (repeatable)",
    )
    parser.add_argument("--rust", default=str(root / "target" / "release" / "spellr"))
    parser.add_argument("--iyi", default=str(root.parent / "spellr-iyi" / "spellr-bin"))
    parser.add_argument(
        "--ruby",
        default=str(root.parent / "spellr" / "exe" / "spellr"),
        help="path to the Ruby executable (run with `ruby`)",
    )
    args = parser.parse_args()

    if args.corpus:
        corpora = []
        for entry in args.corpus:
            label, _, path = entry.partition("=")
            corpora.append((label, str(Path(path).resolve())))
    else:
        corpora = [("ruby", str((root.parent / "spellr").resolve()))]

    implementations = [
        ("rust", [args.rust]),
        ("iyi", [args.iyi]),
        ("ruby", ["ruby", args.ruby]),
    ]
    modes = [("serial", ["--no-parallel"]), ("parallel", ["--parallel"])]

    print(f"{'corpus':<12} {'mode':<9} {'impl':<6} {'min ms':>8} {'median ms':>10}")
    for label, path in corpora:
        for mode, mode_args in modes:
            for name, base in implementations:
                if name != "ruby" and not Path(base[0]).is_file():
                    print(f"{label:<12} {mode:<9} {name:<6} {'missing':>8}")
                    continue
                command = base + ["--quiet"] + mode_args
                minimum, median = measure(command, path, args.runs)
                print(
                    f"{label:<12} {mode:<9} {name:<6} {minimum:>8.1f} {median:>10.1f}"
                )


if __name__ == "__main__":
    main()
