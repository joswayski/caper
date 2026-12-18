"""Times one caper-media against another (.github/workflows/media-benchmark.yml).

python -I measure.py <full ffmpeg dir> <old helper> <new helper> <samples dir> <out dir>
"""

import ctypes
import ctypes.wintypes as wt
import json
import os
import re
import subprocess
import sys
import time


class Counters(ctypes.Structure):
    _fields_ = [
        ("cb", wt.DWORD),
        ("PageFaultCount", wt.DWORD),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
    ]


def peak_mb(process):
    counters = Counters()
    counters.cb = ctypes.sizeof(Counters)
    ctypes.windll.psapi.GetProcessMemoryInfo(int(process._handle), ctypes.byref(counters), counters.cb)
    return round(counters.PeakWorkingSetSize / 1e6)


# Also played through a stall: decoding falls behind, drops frames to keep up,
# and should bring them back once the machine is free again.
STALLED = "iphone_4k60_sdr.mov"
# Sample, upright output size, kbps, source fps.
SAMPLES = [
    ("Big_Buck_Bunny_1080_10s_30MB.mp4", 1920, 1080, 7500, 30),
    ("Jellyfish_1080_10s_30MB.mp4", 1920, 1080, 7500, 30),
    ("Sintel_1080_10s_10MB.mp4", 1920, 818, 6000, 30),
    ("phone_hdr_hevc_4k.mov", 1440, 2560, 8000, 30),
    ("iphone_4k60_sdr.mov", 2560, 1440, 12000, 60),
    ("iphone_4k60_hlg.mov", 2560, 1440, 12000, 60),
]


def transcode(helper, source, output, width, height, kbps):
    plan = json.dumps({"width": width, "height": height, "kbps": kbps, "audio_kbps": 128, "duration_ms": 10000})
    started = time.time()
    process = subprocess.Popen(
        [helper, "transcode", source, output, plan], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE
    )
    _, error = process.communicate()
    seconds = time.time() - started
    peak = peak_mb(process)
    if process.returncode != 0:
        return {"error": error.decode(errors="replace")[-300:]}
    return {"seconds": round(seconds, 2), "peak_mb": peak, "mb": round(os.path.getsize(output) / 1e6, 2)}


# The player's picture size.
WIDTH, HEIGHT = 1280, 720
# The stall: every core busy above normal priority for this long, from this
# far into the video, as when another program takes the machine for a moment.
STALL_SECONDS, STALL_AT = 1.5, 2


def busy(seconds):
    """One spinning process per core, above normal priority, for `seconds`."""
    spin = f"import time\nend = time.time() + {seconds}\nwhile time.time() < end:\n    pass\n"
    return [
        subprocess.Popen(
            [sys.executable, "-I", "-c", spin],
            creationflags=getattr(subprocess, "ABOVE_NORMAL_PRIORITY_CLASS", 0),
        )
        for _ in range(os.cpu_count() or 4)
    ]


def play(helper, source, fps, first=None, stall=False, log=None):
    """Decodes for the player as fast as it can: frames, distinct frames (in
    total and in each second of video), and how long a second of video took
    (under 1.0 keeps up). Saves the first picture to `first` and the helper's
    messages to `log`; `stall` takes every core away for a moment partway
    through."""
    size = WIDTH * HEIGHT * 4
    started = time.time()
    process = subprocess.Popen(
        [helper, "video", source, "0", str(WIDTH), str(HEIGHT), str(fps), "0"],
        stdout=subprocess.PIPE,
        stderr=open(log, "wb") if log else subprocess.DEVNULL,
        # caper-codecs.dll says why the graphics card does or does not shrink.
        env={**os.environ, "CAPER_CODECS_LOG": "1"} if log else None,
    )
    frames = distinct = 0
    per_second = []
    previous = None
    spinners = []
    while True:
        frame = process.stdout.read(size)
        if len(frame) < size:
            break
        frames += 1
        if frames == 1 and first:
            with open(first, "wb") as file:
                file.write(frame)
        if stall and frames == STALL_AT * fps:
            spinners = busy(STALL_SECONDS)
        if frame != previous:
            distinct += 1
            second = (frames - 1) // fps
            per_second += [0] * (second + 1 - len(per_second))
            per_second[second] += 1
        previous = frame
    process.wait()
    for spinner in spinners:
        spinner.wait()
    seconds = time.time() - started
    video_seconds = frames / fps
    return {
        "frames": frames,
        "distinct": distinct,
        "per_second": per_second,
        "seconds": round(seconds, 2),
        "per_video_second": round(seconds / max(video_seconds, 0.01), 2),
        "peak_mb": peak_mb(process),
    }


def decoder(helper, source):
    try:
        probe = json.loads(subprocess.run([helper, "probe", source], capture_output=True, timeout=120).stdout)
        return probe.get("video", {}).get("decoder")
    except Exception:  # noqa: BLE001 - a diagnostic only
        return None


def compare(ffmpeg, metric, first, second, raw=False):
    """SSIM or PSNR ("All", "average") between two videos, or two raw BGRA
    player pictures."""
    inputs = []
    for path in (first, second):
        if raw:
            inputs += ["-f", "rawvideo", "-pix_fmt", "bgra", "-s", f"{WIDTH}x{HEIGHT}"]
        inputs += ["-i", path]
    log = subprocess.run(
        [
            ffmpeg,
            "-hide_banner",
            *inputs,
            "-lavfi",
            f"[0:v]setpts=PTS-STARTPTS[a];[1:v]setpts=PTS-STARTPTS[b];[a][b]{metric}",
            "-f",
            "null",
            "-",
        ],
        capture_output=True,
        text=True,
    ).stderr
    match = re.search(r"(?:All|average):([0-9.]+|inf)", log)
    return float(match.group(1)) if match else None


def main(tools, old, new, samples, out):
    ffmpeg = os.path.join(tools, "ffmpeg.exe")
    os.makedirs(out, exist_ok=True)
    rows = []
    for name, width, height, kbps, fps in SAMPLES:
        source = os.path.join(samples, name)
        row = {"sample": name}
        for label, helper in (("old", old), ("new", new)):
            output = os.path.join(out, f"{name}.{label}.mp4")
            row[f"{label}_transcode"] = transcode(helper, source, output, width, height, kbps)
            row[f"{label}_play"] = play(
                helper,
                source,
                fps,
                os.path.join(out, f"{name}.{label}.bgra"),
                log=os.path.join(out, f"{name}.{label}.log"),
            )
            row[f"{label}_decoder"] = decoder(helper, source)
        videos = [os.path.join(out, f"{name}.{label}.mp4") for label in ("old", "new")]
        pictures = [os.path.join(out, f"{name}.{label}.bgra") for label in ("old", "new")]
        row["ssim_old_vs_new"] = compare(ffmpeg, "ssim", *videos)
        # The player's first picture: whether it looks the same.
        row["play_ssim"] = compare(ffmpeg, "ssim", *pictures, raw=True)
        row["play_psnr"] = compare(ffmpeg, "psnr", *pictures, raw=True)
        if name == STALLED:
            for label, helper in (("old", old), ("new", new)):
                row[f"{label}_stalled"] = play(helper, source, fps, stall=True)
        print("RESULT " + json.dumps(row), flush=True)
        rows.append(row)
    with open(os.path.join(out, "speed.json"), "w") as file:
        json.dump(rows, file, indent=1)


if __name__ == "__main__":
    main(*sys.argv[1:])
