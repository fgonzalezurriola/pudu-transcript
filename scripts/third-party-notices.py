#!/usr/bin/env python3
"""Write the license notices that ship with a Pudu Transcript package.

  rust OUT [--target TRIPLE]   Rust crates linked into the pudu-transcript executable
  python SITE_PACKAGES OUT     Python packages frozen into a PyInstaller sidecar
  notice OUT                   NOTICE naming every bundled program and its source

Only the standard library is used, so any Python 3.9+ can run it.
"""

import argparse
import email.parser
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense|authors)", re.I)
RULE = "-" * 78
MIT = """Copyright (c) <year> <copyright holders>

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


class Texts:
    """License texts deduplicated by content, so identical Apache-2.0 copies
    appear once."""

    def __init__(self):
        self.ids = {}
        self.texts = []

    def add(self, text):
        text = text.replace("\r\n", "\n").strip()
        key = hashlib.sha256(" ".join(text.split()).encode()).hexdigest()
        if key not in self.ids:
            self.texts.append(text)
            self.ids[key] = f"T{len(self.texts)}"
        return self.ids[key]

    def write(self, lines):
        lines += ["", RULE, "LICENSE TEXTS", RULE]
        for number, text in enumerate(self.texts, 1):
            lines += ["", f"[T{number}]", "", text, "", RULE]


def license_files(directory):
    return sorted(
        path for path in directory.iterdir()
        if path.is_file() and LICENSE_FILE.match(path.name)
    )


def read(path):
    return path.read_text(encoding="utf-8", errors="replace")


def host_target():
    output = subprocess.run(["rustc", "-vV"], check=True, capture_output=True, text=True, encoding="utf-8")
    return next(line.split()[1] for line in output.stdout.splitlines() if line.startswith("host:"))


def rust(args):
    target = args.target or host_target()
    metadata = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked",
         "--filter-platform", target, "--manifest-path", str(ROOT / "Cargo.toml")],
        check=True, capture_output=True, text=True, encoding="utf-8",
    ).stdout)
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    root = metadata["resolve"]["root"]

    # Follow normal dependencies only: build scripts, proc macros' own
    # dependencies and dev-dependencies are not linked into the executable.
    linked, pending = set(), [root]
    while pending:
        for dep in nodes[pending.pop()]["deps"]:
            if any(kind["kind"] is None for kind in dep["dep_kinds"]) and dep["pkg"] not in linked:
                linked.add(dep["pkg"])
                pending.append(dep["pkg"])
    linked.discard(root)

    texts, lines, missing = Texts(), [], []
    lines += [
        "THIRD-PARTY LICENSES: pudu-transcript executable",
        "",
        f"The pudu-transcript executable for {target} links the following Rust crates.",
        "Each entry gives the crate's declared license and the license files it ships.",
        "Where a crate offers a choice of licenses, Pudu Transcript uses it under the",
        "MIT or Apache-2.0 option.",
        "",
        RULE,
    ]
    for package in sorted((packages[id] for id in linked), key=lambda p: (p["name"], p["version"])):
        expression = package.get("license") or "see license file"
        files = license_files(Path(package["manifest_path"]).parent)
        if package.get("license_file"):
            extra = Path(package["manifest_path"]).parent / package["license_file"]
            if extra.is_file() and extra not in files:
                files.append(extra)
        refs = [f"{path.name} [{texts.add(read(path))}]" for path in files]
        if not package.get("license") and not files:
            missing.append(package["name"])
        lines.append(f"{package['name']} {package['version']}")
        lines.append(f"  License: {expression}")
        if package.get("repository"):
            lines.append(f"  Source: {package['repository']}")
        lines.append("  Texts: " + (", ".join(refs) if refs else "none shipped in the crate; see STANDARD TEXTS"))
    apache = next((f"[T{n}]" for n, text in enumerate(texts.texts, 1)
                   if text.lstrip().startswith("Apache License") and "Version 2.0" in text[:200]), None)
    lines += ["", RULE, "STANDARD TEXTS", RULE, "",
              "Crates that ship no license file are distributed under the standard text",
              "of the license they declare, with their authors as copyright holders.",
              f"Apache-2.0: {apache or 'https://www.apache.org/licenses/LICENSE-2.0'}",
              "", "MIT:", "", MIT]
    texts.write(lines)
    if missing:
        sys.exit(f"No license information for: {', '.join(missing)}")
    Path(args.out).write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{args.out}: {len(linked)} crates, {len(texts.texts)} license texts")


def python(args):
    site = Path(args.site_packages)
    texts, lines, count = Texts(), [], 0
    lines += [
        "THIRD-PARTY LICENSES: Colab CLI sidecar (libexec/colab)",
        "",
        "The colab executable is the Google Colab CLI frozen with PyInstaller. It",
        "includes the Python runtime and the following Python distributions.",
        "",
        RULE,
    ]
    for dist in sorted(site.glob("*.dist-info"), key=lambda p: p.name.lower()):
        meta = email.parser.Parser().parsestr(read(dist / "METADATA"), headersonly=True)
        declared = meta.get("License-Expression") or meta.get("License") or ""
        declared = declared.strip().splitlines()[0] if declared.strip() else ""
        if len(declared) > 80 or not declared:
            classifiers = [c.split("::")[-1].strip() for c in meta.get_all("Classifier") or []
                           if c.startswith("License ::")]
            declared = "; ".join(classifiers) or declared[:80] or "see license file"
        files = list(license_files(dist))
        licenses = dist / "licenses"
        if licenses.is_dir():
            files += sorted(path for path in licenses.rglob("*") if path.is_file())
        refs = [f"{path.name} [{texts.add(read(path))}]" for path in files]
        lines.append(f"{meta['Name']} {meta['Version']}")
        lines.append(f"  License: {declared}")
        lines.append("  Texts: " + (", ".join(refs) if refs else "none shipped in the distribution"))
        count += 1
    python_license = Path(sys.base_prefix)
    candidates = [*python_license.glob("lib/python3*/LICENSE.txt"), python_license / "LICENSE.txt"]
    for path in candidates:
        if path.is_file():
            lines += ["Python runtime", f"  Texts: LICENSE.txt [{texts.add(read(path))}]"]
            break
    texts.write(lines)
    Path(args.out).write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{args.out}: {count} distributions, {len(texts.texts)} license texts")


def pins():
    values = {}
    for line in read(ROOT / "sidecars.lock").splitlines():
        match = re.match(r"^([A-Z0-9_]+)=(.+)$", line)
        if match:
            values[match[1]] = match[2]
    return values


def notice(args):
    pin = pins()
    version = re.search(r'^version = "([^"]+)"', read(ROOT / "Cargo.toml"), re.M)[1]
    text = f"""Pudu Transcript {version}
https://github.com/fgonzalezurriola/pudu-transcript

Pudu Transcript is distributed under the MIT License; see LICENSE.

This package also contains separate programs, each under its own license.
Pudu Transcript runs them as child processes.

pudu-transcript executable
  Links the Rust crates listed in THIRD-PARTY-LICENSES.

libexec/colab: Google Colab CLI (Apache-2.0, see COLAB-CLI-LICENSE)
  Source: https://github.com/googlecolab/google-colab-cli/tree/{pin['COLAB_CLI_COMMIT']}
  Frozen with Python {pin['PYTHON_BUILD_VERSION']} and PyInstaller {pin['PYINSTALLER_VERSION']}.
  The bundled Python packages are listed in COLAB-CLI-THIRD-PARTY-LICENSES.

libexec/yt-dlp: yt-dlp {pin['YT_DLP_VERSION']}
  yt-dlp itself is released under the Unlicense (see YT-DLP-LICENSE). Its
  PyInstaller executable includes GPLv3+ code, so that executable as a whole
  is distributed under the GNU General Public License version 3 or later.
  YT-DLP-THIRD-PARTY-LICENSES holds the bundled components' licenses,
  including the GPL text.
  Source: https://github.com/yt-dlp/yt-dlp/tree/{pin['YT_DLP_COMMIT']}
  The Linux and macOS executables are built from that revision with its
  locked dependencies and the "default" extra. The Windows executable is the
  official yt-dlp.exe of release {pin['YT_DLP_VERSION']}:
  https://github.com/yt-dlp/yt-dlp/releases/tag/{pin['YT_DLP_VERSION']}
  For at least three years after this release, the corresponding source can
  also be requested by opening an issue in the Pudu Transcript repository.

libexec/deno: Deno {pin['DENO_VERSION']} (MIT, see DENO-LICENSE)
  The official release binary, unmodified.
  Source: https://github.com/denoland/deno/tree/v{pin['DENO_VERSION']}
"""
    Path(args.out).write_text(text, encoding="utf-8")
    print(f"{args.out}: written")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("rust")
    command.add_argument("out")
    command.add_argument("--target")
    command.set_defaults(run=rust)
    command = commands.add_parser("python")
    command.add_argument("site_packages")
    command.add_argument("out")
    command.set_defaults(run=python)
    command = commands.add_parser("notice")
    command.add_argument("out")
    command.set_defaults(run=notice)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
