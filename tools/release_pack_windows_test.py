import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
import uuid
import zipfile
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
ROOT = TOOLS.parent
sys.path[:0] = [str(TOOLS), str(TOOLS / "blood")]

import release_pack_windows as rpw
import release_smoke_windows as rsw
import stamp


def _align(value: int, step: int) -> int:
    return (value + step - 1) & ~(step - 1)


def _utf16_nul(text: str) -> bytes:
    return text.encode("utf-16-le") + b"\x00\x00"


def _version_block(key: str, value_type: int, value_len: int, value: bytes, children: list[bytes]) -> bytes:
    out = bytearray(struct.pack("<HHH", 0, value_len, value_type))
    out.extend(_utf16_nul(key))
    while len(out) % 4:
        out.append(0)
    out.extend(value)
    for child in children:
        while len(out) % 4:
            out.append(0)
        out.extend(child)
    struct.pack_into("<H", out, 0, len(out))
    return bytes(out)


def _version_string(key: str, value: str) -> bytes:
    encoded = _utf16_nul(value)
    return _version_block(key, 1, len(encoded) // 2, encoded, [])


def build_synthetic_version_info(version: str, product_name: str, original_filename: str = "battleplan.exe", description: str | None = None) -> bytes:
    core = version.split("-", 1)[0].split(".")
    nums = [int(core[i]) if i < len(core) else 0 for i in range(4)]
    ms = (nums[0] << 16) | nums[1]
    ls = (nums[2] << 16) | nums[3]
    fixed = struct.pack("<13I", 0xFEEF04BD, 0x00010000, ms, ls, ms, ls, 0x3F, 0x2 if "-" in version else 0, 0x00040004, 1, 0, 0, 0)
    entries = [
        _version_string("CompanyName", "BattlePlan"),
        _version_string("FileDescription", description or product_name),
        _version_string("FileVersion", version),
        _version_string("InternalName", original_filename),
        _version_string("OriginalFilename", original_filename),
        _version_string("ProductName", product_name),
        _version_string("ProductVersion", version),
    ]
    table = _version_block("040904b0", 1, 0, b"", entries)
    sfi = _version_block("StringFileInfo", 1, 0, b"", [table])
    var = _version_block("Translation", 0, 4, struct.pack("<HH", 0x0409, 0x04B0), [])
    vfi = _version_block("VarFileInfo", 1, 0, b"", [var])
    return _version_block("VS_VERSION_INFO", 0, 52, fixed, [sfi, vfi])


def _build_rsrc_section(base_rva: int, resources: list[tuple[int, int, bytes]]) -> bytes:
    """Build a minimal 3-level .rsrc section for integer (type_id, name_id, blob) resources."""
    by_type: dict[int, list[tuple[int, bytes]]] = {}
    for res_type, res_id, blob in resources:
        by_type.setdefault(res_type, []).append((res_id, blob))
    sorted_types = sorted(by_type)

    root_size = 16 + 8 * len(sorted_types)
    type_dir_offsets = {}
    cursor = root_size
    for t in sorted_types:
        type_dir_offsets[t] = cursor
        cursor += 16 + 8 * len(by_type[t])

    lang_dir_offsets = {}
    for t in sorted_types:
        for res_id, _ in sorted(by_type[t]):
            lang_dir_offsets[(t, res_id)] = cursor
            cursor += 16 + 8

    leaf_offsets = {}
    for t in sorted_types:
        for res_id, _ in sorted(by_type[t]):
            leaf_offsets[(t, res_id)] = cursor
            cursor += 16

    data_offsets = {}
    for t in sorted_types:
        for res_id, blob in sorted(by_type[t]):
            cursor = _align(cursor, 4)
            data_offsets[(t, res_id)] = cursor
            cursor += len(blob)

    out = bytearray(_align(cursor, 4))
    struct.pack_into("<IIHHHH", out, 0, 0, 0, 0, 0, 0, len(sorted_types))
    for idx, t in enumerate(sorted_types):
        struct.pack_into("<II", out, 16 + idx * 8, t, 0x80000000 | type_dir_offsets[t])

    for t in sorted_types:
        items = sorted(by_type[t])
        off = type_dir_offsets[t]
        struct.pack_into("<IIHHHH", out, off, 0, 0, 0, 0, 0, len(items))
        for idx, (res_id, _) in enumerate(items):
            struct.pack_into("<II", out, off + 16 + idx * 8, res_id, 0x80000000 | lang_dir_offsets[(t, res_id)])

    for t in sorted_types:
        for res_id, blob in sorted(by_type[t]):
            lo = lang_dir_offsets[(t, res_id)]
            struct.pack_into("<IIHHHH", out, lo, 0, 0, 0, 0, 0, 1)
            struct.pack_into("<II", out, lo + 16, 0x0409, leaf_offsets[(t, res_id)])
            leaf = leaf_offsets[(t, res_id)]
            doff = data_offsets[(t, res_id)]
            struct.pack_into("<IIII", out, leaf, base_rva + doff, len(blob), 0, 0)
            out[doff:doff + len(blob)] = blob

    return bytes(out)


def build_synthetic_pe(
    *,
    is_dll: bool = False,
    machine: int = 0x8664,
    subsystem: int = 2,
    direct_imports: list[str] | None = None,
    delay_imports: list[str] | None = None,
    resources: list[tuple[int, int, bytes]] | None = None,
) -> bytes:
    """Create a valid minimal PE32+ (or PE32) image with import, delay-import and resource directories."""
    direct_imports = direct_imports or []
    delay_imports = delay_imports or []
    resources = resources or []

    pe64 = machine == 0x8664
    dos = bytearray(0x80)
    dos[0:2] = b"MZ"
    struct.pack_into("<I", dos, 0x3C, 0x80)

    sections_spec: list[tuple[bytes, int, bytes]] = []
    next_rva = 0x1000
    imp_dir = (0, 0)
    dly_dir = (0, 0)
    rsrc_dir = (0, 0)

    if direct_imports:
        desc_len = (len(direct_imports) + 1) * 20
        sec = bytearray(desc_len)
        for idx, dll in enumerate(direct_imports):
            name_rva = next_rva + len(sec)
            sec.extend(dll.encode("ascii") + b"\x00")
            struct.pack_into("<IIIII", sec, idx * 20, 0, 0, 0, name_rva, 0)
        imp_dir = (next_rva, desc_len)
        sections_spec.append((b".idata\x00\x00", next_rva, bytes(sec)))
        next_rva += _align(len(sec), 0x1000)

    if delay_imports:
        desc_len = (len(delay_imports) + 1) * 32
        sec = bytearray(desc_len)
        for idx, dll in enumerate(delay_imports):
            name_rva = next_rva + len(sec)
            sec.extend(dll.encode("ascii") + b"\x00")
            struct.pack_into("<IIIIIIII", sec, idx * 32, 1, name_rva, 0, 0, 0, 0, 0, 0)
        dly_dir = (next_rva, desc_len)
        sections_spec.append((b".didat\x00\x00", next_rva, bytes(sec)))
        next_rva += _align(len(sec), 0x1000)

    if resources:
        sec = _build_rsrc_section(next_rva, resources)
        rsrc_dir = (next_rva, len(sec))
        sections_spec.append((b".rsrc\x00\x00\x00", next_rva, sec))
        next_rva += _align(len(sec), 0x1000)

    if not sections_spec:
        sections_spec.append((b".text\x00\x00\x00", next_rva, b"\xC3"))
        next_rva += 0x1000

    opt_size = 240 if pe64 else 224
    chars = 0x2022 if is_dll else 0x0022
    coff = struct.pack("<HHIIIHH", machine, len(sections_spec), 0, 0, 0, opt_size, chars)

    opt = bytearray(opt_size)
    if pe64:
        struct.pack_into("<H", opt, 0, 0x020B)
        struct.pack_into("<Q", opt, 24, 0x140000000)
        struct.pack_into("<I", opt, 32, 0x1000)
        struct.pack_into("<I", opt, 36, 0x200)
        struct.pack_into("<I", opt, 56, next_rva)
        struct.pack_into("<I", opt, 60, 0x200)
        struct.pack_into("<H", opt, 68, subsystem)
        struct.pack_into("<H", opt, 70, 0x8160)
        struct.pack_into("<I", opt, 108, 16)
        dirs_off = 112
    else:
        struct.pack_into("<H", opt, 0, 0x010B)
        struct.pack_into("<I", opt, 28, 0x00400000)
        struct.pack_into("<I", opt, 32, 0x1000)
        struct.pack_into("<I", opt, 36, 0x200)
        struct.pack_into("<I", opt, 56, next_rva)
        struct.pack_into("<I", opt, 60, 0x200)
        struct.pack_into("<H", opt, 68, subsystem)
        struct.pack_into("<H", opt, 70, 0x8140)
        struct.pack_into("<I", opt, 92, 16)
        dirs_off = 96

    struct.pack_into("<II", opt, dirs_off + 1 * 8, *imp_dir)
    struct.pack_into("<II", opt, dirs_off + 2 * 8, *rsrc_dir)
    struct.pack_into("<II", opt, dirs_off + 13 * 8, *dly_dir)

    headers_size = _align(0x80 + 4 + 20 + opt_size + len(sections_spec) * 40, 0x200)
    raw_cursor = headers_size
    sec_headers = bytearray()
    raw_blobs = bytearray()
    for name, vaddr, body in sections_spec:
        raw_size = _align(len(body), 0x200)
        sec_headers.extend(
            struct.pack("<8sIIIIIIHHI", name, len(body), vaddr, raw_size, raw_cursor, 0, 0, 0, 0, 0x40000040)
        )
        raw_blobs.extend(body)
        raw_blobs.extend(b"\x00" * (raw_size - len(body)))
        raw_cursor += raw_size

    header = bytearray(dos) + bytearray(b"PE\x00\x00") + bytearray(coff) + opt + sec_headers
    header.extend(b"\x00" * (headers_size - len(header)))
    return bytes(header + raw_blobs)


def create_synthetic_dxc_zip(dest: Path) -> Path:
    dxc = build_synthetic_pe(
        is_dll=True,
        direct_imports=["KERNEL32.dll", "MSVCP140.dll", "VCRUNTIME140.dll", "VCRUNTIME140_1.dll", "ucrtbase.dll"],
    )
    dxil = build_synthetic_pe(
        is_dll=True,
        direct_imports=["KERNEL32.dll", "MSVCP140.dll", "VCRUNTIME140.dll", "VCRUNTIME140_1.dll"],
    )
    with zipfile.ZipFile(dest, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("bin/x64/dxcompiler.dll", dxc)
        zf.writestr("bin/x64/dxil.dll", dxil)
        zf.writestr("bin/x64/dxc.exe", b"unused-cli-tool")
    return dest


def create_synthetic_prebuilt(dest: Path, version: str, label: str, *, with_resources: bool = True, subsystem: int = 2, app_description: str | None = None) -> Path:
    dest.mkdir(parents=True, exist_ok=True)
    def resources(file_name, description, product=None):
        if not with_resources:
            return []
        group_icon = struct.pack("<HHH", 0, 1, 1) + struct.pack("<BBBBHHIH", 16, 16, 0, 0, 1, 32, 4, 1)
        return [
            (rpw.RT_ICON, 1, b"\x89PNG"),
            (rpw.RT_GROUP_ICON, 1, group_icon),
            (rpw.RT_VERSION, 1, build_synthetic_version_info(version, product or f"BattlePlan ({label})", file_name, description)),
            (rpw.RT_MANIFEST, 1, (stamp.manifest(stamp.LOOKS["battleplan"]) if file_name == "battleplan.exe" else stamp.SETTINGS).encode("utf-8")),
        ]

    w1 = build_synthetic_pe(
        is_dll=False,
        subsystem=subsystem,
        direct_imports=["KERNEL32.dll", "USER32.dll", "VCRUNTIME140.dll"],
        delay_imports=["SHELL32.dll"],
        resources=resources("battleplan.exe", app_description or f"BattlePlan ({label})"),
    )
    w2 = build_synthetic_pe(
        is_dll=False,
        subsystem=2,
        direct_imports=["KERNEL32.dll", "USER32.dll", "SHELL32.dll", "VCRUNTIME140.dll"],
        resources=resources("battleplan-recorder.exe", f"BattlePlan Recorder ({label})", f"BattlePlan Recorder ({label})"),
    )
    w3 = build_synthetic_pe(
        is_dll=True,
        direct_imports=["KERNEL32.dll", "VCRUNTIME140.dll"],
        resources=[(rpw.RT_VERSION, 1, stamp.version_resource(version, stamp.LOOKS["collector"], label))] if with_resources else [],
    )
    (dest / "battleplan.exe").write_bytes(w1)
    (dest / "battleplan-recorder.exe").write_bytes(w2)
    w11 = build_synthetic_pe(
        is_dll=False,
        subsystem=3,
        direct_imports=["KERNEL32.dll", "VCRUNTIME140.dll"],
        resources=resources("battleplan-cli.exe", f"BattlePlan CLI ({label})"),
    )
    (dest / "collector.dll").write_bytes(w3)
    (dest / "battleplan-cli.exe").write_bytes(w11)
    for library in ("SDL3.dll", "wgpu_native.dll"):
        (dest / library).write_bytes(build_synthetic_pe(is_dll=True, direct_imports=["KERNEL32.dll"]))
    return dest


def find_local_makensis() -> Path | None:
    override = os.environ.get("BATTLEPLAN_TEST_MAKENSIS")
    if override and Path(override).is_file():
        return Path(override)
    on_path = shutil.which("makensis")
    if on_path:
        return Path(on_path)
    local_app_data = os.environ.get("LOCALAPPDATA")
    if local_app_data:
        candidate = Path(local_app_data) / "tauri" / "NSIS" / "makensis.exe"
        if candidate.is_file():
            return candidate
    return None


class ReleasePackWindowsTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)

    def tearDown(self):
        self.temp.cleanup()

    def test_version_and_channel_parsing(self):
        self.assertEqual(rpw.parse_version("0.1.1"), ("stable", "Alpha", "Nightly", "0.1.1.0"))
        self.assertEqual(rpw.parse_version("0.1.1-nightly.20261202.5"), ("nightly", "Nightly", "Alpha", "0.1.1.0"))
        for version in ("not-a-version", "0.1.1-preview.20261202.1"):
            with self.assertRaises(rpw.PackError):
                rpw.parse_version(version)
        with self.assertRaises(rpw.PackError):
            rpw.parse_version("0.1.1", channel="nightly")
        with self.assertRaises(rpw.PackError):
            rpw.parse_version("0.1.1-nightly.20261202.1", channel="stable")

    def test_pe_inspector_reads_imports_delay_imports_and_resources(self):
        prebuilt = create_synthetic_prebuilt(self.root / "bin", "0.2.0-nightly.20261202.3", "Nightly")
        info = rpw.inspect_pe(prebuilt / "battleplan.exe")
        self.assertEqual(info["format"], "PE32+")
        self.assertEqual(info["machine"], "x86_64")
        self.assertEqual(info["subsystem"], "gui")
        self.assertEqual(info["direct_imports"], ["KERNEL32.dll", "USER32.dll", "VCRUNTIME140.dll"])
        self.assertEqual(info["delay_imports"], ["SHELL32.dll"])
        self.assertTrue(info["requires_vc_redist"])
        rsrc = info["resources"]
        self.assertTrue(rsrc["manifest"]["segment_heap"])
        self.assertTrue(rsrc["manifest"]["common_controls_v6"])
        self.assertEqual(rsrc["group_icon_ids"], [1])
        self.assertEqual(rsrc["icon_count"], 1)
        self.assertEqual(rsrc["version"]["strings"]["ProductName"], "BattlePlan (Nightly)")
        self.assertEqual(rsrc["version"]["strings"]["FileVersion"], "0.2.0-nightly.20261202.3")
        self.assertEqual(rsrc["version"]["fixed"]["file_version"], "0.2.0.0")

    def test_segment_heap_is_for_the_app_alone_during_packing_and_default_smoke(self):
        version = "0.1.2"
        binaries = create_synthetic_prebuilt(self.root / "bin", version, "Alpha")
        dxc = create_synthetic_dxc_zip(self.root / "dxc.zip")
        inputs = dict(version=version, prebuilt_dir=binaries, dxc_archive=dxc,
                      stage_only=True, allow_unpinned_fixtures=True)
        out = self.root / "good"
        manifest = rpw.pack_windows(out_dir=out, **inputs)
        self.assertTrue(rpw.inspect_pe(out / "stage" / "battleplan.exe")["resources"]["manifest"]["segment_heap"])
        for name, encoding in (("battleplan-recorder.exe", "utf-8"), ("collector.dll", "utf-16")):
            with self.subTest(name):
                bad = build_synthetic_pe(is_dll=name.endswith(".dll"), direct_imports=["KERNEL32.dll"],
                                         resources=[(rpw.RT_MANIFEST, 1, "<heapType>SegmentHeap</heapType>".encode(encoding))])
                (binaries / name).write_bytes(bad)
                with self.assertRaisesRegex(rpw.PackError, name + ".*SegmentHeap"):
                    rpw.pack_windows(out_dir=self.root / name, **inputs)
                (out / "stage" / name).write_bytes(bad)
                _, problems = rsw.verify_directory_layout(out / "stage", manifest, rpw.load_shipped_spec(),
                                                          is_extracted_installer=False)
                self.assertTrue(any(name in why and "SegmentHeap" in why for why in problems), problems)
                create_synthetic_prebuilt(binaries, version, "Alpha")

    def test_notices_generation_excludes_retired_web_components_and_includes_native_inter_and_lucide(self):
        spec = rpw.load_shipped_spec()
        text, sources = rpw.generate_notices(ROOT, spec)
        self.assertIn("Microsoft DirectX Shader Compiler", text)
        self.assertIn("SIL OPEN FONT LICENSE Version 1.1", text)
        self.assertIn("egui and eframe", text)
        self.assertIn("Lucide Icons and Contributors", text)
        for retired in ("Tauri 2.11.5", "tao 0.35.3", "Fontsource", "Roboto", "Cascadia Code"):
            self.assertNotIn(retired, text)
        paths = [entry["path"] for entry in sources]
        self.assertIn("pkg/glyph/fonts/files/LICENSE-Inter.txt", paths)

    def test_missing_dxc_archive_fails_by_name_without_downloading(self):
        prebuilt = create_synthetic_prebuilt(self.root / "bin", "0.1.1", "Alpha")
        with self.assertRaises(rpw.PackError) as ctx:
            rpw.pack_windows(
                version="0.1.1",
                out_dir=self.root / "out",
                prebuilt_dir=prebuilt,
                stage_only=True,
            )
        self.assertIn("dxc_2026_07_29.zip", str(ctx.exception))
        self.assertIn("a1dfb116ba3eeae6a1582291b53a8e7bf65ad760676bd3194685c8f7367cd241", str(ctx.exception))

    def test_unpinned_dxc_archive_is_refused_unless_fixture_mode(self):
        prebuilt = create_synthetic_prebuilt(self.root / "bin", "0.1.1", "Alpha")
        dxc_zip = create_synthetic_dxc_zip(self.root / "dxc.zip")
        with self.assertRaises(rpw.PackError) as ctx:
            rpw.pack_windows(
                version="0.1.1",
                out_dir=self.root / "out-strict",
                prebuilt_dir=prebuilt,
                dxc_archive=dxc_zip,
                stage_only=True,
                allow_unpinned_fixtures=False,
            )
        self.assertIn("SHA-256 mismatch", str(ctx.exception))

    def test_forbidden_webview2_import_is_refused(self):
        prebuilt = create_synthetic_prebuilt(self.root / "bin", "0.1.1", "Alpha")
        bad_recorder = build_synthetic_pe(
            is_dll=False,
            direct_imports=["KERNEL32.dll", "WebView2Loader.dll"],
        )
        (prebuilt / "battleplan-recorder.exe").write_bytes(bad_recorder)
        dxc_zip = create_synthetic_dxc_zip(self.root / "dxc.zip")
        with self.assertRaises(rpw.PackError) as ctx:
            rpw.pack_windows(
                version="0.1.1",
                out_dir=self.root / "out-bad",
                prebuilt_dir=prebuilt,
                dxc_archive=dxc_zip,
                stage_only=True,
                allow_unpinned_fixtures=True,
            )
        self.assertIn("WebView2Loader.dll", str(ctx.exception))

    def test_stage_only_produces_exactly_the_approved_payload_and_a_valid_manifest(self):
        prebuilt = create_synthetic_prebuilt(self.root / "bin", "0.1.1-nightly.20261202.1", "Nightly")
        dxc_zip = create_synthetic_dxc_zip(self.root / "dxc.zip")
        out_dir = self.root / "pack-stage"
        manifest = rpw.pack_windows(
            version="0.1.1-nightly.20261202.1",
            out_dir=out_dir,
            prebuilt_dir=prebuilt,
            dxc_archive=dxc_zip,
            stage_only=True,
            allow_unpinned_fixtures=True,
        )
        self.assertEqual([e["id"] for e in manifest["entries"]], [f"W{n}" for n in range(1, 16)])
        self.assertEqual(manifest["entries"][8]["path"], "BattlePlan (Nightly).lnk")
        self.assertEqual(manifest["entries"][9]["path"], "BattlePlan Recorder (Nightly).lnk")
        self.assertEqual([(e["location"], e["target"]) for e in manifest["entries"] if e["type"] == "shortcut"],
                         [(where, exe) for where in ("start_menu_programs", "desktop") for exe in ("battleplan.exe", "battleplan-recorder.exe")])
        staged_files = sorted(p.name for p in (out_dir / "stage").iterdir())
        self.assertEqual(
            staged_files,
            [
                "LICENSE",
                "SDL3.dll",
                "THIRD-PARTY-NOTICES.txt",
                "battleplan-cli.exe",
                "battleplan-recorder.exe",
                "battleplan.exe",
                "collector.dll",
                "dxcompiler.dll",
                "dxil.dll",
                "wgpu_native.dll",
            ],
        )
        report = rsw.smoke_windows(
            manifest_path=out_dir / "windows-package-manifest.json",
            out_dir=self.root / "smoke-stage",
            staged_dir=out_dir / "stage",
            require_resources=True,
            require_gui_subsystem=True,
        )
        self.assertEqual(report["verified_payload_count"], 10)

    def test_full_nsis_pack_and_coordination_seam_on_synthetic_inputs(self):
        makensis = find_local_makensis()
        seven_zip = rpw.find_seven_zip()
        if makensis is None or seven_zip is None:
            self.skipTest("makensis.exe or 7z.exe not present on this machine")

        prebuilt = create_synthetic_prebuilt(self.root / "bin", "0.1.1-nightly.20261202.7", "Nightly")
        dxc_zip = create_synthetic_dxc_zip(self.root / "dxc.zip")
        coord = self.root / "fixture_coordination.nsh"
        coord.write_text(
            '!macro BP_HOOK_PREINSTALL\n  DetailPrint "fixture coordination preinstall"\n!macroend\n',
            encoding="utf-8",
        )
        out_dir = self.root / "pack-nsis"
        manifest = rpw.pack_windows(
            version="0.1.1-nightly.20261202.7",
            out_dir=out_dir,
            prebuilt_dir=prebuilt,
            dxc_archive=dxc_zip,
            makensis=makensis,
            seven_zip=seven_zip,
            allow_unpinned_fixtures=True,
            coordination_include=coord,
        )
        self.assertIsNotNone(manifest["installer"])
        installer = out_dir / manifest["installer"]["filename"]
        self.assertTrue(installer.is_file())
        self.assertTrue(manifest["tools"]["nsis"]["pinned"])
        w8 = next(e for e in manifest["entries"] if e["id"] == "W8")
        self.assertTrue(w8.get("generated_at_install"))
        internal_paths = sorted(item["path"] for item in manifest["nsis_internals"])
        self.assertEqual(
            internal_paths,
            [
                "$PLUGINSDIR/System.dll",
                "$PLUGINSDIR/modern-wizard.bmp",
                "$PLUGINSDIR/nsDialogs.dll",
                "$PLUGINSDIR/nsExec.dll",
                "$PLUGINSDIR/user-path.ps1",
            ],
        )

        report = rsw.smoke_windows(
            manifest_path=out_dir / "windows-package-manifest.json",
            out_dir=self.root / "smoke-nsis",
            installer=installer,
            seven_zip=seven_zip,
            require_resources=True,
            require_gui_subsystem=True,
        )
        self.assertEqual(report["verified_payload_count"], 10)
        self.assertTrue(report["w8_synthesized_at_install"])
        self.assertEqual(report["pe_audit"]["W1"]["subsystem"], "gui")
        self.assertEqual(report["installer_pe"]["resources"]["version"]["strings"]["ProductName"], "BattlePlan (Nightly)")
        self.assertEqual(report["installer_pe"]["resources"]["version"]["strings"]["ProductVersion"], "0.1.1-nightly.20261202.7")
        self.assertEqual(report["installer_pe"]["resources"]["version"]["strings"]["BattlePlanAtomicSetup"], "1")

    def test_alpha_nsis_pack_without_coordination_include_and_makensis_pin_mismatch(self):
        makensis = find_local_makensis()
        seven_zip = rpw.find_seven_zip()
        if makensis is None or seven_zip is None:
            self.skipTest("makensis.exe or 7z.exe not present on this machine")

        prebuilt = create_synthetic_prebuilt(self.root / "bin-alpha", "0.2.0", "Alpha")
        dxc_zip = create_synthetic_dxc_zip(self.root / "dxc-alpha.zip")

        with self.assertRaises(rpw.PackError) as bad_pin:
            rpw.pack_windows(
                version="0.2.0",
                out_dir=self.root / "pack-bad-nsis",
                prebuilt_dir=prebuilt,
                dxc_archive=dxc_zip,
                makensis=makensis,
                makensis_sha256="0" * 64,
                seven_zip=seven_zip,
                allow_unpinned_fixtures=True,
            )
        self.assertIn("makensis.exe SHA-256 mismatch", str(bad_pin.exception))

        out_dir = self.root / "pack-alpha"
        rc_pack = rpw.main([
            "--version", "0.2.0",
            "--out", str(out_dir),
            "--prebuilt-dir", str(prebuilt),
            "--dxc-archive", str(dxc_zip),
            "--makensis", str(makensis),
            "--seven-zip", str(seven_zip),
            "--allow-unpinned-fixtures",
        ])
        self.assertEqual(rc_pack, 0)
        rc_smoke = rsw.main([
            "--manifest", str(out_dir / "windows-package-manifest.json"),
            "--installer", str(out_dir / "battleplan-0.2.0-x64-setup.exe"),
            "--out", str(self.root / "smoke-alpha"),
            "--seven-zip", str(seven_zip),
            "--require-resources",
            "--require-gui-subsystem",
        ])
        self.assertEqual(rc_smoke, 0)
        manifest = json.loads((out_dir / "windows-package-manifest.json").read_text(encoding="utf-8"))
        self.assertEqual(manifest["channel"], "stable")
        self.assertEqual(manifest["channel_label"], "Alpha")
        self.assertEqual(manifest["entries"][8]["path"], "BattlePlan (Alpha).lnk")
        self.assertEqual(manifest["entries"][9]["path"], "BattlePlan Recorder (Alpha).lnk")

    def test_real_setup_coordination_compiles_clean_with_only_the_named_plugins(self):
        makensis = find_local_makensis()
        seven_zip = rpw.find_seven_zip()
        if makensis is None or seven_zip is None:
            self.skipTest("makensis.exe or 7z.exe not present on this machine")

        coord_path = ROOT / "packaging" / "windows" / "setup_coordination.nsh"
        self.assertTrue(coord_path.is_file())
        coord_text = coord_path.read_text(encoding="utf-8")
        for hook in (
            "BP_HOOK_INIT",
            "BP_HOOK_ABORT",
            "BP_HOOK_PREINSTALL",
            "BP_HOOK_POSTINSTALL",
            "BP_HOOK_INSTFAILED",
            "BP_HOOK_UN_INIT",
            "BP_HOOK_PREUNINSTALL",
            "BP_HOOK_POSTUNINSTALL",
            "BP_HOOK_UNINSTFAILED",
        ):
            self.assertIn(f"!macro {hook}", coord_text)

        prebuilt = create_synthetic_prebuilt(self.root / "bin-coord", "0.2.0-nightly.20261202.9", "Nightly")
        dxc_zip = create_synthetic_dxc_zip(self.root / "dxc-coord.zip")
        out_dir = self.root / "pack-coord"
        manifest = rpw.pack_windows(
            version="0.2.0-nightly.20261202.9",
            out_dir=out_dir,
            prebuilt_dir=prebuilt,
            dxc_archive=dxc_zip,
            makensis=makensis,
            seven_zip=seven_zip,
            allow_unpinned_fixtures=True,
            coordination_include=coord_path,
        )
        internal_paths = sorted(item["path"] for item in manifest["nsis_internals"])
        self.assertEqual(
            internal_paths,
            [
                "$PLUGINSDIR/System.dll",
                "$PLUGINSDIR/modern-wizard.bmp",
                "$PLUGINSDIR/nsDialogs.dll",
                "$PLUGINSDIR/nsExec.dll",
                "$PLUGINSDIR/user-path.ps1",
            ],
        )
        strict = subprocess.run(
            [
                str(makensis),
                "/V2",
                "/WX",
                "/DBP_VERSION=0.2.0-nightly.20261202.9",
                "/DBP_VI_VERSION=0.2.0.0",
                "/DBP_CHANNEL_LABEL=Nightly",
                "/DBP_OTHER_CHANNEL_LABEL=Alpha",
                f"/DBP_STAGE_DIR={out_dir / 'stage'}",
                f"/DBP_ICON={ROOT / 'packaging' / 'windows' / 'assets' / 'nightly.ico'}",
                f"/DBP_OUT_FILE={self.root / 'strict-setup.exe'}",
                f"/DBP_COORDINATION_INCLUDE={coord_path}",
                str(ROOT / "packaging" / "windows" / "BattlePlan.nsi"),
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        self.assertEqual(strict.returncode, 0, strict.stdout + strict.stderr)

        expanded = subprocess.check_output(
            [str(makensis), "/PPO", *strict.args[1:]], encoding="utf-8", errors="replace"
        )
        install = expanded.split('Section "BattlePlan"', 1)[1].split("SectionEnd", 1)[0]
        uninstall = expanded.split('Section "Uninstall"', 1)[1].split("SectionEnd", 1)[0]
        rollback = expanded.split("Function .onInstFailed", 1)[1].split("FunctionEnd", 1)[0]
        for action, section in [("install", install), ("uninstall", uninstall)]:
            with self.subTest(action=action):
                stop = section.index("session stop --all")
                self.assertLess(section.index("CreateMutexW"), stop)
                self.assertLess(stop, section.index("$BpMySession.dashboard"),
                                "headless sessions hold battleplan.exe but cannot answer the dashboard pipe")
            with self.subTest(retain=action):
                self.assertTrue("session stop --all --keep" in section, "setup must retain saved session output")
                command = next(line for line in section.splitlines() if "session stop --all --keep" in line)
                self.assertIn("/TIMEOUT=120000", command, "session shutdown must respect the setup close timeout")
                word = {"install": "setup", "uninstall": "uninstall"}[action]
                self.assertIn(f"didn't close in time. Close them and run {word} again.", section)
        with self.subTest(retain="uninstall"):
            self.assertFalse(r'RMDir /r "$LOCALAPPDATA\BattlePlan\agent"' in uninstall,
                             "uninstall must leave the user's session folders intact")
        with self.subTest(action="publication"):
            self.assertLess(install.index("WriteUninstaller"), install.index(" --help"))
            self.assertLess(install.index(" --help"), install.index("CreateTransaction"))
            self.assertLess(install.rindex("MoveFileTransactedW"), install.index("CommitTransaction"))
            self.assertLess(install.index("Call BpRepairRegistration"), install.index("session stop --all"))
            self.assertLess(install.index("CreateTransaction"), install.index("RegCreateKeyTransactedW"))
            self.assertLess(install.rindex("RegSetValueExW"), install.index("MoveFileTransactedW"))
            self.assertLess(uninstall.rindex("DeleteFileTransactedW"), uninstall.index("RegOpenKeyTransactedW"))
            self.assertLess(uninstall.rindex("RegDeleteValueW"), uninstall.index("CommitTransaction"))
            for name in ("DisplayName", "InstallLocation", "UninstallString", "QuietUninstallString"):
                self.assertIn(f'RegSetValueExW(p $BpListing, w "{name}"', install)
                self.assertIn(f'RegDeleteValueW(p $BpListing, w "{name}"', uninstall)
            self.assertNotIn('CopyFiles', rollback)
            self.assertNotIn('Delete "$INSTDIR', rollback)
            for section in (install, uninstall):
                self.assertLess(section.index(r"Global\BattlePlan.Setup"), section.index("session stop --all"))
            self.assertLess(uninstall.index("CreateTransaction"), uninstall.index("DeleteFileTransactedW"))
            self.assertLess(uninstall.rindex("DeleteFileTransactedW"), uninstall.index("CommitTransaction"))
        for entry in manifest["entries"]:
            if entry["location"] != "install_dir":
                continue
            name = entry["path"]
            with self.subTest(file=name):
                installed = rf'"$INSTDIR\{name}"'
                staged = rf'"$BpStage\{name}"'
                self.assertTrue(f"Push {installed}\nCall BpWaitFileWritable" in install, "missing setup wait")
                self.assertTrue(f"Push {installed}\nCall un.BpWaitFileWritable" in uninstall, "missing uninstall wait")
                self.assertIn(f"MoveFileTransactedW(w {staged}, w {installed}", install)
                self.assertIn(f"Delete {staged}", rollback)
                self.assertIn(f"DeleteFileTransactedW(w {installed}, p $BpTransaction)", uninstall)
                self.assertNotIn(f"Delete {installed}", uninstall)
        startup = [line for line in install.splitlines() if line.startswith("WriteRegStr") and '"BattlePlan Recorder"' in line]
        self.assertTrue(startup)
        for line in startup:
            self.assertIn(r'"$INSTDIR\battleplan-recorder.exe" --startup', line)

        if os.name == "nt":
            self.check_uninstall_data()
            self.check_shortcuts(makensis, expanded, install, uninstall)
            self.check_locked_rollback(makensis, expanded, install, rollback)

    def check_uninstall_data(self):
        local, roaming = (self.root / name / "BattlePlan" for name in ("local data", "roaming"))
        webview = local.parent / "local.battleplan.replay/EBWebView/Default"
        driver = local / "driver-shaders/GLCache" / ("ab" * 16) / ("cd" * 8)
        settings = [
            *(roaming / name for name in ("settings.json", "pages.json", "campaign-notes.json", "content.json", "export.json", "video.json")),
            *(local / name for name in ("recorder/settings.json", "folders.json", "updates.json", "map-settings.json", "recorder.json")),
            webview / "Local Storage/leveldb/000003.ldb",
            webview / "IndexedDB/http_tauri.localhost_0.indexeddb.leveldb/MANIFEST-000001",
            webview / "IndexedDB/http_tauri.localhost_0.indexeddb.blob/1/00/2",
        ]
        stack = local / "viewer/map-cache/stacks/00112233445566ff"
        locks = [stack.with_name(".locks") / "0a3", stack.with_name(".locks") / "fff"]
        caches = [
            roaming / ".pages.json.blood-tmp-71-3", roaming / ".campaign-notes.json.blood-tmp-1-0",
            roaming / "instance.lock", roaming / "settings.lock", roaming / "pages.json.71.0.tmp", local / "recorder/settings.json.lock",
            roaming / "export-stages/job-4-2.stage", local / "captures/recording-names.lock",
            local / "instance.lock", local / "library-index.json", local / "gpu-startup.json", local / "scene-pipeline-cache.bin",
            local / "update-stage/stage.lock", local / "update-stage/run-17-0/battleplan-0.1.0-setup.exe",
            local / "artwork" / ("ab" * 16 + ".png"), local / "shader-cache/v2" / ("ab" * 32 + ".bin"),
            local / "recorder/session-facts-0123456789abcdef.bin", local / "recorder/fact-chunks" / ("ab" * 32),
            local / "viewer/content-hashes-v2.bin", local / "viewer/content-hashes-v3.bin", local / "viewer/content-hashes-v4.bin", local / "viewer/content-hashes.lock", local / "viewer/map-cache/gui/spriteset.bin",
            local / "pipelines.bin", local / ".pipelines.bin.blood-tmp-71-0", local / "viewer/layers/mount-0123abcd.bin", local / "viewer/layers/.mount-0123abcd.bin.blood-tmp-71-3",
            local / "shaders/stages.bin", local / "shaders/.stages.bin.blood-tmp-71-1", local / "agent/cache/shaders/stages.bin",
            local / "viewer/shaders/stages.bin", local / "viewer/provinces-0123456789abcdef.bin", local / "recorder/layers/words-0123abcd.bin",
            stack / "recorded/localisation/spriteset.bin", stack / "installed-0123456789abcdef/gui/spriteset.bin",
            stack / "installed-none/gui/spriteset.bin", stack / "installed-none/gui/.tmp.4711.0", *locks, stack / "installed-0123456789abcdef-fedcba9876543210/gui/spriteset.bin", stack / "installed-0123456789abcdef-none/gui/spriteset.bin", local / "agent/cache/library-index.json",
            driver / "c448d30a90996f89.bin", driver / "c448d30a90996f89.toc", local / "agent/cache" / driver.relative_to(local) / "c448d30a90996f89.bin",
            *(folder / ".tmp.71.3" for app in (local, local / "agent/cache") for folder in (app, app / "artwork", app / "shader-cache/v2", *(app / "viewer" / name for name in ("", "fact-chunks", "map-cache/gui")))),
            *(local / "recorder" / name / ".tmp.71.3" for name in ("", "fact-chunks", "map-cache/gui")),
        ]
        kept = [
            roaming / ".unrelated.json.blood-tmp-71-3", roaming / ".pages.json.blood-tmp-1-x",
            local / "captures/campaign.battleplan", local / "captures/sessions/1/bin/recorder.json",
            local / "captures/sessions/1/journal", local / "agent/sessions/run/out/results.json",
            local / "artwork/banner.png", local / "recorder/saved.battleplan", local / "viewer/map-cache/gui/own.bin",
            stack / "installed-0123456789abcdef/gui/own.bin", stack / "own.txt", stack / "recorded/notes/.tmp.001.002", stack.with_name(".locks") / "0a4", stack / "installed-0123456789abcdef-mine/gui/spriteset.txt", stack / "installed-none/gui/.tmp.12.3", local / "update-stage/run-17-0/hidden.battleplan", roaming / "settings.json.bak", roaming / "local.battleplan",
            webview / "Local Storage/leveldb/keep.battleplan", webview / "IndexedDB/other/000003.ldb",
            local / ".tmp.own.3", local / ".tmp.071.03", local / "recorder/.tmp.71.03", local / "artwork/.tmp.71", local / "viewer/.tmp.71.3.txt", local / "viewer/layers/my notes.txt", local / "shaders/my notes.txt", local / "driver-shaders/own.bin", driver / "own.bin", driver.parent / "own/c448d30a90996f89.bin",
        ]
        for path in settings + caches + kept:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"" if path in locks else b"BPCACHE\x02data" if path.name in ("spriteset.bin", ".tmp.4711.0") else b"original")

        def clean(remove):
            script = ROOT / "packaging" / "windows" / "uninstall-data.ps1"
            subprocess.run([
                "powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(script),
                "-Local", str(local.parent), "-Roaming", str(roaming.parent), "-RemoveSettings", str(int(remove)),
            ], check=True, timeout=30)

        for remove in (False, True):
            clean(remove)
            for path in caches + [local / "shader-cache", local / "agent/cache", local / "recorder/fact-chunks"]:
                self.assertFalse(path.exists(), path)
            for path in settings:
                self.assertEqual(path.exists(), not remove, path)
            for path in kept:
                self.assertEqual(path.read_bytes(), b"original", path)

        local, roaming = (self.root / name / "BattlePlan" for name in ("clean-local", "clean-roaming"))
        (local / "recorder").mkdir(parents=True)
        (local / "recorder/settings.json").touch()
        roaming.mkdir(parents=True)
        (roaming / "settings.json").touch()
        (roaming / "instance.lock").touch()
        clean(True)
        self.assertFalse(local.exists())
        self.assertFalse(roaming.exists())
        clean(True)

    def check_shortcuts(self, makensis, expanded, install, uninstall):
        """Run setup's shortcut handling with both shell folders redirected into the fixture."""
        variables = "\n".join(line for line in expanded.splitlines() if line.startswith("Var Bp"))
        functions = "\n".join("Function " + chunk.split("FunctionEnd", 1)[0] + "FunctionEnd"
                              for chunk in expanded.split("\nFunction ")[1:]
                              if chunk.startswith(("BpReadShortcutTarget", "BpIsOwnedAppTarget", "BpIsOwnedRecorderTarget", "BpReadShortcuts")))
        links = install.split("StrCpy $BpInstalled 1", 1)[1].split("Call BpMigrateOwnedProgIds", 1)[0]
        removal = uninstall.split(r'DeleteRegValue HKCU "Software\RegisteredApplications" "BattlePlan"', 1)[1]
        removal = removal.split("ReadRegStr $BpUnMigratedProgId", 1)[0].replace("Call un.Bp", "Call Bp")
        probe = self.root / "links.nsi"
        script = rf'''
Unicode true
RequestExecutionLevel user
SilentInstall silent
OutFile "links.exe"
{variables}
{functions}
Section
  StrCpy $INSTDIR "$EXEDIR\apps"
  Call BpReadShortcuts
  ReadEnvStr $0 "BP_TEST_LINKS"
  StrCmp $0 "uninstall" 0 install
  {removal}
  Goto done
  install:
  StrCmp $0 "" preserve
  StrCpy $BpMenuApp $0 1 0
  StrCpy $BpMenuRecorder $0 1 1
  StrCpy $BpDesktopApp $0 1 2
  StrCpy $BpDesktopRecorder $0 1 3
  preserve:
  {links}
  done:
SectionEnd
'''
        self.assertNotIn("HKCU", script)
        probe.write_text(script.replace("$SMPROGRAMS", r"$EXEDIR\menu").replace("$DESKTOP", r"$EXEDIR\desktop"), encoding="utf-8")
        subprocess.run([str(makensis), "/V1", str(probe)], check=True, timeout=30)
        menu, desktop, apps = (self.root / name for name in ("menu", "desktop", "apps"))
        for folder in (menu, desktop, apps):
            folder.mkdir()
        for exe in ("battleplan.exe", "battleplan-recorder.exe"):
            (apps / exe).touch()

        def apply(choices=""):
            subprocess.run([str(self.root / "links.exe"), "/S"], check=True, timeout=30, env={**os.environ, "BP_TEST_LINKS": choices})
            return {*menu.iterdir(), *desktop.iterdir()}

        app, recorder = "BattlePlan (Nightly).lnk", "BattlePlan Recorder (Nightly).lnk"
        self.assertEqual(apply(), set(), "a fresh install needs explicit shortcut choices")
        self.assertEqual(apply("1001"), {menu / app, desktop / recorder})
        (menu / app).rename(menu / "BattlePlan (Alpha).lnk")
        self.assertEqual(apply(), {menu / app, desktop / recorder}, "passive upgrades follow existing shortcuts across channels")
        self.assertEqual(apply("0110"), {menu / recorder, desktop / app})
        (menu / app).write_bytes(b"unrelated link")
        self.assertEqual(apply("1111"), {menu / app, menu / recorder, desktop / app, desktop / recorder})
        self.assertEqual(apply("0000"), {menu / app})
        apply("0111")
        (menu / recorder).rename(menu / "Battle Plan Recorder.lnk")
        (desktop / recorder).rename(desktop / "the game Recorder.lnk")
        (desktop / app).rename(menu / "BattlePlan.lnk")
        self.assertEqual(apply("uninstall"), {menu / app})
        self.assertEqual((menu / app).read_bytes(), b"unrelated link")

    def check_locked_rollback(self, makensis, expanded, install, rollback):
        """A lock taken after setup's wait must still leave the whole prior generation in place."""
        variables = "\n".join(line for line in expanded.splitlines() if line.startswith("Var Bp"))
        payload = install[install.index('CreateDirectory "$INSTDIR"'):install.index(r'Delete "$INSTDIR\replay-desktop.exe"')]
        launch = r"""nsExec::Exec /TIMEOUT=120000 '"$BpStage\battleplan-cli.exe" --help'"""
        self.assertEqual(payload.count(launch), 1)
        payload = payload.replace(launch, "Push 0")
        needed = "System::Int64Op $2 * 1024"
        self.assertEqual(rollback.count(needed), 1)
        probe = self.root / "rollback.nsi"
        script = rf'''
Unicode true
RequestExecutionLevel user
SilentInstall silent
OutFile "rollback.exe"
{variables}
Function BpLaunchExe
  SetErrorLevel 41
  Quit
FunctionEnd
Section "BattlePlan" SecMain
  StrCpy $INSTDIR "$EXEDIR\isolated"
  StrCpy $BpAppKey "BPProof-{uuid.uuid4().hex}"
  StrCpy $BpClosing 1
  StrCpy $BpLogFile "$EXEDIR\setup.log"
  StrCpy $BpMyPid 1
  FileOpen $8 "$EXEDIR\lock.txt" r
  FileRead $8 $0
  FileClose $8
  FileOpen $9 "$INSTDIR\$0" w
  FileWrite $9 "locked"
  {payload}
  SetErrorLevel 43
SectionEnd
Function .onInstFailed
  {rollback}
FunctionEnd
Section "Uninstall"
SectionEnd
'''
        for name, text in (("rollback", script), ("full-disk", script.replace(needed, needed.replace("1024", "1125899906842624")))):
            probe.write_text(text.replace('OutFile "rollback.exe"', f'OutFile "{name}.exe"'), encoding="utf-8")
            subprocess.run([str(makensis), "/V1", str(probe)], check=True, timeout=30)
        for name, locked, prior in [("rollback", "battleplan-recorder.exe", True), ("rollback", "battleplan-recorder.exe", False),
                                    ("rollback", "uninstall.exe", True), ("full-disk", "battleplan-recorder.exe", True)]:
            with self.subTest(name=name, locked=locked, prior=prior):
                folder = self.root / f"{name}-{locked}-{prior}" / "isolated"
                folder.mkdir(parents=True)
                test = folder.parent / "rollback.exe"
                shutil.copyfile(self.root / f"{name}.exe", test)
                (folder.parent / "lock.txt").write_text(locked, encoding="ascii")
                (folder / "battleplan.exe").write_bytes(b"old app")
                if prior:
                    (folder / locked).write_bytes(b"old payload")
                result = subprocess.run([str(test), "/S"], cwd=folder.parent, timeout=30)
                self.assertEqual(result.returncode, 1603, "the transaction should fail before publication")
                said = "Close programs using these files"
                log = (folder.parent / "setup.log").read_bytes().decode("ascii").split("\r\n")
                self.assertEqual((len(log), said in log[0], log[-1]), (2, True, ""), log)
                self.assertEqual((folder / locked).read_bytes(), b"locked")
                self.assertEqual((folder / "battleplan.exe").read_bytes(), b"old app")
                self.assertEqual({file.name for file in folder.iterdir() if file.is_file()}, {"battleplan.exe", locked})
                self.assertFalse(list(folder.glob("stage-*")))

    def test_refuses_writing_inside_user_battleplan_appdata(self):
        local = os.environ.get("LOCALAPPDATA")
        if not local:
            self.skipTest("LOCALAPPDATA not set")
        with self.assertRaises(rpw.PackError):
            rpw.ensure_not_user_appdata(Path(local) / "BattlePlan" / "scratch-attempt")


@unittest.skipUnless(shutil.which("powershell"), "the installer's PATH script runs in Windows PowerShell")
class UserPath(unittest.TestCase):
    """The installer edits the user PATH through packaging/windows/user-path.ps1, never through NSIS
    strings, which stop at 1024 characters: a longer PATH read back empty and setup replaced it."""

    def entry(self, action, value, folder, owner=None):
        script = ROOT / "packaging" / "windows" / "user-path.ps1"
        command = (f". '{script}'; $out = {action} $env:BP_VALUE $env:BP_FOLDER $env:BP_OWNER; "
                   "if ($null -eq $out) { 'UNCHANGED' } else { '[' + $out + ']' }")
        done = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", command], capture_output=True, text=True,
                              env={**os.environ, "BP_VALUE": value, "BP_FOLDER": folder, "BP_OWNER": folder if owner is None else owner}, timeout=60)
        self.assertEqual(done.returncode, 0, done.stderr)
        out = done.stdout.strip()
        return None if out == "UNCHANGED" else out[1:-1]

    def test_uninstall_removes_only_the_path_entry_this_installation_added(self):
        folder = r"D:\Programs\BattlePlan"
        original = r"C:\Tools;d:\programs\battleplan\;D:\SDK"
        self.assertIsNone(self.entry("Add-PathEntry", original, folder))
        self.assertIsNone(self.entry("Remove-PathEntry", original, folder, owner=""))
        self.assertIsNone(self.entry("Remove-PathEntry", folder, folder, owner=r"C:\Other"))
        added = self.entry("Add-PathEntry", r"C:\Tools", folder)
        self.assertIsNone(self.entry("Add-PathEntry", added, folder))
        self.assertEqual(self.entry("Remove-PathEntry", added + ";" + folder, folder), added)

    def test_a_long_path_keeps_every_entry_and_gains_or_loses_only_the_install_folder(self):
        folder = "D:/Apps/Programs/BattlePlan".replace("/", os.sep)
        long = ";".join(f"C:/Tools/tool-{n:03}/bin".replace("/", os.sep) for n in range(70))
        self.assertGreater(len(long), 1024, "longer than an NSIS string")
        added = self.entry("Add-PathEntry", long, folder)
        self.assertEqual(added, f"{long};{folder}")
        self.assertIsNone(self.entry("Add-PathEntry", added, folder + os.sep), "a folder already listed, with or without its slash, isn't added twice")
        self.assertEqual(self.entry("Remove-PathEntry", added, folder), long)
        self.assertIsNone(self.entry("Remove-PathEntry", long, folder), "a PATH without the folder is left alone")

    def test_the_folder_alone_is_removed_to_nothing_and_unexpanded_entries_stay_as_written(self):
        folder = "C:/Programs/BattlePlan".replace("/", os.sep)
        self.assertEqual(self.entry("Add-PathEntry", "", folder), folder)
        self.assertEqual(self.entry("Remove-PathEntry", folder, folder), "")
        kept = "%USERPROFILE%/bin;;%LOCALAPPDATA%/Tools".replace("/", os.sep)
        self.assertEqual(self.entry("Add-PathEntry", kept, folder), kept + ";" + folder, "entries stay unexpanded and as written")
        trailing = "C:/a;C:/b;".replace("/", os.sep)
        added = self.entry("Add-PathEntry", trailing, folder)
        self.assertEqual(self.entry("Remove-PathEntry", added, folder), trailing, "install then uninstall gives back the PATH exactly")


if __name__ == "__main__":
    unittest.main()
