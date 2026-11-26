#!/usr/bin/env python3
"""Offline substitutes for the programs the real job pipeline invokes."""
import os
from pathlib import Path
import sys
import time

tool = Path(sys.argv[0]).name
args = sys.argv[1:]
if args[0] in ("version", "--version"):
    print(f"{tool} benchmark fixture")
    sys.exit()

with (Path.home() / "calls").open("a") as trace:
    print(tool, *args, file=trace)

if tool == "yt-dlp" and "--flat-playlist" in args:
    # Link metadata: a playlist URL expands to three videos.
    import json
    url = args[-1]
    time.sleep(float(os.environ.get("PUDU_BENCH_RESOLVE_SECONDS", "0.3")))
    if "invalid" in url and "benchmark" not in url:
        sys.exit("ERROR: [generic] Unsupported URL: " + url)
    playlist = "playlist?list=" in url or ("--yes-playlist" in args and "list=" in url)
    if playlist:
        titles = ["Clase 1: introducción a la termodinámica", "Clase 2: primera ley", "Clase 3: entropía y segunda ley"]
        for index, title in enumerate(titles, 1):
            print(json.dumps({
                "title": title, "duration": 2400 + 300 * index,
                "webpage_url": f"https://www.youtube.com/watch?v=lesson{index}",
                "playlist_title": "Termodinámica 2026", "playlist_count": len(titles),
            }))
    else:
        video = url.rsplit("v=", 1)[-1].split("&")[0] if "v=" in url else "benchmark"
        print(json.dumps({"title": f"Entrevista {video}" if video != "benchmark" else url.rstrip("/").rsplit("/", 1)[-1],
                          "duration": 1834, "webpage_url": url}))
elif tool == "yt-dlp":
    url = args[-1]
    name = url.rsplit("v=", 1)[-1].split("&")[0] if "v=" in url else "benchmark-input"
    path = Path(args[args.index("--output") + 1]).with_name(f"{name}.wav")
    path.write_bytes(b"offline benchmark fixture")
    print(path)
elif tool == "colab":
    operation = args[0]
    broken = os.environ.get("PUDU_BENCH_FAIL_UPLOAD")
    if operation == "upload" and broken and broken in args[3]:
        sys.exit("[colab] Upload failed: connection reset by peer")
    if operation == "exec":
        script = sys.stdin.read()
        if "PUDU_TRANSCRIPT_DURATION=" in script:
            print("PUDU_TRANSCRIPT_DURATION=120")
        else:
            assert 'language="es"' in script or '"es"' in script, script
            assert "large-v3-turbo" in script, script
            (Path.home() / "transcribing").touch()
            time.sleep(float(os.environ.get("PUDU_BENCH_JOB_SECONDS", "0.6")))
            print("PUDU_TRANSCRIPT_LANGUAGE=es")
    elif operation == "download":
        Path(args[-1]).write_text("Benchmark transcript.\n")
    elif operation == "stop":
        time.sleep(float(os.environ.get("PUDU_BENCH_STOP_SECONDS", "0")))
        if os.environ.get("PUDU_BENCH_STOP_FAIL") == "1":
            sys.exit("fixture cannot release the session")
elif tool == "xdg-open":
    assert Path(args[0]).read_text() == "Benchmark transcript.\n"
