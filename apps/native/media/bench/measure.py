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


def play(helper, source, fps):
    """Decodes for the player as fast as it can: frames, distinct frames, and
    how long a second of video took (under 1.0 keeps up)."""
    width, height = 1280, 720
    size = width * height * 4
    started = time.time()
    process = subprocess.Popen(
        [helper, "video", source, "0", str(width), str(height), str(fps), "0"],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    frames = distinct = 0
    previous = None
    while True:
        frame = process.stdout.read(size)
        if len(frame) < size:
            break
        frames += 1
        if frame != previous:
            distinct += 1
        previous = frame
    process.wait()
    seconds = time.time() - started
    video_seconds = frames / fps
    return {
        "frames": frames,
        "distinct": distinct,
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


def ssim(ffmpeg, first, second):
    log = subprocess.run(
        [
            ffmpeg,
            "-hide_banner",
            "-i",
            first,
            "-i",
            second,
            "-lavfi",
            "[0:v]setpts=PTS-STARTPTS[a];[1:v]setpts=PTS-STARTPTS[b];[a][b]ssim",
            "-f",
            "null",
            "-",
        ],
        capture_output=True,
        text=True,
    ).stderr
    match = re.search(r"SSIM .*All:([0-9.]+)", log)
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
            row[f"{label}_play"] = play(helper, source, fps)
            row[f"{label}_decoder"] = decoder(helper, source)
        row["ssim_old_vs_new"] = ssim(
            ffmpeg, os.path.join(out, f"{name}.old.mp4"), os.path.join(out, f"{name}.new.mp4")
        )
        print("RESULT " + json.dumps(row), flush=True)
        rows.append(row)
    with open(os.path.join(out, "speed.json"), "w") as file:
        json.dump(rows, file, indent=1)


if __name__ == "__main__":
    main(*sys.argv[1:])
