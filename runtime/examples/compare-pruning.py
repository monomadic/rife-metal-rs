"""Alternate individual calls on two warm engines. Run from the repo root."""
import os
import subprocess
import sys
from contextlib import ExitStack
from pathlib import Path
from statistics import mean, median

BACKENDS = ("graph", "pruned")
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
    assert len(probes[0]) == n + 4 and probes[0] == probes[1]
    if mode == "split":
        # Task 0 command 12 is stage 4. Skip prime and three warmups.
        commands = [[sum(map(float, s.split()[1:3])) for s in log if s.startswith("cmd ")]
                    for log in logs]
        assert all(len(v) == 1 + 15 * (n + 3) for v in commands)
        a, b = [v[-15*n+12::15] for v in commands]
    else:
        tag = "process " if mode == "plugin" else "sample "
        a, b = [[float(s.split()[2]) for s in log if s.startswith(tag)][4:] for log in logs]
    assert len(a) == len(b) == n
    deltas = [x-y for x, y in zip(a, b)]
    print(case, n, f"means {mean(a):.3f} {mean(b):.3f}",
          f"medians {median(a):.3f} {median(b):.3f}",
          f"paired median saving {median(deltas):.3f}",
          f"wins {sum(v > 0 for v in deltas)}",
          f"throughput {(mean(a)/mean(b)-1)*100:.2f}%", flush=True)


if __name__ == "__main__":
    root = Path(sys.argv[1])
    root.mkdir()
    os.environ.setdefault("RIFE_METAL_RESOURCES", str(Path("target/release").resolve()))
    for mode in ["plugin", "split", "bare"]:
        compare(root, mode, 1920, "hq", 1, 64)
    compare(root, "plugin", 1920, "hq", 3, 24)
    for width in [1920, 3840]:
        for tier in ["hq", "balanced", "fast"]:
            if (width, tier) != (1920, "hq"):
                compare(root, "plugin", width, tier, 1, 32)
