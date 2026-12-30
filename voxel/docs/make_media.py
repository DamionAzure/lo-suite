#!/usr/bin/env python3
"""Rebuilds every picture in docs/media from the demos. Needs cargo and ffmpeg.

    python3 docs/make_media.py            # from the voxel/ folder; add --log to keep what the demos print
"""
import subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MEDIA = ROOT / "docs" / "media"

# example -> [(clip name, frames per second, [frame prefixes, left to right])]
# Falling rain changes most of the picture every frame, so those two keep only some frames, to stay small.
THIN = {"rain": 6, "rain_battle": 5}
SCENES = {
    "drag": [("tree_drag", 10, ["grass", "snow"])],
    "cart": [("log_cart", 10, ["roped", "loose"])],
    "elements": [("elements", 10, ["storm", "pull"])],
    "mills": [("mills", 10, ["wind", "mill"])],
    "arms": [("cannon", 15, ["guns"]), ("bows", 15, ["bows"])],
    "blaze": [("blaze", 10, ["fire", "flood"])],
    "muskets": [("soldier", 15, ["one"]), ("firing_line", 12, ["line"]), ("battle", 10, ["battle"]),
                ("gale", 10, ["gale"]), ("rain_battle", 10, ["rain"])],
    "rain": [("rain", 12, ["storm"])],
    "fog": [("fog", 10, ["fog"])],
    "steam": [("steam_wheel", 10, ["works"]), ("boiler_burst", 10, ["burst"])],
}


def run(command, **more):
    return subprocess.run(command, check=True, cwd=ROOT, **more)


def gif(folder, name, fps, prefixes):
    inputs, chain, labels = [], [], []
    for i, prefix in enumerate(prefixes):
        inputs += ["-framerate", str(fps), "-i", f"{folder}/{prefix}-%03d.ppm"]
        # A white gap between panels placed side by side.
        chain.append(f"[{i}:v]pad=iw+4:ih:0:0:white[p{i}]" if i + 1 < len(prefixes) else f"[{i}:v]null[p{i}]")
        labels.append(f"[p{i}]")
    joined = "".join(labels) + (f"hstack=inputs={len(prefixes)}," if len(prefixes) > 1 else "")
    chain.append(joined + (f"fps={THIN[name]}," if name in THIN else "") + "scale=iw*2:ih*2:flags=neighbor,split[a][b]")
    chain.append("[a]palettegen=max_colors=160:stats_mode=full[pal]")
    # The last frame is held for two seconds. Lossless WebP is about 40% of the size of the same GIF.
    chain.append("[b][pal]paletteuse=dither=none,tpad=stop_mode=clone:stop_duration=1.9,format=bgra")
    run(["ffmpeg", "-v", "error", "-y", *inputs, "-filter_complex", ";".join(chain),
         "-c:v", "libwebp_anim", "-lossless", "1", "-loop", "0", str(MEDIA / f"{name}.webp")])


def main():
    MEDIA.mkdir(parents=True, exist_ok=True)
    run(["cargo", "build", "-q", "--release", "-p", "voxel-engine", "--features", "gpu", "--examples"])
    for example, gifs in SCENES.items():
        with tempfile.TemporaryDirectory() as folder:
            done = run(["cargo", "run", "-q", "--release", "-p", "voxel-engine", "--example", example, "--", folder],
                       capture_output=True, text=True)
            if "--log" in sys.argv:
                print(f"== {example}\n{done.stdout}")
            for name, fps, prefixes in gifs:
                gif(folder, name, fps, prefixes)
    # The GPU renderer: three stills of a tree tipping over, side by side.
    with tempfile.TemporaryDirectory() as folder:
        try:
            run(["cargo", "run", "-q", "--release", "-p", "voxel-engine", "--features", "gpu", "--example", "topple",
                 "--", f"{folder}/topple"])
            inputs = [x for i in range(3) for x in ("-i", f"{folder}/topple-{i}.ppm")]
            run(["ffmpeg", "-v", "error", "-y", *inputs, "-filter_complex", "hstack=inputs=3", str(MEDIA / "topple.png")])
        except subprocess.CalledProcessError:
            print("no GPU adapter: kept the old topple.png")


if __name__ == "__main__":
    main()
