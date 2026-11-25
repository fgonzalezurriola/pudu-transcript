#!/usr/bin/env python3
"""Compare the Pudu desktop frontends in a private Wayland session."""

import argparse
from contextlib import contextmanager
from dataclasses import dataclass
from io import BytesIO
import json
import math
import os
from pathlib import Path
import socket
from statistics import median
import struct
import subprocess as sp
import tempfile
from time import perf_counter, sleep

from PIL import Image, ImageChops
import psutil


@dataclass(frozen=True)
class Layout:
    # Absolute coordinates on the 1280x900 output with a centered 1100x780 window.
    tabs: tuple[tuple[int, int], tuple[int, int]]
    logo: tuple[int, int, int, int]
    initial_tab: tuple[int, int, int, int]
    source_content: tuple[int, int, int, int]
    url_field: tuple[int, int]
    submit: tuple[int, int]
    cancel: tuple[int, int]
    open_file: tuple[int, int]
    # Bright pixels the selected source tab shows once the window is ready.
    tab_pixels: int = 400


LAYOUTS = {
    "Dioxus": Layout(
        tabs=((480, 489), (802, 489)),
        logo=(604, 184, 74, 52),
        initial_tab=(360, 482, 40, 16),
        source_content=(381, 540, 150, 59),
        url_field=(591, 556),
        submit=(640, 815),
        cancel=(640, 555),
        open_file=(640, 553),
    ),
    # The queue layout: the empty queue's heading stands in for the mascot,
    # and the selected tab has a dark background with a light label.
    "GPUI": Layout(
        tabs=((215, 190), (392, 190)),
        logo=(750, 408, 190, 18),
        initial_tab=(212, 182, 40, 16),
        source_content=(130, 225, 300, 70),
        url_field=(305, 260),
        submit=(305, 662),
        cancel=(1120, 144),
        open_file=(1000, 255),
        tab_pixels=40,
    ),
    # The single-job GPUI prototype in commit a573218.
    "GPUI prototype": Layout(
        tabs=((490, 403), (780, 403)),
        logo=(604, 184, 74, 52),
        initial_tab=(410, 397, 40, 16),
        source_content=(425, 439, 300, 60),
        url_field=(591, 444),
        submit=(640, 650),
        cancel=(640, 621),
        open_file=(640, 645),
    ),
}


SWAY_CONFIG = """
output HEADLESS-1 resolution 1280x900 bg #204056 solid_color
default_border pixel 0
default_floating_border pixel 0
focus_follows_mouse no
seat seat0 fallback true
for_window [app_id="^pudu-transcript(-gpui)?$"] floating enable, resize set width 1100 px height 780 px, move position center
"""


class Display:
    def __init__(self, root, sway, pointer, drm, gpu_driver):
        self.env = os.environ.copy()
        for key in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK", "G_MESSAGES_DEBUG"):
            self.env.pop(key, None)
        runtime = root / "run"
        runtime.mkdir(mode=0o700)
        self.env.update(
            XDG_RUNTIME_DIR=str(runtime),
            GDK_BACKEND="wayland",
            GTK_THEME="Adwaita:dark",
            LANG="C.UTF-8",
            LC_ALL="C.UTF-8",
            # Allow Dioxus's local HTTP and WebSocket servers, fail the remote font
            # request immediately, and avoid external network traffic in the run.
            http_proxy="http://127.0.0.1:9",
            https_proxy="http://127.0.0.1:9",
            no_proxy="localhost,127.0.0.1",
        )
        if gpu_driver:
            self.env["VK_DRIVER_FILES"] = gpu_driver
        config = root / "sway.conf"
        config.write_text(SWAY_CONFIG)
        with (root / "sway.log").open("wb") as log:
            self.compositor = sp.Popen(
                [sway, "-c", str(config)],
                env=self.env | {
                    "WLR_BACKENDS": "headless",
                    "WLR_HEADLESS_OUTPUTS": "1",
                    "WLR_RENDERER": "gles2",
                    "WLR_RENDER_DRM_DEVICE": drm,
                },
                stdout=log,
                stderr=sp.STDOUT,
            )
        try:
            self.ipc = self.wait(lambda: next(runtime.glob("sway-ipc.*.sock"), None))
            wayland = self.wait(lambda: next(
                (path for path in runtime.glob("wayland-*") if path.is_socket()), None
            ))
            self.env["WAYLAND_DISPLAY"] = wayland.name
            self.pointer = sp.Popen(
                [str(pointer)], env=self.env, text=True, stdin=sp.PIPE, stdout=sp.PIPE,
            )
            if self.pointer.stdout.readline().strip() != "ready":
                raise RuntimeError("Virtual Wayland pointer failed to initialize")
        except Exception:
            self.close()
            raise RuntimeError((root / "sway.log").read_text()) from None

    def close(self):
        if hasattr(self, "pointer"):
            self.pointer.stdin.close()
            stop(self.pointer)
        stop(self.compositor)

    def command(self, command):
        payload = command.encode()
        with socket.socket(socket.AF_UNIX) as ipc:
            ipc.settimeout(2)
            ipc.connect(str(self.ipc))
            ipc.sendall(struct.pack("=6sII", b"i3-ipc", len(payload), 0) + payload)
            with ipc.makefile("rb") as reply:
                magic, length, _ = struct.unpack("=6sII", reply.read(14))
                assert magic == b"i3-ipc"
                results = json.loads(reply.read(length))
        if not all(item["success"] for item in results):
            raise RuntimeError(f"{command}: {results}")

    def mouse(self, action, position):
        x, y = position
        self.pointer.stdin.write(f"{action} {x} {y}\n")
        self.pointer.stdin.flush()

    def click(self, position):
        self.mouse("c", position)

    def key(self, *args):
        sp.run(["wtype", *args], env=self.env, check=True, timeout=5)

    def frame(self, area=None):
        args = ["grim", "-t", "ppm"]
        if area is not None:
            x, y, w, h = area
            args.extend(["-g", f"{x},{y} {w}x{h}"])
        data = sp.check_output([*args, "-"], env=self.env, timeout=3)
        return Image.open(BytesIO(data)).convert("RGB")

    @staticmethod
    def wait(condition, seconds=10, interval=0.005):
        limit = perf_counter() + seconds
        while perf_counter() < limit:
            result = condition()
            if result:
                return result
            sleep(interval)
        raise TimeoutError("Timed out waiting for the expected desktop state")

    def ready(self, app, layout):
        def visible():
            if app.poll() is not None:
                raise RuntimeError(f"Application exited with code {app.returncode}")
            logo = self.frame(layout.logo).convert("L").histogram()
            if sum(logo[:40]) < 50 or sum(logo[200:]) < 40:
                return False
            tab = self.frame(layout.initial_tab).convert("L").histogram()
            return sum(tab[160:]) >= layout.tab_pixels

        self.wait(visible)

    @contextmanager
    def launch(self, binary, work, *arguments, **env):
        work.mkdir(exist_ok=True)
        for tool in ("colab", "deno", "yt-dlp", "xdg-open"):
            (work / tool).symlink_to(Path(__file__).with_name("mock-sidecar.py").resolve())
        with (work / "app.log").open("wb") as log:
            start = perf_counter()
            app = sp.Popen(
                [str(binary), *arguments],
                env=self.env | {
                    "HOME": str(work),
                    "XDG_CONFIG_HOME": str(work / ".config"),
                    "XDG_CACHE_HOME": str(work / ".cache"),
                    "XDG_STATE_HOME": str(work / ".local/state"),
                    "XDG_DATA_HOME": str(work / ".local/share"),
                    "PUDU_TRANSCRIPT_COLAB_PATH": str(work / "colab"),
                    "PUDU_TRANSCRIPT_YT_DLP_PATH": str(work / "yt-dlp"),
                    "PUDU_TRANSCRIPT_DENO_PATH": str(work / "deno"),
                    "PATH": f"{work}:{self.env['PATH']}",
                    **env,
                },
                stdout=log,
                stderr=sp.STDOUT,
            )
            try:
                yield app, start
            except Exception as error:
                self.frame().save(work.parent / f"{work.name}-failure.png")
                output = (work / "app.log").read_text(errors="replace")
                raise RuntimeError(f"{work.name}: {error}\n{output}") from error
            finally:
                if app.poll() is None:
                    self.command("kill")
                stop(app)


def stop(process):
    try:
        process.wait(timeout=0.5)
    except sp.TimeoutExpired:
        process.terminate()
        try:
            process.wait(timeout=2)
        except sp.TimeoutExpired:
            process.kill()
            process.wait()


def process_tree(pid):
    app = psutil.Process(pid)
    return [app, *app.children(recursive=True)]


def resident_memory(pid):
    return sum(process.memory_full_info().pss for process in process_tree(pid)) / (1024 * 1024)


def cpu_seconds(pid):
    return sum(times.user + times.system for times in (p.cpu_times() for p in process_tree(pid)))


def difference(left, right):
    # Mean absolute RGB difference, robust to caret blinking in the URL input.
    histogram = ImageChops.difference(left, right).histogram()
    return sum((i % 256) * count for i, count in enumerate(histogram)) / (3 * left.width * left.height)


def interactions(display, app, layout, count):
    reference = [display.frame(layout.source_content)]
    display.click(layout.tabs[1])
    sleep(0.35)
    reference.append(display.frame(layout.source_content))
    display.click(layout.tabs[0])
    sleep(0.35)
    gap = difference(*reference)
    if gap < 2:
        raise RuntimeError(f"Source switch did not change the captured region (difference {gap:.2f})")

    latencies = []
    cpu_before = cpu_seconds(app.pid)
    period_start = perf_counter()
    for index in range(count):
        target = (index + 1) % 2
        start = perf_counter()
        display.click(layout.tabs[target])

        def changed():
            actual = display.frame(layout.source_content)
            return difference(actual, reference[target]) < gap * 0.4

        display.wait(changed, seconds=2, interval=0)
        latencies.append(1000 * (perf_counter() - start))
        # Replay the same number of operations at a fixed 10 Hz when possible.
        sleep(max(0, period_start + (index + 1) * 0.1 - perf_counter()))
    elapsed = perf_counter() - period_start
    return latencies, 100 * (cpu_seconds(app.pid) - cpu_before) / elapsed


def scroll_bottom(display):
    for _ in range(3):
        display.mouse("d", (640, 753))
        sleep(0.25)


def smoke(display, binary, name, work, mode):
    if name == "GPUI":
        return "skipped: ui_review.py drives the GPUI queue"
    layout = LAYOUTS[name]
    job_seconds = "0.6" if mode == "success" else "15"
    with display.launch(
        binary, work, PUDU_BENCH_JOB_SECONDS=job_seconds,
        PUDU_BENCH_STOP_FAIL="1" if mode == "cleanup-warning" else "0",
    ) as (app, _):
        display.ready(app, layout)
        display.click(layout.tabs[1])
        sleep(0.2)
        display.click(layout.url_field)
        sleep(0.2)
        display.key("-s", "200", "-d", "25", "https://example.invalid/benchmark")
        sleep(0.25)
        display.click(layout.submit)
        display.wait(lambda: (work / "transcribing").exists())
        trace = work / "calls"
        target = work / "Downloads/benchmark-input.txt"
        if mode == "success":
            display.wait(target.exists)
            assert target.read_text() == "Benchmark transcript.\n"
            display.wait(lambda: "colab stop" in trace.read_text())
            sleep(0.25)
        else:
            if mode == "cancel":
                scroll_bottom(display)
                display.frame().save(work.parent / f"{work.name}-running.png")
                display.click(layout.cancel)
            else:
                display.command("kill")
            display.wait(lambda: "colab stop" in trace.read_text(), seconds=5)
            sleep(0.25)
            assert not target.exists(), "Cancelled job published output"
        if mode in ("success", "cleanup-warning"):
            scroll_bottom(display)
        frame = display.frame()
        frame.save(work.parent / f"{work.name}.png")
        if mode == "success":
            display.click(layout.open_file)
            display.wait(lambda: "xdg-open" in trace.read_text())
        if mode == "cleanup-warning":
            assert app.poll() is None, "Cleanup warning window closed"
            colors = frame.crop((270, 100, 1010, 830)).getcolors(740 * 730)
            if sum(count for count, (red, green, _) in colors if red > green + 22) <= 30:
                if name == "Dioxus" and frame.getpixel((640, 450)) == frame.getpixel((10, 10)):
                    return "fixture reported cleanup failure, window remained hidden"
                raise AssertionError("Cleanup warning was not visible")
        if mode == "close":
            assert frame.getpixel((640, 450)) == frame.getpixel((10, 10)), "Window stayed visible"
            try:
                assert app.wait(timeout=3) == 0
            except sp.TimeoutExpired:
                if name != "Dioxus":
                    raise
                return "window hidden and cleanup ran, process still alive after 3 s"
    return "OK"


def percentile(values, fraction):
    return sorted(values)[math.ceil(len(values) * fraction) - 1]


def run(args, root):
    binaries = {args.baseline_layout: args.baseline.resolve(), "GPUI": args.gpui.resolve()}
    if args.gpui_baseline:
        binaries = {"GPUI release": args.baseline.resolve(), "GPUI release-small": args.gpui.resolve()}
    layouts = {name: LAYOUTS["GPUI" if args.gpui_baseline else name] for name in binaries}
    display = Display(root, args.sway, args.pointer.resolve(), args.drm, args.gpu_driver)
    try:
        if args.smoke_only:
            for name in binaries:
                for mode in ("success", "cancel", "close", "cleanup-warning"):
                    status = smoke(
                        display, binaries[name], "GPUI" if args.gpui_baseline else name,
                        root / f"{name}-{mode}", mode,
                    )
                    print(f"{name} {mode}: {status}", flush=True)
            return

        sidecars = {}
        if args.sidecar_dir:
            for name, tool in (("COLAB", "colab"), ("YT_DLP", "yt-dlp"), ("DENO", "deno")):
                path = (args.sidecar_dir / tool).resolve()
                if not path.is_file() or not os.access(path, os.X_OK):
                    raise ValueError(f"Missing executable: {path}")
                sidecars[f"PUDU_TRANSCRIPT_{name}_PATH"] = str(path)

        rows = []
        sizes = {}
        for name, binary in binaries.items():
            stripped = root / f"{name}-stripped"
            sp.run(["strip", "--strip-all", "-o", stripped, binary], check=True)
            sizes[name] = {
                "release_bytes": binary.stat().st_size,
                "stripped_bytes": stripped.stat().st_size,
            }
        for index in range(args.samples + 2):
            order = list(binaries) if index % 2 == 0 else list(reversed(binaries))
            for name in order:
                work = root / f"{name}-{index}"
                with display.launch(binaries[name], work, **sidecars) as (app, start):
                    display.ready(app, layouts[name])
                    ready_ms = 1000 * (perf_counter() - start)
                    sleep(0.5)
                    pss = resident_memory(app.pid)
                    cpu_before = cpu_seconds(app.pid)
                    t = perf_counter()
                    sleep(2)
                    idle = 100 * (cpu_seconds(app.pid) - cpu_before) / (perf_counter() - t)
                    if index < 2:
                        continue
                    latencies, active = interactions(display, app, layouts[name], args.clicks)
                    rows.append({
                        "frontend": name,
                        "start_ms": ready_ms,
                        "pss_mib": pss,
                        "idle_cpu_pct": idle,
                        "active_cpu_pct": active,
                        "switch_ms": latencies,
                    })
                    print(f"{name} {index - 1}/{args.samples}  {ready_ms:.0f} ms  {pss:.1f} MiB", flush=True)

        summary = {}
        for name in binaries:
            subset = [row for row in rows if row["frontend"] == name]
            switches = [latency for row in subset for latency in row["switch_ms"]]
            summary[name] = {
                **sizes[name],
                "start_ms_median": median(row["start_ms"] for row in subset),
                "start_ms_p95": percentile([row["start_ms"] for row in subset], 0.95),
                "pss_mib_median": median(row["pss_mib"] for row in subset),
                "idle_cpu_pct_median": median(row["idle_cpu_pct"] for row in subset),
                "active_cpu_pct_median": median(row["active_cpu_pct"] for row in subset),
                "switch_ms_median": median(switches),
                "switch_ms_p95": percentile(switches, 0.95),
            }
        print(json.dumps(summary, indent=2))
        args.output.write_text(json.dumps({"summary": summary, "samples": rows}, indent=2) + "\n")
    finally:
        display.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path, help="Dioxus binary, or GPUI release with --gpui-baseline")
    parser.add_argument("gpui", type=Path)
    parser.add_argument("--gpui-baseline", action="store_true", help="Compare two GPUI build profiles")
    parser.add_argument("--baseline-layout", default="Dioxus", choices=["Dioxus", "GPUI prototype"],
                        help="Layout of the baseline binary")
    parser.add_argument("--sway", default="sway")
    parser.add_argument("--pointer", type=Path, default=Path("target/bench-pointer"))
    parser.add_argument("--drm", default="/dev/dri/renderD128")
    parser.add_argument("--gpu-driver", help="Optional Vulkan ICD file for the desktop client")
    parser.add_argument("--samples", type=int, default=12)
    parser.add_argument("--clicks", type=int, default=20)
    parser.add_argument("--output", type=Path, default=Path("benchmark-results.json"))
    parser.add_argument("--artifacts", type=Path, help="Keep the private session's logs and screenshots")
    parser.add_argument("--smoke-only", action="store_true", help="Exercise the job lifecycle with offline sidecars")
    parser.add_argument("--sidecar-dir", type=Path, help="Use these bundled sidecars for version checks only")
    args = parser.parse_args()
    if args.samples < 1 or args.clicks < 1:
        parser.error("--samples and --clicks must be positive")
    if args.artifacts:
        args.artifacts = args.artifacts.resolve()
        args.artifacts.mkdir()
        run(args, args.artifacts)
    else:
        with tempfile.TemporaryDirectory(prefix="pudu-desktop-bench-") as directory:
            run(args, Path(directory))


if __name__ == "__main__":
    main()
