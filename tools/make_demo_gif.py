"""Record docs/demo.gif from IVRed's scripted demo mode.

The app is built with the test harness and started as
`ivred --demo <image> <frames_dir>`: it plays a fixed sequence on a fake
support ticket (drop, OCR, untick and re-tick a match, Export) and saves
every frame with egui's own screenshot command, at a virtual 15 fps.
This script renders the fixture, runs the app and turns the frames into a
looping GIF with one shared, optimised palette.

Build first:  cargo build --release --features harness
Usage:        python tools/make_demo_gif.py [path/to/ivred.exe]
"""

import os
import shutil
import subprocess
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_demo  # noqa: E402  (fixture renderer, fake data only)

WORK = ROOT / "test-data" / "demo"
OUT = ROOT / "docs" / "demo.gif"
FPS = 15
MAX_WIDTH = 900
COLOURS = 96
FINAL_PAUSE_MS = 1500


def default_exe():
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    if not target.is_absolute():
        target = ROOT / target
    return target / "release" / "ivred.exe"


def record(exe):
    shutil.rmtree(WORK, ignore_errors=True)
    frames = WORK / "frames"
    frames.mkdir(parents=True)
    fixture = WORK / "support-ticket.png"
    make_demo.render("light", compact=True).save(fixture)
    subprocess.run([str(exe), "--demo", str(fixture), str(frames)], check=True, timeout=300)
    paths = sorted(frames.glob("frame_*.png"))
    if not paths:
        raise SystemExit("no frames recorded: was the exe built with --features harness?")
    return paths


def frame_durations(n):
    # GIF delays are in 1/100 s: alternate 70/60/70 ms to average 1/15 s.
    return [(70, 60, 70)[i % 3] for i in range(n)]


def build_gif(paths):
    frames = [Image.open(p).convert("RGB") for p in paths]
    if frames[0].width > MAX_WIDTH:
        h = round(frames[0].height * MAX_WIDTH / frames[0].width)
        frames = [f.resize((MAX_WIDTH, h), Image.LANCZOS) for f in frames]
    durations = frame_durations(len(frames))
    durations[-1] += FINAL_PAUSE_MS

    # Merge identical consecutive frames (held poses) into one longer frame.
    merged, times = [frames[0]], [durations[0]]
    for f, d in zip(frames[1:], durations[1:]):
        if f.tobytes() == merged[-1].tobytes():
            times[-1] += d
        else:
            merged.append(f)
            times.append(d)

    # One palette for the whole animation, from a sample of frames, so
    # colours don't flicker between frames. No dithering: the UI is flat.
    step = max(1, len(merged) // 12)
    sample = merged[::step]
    strip = Image.new("RGB", (sample[0].width, sample[0].height * len(sample)))
    for i, f in enumerate(sample):
        strip.paste(f, (0, i * f.height))
    palette = strip.quantize(COLOURS, method=Image.Quantize.MEDIANCUT)
    quant = [f.quantize(palette=palette, dither=Image.Dither.NONE) for f in merged]

    OUT.parent.mkdir(exist_ok=True)
    quant[0].save(OUT, save_all=True, append_images=quant[1:], duration=times, loop=0, optimize=True, disposal=1)
    total = sum(times) / 1000
    size = OUT.stat().st_size / 1e6
    print(f"wrote {OUT.relative_to(ROOT)}: {merged[0].width}x{merged[0].height}, {len(merged)} frames "
          f"({len(paths)} recorded), {total:.1f} s, {size:.2f} MB")


def main():
    exe = Path(sys.argv[1]) if len(sys.argv) > 1 else default_exe()
    build_gif(record(exe))


if __name__ == "__main__":
    main()
