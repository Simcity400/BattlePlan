"""Minimal amd64 filesystems for the installed Linux package checks."""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import lzma
from pathlib import Path
import subprocess
import tempfile
import tomllib

UBUNTU = "https://archive.ubuntu.com/ubuntu/"
DEBIAN = "https://deb.debian.org/debian/"
STEAM = ("https://repo.steampowered.com/steamrt4/images/4.0.20261110.268882/"
         "com.valvesoftware.SteamRuntime.Platform-amd64,i386-steamrt4-runtime.tar.gz")
STEAM_SHA256 = "e3651dace480b50bc6bb5398edc6a9ae50b513b49e5232ab431278aa850a3884"
LIBRARIES = """
libc6 libgcc-s1 libstdc++6 libasound2 libx11-6 libxcb1 libxau6 libxdmcp6 libbsd0 libmd0 libxext6
libxkbcommon0 libxrandr2 libxrender1 libxcursor1 libxfixes3 libxi6 libxss1 libxkbcommon-x11-0 libxcb-xkb1
libx11-xcb1 libxkbfile1 libxinerama1 libvulkan1 libwayland-client0 libwayland-cursor0 libffi8 libdbus-1-3
libsystemd0 liblz4-1 liblzma5 libzstd1 libgcrypt20 libgpg-error0 libcap2 zlib1g libxcb-dri3-0 libxcb-present0
libxcb-randr0 libxcb-shm0 libxcb-sync1 libxcb-xfixes0 libxshmfence1 libdrm2 libelf1 libtinfo6 libxml2 libedit2
libatomic1 libexpat1
""".split()
GRAPHICS = ["mesa-vulkan-drivers", "libllvm15"]


def fetch(url, target, sha256=None):
    subprocess.run(["curl", "-fsSL", "--retry", "3", "-o", target, url], check=True)
    if sha256:
        with target.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != sha256:
                raise ValueError(f"{url} failed SHA-256 verification")
    return target


def packages(folder, suite, names):
    archive = DEBIAN if suite == "bookworm" else UBUNTU
    keyring = "debian" if suite == "bookworm" else "ubuntu"
    out = folder / suite
    out.mkdir()
    dist = f"{archive}dists/{suite}/"
    release = fetch(dist + "InRelease", out / "InRelease")
    # Debian signs the same index with several releases' keys. The build host may know
    # only the Bookworm key. Require a validated signature from the archive keyring.
    signed = subprocess.run(["gpgv", "--status-fd", "1", "--keyring",
                             f"/usr/share/keyrings/{keyring}-archive-keyring.gpg", release],
                            text=True, stdout=subprocess.PIPE)
    if not any(line.startswith("[GNUPG:] VALIDSIG ") for line in signed.stdout.splitlines()):
        raise ValueError(f"{dist} has no valid archive signature")
    index = "main/binary-amd64/Packages.xz"
    digest = next(line.split()[0] for line in release.read_text().splitlines()
                  if line.endswith(" " + index) and len(line.split()[0]) == 64)
    entries = {}
    with lzma.open(fetch(dist + index, out / "Packages.xz", digest), "rt") as stream:
        for line in stream:
            if line.startswith("Package: "):
                name = line.split()[1]
                entries[name] = {}
            elif line.startswith(("SHA256: ", "Filename: ")):
                key, value = line.strip().split(": ", 1)
                entries[name][key] = value

    def download(name):
        row = entries[name]
        return fetch(archive + row["Filename"], out / f"{name}.deb", row["SHA256"])

    with ThreadPoolExecutor() as pool:
        return dict(zip(names, pool.map(download, names), strict=True))


def prepare(folder):
    oldest = {}
    for name, manifest in (("libc6", "glibc"), ("libgcc-s1", "libgcc")):
        pin = tomllib.loads((Path(__file__).resolve().parents[1] / f"libs/{manifest}.toml").read_text())
        oldest[name] = fetch(pin["address"], folder / f"{name}.deb", pin["sha256"])
    jammy = packages(folder, "jammy", [*LIBRARIES, "libicu70"])
    jammy.update(packages(folder, "jammy-updates", GRAPHICS))
    bookworm = packages(folder, "bookworm", [*LIBRARIES, "libicu72", "libz3-4", *GRAPHICS])
    steam = fetch(STEAM, folder / "steam.tar.gz", STEAM_SHA256)
    yield from roots(folder, oldest, jammy, bookworm, steam)


def roots(folder, oldest, jammy, bookworm, steam):
    # Steam imports drivers from the provider. Use Debian's software driver and its
    # dependencies. The runtime supplies its own loader, libc, C++ runtime and Vulkan.
    for name, version, files in [
        ("impish", "2.34", {**jammy, **oldest}),
        ("jammy", "2.35", jammy),
        ("bookworm", "2.36", bookworm),
        ("steamrt4", "2.41", bookworm),
    ]:
        with tempfile.TemporaryDirectory(dir=folder) as work:
            root = Path(work) / name
            root.mkdir()
            if name == "steamrt4":
                (root / "usr").mkdir()
                subprocess.run(["tar", "-xzf", steam, "-C", root / "usr", "--strip-components=1",
                                "files/lib", "files/lib64"], check=True)
                for lib in ("lib", "lib64"):
                    (root / lib).symlink_to(f"usr/{lib}")
            for package, file in files.items():
                if name == "steamrt4" and package not in (*GRAPHICS, "libz3-4", "libicu72", "libedit2"):
                    continue
                subprocess.run(["dpkg-deb", "-x", file, root], check=True)
            for path in ("dev", "proc", "tmp", "usr/bin", "var/lib/dpkg"):
                (root / path).mkdir(parents=True, exist_ok=True)
            (root / "BattlePlan.AppImage").touch()
            yield root, version
