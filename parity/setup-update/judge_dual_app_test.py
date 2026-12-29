"""Unit tests for judge_dual_app.py: refuses empty expected sets and catches four planted losses."""
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import judge_dual_app as jda


class JudgeDualAppTest(unittest.TestCase):
    def _seed(self, root: Path) -> tuple[Path, dict[str, object], dict[str, str]]:
        config = jda.config_dir_of(root)
        config.mkdir(parents=True, exist_ok=True)
        expected_docs = {
            "settings.json": {"version": 1, "theme": "atlas"},
            "pages.json": {"version": 1, "pages": [{"id": "main"}]},
            "campaign-notes.json": {"version": 1, "notes": {"r1": "kept"}},
            "folders.json": {"version": 1, "recordings": "C:/kept"},
        }
        for name, doc in expected_docs.items():
            (config / name).write_text(json.dumps(doc), encoding="utf-8")
        rec = config / "captures" / "seed.battleplan"
        rec.parent.mkdir(parents=True, exist_ok=True)
        rec_bytes = b"BP-RECORDING-SENTINEL-BYTES"
        rec.write_bytes(rec_bytes)
        expected_files = {"captures/seed.battleplan": hashlib.sha256(rec_bytes).hexdigest()}
        return config, expected_docs, expected_files

    def test_refuses_empty_expected_lists(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-empty-") as tmp:
            config = Path(tmp)
            with self.assertRaises(ValueError):
                jda.verify_preserved({}, {"captures/a.battleplan": "0" * 64}, config, "empty-docs")
            with self.assertRaises(ValueError):
                jda.verify_preserved({"settings.json": {"a": 1}}, {}, config, "empty-files")

    def test_planted_loss_1_first_opening_loses_settings(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-loss1-") as tmp:
            config, docs, files = self._seed(Path(tmp))
            (config / "settings.json").unlink()
            with self.assertRaises(AssertionError) as ctx:
                jda.verify_preserved(docs, files, config, "after-first")
            self.assertIn("settings.json", str(ctx.exception))

    def test_planted_loss_2_second_opening_alters_pages(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-loss2-") as tmp:
            config, docs, files = self._seed(Path(tmp))
            (config / "pages.json").write_text(json.dumps({"version": 1, "pages": []}), encoding="utf-8")
            with self.assertRaises(AssertionError) as ctx:
                jda.verify_preserved(docs, files, config, "after-second")
            self.assertIn("pages.json", str(ctx.exception))

    def test_planted_loss_3_second_opening_loses_recording(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-loss3-") as tmp:
            config, docs, files = self._seed(Path(tmp))
            (config / "captures" / "seed.battleplan").unlink()
            with self.assertRaises(AssertionError) as ctx:
                jda.verify_preserved(docs, files, config, "after-second")
            self.assertIn("captures/seed.battleplan", str(ctx.exception))

    def test_planted_loss_4_second_opening_corrupts_recording(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-loss4-") as tmp:
            config, docs, files = self._seed(Path(tmp))
            (config / "captures" / "seed.battleplan").write_bytes(b"TRUNCATED")
            with self.assertRaises(AssertionError) as ctx:
                jda.verify_preserved(docs, files, config, "after-second")
            self.assertIn("captures/seed.battleplan", str(ctx.exception))

    def test_preserved_all_documents_and_recordings_passes(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-ok-") as tmp:
            config, docs, files = self._seed(Path(tmp))
            jda.verify_preserved(docs, files, config, "ok")

    def test_snapshot_expected_refuses_empty_seed_folder(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-empty-seed-") as tmp:
            empty = Path(tmp) / "seed"
            empty.mkdir()
            with self.assertRaises(ValueError):
                jda.snapshot_expected(empty)
            with self.assertRaises(ValueError):
                jda.run_dual_apps(Path("unused-rust"), Path("unused-blood"), empty)

    def test_rejects_reordered_json_keys(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-order-") as tmp:
            config, docs, files = self._seed(Path(tmp))
            # Swap key order: "document" before "version" (Rust Stored<T> rejects this).
            (config / "settings.json").write_text('{"theme": "atlas", "version": 1}', encoding="utf-8")
            with self.assertRaises(AssertionError) as ctx:
                jda.verify_preserved(docs, files, config, "reordered")
            self.assertIn("settings.json", str(ctx.exception))

    def test_rejects_int_to_bool_coercion(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-bool-") as tmp:
            config, docs, files = self._seed(Path(tmp))
            # Turn integer 1 into boolean true (Python's 1 == True must NOT fool the judge).
            (config / "settings.json").write_text('{"version": true, "theme": "atlas"}', encoding="utf-8")
            with self.assertRaises(AssertionError) as ctx:
                jda.verify_preserved(docs, files, config, "bool-int")
            self.assertIn("settings.json", str(ctx.exception))

    def test_default_seed_uses_rust_document_wrappers_and_user_recordings_folder(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-defaults-") as tmp:
            config = jda.config_dir_of(Path(tmp) / "data")
            jda.seed_default_profile(config)
            for name in ("settings.json", "pages.json", "campaign-notes.json"):
                pairs = json.loads((config / name).read_text(encoding="utf-8"), object_pairs_hook=list)
                self.assertEqual([k for k, _ in pairs], ["version", "document"], f"{name} must have exact Stored<T> wrapper [version, document]")
            expected_docs, expected_files = jda.snapshot_expected(config)
            chosen_rec = [k for k in expected_files if "user-recordings" in k]
            self.assertTrue(chosen_rec, f"Expected recording from user-chosen folders.json folder in {expected_files}")
            # Planted loss in the user-chosen recording folder MUST fail!
            folders_doc = json.loads((config / "folders.json").read_text(encoding="utf-8"))
            chosen_file = Path(folders_doc["recordings"]) / "chosen.battleplan"
            self.assertTrue(chosen_file.is_file())
            chosen_file.unlink()
            with self.assertRaises(AssertionError) as ctx:
                jda.verify_preserved(expected_docs, expected_files, config, "lost-chosen")
            self.assertIn("chosen.battleplan", str(ctx.exception))

    def test_default_seed_matches_rust_schema_with_shown_and_numeric_layout_ids(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-schema-") as tmp:
            config = jda.config_dir_of(Path(tmp) / "data")
            jda.seed_default_profile(config)
            settings = json.loads((config / "settings.json").read_text(encoding="utf-8"))
            self.assertIn("appearance", settings["document"])
            self.assertIn("sidebar", settings["document"])
            pages = json.loads((config / "pages.json").read_text(encoding="utf-8"))
            self.assertIn("shown", pages["document"])
            first_page = pages["document"]["pages"][0]
            self.assertIs(type(first_page["current"]), int)
            self.assertIs(type(first_page["layouts"][0]["id"]), int)

    def test_check_run_clean_fails_on_unreadable_warning_and_document_notice(self):
        import subprocess
        with tempfile.TemporaryDirectory(prefix="bp-dual-warn-") as tmp:
            root = Path(tmp)
            ok = subprocess.CompletedProcess(["app"], 0, "", "battleplan: headless run started\n")
            snap_ok = root / "snap_ok.json"
            snap_ok.write_text(json.dumps({"app": {"notices": []}}), encoding="utf-8")
            jda.check_run_clean(ok, snap_ok, "clean")

            warn_stderr = subprocess.CompletedProcess(
                ["app"], 0, "", "battleplan: BattlePlan Recorder's settings were unreadable, so their folders counted as unset\n"
            )
            with self.assertRaises(AssertionError) as ctx:
                jda.check_run_clean(warn_stderr, snap_ok, "warn-stderr")
            self.assertIn("unreadable", str(ctx.exception).lower())

            snap_bad = root / "snap_bad.json"
            snap_bad.write_text(
                json.dumps({
                    "app": {
                        "notices": [{
                            "about": {"Document": "pages and layouts"},
                            "dismissal": "ByUser",
                            "text": "Couldn\u2019t restore your saved pages and layouts: the file could not be read (missing field `shown`).",
                        }]
                    }
                }),
                encoding="utf-8",
            )
            with self.assertRaises(AssertionError) as ctx:
                jda.check_run_clean(ok, snap_bad, "bad-notice")
            self.assertIn("pages and layouts", str(ctx.exception))

    def test_copy_profile_redirects_recording_folders_to_scratch_copy(self):
        with tempfile.TemporaryDirectory(prefix="bp-dual-redir-") as tmp:
            root = Path(tmp)
            orig_seed = root / "orig-profile"
            orig_rec = root / "orig-rec"
            orig_earlier = root / "orig-earlier"
            orig_seed.mkdir()
            orig_rec.mkdir()
            orig_earlier.mkdir()
            (orig_rec / "main.battleplan").write_bytes(b"ORIG-MAIN")
            (orig_earlier / "old.battleplan").write_bytes(b"ORIG-OLD")
            jda.seed_default_profile(orig_seed)
            (orig_seed / "folders.json").write_text(
                json.dumps({
                    "version": 1,
                    "recordings": str(orig_rec),
                    "earlierRecordings": [str(orig_earlier)],
                    "user": None,
                }, indent=2),
                encoding="utf-8",
            )

            copy_config = root / "run" / "BattlePlan"
            copy_recs = root / "run" / "copied-recordings"
            jda.copy_profile_with_redirected_recordings(orig_seed, copy_config, copy_recs)

            copied_folders = json.loads((copy_config / "folders.json").read_text(encoding="utf-8"))
            self.assertNotEqual(Path(copied_folders["recordings"]).resolve(), orig_rec.resolve())
            self.assertTrue(str(Path(copied_folders["recordings"]).resolve()).startswith(str(copy_recs.resolve())))
            self.assertTrue(
                str(Path(copied_folders["earlierRecordings"][0]).resolve()).startswith(str(copy_recs.resolve()))
            )
            expected_docs, expected_files = jda.snapshot_expected(copy_config)
            for key in expected_files:
                self.assertNotIn(str(orig_rec), key)
                self.assertNotIn(str(orig_earlier), key)
            self.assertTrue(any(k.endswith("main.battleplan") for k in expected_files))
            self.assertTrue(any(k.endswith("old.battleplan") for k in expected_files))
            # Original folders remain completely untouched if the copy is modified.
            (Path(copied_folders["recordings"]) / "main.battleplan").unlink()
            self.assertEqual((orig_rec / "main.battleplan").read_bytes(), b"ORIG-MAIN")
            with self.assertRaises(AssertionError):
                jda.verify_preserved(expected_docs, expected_files, copy_config, "lost-redirected")

    def test_changes_made_in_turn_must_be_rusts_bytes_and_must_be_changes(self):
        want = [{name: f"{name} {number}".encode() for name in jda.STORED_DOCUMENTS} for number in (0, 1, 2)]
        jda.compare_changed(want, [dict(state) for state in want], "same")
        with self.assertRaisesRegex(AssertionError, "round 1 never changed settings.json"):
            unchanged = [want[0], want[0], want[2]]
            jda.compare_changed(unchanged, unchanged, "unchanged from seed")
        for number, name in ((0, "settings.json"), (1, "pages.json"), (2, "campaign-notes.json")):
            got = [dict(state) for state in want]
            got[number][name] += b" "
            with self.assertRaisesRegex(AssertionError, f"{name} after round {number}"):
                jda.compare_changed(want, got, "another byte")
        with self.assertRaisesRegex(AssertionError, "never changed settings.json"):
            unchanged = [want[0], want[1], want[1]]
            jda.compare_changed(unchanged, unchanged, "nothing changed")
        with self.assertRaisesRegex(AssertionError, "a round is missing"):
            jda.compare_changed(want, want[:1], "one round")

    def test_a_snapshot_that_tells_no_notices_is_no_clean_run(self):
        import subprocess
        with tempfile.TemporaryDirectory(prefix="bp-dual-notices-") as tmp:
            snap = Path(tmp) / "snap.json"
            ran = subprocess.CompletedProcess([], 0, "", "")
            for held, is_clean in (({"app": {"notices": []}}, True), ({"app": {}}, False), ({"app": {"notices": [{"text": "x"}]}}, False)):
                snap.write_text(json.dumps(held), encoding="utf-8")
                if is_clean:
                    jda.check_run_clean(ran, snap, "run")
                else:
                    with self.assertRaises(AssertionError):
                        jda.check_run_clean(ran, snap, "run")

    def test_real_rust_app_opens_default_seed_cleanly(self):
        rust = Path(os.environ.get("BATTLEPLAN_PARITY_DATA", ".")) / "reference/programs/f9dbc16b06/battleplan.exe"
        if not rust.is_file():
            self.skipTest("Reference Rust battleplan.exe not present")
        import subprocess
        with tempfile.TemporaryDirectory(prefix="bp-dual-real-rust-") as tmp:
            root = Path(tmp)
            env = jda.isolated_env(root)
            data = root / "data"
            config = jda.config_dir_of(data)
            jda.seed_default_profile(config)
            expected_docs, expected_files = jda.snapshot_expected(config)
            snap = config / ".dual-app-check-snap.json"
            script = root / "quick.json"
            script.write_text(json.dumps([{"wait": 50}, {"snapshot": str(snap)}]), encoding="utf-8")
            res = subprocess.run(
                [str(rust), "--headless", "--data", str(data), "--script", str(script)],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                env=env,
                timeout=60,
            )
            jda.check_run_clean(res, snap, "real-rust-default-seed")
            snap.unlink()
            jda.verify_preserved(expected_docs, expected_files, config, "real-rust-default-seed")


if __name__ == "__main__":
    unittest.main()
