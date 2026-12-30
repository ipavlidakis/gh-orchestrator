#!/usr/bin/env python3
"""Write the third-party notices of a Linux or Windows package.

  portable_notices.py linux|windows <output file>

It reads the locked graph, so there is no file to keep up to date. It fails for a
crate without a license text and for a license that is not accepted.

A crate that the macOS inventory already has keeps the entry from there, because
that entry records what a person checked. Each other crate gives the license
files of its package, or else the upstream files in script/licenses.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MACOS = ROOT / "App/Resources/ThirdPartyNotices.txt"
UPSTREAM = ROOT / "script/licenses"
TARGETS = {"linux": "x86_64-unknown-linux-gnu", "windows": "x86_64-pc-windows-msvc"}
TOOLCHAIN = "1.100.0"

PERMISSIVE = {
    "MIT", "MIT-0", "0BSD", "Apache-2.0", "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0", "Unicode-DFS-2016",
}
# Accepted for the release, each for one crate only.
ACCEPTED = {"option-ext": "MPL-2.0", "webpki-roots": "CDLA-Permissive-2.0"}
# Not in the binary. The reason is checked: a listed crate must be absent from
# the graph without procedural macros.
BUILD_TIME_ONLY = {"tiny-keccak": "it runs only inside the macro const-random-macro"}
STATEMENTS = {
    "option-ext": "Made available under the Mozilla Public License, Version 2.0. The unmodified"
    " source of this version is at https://crates.io/api/v1/crates/option-ext/0.2.0/download"
    " (SHA-256 04744f49eae99ab78e0d5c0b603ab218f515ea8cfe5a456d7629ad883a3b6e7d).",
    "self_cell": "Offered as Apache-2.0 OR GPL-2.0-only. This package takes Apache-2.0.",
}
# The text of a license that the package does not take.
NOT_TAKEN = {"self_cell": "LICENSE-GPLv2"}
# License texts that sit below the root of a package and are part of the binary.
NESTED = {"aws-lc-sys": "aws-lc"}
LICENSE_FILE = re.compile(r"(?i)^(licen[sc]e|copying|notice|copyright|unlicense)")


def fail(message):
    sys.exit(f"portable_notices: {message}")


def run(*command):
    return subprocess.run(
        command, cwd=ROOT, check=True, capture_output=True, text=True, encoding="utf-8"
    ).stdout


def graph(system, edges="normal"):
    tree = run(
        "cargo", "tree", "--locked", "-p", f"gh_{system}_app", "--target", TARGETS[system],
        "-e", edges, "--prefix", "none", "-f", "{p}",
    )
    return {match.groups() for line in tree.splitlines() if (match := re.match(r"(\S+) v(\S+)", line))}


def packages(system):
    """The third-party packages of one system, in order."""
    metadata = json.loads(run("cargo", "metadata", "--locked", "--format-version=1"))
    known = {(p["name"], p["version"]): p for p in metadata["packages"]}
    shipped = {name for name, _ in graph(system, "normal,no-proc-macro")}
    result = []
    for key in sorted(graph(system)):
        package = known[key]
        if package["source"] is None:
            continue
        if package["name"] in BUILD_TIME_ONLY:
            if package["name"] in shipped:
                fail(f"{package['name']} is now part of the binary")
            continue
        check_license(package)
        result.append(package)
    return result


def check_license(package):
    name, expression = package["name"], package["license"]
    if not expression:
        fail(f"{name} {package['version']} has no license field")
    if ACCEPTED.get(name) == expression:
        return
    text = re.sub(r"\s*/\s*", " OR ", expression)
    words = re.findall(r"\(|\)|AND|OR|[A-Za-z0-9.\-+]+(?: WITH [A-Za-z0-9.\-]+)?", text)
    # A choice needs one permissive side and each part of a sum needs one.
    python = " ".join(
        word.lower() if word in ("AND", "OR") else word if word in "()" else str(word in PERMISSIVE)
        for word in words
    )
    if not eval(python, {"__builtins__": {}}):
        fail(f"{name} {package['version']}: the license {expression!r} is not accepted")


def macos_inventory():
    """Returns ({(name, version): entry lines}, {number: text}, standard library block, icons)."""
    lines = MACOS.read_text(encoding="utf-8").split("\n")
    start, texts_at = lines.index("Rust components"), lines.index("Notice texts")
    entries, block, standard = {}, [], None
    for line in lines[start + 1 : texts_at] + [""]:
        if line:
            block.append(line)
            continue
        if block:
            title = block[0]
            if title.startswith(f"Rust {TOOLCHAIN} Standard Library"):
                standard = block
            for name, version in re.findall(r"([A-Za-z0-9_\-]+) (\d[^\s,]*)", title.split(" (")[0]):
                entries[(name, version)] = block
            # The entries of the tables and themes that rune carries follow its own.
            if title.startswith(("Unicode Character Database", "Syntax lexers", "Colours of")):
                entries.setdefault(("rune extras", ""), []).extend(block + [""])
        block = []
    texts, number = {}, None
    icons_at = lines.index("Icons")
    for line in lines[texts_at + 1 : icons_at]:
        if match := re.fullmatch(r"-+ Notice (\d+) -+", line):
            number = int(match[1])
            texts[number] = []
        elif number:
            texts[number].append(line)
    if not standard:
        fail(f"the macOS inventory has no Rust {TOOLCHAIN} standard library notices")
    return entries, {n: "\n".join(t).strip("\n") for n, t in texts.items()}, standard, lines[icons_at:]


def files_of(package):
    """The license files of a package as (label, text)."""
    name, folder = package["name"], Path(package["manifest_path"]).parent
    found = []
    for path in sorted(folder.iterdir()):
        if LICENSE_FILE.match(path.name):
            found += sorted(p for p in path.rglob("*") if p.is_file()) if path.is_dir() else [path]
    if declared := package.get("license_file"):
        found = found or [folder / declared]
    if name in NESTED:
        found += sorted(p for p in (folder / NESTED[name]).rglob("*") if LICENSE_FILE.match(p.name) and p.is_file())
    label = "package"
    if not found:
        upstream = UPSTREAM / f"{name}-{package['version']}"
        folder, label = upstream, "upstream"
        found = sorted(p for p in upstream.glob("*") if p.name != "SOURCE")
    found = [p for p in found if p.name != NOT_TAKEN.get(name)]
    if not found:
        fail(f"{name} {package['version']} has no license text; add it to script/licenses")
    return [(f"{label}/{p.relative_to(folder).as_posix()}", p.read_text(encoding="utf-8", errors="replace")) for p in found]


def write(system, output):
    inventory, old_texts, standard, icons = macos_inventory()
    numbers, texts = {}, []

    def notice(text):
        text = text.replace("\r\n", "\n").strip("\n")
        if text not in numbers:
            texts.append(text)
            numbers[text] = len(texts)
        return numbers[text]

    def renumber(block):
        return [
            re.sub(r"Notice (\d+):", lambda m: f"Notice {notice(old_texts[int(m[1])])}:", line)
            for line in block
        ]

    project = notice((ROOT / "LICENSE").read_text(encoding="utf-8"))
    out = [
        f"GHOrchestrator third-party notices for {system.title()}",
        "License alternatives are reproduced where supplied by upstream."
        " See the notice text indexed under each component.",
        "",
        f"  Notice {project}: GHOrchestrator project license",
        "",
        "Rust components",
        "",
    ]
    done = []
    for package in packages(system):
        name, version = package["name"], package["version"]
        if block := inventory.get((name, version)):
            if block not in done:
                done.append(block)
                entry = renumber(block)
                if name in STATEMENTS:
                    entry.insert(1, f"  {STATEMENTS[name]}")
                out += entry + [""]
            continue
        out.append(f"{name} {version} ({package['license']})")
        if name in STATEMENTS:
            out.append(f"  {STATEMENTS[name]}")
        upstream = UPSTREAM / f"{name}-{version}" / "SOURCE"
        if upstream.exists():
            source = upstream.read_text(encoding="utf-8").splitlines()[0]
            out.append(f"  {source}")
        out += [f"  Notice {notice(text)}: {label}" for label, text in files_of(package)] + [""]
    if any(name == "rune-highlights" for name, _ in graph(system)):
        out += renumber(inventory[("rune extras", "")])
    out += renumber(standard) + ["", "Notice texts", ""]
    for number, text in enumerate(texts, 1):
        out += [f"---------------- Notice {number} ----------------", text, ""]
    out += icons
    Path(output).write_text("\n".join(out).rstrip("\n") + "\n", encoding="utf-8")


if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[1] not in TARGETS:
        fail("usage: portable_notices.py linux|windows <output file>")
    write(sys.argv[1], sys.argv[2])
