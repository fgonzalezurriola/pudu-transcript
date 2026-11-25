#!/usr/bin/env python3
"""Capture the GPUI frontend's states in a private Sway session with offline sidecars.

Each scenario launches the app with the mock sidecars, drives it with the
keyboard and the virtual pointer, and saves screenshots to the output folder.
"""

import argparse
from pathlib import Path
import shutil
import sys
import tempfile
from time import sleep

sys.path.insert(0, str(Path(__file__).parent))
from benchmark import Display  # noqa: E402

SWAY_CONFIG = """
output HEADLESS-1 resolution {width}x{height} bg #204056 solid_color
default_border pixel 0
default_floating_border pixel 0
focus_follows_mouse no
seat seat0 fallback true
for_window [app_id="^pudu-transcript(-gpui)?$"] floating enable, resize set width {window_width} px height {window_height} px, move position 0 0
"""


def media(work, *names):
    folder = work / "Music"
    folder.mkdir(parents=True, exist_ok=True)
    paths = []
    for name in names:
        path = folder / name
        path.write_bytes(b"offline fixture")
        paths.append(str(path))
    return paths


def key(display, *args):
    # wtype uploads a keymap per call; GPUI can drop a key sent right after it.
    display.key("-s", "250", *args)


def wait_for(display, condition, seconds=10):
    display.wait(condition, seconds=seconds, interval=0.05)


def shot(display, out, name):
    sleep(0.4)
    display.frame().save(out / f"{name}.png")
    print(out / f"{name}.png", flush=True)


def scenario_empty(display, binary, work, out, args):
    with display.launch(binary, work) as (app, _):
        sleep(1.2)
        shot(display, out, "empty")


def scenario_queue(display, binary, work, out, args):
    """Files from the command line, links typed in, then a full run."""
    work.mkdir()
    files = media(work, "entrevista-cooperativa-2026-03-14.m4a", "clase 4 - termodinámica.mp4")
    with display.launch(binary, work, *files, PUDU_BENCH_JOB_SECONDS=args.job_seconds) as (app, _):
        sleep(1.2)
        shot(display, out, "files-queued")
        key(display, "-M", "ctrl", "-k", "l", "-m", "ctrl")
        sleep(0.3)
        key(display, "-d", "4", "https://www.youtube.com/playlist?list=PLmock\nhttps://www.youtube.com/watch?v=single&list=PLmock\nnot-a-link")
        sleep(0.3)
        shot(display, out, "links-typed")
        key(display, "-M", "ctrl", "-k", "Return", "-m", "ctrl")
        sleep(0.15)
        shot(display, out, "links-resolving")
        sleep(1.2)
        shot(display, out, "links-resolved")
        key(display, "-M", "ctrl", "-k", "Return", "-m", "ctrl")
        wait_for(display, lambda: (work / "transcribing").exists())
        shot(display, out, "running")
        sleep(float(args.job_seconds) * 2.2)
        shot(display, out, "running-later")
        wait_for(display, lambda: "colab stop" in (work / "calls").read_text(), seconds=120)
        sleep(0.5)
        shot(display, out, "finished")
        # Hover the third row to reveal its secondary actions. The virtual
        # pointer maps its coordinates onto a 1280x900 extent.
        width, height = (int(value) for value in args.size.split("x"))
        display.mouse("m", (700 * 1280 // width, 330 * 900 // height))
        sleep(0.4)
        shot(display, out, "finished-hover")


def scenario_failures(display, binary, work, out, args):
    """Spanish, a broken file, an unreadable link, and a runtime that will not stop."""
    work.mkdir()
    files = media(work, "charla-cooperativa.mp3", "grabación-dañada.wav")
    suffix = args.suffix
    with display.launch(
        binary, work, *files, LANGUAGE="es", PUDU_BENCH_JOB_SECONDS=args.job_seconds,
        PUDU_BENCH_FAIL_UPLOAD="dañada", PUDU_BENCH_STOP_FAIL="1",
        PUDU_TRANSCRIPT_THEME=args.theme,
    ) as (app, _):
        sleep(1.2)
        key(display, "-M", "ctrl", "-k", "l", "-m", "ctrl")
        key(display, "-d", "4", "https://invalid.example/nada\nhttps://www.youtube.com/watch?v=entrevista")
        key(display, "-M", "ctrl", "-k", "Return", "-m", "ctrl")
        sleep(1.2)
        shot(display, out, f"failures-queued{suffix}")
        key(display, "-M", "ctrl", "-k", "Return", "-m", "ctrl")
        wait_for(display, lambda: (work / "transcribing").exists())
        shot(display, out, f"failures-running{suffix}")
        wait_for(display, lambda: "colab stop" in (work / "calls").read_text(), seconds=120)
        sleep(0.6)
        shot(display, out, f"failures-finished{suffix}")


def scenario_paste(display, binary, work, out, args):
    """Ctrl+V outside the links box queues copied files and links."""
    import subprocess
    work.mkdir()
    files = media(work, "copiado desde el gestor.mp3")
    def copy(text):
        subprocess.Popen(["wl-copy"], env=display.env, stdin=subprocess.PIPE).communicate(text.encode())
        sleep(0.3)
    with display.launch(binary, work) as (app, _):
        sleep(1.2)
        copy("file://" + files[0].replace(" ", "%20") + "\n")
        key(display, "-M", "ctrl", "-k", "v", "-m", "ctrl")
        sleep(0.5)
        copy("Mira esto: https://www.youtube.com/watch?v=pegado y también https://www.youtube.com/playlist?list=PLmock")
        key(display, "-M", "ctrl", "-k", "v", "-m", "ctrl")
        sleep(1.5)
        shot(display, out, "paste")


def scenario_live_links(display, binary, work, out, args):
    """Real yt-dlp and network: a YouTube playlist and a video in a playlist."""
    import os
    root = Path(__file__).resolve().parents[2] / "sidecars"
    sidecars = next(root.glob("*-linux"))
    with display.launch(
        binary, work, PUDU_TRANSCRIPT_YT_DLP_PATH=str(sidecars / "yt-dlp"),
        PUDU_TRANSCRIPT_DENO_PATH=str(sidecars / "deno"), http_proxy="", https_proxy="",
        PATH=os.environ["PATH"],
    ) as (app, _):
        # The real yt-dlp's version check delays the first frame.
        sleep(5)
        key(display, "-M", "ctrl", "-k", "l", "-m", "ctrl")
        key(display, "-d", "4", args.playlist + "\n" + args.video)
        key(display, "-M", "ctrl", "-k", "Return", "-m", "ctrl")
        sleep(0.6)
        shot(display, out, "live-links-reading")
        sleep(8)
        shot(display, out, "live-links")


SCENARIOS = {
    "live-links": scenario_live_links,
    "empty": scenario_empty,
    "queue": scenario_queue,
    "failures": scenario_failures,
    "paste": scenario_paste,
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("scenarios", nargs="*", default=list(SCENARIOS))
    parser.add_argument("--sway", default="sway")
    parser.add_argument("--pointer", type=Path, default=Path("target/bench-pointer"))
    parser.add_argument("--drm", default="/dev/dri/renderD128")
    parser.add_argument("--gpu-driver")
    parser.add_argument("--size", default="1000x700")
    parser.add_argument("--job-seconds", default="2")
    parser.add_argument("--keep-session", action="store_true", help="Keep logs and fixtures")
    parser.add_argument("--theme", default="", help="Force light or dark")
    parser.add_argument("--suffix", default="", help="Appended to screenshot names")
    parser.add_argument("--playlist", default="https://www.youtube.com/playlist?list=PLPQHERn1vPbk")
    parser.add_argument("--video", default="https://www.youtube.com/watch?v=8vAPJgyoO9g&list=PLPQHERn1vPbk")
    args = parser.parse_args()
    width, height = (int(value) for value in args.size.split("x"))
    import benchmark
    benchmark.SWAY_CONFIG = SWAY_CONFIG.format(
        width=width, height=height, window_width=width, window_height=height
    )
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    # Wayland socket paths are limited to 108 bytes, so keep the session short.
    root = Path(tempfile.mkdtemp(prefix="pudu-ui-"))
    display = Display(root, args.sway, args.pointer.resolve(), args.drm, args.gpu_driver)
    try:
        for name in args.scenarios:
            SCENARIOS[name](display, args.binary.resolve(), root / name, out, args)
    finally:
        display.close()
        if args.keep_session:
            print(root)
        else:
            shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    main()
