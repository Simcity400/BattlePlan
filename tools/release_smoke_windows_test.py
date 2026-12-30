import json
import os
import subprocess
import sys
import tempfile
import unittest
from unittest import mock
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
ROOT = TOOLS.parent
sys.path.insert(0, str(TOOLS))

import release_pack_windows as rpw
import release_pack_windows_test as helpers
import release_smoke_windows as rsw


class ReleaseSmokeWindowsTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.spec = rpw.load_shipped_spec()
        prebuilt = helpers.create_synthetic_prebuilt(self.root / "bin", "0.1.2", "Alpha")
        self.pack_out = self.root / "pack"
        self.manifest = rpw.pack_windows(
            version="0.1.2",
            out_dir=self.pack_out,
            prebuilt_dir=prebuilt,
            stage_only=True,
            allow_unpinned_fixtures=True,
        )
        self.stage = self.pack_out / "stage"

    def tearDown(self):
        self.temp.cleanup()

    def test_exact_staged_layout_passes_all_checks(self):
        report, problems = rsw.verify_directory_layout(
            self.stage,
            self.manifest,
            self.spec,
            is_extracted_installer=False,
            require_resources=True,
            require_gui_subsystem=True,
        )
        self.assertEqual(problems, [])
        self.assertEqual(report["verified_payload_count"], 8)

    def test_release_checks_the_compiled_versions_even_with_matching_resources(self):
        version = self.manifest["version"]
        replies = {"battleplan-cli": f"battleplan-cli {version} (schema 4)",
                   "battleplan": f"battleplan {version}", "battleplan-recorder": f"battleplan-recorder {version}"}

        def answer(command, **options):
            self.assertEqual(command[1:], ["--version"])
            self.assertEqual(command[0].parent, self.stage)
            self.assertNotIn("GROQ_API_KEY", options["env"])
            self.assertEqual(options["env"]["TEMP"], str(self.root / "version-profile"))
            return subprocess.CompletedProcess(command, 0, replies[command[0].stem], "")

        with mock.patch.dict(os.environ, GROQ_API_KEY="fixture"), mock.patch.object(subprocess, "run", side_effect=answer):
            self.assertEqual(rsw.compiled_versions(self.stage, version, self.root), replies)
            for name, reply in replies.items():
                with self.subTest(name=name), self.assertRaisesRegex(rsw.SmokeError, name):
                    replies[name] = reply.replace(version, "0.1.0")
                    try:
                        rsw.compiled_versions(self.stage, version, self.root)
                    finally:
                        replies[name] = reply
            replies["battleplan-cli"] = f"battleplan-cli {version} (schema 3)"
            with self.assertRaisesRegex(rsw.SmokeError, "battleplan-cli"):
                rsw.compiled_versions(self.stage, version, self.root)

    def test_repacking_even_one_other_library_fails_against_the_tested_build(self):
        self.manifest["fixture_mode"] = False
        tested = rsw.packages.runtime_hashes(self.stage, self.spec)
        self.assertEqual(set(tested), {"wgpu_native.dll", "SDL3.dll"})
        self.manifest["tested_libraries"] = tested
        for entry in self.spec["entries"]:
            if entry["path"] in tested and entry["origin"] != "blood":
                entry["sha256"] = tested[entry["path"]]
        self.assertEqual(rsw.validate_manifest_against_spec(self.manifest, self.spec), [])
        for name in tested:
            with self.subTest(name):
                other = dict(tested, **{name: "0" * 64})
                self.manifest["tested_libraries"] = other
                problems = rsw.validate_manifest_against_spec(self.manifest, self.spec)
                self.assertTrue(any(name in issue and "tested" in issue for issue in problems), problems)
        del self.manifest["tested_libraries"]
        self.assertTrue(rsw.validate_manifest_against_spec(self.manifest, self.spec))

    def test_missing_import_stops_the_package_before_running_the_programs(self):
        with mock.patch.object(rsw.native_names, "check_beside", side_effect=rsw.native_names.Refused("missing wgpuDraw")):
            with self.assertRaisesRegex(rsw.SmokeError, "missing wgpuDraw"):
                rsw.check_imports(self.stage, self.spec)

    def test_release_refuses_stale_numeric_versions_under_current_version_strings(self):
        for name in ("battleplan.exe", "battleplan-cli.exe", "battleplan-recorder.exe", "collector.dll"):
            path = self.stage / name
            resources = rpw.inspect_pe(path)["resources"]
            resources["version"]["fixed"]["product_version"] = "0.1.0.0"
            spec = next(item for item in self.spec["entries"] if item["path"] == name)
            issues = rsw.resource_problems(name, name, spec, resources, self.manifest)
            self.assertTrue(any(name in issue and "0.1.0.0" in issue for issue in issues), issues)

    def test_relisting_stale_libraries_does_not_override_the_release_pins(self):
        self.manifest["fixture_mode"] = False
        self.manifest["tested_libraries"] = rsw.packages.runtime_hashes(self.stage, self.spec)
        _, issues = rsw.verify_directory_layout(self.stage, self.manifest, self.spec, is_extracted_installer=False)
        self.assertTrue(any("SDL3.dll" in issue and "pinned" in issue for issue in issues), issues)
        for entry in self.spec["entries"]:
            if entry["path"].endswith(".dll") and entry["origin"] != "blood":
                entry["sha256"] = rpw.sha256_file(self.stage / entry["path"])
        _, issues = rsw.verify_directory_layout(self.stage, self.manifest, self.spec, is_extracted_installer=False)
        self.assertEqual(issues, [])

    def test_missing_file_is_named(self):
        (self.stage / "SDL3.dll").unlink()
        _, problems = rsw.verify_directory_layout(self.stage, self.manifest, self.spec, is_extracted_installer=False)
        self.assertIn("missing W12 (SDL3.dll)", problems)

    def test_a_stale_collector_or_a_program_in_a_library_slot_fails_even_with_matching_hashes(self):
        other = helpers.create_synthetic_prebuilt(self.root / "old", "0.1.1", "Alpha")
        for name, source, problem in (("collector.dll", "collector.dll", "RT_VERSION ProductVersion"),
                                      ("SDL3.dll", "battleplan.exe", "expected a DLL")):
            with self.subTest(name):
                data = (other / source).read_bytes()
                (self.stage / name).write_bytes(data)
                entry = next(item for item in self.manifest["entries"] if item["path"] == name)
                entry.update(size=len(data), sha256=rpw.sha256_bytes(data))
                _, problems = rsw.verify_directory_layout(self.stage, self.manifest, self.spec,
                                                         is_extracted_installer=False, require_resources=True)
                self.assertTrue(any(name in issue and problem in issue for issue in problems), problems)

    def test_a_collector_stamped_as_an_application_fails_even_with_a_matching_hash(self):
        path = self.stage / "collector.dll"
        data = bytearray(path.read_bytes())
        offset = data.index(b"\xbd\x04\xef\xfe\x00\x00\x01\x00") + 9 * 4
        self.assertEqual(data[offset:offset + 4], b"\x02\x00\x00\x00")
        data[offset] = 1
        path.write_bytes(data)
        entry = next(item for item in self.manifest["entries"] if item["path"] == path.name)
        entry["sha256"] = rpw.sha256_bytes(data)
        _, problems = rsw.verify_directory_layout(self.stage, self.manifest, self.spec,
                                                  is_extracted_installer=False, require_resources=True)
        self.assertTrue(any(path.name in issue and "dwFileType" in issue for issue in problems), problems)

    def test_extra_non_binary_file_and_legacy_licenses_are_refused(self):
        (self.stage / "notes.txt").write_text("extra", encoding="utf-8")
        (self.stage / "battleplan.pdb").write_bytes(b"pdb")
        (self.stage / "LICENSES").mkdir()
        (self.stage / "LICENSES" / "SDL-LICENSE.txt").write_text("old", encoding="utf-8")
        _, problems = rsw.verify_directory_layout(self.stage, self.manifest, self.spec, is_extracted_installer=False)
        self.assertIn("unexpected extra file: notes.txt", problems)
        self.assertIn("unexpected extra file: battleplan.pdb", problems)
        self.assertIn("unexpected extra file: LICENSES/SDL-LICENSE.txt", problems)
        self.assertIn("legacy LICENSES folder is present", problems)

    def test_tampered_byte_fails_size_and_hash(self):
        path = self.stage / "LICENSE"
        original = path.read_bytes()
        path.write_bytes(original[:-1] + (b"X" if original[-1:] != b"X" else b"Y"))
        _, problems = rsw.verify_directory_layout(self.stage, self.manifest, self.spec, is_extracted_installer=False)
        self.assertTrue(any("W4 (LICENSE): sha256" in p for p in problems), problems)

    def test_unlisted_nsis_internal_is_refused(self):
        (self.stage / "uninstall.exe").write_bytes(helpers.build_synthetic_pe(machine=0x014C))
        plugins = self.stage / "$PLUGINSDIR"
        plugins.mkdir()
        (plugins / "System.dll").write_bytes(b"sys")
        (plugins / "unexpected.dll").write_bytes(b"rogue")
        _, problems = rsw.verify_directory_layout(self.stage, self.manifest, self.spec, is_extracted_installer=True)
        self.assertIn("unexpected extra file: $PLUGINSDIR/unexpected.dll", problems)
        self.assertFalse(any("System.dll" in p for p in problems), problems)

    def test_a_command_line_program_built_for_windows_is_refused_by_name(self):
        windowed = helpers.build_synthetic_pe(is_dll=False, subsystem=2, direct_imports=["KERNEL32.dll"])
        (self.stage / "battleplan-cli.exe").write_bytes(windowed)
        for entry in self.manifest["entries"]:
            if entry["id"] == "W9":
                entry["size"] = len(windowed)
                entry["sha256"] = rpw.sha256_bytes(windowed)
        _, problems = rsw.verify_directory_layout(self.stage, self.manifest, self.spec, is_extracted_installer=False, require_resources=True)
        self.assertIn("W9 (battleplan-cli.exe): PE subsystem is gui, expected cui", problems, "a windowed CLI returns before its work is done")
        self.assertIn("W9 (battleplan-cli.exe): missing embedded RT_VERSION resource", problems)

    def test_wrong_name_in_w1_version_resource_fails_when_required(self):
        cases = (
            ("ProductName", {"label": "Nightly"}),
            ("FileDescription", {"label": "Alpha", "app_description": "Campaign replays and analytics"}),
        )
        for key, build in cases:
            with self.subTest(key):
                bad_prebuilt = helpers.create_synthetic_prebuilt(self.root / f"bad-{key}", "0.1.2", build["label"], app_description=build.get("app_description"))
                bad_w1 = (bad_prebuilt / "battleplan.exe").read_bytes()
                (self.stage / "battleplan.exe").write_bytes(bad_w1)
                for entry in self.manifest["entries"]:
                    if entry["id"] == "W1":
                        entry["size"] = len(bad_w1)
                        entry["sha256"] = rpw.sha256_bytes(bad_w1)
                _, problems = rsw.verify_directory_layout(
                    self.stage,
                    self.manifest,
                    self.spec,
                    is_extracted_installer=False,
                    require_resources=True,
                )
                self.assertTrue(any(f"RT_VERSION {key}" in p for p in problems), problems)

    def test_disposable_install_script_has_valid_powershell_syntax(self):
        scripts = [
            ROOT / "packaging" / "windows" / "disposable-install-check.ps1",
            ROOT / "packaging" / "windows" / "disposable-migration-check.ps1",
        ]
        for script in scripts:
            self.assertTrue(script.is_file(), str(script))
        if os.name != "nt":
            self.skipTest("PowerShell syntax check runs on Windows")
        for script in scripts:
            ps = subprocess.run(
                [
                    "powershell",
                    "-NoProfile",
                    "-Command",
                    (
                        "$errors = $null; "
                        "[System.Management.Automation.Language.Parser]::ParseFile("
                        f"'{script}', [ref]$null, [ref]$errors) | Out-Null; "
                        "if ($errors.Count -gt 0) { $errors | ForEach-Object { Write-Error $_.Message }; exit 1 }"
                    ),
                ],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
            )
            self.assertEqual(ps.returncode, 0, f"{script.name}: {ps.stderr}")


if __name__ == "__main__":
    unittest.main()
