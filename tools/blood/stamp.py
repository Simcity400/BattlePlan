"""What a release writes into the programs besides their code: the version, where updates come from, and what Windows shows.

    from stamp import facts, finish, written
    made = facts(os.environ)
    with written(made):          # pkg/shipped/made.blood holds them while the compiler reads it
        compile(...)
    finish(out, "battleplan", made)

tools/blood.py build does this for the programs of PROGRAMS, so nobody else names a version. On Linux `finish` changes nothing.
"""
from contextlib import contextmanager
from dataclasses import dataclass
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

from build_state import hold_lock
from check_support import workspace
from tickets import Refused

CODE = "pkg/shipped/made.blood"
CONSTANT = re.compile(r"(?m)^pub const MADE: update\.Made = .*$")
RELEASE = re.compile(r"\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?")
ADDRESS = re.compile(r"https://[0-9A-Za-z.:/_~-]+")
MIN_NATIVE = "0.1.1-nightly.20261202.0"
ASSETS = Path("packaging") / "windows" / "assets"
CHANNEL_ICONS = {"Alpha": "icon.ico", "Nightly": "nightly.ico", "Dev": "dev.ico"}
ICON, GROUP_ICON, VERSION, MANIFEST = 3, 14, 16, 24
ENGLISH, UNICODE = 0x0409, 0x04B0
WINDOW = 2
SECTION = "<8sIIIIIIHHI"
SETTINGS = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"""
# Windows' newer heap, for the app alone, as the Rust app asks for it. After the pages and some visits to the map of fixture8 the app held 50 to 170 MB
# less with it, in three pairs. A program that only opens recordings holds more with it (pkg/sys/heap), so no other one asks.
SEGMENT_HEAP = '      <heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>\n'


@dataclass(frozen=True)
class Made:
    """`shipped.MADE`: the version, the address of the releases (None for a build that gets no updates), and the first version
    with a native setup, below which an update is refused."""
    version: str
    releases: str | None
    min_native: str


@dataclass(frozen=True)
class Look:
    """What Windows shows of a program: its file, its own name, the name of what it belongs to, an icon for each channel or one
    for all, and whether it has a window and so no console."""
    file: str
    name: str
    product: str
    icons: dict | str | None
    has_window: bool
    has_newer_heap: bool = False


LOOKS = {
    "battleplan": Look("battleplan.exe", "BattlePlan", "BattlePlan", CHANNEL_ICONS, True, has_newer_heap=True),
    "cli": Look("battleplan-cli.exe", "BattlePlan CLI", "BattlePlan", CHANNEL_ICONS, False),
    "recorder": Look("battleplan-recorder.exe", "BattlePlan Recorder", "BattlePlan Recorder", "recorder.ico", True),
    "collector": Look("collector.dll", "BattlePlan Collector", "BattlePlan", None, False),
}


def facts(environ, root=ROOT):
    """The Made of this build: BATTLEPLAN_VERSION, BATTLEPLAN_RELEASES and BATTLEPLAN_MIN_NATIVE_WINDOWS_VERSION, as the release
    workflows set them today. What is not set: the last stable release, no releases, 0.1.1-nightly.20261202.0."""
    def said(name):
        return environ.get(name, "").strip() or None

    made = Made(said("BATTLEPLAN_VERSION") or last_stable(root), said("BATTLEPLAN_RELEASES"),
                said("BATTLEPLAN_MIN_NATIVE_WINDOWS_VERSION") or MIN_NATIVE)
    for version in (made.version, made.min_native):
        if not RELEASE.fullmatch(version):
            raise Refused(f"{version!r} is not a release version, like 1.2.3 or 1.2.4-nightly.20261202.7")
    if made.releases is not None and not ADDRESS.fullmatch(made.releases):
        raise Refused(f"{made.releases!r} is not an https address of releases")
    return made


def last_stable(root=ROOT):
    """The last stable release, raised by tools/release.py when it publishes one."""
    return (Path(root) / "version.txt").read_text(encoding="utf-8").strip()


def constant(made):
    releases = f'.Some("{made.releases}")' if made.releases else ".None"
    return f'pub const MADE: update.Made = update.Made {{ version: "{made.version}", releases: {releases}, min_native: "{made.min_native}" }}'


def in_git(root, path):
    """A file as Git has it. Where there is no Git, as in a copy of the sources on another computer, as it lies there."""
    try:
        shown = subprocess.run(["git", "-C", str(root), "show", f":{path.relative_to(root).as_posix()}"], capture_output=True)
    except FileNotFoundError:
        return path.read_bytes()
    return shown.stdout if shown.returncode == 0 else path.read_bytes()


@contextmanager
def alone(lock):
    """Lets one build of this checkout at a time write what all of them read."""
    is_told = False
    while (held := hold_lock(lock)) is None:
        if not is_told:
            print("Waiting for another build in this checkout, which has its own version written in.", file=sys.stderr, flush=True)
            is_told = True
        time.sleep(0.5)
    with held:
        yield


@contextmanager
def written(made, root=ROOT):
    """pkg/shipped/made.blood holds `made` inside the block and what Git has after it, also when the block fails."""
    root = Path(root)
    path = workspace(root) / CODE
    with alone(workspace(root) / "build" / "made.lock"):
        own = in_git(root, path)
        text, count = CONSTANT.subn(lambda _: constant(made), own.decode("utf-8"))
        if count != 1:
            raise Refused(f"{path} has no line for the version")
        try:
            path.write_bytes(text.encode("utf-8"))
            yield
        finally:
            path.write_bytes(own)


def channel_label(version):
    return "Nightly" if "-nightly." in version else "Alpha"


def padded(data, step):
    return data + bytes(-len(data) % step)


def version_block(key, kind, length, value=b"", children=()):
    """One block of a version resource: its size, the length of its value, its kind, its name, the value and the blocks below,
    each at a multiple of four."""
    body = padded(bytes(6) + (key + "\0").encode("utf-16-le"), 4) + value
    for child in children:
        body = padded(body, 4) + child
    return struct.pack("<HHH", len(body), length, kind) + body[6:]


def version_resource(version, look, channel):
    core = [int(number) for number in version.partition("+")[0].partition("-")[0].split(".")]
    major, minor, patch = core
    high, low = major << 16 | minor, patch << 16
    file_type = 2 if look.file.endswith(".dll") else 1  # VFT_DLL or VFT_APP
    fixed = struct.pack("<13I", 0xFEEF04BD, 0x10000, high, low, high, low, 0x3F, 2 if "-" in version else 0, 0x40004, file_type, 0, 0, 0)
    texts = {
        "CompanyName": "BattlePlan", "FileDescription": f"{look.name} ({channel})", "FileVersion": version, "InternalName": look.file,
        "LegalCopyright": "Copyright (c) BattlePlan contributors", "OriginalFilename": look.file,
        "ProductName": f"{look.product} ({channel})", "ProductVersion": version,
    }
    table = [version_block(key, 1, len(text) + 1, (text + "\0").encode("utf-16-le")) for key, text in texts.items()]
    return version_block("VS_VERSION_INFO", 0, len(fixed), fixed, [
        version_block("StringFileInfo", 1, 0, children=[version_block("040904b0", 1, 0, children=table)]),
        version_block("VarFileInfo", 1, 0, children=[version_block("Translation", 0, 4, struct.pack("<HH", ENGLISH, UNICODE))]),
    ])


def icon_resources(icon):
    """An .ico file as a program holds it: number 1 names the pictures, which are numbered from 1 as well."""
    reserved, kind, count = struct.unpack_from("<HHH", icon)
    if (reserved, kind) != (0, 1) or not count:
        raise Refused("the icon is not an .ico file")
    group, found = struct.pack("<HHH", 0, 1, count), {}
    for number in range(1, count + 1):
        size_and_colours, planes, depth, length, start = struct.unpack_from("<4sHHII", icon, 6 + 16 * (number - 1))
        if start + length > len(icon):
            raise Refused("the icon ends before its last picture")
        group += struct.pack("<4sHHIH", size_and_colours, max(planes, 1), depth, length, number)
        found[ICON, number] = icon[start:start + length]
    return {**found, (GROUP_ICON, 1): group}


def resource_tree(blocks, base):
    """The section `.rsrc` over `blocks`, which are named by kind and number: Windows' three levels of directories, kind, number
    and language, then where each block lies, then the blocks. `base` is where the section stands in memory."""
    kinds = {}
    for kind, number in sorted(blocks):
        kinds.setdefault(kind, []).append(number)

    def directory(count):
        return struct.pack("<IIHHHH", 0, 0, 0, 0, 0, count)

    numbers_at = 16 + 8 * len(kinds)
    languages_at = numbers_at + 16 * len(kinds) + 8 * len(blocks)
    places_at = languages_at + 24 * len(blocks)
    data_at = places_at + 16 * len(blocks)
    top, numbers, languages, places, data = directory(len(kinds)), b"", b"", b"", b""
    for kind, held in kinds.items():
        top += struct.pack("<II", kind, 1 << 31 | numbers_at + len(numbers))
        numbers += directory(len(held))
        for number in held:
            numbers += struct.pack("<II", number, 1 << 31 | languages_at + len(languages))
            languages += directory(1) + struct.pack("<II", ENGLISH, places_at + len(places))
            data = padded(data, 8)
            places += struct.pack("<IIII", base + data_at + len(data), len(blocks[kind, number]), 0, 0)
            data += blocks[kind, number]
    return top + numbers + languages + places + data


def aligned(value, step):
    return -(-value // step) * step


def relative_sources(data, start, length):
    """Keep the source file and line in HarfBuzz and Cargo diagnostics. Rust slices and
    linker-shared suffixes require every string and suffix to stay at its original offset."""
    end = start + length
    for encoding in ("utf-8", "utf-16-le"):
        width = len(".".encode(encoding))
        for slash in ("\\", "/"):
            drive = (":" + slash).encode(encoding)
            # Clang can append a backslash to a forward-slash include directory in __FILEW__.
            harfbuzz = "/pkg/glyph/native/harfbuzz/src".replace("/", slash)
            registry = "/.cargo/registry/src/index.crates.io-".replace("/", slash)
            for root in (harfbuzz + "/", harfbuzz + "\\", registry):
                marker = root.encode(encoding)
                cursor = start
                while (at := data.find(marker, cursor, end)) != -1:
                    cursor = at + len(marker)
                    first = data.rfind(drive, start, at) - width
                    stop = at + width
                    if first < start or (stop - first) % width:
                        continue
                    try:
                        prefix = data[first:stop].decode(encoding)
                    except UnicodeDecodeError:
                        continue
                    if re.fullmatch(r'[A-Za-z]:[\\/][^<>:"|?*\x00-\x1f]+[\\/]', prefix):
                        data[first:stop] = ("." + slash).rjust((stop - first) // width).encode(encoding)


def windows_image(data, blocks=None, has_window=False):
    """Remove native build roots. Only a new build replaces resources with `blocks`. `.rsrc` grows where it stands, and
    `.reloc`, the only section that may follow, moves behind it: nothing but the header says where that one is. The sections
    before them stay where they are, so no address in the code changes."""
    head = struct.unpack_from("<I", data, 0x3C)[0]
    optional = head + 24
    if data[head:head + 4] != b"PE\0\0" or struct.unpack_from("<H", data, optional)[0] != 0x20B:
        raise Refused("it is not a 64-bit Windows program")
    count, symbols, optional_size = (struct.unpack_from(form, data, head + at)[0] for form, at in (("<H", 6), ("<I", 12), ("<H", 20)))
    memory_step, file_step = struct.unpack_from("<II", data, optional + 32)
    table, relocations = optional + optional_size, optional + 112 + 8 * 5
    sections = [list(struct.unpack_from(SECTION, data, table + 40 * at)) for at in range(count)]
    names = [section[0].rstrip(b"\0") for section in sections]
    if b".rsrc" not in names or any(name != b".reloc" for name in names[names.index(b".rsrc") + 1:]):
        raise Refused(f"its sections are {b', '.join(names).decode('ascii', 'replace')}: .rsrc has to be there, with nothing but .reloc behind it")
    signed = struct.unpack_from("<I", data, optional + 112 + 8 * 4)[0]
    if signed and blocks is None:
        return data
    if struct.unpack_from("<I", data, optional + 108)[0] < 6 or symbols or signed:
        raise Refused("it has a table of symbols or is signed already")
    if sections[-1][3] + sections[-1][4] != len(data):
        raise Refused("it has data behind its sections")
    out = bytearray(data)
    for name, section in zip(names, sections):
        if name == b".rdata":
            relative_sources(out, section[4], section[3])
    if blocks is None:
        return out
    at = names.index(b".rsrc")
    own = sections[at]
    tree = resource_tree(blocks, own[2])
    raw = padded(tree, file_step)
    out[own[4]:] = raw
    initialized = struct.unpack_from("<I", data, optional + 8)[0] - own[3] + len(raw)
    own[1], own[3] = len(tree), len(raw)
    end = aligned(own[2] + own[1], memory_step)
    for section in sections[at + 1:]:
        size, address, length, start = section[1:5]
        if struct.unpack_from("<I", data, relocations)[0] == address:
            struct.pack_into("<I", out, relocations, end)
        section[2], section[4] = end, len(out)
        out += data[start:start + length]
        end = aligned(end + max(size, length), memory_step)
    for place, section in enumerate(sections):
        struct.pack_into(SECTION, out, table + 40 * place, *section)
    struct.pack_into("<I", out, optional + 8, initialized % (1 << 32))
    struct.pack_into("<I", out, optional + 56, end)
    struct.pack_into("<I", out, optional + 64, 0)
    if has_window:
        struct.pack_into("<H", out, optional + 68, WINDOW)
    struct.pack_into("<II", out, optional + 112 + 8 * 2, own[2], len(tree))
    return bytes(out)


def copy_finished(source, target):
    """Stage even programs built by an older checkout. Keep their own versions for the package checks."""
    data = source.read_bytes()
    try:
        target.write_bytes(windows_image(data) if data[:2] == b"MZ" else data)
    except (Refused, struct.error) as error:
        raise Refused(f"cannot stage {source}: {error}") from None


def manifest(look):
    end = "    </windowsSettings>"
    return SETTINGS.replace(end, SEGMENT_HEAP + end) if look.has_newer_heap else SETTINGS


def finish(program, name, made, dev=False, root=ROOT):
    """Gives a finished Windows program what Rust's build scripts give it, in place and without another tool: the channel's icon as
    number 1, name and version, the manifest (common controls 6, scale for each monitor, the segment heap for `battleplan` alone), and for `battleplan`
    and `recorder` no console window. The collector gets only its version resource. A second call changes nothing.

    The manifest keeps what Blood's own linker writes there: UTF-8 for texts of C, paths of any length, no question for more
    rights. A `dev` build has the icon and the name of one, so that nobody takes it for the installed app."""
    program, look = Path(program), LOOKS.get(name)
    data = program.read_bytes()
    if look is None or data[:2] != b"MZ":
        return
    channel = "Dev" if dev else channel_label(made.version)
    try:
        blocks = {(VERSION, 1): version_resource(made.version, look, channel)}
        if look.icons is not None:
            icon = look.icons if isinstance(look.icons, str) else look.icons[channel]
            path = Path(root) / ASSETS / icon
            # Sparse checkouts may leave the Windows assets in the index alone.
            blocks.update(icon_resources(path.read_bytes() if path.is_file() else in_git(Path(root), path)))
            blocks[MANIFEST, 1] = manifest(look).encode("utf-8")
        finished = windows_image(data, blocks, look.has_window)
    except (Refused, struct.error) as error:
        raise Refused(f"{program} can't get its icon and version: {error}") from None
    if finished != data:
        staged = program.with_name(f"{program.name}.{os.getpid()}.tmp")
        staged.write_bytes(finished)
        os.replace(staged, program)
