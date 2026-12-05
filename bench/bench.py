#!/usr/bin/env python3
"""Benchmark spellr-rs against spellr-iyi and the Ruby original.

Corpora are directories to check. Pass them as label=path; the Ruby
repository next to this crate is the default corpus.

    python3 bench/bench.py --corpus ruby=../spellr --synth
"""

import argparse
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

SYNTHETIC_BODY = """class Example
  attr_reader :value

  def initialize(value)
    @value = value
  end

  def perform(options = {})
    return unless valid?
    result = compute(@value)
    # explain the behaviour of this method carefully
    result
  end

  private

  def compute(input)
    input.to_s.upcase.reverse
  end
end
"""

# Kept alive so the temporary corpora are removed when the process exits.
SYNTHETIC_DIRS = []


def synthetic_corpus(count):
    directory = tempfile.TemporaryDirectory(prefix=f"spellr-synth-{count}-")
    SYNTHETIC_DIRS.append(directory)
    root = Path(directory.name)
    for index in range(count):
        (root / f"f{index}.rb").write_text(SYNTHETIC_BODY, encoding="utf-8")
    return root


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
    parser.add_argument(
        "--synth",
        action="store_true",
        help="also benchmark generated 300- and 1,200-file corpora",
    )
    args = parser.parse_args()

    if args.corpus:
        corpora = []
        for entry in args.corpus:
            label, _, path = entry.partition("=")
            corpora.append((label, str(Path(path).resolve())))
    else:
        corpora = [("ruby", str((root.parent / "spellr").resolve()))]

    if args.synth:
        corpora.append(("synth300", str(synthetic_corpus(300))))
        corpora.append(("synth1200", str(synthetic_corpus(1200))))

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
