import argparse
import base64
import datetime
import hashlib
import http.client
import io
import json
import os
import shutil
import sys
import tempfile
import unittest
import urllib.error
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import package_release
import package_release_test
import release

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

CANDIDATE_PROBLEMS = package_release.candidate_problems


def minisign_text(comment, box):
    return base64.b64encode(f"untrusted comment: {comment}\n{base64.b64encode(box).decode()}\n".encode()).decode()


def keypair(key_id):
    private = Ed25519PrivateKey.generate()
    public = private.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
    return private, minisign_text("minisign public key", b"Ed" + key_id + public)


def signature_file(path, private, key_id, data, trusted):
    signature = private.sign(hashlib.blake2b(data, digest_size=64).digest())
    lines = ["untrusted comment: signature from tauri secret key", base64.b64encode(b"ED" + key_id + signature).decode(),
             f"trusted comment: {trusted}", base64.b64encode(private.sign(signature + trusted.encode())).decode()]
    path.write_text(base64.b64encode(("\n".join(lines) + "\n").encode()).decode(), encoding="utf-8")
    return path


class Compiler(unittest.TestCase):
    def test_only_the_pinned_release_archive_can_reach_the_build(self):
        sys.path.insert(0, str(Path(__file__).resolve().parent / "blood"))
        self.addCleanup(sys.path.pop, 0)
        import github_kit

        pin = {"archive": "compiler.tgz", "sha256": hashlib.sha256(b"compiler").hexdigest()}
        with tempfile.TemporaryDirectory() as folder:
            archive = Path(folder) / pin["archive"]
            archive.write_bytes(b"compiler")
            with mock.patch("subprocess.run") as download:
                self.assertEqual(github_kit.fetch(pin, "blood-test", archive.parent), archive)
                download.assert_not_called()
                archive.write_bytes(b"something else")
                with self.assertRaisesRegex(SystemExit, "SHA-256"):
                    github_kit.fetch(pin, "blood-test", archive.parent)


class Versions(unittest.TestCase):
    def test_stable_is_the_next_patch_or_the_version_named_and_nightlies_preview_it(self):
        day = datetime.datetime(2026, 11, 21, 23, 59, tzinfo=datetime.UTC)
        self.assertEqual(release.candidate_version("stable", "1.4.2", day, 900), "1.4.3")
        self.assertEqual(release.candidate_version("stable", "1.4.2", day, 900, "1.5.0"), "1.5.0")
        with self.assertRaisesRegex(release.Refused, "1.4.2 is not newer than 1.4.2"):
            release.candidate_version("stable", "1.4.2", day, 900, "1.4.2")
        self.assertEqual(release.candidate_version("nightly", "1.4.2", day, 900), "1.4.3-nightly.20261121.900")

    def test_candidates_built_in_mains_order_sort_in_it_and_before_the_stable_they_preview(self):
        first, second = (datetime.datetime(2026, 11, day, tzinfo=datetime.UTC) for day in (21, 22))
        order = ["1.4.2", release.candidate_version("nightly", "1.4.2", first, 900),
                 release.candidate_version("nightly", "1.4.2", first, 901),
                 release.candidate_version("nightly", "1.4.2", second, 902), release.candidate_version("stable", "1.4.2", second, 902)]
        self.assertEqual(sorted(order, key=release.precedence), order)
        with self.assertRaises(release.Refused):
            release.refuse_older(order[1], order[2], "the feed")

    def test_the_last_stable_release_is_read_as_it_was_stamped_and_nothing_else_is_taken(self):
        with tempfile.TemporaryDirectory() as folder:
            release.stamp(Path(folder), "1.4.3")
            self.assertEqual(release.workspace_version(Path(folder, release.VERSION_FILE).read_text(encoding="utf-8")), "1.4.3")
        with self.assertRaisesRegex(release.Refused, "version.txt must be a stable release"):
            release.workspace_version("1.4.4-nightly.20261121.900\n")


class Keys(unittest.TestCase):
    def test_a_secret_key_passes_and_each_wrong_form_is_named(self):
        secret = minisign_text("rsign encrypted secret key", b"EdSc" + bytes(154))
        self.assertIsNone(release.key_problem(secret, "KEY"))
        wrapped = secret[:40] + "\n" + secret[40:]
        self.assertIn("one line of standard base64", release.key_problem(wrapped, "KEY"))
        self.assertIn("public key", release.key_problem(keypair(bytes(8))[1], "KEY"))
        self.assertIn("no minisign key", release.key_problem(base64.b64encode(b"hello").decode(), "KEY"))

    def test_authenticode_is_all_the_azure_settings_or_none(self):
        everything = {name: "x" for name in release.AZURE}
        with mock.patch.dict(os.environ, everything):
            self.assertTrue(release.authenticode_enabled(required=True))
        with mock.patch.dict(os.environ, {name: "" for name in release.AZURE}):
            self.assertFalse(release.authenticode_enabled(required=False))
            with self.assertRaisesRegex(release.Refused, "asked for"):
                release.authenticode_enabled(required=True)
            os.environ["AZURE_TENANT_ID"] = "x"
            with self.assertRaisesRegex(release.Refused, "AZURE_CLIENT_ID"):
                release.authenticode_enabled(required=False)


class Signatures(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.installer = self.root / "setup.exe"
        self.installer.write_bytes(b"installer bytes")
        self.key_id = bytes(range(8))
        self.private, self.public = keypair(self.key_id)

    def tearDown(self):
        self.temp.cleanup()

    def test_the_signature_verifies_bound_to_its_version_against_the_apps_key(self):
        signature = signature_file(self.root / "a.sig", self.private, self.key_id, b"installer bytes",
                                   "timestamp:1\tfile:setup.exe\tversion:1.4.3")
        self.assertEqual(release.verify_signature(self.installer, signature, "1.4.3", self.public), "0706050403020100")
        with self.assertRaisesRegex(release.Refused, "bound to version 1.4.3, not 1.4.4"):
            release.verify_signature(self.installer, signature, "1.4.4", self.public)
        with self.assertRaisesRegex(release.Refused, "does not match"):
            release.verify_signature(self.installer, signature, "1.4.3", keypair(bytes(8))[1])
        self.installer.write_bytes(b"installer bytes, signed with Authenticode after")
        with self.assertRaisesRegex(release.Refused, "does not verify"):
            release.verify_signature(self.installer, signature, "1.4.3", self.public)

    def test_a_genuine_signature_of_the_whole_file_is_refused_as_the_apps_refuse_it(self):
        trusted = "timestamp:1\tversion:1.4.3"
        signed = self.private.sign(b"installer bytes")
        lines = ["untrusted comment: whole file", base64.b64encode(b"Ed" + self.key_id + signed).decode(), f"trusted comment: {trusted}",
                 base64.b64encode(self.private.sign(signed + trusted.encode())).decode()]
        signature = self.root / "whole.sig"
        signature.write_text(base64.b64encode(("\n".join(lines) + "\n").encode()).decode())
        with self.assertRaisesRegex(release.Refused, "signs the whole file rather than its BLAKE2b-512 hash"):
            release.verify_signature(self.installer, signature, "1.4.3", self.public)
        self.assertEqual(release.key_id(self.public), "0706050403020100")


FEEDS = ("latest.json", "latest-linux.json")


class ReleaseOrder(unittest.TestCase):
    def order(self, tagged, existing, newest="1.4.2", feed=None, linux=None):
        feeds = {"latest.json": feed, "latest-linux.json": linux}
        with mock.patch.multiple(release, on_main=mock.DEFAULT, read_feed=mock.Mock(side_effect=lambda repo, channel, name: feeds[name]),
                                 tag_commit=mock.Mock(return_value=tagged), release_by_tag=mock.Mock(return_value=existing),
                                 newest_release=mock.Mock(return_value=newest)):
            return release.release_order("owner/repo", "stable", "1.4.3", "b" * 40, "v1.4.3", False, FEEDS)

    def test_a_release_whose_feeds_failed_is_taken_up_unless_a_newer_one_is_out(self):
        published = {"tag_name": "v1.4.3"}
        self.assertEqual(self.order("b" * 40, published, newest="1.4.3"),
                         ({"latest.json": None, "latest-linux.json": None}, published, {"latest.json": False, "latest-linux.json": False}))
        with self.assertRaisesRegex(release.Refused, "1.4.3 is not newer than 1.4.4"):
            self.order("b" * 40, published, newest="1.4.4")
        with self.assertRaisesRegex(release.Refused, "1.4.3 is not newer than 1.4.4"):
            self.order("b" * 40, published, newest="1.4.4", feed={"commit": "b" * 40, "version": "1.4.3"})
        with self.assertRaisesRegex(release.Refused, "1.4.3 is not newer than 1.4.3"):
            self.order(None, None, newest="1.4.3")

    def test_each_feed_that_already_offers_this_release_is_done_and_another_version_of_it_refused(self):
        published = {"tag_name": "v1.4.3"}
        offered = {"commit": "b" * 40, "version": "1.4.3"}
        self.assertEqual(self.order("b" * 40, published, feed=offered)[1:],
                         (published, {"latest.json": True, "latest-linux.json": False}))
        self.assertEqual(self.order("b" * 40, published, feed=offered, linux=offered)[2],
                         {"latest.json": True, "latest-linux.json": True})
        with self.assertRaisesRegex(release.Refused, "latest-linux.json already offers bbbbbbbbbbbb, as 1.4.2"):
            self.order("b" * 40, published, feed=offered, linux={"commit": "b" * 40, "version": "1.4.2"})
        with self.assertRaisesRegex(release.Refused, "no longer names bbbbbbbbbbbb"):
            self.order("c" * 40, published, feed=offered)
        with self.assertRaisesRegex(release.Refused, "has no release v1.4.3"):
            self.order(None, None, linux=offered)
        with mock.patch.multiple(release, on_main=mock.DEFAULT, read_feed=mock.Mock(return_value=offered)):
            self.assertEqual(release.release_order("owner/repo", "stable", "1.4.3", "b" * 40, "dry-run", True, FEEDS),
                             ({"latest.json": offered, "latest-linux.json": offered}, None, {"latest.json": False, "latest-linux.json": False}))

    def test_a_tag_on_another_commit_is_refused(self):
        with self.assertRaisesRegex(release.Refused, "already names aaaaaaaaaaaa"):
            self.order("a" * 40, None)

    def test_an_older_version_than_either_feed_is_refused(self):
        with mock.patch.object(release, "run", return_value=mock.Mock(returncode=0)):
            with self.assertRaisesRegex(release.Refused, "not newer than 1.4.4, which the stable feed's latest.json offers"):
                self.order(None, None, feed={"commit": "a" * 40, "version": "1.4.4"})
            with self.assertRaisesRegex(release.Refused, "not newer than 1.4.4, which the stable feed's latest-linux.json offers"):
                self.order(None, None, linux={"commit": "a" * 40, "version": "1.4.4"})

    def test_a_feed_from_before_mains_history_was_rewritten_is_followed_by_its_releases_tag(self):
        old, moved, commit = "a" * 40, "d" * 40, "b" * 40
        feed = {"commit": old, "version": "1.4.2"}
        contained = lambda command, **_: mock.Mock(returncode=0 if command[3:] == [moved, commit] else 1)
        for draft in (True, False):
            for tagged, refusal in ((moved, None), (None, old), ("c" * 40, "c" * 40)):
                tags = {"v1.4.2": tagged}
                with self.subTest(draft=draft, tagged=tagged), mock.patch.multiple(
                        release, on_main=mock.DEFAULT, read_feed=mock.Mock(return_value=feed), run=mock.Mock(side_effect=contained),
                        tag_commit=mock.Mock(side_effect=lambda repo, tag: tags.get(tag)), newest_release=mock.Mock(return_value="1.4.2")):
                    order = lambda: release.release_order("owner/repo", "stable", "1.4.3", commit, "v1.4.3", draft, FEEDS)
                    if refusal:
                        with self.assertRaisesRegex(release.Refused, f"was built from {refusal}, which bbbbbbbbbbbb does not contain"):
                            order()
                    else:
                        self.assertEqual(order(), ({name: feed for name in FEEDS}, None, {name: False for name in FEEDS}))

    def test_a_feed_emptied_by_a_failed_upload_reads_as_none(self):
        emptied = mock.Mock(returncode=1, stdout="", stderr="no assets to download")
        with mock.patch.object(release, "run", return_value=emptied):
            self.assertIsNone(release.read_feed("owner/repo", "nightly"))
        with mock.patch.object(release, "run", return_value=mock.Mock(returncode=0, stdout="", stderr="")):
            self.assertIsNone(release.read_feed("owner/repo", "nightly"))

    def test_the_newest_release_of_a_channel_is_its_highest_version(self):
        tags = mock.Mock(stdout=" ".join(["v1.4.2", "v1.4.3-nightly.20261121.900", "v1.4.3-nightly.20261122.901",
                                         "nightly", "evidence-x", "v1.4.10"]))
        with mock.patch.object(release, "run", return_value=tags):
            self.assertEqual(release.newest_release("owner/repo", "nightly"), "1.4.3-nightly.20261122.901")
            self.assertEqual(release.newest_release("owner/repo", "stable"), "1.4.10")


def answers(*replies):
    """A stand-in for `release.run` giving each reply's stdout in turn."""
    return mock.Mock(side_effect=[mock.Mock(stdout=reply, returncode=0, stderr="") for reply in replies])


class MainCi(unittest.TestCase):
    def runs(self, *found):
        keys = ("workflow_id", "name", "run_number", "run_attempt", "status", "conclusion")
        listed = [dict(zip(keys, run), path=f".github/workflows/{run[1].lower()}.yml") for run in found]
        return json.dumps({"workflow_runs": listed})

    def test_main_is_green_once_the_latest_run_of_each_workflow_its_push_started_settled_green(self):
        settled = self.runs((1, "CI", 3, 1, "completed", "failure"),
                            (1, "CI", 3, 2, "completed", "success"),
                            (2, "Comments", 8, 1, "completed", "skipped"))
        with mock.patch.object(release, "run", answers(settled)):
            self.assertIsNone(release.ci_state("owner/repo", "b" * 40))
        for listed in (self.runs(), self.runs((2, "Comments", 8, 1, "completed", "success"))):
            with mock.patch.object(release, "run", answers(listed)):
                self.assertEqual(release.ci_state("owner/repo", "b" * 40), "its CI run has not started")
        with mock.patch.object(release, "run", answers(self.runs((1, "CI", 3, 1, "completed", "success"),
                                                                 (2, "Comments", 8, 1, "in_progress", None)))):
            self.assertIn("Comments run is still going", release.ci_state("owner/repo", "b" * 40))
        with mock.patch.object(release, "run", answers(self.runs((1, "CI", 4, 1, "completed", "failure")))):
            self.assertIn("CI run ended failure", release.ci_state("owner/repo", "b" * 40))

    def test_the_newest_kept_candidate_mains_ci_built_is_taken_and_an_unusable_newer_one_passed_by(self):
        def artifact(expired, created, run):
            return {"expired": expired, "created_at": created, "workflow_run": {"id": run}}

        listing = json.dumps({"artifacts": [artifact(False, "2026-11-20", 7), artifact(False, "2026-11-21", 9),
                                            artifact(True, "2026-11-19", 5)]})
        verdicts = {9: "the run that built it ended failure", 7: None}
        with mock.patch.multiple(release, run=answers(listing),
                                 produced=mock.Mock(side_effect=lambda repo, found: verdicts[found["workflow_run"]["id"]])):
            self.assertEqual(release.find_candidate("owner/repo", "candidate-nightly-b"), (7, None))
        expired = json.dumps({"artifacts": [artifact(True, "2026-11-19", 5)]})
        with mock.patch.object(release, "run", answers(expired)):
            self.assertIn("has expired", release.find_candidate("owner/repo", "candidate-nightly-b")[1])
        with mock.patch.object(release, "run", answers(json.dumps({"artifacts": []}))):
            self.assertIn("no candidate", release.find_candidate("owner/repo", "candidate-nightly-b")[1])
        with mock.patch.multiple(release, run=answers(listing), produced=mock.Mock(return_value=None)):
            self.assertEqual(release.find_candidate("owner/repo", "candidate-nightly-b", {"published_at": "2026-11-20"}), (7, None))

    def test_only_mains_candidate_workflow_or_the_release_build_job_produces_a_candidate(self):
        def artifact(branch="main", head=1):
            return {"workflow_run": {"id": 9, "repository_id": 1, "head_repository_id": head, "head_branch": branch}}

        def state(path, event, conclusion="success"):
            return json.dumps({"path": f".github/workflows/{path}", "event": event, "status": "completed", "conclusion": conclusion})

        self.assertIn("not built from this repository's main", release.produced("owner/repo", artifact(branch="feature")))
        self.assertIn("not built from this repository's main", release.produced("owner/repo", artifact(head=2)))
        with mock.patch.object(release, "run", answers(state("release-candidate.yml", "workflow_dispatch"))):
            self.assertIsNone(release.produced("owner/repo", artifact()))
        for event in ("push", "pull_request"):
            with mock.patch.object(release, "run", answers(state("release-candidate.yml", event))):
                self.assertIn("does not build release candidates", release.produced("owner/repo", artifact()))
        with mock.patch.object(release, "run", answers(state("comments.yml", "push"))):
            self.assertIn("does not build release candidates", release.produced("owner/repo", artifact()))
        built = "Build / Windows x64 installer\tsuccess\nPublish\tfailure"
        for event in ("schedule", "workflow_dispatch"):
            with mock.patch.object(release, "run", answers(state("release.yml", event, "failure"), built)):
                self.assertIsNone(release.produced("owner/repo", artifact()))
        skipped = "Resolve the release\tsuccess\nBuild / Windows x64 installer\tskipped"
        with mock.patch.object(release, "run", answers(state("release.yml", "schedule"), skipped)):
            self.assertIn("its build job did not succeed", release.produced("owner/repo", artifact()))


class Resolve(unittest.TestCase):
    def resolve(self, draft=False, sha="", scheduled=True, channel="nightly", **changes):
        args = argparse.Namespace(channel=channel, sha=sha, version="", scheduled=scheduled, draft=draft, prepare=False,
                                  github_output=False)
        settings = dict(repository=mock.Mock(return_value="owner/repo"), git=mock.Mock(return_value=""),
                        on_main=mock.Mock(return_value="b" * 40),
                        read_feed=mock.Mock(return_value={"commit": "a" * 40, "version": "1.4.3-nightly.20261121.900"}),
                        run=mock.Mock(return_value=mock.Mock(returncode=1)), tag_commit=mock.Mock(return_value=None),
                        ci_state=mock.Mock(return_value=None), nightly_going=mock.Mock(return_value=None),
                         newest_release=mock.Mock(return_value=None),
                        newest_green=mock.Mock(return_value="b" * 40), whole_run_state=mock.Mock(return_value=None),
                        find_candidate=mock.Mock(return_value=(None, "no candidate candidate-nightly-b was built")),
                        outputs=mock.Mock())
        settings.update(changes)
        with mock.patch.multiple(release, **settings):
            release.resolve(args)
            return release.outputs.call_args[0][0]

    def test_a_scheduled_nightly_takes_the_newest_green_commit_since_the_feeds_and_builds_unless_its_candidate_is_kept(self):
        green = mock.Mock(return_value="b" * 40)
        due = self.resolve(newest_green=green)
        self.assertEqual((due["due"], due["commit"], due["artifact"], due["candidate_run"], due["build"], due["publish"]),
                         ("true", "b" * 40, "candidate-nightly-" + "b" * 40, "", "true", "true"))
        green.assert_called_once_with("owner/repo", "a" * 40)
        kept = self.resolve(find_candidate=mock.Mock(return_value=(9, None)))
        self.assertEqual((kept["due"], kept["candidate_run"], kept["build"], kept["publish"]), ("true", "9", "false", "true"))
        previous = {"commit": "a" * 40, "version": "1.4.3-nightly.20261121.900"}
        windows_only = mock.Mock(side_effect=lambda repo, channel, name="latest.json": previous if name == "latest.json" else None)
        index = package_release.load_index()
        assets = [{"name": package_release.asset_name(index, platform, previous["version"])} for platform in index["channels"]["nightly"]]
        after_expiry = self.resolve(read_feed=windows_only, release_by_tag=mock.Mock(return_value={"assets": assets}),
                                    newest_release=mock.Mock(return_value=previous["version"]))
        self.assertEqual(after_expiry["commit"], "b" * 40, "a new nightly can advance both feeds after an older candidate expired")
        self.assertEqual(self.resolve(newest_green=mock.Mock(return_value=None))["due"], "false")
        everything = mock.Mock(return_value="b" * 40)
        self.assertEqual(self.resolve(draft=True, newest_green=everything)["due"], "true")
        everything.assert_called_once_with("owner/repo", None)
        with mock.patch.dict(os.environ, {"PAUSE_NIGHTLY": "true"}):
            self.assertEqual(self.resolve()["due"], "false")
        broken = mock.Mock(return_value="main's last whole-workspace CI run, of cccccccccccc, ended failure")
        with self.assertRaisesRegex(release.Refused, "ended failure"):
            self.resolve(scheduled=False, whole_run_state=broken)
        self.assertEqual(self.resolve(scheduled=False, draft=True, whole_run_state=broken)["due"], "true")
        self.assertEqual(self.resolve(whole_run_state=broken)["due"], "false")
        going = mock.Mock(return_value="main's whole-workspace CI run of bbbbbbbbbbbb is still going")
        self.assertEqual(self.resolve(sha="b" * 40, whole_run_state=going)["due"], "true",
                         "the daily run starts its nightly as its last job, so it is still going")

    def test_a_release_starts_from_the_tag_of_a_feed_whose_commit_left_main(self):
        tag = mock.Mock(return_value="d" * 40)
        green = mock.Mock(return_value="b" * 40)
        self.assertEqual(self.resolve(newest_green=green, tag_commit=tag)["due"], "true")
        green.assert_called_once_with("owner/repo", "d" * 40)
        tag.assert_called_with("owner/repo", "v1.4.3-nightly.20261121.900")
        line = mock.Mock(side_effect=lambda commit, channel: commit)
        self.assertEqual(self.resolve(channel="stable", scheduled=False, on_main=line, tag_commit=tag,
                                      commit_version=mock.Mock(return_value="1.4.3"))["commit"], "d" * 40)

    def test_a_scheduled_nightly_waits_for_a_change_besides_a_stable_releases_version_bump(self):
        bump = f"{release.BUMP_AUTHOR}\x00Release: v1.4.3 is the workspace version"
        landed = lambda *lines: mock.Mock(side_effect=lambda *args: "\n".join(lines) if args[0] == "log" else "")
        self.assertEqual(self.resolve(git=landed(bump))["due"], "false")
        self.assertEqual(self.resolve(git=landed(bump, f"{release.BUMP_AUTHOR}\x00Map: fog of war (#280)"))["due"], "true")
        self.assertEqual(self.resolve(git=landed("Someone\x00Release: v1.4.3 is the workspace version"))["due"], "true",
                         "only the release's own commit is passed over")
        self.assertEqual(self.resolve(sha="b" * 40, git=landed(bump))["due"], "false", "nor when the daily run names its commit")
        self.assertEqual(self.resolve(scheduled=False, git=landed(bump))["due"], "true", "a nightly asked for by hand releases the bump")
        self.assertEqual(self.resolve(sha="b" * 40, scheduled=False, git=landed(bump))["due"], "true")

    def test_the_newest_whole_workspace_run_bars_nightlies_until_it_passes_whoever_began_it(self):
        def state(clock=(), hand=()):
            def listed(number, conclusion, branch="main", attempt=1):
                return {"conclusion": conclusion, "status": "in_progress" if conclusion is None else "completed", "head_sha": "c" * 40,
                        "head_branch": branch, "run_number": number, "run_attempt": attempt}

            def run(command):
                found = clock if "&event=schedule&" in command[-1] else hand if "&event=workflow_dispatch&" in command[-1] else None
                self.assertIn("/workflows/ci.yml/runs?branch=main&", command[-1])
                return mock.Mock(stdout=json.dumps({"workflow_runs": [listed(*found)] if found else []}))

            with mock.patch.object(release, "run", run):
                return release.whole_run_state("owner/repo")

        for began in ("clock", "hand"):
            with self.subTest(began=began):
                self.assertIn("ended failure", state(**{began: (5, "failure")}))
                self.assertIn("ended cancelled", state(**{began: (5, "cancelled")}))
                self.assertIn("still going", state(**{began: (5, None)}))
                self.assertIsNone(state(**{began: (5, "success")}))
        self.assertIsNone(state())
        self.assertIsNone(state(clock=(5, "failure"), hand=(6, "success")), "red by the clock, then green by hand")
        self.assertIn("ended failure", state(clock=(5, "success"), hand=(6, "failure")))
        self.assertIn("still going", state(clock=(5, "success"), hand=(6, None)))
        self.assertIn("ended cancelled", state(clock=(5, "success"), hand=(6, "cancelled")))
        self.assertIn("ended failure", state(clock=(7, "failure"), hand=(6, "success")), "a later daily run decides again")
        self.assertIn("ended failure", state(clock=(7, "failure"), hand=(6, "success", "main", 2)), "an older run tried again is no newer run")
        self.assertIn("ended failure", state(clock=(5, "failure"), hand=(6, "success", "feature")))
        self.assertIsNone(state(clock=(5, "success"), hand=(6, "failure", "feature")), "nor does one on a branch hold")

    def test_a_nightly_whose_whole_workspace_run_failed_during_its_build_is_not_published(self):
        with tempfile.TemporaryDirectory() as folder:
            Path(folder, "candidate.json").write_text(json.dumps({"schema": 2, "commit": "b" * 40, "version": "1.4.4-nightly.20261123.9"}))
            args = argparse.Namespace(channel="nightly", draft=False, public_key="", candidate=folder, commit="b" * 40, version="",
                                      signer="signer")
            broken = mock.Mock(return_value="main's last whole-workspace CI run, of bbbbbbbbbbbb, ended failure")
            with mock.patch.multiple(release, repository=mock.Mock(return_value="owner/repo"), git=mock.Mock(return_value=""),
                                     same_workflows=mock.Mock(), whole_run_state=broken, preflight=mock.Mock(side_effect=AssertionError)):
                with self.assertRaisesRegex(release.Refused, "ended failure; the candidate is kept"):
                    release.publish(args)

    def test_a_named_nightly_commit_needs_green_ci_and_changes_since_the_feeds(self):
        self.assertEqual(self.resolve(sha="b" * 40)["commit"], "b" * 40)
        with self.assertRaises(release.Refused):
            self.resolve(sha="b" * 40, scheduled=False, ci_state=mock.Mock(return_value="its CI run is still going"))
        self.assertEqual(self.resolve(sha="b" * 40, ci_state=mock.Mock(return_value="its CI run is still going"))["due"], "true",
                         "the daily whole-workspace run that passed is a scheduled nightly's CI, though its push's run is going")
        released = mock.Mock(return_value=mock.Mock(returncode=0))
        self.assertEqual(self.resolve(sha="b" * 40, run=released)["due"], "false")

    def test_the_newest_green_commit_passes_by_a_tip_still_in_ci_and_one_whose_workflows_differ(self):
        line = mock.Mock(return_value="e\nd\nc\nb")
        states = {"e": "its CI run is still going", "d": "its Comments run is still going", "c": None, "b": None}
        trees = answers("main\nmain\nmain\nolder\nmain\n")
        with mock.patch.multiple(release, git=line, run=trees, ci_state=mock.Mock(side_effect=lambda repo, sha: states[sha])):
            self.assertEqual(release.newest_green("owner/repo", "a"), "b")
        line.assert_called_once_with("rev-list", "--first-parent", "origin/main", "^a")
        self.assertEqual(trees.call_args.kwargs["data"], "origin/main:.github/workflows\ne:.github/workflows\nd:.github/workflows\n"
                         "c:.github/workflows\nb:.github/workflows\n")
        with mock.patch.multiple(release, git=mock.Mock(return_value="e"), run=answers("main\nmain\n"),
                                 ci_state=mock.Mock(return_value="its CI run has not started")):
            self.assertIsNone(release.newest_green("owner/repo", None))

    def test_a_nightly_yields_to_another_nightly_run_going_and_a_dry_run_does_not(self):
        going, feed = mock.Mock(return_value=41), mock.Mock()
        self.assertEqual(self.resolve(nightly_going=going, read_feed=feed)["due"], "false")
        feed.assert_not_called()
        self.assertEqual(self.resolve(draft=True, nightly_going=going)["due"], "true")

    def test_any_other_nightly_release_run_going_counts_and_dry_runs_and_other_channels_do_not(self):
        def found(number, title="Release nightly"):
            return {"id": 1000 + number, "run_number": number, "display_title": title}

        busy = json.dumps({"workflow_runs": [found(44), found(43, "Release nightly (dry run)"),
                                             found(42, "Release stable"), found(40)]})
        alone = json.dumps({"workflow_runs": [found(44), found(43, "Release nightly (dry run)")]})
        with mock.patch.dict(os.environ, {"GITHUB_RUN_ID": "1040"}):
            with mock.patch.object(release, "run", answers(busy)):
                self.assertEqual(release.nightly_going("owner/repo"), 44)
        with mock.patch.dict(os.environ, {"GITHUB_RUN_ID": "1044"}):
            with mock.patch.object(release, "run", answers(busy)):
                self.assertEqual(release.nightly_going("owner/repo"), 40)
            with mock.patch.object(release, "run", answers(alone)):
                self.assertIsNone(release.nightly_going("owner/repo"))

    def test_a_commit_whose_workflows_differ_from_mains_is_refused_before_anything_is_built(self):
        with mock.patch.object(release, "git", return_value=".github/workflows/release.yml"):
            with self.assertRaisesRegex(release.Refused, "workflows differ from main's"):
                release.same_workflows("b" * 40)
        with mock.patch.object(release, "git", return_value=""):
            release.same_workflows("b" * 40)

    def test_a_stable_feed_repair_uses_the_published_candidate_even_after_a_rebuild(self):
        artifacts = [{"expired": False, "created_at": f"2026-11-2{day}", "workflow_run": {"id": run}}
                     for day, run in ((0, 7), (1, 9))]
        published = {"body": "Version 1.4.3. Candidate run 7.", "published_at": "2026-11-22"}

        def repair():
            return self.resolve(channel="stable", scheduled=False, sha="b" * 40,
                                commit_version=mock.Mock(return_value="1.4.3"), newest_release=mock.Mock(return_value="1.4.3"),
                                release_by_tag=mock.Mock(return_value=published), find_candidate=release.find_candidate,
                                produced=mock.Mock(return_value=None), run=answers(json.dumps({"artifacts": artifacts})))

        due = repair()
        self.assertEqual((due["candidate_run"], due["build"], due["publish"]), ("7", "false", "true"))
        artifacts[0]["expired"] = True
        with self.assertRaisesRegex(release.Refused, "original candidate is unavailable"):
            repair()

    def test_only_a_stable_candidate_is_prepared(self):
        args = argparse.Namespace(channel="nightly", sha="", version="", scheduled=False, draft=False, prepare=True,
                                  github_output=False)
        with mock.patch.multiple(release, repository=mock.DEFAULT, git=mock.DEFAULT, outputs=mock.DEFAULT):
            with self.assertRaisesRegex(release.Refused, "Only a stable candidate is prepared"):
                release.resolve(args)
            release.repository.assert_not_called()


class Finalize(unittest.TestCase):
    def finalize(self, main, pushes, moved=True):
        calls = []
        heads = iter(range(100))

        def git(*args, **_):
            if args[0] == "show":
                return main
            if args[:2] == ("rev-parse", "origin/main"):
                return f"moved-{next(heads)}" if moved else "base"
            return "base"

        def run(command, **_):
            calls.append(command)
            return mock.Mock(returncode=pushes.pop(0), stderr="GH013: Repository rule violations found for refs/heads/main.")

        with mock.patch.multiple(release, git=mock.Mock(side_effect=git), run=run, stamp=mock.DEFAULT):
            result = release.finalize(argparse.Namespace(version="1.4.4"))
            return result, calls, release.stamp.call_count

    def test_an_older_release_never_sets_mains_workspace_version_back(self):
        for current in ("1.4.4", "1.4.5"):
            result, calls, stamped = self.finalize(f"{current}\n", [])
            self.assertEqual((result, calls, stamped), (0, [], 0))

    def test_the_app_pushes_the_bump_to_main_stamping_again_when_main_moved_first(self):
        result, calls, stamped = self.finalize("1.4.3\n", [1, 0])
        pushes = [command for command in calls if command[:2] == ["git", "push"]]
        self.assertEqual((result, len(pushes), stamped), (0, 2, 2))
        self.assertEqual(pushes[0][-2:], ["origin", "HEAD:main"])
        with self.assertRaisesRegex(release.Refused, "Main moved during each of 5 attempts"):
            self.finalize("1.4.3\n", [1] * 5)

    def test_a_push_main_refused_without_moving_is_named_with_gits_reason(self):
        with self.assertRaisesRegex(release.Refused, "main had not moved: GH013: Repository rule violations"):
            self.finalize("1.4.3\n", [1], moved=False)


def model_reply(chosen, finished="stop"):
    text = chosen if isinstance(chosen, str) else json.dumps(chosen)
    return {"choices": [{"index": 0, "finish_reason": finished, "message": {"role": "assistant", "content": text}}]}


class Notes(unittest.TestCase):
    def test_first_release_explains_the_native_upgrade_to_nightly_users(self):
        first = release.release_notes("repo", "1.0.0", None, None, "head", "2026-12-12")
        page = release.render_notes(first)
        self.assertIn("November nightlies", page)
        self.assertIn("layouts", page)
        self.assertIn("recorded again", page)
        self.assertNotIn("November nightlies", release.render_notes({**first, "since": "1.0.0"}))

    def test_a_summary_keeps_highlights_citing_this_releases_pulls_and_counts_the_other_visible_ones(self):
        chosen = {"highlights": [{"label": "Fog of war.", "detail": "The map hides what a country cannot see.", "pulls": [12, 10]}],
                  "others": [11, 12, 13]}
        self.assertEqual(release.read_highlights(model_reply(chosen), [10, 11, 12, 13, 14]), (
            [{"label": "Fog of war", "detail": "The map hides what a country cannot see.", "pulls": [10, 12]}], 2))
        many = {"highlights": [{"label": f"Feature {n}", "detail": "Works.", "pulls": [n]} for n in range(1, 10)], "others": []}
        highlights, more = release.read_highlights(model_reply(many), range(1, 10))
        self.assertEqual((len(highlights), more), (release.HIGHLIGHTS, 2))

    def test_a_reply_that_is_cut_short_malformed_or_cites_another_releases_pulls_writes_no_summary(self):
        cited = {"highlights": [{"label": "Feature", "detail": "Works.", "pulls": [99]}], "others": []}
        for reply, reason in ((model_reply(cited, "length"), "ended length"), (model_reply("{\"highlights\": ["), "not JSON"),
                              (model_reply(cited), "lacks"), (model_reply({"highlights": [], "others": [99]}), "not this release's"),
                              (model_reply({"highlights": [{"label": "", "detail": "Works.", "pulls": [1]}]}), "lacks"),
                              ([], "not a chat completion"), ({"choices": [None]}, "not a chat completion"),
                              ({"choices": [{"finish_reason": "stop", "message": {"content": json.dumps({"highlights": [], "others": []}),
                                                                                  "refusal": "I can't help with that."}}]}, "refused")):
            with self.assertRaisesRegex(release.Refused, reason):
                release.read_highlights(reply, [1, 2])
        with mock.patch.object(release, "urllib") as network, mock.patch.dict(os.environ, {"GROQ_API_KEY": ""}):
            self.assertIsNone(release.summarize([{"number": 1, "title": "Fix", "body": ""}]))
            network.request.urlopen.assert_not_called()
        nested = mock.MagicMock()
        nested.__enter__.return_value = io.BytesIO(json.dumps(model_reply("[" * 100_000)).encode())
        echoed = urllib.error.HTTPError(release.SUMMARY_URL, 401, "Unauthorized", {}, io.BytesIO(b'{"error": "bad key gsk_secret"}'))
        cut = urllib.error.HTTPError(release.SUMMARY_URL, 500, "Server Error", {}, mock.Mock(read=mock.Mock(side_effect=TimeoutError())))
        for failure in (OSError("HTTP Error 500"), http.client.IncompleteRead(b"{"), None, echoed, cut):
            failed = mock.Mock(side_effect=failure, return_value=nested)
            with mock.patch.object(release.urllib.request, "urlopen", failed), mock.patch.dict(os.environ, {"GROQ_API_KEY": "gsk_secret"}), \
                    mock.patch.object(release, "say") as said:
                self.assertIsNone(release.summarize([{"number": 1, "title": "Fix", "body": ""}]))
                self.assertNotIn("gsk_secret", said.call_args.args[0])
        self.assertEqual(json.loads(failed.call_args.args[0].data)["reasoning_effort"], "medium")


    def test_highlights_we_wrote_replace_the_models_and_one_that_would_be_cut_is_refused(self):
        pulls = [{"number": 7, "title": "Map: a fix", "body": ""}]

        def noted(text):
            with mock.patch.object(release, "merged_pulls", return_value=(pulls, 0)), \
                    mock.patch.object(release, "summarize", return_value=([], 1)) as asked, \
                    mock.patch.dict(os.environ, BATTLEPLAN_RELEASE_HIGHLIGHTS=text):
                return release.release_notes("repo", "1.0.1", "1.0.0", "since", "head", "2026-12-30"), asked.called

        notes, asked = noted("- Smooth playback: Campaigns play: at every speed.\n\nUpdates.: They wait for your recording.\n")
        self.assertFalse(asked)
        self.assertEqual(notes["highlights"], [{"label": "Smooth playback", "detail": "Campaigns play: at every speed.", "pulls": []},
                                               {"label": "Updates", "detail": "They wait for your recording.", "pulls": []}])
        self.assertIn("- **Smooth playback.** Campaigns play: at every speed.", release.render_notes(notes))
        self.assertIn("- Map: a fix (#7)", release.render_notes(notes))
        self.assertEqual(noted(" \n"), ({**notes, "highlights": [], "more": 1}, True))
        for text, reason in (("No sentence", "not written as"), ("Label:", "not written as"), (": Works.", "not written as"),
                             ("L" * 65 + ": Works.", "too long"), ("Label: " + "w" * 271, "too long"),
                             ("\n".join(f"Label {n}: Works." for n in range(7)), "7 highlights")):
            with self.assertRaisesRegex(release.Refused, reason):
                noted(text)

    def test_the_feed_carries_this_release_then_the_newest_earlier_ones_it_replaces(self):
        entry = lambda version: {"version": version}
        earlier = [entry(f"1.4.3-nightly.202611{day:02}.{day}") for day in range(1, 13)]
        feed = {"releases": [entry("1.4.3-nightly.20261130.40"), *earlier]}
        carried = release.feed_history(entry("1.4.3-nightly.20261113.13"), feed)
        self.assertEqual([item["version"] for item in carried][:3],
                         ["1.4.3-nightly.20261113.13", "1.4.3-nightly.20261112.12", "1.4.3-nightly.20261111.11"])
        self.assertEqual(len(carried), release.HISTORY)
        self.assertEqual(release.feed_history(entry("1.4.3"), None), [entry("1.4.3")])


FIXTURE_SIGNER = r'''
"""A fixture stand-in for the release signer: the same command line, the key and password only
from the environment, minisign's text form in base64, signed with an unencrypted fixture key."""
import argparse, base64, hashlib, json, os, sys, time
from pathlib import Path
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

parser = argparse.ArgumentParser()
for name in ("version", "file", "output"):
    parser.add_argument(f"--{name}", required=True)
args = parser.parse_args()
log = os.environ.get("FIXTURE_SIGNER_LOG")
if log:
    with open(log, "a", encoding="utf-8") as calls:
        calls.write(json.dumps(sys.argv[1:]) + "\n")
if os.environ.get("TAURI_SIGNING_PRIVATE_KEY_PASSWORD") != "fixture password":
    sys.exit("the updater key's password is wrong")
lines = base64.b64decode(os.environ["TAURI_SIGNING_PRIVATE_KEY"]).decode().splitlines()
box = base64.b64decode(lines[1])
if box[2:4] != bytes(2):
    sys.exit("the fixture signer takes only unencrypted fixture keys")
key_id, secret, checksum = box[54:62], box[62:126], box[126:158]
if hashlib.blake2b(box[:2] + key_id + secret, digest_size=32).digest() != checksum:
    sys.exit("the updater key's password is wrong")
private = Ed25519PrivateKey.from_private_bytes(secret[:32])
data = Path(args.file).read_bytes()
signature = private.sign(hashlib.blake2b(data, digest_size=64).digest())
trusted = f"timestamp:{int(time.time())}\tfile:{Path(args.file).name}\tversion:{args.version}"
text = "\n".join(["untrusted comment: signature from the fixture signer",
                  base64.b64encode(b"ED" + key_id + signature).decode(),
                  f"trusted comment: {trusted}", base64.b64encode(private.sign(signature + trusted.encode())).decode()]) + "\n"
Path(args.output).write_text(base64.b64encode(text.encode()).decode(), encoding="utf-8")
'''


def fixture_secret_key(private, key_id):
    """An unencrypted minisign secret key for `private`, as the updater secret carries it."""
    from cryptography.hazmat.primitives.serialization import NoEncryption, PrivateFormat
    seed = private.private_bytes(Encoding.Raw, PrivateFormat.Raw, NoEncryption())
    public = private.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
    secret = seed + public
    checksum = hashlib.blake2b(b"Ed" + key_id + secret, digest_size=32).digest()
    return minisign_text("minisign encrypted secret key", b"Ed" + bytes(2) + b"B2" + bytes(48) + key_id + secret + checksum)


class FixtureReleases:
    """GitHub's releases for one repository, kept in a folder: what publishing creates, uploads,
    reads and downloads, and an upload that fails once when asked."""

    def __init__(self, folder):
        self.folder = Path(folder)
        self.releases = {}
        self.events = []
        self.fail_once = set()

    def stored(self, tag, path):
        target = self.folder / tag / Path(path).name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, target)
        self.releases[tag]["assets"][target.name] = target

    def view(self, found):
        return {"tag_name": found["tag"], "draft": found["draft"], "body": found["body"], "html_url": f"https://example.invalid/{found['tag']}",
                "assets": [{"name": name, "digest": f"sha256:{hashlib.sha256(path.read_bytes()).hexdigest()}"}
                           for name, path in found["assets"].items()]}

    def release_by_tag(self, repo, tag):
        found = self.releases.get(tag)
        return self.view(found) if found and not found["draft"] else None

    def released(self, repo, tag):
        return self.release_by_tag(repo, tag) is not None

    def release_of(self, repo, tag, draft):
        found = self.releases.get(tag)
        if found is None or found["draft"] != draft:
            raise release.Refused(f"no release {tag}")
        return self.view(found)

    def tag_commit(self, repo, tag):
        found = self.releases.get(tag)
        return found["commit"] if found and not found["draft"] else None

    def newest_release(self, repo, channel):
        versions = [tag[1:] for tag, found in self.releases.items() if tag.startswith("v") and not found["draft"]
                    and (f"-{channel}." in tag if channel != "stable" else "-" not in tag)]
        return max(versions, key=release.precedence, default=None)

    def read_feed(self, repo, channel, name="latest.json"):
        path = self.releases.get(channel, {}).get("assets", {}).get(name)
        return json.loads(path.read_text(encoding="utf-8")) if path else None

    def download(self, repo, tag, name, into):
        shutil.copyfile(self.releases[tag]["assets"][name], Path(into) / name)
        return Path(into) / name

    def create_release(self, repo, tag, commit, title, notes_file, flags, assets):
        self.events.append(("create", tag, tuple(Path(path).name for path in assets)))
        self.releases[tag] = {"tag": tag, "commit": commit, "draft": "--draft" in flags, "assets": {},
                              "body": Path(notes_file).read_text(encoding="utf-8")}
        for path in assets:
            self.stored(tag, path)

    def create_feed_release(self, repo, channel, commit):
        self.events.append(("create", channel, ()))
        self.releases[channel] = {"tag": channel, "commit": commit, "draft": False, "assets": {}, "body": ""}

    def upload(self, repo, tag, paths):
        for path in paths:
            if Path(path).name in self.fail_once:
                self.fail_once.discard(Path(path).name)
                raise release.Refused(f"gh release upload failed (exit 1): uploading {Path(path).name} was cut off")
            self.events.append(("upload", tag, Path(path).name))
            self.stored(tag, path)

    def patches(self):
        return {name: getattr(self, name) for name in ("release_by_tag", "released", "release_of", "tag_commit", "newest_release",
                                                       "read_feed", "download", "create_release", "create_feed_release", "upload")}


class Publishing(package_release_test.Fixture):
    """A nightly published from a fixture candidate, through the fixture releases, with the fixture
    signer and fixture keys: nothing is sent anywhere."""

    REPO = "owner/repo"
    FEED = "https://github.com/owner/repo/releases"

    def setUp(self):
        super().setUp()
        self.key_id = bytes(range(8, 16))
        private = Ed25519PrivateKey.generate()
        public = private.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
        self.public = minisign_text("minisign public key", b"Ed" + self.key_id + public)
        self.signer = self.root / "signer.py"
        self.signer.write_text(FIXTURE_SIGNER, encoding="utf-8")
        self.calls = self.root / "signer-calls.jsonl"
        self.store = FixtureReleases(self.root / "github")
        environment = {"TAURI_SIGNING_PRIVATE_KEY": fixture_secret_key(private, self.key_id),
                       "TAURI_SIGNING_PRIVATE_KEY_PASSWORD": "fixture password", "FIXTURE_SIGNER_LOG": str(self.calls),
                       "LEAK_GATE_TERMS": json.dumps(["fixture-private-term"]), "GROQ_API_KEY": "", "GITHUB_STEP_SUMMARY": "",
                       "RUNNER_TEMP": str(self.root), "GITHUB_RUN_ID": "7"}
        for name in release.AZURE:
            environment[name] = ""
        patches = [mock.patch.dict(os.environ, environment),
                   mock.patch.multiple(release, repository=mock.Mock(return_value=self.REPO), git=mock.Mock(return_value=""),
                                       same_workflows=mock.Mock(), whole_run_state=mock.Mock(return_value=None),
                                       on_main=mock.Mock(side_effect=lambda commit, channel: commit),
                                       repo_private=mock.Mock(return_value=False), verify_packages=mock.Mock(),
                                       release_notes=mock.Mock(side_effect=self.notes), **self.store.patches()),
                   mock.patch.object(release.pr, "candidate_problems",
                                     side_effect=lambda *args, **kwargs: CANDIDATE_PROBLEMS(*args, **{**kwargs, "root": self.repo})),
                   mock.patch.object(release.pr, "load_index", return_value=self.index)]
        for patcher in patches:
            patcher.start()
            self.addCleanup(patcher.stop)
        self.aggregate(self.packages(feed=self.FEED), feed=self.FEED)
        candidate = json.loads((self.root / "candidate" / "candidate.json").read_text())
        candidate["updater_key"] = self.public
        (self.root / "candidate" / "candidate.json").write_text(json.dumps(candidate))

    def notes(self, repo, version, previous, since, until, date):
        return {"version": version, "since": previous, "date": date, "changes": 0, "highlights": [], "more": 0, "pulls": []}

    def publish(self, version=""):
        return release.publish(argparse.Namespace(channel="nightly", candidate=self.root / "candidate", commit=package_release_test.COMMIT,
                                                  version=version, draft=False, public_key=None, signer=[sys.executable, str(self.signer)]))

    def signer_calls(self):
        return [json.loads(line) for line in self.calls.read_text().splitlines()] if self.calls.exists() else []

    def test_every_package_is_signed_published_and_read_back_before_either_feed_moves(self):
        release.git.return_value = ('pub const CURRENT_BUILD: Build = BUILD_TEST\n'
                                    'pub const BUILD_TEST: Build = Build {\n    version: "1.20.2.0"\n}\n')
        self.assertEqual(self.publish(), 0)
        tag = f"v{package_release_test.VERSION}"
        published = self.store.releases[tag]["assets"]
        names = [record["asset"]["name"] for record in json.loads((self.root / "candidate" / "candidate.json").read_text())["packages"].values()]
        names[1] = "battleplan_0.2.0.nightly.20261202.5_amd64.deb"
        self.assertEqual(sorted(published), sorted([*names, *(f"{name}.sig" for name in names), "SHA256SUMS", "notes.json"]))
        self.assertEqual([event[0] for event in self.store.events], ["create", "create", "upload", "upload"])
        self.assertEqual([event[2] for event in self.store.events[2:]], ["latest.json", "latest-linux.json"])
        for name in names:
            self.assertEqual(release.verify_signature(published[name], published[f"{name}.sig"], package_release_test.VERSION, self.public),
                             self.key_id[::-1].hex().upper())
        windows = self.store.read_feed(self.REPO, "nightly", "latest.json")
        self.assertEqual(set(windows), {"version", "pub_date", "commit", "releases", "platforms"})
        self.assertEqual(list(windows["platforms"]), ["windows-x86_64"])
        self.assertEqual(set(windows["platforms"]["windows-x86_64"]), {"signature", "url"})
        self.assertEqual(windows["platforms"]["windows-x86_64"]["signature"], published[names[0] + ".sig"].read_text())
        linux = self.store.read_feed(self.REPO, "nightly", "latest-linux.json")
        self.assertEqual(sorted(linux["platforms"]), ["appimage-x86_64", "deb-amd64"])
        for key, name in (("deb-amd64", names[1]), ("appimage-x86_64", names[2])):
            entry = linux["platforms"][key]
            self.assertEqual((entry["sha256"], entry["bytes"], entry["url"]),
                             (hashlib.sha256(published[name].read_bytes()).hexdigest(), published[name].stat().st_size,
                              f"https://github.com/{self.REPO}/releases/download/{tag}/{name}"))
        sums = published["SHA256SUMS"].read_text().splitlines()
        self.assertEqual(sorted(line.split("  ")[1] for line in sums), sorted(names))
        body = self.store.releases[tag]["body"]
        self.assertTrue(body.startswith("**Nightly** · HOI4 1.20.2.0"))
        for name in names:
            self.assertIn(f"](https://github.com/{self.REPO}/releases/download/{tag}/{name})", body)
        self.assertIn(f"Signed installer SHA-256: {hashlib.sha256(published[names[0]].read_bytes()).hexdigest()}.", body)
        self.assertIn(f"minisign -Vm {names[2]} -x {names[2]}.minisig -p battleplan.pub", body)
        self.assertIn(f"`dpkg-deb -f {names[1]} Version Architecture` must print `0.2.0~nightly.20261202.5` and `amd64`", body)
        self.assertIn(self.key_id[::-1].hex().upper(), body)

    def test_a_dry_run_drafts_every_asset_and_both_feeds_and_leaves_the_channels_feed_alone(self):
        dry = argparse.Namespace(channel="nightly", candidate=self.root / "candidate", commit=package_release_test.COMMIT,
                                 version="", draft=True, public_key=None, signer=[sys.executable, str(self.signer)])
        introduction = "## Upgrading\n\nUse `apt` to install the new Debian package."
        with mock.patch.dict(os.environ, BATTLEPLAN_RELEASE_NOTES=introduction):
            self.assertEqual(release.publish(dry), 0)
        self.assertNotIn("nightly", self.store.releases, "a dry run never moves the channel's feed")
        [(tag, draft)] = self.store.releases.items()
        self.assertIn(introduction + "\n\n", draft["body"])
        self.assertTrue(draft["draft"] and tag.startswith(f"dry-run-{package_release_test.VERSION}-"), tag)
        names = [record["asset"]["name"] for record in json.loads((self.root / "candidate" / "candidate.json").read_text())["packages"].values()]
        names[1] = "battleplan_0.2.0.nightly.20261202.5_amd64.deb"
        self.assertEqual(sorted(draft["assets"]), sorted([*names, *(f"{name}.sig" for name in names), "SHA256SUMS", "notes.json", "latest.json", "latest-linux.json"]))
        feed = json.loads(draft["assets"]["latest.json"].read_text(encoding="utf-8"))
        installer = feed["platforms"]["windows-x86_64"]
        self.assertEqual(installer["signature"], draft["assets"][names[0] + ".sig"].read_text())
        self.assertEqual(release.verify_signature(draft["assets"][names[0]], draft["assets"][names[0] + ".sig"], feed["version"], self.public),
                         self.key_id[::-1].hex().upper(), "the drafted feed's installer verifies against the key the apps carry")

    def test_the_signer_takes_the_key_only_from_its_environment(self):
        self.publish()
        secret = os.environ["TAURI_SIGNING_PRIVATE_KEY"]
        calls = self.signer_calls()
        self.assertEqual(len(calls), 4, "a probe and the three packages")
        for call in calls:
            self.assertEqual([call[0], call[2], call[4]], ["--version", "--file", "--output"])
            self.assertNotIn(secret, " ".join(call))
            self.assertNotIn("fixture password", " ".join(call))

    def test_a_wrong_password_is_named_before_anything_is_signed_or_published(self):
        os.environ["TAURI_SIGNING_PRIVATE_KEY_PASSWORD"] = "not it"
        with self.assertRaisesRegex(release.Refused, "TAURI_SIGNING_PRIVATE_KEY_PASSWORD, is wrong"):
            self.publish()
        self.assertEqual(self.store.events, [])

    def test_a_feed_that_failed_is_moved_alone_when_the_release_is_taken_up_again(self):
        for failed, first_run in (("latest.json", []), ("latest-linux.json", ["latest.json"])):
            with self.subTest(failed=failed):
                self.store.releases.clear()
                self.store.events.clear()
                self.calls.unlink(missing_ok=True)
                self.store.fail_once.add(failed)
                with self.assertRaisesRegex(release.Refused, f"uploading {failed} was cut off"):
                    self.publish()
                self.assertEqual([event[2] for event in self.store.events if event[0] == "upload"], first_run)
                signed = len(self.signer_calls())
                self.store.events.clear()
                self.assertEqual(self.publish(), 0)
                self.assertEqual(self.store.events, [("upload", "nightly", name) for name in ("latest.json", "latest-linux.json")
                                                     if name not in first_run])
                self.assertEqual(len(self.signer_calls()), signed + 1, "taken up, only the preflight probe signs")
                self.store.events.clear()
                self.assertEqual(self.publish(), 0)
                self.assertEqual(self.store.events, [], "both feeds offer it, so nothing moves")

    def test_a_fresh_nightly_finishes_a_partial_release_with_the_original_candidate(self):
        commit, version = package_release_test.COMMIT, package_release_test.VERSION
        self.store.fail_once.add("latest-linux.json")
        with self.assertRaisesRegex(release.Refused, "uploading latest-linux.json was cut off"):
            self.publish()
        self.store.events.clear()
        signed = len(self.signer_calls())
        artifacts = [{"expired": False, "created_at": f"2026-12-02T{run:02d}:00:00Z", "workflow_run": {"id": run}}
                     for run in (7, 9)]

        def resolve(sha=""):
            args = argparse.Namespace(channel="nightly", sha=sha, version="", scheduled=not sha, draft=False,
                                      prepare=False, github_output=False)
            with mock.patch.multiple(release, nightly_going=mock.Mock(return_value=None),
                                     ci_state=mock.Mock(return_value=None), newest_green=mock.Mock(return_value=None),
                                     run=answers(json.dumps({"artifacts": artifacts})), produced=mock.Mock(return_value=None),
                                     outputs=mock.Mock()):
                release.resolve(args)
                return release.outputs.call_args.args[0]

        due = resolve()
        self.assertEqual((due["commit"], due["version"], due["candidate_run"], due["build"], due["publish"]),
                         (commit, version, "7", "false", "true"))
        self.assertEqual(resolve(commit), due)
        assets = self.store.releases[f"v{version}"]["assets"]
        sums = assets["SHA256SUMS"]
        deb = next(name for name in assets if name.endswith(".deb"))
        sums.write_text(sums.read_text().replace(deb, deb.replace(".nightly.", "~nightly.")))
        stale = self.root / "latest-linux.json"
        stale.write_text(json.dumps({"version": "0.2.0-nightly.20261201.4", "commit": "b" * 40}))
        with mock.patch.dict(self.store.releases["nightly"]["assets"], {"latest-linux.json": stale}):
            self.assertEqual(resolve(), due)
        with mock.patch.dict(self.store.releases["nightly"]["assets"], {"latest.json": stale}):
            self.assertEqual(resolve(), due, "a failed first upload left Windows behind and Linux absent")
            self.assertEqual(resolve(commit), due, "a named retry must take the original signed build")
        with mock.patch.dict(self.store.releases["nightly"]["assets"], clear=True):
            self.assertEqual(resolve(), due, "an interrupted first release may have no feeds yet")
        with self.assertRaisesRegex(release.Refused, "not the .* that was resolved"):
            self.publish("0.2.0-nightly.20261203.5")
        self.assertEqual(self.publish(due["version"]), 0)
        self.assertEqual(self.store.events, [("upload", "nightly", "latest-linux.json")])
        self.assertEqual(len(self.signer_calls()), signed + 1, "only the preflight probe signs")
        for name in FEEDS:
            feed = self.store.read_feed(self.REPO, "nightly", name)
            self.assertEqual((feed["commit"], feed["version"]), (commit, version))
        self.assertEqual(resolve()["due"], "false")

    def test_a_matching_version_cannot_hide_an_incorrect_download_or_signature(self):
        self.publish()
        feeds = self.store.releases["nightly"]["assets"]
        self.store.events.clear()
        for name, platform, field in (("latest.json", "windows-x86_64", "signature"),
                                      ("latest-linux.json", "deb-amd64", "url"),
                                      ("latest-linux.json", "appimage-x86_64", "sha256")):
            with self.subTest(field=field):
                original = feeds[name].read_text()
                changed = json.loads(original)
                changed["platforms"][platform][field] = "wrong"
                feeds[name].write_text(json.dumps(changed))
                with self.assertRaisesRegex(release.Refused, name):
                    self.publish()
                feeds[name].write_text(original)
        self.assertEqual(self.store.events, [])

    def test_a_published_package_that_changed_is_refused_when_the_release_is_taken_up(self):
        self.store.fail_once.add("latest-linux.json")
        with self.assertRaises(release.Refused):
            self.publish()
        published = self.store.releases[f"v{package_release_test.VERSION}"]["assets"]
        image = next(path for name, path in published.items() if name.endswith(".AppImage"))
        image.write_bytes(image.read_bytes() + b"!")
        with self.assertRaisesRegex(release.Refused, r"\.AppImage is not the one its release records"):
            self.publish()
        self.assertNotIn("latest-linux.json", self.store.releases["nightly"]["assets"])

    def test_a_fixture_or_old_candidate_never_publishes(self):
        path = self.root / "candidate" / "candidate.json"
        candidate = json.loads(path.read_text())
        path.write_text(json.dumps({**candidate, "fixture": True}))
        with self.assertRaisesRegex(release.Refused, "unpinned fixture inputs, which never publish"):
            self.publish()
        release.git.assert_not_called()
        release.repository.assert_not_called()
        path.write_text(json.dumps({"channel": "nightly", "version": candidate["version"], "commit": candidate["commit"],
                                    "installer": {"name": "battleplan-x64-setup.exe"}}))
        with self.assertRaisesRegex(release.Refused, "old single-installer candidate"):
            self.publish()
        self.assertEqual(self.store.events, [])


if __name__ == "__main__":
    unittest.main()
