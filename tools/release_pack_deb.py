"""Build the Linux amd64 Debian package of BattlePlan and check it against its manifest.

usage: python tools/release_pack_deb.py --version SEMVER --app ELF --prebuilt-dir DIR (--dxc-archive TAR | --dxc-library SO)
           --maintainer "NAME <EMAIL>" --homepage URL --out NEW_DIR
           [--depends TEXT] [--commit SHA --source-date EPOCH] [--manifest JSON]

Places exactly the approved entries of packaging/linux/deb/shipped.json and writes
`battleplan_<debian-version>_amd64.deb` with its inventory, `<deb>.inventory.json`, into a new
folder. The package is written directly (an ar archive of `debian-binary`, `control.tar.xz` and
`data.tar.xz`, every member owned by root and dated at the source commit), so the same inputs
give the same bytes on any host. The runtime libraries the packaged ELF files link against
come from `dpkg-shlibdeps` on an Ubuntu 24.04 host unless `--depends` gives them; the
libraries the program loads at run time are the manifest's `depends`. The finished package is
then read back by tools/release_smoke_deb.py and refused by name if anything differs.
"""
import argparse
import hashlib
import io
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_linux as rl
from linux_package import merged_depends
import release_smoke_deb

MANIFEST = rl.PACKAGING / "deb" / "shipped.json"
DESCRIPTION = (
    " BattlePlan opens .battleplan campaign recordings and replays them on a map,\n"
    " with charts, tables and a timeline that share one playback clock.\n"
)


def sources(manifest, inputs):
    """Each approved entry with the file that holds its bytes (None for a symlink)."""
    placed = []
    for spec in manifest["entries"]:
        if spec["type"] == "symlink":
            placed.append((rl.link_entry(spec["path"], spec["target"]), None))
            continue
        source = inputs.get(spec["from"])
        if source is None:
            raise rl.PackError(f"{spec['path']} ({spec['id']}) needs input {spec['from']!r}, which this pack has no rule for")
        origin = rl.input_origin(spec["from"])
        placed.append((rl.file_entry(spec["path"], source, spec["mode"], origin), source))
    return placed


def installed_kib(entries, directories):
    return sum((entry.size + 1023) // 1024 if entry.type == "file" else 1 for entry in entries) + len(directories)


def directories_of(entries):
    found = {"."}
    for entry in entries:
        parts = entry.path.split("/")[:-1]
        found.update("/".join(parts[:index]) for index in range(1, len(parts) + 1))
    return sorted(found)


def control(manifest, version, depends, size, maintainer, homepage):
    fields = [
        ("Package", manifest["package"]),
        ("Version", rl.debian_version(version)),
        ("Architecture", manifest["architecture"]),
        ("Maintainer", maintainer),
        ("Installed-Size", str(size)),
        ("Depends", depends),
        ("Recommends", ", ".join(manifest["recommends"])),
        ("Suggests", ", ".join(manifest["suggests"])),
        ("Section", manifest["section"]),
        ("Priority", manifest["priority"]),
        ("Homepage", homepage),
    ]
    for name, value in fields:
        if not value or "\n" in value:
            raise rl.PackError(f"control field {name} must be one non-empty line, not {value!r}")
    return ("".join(f"{name}: {value}\n" for name, value in fields) + f"Description: {rl.SUMMARY}\n" + DESCRIPTION).encode()


def md5sums(placed):
    lines = []
    for entry, source in sorted(placed, key=lambda item: item[0].path):
        if entry.type == "file":
            digest = hashlib.md5()
            with open(source, "rb") as file:
                for chunk in iter(lambda: file.read(rl.CHUNK), b""):
                    digest.update(chunk)
            lines.append(f"{digest.hexdigest()}  {entry.path}\n")
    return "".join(lines).encode()


def shlibdeps(elfs):
    """The `shlibs:Depends` that `dpkg-shlibdeps` finds for the given ELF files. The package's own libraries belong to no
    Debian package, which it lets pass because their names carry no version; any other library without one ends it by name.
    `--ignore-missing-info` would leave such a library out of the dependencies without a word."""
    if shutil.which("dpkg-shlibdeps") is None:
        raise rl.PackError("dpkg-shlibdeps (package dpkg-dev) is not installed; run on Ubuntu 24.04 with it, or give --depends")
    with tempfile.TemporaryDirectory() as folder:
        (Path(folder) / "debian").mkdir()
        (Path(folder) / "debian" / "control").write_text("Source: battleplan\n\nPackage: battleplan\nArchitecture: amd64\n")
        own = sorted({str(Path(elf).resolve().parent) for elf in elfs})
        found = subprocess.run(["dpkg-shlibdeps", "-O", *[f"-l{path}" for path in own], *[f"-e{elf}" for elf in elfs]],
                               cwd=folder, capture_output=True, text=True)
    if found.returncode != 0:
        raise rl.PackError(f"dpkg-shlibdeps failed: {found.stderr.strip()}")
    for line in found.stdout.splitlines():
        if line.startswith("shlibs:Depends="):
            return line.split("=", 1)[1]
    raise rl.PackError(f"dpkg-shlibdeps named no dependencies: {found.stdout.strip()}")


def tar_info(name, kind, mode, epoch, size=0, target=""):
    info = tarfile.TarInfo(name)
    info.type, info.mode, info.mtime, info.size = kind, int(mode, 8), epoch, size
    info.uid = info.gid = 0
    info.uname = info.gname = "root"
    info.linkname = target
    return info


XZ_BLOCK_SIZE = 16 * 1024 * 1024


def _write_tar_entries(tar, rows, epoch):
    for name, kind, mode, data, target in sorted(rows, key=lambda row: row[0]):
        if kind == "dir":
            tar.addfile(tar_info(name, tarfile.DIRTYPE, mode, epoch))
        elif target is not None:
            tar.addfile(tar_info(name, tarfile.SYMTYPE, mode, epoch, target=target))
        elif isinstance(data, bytes):
            tar.addfile(tar_info(name, tarfile.REGTYPE, mode, epoch, size=len(data)), io.BytesIO(data))
        else:
            with open(data, "rb") as file:
                tar.addfile(tar_info(name, tarfile.REGTYPE, mode, epoch, size=Path(data).stat().st_size), file)


def write_tar(path, directories, members, epoch):
    """An xz tar of `./`-rooted entries in path order. `members` are (name, mode, bytes or source
    path, symlink target). Uses multi-threaded `xz` with a fixed block size when available so the
    output stays deterministic across thread counts while compressing large binaries in seconds."""
    rows = [(f"./{directory}" if directory != "." else ".", "dir", "0755", None, None) for directory in directories]
    rows += [(f"./{name}", "member", mode, data, target) for name, mode, data, target in members]
    xz = shutil.which("xz")
    if xz is not None:
        with open(path, "wb") as out:
            proc = subprocess.Popen(
                [xz, "-T0", "-1", f"--block-size={XZ_BLOCK_SIZE}", "-c"],
                stdin=subprocess.PIPE, stdout=out, stderr=subprocess.PIPE,
            )
            try:
                with tarfile.open(fileobj=proc.stdin, mode="w|", format=tarfile.GNU_FORMAT) as tar:
                    _write_tar_entries(tar, rows, epoch)
            finally:
                if proc.stdin is not None:
                    proc.stdin.close()
                stderr = proc.stderr.read().decode("utf-8", "replace") if proc.stderr is not None else ""
                if proc.stderr is not None:
                    proc.stderr.close()
                code = proc.wait()
        if code != 0:
            raise rl.PackError(f"xz failed compressing {Path(path).name} (exit {code}): {stderr.strip()}")
        return
    with tarfile.open(path, "w:xz", format=tarfile.GNU_FORMAT, preset=1) as tar:
        _write_tar_entries(tar, rows, epoch)


def write_ar(path, members, epoch):
    """A Debian ar archive of (name, source path) members, owned by root, dated `epoch`."""
    with open(path, "wb") as out:
        out.write(b"!<arch>\n")
        for name, source in members:
            size = Path(source).stat().st_size
            out.write(f"{name:<16}{epoch:<12}{0:<6}{0:<6}{'100644':<8}{size:<10}`\n".encode())
            with open(source, "rb") as file:
                shutil.copyfileobj(file, out, rl.CHUNK)
            if size % 2:
                out.write(b"\n")


def write_deb(path, control_files, placed, epoch, work):
    entries = [entry for entry, _ in placed]
    data = Path(work) / "data.tar.xz"
    write_tar(data, directories_of(entries), [(entry.path, entry.mode, source, entry.target) for entry, source in placed], epoch)
    control_tar = Path(work) / "control.tar.xz"
    write_tar(control_tar, ["."], [(name, "0644", body, None) for name, body in control_files.items()], epoch)
    binary = Path(work) / "debian-binary"
    binary.write_bytes(b"2.0\n")
    write_ar(path, [("debian-binary", binary), ("control.tar.xz", control_tar), ("data.tar.xz", data)], epoch)


def pack(args):
    manifest = rl.load_manifest(args.manifest)
    rl.semver(args.version)
    native = rl.native_files(args.app)
    if (args.commit is None) != (args.source_date is None):
        raise rl.PackError("--commit and --source-date go together: the commit and its time in seconds since 1970")
    commit, epoch = (args.commit, args.source_date) if args.commit else rl.source_commit()
    out = rl.fresh_out(args.out)
    with rl.scratch(out) as work:
        dxc = rl.dxc_library(Path(work) / "libdxcompiler.so", args.dxc_archive, args.dxc_library)
        licence = rl.text_input(rl.ROOT / "LICENSE")
        inputs = {
            **rl.proton_files(args.prebuilt_dir),
            **native,
            "dxc": dxc,
            "icon": rl.PACKAGING / "battleplan.png",
            "desktop": rl.stage_generated(work, "battleplan.desktop", rl.desktop_entry("/usr/bin/battleplan")),
            "mime": rl.stage_generated(work, "battleplan.xml", rl.mime_package()),
            "copyright": rl.stage_generated(work, "copyright", rl.debian_copyright(licence, args.homepage)),
            "notices": rl.stage_generated(work, "THIRD-PARTY-NOTICES.txt", rl.notices(rl.notice_sections())),
            "changelog": rl.stage_generated(work, "changelog.gz", rl.changelog(args.version, commit, epoch, args.maintainer)),
        }
        placed = sources(manifest, inputs)
        entries = [entry for entry, _ in placed]
        problems = rl.approval_problems(manifest, entries)
        if problems:
            raise rl.PackError("the staged entries are not the approved ones:\n" + "\n".join(problems))
        linked = args.depends if args.depends is not None else shlibdeps([*native.values(), dxc])
        depends = merged_depends(linked, manifest["depends"])
        text = control(manifest, args.version, depends, installed_kib(entries, directories_of(entries)), args.maintainer, args.homepage)
        deb = out / f"{manifest['package']}_{rl.debian_version(args.version)}_{manifest['architecture']}.deb"
        write_deb(deb, {"control": text, "md5sums": md5sums(placed)}, placed, epoch, work)
    inventory = deb.with_name(deb.name + ".inventory.json")
    rl.write_inventory(inventory, manifest["package"], args.version, entries, {
        "format": "deb", "debian_version": rl.debian_version(args.version), "commit": commit, "source_date": epoch,
        "control": text.decode(), "deb": {"size": deb.stat().st_size, "sha256": rl.sha256_file(deb)},
    })
    problems = release_smoke_deb.check(deb, inventory, args.manifest)
    if problems:
        raise rl.PackError(f"{deb.name} does not match its inventory:\n" + "\n".join(problems))
    return deb, inventory


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--version", required=True)
    parser.add_argument("--app", required=True, type=Path, help=rl.APP_HELP)
    parser.add_argument("--prebuilt-dir", required=True, type=Path, help="Windows binaries from this build for Proton")
    parser.add_argument("--dxc-archive", type=Path, help="the pinned Linux DXC release archive")
    parser.add_argument("--dxc-library", type=Path, help="libdxcompiler.so already extracted from that archive")
    parser.add_argument("--maintainer", required=True)
    parser.add_argument("--homepage", required=True)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--depends", help="the linked runtime libraries, instead of running dpkg-shlibdeps")
    parser.add_argument("--commit")
    parser.add_argument("--source-date", type=int)
    parser.add_argument("--manifest", type=Path, default=MANIFEST)
    args = parser.parse_args(argv)
    try:
        deb, inventory = pack(args)
    except rl.PackError as error:
        print(f"release_pack_deb: {error}", file=sys.stderr)
        return 1
    print(f"{deb}\n{inventory}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
