"""Editable compilation units in the desktop dev profile (ADR 1416)."""

from pathlib import Path
import tomllib


GENERATED_TABLES = {"cfg(all())", "cfg(all(windows))", 'cfg(all(target_os = "linux"))'}


def _register(root):
    workspace = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    return workspace.get("workspace", {}).get("metadata", {}).get("dev-app", {})


def visual_crates(root):
    names = _register(root).get("visual")
    if not isinstance(names, list) or not names or not all(isinstance(name, str) and name for name in names):
        raise SystemExit("Cargo.toml: list the editable crates in workspace.metadata.dev-app.visual")
    return set(names)


def separate_crates(root):
    """Crates the dev binary never links, so their drawing cannot slow its rebuilds."""
    names = _register(root).get("separate", [])
    if not isinstance(names, list) or not all(isinstance(name, str) and name for name in names):
        raise SystemExit("Cargo.toml: list workspace.metadata.dev-app.separate as crate names")
    return set(names)


def production_source(path: Path):
    return (path.suffix == ".rs" and not {"tests", "benches", "examples"}.intersection(path.parts)
            and path.name != "tests.rs" and not path.name.endswith("_tests.rs"))


def workspace_graph(root):
    workspace = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    shared = workspace["workspace"].get("dependencies", {})
    manifests = {}
    for pattern in workspace["workspace"]["members"]:
        for directory in root.glob(pattern):
            manifest = directory / "Cargo.toml"
            if manifest.is_file():
                package = tomllib.loads(manifest.read_text(encoding="utf-8"))
                manifests[package["package"]["name"]] = package
    normal = {name: set() for name in manifests}
    all_targets = {name: set() for name in manifests}
    for name, manifest in manifests.items():
        targets = manifest.get("target", {})
        for cfg, scope in [(None, manifest), *targets.items()]:
            for kind in ("dependencies", "build-dependencies", "dev-dependencies"):
                if cfg in GENERATED_TABLES and kind == "dev-dependencies":
                    continue
                for alias, spec in scope.get(kind, {}).items():
                    if isinstance(spec, dict) and spec.get("workspace"):
                        spec = shared[alias]
                    dependency = spec.get("package", alias) if isinstance(spec, dict) else alias
                    if dependency not in manifests:
                        continue
                    all_targets[name].add(dependency)
                    if kind != "dev-dependencies":
                        normal[name].add(dependency)
    return normal, all_targets
