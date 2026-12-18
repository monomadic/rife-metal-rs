"""Alternate individual calls on warm engines. Run from the repo root."""
import os
import subprocess
import sys
from contextlib import ExitStack
from pathlib import Path
from statistics import mean, median

BACKENDS = ("graph", "pruned")
downsample = "--downsample" in sys.argv
early = "--early" in sys.argv
if early:
    BACKENDS = ("graph", "early", "early-padded", "combined32-down842",
                "combined-early", "combined-early-padded")
elif downsample:
    BACKENDS = ("graph", "down84", "down842", "combined32-both",
                "combined32-down84", "combined32-down842")
elif "--warp" in sys.argv:
    BACKENDS = ("graph", "warp-side", "warp-both", "combined32", "combined32-side", "combined32-both")
elif "--gather" in sys.argv:
    BACKENDS = ("graph", "gather28", "gather32", "combined-prep", "combined28", "combined32")
elif "--prep" in sys.argv:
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
            if len(BACKENDS) == 6:
                row = (i + i // 4) % 6
                order = [(row + offset) % 6 for offset in (0, 1, 5, 2, 4, 3)]
            if len(BACKENDS) == 3:
                row = (i + i // 4) % 3
                order = [(row + offset) % 3 for offset in (0, 1, 2)]
                if (i // 4) % 2:
                    order.reverse()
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
        if os.environ.get("RIFE_PROFILE_PREPACKED"):
            assert all(len(v) == 1 + 16 * (n + 3) for v in commands)
            for backend, v in zip(BACKENDS, commands):
                print(backend, "gather", mean(v[-16*n+12::16]),
                      "prepacked graph", mean(v[-16*n+13::16]), flush=True)
            return
        # Stage output fusion probes both flow and mask rounding at open,
        # including at HQ. Keep those two commands outside phase timings.
        for backend, v in zip(BACKENDS, commands):
            probes = 2 if backend.endswith("output") or backend == "combined-phases" else 0
            assert len(v) == probes + 1 + 15 * (n + 3)
        report(f"{case}-prep", n, [v[-15*n::15] for v in commands])
        if "--output" in sys.argv or "--phases" in sys.argv:
            for label, indices in (("stages", (1, 3, 4, 6, 7, 9, 10, 12, 13)), ("final", (14,))):
                totals = [[sum(v[i+j] for j in indices)
                           for i in range(len(v)-15*n, len(v), 15)] for v in commands]
                report(f"{case}-{label}", n, totals)
        if downsample or "--warp" in sys.argv:
            warps = [[sum(v[i+j] for j in (2, 5, 8, 11))
                      for i in range(len(v)-15*n, len(v), 15)] for v in commands]
            report(f"{case}-warps", n, warps)
        for stage, index in enumerate((1, 3, 6, 9, 12)):
            report(f"{case}-stage{stage}", n, [v[-15*n+index::15] for v in commands])
    else:
        tag = "process " if mode == "plugin" else "sample "
        report(case, n, [[float(s.split()[2]) for s in log if s.startswith(tag)][4:]
                         for log in logs])


def sample_memory(root):
    for backend in BACKENDS:
        env = dict(os.environ, RIFE_METAL_BACKEND=backend)
        for width in ("1920", "3840"):
            log = subprocess.check_output(
                [RUNTIME, width, "hq", "1", "4", "bare"],
                env=dict(env, RIFE_PROFILE_MEMORY="1"), text=True)
            (root / f"memory-{width}-{backend}").write_text(log)
            print(width, backend, log.splitlines()[-1], flush=True)


def report(case, n, values):
    if len(values) in (3, 6):
        for start in range(0, len(values), 3):
            for a, b in ((start, start+1), (start, start+2), (start+1, start+2)):
                paired(case, n, values[a], values[b], BACKENDS[a], BACKENDS[b])
        return
    for j in range(1, len(values)):
        paired(case, n, values[0], values[j], BACKENDS[0], BACKENDS[j])
    if len(values) == 4:
        if "--matched" in sys.argv or "--phases" in sys.argv:
            paired(case, n, values[2], values[3], BACKENDS[2], BACKENDS[3])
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
    os.environ.pop("RIFE_PROFILE_PREPACKED", None)
    if "--phases" in sys.argv:
        BACKENDS = ("graph", "phases", "combined-output", "combined-phases")
        if "--fast" in sys.argv:
            for width in (1920, 3840):
                compare(root, "plugin", width, "fast", 1, 96)
            sys.exit(0)
        if "--memory" in sys.argv:
            sample_memory(root)
            sys.exit(0)
        if "--matched" in sys.argv:
            compare(root, "plugin", 1920, "hq", 1, 48)
            sys.exit(0)
        if "--confirm" in sys.argv:
            BACKENDS = BACKENDS[2:]
            compare(root, "plugin", 1920, "hq", 1, 96)
            sys.exit(0)
        compare(root, "plugin", 1920, "hq", 1, 48)
        compare(root, "split", 1920, "hq", 1, 32)
        compare(root, "bare", 1920, "hq", 1, 16)
        compare(root, "plugin", 1920, "hq", 3, 16)
        for width in (1920, 3840):
            for tier in ("balanced", "fast"):
                compare(root, "plugin", width, tier, 1, 32)
        compare(root, "plugin", 3840, "hq", 1, 32)
        sys.exit(0)
    if "--output" in sys.argv:
        if "--matched" in sys.argv:
            BACKENDS = ("graph", "output", "combined-early-padded", "combined-output")
            compare(root, "plugin", 1920, "hq", 1, 48)
            sys.exit(0)
        if "--confirm" in sys.argv:
            BACKENDS = ("combined-early-padded", "combined-stage-output",
                        "combined-final-warp", "combined-output")
            compare(root, "plugin", 1920, "hq", 1, 96)
            sys.exit(0)
        for base, prefix in (("graph", ""), ("combined-early-padded", "combined-")):
            BACKENDS = (base, prefix+"stage-output", prefix+"final-warp", prefix+"output")
            compare(root, "plugin", 1920, "hq", 1, 48)
            compare(root, "split", 1920, "hq", 1, 16)
            compare(root, "plugin", 1920, "hq", 3, 16)
            compare(root, "plugin", 3840, "hq", 1, 16)
            BACKENDS = (base, prefix+"prep-fusion", prefix+"final-warp", prefix+"output")
            for width in (1920, 3840):
                for tier in ("balanced", "fast"):
                    compare(root, "plugin", width, tier, 1, 32)
        sys.exit(0)
    if early or downsample or "--gather" in sys.argv or "--warp" in sys.argv:
        if "--combined-only" in sys.argv and (early or downsample or "--warp" in sys.argv):
            BACKENDS = BACKENDS[3:]
            if downsample and "--fast" in sys.argv:
                for width in (1920, 3840):
                    compare(root, "plugin", width, "fast", 1, 96)
            else:
                compare(root, "plugin", 1920, "hq", 1, 96)
            sys.exit(0)
        if "--controls" in sys.argv and "--gather" in sys.argv:
            sample_memory(root)
            BACKENDS = ("gather28", "gather32", "combined28", "combined32")
            os.environ["RIFE_PROFILE_PREPACKED"] = "1"
            compare(root, "split", 1920, "hq", 1, 32)
            sys.exit(0)
        compare(root, "plugin", 1920, "hq", 1, 48)
        if "--confirm" not in sys.argv:
            compare(root, "split", 1920, "hq", 1, 24)
            compare(root, "bare", 1920, "hq", 1, 24)
            compare(root, "plugin", 1920, "hq", 3, 24)
            for width in (1920, 3840):
                for tier in ("balanced", "fast"):
                    compare(root, "plugin", width, tier, 1, 24)
            # Three engines at a time to limit peak 4K HQ memory.
            for BACKENDS in (BACKENDS[:3], BACKENDS[3:]):
                compare(root, "plugin", 3840, "hq", 1, 24)
        sys.exit(0)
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
