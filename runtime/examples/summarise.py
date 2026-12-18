"""Summarise run-profile.sh logs. Times in ms, memory in GiB."""
import math
import sys
from pathlib import Path
from statistics import mean, median

root = Path(sys.argv[1])


def rows(file, tag):
    return [list(map(float, line.split()[1:])) for line in file.read_text().splitlines()
            if line.startswith(tag + " ")]


def runs(case, mode):
    return [root / f"{case}-{mode}-{i}" for i in range(1, 4)]


def summary(case, mode):
    trials = []
    opens, firsts, peaks = [], [], []
    for file in runs(case, mode):
        samples = rows(file, "process" if mode == "plugin" else "sample")
        assert len(samples) == 12, file
        trials.append([s[1] for s in samples[4:]])
        opens.append(rows(file, "open")[0][0])
        firsts.append(samples[0][1] + samples[1][1])
        peaks.append(next(int(line.split()[0]) for line in file.with_suffix(".time")
                          .read_text().splitlines() if "peak memory footprint" in line))
    flat = sorted(sum(trials, []))
    means = list(map(mean, trials))
    return [mean(flat), min(means), max(means), median(flat),
            flat[math.ceil(len(flat) * .95) - 1], median(opens), median(firsts),
            max(peaks) / 2**30]


def commands(mode, count):
    totals = []
    host = []
    for file in runs("1920-hq-1", mode):
        cmds = rows(file, "cmd")
        assert len(cmds) == 1 + count * 11
        totals.extend(cmds[-8*count:])
        host.extend(zip(*[[r[0] for r in rows(file, tag)[-8:]]
                          for tag in ("input", "pad", "crop", "output")]))
    print(mode, "host", *[round(mean(v), 3) for v in zip(*host)])
    for i in range(count):
        a, b, c = map(mean, zip(*totals[i::count]))
        print(mode, i, *[round(t, 3) for t in (a+b, a, b, c)])


if __name__ == "__main__":
    print("case mode mean min_run max_run median p95 open first_pair peak")
    for width in [1920, 3840]:
        for tier in ["hq", "balanced", "fast"]:
            for k in [1, 3]:
                case = f"{width}-{tier}-{k}"
                reference = None
                for mode in ["bare", "step", "plugin"]:
                    for file in runs(case, mode):
                        probe = [s[2] for s in rows(file, "sample")[4:]]
                        if reference is None:
                            reference = probe
                        assert reference == probe, file
                    print(case, mode, *[f"{x:.2f}" for x in summary(case, mode)])
    print("split", summary("1920-hq-1", "split"))
    for mode, count in [("bare", 1), ("step", 6), ("split", 15)]:
        commands(mode, count)
    for file in sorted(root.glob("stage-*.log")):
        trials = {}
        for line in file.read_text().splitlines():
            if line.startswith("trial "):
                _, stage, label, j, ms = line.split()
                if int(j) >= 3:
                    trials.setdefault(label, []).append(float(ms))
        for label, values in trials.items():
            assert len(values) == 20
            print(file.stem, label, round(median(values), 3), round(mean(values), 3))
    for file in sorted(root.glob("memory-*")):
        print(file.name, "Metal GiB", round(rows(file, "metal_bytes")[0][0] / 2**30, 3))
