"""Build, gather and check BattlePlan's three release packages (Python 3.11+).

    pack      --platform windows-x86_64|linux-deb-amd64|linux-appimage-x86_64 --version V
              --profile release|release-lto --feed URL|none --out NEW --dxc-archive FILE [platform inputs]
    aggregate --channel C --version V --commit SHA --feed URL|none --out NEW [--allow-fixtures] PACKAGE_DIR...
    verify    --candidate DIR --out NEW [--signed FILE...] [--seven-zip 7z]

tools/shipped.json indexes the packages: each platform's approved manifest, its asset and listing
names, the feed that offers it, the platforms each channel requires, the bytes the Linux packages
must share, and the retired licence files no package ships. `pack` validates its arguments,
delegates to the platform's packer (tools/release_pack_windows.py, release_pack_deb.py,
release_pack_appimage.py) and writes `package.json` beside the asset: its platform, version,
commit, profile, feed, and the asset's and listing's names, sizes and SHA-256. `aggregate` takes one
package folder per required platform, refuses any that is missing, extra, of another version,
commit, profile or feed, or whose asset or listing departs from its record or approved manifest,
checks the bytes the Linux packages share, and writes the candidate: the assets, their listings
and `candidate.json` (schema 2). `verify` checks a candidate again, opening the Windows setup (or
its Authenticode-signed copy) and comparing every installed file with its listing; the Linux
packages, which signing leaves alone, are compared by hash with the listings their packing job
read back. Nothing is downloaded, installed, signed or published, and every missing input fails by
name.
"""
import argparse
import datetime
import hashlib
import json
import os
import re
import shutil
import sys
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
ROOT = TOOLS.parent
sys.path.insert(0, str(TOOLS))
import release_linux as rl
import release_pack_windows as rpw

INDEX = TOOLS / "shipped.json"
PUBLIC_KEY = ROOT / "crates" / "app-update" / "updater.pub"
SEMVER = re.compile(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z.]+))?")
CHANNELS = ("stable", "nightly", "preview")
PROFILES = ("release", "release-lto")
CANDIDATE_SCHEMA = 2
PACKAGE_SCHEMA = 1


class Refused(Exception):
    """A named reason a package or candidate is not taken."""


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as file:
        for block in iter(lambda: file.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def load_index(path=INDEX):
    index = json.loads(Path(path).read_text(encoding="utf-8"))
    if index.get("schema") != 2:
        raise Refused(f"{path} is not the schema 2 package index.")
    return index


def channel_of(version):
    """The channel a version belongs to: stable has no prerelease; the others name theirs first."""
    match = SEMVER.fullmatch(version or "")
    if not match:
        raise Refused(f"{version!r} is not a release version (MAJOR.MINOR.PATCH[-PRERELEASE]).")
    pre = match.group(4)
    if pre is None:
        return "stable"
    channel = pre.split(".", 1)[0]
    if channel not in ("nightly", "preview"):
        raise Refused(f"{version} names no channel: a prerelease starts with nightly. or preview.")
    return channel


def asset_name(index, platform, version):
    spec = index["platforms"][platform]
    debian = rl.debian_version(version) if "{debian_version}" in spec["asset"] else None
    return spec["asset"].format(version=version, debian_version=debian)


def listing_name(index, platform, version):
    return index["platforms"][platform]["listing"].format(asset=asset_name(index, platform, version))


def fresh(out):
    out = Path(out)
    if out.exists() and any(out.iterdir()):
        raise Refused(f"{out} is not empty; give a new folder.")
    out.mkdir(parents=True, exist_ok=True)
    return out


def file_record(path):
    return {"name": Path(path).name, "size": Path(path).stat().st_size, "sha256": sha256(path)}


def pack(args, root=ROOT, index=None):
    """One platform's package built into args.out, and its package.json record."""
    index = index or load_index()
    if args.platform not in index["platforms"]:
        raise Refused(f"{args.platform} is not one of {', '.join(index['platforms'])}.")
    channel = channel_of(args.version)
    if args.profile not in PROFILES:
        raise Refused(f"--profile must be one of {', '.join(PROFILES)}, not {args.profile}.")
    feed = None if args.feed == "none" else args.feed
    if feed is not None and not feed.startswith("https://"):
        raise Refused(f"The feed {args.feed} is not HTTPS; give an HTTPS releases URL or none.")
    if channel == "preview" and feed is not None:
        raise Refused("A preview has no feed; pass --feed none.")
    if args.dxc_archive is None or not Path(args.dxc_archive).is_file():
        raise Refused(f"--dxc-archive {args.dxc_archive} does not exist; pass the local pinned shader compiler archive.")
    if (args.commit is None) != (args.source_date is None):
        raise Refused("--commit and --source-date go together: the commit and its time in seconds since 1970.")
    if args.platform != "windows-x86_64" and (args.app is None or not Path(args.app).is_file()):
        raise Refused(f"--app {args.app} does not exist; pass the release battleplan executable for x86_64-unknown-linux-gnu.")
    if args.platform == "linux-deb-amd64" and not (args.maintainer and args.homepage):
        raise Refused("The Debian package needs --maintainer \"NAME <EMAIL>\" and --homepage URL.")
    if args.platform == "linux-appimage-x86_64" and args.runtime is None:
        raise Refused("The AppImage needs --runtime, a local copy of the pinned Type 2 runtime.")
    commit, source_date = (args.commit, args.source_date) if args.commit else rl.source_commit(root)
    out = fresh(args.out)
    if args.platform == "windows-x86_64":
        if feed is not None:
            os.environ["BATTLEPLAN_RELEASES"] = feed
        else:
            os.environ.pop("BATTLEPLAN_RELEASES", None)
        try:
            manifest = rpw.pack_windows(
                version=args.version, out_dir=out, channel=channel, profile=args.profile,
                dxc_archive=Path(args.dxc_archive), makensis=args.makensis, seven_zip=args.seven_zip,
                prebuilt_dir=args.prebuilt_dir, build_cargo=args.build_cargo,
                allow_unpinned_fixtures=args.allow_unpinned_fixtures, root=root)
        except rpw.PackError as error:
            raise Refused(f"The Windows package was not built: {error}") from None
        if not manifest["installer"]:
            raise Refused("The Windows packer staged without building the setup.")
        asset, listing = out / manifest["installer"]["filename"], out / "windows-package-manifest.json"
        fixture = bool(manifest.get("fixture_mode"))
    else:
        common = dict(version=args.version, app=Path(args.app), dxc_archive=Path(args.dxc_archive), dxc_library=None,
                      out=out, commit=commit, source_date=source_date)
        try:
            if args.platform == "linux-deb-amd64":
                import release_pack_deb
                asset, listing = release_pack_deb.pack(argparse.Namespace(
                    **common, maintainer=args.maintainer, homepage=args.homepage, depends=args.depends,
                    manifest=root / index["platforms"][args.platform]["manifest"]))
            else:
                import release_pack_appimage
                asset, listing = release_pack_appimage.pack(argparse.Namespace(
                    **common, runtime=Path(args.runtime), mksquashfs=args.mksquashfs or "mksquashfs",
                    manifest=root / index["platforms"][args.platform]["manifest"]))
        except rl.PackError as error:
            raise Refused(f"The {args.platform} package was not built: {error}") from None
        fixture = False
    expected = asset_name(index, args.platform, args.version)
    if Path(asset).name != expected or Path(listing).name != listing_name(index, args.platform, args.version):
        raise Refused(f"The {args.platform} packer wrote {Path(asset).name} and {Path(listing).name}, not {expected} and its listing.")
    record = {
        "schema": PACKAGE_SCHEMA, "platform": args.platform, "version": args.version, "channel": channel,
        "profile": args.profile, "commit": commit, "feed": feed, "fixture": fixture,
        "asset": file_record(asset), "listing": file_record(listing),
    }
    (out / "package.json").write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8", newline="\n")
    return record


def listing_problems(index, platform, version, listing_path, asset_digest, root=ROOT, allow_fixtures=False):
    """How a package's listing departs from its approved manifest, its version or its asset."""
    spec_path = root / index["platforms"][platform]["manifest"]
    if platform == "windows-x86_64":
        import release_smoke_windows
        manifest = json.loads(Path(listing_path).read_text(encoding="utf-8"))
        problems = release_smoke_windows.validate_manifest_against_spec(manifest, rpw.load_shipped_spec(spec_path))
        if manifest.get("version") != version:
            problems.append(f"its listing is for version {manifest.get('version')}, not {version}")
        installer = manifest.get("installer") or {}
        if installer.get("sha256") != asset_digest:
            problems.append("its listing records another setup than the asset")
        if manifest.get("fixture_mode") and not allow_fixtures:
            problems.append("it was packed from unpinned fixture inputs")
        return problems
    document, entries = rl.read_inventory(listing_path)
    problems = rl.approval_problems(rl.load_manifest(spec_path), entries)
    if document.get("version") != version:
        problems.append(f"its listing is for version {document.get('version')}, not {version}")
    form = document.get("deb") or document.get("appimage") or {}
    if form.get("sha256") != asset_digest:
        problems.append("its listing records another package than the asset")
    return problems


def entry_digests(listing_path):
    _, entries = rl.read_inventory(listing_path)
    return {entry.path: (entry.type, entry.size, entry.sha256, entry.target) for entry in entries}


def shared_problems(index, listings):
    """The Linux packages carry the same executable, compiler and icon bytes."""
    problems = []
    for rule in index["shared"]:
        seen = {}
        for platform, path in rule["entries"].items():
            if platform not in listings:
                continue
            found = entry_digests(listings[platform]).get(path)
            if found is None:
                problems.append(f"{platform} has no {path}, {rule['what']}")
            else:
                seen[platform] = found
        if len(set(seen.values())) > 1:
            problems.append(f"{rule['what']} differs between {' and '.join(sorted(seen))}")
    return problems


def notice_files(index=None, root=ROOT):
    """The repository paths of every file a package's notices ship."""
    index = index or load_index()
    windows = rpw.load_shipped_spec(root / index["platforms"]["windows-x86_64"]["manifest"])
    linux = json.loads((root / index["notices"]["linux"]).read_text(encoding="utf-8"))
    return {Path(name).as_posix() for spec in (windows, linux)
            for component in spec.get("notices", spec)["components"] for name in component["files"]}


def notices_problems(index=None, root=ROOT):
    """Every licence file in LICENSES/ is shipped by a package's notices or named as retired, and
    every retired one still exists and ships nowhere."""
    index = index or load_index()
    shipped = notice_files(index, root)
    retired = set(index["notices"]["retired"])
    present = {f"LICENSES/{path.name}" for path in (root / "LICENSES").iterdir()} if (root / "LICENSES").is_dir() else set()
    problems = [f"{name} is in no package's notices and is not named retired in tools/shipped.json"
                for name in sorted(present - shipped - retired)]
    problems += [f"{name} is named retired but no longer exists; drop it from tools/shipped.json" for name in sorted(retired - present)]
    problems += [f"{name} is named retired but a package still ships it" for name in sorted(retired & shipped)]
    problems += [f"{name} is in a package's notices but missing" for name in sorted(shipped) if not (root / name).is_file()]
    return problems


def read_package(folder):
    path = Path(folder) / "package.json"
    if not path.is_file():
        raise Refused(f"{folder} holds no package.json; pack it with tools/package_release.py pack.")
    record = json.loads(path.read_text(encoding="utf-8"))
    if record.get("schema") != PACKAGE_SCHEMA:
        raise Refused(f"{path} is not a schema {PACKAGE_SCHEMA} package record.")
    return record


def aggregate(args, root=ROOT, index=None):
    """The candidate: exactly the channel's packages, of one version, commit, profile and feed."""
    index = index or load_index()
    if args.channel not in CHANNELS:
        raise Refused(f"{args.channel} is not one of {', '.join(CHANNELS)}.")
    if channel_of(args.version) != args.channel:
        raise Refused(f"{args.version} is not a {args.channel} version.")
    feed = None if args.feed == "none" else args.feed
    packages = {}
    for folder in args.packages:
        record = read_package(folder)
        if record["platform"] in packages:
            raise Refused(f"Two packages are for {record['platform']}.")
        packages[record["platform"]] = (Path(folder), record)
    required = index["channels"][args.channel]
    problems = [f"no {platform} package" for platform in required if platform not in packages]
    problems += [f"{platform} is not a {args.channel} package" for platform in packages if platform not in required]
    profiles = {record["profile"] for _, record in packages.values()}
    if len(profiles) > 1:
        problems.append(f"the packages were built with different profiles: {', '.join(sorted(profiles))}")
    listings = {}
    fixture = False
    for platform, (folder, record) in sorted(packages.items()):
        named = f"{platform} ({folder.name})"
        for field, want in (("version", args.version), ("commit", args.commit), ("feed", feed), ("channel", args.channel)):
            if record.get(field) != want:
                problems.append(f"{named} has {field} {record.get(field)}, not {want}")
        if record["asset"]["name"] != asset_name(index, platform, args.version):
            problems.append(f"{named}'s asset is {record['asset']['name']}, not {asset_name(index, platform, args.version)}")
            continue
        for part in ("asset", "listing"):
            path = folder / record[part]["name"]
            if not path.is_file():
                problems.append(f"{named} has no {record[part]['name']}")
            elif file_record(path) != record[part]:
                problems.append(f"{named}'s {record[part]['name']} is not the file its package.json records")
        if any(problem.startswith(named) for problem in problems):
            continue
        problems += [f"{named}: {problem}" for problem in listing_problems(
            index, platform, args.version, folder / record["listing"]["name"], record["asset"]["sha256"], root, args.allow_fixtures)]
        fixture = fixture or record.get("fixture", False)
        if platform != "windows-x86_64":
            listings[platform] = folder / record["listing"]["name"]
    problems += shared_problems(index, listings)
    problems += notices_problems(index, root)
    if problems:
        raise Refused("The packages do not make a candidate:\n" + "\n".join(f"- {problem}" for problem in problems))
    out = fresh(args.out)
    candidate = {
        "schema": CANDIDATE_SCHEMA, "channel": args.channel, "version": args.version, "commit": args.commit,
        "feed": feed, "profile": profiles.pop(), "fixture": fixture,
        "built": datetime.datetime.now(datetime.UTC).replace(microsecond=0).isoformat(),
        "run": os.environ.get("GITHUB_RUN_ID"),
        "updater_key": PUBLIC_KEY.read_text(encoding="utf-8"),
        "packages": {},
    }
    for platform in required:
        folder, record = packages[platform]
        for part in ("asset", "listing"):
            shutil.copy2(folder / record[part]["name"], out / record[part]["name"])
        candidate["packages"][platform] = {"asset": record["asset"], "listing": record["listing"]}
    (out / "candidate.json").write_text(json.dumps(candidate, indent=2) + "\n", encoding="utf-8", newline="\n")
    return candidate


def read_candidate(folder):
    """A schema 2 candidate; an older single-installer candidate is refused by name."""
    path = Path(folder) / "candidate.json"
    if not path.is_file():
        raise Refused(f"{folder} holds no candidate.json.")
    candidate = json.loads(path.read_text(encoding="utf-8"))
    if candidate.get("schema") != CANDIDATE_SCHEMA:
        if "installer" in candidate:
            raise Refused(f"{path} is an old single-installer candidate, which carries no Linux packages; "
                          "build a new candidate of its commit.")
        raise Refused(f"{path} is not a schema {CANDIDATE_SCHEMA} candidate.")
    return candidate


def candidate_problems(folder, candidate, index=None, root=ROOT, signed=None, allow_fixtures=False):
    """How a candidate's packages depart from its record, their listings or each other. A signed
    copy stands in for a package's asset and is not held to the unsigned asset's hash."""
    index = index or load_index()
    folder, signed = Path(folder), signed or {}
    required = index["channels"][candidate["channel"]]
    problems = [f"no {platform} package" for platform in required if platform not in candidate["packages"]]
    listings = {}
    for platform, record in candidate["packages"].items():
        if platform not in required:
            problems.append(f"{platform} is not a {candidate['channel']} package")
            continue
        listing = folder / record["listing"]["name"]
        asset = folder / record["asset"]["name"]
        if record["asset"]["name"] != asset_name(index, platform, candidate["version"]):
            problems.append(f"{platform}'s asset is {record['asset']['name']}, not {asset_name(index, platform, candidate['version'])}")
            continue
        if not listing.is_file() or file_record(listing) != record["listing"]:
            problems.append(f"{platform}'s listing {record['listing']['name']} is missing or not the one the candidate records")
            continue
        if platform not in signed and (not asset.is_file() or file_record(asset) != record["asset"]):
            problems.append(f"{record['asset']['name']} is missing or not the file the candidate records")
            continue
        problems += [f"{platform}: {problem}" for problem in listing_problems(
            index, platform, candidate["version"], listing, record["asset"]["sha256"], root, allow_fixtures)]
        if platform != "windows-x86_64":
            listings[platform] = listing
    return problems + shared_problems(index, listings)


def verify(candidate_dir, out, signed=None, seven_zip=None, index=None, root=ROOT, allow_fixtures=False):
    """The candidate checked again, its Windows setup (or that setup's signed copy) opened and
    every installed file compared with its listing; the Windows smoke report."""
    import release_smoke_windows
    index = index or load_index()
    candidate = read_candidate(candidate_dir)
    signed = {platform: Path(path) for platform, path in (signed or {}).items()}
    problems = candidate_problems(candidate_dir, candidate, index, root, signed, allow_fixtures or candidate.get("fixture", False))
    if problems:
        raise Refused("The candidate does not hold together:\n" + "\n".join(f"- {problem}" for problem in problems))
    out = fresh(out)
    record = candidate["packages"]["windows-x86_64"]
    listing = json.loads((Path(candidate_dir) / record["listing"]["name"]).read_text(encoding="utf-8"))
    setup = signed.get("windows-x86_64", Path(candidate_dir) / record["asset"]["name"])
    if "windows-x86_64" in signed:
        listing["installer"] = {**listing["installer"], "size": setup.stat().st_size, "sha256": sha256(setup)}
    checked = out / "windows-listing.json"
    checked.write_text(json.dumps(listing, indent=2) + "\n", encoding="utf-8")
    try:
        return release_smoke_windows.smoke_windows(
            manifest_path=checked, out_dir=out / "windows", installer=setup, spec_path=root / index["platforms"]["windows-x86_64"]["manifest"],
            seven_zip=Path(seven_zip) if seven_zip else None)
    except release_smoke_windows.SmokeError as error:
        raise Refused(f"{setup.name}: {error}") from None


def absolute(value):
    return Path(os.path.abspath(value)) if value else None


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("pack")
    command.add_argument("--platform", required=True)
    command.add_argument("--version", required=True)
    command.add_argument("--profile", required=True)
    command.add_argument("--feed", required=True, help="the HTTPS releases URL the apps read updates from, or none")
    command.add_argument("--out", required=True, type=absolute)
    command.add_argument("--dxc-archive", type=absolute)
    command.add_argument("--commit")
    command.add_argument("--source-date", type=int)
    command.add_argument("--prebuilt-dir", type=absolute)
    command.add_argument("--build-cargo", action="store_true")
    command.add_argument("--makensis", type=absolute)
    command.add_argument("--seven-zip", type=absolute)
    command.add_argument("--allow-unpinned-fixtures", action="store_true")
    command.add_argument("--app", type=absolute)
    command.add_argument("--maintainer")
    command.add_argument("--homepage")
    command.add_argument("--depends")
    command.add_argument("--runtime", type=absolute)
    command.add_argument("--mksquashfs")
    command = commands.add_parser("aggregate")
    command.add_argument("--channel", required=True)
    command.add_argument("--version", required=True)
    command.add_argument("--commit", required=True)
    command.add_argument("--feed", required=True)
    command.add_argument("--out", required=True, type=absolute)
    command.add_argument("--allow-fixtures", action="store_true")
    command.add_argument("packages", nargs="+", type=absolute)
    command = commands.add_parser("verify")
    command.add_argument("--candidate", required=True, type=absolute)
    command.add_argument("--out", required=True, type=absolute)
    command.add_argument("--signed", nargs="*", default=[], type=absolute, help="the signed Windows setup")
    command.add_argument("--seven-zip", type=absolute)
    args = parser.parse_args(argv)
    try:
        if args.command == "pack":
            record = pack(args)
            print(f"{record['platform']} {record['version']}: {record['asset']['name']}, "
                  f"{record['asset']['size']:,} bytes, SHA-256 {record['asset']['sha256']}.")
        elif args.command == "aggregate":
            candidate = aggregate(args)
            print(f"Candidate {candidate['version']} of {candidate['commit'][:12]}: "
                  + ", ".join(record["asset"]["name"] for record in candidate["packages"].values()) + ".")
        else:
            signed = {"windows-x86_64": path for path in args.signed}
            if len(args.signed) > 1:
                raise Refused("Only the Windows setup is changed by signing; pass it once.")
            verify(args.candidate, args.out, signed, args.seven_zip)
            print(f"Candidate in {args.candidate} verified.")
    except Refused as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
