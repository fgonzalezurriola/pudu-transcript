"""Record a Colab sidecar's verified build inputs alongside its binary."""

import argparse
import hashlib
import importlib.metadata
import json
from pathlib import Path
import sys


def digest(path):
    with Path(path).open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("source", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    pins = dict(
        line.split("=", 1)
        for line in (root / "sidecars.lock").read_text().splitlines()
        if line and not line.startswith("#")
    )
    import PyInstaller

    commit = (args.source / ".pudu-source-commit").read_text().strip()
    colab_version = importlib.metadata.version("google-colab-cli")
    python_version = ".".join(map(str, sys.version_info[:3]))
    if (commit != pins["COLAB_CLI_COMMIT"]
            or python_version != pins["PYTHON_BUILD_VERSION"]
            or PyInstaller.__version__ != pins["PYINSTALLER_VERSION"]
            or colab_version != pins["COLAB_BUILD_VERSION"]):
        raise SystemExit("Colab build inputs do not match sidecars.lock")
    manifest = {
        "schema": 1,
        "target": "x86_64-linux",
        "source_commit": commit,
        "colab_version": colab_version,
        "python_version": python_version,
        "pyinstaller_version": PyInstaller.__version__,
        "sha256": digest(args.binary),
        "entrypoint_sha256": digest(root / "packaging/colab_entry.py"),
        "requirements_sha256": digest(root / "packaging/pyinstaller-requirements.txt"),
        "dependency_lock_sha256": digest(args.source / "uv.lock"),
    }
    args.binary.with_suffix(".build.json").write_text(
        json.dumps(manifest, indent=2) + "\n"
    )


if __name__ == "__main__":
    main()
