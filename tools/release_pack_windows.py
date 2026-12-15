"""Standalone Windows x64 packer for BattlePlan (Python 3.11+).

Stages the owner-approved payload, generates THIRD-PARTY-NOTICES.txt from
packaging/windows/shipped.json, audits every PE file's architecture, imports and
embedded resources, compiles packaging/windows/BattlePlan.nsi with a verified
pinned makensis.exe, and writes windows-package-manifest.json recording exact
paths, types, byte sizes, SHA-256 hashes, PE metadata and named NSIS internals.

Never downloads tools or archives, never installs on the host machine, never
touches %LOCALAPPDATA%\\BattlePlan, and never publishes or signs anything.
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_MANIFEST = ROOT / "packaging" / "windows" / "shipped.json"
DEFAULT_NSI = ROOT / "packaging" / "windows" / "BattlePlan.nsi"
SEMVER = re.compile(r"^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.]+))?$")
RULE = "=" * 78
MACHINE_NAMES = {
    0x8664: "x86_64",
    0x014C: "x86",
    0xAA64: "arm64",
}
MAKENSIS_SECONDS = 1800
SUBSYSTEM_NAMES = {
    1: "native",
    2: "gui",
    3: "cui",
}
RT_ICON = 3
RT_GROUP_ICON = 14
RT_VERSION = 16
RT_MANIFEST = 24
VC_RUNTIME_PREFIXES = ("msvcp140", "vcruntime140", "concrt140", "vcomp140")
UCRT_PREFIXES = ("ucrtbase.dll", "api-ms-win-crt-")


class PackError(Exception):
    """Named refusal when a packaging input, pin or invariant fails."""


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def load_shipped_spec(path: Path = DEFAULT_MANIFEST) -> dict:
    try:
        spec = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise PackError(f"Could not read Windows shipped manifest {path}: {error}") from error
    if spec.get("platform") != "windows-x86_64":
        raise PackError(f"{path} is not a windows-x86_64 shipped manifest.")
    ids = [entry["id"] for entry in spec.get("entries", [])]
    expected_ids = [f"W{n}" for n in range(1, len(ids) + 1)]
    if not ids or ids != expected_ids:
        raise PackError(f"{path} entries must be numbered W1 to W{len(ids)} in order, found {ids}.")
    return spec


def parse_version(version: str, channel: str | None = None) -> tuple[str, str, str, str]:
    """Validate semver and return (channel, channel_label, other_label, vi_version)."""
    match = SEMVER.fullmatch(version)
    if not match:
        raise PackError(f"Invalid release version {version!r}: expected X.Y.Z or X.Y.Z-prerelease.")
    major, minor, patch, pre = match.groups()
    inferred = "nightly" if pre and pre.startswith("nightly.") else "preview" if pre and pre.startswith("preview.") else "stable"
    chosen = channel or inferred
    if chosen not in ("stable", "nightly", "preview"):
        raise PackError(f"Unsupported channel {chosen!r}: expected stable, nightly or preview.")
    if chosen == "nightly" and not (pre and pre.startswith("nightly.")):
        raise PackError(f"Nightly channel requires a -nightly.* version, got {version!r}.")
    if chosen == "stable" and pre is not None:
        raise PackError(f"Stable channel cannot carry a prerelease suffix, got {version!r}.")
    label = "Nightly" if chosen == "nightly" else "Alpha"
    other = "Alpha" if label == "Nightly" else "Nightly"
    vi_version = f"{int(major)}.{int(minor)}.{int(patch)}.0"
    return chosen, label, other, vi_version


def ensure_not_user_appdata(path: Path) -> None:
    """Refuse to write into the user's real %LOCALAPPDATA%\\BattlePlan or %APPDATA%\\BattlePlan."""
    resolved = path.resolve()
    for var in ("LOCALAPPDATA", "APPDATA"):
        base = os.environ.get(var)
        if not base:
            continue
        protected = (Path(base) / "BattlePlan").resolve()
        if resolved == protected or protected in resolved.parents:
            raise PackError(f"Refusing to write inside user data directory {protected}.")


def generate_notices(root: Path, spec: dict) -> tuple[str, list[dict]]:
    """Build THIRD-PARTY-NOTICES.txt deterministically from spec['notices']['components']."""
    components = spec["notices"]["components"]
    seen_files = set()
    sections = []
    sources = []
    for index, component in enumerate(components, 1):
        name = component["name"]
        use = component["use"]
        files = component["files"]
        if not files:
            raise PackError(f"Notice component {name!r} lists no licence files.")
        texts = []
        for rel in files:
            norm = Path(rel).as_posix()
            if norm in seen_files:
                raise PackError(f"Notice source {norm} is listed more than once.")
            seen_files.add(norm)
            full = root / norm
            if not full.is_file():
                raise PackError(f"Notice source {norm} is missing from the repository.")
            raw = full.read_bytes()
            try:
                text = raw.decode("utf-8")
            except UnicodeDecodeError as error:
                raise PackError(f"Notice source {norm} is not valid UTF-8: {error}") from error
            text = text.replace("\r\n", "\n")
            if not text.endswith("\n"):
                text += "\n"
            header_name = Path(norm).name
            texts.append(f"--- {header_name} ---\n\n{text}")
            sources.append({
                "path": norm,
                "size": len(raw),
                "sha256": sha256_bytes(raw),
            })
        sections.append(f"{RULE}\n{index}. {name}\n\n{use}\n{RULE}\n\n" + "\n".join(texts))
    toc = "\n".join(f"{index:>2}. {component['name']}" for index, component in enumerate(components, 1))
    body = (
        "BattlePlan third-party notices\n\n"
        "BattlePlan is free software under the MIT License, in LICENSE beside this file.\n"
        "It includes or is adapted from the components below. Each section names the component,\n"
        "what BattlePlan uses it for, and its licence text, verbatim.\n\n"
        f"{toc}\n\n"
        + "\n".join(sections)
    )
    return body, sources


def _rva_to_offset(rva: int, sections: list[tuple[int, int, int, int]]) -> int | None:
    for vaddr, vsize, raw_size, raw_ptr in sections:
        span = max(vsize, raw_size)
        if vaddr <= rva < vaddr + span:
            delta = rva - vaddr
            if delta < raw_size:
                return raw_ptr + delta
            return None
    return None


def _read_cstr(data: bytes, offset: int) -> str:
    end = data.find(b"\x00", offset)
    if end < 0:
        raise PackError("Unterminated ASCII string in PE table.")
    return data[offset:end].decode("ascii", errors="replace")


def _read_utf16_nul(data: bytes, offset: int, limit: int) -> tuple[str, int]:
    pos = offset
    units = []
    while pos + 2 <= limit:
        unit = struct.unpack_from("<H", data, pos)[0]
        pos += 2
        if unit == 0:
            break
        units.append(unit)
    text = b"".join(struct.pack("<H", u) for u in units).decode("utf-16-le", errors="replace")
    return text, pos


def _align4(pos: int) -> int:
    return (pos + 3) & ~3


def _parse_version_block(data: bytes, offset: int, limit: int) -> tuple[str, int, bytes, list, int]:
    if offset + 6 > limit:
        raise PackError("Truncated VS_VERSIONINFO block header.")
    total_len, value_len, value_type = struct.unpack_from("<HHH", data, offset)
    if total_len < 6 or offset + total_len > limit:
        raise PackError("Invalid VS_VERSIONINFO block length.")
    block_end = offset + total_len
    key, pos = _read_utf16_nul(data, offset + 6, block_end)
    pos = _align4(pos)
    byte_len = value_len * 2 if value_type == 1 else value_len
    if pos + byte_len > block_end:
        raise PackError(f"VS_VERSIONINFO value out of bounds for {key!r}.")
    value = data[pos:pos + byte_len]
    pos += byte_len
    children = []
    while True:
        pos = _align4(pos)
        if pos >= block_end:
            break
        child = _parse_version_block(data, pos, block_end)
        children.append(child)
        pos = child[4]
    return key, value_type, value, children, block_end


def _parse_version_resource(blob: bytes) -> dict:
    key, _, value, children, _ = _parse_version_block(blob, 0, len(blob))
    if key != "VS_VERSION_INFO":
        raise PackError(f"Unexpected root version resource key {key!r}.")
    result = {"fixed": None, "strings": {}}
    if len(value) >= 52:
        fields = struct.unpack_from("<13I", value, 0)
        if fields[0] == 0xFEEF04BD:
            file_ver = [fields[2] >> 16, fields[2] & 0xFFFF, fields[3] >> 16, fields[3] & 0xFFFF]
            prod_ver = [fields[4] >> 16, fields[4] & 0xFFFF, fields[5] >> 16, fields[5] & 0xFFFF]
            result["fixed"] = {
                "file_version": ".".join(str(x) for x in file_ver),
                "product_version": ".".join(str(x) for x in prod_ver),
                "file_flags": fields[7],
            }
    for c_key, _, _, c_children, _ in children:
        if c_key != "StringFileInfo":
            continue
        for _, _, _, table_children, _ in c_children:
            for s_key, _, s_val, _, _ in table_children:
                decoded = s_val.decode("utf-16-le", errors="replace").rstrip("\x00")
                result["strings"][s_key] = decoded
    return result


def _walk_rsrc(data: bytes, rsrc_base: int, sections: list[tuple[int, int, int, int]]) -> dict:
    """Extract RT_ICON, RT_GROUP_ICON, RT_VERSION and RT_MANIFEST from a PE .rsrc section."""
    if rsrc_base + 16 > len(data):
        return {}

    def read_dir(dir_off: int) -> list[tuple[int | str, bool, int]]:
        if dir_off + 16 > len(data):
            return []
        _, _, _, _, n_named, n_id = struct.unpack_from("<IIHHHH", data, dir_off)
        out = []
        cursor = dir_off + 16
        for _ in range(n_named + n_id):
            if cursor + 8 > len(data):
                break
            name_or_id, data_or_sub = struct.unpack_from("<II", data, cursor)
            cursor += 8
            if name_or_id & 0x80000000:
                str_off = rsrc_base + (name_or_id & 0x7FFFFFFF)
                if str_off + 2 <= len(data):
                    chars = struct.unpack_from("<H", data, str_off)[0]
                    key = data[str_off + 2:str_off + 2 + chars * 2].decode("utf-16-le", errors="replace")
                else:
                    key = ""
            else:
                key = name_or_id
            is_dir = bool(data_or_sub & 0x80000000)
            target = data_or_sub & 0x7FFFFFFF
            out.append((key, is_dir, target))
        return out

    def leaf_bytes(leaf_off: int) -> bytes | None:
        if leaf_off + 16 > len(data):
            return None
        rva, size, _, _ = struct.unpack_from("<IIII", data, leaf_off)
        raw = _rva_to_offset(rva, sections)
        if raw is None or raw + size > len(data):
            return None
        return data[raw:raw + size]

    collected: dict[int | str, list[tuple[int | str, bytes]]] = {}
    for type_key, is_dir, type_target in read_dir(rsrc_base):
        if not is_dir:
            continue
        items = []
        for name_key, name_is_dir, name_target in read_dir(rsrc_base + type_target):
            if name_is_dir:
                for _, lang_is_dir, lang_target in read_dir(rsrc_base + name_target):
                    if not lang_is_dir:
                        blob = leaf_bytes(rsrc_base + lang_target)
                        if blob is not None:
                            items.append((name_key, blob))
                            break
            else:
                blob = leaf_bytes(rsrc_base + name_target)
                if blob is not None:
                    items.append((name_key, blob))
        if items:
            collected[type_key] = items

    summary: dict = {}
    if RT_ICON in collected:
        summary["icon_ids"] = [item[0] for item in collected[RT_ICON]]
        summary["icon_count"] = len(collected[RT_ICON])
    if RT_GROUP_ICON in collected:
        group_ids = []
        frame_counts = []
        for name_key, blob in collected[RT_GROUP_ICON]:
            group_ids.append(name_key)
            if len(blob) >= 6:
                _, _, count = struct.unpack_from("<HHH", blob, 0)
                frame_counts.append(count)
        summary["group_icon_ids"] = group_ids
        summary["group_icon_frames"] = frame_counts
    if RT_MANIFEST in collected:
        manifest_text = collected[RT_MANIFEST][0][1].decode("utf-8", errors="replace")
        summary["manifest"] = {
            "id": collected[RT_MANIFEST][0][0],
            "bytes": len(collected[RT_MANIFEST][0][1]),
            "segment_heap": "SegmentHeap" in manifest_text,
            "common_controls_v6": "Microsoft.Windows.Common-Controls" in manifest_text,
        }
    if RT_VERSION in collected:
        summary["version"] = _parse_version_resource(collected[RT_VERSION][0][1])
    return summary


def inspect_pe(path: Path) -> dict:
    """Parse a Windows PE32/PE32+ file and return architecture, imports, CRT usage and resources."""
    data = path.read_bytes()
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise PackError(f"{path.name} is not a PE file (missing MZ header).")
    pe_offset = struct.unpack_from("<I", data, 0x3C)[0]
    if pe_offset + 24 > len(data) or data[pe_offset:pe_offset + 4] != b"PE\x00\x00":
        raise PackError(f"{path.name} is not a PE file (missing PE signature).")
    machine, num_sections, _, _, _, opt_size, characteristics = struct.unpack_from("<HHIIIHH", data, pe_offset + 4)
    opt_off = pe_offset + 24
    if opt_off + opt_size > len(data) or opt_size < 24:
        raise PackError(f"{path.name} has a truncated optional header.")
    magic = struct.unpack_from("<H", data, opt_off)[0]
    if magic == 0x020B:
        is_pe64 = True
        image_base = struct.unpack_from("<Q", data, opt_off + 24)[0]
        subsystem = struct.unpack_from("<H", data, opt_off + 68)[0]
        dll_chars = struct.unpack_from("<H", data, opt_off + 70)[0]
        num_dirs = struct.unpack_from("<I", data, opt_off + 108)[0]
        dirs_off = opt_off + 112
    elif magic == 0x010B:
        is_pe64 = False
        image_base = struct.unpack_from("<I", data, opt_off + 28)[0]
        subsystem = struct.unpack_from("<H", data, opt_off + 68)[0]
        dll_chars = struct.unpack_from("<H", data, opt_off + 70)[0]
        num_dirs = struct.unpack_from("<I", data, opt_off + 92)[0]
        dirs_off = opt_off + 96
    else:
        raise PackError(f"{path.name} has unknown PE optional magic 0x{magic:04x}.")

    data_dirs = []
    max_dirs = min(num_dirs, max(0, (opt_off + opt_size - dirs_off) // 8))
    for i in range(max_dirs):
        rva, size = struct.unpack_from("<II", data, dirs_off + i * 8)
        data_dirs.append((rva, size))

    sec_off = opt_off + opt_size
    sections = []
    for i in range(num_sections):
        entry_off = sec_off + i * 40
        if entry_off + 40 > len(data):
            raise PackError(f"{path.name} has truncated section headers.")
        vsize, vaddr, raw_size, raw_ptr = struct.unpack_from("<IIII", data, entry_off + 8)
        sections.append((vaddr, vsize, raw_size, raw_ptr))

    direct_imports = []
    if len(data_dirs) > 1 and data_dirs[1][0] != 0:
        imp_off = _rva_to_offset(data_dirs[1][0], sections)
        if imp_off is not None:
            while imp_off + 20 <= len(data):
                oft, ts, fwd, name_rva, ft = struct.unpack_from("<IIIII", data, imp_off)
                if oft == 0 and ts == 0 and fwd == 0 and name_rva == 0 and ft == 0:
                    break
                name_off = _rva_to_offset(name_rva, sections)
                if name_off is not None:
                    direct_imports.append(_read_cstr(data, name_off))
                imp_off += 20

    delay_imports = []
    if len(data_dirs) > 13 and data_dirs[13][0] != 0:
        dly_off = _rva_to_offset(data_dirs[13][0], sections)
        if dly_off is not None:
            while dly_off + 32 <= len(data):
                attrs, name_rva, hmod, iat, int_tab, biat, uiat, ts = struct.unpack_from("<IIIIIIII", data, dly_off)
                if attrs == 0 and name_rva == 0 and hmod == 0 and iat == 0 and int_tab == 0:
                    break
                effective_rva = name_rva if (attrs & 1) else (name_rva - image_base)
                name_off = _rva_to_offset(effective_rva, sections)
                if name_off is not None:
                    delay_imports.append(_read_cstr(data, name_off))
                dly_off += 32

    resources = {}
    if len(data_dirs) > 2 and data_dirs[2][0] != 0:
        rsrc_off = _rva_to_offset(data_dirs[2][0], sections)
        if rsrc_off is not None:
            resources = _walk_rsrc(data, rsrc_off, sections)

    all_imports = direct_imports + delay_imports
    vc_runtime_imports = sorted(
        {dll for dll in all_imports if dll.lower().startswith(VC_RUNTIME_PREFIXES)},
        key=str.lower,
    )
    ucrt_imports = sorted(
        {dll for dll in all_imports if dll.lower().startswith(UCRT_PREFIXES)},
        key=str.lower,
    )
    return {
        "format": "PE32+" if is_pe64 else "PE32",
        "machine": MACHINE_NAMES.get(machine, f"0x{machine:04x}"),
        "is_dll": bool(characteristics & 0x2000),
        "subsystem": SUBSYSTEM_NAMES.get(subsystem, f"0x{subsystem:x}"),
        "dll_characteristics": dll_chars,
        "direct_imports": sorted(set(direct_imports), key=str.lower),
        "delay_imports": sorted(set(delay_imports), key=str.lower),
        "vc_runtime_imports": vc_runtime_imports,
        "ucrt_imports": ucrt_imports,
        "requires_vc_redist": bool(vc_runtime_imports),
        "resources": resources,
    }


def extract_dxc_from_archive(archive: Path, stage_dir: Path, spec: dict, allow_unpinned: bool) -> dict:
    """Verify the pinned DXC archive SHA-256 and extract only dxcompiler.dll and dxil.dll."""
    dxc_spec = spec["tools"]["dxc"]
    if not archive.is_file():
        raise PackError(
            f"DXC archive not found at {archive}. "
            f"Supply pinned {dxc_spec['archive_name']} ({dxc_spec['version']}, "
            f"SHA-256 {dxc_spec['archive_sha256']}) via --dxc-archive."
        )
    digest = sha256_file(archive)
    pinned = digest == dxc_spec["archive_sha256"]
    if not pinned and not allow_unpinned:
        raise PackError(
            f"DXC archive SHA-256 mismatch for {archive.name}: "
            f"expected {dxc_spec['archive_sha256']}, got {digest}."
        )
    members = dxc_spec["members"]
    try:
        with zipfile.ZipFile(archive, "r") as zf:
            names = {info.filename.replace("\\", "/"): info for info in zf.infolist()}
            for dest_name, member_path in members.items():
                if member_path not in names:
                    raise PackError(f"DXC archive {archive.name} is missing required member {member_path}.")
                data = zf.read(names[member_path])
                (stage_dir / dest_name).write_bytes(data)
    except zipfile.BadZipFile as error:
        raise PackError(f"DXC archive {archive.name} is not a valid ZIP archive: {error}") from error
    return {
        "name": dxc_spec["name"],
        "version": dxc_spec["version"],
        "archive_name": archive.name,
        "archive_sha256": digest,
        "pinned": pinned,
    }


def stage_dxc_from_dir(dxc_dir: Path, stage_dir: Path, spec: dict, allow_unpinned: bool) -> dict:
    if not allow_unpinned:
        raise PackError("--dxc-dir is permitted only with --allow-unpinned-fixtures; use --dxc-archive for pinned builds.")
    dxc_spec = spec["tools"]["dxc"]
    for dest_name in dxc_spec["members"]:
        src = dxc_dir / dest_name
        if not src.is_file():
            raise PackError(f"Fixture DXC directory is missing {dest_name}.")
        shutil.copy2(src, stage_dir / dest_name)
    return {
        "name": dxc_spec["name"],
        "version": "fixture",
        "archive_name": None,
        "archive_sha256": None,
        "pinned": False,
    }


def verify_makensis(makensis: Path, spec: dict, expected_sha256: str | None, allow_unpinned: bool) -> dict:
    """Verify makensis.exe version and SHA-256 without downloading anything."""
    nsis_spec = spec["tools"]["nsis"]
    if not makensis.is_file():
        raise PackError(
            f"NSIS compiler makensis.exe not found at {makensis}. "
            f"Install pinned NSIS {nsis_spec['version']} and pass --makensis <path>."
        )
    try:
        done = subprocess.run([str(makensis), "/VERSION"], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=30)
    except OSError as error:
        raise PackError(f"Could not start makensis at {makensis}: {error}") from error
    if done.returncode != 0:
        raise PackError(f"makensis /VERSION failed (exit {done.returncode}): {done.stderr.strip()}")
    reported = done.stdout.strip()
    if reported != nsis_spec["version_output"] and not allow_unpinned:
        raise PackError(
            f"NSIS version mismatch: expected {nsis_spec['version_output']}, got {reported!r}."
        )
    actual_sha = sha256_file(makensis)
    bin_candidate = makensis.parent / "Bin" / "makensis.exe"
    bin_sha = sha256_file(bin_candidate) if bin_candidate.is_file() else None

    if expected_sha256:
        expected_lower = expected_sha256.lower()
        pinned = actual_sha == expected_lower or (bin_sha is not None and bin_sha == expected_lower)
        if not pinned:
            raise PackError(
                f"makensis.exe SHA-256 mismatch: expected {expected_lower}, got {actual_sha}"
                + (f" (Bin/makensis.exe: {bin_sha})" if bin_sha else "") + "."
            )
    else:
        accepted_bin = nsis_spec["bin_makensis_sha256"].lower()
        accepted_wrapper = nsis_spec["wrapper_makensis_sha256"].lower()
        pinned = (
            actual_sha == accepted_bin
            or (actual_sha == accepted_wrapper and bin_sha == accepted_bin)
        )
        if not pinned and not allow_unpinned:
            raise PackError(
                f"makensis.exe SHA-256 mismatch: got {actual_sha}"
                + (f" (Bin/makensis.exe: {bin_sha})" if bin_sha else "")
                + f", expected pinned {accepted_bin} (or wrapper {accepted_wrapper} + Bin {accepted_bin})."
            )
    return {
        "name": nsis_spec["name"],
        "version": reported,
        "binary_name": makensis.name,
        "sha256": actual_sha,
        "bin_sha256": bin_sha,
        "pinned": pinned,
    }


def build_cargo_binaries(
    root: Path,
    spec: dict,
    profile: str,
    version: str,
    cargo_wrapper: Path | None,
    stage_dir: Path,
) -> None:
    """Build every Cargo entry with Cargo JSON output and stage each exact artifact."""
    cargo_entries = [entry for entry in spec["entries"] if entry["origin"] == "cargo"]
    cmd = []
    if cargo_wrapper is not None:
        if cargo_wrapper.suffix.lower() == ".sh":
            git_bash = Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / "Git" / "bin" / "bash.exe"
            bash_bin = str(git_bash) if git_bash.is_file() else (shutil.which("bash") or "bash")
            cmd.extend([bash_bin, str(cargo_wrapper)])
        else:
            cmd.append(str(cargo_wrapper))
    elif os.environ.get("GITHUB_ACTIONS"):
        cmd.append("cargo")
    else:
        cmd.extend([sys.executable, str(Path(__file__).with_name("cargo.py")), "--local"])
    cmd.extend(["build", "--locked", "--message-format=json", "--profile", profile])
    for entry in cargo_entries:
        cmd.extend(["-p", entry["cargo_package"]])
        if entry["cargo_kind"] == "bin":
            cmd.extend(["--bin", entry["cargo_target"]])
        elif entry["cargo_kind"] == "cdylib":
            cmd.append("--lib")

    env = dict(os.environ)
    env["BATTLEPLAN_VERSION"] = version
    done = subprocess.run(cmd, cwd=root, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if done.returncode != 0:
        tail = (done.stderr or done.stdout or "").strip()[-3000:]
        raise PackError(f"Cargo build failed (exit {done.returncode}):\n{tail}")

    found: dict[str, Path] = {}
    for line in done.stdout.splitlines():
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if msg.get("reason") != "compiler-artifact":
            continue
        target = msg.get("target", {})
        t_name = target.get("name")
        t_kinds = set(target.get("kind", []))
        for entry in cargo_entries:
            if t_name == entry["cargo_target"] and entry["cargo_kind"] in t_kinds:
                for filename in msg.get("filenames", []):
                    candidate = Path(filename)
                    if candidate.name.lower() == entry["path"].lower() and candidate.is_file():
                        found[entry["id"]] = candidate

    missing = [f"{entry['id']} ({entry['path']})" for entry in cargo_entries if entry["id"] not in found]
    if missing:
        raise PackError(f"Cargo did not emit required artifacts: {', '.join(missing)}.")
    for entry in cargo_entries:
        shutil.copy2(found[entry["id"]], stage_dir / entry["path"])


def stage_prebuilt_binaries(prebuilt_dir: Path, spec: dict, stage_dir: Path) -> None:
    cargo_entries = [entry for entry in spec["entries"] if entry["origin"] == "cargo"]
    missing = []
    for entry in cargo_entries:
        src = prebuilt_dir / entry["path"]
        if not src.is_file():
            missing.append(f"{entry['id']} ({entry['path']})")
        else:
            shutil.copy2(src, stage_dir / entry["path"])
    if missing:
        raise PackError(f"Prebuilt directory {prebuilt_dir} is missing: {', '.join(missing)}.")


def find_seven_zip(override: Path | None = None) -> Path | None:
    if override is not None:
        return override if override.is_file() else None
    found = shutil.which("7z") or r"C:\Program Files\7-Zip\7z.exe"
    candidate = Path(found)
    return candidate if candidate.is_file() else None


def inspect_nsis_archive(installer: Path, seven_zip: Path, spec: dict) -> tuple[dict | None, list[dict]]:
    """Extract installer into a temporary folder with 7-Zip to record W8 and named NSIS internals."""
    with tempfile.TemporaryDirectory() as tmp:
        extracted = Path(tmp) / "extracted"
        extracted.mkdir()
        done = subprocess.run([str(seven_zip), "x", "-y", f"-o{extracted}", str(installer)], capture_output=True)
        if done.returncode != 0:
            raise PackError(f"7-Zip failed to open compiled installer (exit {done.returncode}).")
        root = extracted / "$INSTDIR" if (extracted / "$INSTDIR").is_dir() else extracted
        payload_names = {
            entry["path"]
            for entry in spec["entries"]
            if entry["location"] == "install_dir" and entry["origin"] != "nsis_generated"
        }
        uninstaller_info = None
        internals = []
        for item in sorted(root.rglob("*")):
            if item.is_dir():
                continue
            rel = item.relative_to(root).as_posix()
            if rel in payload_names:
                continue
            if rel == "uninstall.exe":
                uninstaller_info = {
                    "size": item.stat().st_size,
                    "sha256": sha256_file(item),
                    "pe": inspect_pe(item),
                }
                continue
            internals.append({
                "path": rel,
                "type": "symlink" if item.is_symlink() else "file",
                "size": item.stat().st_size,
                "sha256": sha256_file(item),
            })
        return uninstaller_info, internals


def compile_nsis(
    makensis: Path,
    nsi_script: Path,
    stage_dir: Path,
    icon_path: Path,
    out_file: Path,
    version: str,
    vi_version: str,
    label: str,
    other_label: str,
    coordination_include: Path | None,
) -> None:
    if not nsi_script.is_file():
        raise PackError(f"NSIS script not found: {nsi_script}")
    if not icon_path.is_file():
        raise PackError(f"Channel icon not found: {icon_path}")
    cmd = [
        str(makensis),
        "/V3",
        "/NOCONFIG",
        f"/DBP_VERSION={version}",
        f"/DBP_VI_VERSION={vi_version}",
        f"/DBP_CHANNEL_LABEL={label}",
        f"/DBP_OTHER_CHANNEL_LABEL={other_label}",
        f"/DBP_STAGE_DIR={stage_dir}",
        f"/DBP_ICON={icon_path}",
        f"/DBP_OUT_FILE={out_file}",
    ]
    if coordination_include is not None:
        if not coordination_include.is_file():
            raise PackError(f"Coordination include not found: {coordination_include}")
        cmd.append(f"/DBP_COORDINATION_INCLUDE={coordination_include}")
    cmd.append(str(nsi_script))
    started = time.monotonic()
    try:
        done = subprocess.run(cmd, cwd=nsi_script.parent, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=MAKENSIS_SECONDS)
    except subprocess.TimeoutExpired as error:
        raise PackError(f"makensis did not finish within {MAKENSIS_SECONDS} s compressing the setup.") from error
    print(f"makensis compressed the setup in {time.monotonic() - started:.0f} s.", flush=True)
    if done.returncode != 0:
        detail = (done.stdout + "\n" + done.stderr).strip()[-3000:]
        raise PackError(f"makensis failed (exit {done.returncode}):\n{detail}")
    if not out_file.is_file():
        raise PackError(f"makensis exited 0 without creating {out_file.name}.")


def pack_windows(
    *,
    version: str,
    out_dir: Path,
    channel: str | None = None,
    profile: str = "release",
    manifest_path: Path = DEFAULT_MANIFEST,
    nsi_path: Path = DEFAULT_NSI,
    dxc_archive: Path | None = None,
    dxc_dir: Path | None = None,
    makensis: Path | None = None,
    makensis_sha256: str | None = None,
    seven_zip: Path | None = None,
    prebuilt_dir: Path | None = None,
    build_cargo: bool = False,
    cargo_wrapper: Path | None = None,
    stage_only: bool = False,
    allow_unpinned_fixtures: bool = False,
    coordination_include: Path | None = None,
    root: Path = ROOT,
) -> dict:
    spec = load_shipped_spec(manifest_path)
    chosen_channel, label, other_label, vi_version = parse_version(version, channel)
    ensure_not_user_appdata(out_dir)

    if out_dir.exists() and any(out_dir.iterdir()):
        raise PackError(f"Output directory {out_dir} is not empty; pass a new or empty scratch folder.")
    if bool(prebuilt_dir) == bool(build_cargo):
        raise PackError("Specify exactly one of --prebuilt-dir or --build-cargo.")
    if not dxc_archive and not dxc_dir:
        dxc_spec = spec["tools"]["dxc"]
        raise PackError(
            f"Missing DXC input: pass --dxc-archive <path to {dxc_spec['archive_name']}> "
            f"(version {dxc_spec['version']}, official source {dxc_spec['source_url']}, "
            f"expected SHA-256 {dxc_spec['archive_sha256']}). No downloads are performed automatically."
        )

    nsis_tool = None
    nsis_info = None
    if not stage_only:
        candidate_nsis = makensis
        if candidate_nsis is None:
            from_path = shutil.which("makensis")
            if from_path:
                candidate_nsis = Path(from_path)
        if candidate_nsis is None:
            nsis_spec = spec["tools"]["nsis"]
            raise PackError(
                f"NSIS compiler makensis.exe was not found on PATH. "
                f"Pass --makensis <path> for pinned NSIS {nsis_spec['version']} "
                f"(expected Bin/makensis.exe SHA-256 {nsis_spec['bin_makensis_sha256']}), "
                "or pass --stage-only to stage without building the installer."
            )
        nsis_info = verify_makensis(candidate_nsis, spec, makensis_sha256, allow_unpinned_fixtures)
        nsis_tool = candidate_nsis

    out_dir.mkdir(parents=True, exist_ok=True)
    stage_dir = out_dir / "stage"
    stage_dir.mkdir()

    if build_cargo:
        build_cargo_binaries(root, spec, profile, version, cargo_wrapper, stage_dir)
    else:
        stage_prebuilt_binaries(prebuilt_dir, spec, stage_dir)

    if dxc_archive is not None:
        dxc_info = extract_dxc_from_archive(dxc_archive, stage_dir, spec, allow_unpinned_fixtures)
    else:
        dxc_info = stage_dxc_from_dir(dxc_dir, stage_dir, spec, allow_unpinned_fixtures)

    license_src = root / "LICENSE"
    if not license_src.is_file():
        raise PackError(f"Repository LICENSE file is missing at {license_src}.")
    shutil.copy2(license_src, stage_dir / "LICENSE")

    notices_text, notice_sources = generate_notices(root, spec)
    (stage_dir / spec["notices"]["file"]).write_bytes(notices_text.encode("utf-8"))

    expected_stage_names = sorted(
        entry["path"]
        for entry in spec["entries"]
        if entry["location"] == "install_dir" and entry["origin"] != "nsis_generated"
    )
    actual_stage_names = sorted(p.relative_to(stage_dir).as_posix() for p in stage_dir.rglob("*") if not p.is_dir())
    if actual_stage_names != expected_stage_names:
        raise PackError(
            f"Staged payload mismatch: expected {expected_stage_names}, found {actual_stage_names}."
        )

    forbidden = {name.lower() for name in spec.get("forbidden_imports", [])}
    manifest_entries = []
    for entry in spec["entries"]:
        resolved_path = entry["path"].replace("{label}", label)
        record = {
            "id": entry["id"],
            "path": resolved_path,
            "location": entry["location"],
            "type": entry["type"],
            "origin": entry["origin"],
            "startable": entry["startable"],
        }
        if "target" in entry:
            record["target"] = entry["target"]
        if entry["location"] == "install_dir" and entry["origin"] != "nsis_generated":
            staged_file = stage_dir / resolved_path
            record["size"] = staged_file.stat().st_size
            record["sha256"] = sha256_file(staged_file)
            if entry.get("pe"):
                pe_info = inspect_pe(staged_file)
                expected_machine = entry.get("expected_machine")
                if expected_machine and pe_info["machine"] != expected_machine:
                    raise PackError(
                        f"{entry['id']} ({resolved_path}) has PE machine {pe_info['machine']}, "
                        f"expected {expected_machine}."
                    )
                bad_imports = [
                    dll
                    for dll in (*pe_info["direct_imports"], *pe_info["delay_imports"])
                    if dll.lower() in forbidden
                ]
                if bad_imports:
                    raise PackError(
                        f"{entry['id']} ({resolved_path}) imports forbidden DLL(s): {', '.join(sorted(bad_imports))}."
                    )
                record["pe"] = pe_info
        manifest_entries.append(record)

    installer_info = None
    nsis_internals: list[dict] = []
    if not stage_only:
        icon_rel = spec["product"]["icons"][label]
        icon_path = root / icon_rel
        installer_name = spec["installer_pattern"].format(version=version)
        installer_path = out_dir / installer_name
        compile_nsis(
            nsis_tool,
            nsi_path,
            stage_dir,
            icon_path,
            installer_path,
            version,
            vi_version,
            label,
            other_label,
            coordination_include,
        )
        installer_info = {
            "filename": installer_name,
            "size": installer_path.stat().st_size,
            "sha256": sha256_file(installer_path),
            "pe": inspect_pe(installer_path),
        }
        sz = find_seven_zip(seven_zip)
        if sz is not None:
            uninst_info, nsis_internals = inspect_nsis_archive(installer_path, sz, spec)
            for record in manifest_entries:
                if record["id"] == "W8":
                    if uninst_info is not None:
                        record["size"] = uninst_info["size"]
                        record["sha256"] = uninst_info["sha256"]
                        record["pe"] = uninst_info["pe"]
                        record["generated_at_install"] = False
                    else:
                        record["generated_at_install"] = True
                    break

    manifest = {
        "schema_version": spec["schema_version"],
        "platform": spec["platform"],
        "version": version,
        "vi_version": vi_version,
        "channel": chosen_channel,
        "channel_label": label,
        "profile": profile,
        "fixture_mode": allow_unpinned_fixtures,
        "install_root": spec["install_root"],
        "installer": installer_info,
        "tools": {
            "dxc": dxc_info,
            "nsis": nsis_info,
        },
        "entries": manifest_entries,
        "nsis_internals": nsis_internals,
        "notices_sources": notice_sources,
    }
    manifest_out = out_dir / "windows-package-manifest.json"
    manifest_out.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return manifest


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--version", required=True, help="Release semver (e.g. 0.1.1 or 0.1.1-nightly.20261202.1)")
    parser.add_argument("--out", required=True, type=Path, help="New or empty output scratch folder")
    parser.add_argument("--channel", choices=("stable", "nightly", "preview"))
    parser.add_argument("--profile", default="release", choices=("release", "release-lto"))
    parser.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    parser.add_argument("--nsi", type=Path, default=DEFAULT_NSI)
    parser.add_argument("--dxc-archive", type=Path, help="Local path to pinned dxc_2026_07_29.zip")
    parser.add_argument("--dxc-dir", type=Path, help="Fixture directory with dxcompiler.dll and dxil.dll (--allow-unpinned-fixtures only)")
    parser.add_argument("--makensis", type=Path, help="Path to pinned NSIS makensis.exe")
    parser.add_argument("--makensis-sha256", help="Optional explicit expected SHA-256 for makensis.exe")
    parser.add_argument("--seven-zip", type=Path, help="Path to 7z.exe for recording W8 and NSIS internals")
    parser.add_argument("--prebuilt-dir", type=Path, help="Folder containing the prebuilt Cargo binaries")
    parser.add_argument("--build-cargo", action="store_true", help="Build the Cargo binaries")
    parser.add_argument("--cargo-wrapper", type=Path, help="Optional build queue wrapper script for Cargo")
    parser.add_argument("--stage-only", action="store_true", help="Stage W1-W7 and manifest without invoking makensis")
    parser.add_argument("--allow-unpinned-fixtures", action="store_true", help="Allow synthetic fixture inputs with unpinned hashes")
    parser.add_argument("--coordination-include", type=Path, help="Optional NSIS coordination include override (P4 seam)")
    args = parser.parse_args(argv)
    for name in ("out", "manifest", "nsi", "dxc_archive", "dxc_dir", "makensis", "seven_zip", "prebuilt_dir", "cargo_wrapper", "coordination_include"):
        value = getattr(args, name)
        if value is not None:
            setattr(args, name, Path(os.path.abspath(value)))
    return args


def main(argv=None) -> int:
    try:
        args = parse_args(argv)
        manifest = pack_windows(
            version=args.version,
            out_dir=args.out,
            channel=args.channel,
            profile=args.profile,
            manifest_path=args.manifest,
            nsi_path=args.nsi,
            dxc_archive=args.dxc_archive,
            dxc_dir=args.dxc_dir,
            makensis=args.makensis,
            makensis_sha256=args.makensis_sha256,
            seven_zip=args.seven_zip,
            prebuilt_dir=args.prebuilt_dir,
            build_cargo=args.build_cargo,
            cargo_wrapper=args.cargo_wrapper,
            stage_only=args.stage_only,
            allow_unpinned_fixtures=args.allow_unpinned_fixtures,
            coordination_include=args.coordination_include,
        )
        summary = f"Staged {len(manifest['entries'])} inventory rows in {args.out}"
        if manifest["installer"]:
            summary += f"; installer {manifest['installer']['filename']} ({manifest['installer']['size']:,} bytes, sha256 {manifest['installer']['sha256']})"
        print(summary)
        return 0
    except PackError as error:
        print(f"pack failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
