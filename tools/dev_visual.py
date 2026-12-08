"""Editable compilation units in the desktop dev profile (ADR 1416)."""

from pathlib import Path
import tomllib


def visual_crates(root):
    workspace = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    names = workspace.get("workspace", {}).get("metadata", {}).get("dev-app", {}).get("visual")
    if not isinstance(names, list) or not names or not all(isinstance(name, str) and name for name in names):
        raise SystemExit("Cargo.toml: list the editable crates in workspace.metadata.dev-app.visual")
    return set(names)


def production_source(path: Path):
    return (path.suffix == ".rs" and not {"tests", "benches", "examples"}.intersection(path.parts)
            and path.name != "tests.rs" and not path.name.endswith("_tests.rs"))
