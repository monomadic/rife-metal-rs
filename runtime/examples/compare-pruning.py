"""Alternate individual calls on warm engines. Run from the repo root."""
import os
import subprocess
import sys
from contextlib import ExitStack
from pathlib import Path
from statistics import mean, median

BACKENDS = ("graph", "pruned")
if "--prep" in sys.argv:
    BACKENDS = ("graph", "combined", "prep", "combined-prep")
elif "--resize" in sys.argv:
    BACKENDS += ("resize-first", "combined")
RUNTIME = "target/release/examples/profile"
PLUGIN = "abner-plugins/rife-metal/target/release/examples/profile_plugin"


def compare(root, mode, width, tier, phases, n):
    case = f"{mode}-{width}-{tier}-{phases}"
    args = [PLUGIN if mode == "plugin" else RUNTIME,
            str(width), tier, str(phases), str(n), mode]
    paths = [root / f"{case}-{backend}" for backend in BACKENDS]
    with ExitStack() as stack:
        children = []
        files = []
        for backend, path in zip(BACKENDS, paths):
            files.append(stack.enter_context(path.open("x")))
            env = dict(os.environ, RIFE_PROFILE_PACED="1", RIFE_METAL_BACKEND=backend)
            child = stack.enter_context(subprocess.Popen(
                args, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True))
            children.append(child)
            for line in child.stdout:
                files[-1].write(line)
                if line.startswith("ready "):
                    break
            else:
                raise RuntimeError(f"{case} failed to initialise")
        for i in range(n + 4):
            # Balance first position for each of the four fixture frames.
            order = [0, 1] if (i + i // 4) % 2 == 0 else [1, 0]
            if len(BACKENDS) == 4:
                # Balanced Latin square. Each fixture visits every position
                # and every backend precedes every other equally often.
                row = (i + i // 4) % 4
                order = [(row + offset) % 4 for offset in (0, 1, 3, 2)]
            for j in order:
                child = children[j]
                child.stdin.write("\n")
                child.stdin.flush()
                for line in child.stdout:
                    files[j].write(line)
                    if line.startswith("ready "):
                        break
        for child in children:
            if child.wait() != 0:
                raise RuntimeError(case)

    logs = [p.read_text().splitlines() for p in paths]
    probes = [[s.split()[3] for s in log if s.startswith("sample ")] for log in logs]
    assert all(len(v) == n + 4 and v == probes[0] for v in probes)
    if mode == "split":
        # Skip prime and three warmups. Command indices exclude accumulations.
        commands = [[sum(map(float, s.split()[1:3])) for s in log if s.startswith("cmd ")]
                    for log in logs]
        assert all(len(v) == 1 + 15 * (n + 3) for v in commands)
        report(f"{case}-prep", n, [v[-15*n::15] for v in commands])
        for stage, index in enumerate((1, 3, 6, 9, 12)):
            report(f"{case}-stage{stage}", n, [v[-15*n+index::15] for v in commands])
    else:
        tag = "process " if mode == "plugin" else "sample "
        report(case, n, [[float(s.split()[2]) for s in log if s.startswith(tag)][4:]
                         for log in logs])


def report(case, n, values):
    for j in range(1, len(values)):
        paired(case, n, values[0], values[j], BACKENDS[0], BACKENDS[j])
    if len(values) == 4:
        paired(case, n, values[1], values[3], BACKENDS[1], BACKENDS[3])


def paired(case, n, a, b, baseline, candidate):
    assert len(a) == len(b) == n
    deltas = [x-y for x, y in zip(a, b)]
    print(case, baseline, candidate, n, f"means {mean(a):.3f} {mean(b):.3f}",
          f"medians {median(a):.3f} {median(b):.3f}",
          f"paired median saving {median(deltas):.3f}",
          f"wins {sum(v > 0 for v in deltas)}",
          f"throughput {(mean(a)/mean(b)-1)*100:.2f}%", flush=True)


if __name__ == "__main__":
    root = Path(sys.argv[1])
    root.mkdir()
    os.environ.setdefault("RIFE_METAL_RESOURCES", str(Path("target/release").resolve()))
    if "--confirm" in sys.argv:
        compare(root, "plugin", 1920, "hq", 1, 128)
        if "--prep" in sys.argv:
            # Isolate the incremental effect without four 4K models resident.
            BACKENDS = ("combined", "combined-prep")
            compare(root, "plugin", 3840, "hq", 1, 64)
        sys.exit(0)
    for mode in ["plugin", "split", "bare"]:
        compare(root, mode, 1920, "hq", 1, 64)
    compare(root, "plugin", 1920, "hq", 3, 32 if len(BACKENDS) == 4 else 24)
    for width in [1920, 3840]:
        for tier in ["hq", "balanced", "fast"]:
            if (width, tier) != (1920, "hq"):
                compare(root, "plugin", width, tier, 1, 32)
