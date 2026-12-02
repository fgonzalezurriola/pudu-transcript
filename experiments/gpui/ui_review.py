#!/usr/bin/env python3
"""Capture the GPUI frontend's states in a private Sway session with offline sidecars.

Each scenario launches the app with the mock sidecars, drives it with the
keyboard and the virtual pointer, and saves screenshots to the output folder.
"""

import argparse
from pathlib import Path
import shutil
import subprocess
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
for_window [app_id="^xdg-desktop-portal-gtk$"] floating enable, resize set width 760 px height 560 px, move position 260 170
for_window [app_id="^org.gnome.Nautilus$"] floating enable, resize set width 560 px height {height} px, move position 720 0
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


def at(args, x, y):
    """Window coordinates on the virtual pointer's 1280x900 extent."""
    width, height = (int(value) for value in args.size.split("x"))
    return x * 1280 // width, y * 900 // height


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


def private_bus(display, root):
    """A session bus for the review, so portals and file managers it starts
    draw in the headless compositor instead of the person's desktop."""
    home = root / "home"
    portals = home / ".config" / "xdg-desktop-portal"
    portals.mkdir(parents=True)
    (portals / "portals.conf").write_text("[preferred]\ndefault=gtk\n")
    environment = display.env | {
        "HOME": str(home),
        "XDG_CONFIG_HOME": str(home / ".config"),
        "XDG_DATA_HOME": str(home / ".local/share"),
        "XDG_CACHE_HOME": str(home / ".cache"),
        "XDG_STATE_HOME": str(home / ".local/state"),
        "XDG_CURRENT_DESKTOP": "pudu-review",
        "GTK_THEME": "Adwaita",
    }
    environment.pop("DBUS_SESSION_BUS_ADDRESS", None)
    bus = subprocess.Popen(
        ["dbus-daemon", "--session", "--nofork", "--print-address=1"],
        env=environment, stdout=subprocess.PIPE, text=True,
    )
    address = bus.stdout.readline().strip()
    display.env["DBUS_SESSION_BUS_ADDRESS"] = address
    return bus, environment | {"DBUS_SESSION_BUS_ADDRESS": address}


def scenario_native(display, binary, work, out, args):
    """The portal's file chooser and a drag from Nautilus, in a 1280x900 session."""
    work.mkdir()
    files = media(work, "elegido en el diálogo.mp3", "arrastrado 1.m4a", "arrastrado 2.mp4")
    bus, environment = args.bus
    with display.launch(binary, work) as (app, _):
        sleep(3)
        display.command('[app_id="pudu-transcript"] resize set width 720 px height 900 px, move position 0 0')
        key(display, "-M", "ctrl", "-k", "o", "-m", "ctrl")
        sleep(3)
        shot(display, out, "native-chooser")
        key(display, "-M", "ctrl", "-k", "l", "-m", "ctrl")
        key(display, "-d", "4", files[0])
        sleep(0.5)
        # The dialog is centered at 260,170 by the Sway rule; press Open.
        display.click((971, 192))
        sleep(1.5)
        shot(display, out, "native-chosen")
        subprocess.run(
            ["gsettings", "set", "org.gnome.nautilus.preferences", "default-folder-viewer", "list-view"],
            env=environment, check=False,
        )
        nautilus = subprocess.Popen(
            ["nautilus", "--new-window", str(Path(files[1]).parent)],
            env=environment, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        try:
            sleep(4)
            # The list view sorts by name: "arrastrado 1", "arrastrado 2",
            # then the file already queued. Select the first two rows.
            x, y = 850, 126
            display.click((x, y))
            sleep(0.4)
            key(display, "-M", "shift", "-k", "Down", "-m", "shift")
            sleep(0.5)
            shot(display, out, "native-nautilus")
            display.mouse("p", (x, y))
            target = (360, 300)
            for step in range(1, 21):
                display.mouse("m", (x + step * (target[0] - x) // 20, y + step * (target[1] - y) // 20))
                sleep(0.03)
            # GPUI reads the offered paths when the drag enters; the next
            # motion event draws the drop target.
            sleep(0.4)
            display.mouse("m", (target[0] + 4, target[1] + 2))
            sleep(0.4)
            shot(display, out, "native-dragging")
            display.mouse("r", target)
            sleep(1.5)
            shot(display, out, "native-dropped")
            # Drag over the drop zone and back out: the highlight must clear.
            display.mouse("p", (x, 230))
            for step in range(1, 21):
                display.mouse("m", (x + step * (target[0] - x) // 20, 230 + step * (target[1] - 230) // 20))
                sleep(0.03)
            sleep(0.6)
            for step in range(1, 11):
                display.mouse("m", (target[0], target[1] + step * 30))
                sleep(0.03)
            sleep(0.6)
            shot(display, out, "native-drag-left")
            display.mouse("r", (1000, 600))
            sleep(0.6)
        finally:
            nautilus.terminate()


def scenario_live_colab(display, binary, work, out, args):
    """Real sidecars, network and Colab: a local recording and a short video
    link in one queue, with the spoken language detected."""
    import os
    work.mkdir()
    # The Colab CLI keeps its sign-in under ~/.config/colab-cli.
    (work / ".config").mkdir()
    (work / ".config" / "colab-cli").symlink_to(Path.home() / ".config" / "colab-cli")
    music = work / "Music"
    music.mkdir()
    recording = music / args.audio.name
    shutil.copy(args.audio, recording)
    root = Path(__file__).resolve().parents[2] / "sidecars"
    sidecars = next(root.glob("*-linux"))
    with display.launch(
        binary, work, str(recording), PUDU_TRANSCRIPT_COLAB_PATH=str(sidecars / "colab"),
        PUDU_TRANSCRIPT_YT_DLP_PATH=str(sidecars / "yt-dlp"),
        PUDU_TRANSCRIPT_DENO_PATH=str(sidecars / "deno"), http_proxy="", https_proxy="",
        PATH=os.environ["PATH"],
    ) as (app, _):
        sleep(5)
        key(display, "-M", "ctrl", "-k", "l", "-m", "ctrl")
        key(display, "-d", "4", args.video)
        key(display, "-M", "ctrl", "-k", "Return", "-m", "ctrl")
        sleep(10)
        # Choose "Detect automatically" in the spoken-language selector.
        display.click(at(args, 214, 387))
        sleep(0.8)
        key(display, "-d", "4", "Detect")
        sleep(0.5)
        shot(display, out, "live-colab-language")
        key(display, "-k", "Return")
        sleep(0.8)
        shot(display, out, "live-colab-queued")
        display.click(at(args, 214, 559))
        transcripts = lambda: [
            *music.glob("*.txt"), *(work / "Downloads").glob("*.txt"),
        ]
        sleep(20)
        shot(display, out, "live-colab-running")
        wait_for(display, lambda: len(transcripts()) >= 2, seconds=1500)
        # Releasing the runtime follows the last transcript.
        sleep(45)
        shot(display, out, "live-colab-finished")
        for path in transcripts():
            print(f"{path.name}: {path.read_text().strip()[:300]}", flush=True)


def scenario_close(display, binary, work, out, args):
    """Closing the window during a run cancels it, releases the runtime and
    then closes the window."""
    work.mkdir()
    files = media(work, "larga.mp3", "otra.mp3")
    with display.launch(
        binary, work, *files, PUDU_BENCH_JOB_SECONDS="30", PUDU_BENCH_STOP_SECONDS="3",
    ) as (app, _):
        sleep(1.2)
        key(display, "-M", "ctrl", "-k", "Return", "-m", "ctrl")
        wait_for(display, lambda: (work / "transcribing").exists())
        sleep(0.5)
        display.command('[app_id="pudu-transcript"] kill')
        sleep(1)
        shot(display, out, "close-releasing")
        code = app.wait(timeout=60)
        calls = (work / "calls").read_text()
        print(f"exit {code}; stops: {calls.count('colab stop')}", flush=True)
        if code != 0 or calls.count("colab stop") != 1:
            raise RuntimeError(f"Unexpected close: exit {code}\n{calls}")


SCENARIOS = {
    "close": scenario_close,
    "live-colab": scenario_live_colab,
    "native": scenario_native,
    "live-links": scenario_live_links,
    "empty": scenario_empty,
    "queue": scenario_queue,
    "failures": scenario_failures,
    "paste": scenario_paste,
}

# Scenarios that need nothing beyond the release build, Sway and the mock
# sidecars. native needs Nautilus and a portal; live-links needs the network;
# live-colab takes a Colab T4, which is scarce, so it only runs when named.
OFFLINE = ["empty", "queue", "failures", "paste", "close"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "scenarios", nargs="*", default=OFFLINE, choices=list(SCENARIOS),
        help="Offline scenarios by default; name live-colab to use a Colab GPU",
    )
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
    parser.add_argument("--audio", type=Path, help="Recording for live-colab")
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
    args.bus = private_bus(display, root)
    try:
        for name in args.scenarios:
            SCENARIOS[name](display, args.binary.resolve(), root / name, out, args)
    finally:
        args.bus[0].terminate()
        display.close()
        if args.keep_session:
            print(root)
        else:
            shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    main()
