"""Exact-layout and PE verification smoke for standalone Windows x64 packages (Python 3.11+).

Extracts the compiled NSIS setup into a new scratch folder with 7-Zip (never
running the installer on the host machine) or inspects a staged directory, and
verifies EVERY path, file type, byte size and SHA-256 hash against the package
manifest and packaging/windows/shipped.json.

Separates the staged files, W6 (uninstall.exe), the optional Start menu and desktop shortcut
definitions and explicitly named NSIS internal archive members. Rejects any
missing file, extra file, size/hash mismatch, case collision, unexpected symlink,
unlisted NSIS internal, forbidden PE import or missing/mismatched program resource.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
ROOT = TOOLS.parent
sys.path[:0] = [str(TOOLS), str(TOOLS / "blood")]

import native_names
import packages
import release_pack_windows as rpw

SECRET_PREFIXES = (
    "TAURI_SIGNING_",
    "TAURI_PRIVATE_KEY",
    "AZURE_",
    "LEAK_GATE_TERMS",
    "GH_TOKEN",
    "GITHUB_TOKEN",
)


class SmokeError(Exception):
    """Named layout, PE or runtime smoke failure."""


def extract_installer(installer: Path, destination: Path, seven_zip: Path | None = None) -> Path:
    tool = rpw.find_seven_zip(seven_zip)
    if tool is None:
        raise SmokeError("7-Zip (7z.exe) was not found, so the installer could not be extracted.")
    if not installer.is_file():
        raise SmokeError(f"Installer not found: {installer}")
    destination.mkdir(parents=True, exist_ok=True)
    done = subprocess.run([str(tool), "x", "-y", f"-o{destination}", str(installer)], capture_output=True)
    if done.returncode != 0:
        raise SmokeError(f"7-Zip could not extract {installer.name} (exit {done.returncode}).")
    return destination / "$INSTDIR" if (destination / "$INSTDIR").is_dir() else destination


def validate_manifest_against_spec(manifest: dict, spec: dict) -> list[str]:
    problems = []
    if manifest.get("platform") != spec["platform"]:
        problems.append(f"manifest platform is {manifest.get('platform')!r}, expected {spec['platform']!r}")
    label = manifest.get("channel_label")
    if label not in ("Alpha", "Nightly"):
        problems.append(f"manifest channel_label is {label!r}, expected 'Alpha' or 'Nightly'")
        label = "Alpha"
    spec_by_id = {entry["id"]: entry for entry in spec["entries"]}
    man_entries = manifest.get("entries", [])
    man_ids = [entry.get("id") for entry in man_entries]
    expected_ids = [entry["id"] for entry in spec["entries"]]
    if man_ids != expected_ids:
        problems.append(f"manifest entry IDs are {man_ids}, expected exactly {expected_ids}")
        return problems
    tested = manifest.get("tested_libraries")
    runtime = packages.runtime_names(spec)
    if not manifest.get("fixture_mode") and (not isinstance(tested, dict) or set(tested) != set(runtime)):
        problems.append(f"expected tested library hashes for {', '.join(runtime)}")
    for entry in man_entries:
        spec_entry = spec_by_id[entry["id"]]
        expected_path = spec_entry["path"].replace("{label}", label)
        if entry.get("path") != expected_path:
            problems.append(f"{entry['id']} path is {entry.get('path')!r}, expected {expected_path!r}")
        if entry.get("location") != spec_entry["location"]:
            problems.append(f"{entry['id']} location is {entry.get('location')!r}, expected {spec_entry['location']!r}")
        if entry.get("type") != spec_entry["type"]:
            problems.append(f"{entry['id']} type is {entry.get('type')!r}, expected {spec_entry['type']!r}")
        if entry.get("origin") != spec_entry["origin"]:
            problems.append(f"{entry['id']} origin is {entry.get('origin')!r}, expected {spec_entry['origin']!r}")
        if spec_entry["origin"] == "library" and not manifest.get("fixture_mode"):
            # The extracted bytes must match this listing, and the listing
            # must match the independent pin even when a stale DLL was re-packed.
            pin = spec_entry.get("sha256")
            if not pin or entry.get("sha256") != pin:
                problems.append(f"{spec_entry['path']}: expected pinned SHA-256 {pin}")
        if expected_path in runtime and isinstance(tested, dict) and tested.get(expected_path) != entry.get("sha256"):
            problems.append(f"{expected_path}: expected tested SHA-256 {tested.get(expected_path)}")
        if entry.get("startable") != spec_entry["startable"]:
            problems.append(f"{entry['id']} startable is {entry.get('startable')!r}, expected {spec_entry['startable']!r}")
        if spec_entry["type"] == "shortcut" and entry.get("target") != spec_entry.get("target"):
            problems.append(f"{entry['id']} shortcut target is {entry.get('target')!r}, expected {spec_entry.get('target')!r}")
    return problems


def scan_tree(root: Path) -> tuple[dict[str, Path], list[str]]:
    """Walk every entry under root, flagging unexpected symlinks and case collisions."""
    found: dict[str, Path] = {}
    folded: dict[str, str] = {}
    problems = []
    for current, dirnames, filenames in os.walk(root, followlinks=False):
        current_path = Path(current)
        for name in sorted(dirnames):
            full = current_path / name
            rel = full.relative_to(root).as_posix()
            if full.is_symlink():
                problems.append(f"unexpected symlink directory: {rel}")
            key = rel.lower()
            if key in folded and folded[key] != rel:
                problems.append(f"case collision: {folded[key]} vs {rel}")
            folded[key] = rel
        for name in sorted(filenames):
            full = current_path / name
            rel = full.relative_to(root).as_posix()
            if full.is_symlink():
                problems.append(f"unexpected symlink file: {rel}")
            key = rel.lower()
            if key in folded and folded[key] != rel:
                problems.append(f"case collision: {folded[key]} vs {rel}")
            folded[key] = rel
            found[rel] = full
    return found, problems


def resource_problems(label: str, file_name: str, spec_entry: dict, rsrc: dict, manifest: dict) -> list[str]:
    """How a program's embedded manifest, icon and version resource (tools/blood/stamp.py) differ from the release's."""
    problems = []
    if spec_entry.get("startable"):
        manifest_rsrc = rsrc.get("manifest")
        if not manifest_rsrc:
            problems.append(f"{label}: missing embedded RT_MANIFEST resource")
        elif not manifest_rsrc.get("common_controls_v6"):
            problems.append(f"{label}: RT_MANIFEST does not declare Common-Controls v6")
        if not rsrc.get("group_icon_ids") or rsrc.get("icon_count", 0) < 1:
            problems.append(f"{label}: missing embedded RT_GROUP_ICON / RT_ICON resources")
    ver = rsrc.get("version")
    if not ver:
        problems.append(f"{label}: missing embedded RT_VERSION resource")
        return problems
    numeric = manifest["version"].partition("-")[0] + ".0"
    fixed = ver.get("fixed") or {}
    expected_type = 2 if file_name.lower().endswith(".dll") else 1
    if fixed.get("file_type") != expected_type:
        problems.append(f"{label}: RT_VERSION dwFileType is {fixed.get('file_type')!r}, expected {expected_type}")
    for field in ("file_version", "product_version"):
        if fixed.get(field) != numeric:
            problems.append(f"{label}: RT_VERSION {field} is {fixed.get(field)!r}, expected {numeric!r}")
    strings = ver.get("strings", {})
    for key, expected in (
        ("ProductName", f"{spec_entry.get('product_name', 'BattlePlan')} ({manifest['channel_label']})"),
        ("FileDescription", f"{spec_entry['display_name']} ({manifest['channel_label']})"),
        ("OriginalFilename", file_name),
        ("FileVersion", manifest["version"]),
        ("ProductVersion", manifest["version"]),
    ):
        if strings.get(key) != expected:
            problems.append(f"{label}: RT_VERSION {key} is {strings.get(key)!r}, expected {expected!r}")
    return problems


def audit_pe_file(
    path: Path,
    entry_id: str,
    spec_entry: dict,
    spec: dict,
    manifest: dict,
    require_resources: bool,
    require_gui_subsystem: bool,
) -> tuple[dict | None, list[str]]:
    problems = []
    try:
        pe_info = rpw.inspect_pe(path)
    except rpw.PackError as error:
        return None, [f"{entry_id} ({path.name}): {error}"]

    expected_machine = spec_entry.get("expected_machine")
    if expected_machine and pe_info["machine"] != expected_machine:
        problems.append(f"{entry_id} ({path.name}): machine is {pe_info['machine']}, expected {expected_machine}")
    if pe_info["is_dll"] != (path.suffix.lower() == ".dll"):
        wanted = "an executable" if spec_entry["startable"] else "a DLL"
        problems.append(f"{entry_id} ({path.name}): expected {wanted}")

    forbidden = {name.lower() for name in spec.get("forbidden_imports", [])}
    for dll in (*pe_info["direct_imports"], *pe_info["delay_imports"]):
        if dll.lower() in forbidden:
            problems.append(f"{entry_id} ({path.name}): imports forbidden library {dll}")

    if problem := rpw.heap_problem(path.name, pe_info):
        problems.append(f"{entry_id}: {problem}")
    wanted = spec_entry.get("subsystem")
    if wanted and (wanted == "cui" or require_gui_subsystem) and pe_info["subsystem"] != wanted:
        problems.append(f"{entry_id} ({path.name}): PE subsystem is {pe_info['subsystem']}, expected {wanted}")
    if spec_entry.get("display_name") and require_resources:
        problems.extend(resource_problems(f"{entry_id} ({path.name})", path.name, spec_entry, pe_info.get("resources", {}), manifest))
    return pe_info, problems


def verify_directory_layout(
    tree_root: Path,
    manifest: dict,
    spec: dict,
    *,
    is_extracted_installer: bool,
    require_resources: bool = False,
    require_gui_subsystem: bool = False,
) -> tuple[dict, list[str]]:
    """Compare every file under tree_root against manifest + shipped.json."""
    problems = validate_manifest_against_spec(manifest, spec)
    found, walk_problems = scan_tree(tree_root)
    problems.extend(walk_problems)

    spec_by_id = {entry["id"]: entry for entry in spec["entries"]}
    allowed_internals = set(spec.get("nsis_internals", {}).get("allowed_paths", []))
    manifest_internals = {item["path"]: item for item in manifest.get("nsis_internals", [])}

    expected_payload: dict[str, dict] = {}
    uninstaller_entry = None
    for entry in manifest.get("entries", []):
        if entry["location"] != "install_dir":
            continue
        if entry["origin"] == "nsis_generated":
            uninstaller_entry = entry
        else:
            expected_payload[entry["path"]] = entry

    pe_audit: dict[str, dict] = {}
    consumed = set()

    for rel, expected in sorted(expected_payload.items()):
        if rel not in found:
            problems.append(f"missing {expected['id']} ({rel})")
            continue
        consumed.add(rel)
        actual_path = found[rel]
        if actual_path.is_symlink() or not actual_path.is_file():
            problems.append(f"{expected['id']} ({rel}): expected regular file")
            continue
        actual_size = actual_path.stat().st_size
        if actual_size != expected.get("size"):
            problems.append(f"{expected['id']} ({rel}): size {actual_size} != manifest {expected.get('size')}")
        actual_sha = rpw.sha256_file(actual_path)
        if actual_sha != expected.get("sha256"):
            problems.append(f"{expected['id']} ({rel}): sha256 {actual_sha} != manifest {expected.get('sha256')}")
        spec_entry = spec_by_id[expected["id"]]
        if spec_entry.get("pe"):
            pe_info, pe_problems = audit_pe_file(
                actual_path,
                expected["id"],
                spec_entry,
                spec,
                manifest,
                require_resources=require_resources,
                require_gui_subsystem=require_gui_subsystem,
            )
            problems.extend(pe_problems)
            if pe_info is not None:
                pe_audit[expected["id"]] = pe_info

    uninstaller_extracted = False
    if is_extracted_installer:
        if uninstaller_entry is None:
            problems.append("manifest is missing W6 (uninstall.exe)")
        else:
            uninstaller_rel = uninstaller_entry["path"]
            if uninstaller_rel in found:
                uninstaller_extracted = True
                consumed.add(uninstaller_rel)
                uninstaller_path = found[uninstaller_rel]
                if "size" in uninstaller_entry and uninstaller_path.stat().st_size != uninstaller_entry["size"]:
                    problems.append(f"W6 ({uninstaller_rel}): size {uninstaller_path.stat().st_size} != manifest {uninstaller_entry['size']}")
                if "sha256" in uninstaller_entry and rpw.sha256_file(uninstaller_path) != uninstaller_entry["sha256"]:
                    problems.append(f"W6 ({uninstaller_rel}): sha256 mismatch against manifest")
                pe_info, pe_problems = audit_pe_file(
                    uninstaller_path,
                    "W6",
                    spec_by_id["W6"],
                    spec,
                    manifest,
                    require_resources=False,
                    require_gui_subsystem=False,
                )
                problems.extend(pe_problems)
                if pe_info is not None:
                    pe_audit["W6"] = pe_info
            elif uninstaller_entry.get("generated_at_install") is False:
                problems.append(f"missing W6 ({uninstaller_rel}) in extracted installer")

    verified_internals = []
    for rel in sorted(found):
        if rel in consumed:
            continue
        if is_extracted_installer and rel in allowed_internals:
            actual_path = found[rel]
            actual_size = actual_path.stat().st_size
            actual_sha = rpw.sha256_file(actual_path)
            if rel in manifest_internals:
                m_item = manifest_internals[rel]
                if actual_size != m_item.get("size"):
                    problems.append(f"NSIS internal {rel}: size {actual_size} != manifest {m_item.get('size')}")
                if actual_sha != m_item.get("sha256"):
                    problems.append(f"NSIS internal {rel}: sha256 {actual_sha} != manifest {m_item.get('sha256')}")
            verified_internals.append({"path": rel, "size": actual_size, "sha256": actual_sha})
            continue
        problems.append(f"unexpected extra file: {rel}")

    if is_extracted_installer:
        for rel in sorted(manifest_internals):
            if rel not in found:
                problems.append(f"manifest NSIS internal missing from archive: {rel}")

    if (tree_root / "LICENSES").exists():
        problems.append("legacy LICENSES folder is present")

    report = {
        "verified_payload_count": len(consumed) - (1 if uninstaller_extracted else 0),
        "verified_uninstaller": uninstaller_extracted,
        "uninstaller_synthesized_at_install": bool(is_extracted_installer and uninstaller_entry is not None and not uninstaller_extracted),
        "verified_nsis_internals": verified_internals,
        "pe_audit": pe_audit,
        "shortcut_entries": [
            {"id": entry["id"], "location": entry["location"], "path": entry["path"], "target": entry.get("target")}
            for entry in manifest.get("entries", [])
            if entry.get("type") == "shortcut"
        ],
    }
    return report, problems


def check_imports(root: Path, spec: dict):
    """Repeat the build's import check with the DLLs from the actual installer."""
    shipped = [entry["path"] for entry in spec["entries"] if entry.get("pe") and entry["origin"] != "nsis_generated"]
    try:
        for name in shipped:
            native_names.check_beside(root / name, shipped)
        native_names.check(ROOT, windows_package=root)
    except native_names.Refused as error:
        raise SmokeError(str(error)) from error


def compiled_versions(root: Path, version: str, out: Path) -> dict[str, str]:
    """The CLI delegates to the desktop. The recorder has its own compiled update version."""
    # The signed setup is checked on the publishing runner. Pass only the Windows
    # process environment the programs need, including for the CLI's child.
    system = {"COMSPEC", "PATH", "PATHEXT", "SYSTEMDRIVE", "SYSTEMROOT", "WINDIR"}
    env = {key: value for key, value in os.environ.items() if key.upper() in system}
    profile = out / "version-profile"
    profile.mkdir(exist_ok=True)
    env.update(LOCALAPPDATA=str(profile), APPDATA=str(profile), USERPROFILE=str(profile), TEMP=str(profile), TMP=str(profile))
    answers = {}
    for program in ("battleplan-cli", "battleplan", "battleplan-recorder"):
        command = [root / f"{program}.exe", "--version"]
        try:
            result = subprocess.run(command, cwd=profile, env=env, capture_output=True, text=True, timeout=30)
        except (OSError, subprocess.TimeoutExpired) as error:
            raise SmokeError(f"Could not read the version of {program}: {error}") from error
        line = result.stdout.strip()
        expected = f"{program} {version}"
        if program == "battleplan-cli":
            expected += " (schema 3)"
        if result.returncode or line != expected:
            raise SmokeError(f"{program} --version returned {line!r} (exit {result.returncode}), expected {expected!r}")
        answers[program] = line
    return answers


def run_headless_smoke(extracted_root: Path, recording: Path, script: Path, out_dir: Path) -> dict:
    """Run extracted battleplan.exe --headless against isolated scratch data (never touches real user data)."""
    app = extracted_root / "battleplan.exe"
    if not app.is_file():
        raise SmokeError(f"battleplan.exe not found in {extracted_root}")
    rpw.ensure_not_user_appdata(out_dir)
    data_dir = out_dir / "isolated-data"
    elsewhere = out_dir / "isolated-env"
    data_dir.mkdir(parents=True, exist_ok=True)
    elsewhere.mkdir(parents=True, exist_ok=True)
    shot = out_dir / "shot.png"
    snapshot = out_dir / "snapshot.json"

    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(SECRET_PREFIXES)}
    env["LOCALAPPDATA"] = str(elsewhere)
    env["APPDATA"] = str(elsewhere)

    cmd = [
        str(app),
        "--headless",
        "--data",
        str(data_dir),
        "--recording",
        str(recording),
        "--script",
        str(script),
        "--snapshot",
        str(snapshot),
        "--shot",
        str(shot),
        "--size",
        "1280x720",
    ]
    done = subprocess.run(cmd, cwd=out_dir, env=env, capture_output=True, timeout=300)
    (out_dir / "headless.log").write_bytes(done.stdout + done.stderr)
    if done.returncode != 0:
        raise SmokeError(
            f"Headless battleplan.exe failed (exit {done.returncode}): "
            f"{done.stderr.decode('utf-8', 'replace').strip()[-2000:]}"
        )
    if not snapshot.is_file():
        raise SmokeError("Headless battleplan.exe exited 0 without writing snapshot.json.")
    if not shot.is_file() or shot.stat().st_size < 64:
        raise SmokeError("Headless battleplan.exe exited 0 without writing a non-empty shot.png.")
    return {
        "snapshot": snapshot.name,
        "shot": shot.name,
        "shot_bytes": shot.stat().st_size,
    }


def smoke_windows(
    *,
    manifest_path: Path,
    out_dir: Path,
    installer: Path | None = None,
    staged_dir: Path | None = None,
    spec_path: Path = rpw.DEFAULT_MANIFEST,
    seven_zip: Path | None = None,
    require_resources: bool = False,
    require_gui_subsystem: bool = False,
    release: str | None = None,
    recording: Path | None = None,
    script: Path | None = None,
) -> dict:
    if bool(installer) == bool(staged_dir):
        raise SmokeError("Pass exactly one of --installer or --staged.")
    rpw.ensure_not_user_appdata(out_dir)
    if out_dir.exists() and any(out_dir.iterdir()):
        raise SmokeError(f"Output directory {out_dir} is not empty; pass a new scratch folder.")

    spec = rpw.load_shipped_spec(spec_path)
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise SmokeError(f"Could not read package manifest {manifest_path}: {error}") from error

    if release is not None:
        if not installer or manifest.get("fixture_mode") is not False:
            raise SmokeError("A release check requires a non-fixture installer.")
        if manifest.get("version") != release:
            raise SmokeError(f"Expected release {release}, found {manifest.get('version')}")
        require_resources = True
    out_dir.mkdir(parents=True, exist_ok=True)
    problems = []

    if installer is not None:
        inst_meta = manifest.get("installer")
        if not inst_meta:
            problems.append("manifest has no installer metadata")
        else:
            actual_size = installer.stat().st_size
            actual_sha = rpw.sha256_file(installer)
            if actual_size != inst_meta.get("size"):
                problems.append(f"installer size {actual_size} != manifest {inst_meta.get('size')}")
            if actual_sha != inst_meta.get("sha256"):
                problems.append(f"installer sha256 {actual_sha} != manifest {inst_meta.get('sha256')}")
        try:
            setup_pe = rpw.inspect_pe(installer)
        except rpw.PackError as error:
            problems.append(f"installer PE invalid: {error}")
            setup_pe = None
        if setup_pe is not None:
            setup_ver = setup_pe.get("resources", {}).get("version", {}).get("strings", {})
            expected_name = f"BattlePlan ({manifest['channel_label']})"
            if setup_ver.get("ProductName") != expected_name:
                problems.append(
                    f"installer RT_VERSION ProductName is {setup_ver.get('ProductName')!r}, expected {expected_name!r}"
                )
            if setup_ver.get("ProductVersion") != manifest["version"]:
                problems.append(
                    f"installer RT_VERSION ProductVersion is {setup_ver.get('ProductVersion')!r}, expected {manifest['version']!r}"
                )
            if setup_ver.get("BattlePlanAtomicSetup") != "1":
                problems.append("installer lacks the BattlePlanAtomicSetup version resource required for in-place updates")
            if not setup_pe.get("resources", {}).get("group_icon_ids"):
                problems.append("installer is missing embedded RT_GROUP_ICON")
        extracted = extract_installer(installer, out_dir / "extracted", seven_zip)
        report, tree_problems = verify_directory_layout(
            extracted,
            manifest,
            spec,
            is_extracted_installer=True,
            require_resources=require_resources,
            require_gui_subsystem=require_gui_subsystem,
        )
        if setup_pe is not None:
            report["installer_pe"] = setup_pe
        problems.extend(tree_problems)
        target_root = extracted
    else:
        report, tree_problems = verify_directory_layout(
            staged_dir,
            manifest,
            spec,
            is_extracted_installer=False,
            require_resources=require_resources,
            require_gui_subsystem=require_gui_subsystem,
        )
        problems.extend(tree_problems)
        target_root = staged_dir

    if problems:
        raise SmokeError("Windows layout check failed:\n" + "\n".join(f"  - {line}" for line in problems))

    if release is not None:
        check_imports(target_root, spec)
        report["compiled_versions"] = compiled_versions(target_root, release, out_dir)
    if recording is not None and script is not None:
        report["headless"] = run_headless_smoke(target_root, recording, script, out_dir / "headless")

    report["version"] = manifest["version"]
    report["channel_label"] = manifest["channel_label"]
    report["fixture_mode"] = manifest.get("fixture_mode", False)
    (out_dir / "smoke-report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    return report


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--manifest", required=True, type=Path, help="windows-package-manifest.json produced by release_pack_windows.py")
    parser.add_argument("--out", required=True, type=Path, help="New scratch directory for extraction and report")
    parser.add_argument("--installer", type=Path, help="Compiled battleplan-<version>-x64-setup.exe to extract and verify")
    parser.add_argument("--staged", type=Path, help="Staged directory to verify without NSIS extraction")
    parser.add_argument("--shipped-spec", type=Path, default=rpw.DEFAULT_MANIFEST)
    parser.add_argument("--seven-zip", type=Path, help="Path to 7z.exe")
    parser.add_argument("--require-resources", action="store_true", help="Require the programs' RT_MANIFEST, RT_GROUP_ICON and RT_VERSION resources")
    parser.add_argument("--require-gui-subsystem", action="store_true", help="Require the programs with a window to open no console")
    parser.add_argument("--release", help="Require this release and run the extracted programs with --version")
    parser.add_argument("--recording", type=Path, help="Optional synthetic recording for headless smoke")
    parser.add_argument("--script", type=Path, help="Optional headless script JSON for headless smoke")
    args = parser.parse_args(argv)
    for name in ("manifest", "out", "installer", "staged", "shipped_spec", "seven_zip", "recording", "script"):
        value = getattr(args, name)
        if value is not None:
            setattr(args, name, Path(os.path.abspath(value)))
    return args


def main(argv=None) -> int:
    try:
        args = parse_args(argv)
        report = smoke_windows(
            manifest_path=args.manifest,
            out_dir=args.out,
            installer=args.installer,
            staged_dir=args.staged,
            spec_path=args.shipped_spec,
            seven_zip=args.seven_zip,
            require_resources=args.require_resources,
            require_gui_subsystem=args.require_gui_subsystem,
            release=args.release,
            recording=args.recording,
            script=args.script,
        )
        print(
            f"Windows layout verified: {report['verified_payload_count']} staged payload files"
            + (", W6 uninstall.exe" if report["verified_uninstaller"] else "")
            + f", {len(report['verified_nsis_internals'])} named NSIS internals, "
            + f"{len(report['shortcut_entries'])} shortcuts defined "
            + f"({report['version']} / {report['channel_label']})."
        )
        return 0
    except (SmokeError, rpw.PackError) as error:
        print(error, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
