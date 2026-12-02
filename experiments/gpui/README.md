# From Dioxus to GPUI

Pudu Transcript 0.4 replaced its Dioxus desktop app with one built on Zed's GPUI 0.2.2 and GPUI Component 0.5.1, which supplies the links box, language selector, buttons and window controls. The app's source is now under the repository's `src/`. This folder keeps the benchmark that compared the two frontends, its results, and the scripts that drive the app in a private Sway session.

The GPUI version was built on the `experiment/gpui` branch from `7920855`, the 0.3.0 release. Measurements below name the Dioxus build of 0.3.0 and the GPUI builds of that branch.

```sh
cargo run --release --locked
cargo run --release --locked -- ~/audio/*.m4a   # files passed here start in the queue
```

## The queue

Everything added to the queue is transcribed on **one** Colab runtime. The runner allocates the T4 and installs Whisper once, keeps the loaded model in the Colab kernel, and downloads the next link while the current source transcribes. Each source still gets its own `.txt` and its own outcome. A failed source does not stop the others.

- **Files**: drop files or a folder anywhere on the window, choose several with Ctrl+O, or paste copied files with Ctrl+V.
- **Links**: paste one or more links in the Links tab, one per line, and press Ctrl+Enter. Ctrl+V outside the box adds the links in the copied text. yt-dlp reads each link first, so the queue shows titles and durations. A playlist link adds its first 200 videos. A YouTube watch link with `list=` adds that one video, with a button to add the whole playlist. A playlist lists private and removed videos without a title, so the app reads each untitled video again and marks the unavailable ones before the run. In a live check, 7 of the 11 videos in a public YouTube playlist were private and were marked this way.
- **During a run**: skip any waiting or active item, cancel everything, and keep adding items for the next run. The window title shows `done/total`. The time left uses measured estimates and, for links, their known durations.
- **Afterwards**: open each transcript or its folder, retry failed items one by one or all at once, and clear finished items. Errors hide the sidecar command line; the item's details keep the full log. A runtime warning offers to copy the command it asks you to run.
- The window follows the system's light or dark appearance. `PUDU_TRANSCRIPT_THEME=light` or `dark` forces one. English and Spanish switch from the title bar. Below 860 px the panels stack.

![A running queue: two files done, a playlist video transcribing while the next one downloads](screenshots/queue-running.png)

| Spanish, with a failed upload, an unreadable link and a cleanup warning | A public YouTube playlist with private videos | Stacked layout in light mode |
| --- | --- | --- |
| ![](screenshots/queue-failures-es.png) | ![](screenshots/playlist-private-videos.png) | ![](screenshots/narrow-light-es.png) |

The screenshots come from `ui_review.py` with offline sidecars, except the playlist, which used the real yt-dlp.

The CLI shares the runner. `pudu-transcript transcribe a.mp3 b.m4a URL…` queues several sources, and `--playlist` expands playlist links. Without `--playlist`, a playlist link exits with code 2 and reports its size.

## Results

Ryzen 5 4600H, integrated Radeon Renoir, Mesa 26.3.1, CachyOS x86-64, Sway 1.12 Headless at 60 Hz, Rust 1.97.0. Dioxus 0.7.9 used WebKitGTK 2.54.3. Both desktop clients opened the same AMD render node.

### Queue interface

The queue interface was measured against the same Dioxus build in 20 launches and 400 switches between the Files and Links tabs per frontend. Its numbers match the single-job prototype below: the extra panels cost nothing measurable. Drawing the mascot from the 6 KB `favicon.svg` instead of decoding the 1254 px `logo.png` lowered idle PSS from the prototype's 58.7 MiB to 54.8 MiB.

| Metric | Dioxus | GPUI queue | GPUI delta |
| --- | ---: | ---: | ---: |
| Visible startup, median | 751 ms | 320 ms | −57% |
| Visible startup, p95 | 790 ms | 345 ms | −56% |
| Idle app PSS, median | 346.7 MiB | 54.8 MiB | −84% |
| Source switch, median | 58 ms | 29 ms | −50% |
| Source switch, p95 | 70 ms | 37 ms | −47% |
| Idle CPU, median | 11.9% | 1.0% | −10.9 pp |
| CPU at 10 source switches/s, median | 40.0% | 5.0% | −35.0 pp |
| Release executable | 9.59 MiB | 39.07 MiB | 4.07× |
| Release executable, stripped | 7.05 MiB | 28.48 MiB | 4.04× |

[Raw data](benchmark-queue.json). Startup is measured to the empty queue's heading and the selected Files tab.

### Single-job prototype

The first GPUI version had the same single-job layout as Dioxus.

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

Build both release binaries with the same toolchain: Dioxus from the `v0.3.0` tag, and GPUI from this checkout. The tables' "standard release" GPUI build used `opt-level = 3` without LTO; the repository's release profile is now the size profile described below, so override it to repeat that build.

```sh
git worktree add target/dioxus v0.3.0
cargo build --release --locked --manifest-path target/dioxus/Cargo.toml
CARGO_TARGET_DIR=target/gpui cargo build --release --locked \
  --config 'profile.release.opt-level=3' --config 'profile.release.lto=false' \
  --config 'profile.release.codegen-units=16' --config 'profile.release.strip="none"'
```

Install or provide Sway, `grim`, Python 3 with Pillow and psutil, `strip`, a C compiler and the Wayland development tools. The smoke test also uses `wtype`. Build the virtual pointer against the pinned [wlr-virtual-pointer protocol](https://github.com/swaywm/wlr-protocols/blob/b010a03648b88d143236de193bddbfea0c08bc84/unstable/wlr-virtual-pointer-unstable-v1.xml).

```sh
curl -fsSL https://raw.githubusercontent.com/swaywm/wlr-protocols/b010a03648b88d143236de193bddbfea0c08bc84/unstable/wlr-virtual-pointer-unstable-v1.xml -o target/virtual-pointer.xml
wayland-scanner client-header target/virtual-pointer.xml target/virtual-pointer.h
wayland-scanner private-code target/virtual-pointer.xml target/virtual-pointer.c
cc -O2 -Wall -Wextra -Werror -Itarget experiments/gpui/bench-pointer.c \
  target/virtual-pointer.c -lwayland-client -o target/bench-pointer

python experiments/gpui/benchmark.py target/dioxus/target/release/pudu-transcript \
  target/gpui/release/pudu-transcript --samples 20 --clicks 20 \
  --drm /dev/dri/renderD129 --gpu-driver /usr/share/vulkan/icd.d/radeon_icd.json \
  --output target/benchmark-results.json
```

Use the renderer node and ICD file for your GPU. `--sway` accepts a path to the compositor executable. `--artifacts` takes a new directory and keeps logs and screenshots. Run with `--smoke-only` for the Dioxus transcription checks; `ui_review.py` drives the GPUI queue. Add `--sidecar-dir path/to/libexec` to include real version checks in startup timing. Pass `--baseline-layout "GPUI prototype"` to compare against a build of commit `a573218`.

The script starts a private Sway headless session at 1280×900 and centers each app in an 1100×780 window. It discards two warmups per frontend, alternates which frontend runs first, and starts a new process with a temporary home for each sample. This is a warm filesystem-cache test. Loopback stays available for Dioxus's HTTP and WebSocket transport. The benchmark's proxy rejects the remote Google Fonts request immediately. The launch and usage tests use mock sidecars so local credentials, Colab, and the network are outside the measurement.

- Startup measures process launch to visible mascot and selected source tab, using screenshots of the composited output.
- Memory is PSS for the main process and its descendants, including Dioxus's WebKit processes. It does not count compositor or GPU memory.
- Source switching drives 20 real pointer clicks at 10 Hz between Local File and Video Link, or GPUI's Files and Links tabs, after the app settles. Latency is measured from dispatch until the captured content matches the target state. The compositor refresh, screenshot overhead and the UI's transitions contribute to the result.
- CPU is process-tree CPU time divided by elapsed time, as a percentage of one logical core. Idle CPU is sampled over two seconds before the interactions.
- Executable sizes are measured with and without `strip --strip-all`. Dioxus loads GTK and WebKitGTK from the system.

## Functional checks

The suite has 47 Rust tests. Fakes cover the queue runner: one allocation and one release for several sources, preparing the next source during a transcription, a failed source that does not stop the queue, a runtime failure that fails every unfinished source, skipping one source, and cancelling the queue. A fake `colab` script runs a two-source queue through the real Colab adapter and checks for one `new`, one `install`, two `upload` and one `stop`. The desktop queue's state has its own tests, as do link resolution and the CLI arguments.

`ui_review.py` starts a private Sway session with the mock sidecars, drives the release build with the keyboard, and saves screenshots. Its scenarios cover the empty window, files passed on the command line, typed links and a playlist, a full run, Spanish with a failed upload, an unreadable link and a runtime that cannot be released, Ctrl+V of a copied file and of text with links, and the stacked layout in light mode. `native` adds the portal's file chooser and a drag from Nautilus (run it with `--size 1280x900`); `live-links` and `live-colab` use the real sidecars and the network, and `live-colab` also uses Colab and its sign-in (`--audio` and `--video` choose the media). Without named scenarios the script runs only the offline ones: `empty`, `queue`, `failures`, `paste` and `close`. A live Colab run takes a T4; see [Live Colab checks](../../DEV.md#live-colab-checks) for the limit per release.

```sh
python experiments/gpui/ui_review.py target/release/pudu-transcript \
  target/ui-shots empty queue failures paste --size 1040x720 \
  --drm /dev/dri/renderD129 --gpu-driver /usr/share/vulkan/icd.d/radeon_icd.json
```

Two live two-source queues on 2026-11-25 reached Colab but never got a T4. Each ended in `allocating` after about 5 minutes 15 seconds with "Timed out waiting for Colab to confirm a T4 runtime". The queue gave both sources that error, made one named stop attempt, and warned the person to inspect active sessions. After the second run Colab assigned an unnamed T4 late; it was released by hand, as described in [`.scratch/colab-gpu-allocation/issues/02-late-assignment-leaves-an-unnamed-runtime.md`](../../.scratch/colab-gpu-allocation/issues/02-late-assignment-leaves-an-unnamed-runtime.md).

On 2026-11-26 the same command completed. `transcribe --json uno.mp3 dos.m4a` got a T4 from the Colab CLI's retried assign request, 2 minutes 40 seconds after the first one stalled, installed Whisper once, uploaded and transcribed both files on the same runtime, saved two transcripts, and released the session in about four minutes in total; `colab sessions` then listed no session. The second source's events skipped `allocating` and `installing`.

The same day, `ui_review.py live-colab` drove the release build through the window with the real sidecars: a Spanish recording and the 19-second YouTube video "Me at the zoo", with the spoken language set to *Detect automatically*. The first attempt failed in `allocating` after both 150-second assign requests timed out, and Colab then assigned an unnamed T4 late. With 300-second requests, the next attempt's first request was answered after 195 seconds. Both transcripts were saved, the Spanish one in Spanish and the English one in English, and `colab sessions` listed nothing afterwards. The issue file records the five live allocations.

The `native` scenario runs a private session bus with `xdg-desktop-portal-gtk`: Ctrl+O opens the portal's GTK file chooser, which queues the chosen file, and dragging two files from Nautilus onto the window queues both. The drop zone highlights while files are dragged over it and clears when they leave. GPUI 0.2.2 only repaints drag-over styles after a frame painted during a drag, so the view repaints when an external drag crosses the zone.

The fake `colab` covers the kernel restart and the per-source remote names. A test runs two generated transcription scripts in one Python namespace, as the Colab kernel does, with stand-ins for torch and Whisper: the model loads once and each remote input is deleted.

The `Desktop checks` workflow builds the release app on Windows and macOS, opens its window and uploads a screenshot.

## Size-optimized GPUI build

The repository's release profile is the size profile measured here, called `release-small` during the experiment. It uses `opt-level = "s"`, full LTO, one codegen unit and symbol stripping. The build trades a longer link for code size while retaining PIE and panic unwinding. [Cargo profile settings](https://doc.rust-lang.org/cargo/reference/profiles.html).

| GPUI build on Linux x86-64 | Executable | Executable with gzip |
| --- | ---: | ---: |
| Standard release | 39.06 MiB | 12.35 MiB |
| Standard release, stripped | 28.60 MiB | 10.94 MiB |
| Size profile with ThinLTO | 20.06 MiB | 7.66 MiB |
| Size profile with full LTO | 17.48 MiB | 7.52 MiB |

The selected full-LTO build is 39% smaller than the standard stripped release. ThinLTO is an alternative for development builds where link time matters. The table uses executable bytes and `gzip -n -c` output, with sidecars excluded. Only Linux was measured.

With the same Colab CLI, yt-dlp and Deno in a Linux `.tar.gz` payload, the result was 144.0 MiB for Dioxus, 153.1 MiB for standard GPUI and 148.3 MiB for compact GPUI. The compact build cuts the download by 4.8 MiB versus standard GPUI. This archive test includes only the executable and the three sidecars.

In eight paired launches per profile, visible startup medians were 321 ms for standard release and 325 ms for the compact build. Median source switching was 30 ms across 160 clicks per profile. The median within-pair reduction in idle PSS was 6.4 MiB. The launch sample is too small to judge outliers. Both builds passed the simulated desktop job checks with the same GPUI view and compositor settings. [Raw data](benchmark-size-profile.json).

Build it with `cargo build --release --locked`, next to the standard build from the benchmark section. Use the same benchmark setup and pass `--gpui-baseline` so both binaries are exercised with the GPUI layout.

```sh
python experiments/gpui/benchmark.py target/gpui/release/pudu-transcript \
  target/release/pudu-transcript --gpui-baseline \
  --samples 8 --clicks 20 --drm /dev/dri/renderD129 \
  --gpu-driver /usr/share/vulkan/icd.d/radeon_icd.json \
  --output target/benchmark-size-profile.json
```
