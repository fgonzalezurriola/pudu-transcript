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

if tool == "yt-dlp":
    path = Path(args[args.index("--output") + 1]).with_name("benchmark-input.wav")
    path.write_bytes(b"offline benchmark fixture")
    print(path)
elif tool == "colab":
    operation = args[0]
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
    elif operation == "stop" and os.environ.get("PUDU_BENCH_STOP_FAIL") == "1":
        sys.exit("fixture cannot release the session")
elif tool == "xdg-open":
    assert Path(args[0]).read_text() == "Benchmark transcript.\n"
