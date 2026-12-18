"""Compare 1080p HQ 30→60 HEVC exports and CLI stats without lossy conversions."""
import argparse
import json
import subprocess
from contextlib import ExitStack
from fractions import Fraction
from pathlib import Path


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def inspect(movie, frames):
    info = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_packets",
        "-show_entries",
        "stream=codec_name,width,height,pix_fmt,time_base,duration,avg_frame_rate:packet=pts,duration",
        "-of", "json", movie,
    ]))
    stream, = info["streams"]
    require((stream["width"], stream["height"], stream["codec_name"], stream["pix_fmt"])
            == (1920, 1080, "hevc", "yuv420p"), f"{movie}: unexpected video format")
    require(Fraction(stream["avg_frame_rate"]) == 60, f"{movie}: wrong rate")
    require(abs(float(stream["duration"]) - frames / 60) < 1e-5, f"{movie}: wrong duration")
    tick = Fraction(stream["time_base"])
    packets = sorted(info["packets"], key=lambda p: p["pts"])
    require(len(packets) == frames, f"{movie}: wrong packet count")
    for i, packet in enumerate(packets):
        require(packet["pts"] * tick == Fraction(i, 60)
                and packet["duration"] * tick == Fraction(1, 60),
                f"{movie}: unexpected timestamp or duration at {i}")
    return video_hash(movie)


def video_hash(movie, *filters):
    return subprocess.check_output([
        "ffmpeg", "-v", "error", "-i", movie, "-map", "0:v:0", "-c:v", "copy",
        *filters, "-f", "hash", "-hash", "sha256", "-",
    ], text=True).strip()


def decoder(movie):
    return subprocess.Popen([
        "ffmpeg", "-v", "error", "-xerror", "-threads", "2", "-i", movie,
        "-map", "0:v:0", "-fps_mode", "passthrough", "-threads", "1",
        "-c:v", "rawvideo", "-pix_fmt", "+yuv420p", "-f", "rawvideo", "-",
    ], stdout=subprocess.PIPE)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("movies", type=Path, nargs="+", help="Graph first, then candidates")
    paths = parser.parse_args().movies
    require(len(paths) >= 2, "supply a baseline and at least one candidate")
    stats = [json.loads(p.with_suffix(".json").read_text()) for p in paths]
    n = stats[0]["input_frames"]
    require(n > 1, "empty input")
    for movie, row in zip(paths, stats):
        require(row["hardware_decode_verified"] and row["hardware_encode_required"],
                f"{movie}: missing hardware flags")
        require(row["input"] == stats[0]["input"] and row["tier"] == "hq"
                and row["codec"] == "hevc" and row["target_fps"] == "60"
                and row["input_nominal_fps"] == 30 and row["input_frames"] == n
                and row["output_frames"] == n*2 and row["copied_frames"] == n-1
                and row["generated_frames"] == n-1 and row["tail_frames"] == 2,
                f"{movie}: inconsistent timing or frame counts")
    hashes = [inspect(p, n*2) for p in paths]
    slices = [video_hash(p, "-bsf:v", "filter_units=pass_types=0-31") for p in paths]
    diffs = [{"different_frames": 0, "first_difference": None} for _ in paths[1:]]
    size = 1920*1080*3//2
    with ExitStack() as stack:
        children = [stack.enter_context(decoder(p)) for p in paths]
        for i in range(n*2):
            reference = children[0].stdout.read(size)
            require(len(reference) == size, f"short reference at {i}")
            for child, diff in zip(children[1:], diffs):
                frame = child.stdout.read(size)
                require(len(frame) == size, f"short candidate at {i}")
                if frame != reference:
                    if not diff["different_frames"]:
                        diff["first_difference"] = i
                    diff["different_frames"] += 1
        for child in children:
            require(not child.stdout.read(1), "unexpected additional frames")
            require(child.wait() == 0, "decoder failed")
    print(json.dumps({"frames_per_export": n*2, "decoded_bytes_per_export": size*n*2,
                      "video_payload_hashes": dict(zip((p.name for p in paths), hashes)),
                      "vcl_hashes": dict(zip((p.name for p in paths), slices)),
                      "compared_with": paths[0].name,
                      "results": dict(zip((p.name for p in paths[1:]), diffs))}, indent=2))
    require(not any(d["different_frames"] for d in diffs), "decoded video mismatch")


if __name__ == "__main__":
    main()
