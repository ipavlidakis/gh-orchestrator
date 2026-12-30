#!/usr/bin/env python3
"""Checks the layer rules of the Rust frontend workspace.

The rules and their numbers are in PLAN-gpui-redesign.md, section "Dependency rules".
Each run first proves that each rule can fail, then checks the real workspace.
It also checks that each repository file that the app links to exists,
and that the portable workflow tests each portable workspace crate.
Rule 7 (the Application crate has no view and no reducer) is a review rule. This script does not check it.
"""
import json
import os
import re
import subprocess
import sys
from pathlib import Path

LAYERS = [  # low to high
    ("Cores", "Packages/Cores"),
    ("Shared UI", "Packages/SharedUI"),
    ("Features", "Packages/Features"),
    ("Composition", "Packages/PlatformComposition"),
    ("Application", "Applications"),
]
# Rule 6: feature UI crates that another feature UI crate can use.
SHARED_FEATURE_UI = {
    "ChecksFeatureUI",  # Dashboard and Pull Request share check rendering.
    "AccountFeatureUI",  # Dashboard and Settings share the sign-in panel.
}
# Rule 8: files that can be longer than MAX_LINES, each with a reason.
LONG_FILES = {}
MAX_LINES = 500
PLATFORMS = ("macOS", "linux", "windows")
PORTABLE_WORKFLOW = ".github/workflows/portable.yml"
MACOS_GATE = '#![cfg(target_os = "macos")]'
# Workspace crates outside the platform folders that are still macOS-only.
MACOS_ONLY = {"platform_composition_ui"}
COMPOSITION_UI = "Packages/PlatformComposition/PlatformCompositionUI"
FORBID = "#![forbid(unsafe_code)]"
REPOSITORY_LINK = re.compile(r"https://github\.com/ipavlidakis/gh-orchestrator/(?:blob|tree|raw)/main/([^\s\"'#?)]+)")
NATIVE_CODE = re.compile(r'\bextern\s*"C(?:-unwind)?"|\bunsafe\s*(?:\{|fn\b|impl\b|trait\b)')


def layer_of(directory):
    for index, (_, prefix) in enumerate(LAYERS):
        if directory == prefix or directory.startswith(prefix + "/"):
            return index
    return None


def platform_of(directory):
    """The operating system of a platform crate, or None for a portable crate."""
    for platform in PLATFORMS:
        if directory.endswith("-" + platform) or directory.startswith(f"Applications/{platform}/"):
            return platform
    return None


def reaches_gpui(graph, name):
    seen, queue = set(), [name]
    while queue:
        for dependency in graph.get(queue.pop(), ()):
            if dependency.startswith("gpui"):
                return True
            if dependency not in seen:
                seen.add(dependency)
                queue.append(dependency)
    return False


def check(graph, members, files):
    """graph: crate name -> direct dependency names. members: name -> (directory, root files).
    files: directory -> {path: text}. Returns the list of violations."""
    errors = []
    for name, (directory, roots) in sorted(members.items()):
        sources = files(directory) or {}
        platform = platform_of(directory)
        if platform is None:
            errors += [f"{name}: rule 3: {root} does not contain {FORBID}" for root in roots if FORBID not in sources.get(root, "")]
            for path, source in sorted(sources.items()):
                code = re.sub(r"(?m)^\s*//[^\n]*", "", source)
                if NATIVE_CODE.search(code):
                    errors.append(f"{name}: rule 3: {path} declares native or unsafe code")
        # A gated crate compiles to nothing on Linux and Windows, so the workflow list proves nothing for it.
        if platform is None and name not in MACOS_ONLY:
            errors += [
                f"{name}: {root} is gated to macOS, but the crate is not in a platform folder or MACOS_ONLY"
                for root in roots
                if re.search(rf"(?m)^{re.escape(MACOS_GATE)}", sources.get(root, ""))
            ]
        layer = layer_of(directory)
        if layer is None:
            errors.append(f"{name}: {directory} is outside the layer folders")
            continue
        folder = directory.rsplit("/", 1)[-1]
        for dependency in sorted(graph.get(name, set()) & set(members)):
            target = members[dependency][0]
            target_folder = target.rsplit("/", 1)[-1]
            if layer_of(target) is None:
                continue  # The target reports its own violation.
            if layer_of(target) > layer:
                errors.append(f"{name}: rule 1: depends on {dependency} in the higher layer {LAYERS[layer_of(target)][0]}")
            needed = platform_of(target)
            if needed and needed != platform and directory != COMPOSITION_UI:
                errors.append(f"{name}: rule 4: depends on the {needed} crate {dependency}")
            if LAYERS[layer][0] == "Features" and layer_of(target) == layer and directory.split("/")[2] != target.split("/")[2]:
                if target_folder.endswith("FeatureCore"):
                    continue
                if folder.endswith("FeatureUI") and target_folder.endswith("FeatureUI"):
                    if target_folder not in SHARED_FEATURE_UI:
                        errors.append(f"{name}: rule 6: {dependency} is not in the list of shared feature UI crates")
                else:
                    errors.append(f"{name}: rule 5: depends on {dependency}, which is not the Core crate of its feature")
        if (LAYERS[layer][0] == "Cores" or folder.endswith(("FeatureCore", "CompositionCore"))) and reaches_gpui(graph, name):
            errors.append(f"{name}: rule 2: depends on GPUI")
        errors += [
            f"{name}: rule 8: {path} has {text.count(chr(10))} lines, the limit is {MAX_LINES}"
            for path, text in sorted(sources.items())
            if text.count("\n") > MAX_LINES and path not in LONG_FILES
        ]
    return errors


def broken_links(sources, exists):
    """sources: path -> text. exists: tells if a repository path exists. Returns the list of broken links."""
    return [
        f"{path}: links to {target}, which is not in the repository"
        for path, text in sorted(sources.items())
        for target in REPOSITORY_LINK.findall(text)
        if not exists(target)
    ]


def untested(members, workflow):
    """Returns the portable workspace crates that the workflow does not test."""
    listed = set(re.findall(r"(?<!\S)-p\s+([\w-]+)", re.sub(r"(?m)^\s*#.*", "", workflow)))
    return [
        f"{name}: {PORTABLE_WORKFLOW} does not test this portable crate"
        for name, (directory, _) in sorted(members.items())
        if platform_of(directory) is None and name not in MACOS_ONLY and name not in listed
    ]


def selftest():
    def tree():
        features = "Packages/Features"
        directories = {
            "models": "Packages/Cores/Models",
            "platform_macos": "Packages/Cores/Platform-macOS",
            "design": "Packages/SharedUI/DesignSystemUI",
            "checks_core": f"{features}/ChecksFeature/ChecksFeatureCore",
            "checks_ui": f"{features}/ChecksFeature/ChecksFeatureUI",
            "dashboard_core": f"{features}/DashboardFeature/DashboardFeatureCore",
            "dashboard_ui": f"{features}/DashboardFeature/DashboardFeatureUI",
            "dashboard_macos": f"{features}/DashboardFeature/DashboardFeature-macOS",
            "composition_core": "Packages/PlatformComposition/PlatformCompositionCore",
            "composition": COMPOSITION_UI,
            "application": "Applications/macOS/GHOrchestrator",
        }
        graph = {
            "models": set(),
            "platform_macos": {"models"},
            "design": {"models", "gpui"},
            "checks_core": {"models"},
            "checks_ui": {"checks_core", "design", "gpui"},
            "dashboard_core": {"models", "checks_core"},
            "dashboard_ui": {"dashboard_core", "checks_ui", "design", "gpui"},
            "dashboard_macos": {"dashboard_core", "platform_macos"},
            "composition_core": {"models", "dashboard_core"},
            "composition": {"composition_core", "dashboard_ui", "dashboard_macos", "gpui"},
            "application": {"composition", "platform_macos"},
        }
        members = {name: (directory, [f"{directory}/src/lib.rs"]) for name, directory in directories.items()}
        sources = {directory: {f"{directory}/src/lib.rs": FORBID + "\n"} for directory in directories.values()}
        return graph, members, sources

    graph, members, sources = tree()
    assert check(graph, members, sources.get) == [], check(graph, members, sources.get)

    def expect(text, change):
        graph, members, sources = tree()
        change(graph, members, sources)
        errors = check(graph, members, sources.get)
        assert any(text in error for error in errors), (text, errors)

    core_root = "Packages/Features/ChecksFeature/ChecksFeatureCore"
    expect("rule 1", lambda g, m, s: g["models"].add("design"))
    expect("rule 2", lambda g, m, s: g["dashboard_core"].add("gpui"))
    expect("rule 2", lambda g, m, s: g["models"].add("design"))
    expect("rule 3", lambda g, m, s: s[core_root].update({f"{core_root}/src/lib.rs": ""}))
    expect("rule 3", lambda g, m, s: s[core_root].update({f"{core_root}/src/callback.rs": 'extern "C" fn callback() {}'}))
    expect("rule 4", lambda g, m, s: g["dashboard_ui"].add("dashboard_macos"))
    gated = f"{FORBID}\n{MACOS_GATE}\n"
    expect("is gated to macOS", lambda g, m, s: s[core_root].update({f"{core_root}/src/lib.rs": gated}))
    graph, members, sources = tree()
    sources["Packages/Cores/Platform-macOS"]["Packages/Cores/Platform-macOS/src/lib.rs"] = gated
    members["platform_composition_ui"] = members.pop("composition")
    graph["platform_composition_ui"] = graph.pop("composition")
    sources[COMPOSITION_UI][f"{COMPOSITION_UI}/src/lib.rs"] = gated
    assert not any("is gated" in error for error in check(graph, members, sources.get))
    expect(
        "composition_core: rule 4: depends on the macOS crate dashboard_macos",
        lambda g, m, s: g["composition_core"].add("dashboard_macos"),
    )
    for platform, folder in (("linux", "Platform-linux"), ("windows", "Platform-windows")):
        crate = f"Packages/Cores/{folder}"

        def add(g, m, s, root=FORBID, crate=crate):
            m["native"] = (crate, [f"{crate}/src/lib.rs"])
            g["native"] = {"models"}
            s[crate] = {f"{crate}/src/lib.rs": root + '\nextern "C" fn callback() {}\n'}

        graph, members, sources = tree()
        add(graph, members, sources, root="")
        assert check(graph, members, sources.get) == [], check(graph, members, sources.get)

        def portable_use(g, m, s, add=add):
            add(g, m, s)
            g["dashboard_core"].add("native")

        def other_system_use(g, m, s, add=add):
            add(g, m, s)
            g["platform_macos"].add("native")

        expect(f"dashboard_core: rule 4: depends on the {platform} crate", portable_use)
        expect(f"platform_macos: rule 4: depends on the {platform} crate", other_system_use)
    for system in ("linux", "windows"):
        assert platform_of(f"Applications/{system}/GHOrchestrator") == system
    listed = {"models": ("Packages/Cores/Models", []), "native": ("Packages/Cores/Platform-linux", [])}
    assert untested(listed, "cargo test -p models") == []
    assert untested(listed, "cargo test -p models_extra\n# -p models\n") == [
        f"models: {PORTABLE_WORKFLOW} does not test this portable crate"
    ]
    expect("rule 5", lambda g, m, s: g["dashboard_macos"].add("checks_ui"))
    expect("rule 6", lambda g, m, s: g["checks_ui"].add("dashboard_ui"))
    expect("rule 8", lambda g, m, s: s[core_root].update({f"{core_root}/src/long.rs": "\n" * (MAX_LINES + 1)}))
    expect("outside the layer folders", lambda g, m, s: m.update(tool=("Tools/Thing", [])))
    link = {"lib.rs": '"https://github.com/ipavlidakis/gh-orchestrator/blob/main/docs/Help.md#top"'}
    assert broken_links(link, {"docs/Help.md"}.__contains__) == []
    assert broken_links(link, set().__contains__) == ["lib.rs: links to docs/Help.md, which is not in the repository"]


def main():
    selftest()
    command = [os.environ.get("CARGO", "cargo"), "metadata", "--format-version", "1", "--locked"]
    metadata = json.loads(subprocess.check_output(command, cwd=Path(__file__).resolve().parent.parent))
    root = Path(metadata["workspace_root"])
    names = {package["id"]: package["name"] for package in metadata["packages"]}
    graph = {}
    for node in metadata["resolve"]["nodes"]:
        graph.setdefault(names[node["id"]], set()).update(names[dependency] for dependency in node["dependencies"])
    members = {}
    for package in metadata["packages"]:
        if package["id"] in metadata["workspace_members"]:
            directory = Path(package["manifest_path"]).parent.relative_to(root).as_posix()
            kinds = {"lib", "rlib", "staticlib", "cdylib", "dylib", "bin", "proc-macro"}
            roots = [Path(t["src_path"]).relative_to(root).as_posix() for t in package["targets"] if kinds & set(t["kind"])]
            members[package["name"]] = (directory, roots)

    def files(directory):
        nested = [root / child for child, _ in members.values() if child.startswith(directory + "/")]
        paths = [
            path for path in (root / directory).rglob("*.rs")
            if "target" not in path.parts and not any(path.is_relative_to(child) for child in nested)
        ]
        return {path.relative_to(root).as_posix(): path.read_text(errors="replace") for path in paths}

    errors = check(graph, members, files)
    tracked = subprocess.check_output(["git", "ls-files", "-z", "*.rs", "*.swift"], cwd=root, text=True).split("\0")
    shipped = {path: root / path for path in tracked if path}
    links = {path: file.read_text(errors="replace") for path, file in shipped.items() if file.is_file()}
    errors += broken_links(links, lambda target: (root / target).is_file() or (root / target).is_dir())
    errors += untested(members, (root / PORTABLE_WORKFLOW).read_text())
    for error in errors:
        print(error, file=sys.stderr)
    print(f"{len(members)} crates, {len(errors)} violations")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
