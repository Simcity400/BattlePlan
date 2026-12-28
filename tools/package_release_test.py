import argparse
import hashlib
import io
import json
import shutil
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parent / "blood"))
import glibc_test
import package_release as pr
import release_linux as rl
import release_pack_windows as rpw
from release_pack_windows_test import create_synthetic_dxc_zip, create_synthetic_prebuilt

VERSION = "0.2.0-nightly.20261202.5"
COMMIT = "c" * 40
FEED = "https://example.invalid/releases"
MAINTAINER = "Invented Maintainers <maintainers@example.invalid>"


def stand_in_elf(path, filler=b"stand-in"):
    path.write_bytes(glibc_test.elf_with_dynamic() + filler)
    return path


def windows_package(folder, prebuilt, version=VERSION, commit=COMMIT, feed=FEED, setup=b"MZ unsigned setup"):
    """A Windows package folder as the packer leaves it: the setup, its listing and package.json."""
    folder.mkdir(parents=True)
    index = pr.load_index()
    spec = rpw.load_shipped_spec(pr.ROOT / index["platforms"]["windows-x86_64"]["manifest"])
    asset = folder / pr.asset_name(index, "windows-x86_64", version)
    asset.write_bytes(setup)
    entries = []
    for entry in spec["entries"]:
        record = {key: entry[key] for key in ("id", "location", "type", "origin", "startable") }
        record["path"] = entry["path"].replace("{label}", "Nightly")
        if record["origin"] in ("blood", "library", "dxc_archive"):
            binary = prebuilt / record["path"]
            record.update(size=binary.stat().st_size, sha256=pr.sha256(binary))
        if "target" in entry:
            record["target"] = entry["target"]
        entries.append(record)
    listing = folder / "windows-package-manifest.json"
    listing.write_text(json.dumps({"schema_version": spec["schema_version"], "platform": "windows-x86_64", "version": version, "channel": "nightly",
                                   "channel_label": "Nightly", "profile": "release", "fixture_mode": False,
                                   "installer": pr.file_record(asset) | {"filename": asset.name}, "entries": entries}))
    write_record(folder, "windows-x86_64", version, commit, feed, asset, listing)
    return folder


def write_record(folder, platform, version, commit, feed, asset, listing):
    (folder / "package.json").write_text(json.dumps({
        "schema": 1, "platform": platform, "version": version, "channel": pr.channel_of(version), "profile": "release",
        "commit": commit, "feed": feed, "fixture": False, "asset": pr.file_record(asset), "listing": pr.file_record(listing)}))


def appimage_package(folder, deb_listing, version=VERSION, commit=COMMIT, feed=FEED, changed=None):
    """An AppImage package folder whose shared entries carry the Debian package's bytes."""
    folder.mkdir(parents=True)
    _, deb = rl.read_inventory(deb_listing)
    by_path = {entry.path: entry for entry in deb}
    asset = folder / pr.asset_name(pr.load_index(), "linux-appimage-x86_64", version)
    asset.write_bytes(b"\x7fELF AppImage stand-in")
    manifest = rl.load_manifest(pr.ROOT / "packaging" / "linux" / "appimage" / "shipped.json")
    shared = {pair["entries"]["linux-appimage-x86_64"]: pair["entries"]["linux-deb-amd64"]
              for pair in pr.load_index()["shared"]}
    entries = []
    for spec in manifest["entries"]:
        if spec["type"] == "symlink":
            entries.append(rl.link_entry(spec["path"], spec["target"]))
        elif spec["path"] in shared:
            twin = by_path[shared[spec["path"]]]
            digest = "f" * 64 if spec["from"] == changed else twin.sha256
            entries.append(rl.Entry(spec["path"], "file", spec["mode"], twin.size, digest, origin="build"))
        else:
            entries.append(rl.Entry(spec["path"], "file", spec["mode"], 10, "e" * 64, origin="generated"))
    listing = folder / f"{asset.name}.inventory.json"
    rl.write_inventory(listing, "battleplan", version, entries, {"format": "appimage", "appimage": pr.file_record(asset)})
    write_record(folder, "linux-appimage-x86_64", version, commit, feed, asset, listing)
    return folder


def copy_notice_sources(root):
    """Copy into `root` the packaging, LICENSES/ and every other file a package's notices name."""
    shutil.copytree(pr.ROOT / "packaging", root / "packaging")
    shutil.copytree(pr.ROOT / "LICENSES", root / "LICENSES")
    for name in sorted(pr.notice_files()):
        if not (root / name).exists():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(pr.ROOT / name, root / name)


class Fixture(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.app = stand_in_elf(self.root / "battleplan")
        stand_in_elf(self.root / "battleplan-linux-recorder", b"native-recorder")
        stand_in_elf(self.root / "libbattleplan_collector.so", b"native-collector")
        stand_in_elf(self.root / "libwgpu_native.so", b"graphics")
        self.prebuilt = create_synthetic_prebuilt(self.root / "prebuilt", VERSION, "Nightly")
        library = stand_in_elf(self.root / "libdxcompiler.so", b"compiler")
        self.archive = self.root / "dxc.tar.gz"
        with tarfile.open(self.archive, "w:gz") as tar:
            tar.add(library, "dxc/lib/libdxcompiler.so")
        pin = ("https://example.invalid/dxc.tar.gz", rl.sha256_file(self.archive), "dxc/lib/libdxcompiler.so", rl.sha256_file(library))
        patcher = mock.patch.object(rl, "dxc_pin", return_value=pin)
        patcher.start()
        self.addCleanup(patcher.stop)
        manifest = rl.load_manifest(pr.ROOT / "packaging" / "linux" / "deb" / "shipped.json")
        for entry in manifest["entries"]:
            if entry.get("from") == "dxc":
                entry["size"], entry["sha256"] = library.stat().st_size, rl.sha256_file(library)
        self.index = json.loads(pr.INDEX.read_text(encoding="utf-8"))
        self.deb_manifest = self.root / "deb-manifest.json"
        self.deb_manifest.write_text(json.dumps(manifest))
        appimage = rl.load_manifest(pr.ROOT / "packaging" / "linux" / "appimage" / "shipped.json")
        for entry in appimage["entries"]:
            if entry.get("from") == "dxc":
                entry["size"], entry["sha256"] = library.stat().st_size, rl.sha256_file(library)
        self.appimage_manifest = self.root / "appimage-manifest.json"
        self.appimage_manifest.write_text(json.dumps(appimage))
        index_root = self.root / "repo"
        copy_notice_sources(index_root)
        windows_manifest = index_root / self.index["platforms"]["windows-x86_64"]["manifest"]
        windows = rpw.load_shipped_spec(windows_manifest)
        dxc = create_synthetic_dxc_zip(self.root / "dxc.zip")
        windows["tools"]["dxc"]["archive_sha256"] = pr.sha256(dxc)
        rpw.extract_dxc_from_archive(dxc, self.prebuilt, windows, allow_unpinned=False)
        for entry in windows["entries"]:
            if entry["origin"] in ("library", "dxc_archive"):
                entry["sha256"] = pr.sha256(self.prebuilt / entry["path"])
        windows_manifest.write_text(json.dumps(windows), encoding="utf-8")
        shutil.copy2(self.deb_manifest, index_root / "packaging" / "linux" / "deb" / "shipped.json")
        shutil.copy2(self.appimage_manifest, index_root / "packaging" / "linux" / "appimage" / "shipped.json")
        shutil.copy2(pr.ROOT / "LICENSE", index_root / "LICENSE")
        self.repo = index_root

    def pack_args(self, **changes):
        values = dict(platform="linux-deb-amd64", version=VERSION, profile="release", feed=FEED, out=self.root / "deb",
                      dxc_archive=self.archive, commit=COMMIT, source_date=1764633600, prebuilt_dir=self.prebuilt,
                      makensis=None, seven_zip=None, allow_unpinned_fixtures=False, app=self.app, maintainer=MAINTAINER,
                      homepage="https://example.invalid/battleplan", depends="libc6 (>= 2.34)", runtime=None, mksquashfs=None)
        values.update(changes)
        return argparse.Namespace(**values)

    def packages(self, feed=FEED):
        pr.pack(self.pack_args(feed=feed), root=self.repo, index=self.index)
        deb = self.root / "deb"
        deb_listing = deb / pr.listing_name(self.index, "linux-deb-amd64", VERSION)
        return [windows_package(self.root / "windows", self.prebuilt, feed=feed), deb,
                appimage_package(self.root / "appimage", deb_listing, feed=feed)]

    def aggregate(self, folders, out="candidate", **changes):
        values = dict(channel="nightly", version=VERSION, commit=COMMIT, feed=FEED, out=self.root / out, allow_fixtures=False,
                      packages=folders)
        values.update(changes)
        return pr.aggregate(argparse.Namespace(**values), root=self.repo, index=self.index)


class Pack(Fixture):
    def test_a_pack_records_its_asset_listing_and_build_and_refuses_bad_arguments_by_name(self):
        record = pr.pack(self.pack_args(), root=self.repo, index=self.index)
        deb = self.root / "deb" / "battleplan_0.2.0~nightly.20261202.5_amd64.deb"
        self.assertEqual(record["asset"], pr.file_record(deb))
        self.assertEqual((record["platform"], record["channel"], record["commit"], record["feed"]),
                         ("linux-deb-amd64", "nightly", COMMIT, FEED))
        self.assertEqual(json.loads((self.root / "deb" / "package.json").read_text()), record)
        for changes, reason in ((dict(version="0.2.0-beta.1"), "names no channel"), (dict(feed="http://example.invalid"), "not HTTPS"),
                                (dict(version="0.2.0-preview.20261202.5"), "names no channel"),
                                (dict(dxc_archive=self.root / "absent.tar.gz"), "dxc-archive .* does not exist"),
                                (dict(profile="debug"), "--profile must be"), (dict(platform="linux-arm64"), "is not one of"),
                                (dict(commit=COMMIT, source_date=None), "go together"),
                                (dict(maintainer=None), "needs --maintainer"), (dict(out=self.root / "deb"), "is not empty")):
            with self.subTest(reason=reason), self.assertRaisesRegex(pr.Refused, reason):
                pr.pack(self.pack_args(**changes), root=self.repo, index=self.index)


class Aggregate(Fixture):
    def test_the_three_packages_of_one_build_make_one_candidate(self):
        candidate = self.aggregate(self.packages())
        out = self.root / "candidate"
        self.assertEqual(candidate["schema"], 2)
        self.assertEqual(list(candidate["packages"]), ["windows-x86_64", "linux-deb-amd64", "linux-appimage-x86_64"])
        for record in candidate["packages"].values():
            self.assertEqual(pr.file_record(out / record["asset"]["name"]), record["asset"])
            self.assertEqual(pr.file_record(out / record["listing"]["name"]), record["listing"])
        self.assertEqual(json.loads((out / "candidate.json").read_text()), candidate)
        self.assertEqual(pr.candidate_problems(out, pr.read_candidate(out), self.index, self.repo), [])

    def test_a_missing_extra_mismatched_or_tampered_package_is_named(self):
        windows, deb, appimage = self.packages()
        with self.assertRaisesRegex(pr.Refused, "no linux-appimage-x86_64 package"):
            self.aggregate([windows, deb], out="a")
        with self.assertRaisesRegex(pr.Refused, "Two packages are for windows-x86_64"):
            self.aggregate([windows, windows, deb, appimage], out="b")
        with self.assertRaisesRegex(pr.Refused, "has commit d+, not c+"):
            self.aggregate([windows_package(self.root / "w2", self.prebuilt, commit="d" * 40), deb, appimage], out="c")
        with self.assertRaisesRegex(pr.Refused, "has feed None, not https"):
            self.aggregate([windows_package(self.root / "w3", self.prebuilt, feed=None), deb, appimage], out="d")
        deb_listing = deb / pr.listing_name(self.index, "linux-deb-amd64", VERSION)
        for binary, label in (("app", "replay executable"), ("recorder", "native Linux recorder"), ("collector", "native Linux collector"), ("graphics", "graphics library")):
            drifted = appimage_package(self.root / f"other-{binary}", deb_listing, changed=binary)
            with self.assertRaisesRegex(pr.Refused, f"the {label} differs between linux-appimage-x86_64 and linux-deb-amd64"):
                self.aggregate([windows, deb, drifted], out=f"mismatched-{binary}")
        (self.prebuilt / "collector.dll").write_bytes(b"from a different build")
        other = windows_package(self.root / "other", self.prebuilt)
        with self.assertRaisesRegex(pr.Refused, "Proton collector.dll differs"):
            self.aggregate([other, deb, appimage], out="mismatched-proton-collector")
        setup = windows / pr.asset_name(self.index, "windows-x86_64", VERSION)
        setup.write_bytes(setup.read_bytes() + b"!")
        with self.assertRaisesRegex(pr.Refused, "is not the file its package.json records"):
            self.aggregate([windows, deb, appimage], out="f")
        with self.assertRaisesRegex(pr.Refused, "is not a stable version"):
            self.aggregate([windows, deb, appimage], out="g", channel="stable")

    def test_a_listing_that_departs_from_its_approved_manifest_is_named(self):
        windows, deb, appimage = self.packages()
        listing = windows / "windows-package-manifest.json"
        document = json.loads(listing.read_text())
        document["entries"][0]["path"] = "replay-desktop.exe"
        listing.write_text(json.dumps(document))
        write_record(windows, "windows-x86_64", VERSION, COMMIT, FEED, windows / pr.asset_name(self.index, "windows-x86_64", VERSION), listing)
        with self.assertRaisesRegex(pr.Refused, "W1 path is 'replay-desktop.exe', expected 'battleplan.exe'"):
            self.aggregate([windows, deb, appimage])

    def test_a_signed_setup_is_not_held_to_the_unsigned_hash_but_its_listing_still_is(self):
        out = self.root / "candidate"
        self.aggregate(self.packages())
        candidate = pr.read_candidate(out)
        signed = self.root / "signed.exe"
        signed.write_bytes(b"MZ signed setup")
        self.assertEqual(pr.candidate_problems(out, candidate, self.index, self.repo, {"windows-x86_64": signed}), [])
        (out / candidate["packages"]["linux-deb-amd64"]["asset"]["name"]).write_bytes(b"changed")
        self.assertIn("battleplan_0.2.0~nightly.20261202.5_amd64.deb is missing or not the file the candidate records",
                      pr.candidate_problems(out, candidate, self.index, self.repo, {"windows-x86_64": signed}))


class Candidates(unittest.TestCase):
    def test_an_old_single_installer_candidate_is_refused_by_name(self):
        with tempfile.TemporaryDirectory() as folder:
            Path(folder, "candidate.json").write_text(json.dumps({"channel": "nightly", "installer": {"name": "setup.exe"}}))
            with self.assertRaisesRegex(pr.Refused, "old single-installer candidate"):
                pr.read_candidate(folder)

    def test_every_licence_file_ships_and_every_shipped_notice_exists(self):
        self.assertEqual(pr.notices_problems(), [])
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            copy_notice_sources(root)
            (root / "LICENSES" / "stray-LICENSE.txt").write_text("stray")
            (root / "LICENSES" / "Lucide-LICENSE.txt").unlink()
            self.assertEqual(pr.notices_problems(root=root), [
                "LICENSES/stray-LICENSE.txt is in no package's notices",
                "LICENSES/Lucide-LICENSE.txt is in a package's notices but missing",
            ])

    def test_each_platform_names_its_asset_and_listing_from_the_version(self):
        index = pr.load_index()
        self.assertEqual([pr.asset_name(index, platform, "1.4.3") for platform in index["platforms"]],
                         ["battleplan-1.4.3-x64-setup.exe", "battleplan_1.4.3_amd64.deb", "battleplan-1.4.3-x86_64.AppImage"])
        self.assertEqual(pr.channel_of("1.4.3"), "stable")
        self.assertEqual(pr.channel_of("1.4.4-nightly.20261202.7"), "nightly")


if __name__ == "__main__":
    unittest.main()
