# Pudu Transcript with GPUI

This desktop prototype is on `experiment/gpui`, based on `7920855`. It uses Zed's GPUI 0.2.2 and GPUI Component 0.5.1. The latter supplies the URL input, language selector and window controls. The Rust job runner, CLI, localization, model and language options, file picker, and job status reducer are shared with Dioxus.

```sh
cargo run --release --locked --manifest-path experiments/gpui/Cargo.toml
```

Dioxus runs with `cargo run --release --locked` at the repository root. The separate manifests let Cargo resolve the frontends independently. GPUI 0.2.2 pins `cocoa` to 0.26.0, while Dioxus's dependency tree requires 0.26.1. Keep the experiment's lockfile when building. The `xattr` version used by GPUI's dependency tree also needs the older `libc` in this lockfile.

## Results

Ryzen 5 4600H, integrated Radeon Renoir, Mesa 26.3.1, CachyOS x86-64, Sway 1.12 Headless at 60 Hz, Rust 1.97.0. Dioxus 0.7.9 used WebKitGTK 2.54.3. Both desktop clients opened the same AMD render node.

| Metric | Dioxus | GPUI | GPUI delta |
| --- | ---: | ---: | ---: |
| Visible startup, median | 784 ms | 321 ms | −59% |
| Visible startup, p95 | 816 ms | 348 ms | −57% |
| Idle app PSS, median | 348.9 MiB | 58.7 MiB | −83% |
| Source switch, median | 57 ms | 30 ms | −47% |
| Source switch, p95 | 70 ms | 38 ms | −46% |
| Idle CPU, median | 12.9% | 0.5% | −12.4 pp |
| CPU at 10 source switches/s, median | 40.2% | 4.0% | −36.2 pp |
| Release executable | 9.42 MiB | 39.06 MiB | 4.15× |
| Release executable, stripped | 6.92 MiB | 28.60 MiB | 4.13× |

[Raw data](benchmark-results.json) contains 20 measured launches and 400 source switches per frontend. The largest desktop gain was about 290 MiB less PSS. A switch saved about 27 ms on this setup. The visual layout and controls differ, so the latency numbers compare these two versions of Pudu Transcript under Sway and include both frontends' UI behavior. The measurements cover desktop work, with Whisper and Colab shared by both versions.

Eight more launches per frontend used the bundled Colab CLI, yt-dlp and Deno from the local distribution. Their real version checks raised median startup to **2.27 s on Dioxus and 1.82 s on GPUI**. GPUI still saved about 455 ms, or 20% of the total in this configuration. PSS remained 357.8 MiB versus 62.9 MiB. [Raw data with bundled sidecars](benchmark-bundled.json).

## Reproduce the Linux benchmark

Build both release binaries with the same toolchain.

```sh
cargo build --release --locked
CARGO_TARGET_DIR=target/gpui cargo build --release --locked --manifest-path experiments/gpui/Cargo.toml
```

Install or provide Sway, `grim`, Python 3 with Pillow and psutil, `strip`, a C compiler and the Wayland development tools. The smoke test also uses `wtype`. Build the virtual pointer against the pinned [wlr-virtual-pointer protocol](https://github.com/swaywm/wlr-protocols/blob/b010a03648b88d143236de193bddbfea0c08bc84/unstable/wlr-virtual-pointer-unstable-v1.xml).

```sh
curl -fsSL https://raw.githubusercontent.com/swaywm/wlr-protocols/b010a03648b88d143236de193bddbfea0c08bc84/unstable/wlr-virtual-pointer-unstable-v1.xml -o target/virtual-pointer.xml
wayland-scanner client-header target/virtual-pointer.xml target/virtual-pointer.h
wayland-scanner private-code target/virtual-pointer.xml target/virtual-pointer.c
cc -O2 -Wall -Wextra -Werror -Itarget experiments/gpui/bench-pointer.c \
  target/virtual-pointer.c -lwayland-client -o target/bench-pointer

python experiments/gpui/benchmark.py target/release/pudu-transcript \
  target/gpui/release/pudu-transcript-gpui --samples 20 --clicks 20 \
  --drm /dev/dri/renderD129 --gpu-driver /usr/share/vulkan/icd.d/radeon_icd.json \
  --output target/benchmark-results.json
```

Use the renderer node and ICD file for your GPU. `--sway` accepts a path to the compositor executable. `--artifacts` takes a new directory and keeps logs and screenshots. Run with `--smoke-only` for the scripted transcription checks. Add `--sidecar-dir path/to/libexec` to include real version checks in startup timing.

The script starts a private Sway headless session at 1280×900 and centers each app in an 1100×780 window. It discards two warmups per frontend, alternates which frontend runs first, and starts a new process with a temporary home for each sample. This is a warm filesystem-cache test. Loopback stays available for Dioxus's HTTP and WebSocket transport. The benchmark's proxy rejects the remote Google Fonts request immediately. The launch and usage tests use mock sidecars so local credentials, Colab, and the network are outside the measurement.

- Startup measures process launch to visible mascot and selected source tab, using screenshots of the composited output.
- Memory is PSS for the main process and its descendants, including Dioxus's WebKit processes. It does not count compositor or GPU memory.
- Source switching drives 20 real pointer clicks at 10 Hz between Local File and Video Link after the app settles. Latency is measured from dispatch until the captured content matches the target state. The compositor refresh, screenshot overhead and the UI's transitions contribute to the result.
- CPU is process-tree CPU time divided by elapsed time, as a percentage of one logical core. Idle CPU is sampled over two seconds before the interactions.
- Executable sizes are measured with and without `strip --strip-all`. Dioxus loads GTK and WebKitGTK from the system.

## Functional checks

Both release suites passed 30 Rust tests, and `languages --json` produced identical output. The desktop checks drove the real job runner through a URL transcription with offline sidecars, opened the published transcript, and cancelled a running job. GPUI waited for cleanup before exiting on window close and kept the window visible with instructions when the fixture reported a cleanup failure. In the same Sway session, Dioxus hid the window during cleanup, stayed running three seconds after successful cleanup, and kept the window hidden when cleanup failed.

Validation was on Linux Wayland with the URL input. The native file chooser, Windows and macOS packages, and a live Colab transcription remain unverified.

## Size-optimized GPUI build

The experimental crate provides a `release-small` profile. It uses `opt-level = "s"`, full LTO, one codegen unit and symbol stripping. The build trades a longer link for code size while retaining PIE and panic unwinding. [Cargo profile settings](https://doc.rust-lang.org/cargo/reference/profiles.html).

| GPUI build on Linux x86-64 | Executable | Executable with gzip |
| --- | ---: | ---: |
| Standard release | 39.06 MiB | 12.35 MiB |
| Standard release, stripped | 28.60 MiB | 10.94 MiB |
| Size profile with ThinLTO | 20.06 MiB | 7.66 MiB |
| Size profile with full LTO | 17.48 MiB | 7.52 MiB |

The selected full-LTO build is 39% smaller than the standard stripped release. ThinLTO is an alternative for development builds where link time matters. The table uses executable bytes and `gzip -n -c` output, with sidecars excluded. Only Linux was measured.

With the same Colab CLI, yt-dlp and Deno in a Linux `.tar.gz` payload, the result was 144.0 MiB for Dioxus, 153.1 MiB for standard GPUI and 148.3 MiB for compact GPUI. The compact build cuts the download by 4.8 MiB versus standard GPUI. This archive test includes only the executable and the three sidecars.

In eight paired launches per profile, visible startup medians were 321 ms for standard release and 325 ms for the compact build. Median source switching was 30 ms across 160 clicks per profile. The median within-pair reduction in idle PSS was 6.4 MiB. The launch sample is too small to judge outliers. Both builds passed the simulated desktop job checks with the same GPUI view and compositor settings. [Raw data](benchmark-size-profile.json).

Build it alongside the normal `release` profile to compare them.

```sh
CARGO_TARGET_DIR=target/gpui-small cargo build --profile release-small --locked \
  --manifest-path experiments/gpui/Cargo.toml
target/gpui-small/release-small/pudu-transcript-gpui
```

Use the same benchmark setup as above and pass `--gpui-baseline` so both binaries are exercised with the GPUI layout.

```sh
python experiments/gpui/benchmark.py target/gpui/release/pudu-transcript-gpui \
  target/gpui-small/release-small/pudu-transcript-gpui --gpui-baseline \
  --samples 8 --clicks 20 --drm /dev/dri/renderD129 \
  --gpu-driver /usr/share/vulkan/icd.d/radeon_icd.json \
  --output target/benchmark-size-profile.json
```
