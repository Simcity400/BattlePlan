"""Run both installed Linux packages under Xvfb with a private root, PID namespace and network.

    xvfb-run -a -s "-screen 0 1440x900x24 -nolisten tcp -noreset" python tools/release_runtime.py FILE.deb FILE.AppImage

The host prepares the libraries before launching anything. Only the display's socket and authority
cross the boundary. Mesa supplies a software Vulkan device, including for Steam's graphics provider.
"""
import argparse
import ctypes as c
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time

from release_roots import prepare

LOADER = "/lib64/ld-linux-x86-64.so.2"


def isolated(root, sudo_bwrap):
    display = os.environ["DISPLAY"]
    number = re.fullmatch(r":(\d+)(?:\.0)?", display)[1]
    socket = f"/tmp/.X11-unix/X{number}"
    icd = next((root / "usr/share/vulkan/icd.d").glob("lvp_icd*.json"))
    manifest = "/" + str(icd.relative_to(root))
    env = {
        "HOME": "/tmp", "XDG_RUNTIME_DIR": "/tmp/run", "TMPDIR": "/tmp", "PATH": "/usr/bin:/bin",
        "LD_BIND_NOW": "1", "DISPLAY": display, "XAUTHORITY": "/tmp/auth", "SDL_VIDEO_DRIVER": "x11",
        "VK_ICD_FILENAMES": manifest, "VK_DRIVER_FILES": manifest, "APPIMAGE_EXTRACT_AND_RUN": "1",
    }
    launcher = ["bwrap"]
    if sudo_bwrap:
        launcher = ["sudo", "-n", "/usr/bin/bwrap", "--uid", str(os.getuid()), "--gid", str(os.getgid())]
    command = [
        *launcher, "--unshare-all", "--die-with-parent", "--clearenv", "--ro-bind", str(root), "/",
        "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--chdir", "/tmp",
        "--perms", "0700", "--dir", "/tmp/run", "--ro-bind", socket, socket,
        "--ro-bind-data", "0", "/tmp/auth",
    ]
    for key, value in env.items():
        command.extend(("--setenv", key, value))
    return command


def require(command, expected, exits=(0,)):
    with open(os.environ["XAUTHORITY"], "rb") as auth:
        done = subprocess.run(command, stdin=auth, timeout=60, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if done.returncode not in exits or expected not in done.stdout or "ERROR: ld.so:" in done.stdout:
        raise RuntimeError(f"{command[-2:]} exited {done.returncode}, expected {expected!r}\n{done.stdout}")
    print(f"{command[-2:]}: {expected}", flush=True)


class Display:
    """Observe X11 from outside the root and close the panel like a window manager."""

    def __init__(self):
        x = self.x = c.CDLL("libX11.so.6")
        for name in ("XOpenDisplay", "XGetImage"):
            getattr(x, name).restype = c.c_void_p
        self.display = c.c_void_p(x.XOpenDisplay(None))
        if not self.display:
            raise RuntimeError("Cannot open Xvfb")

    def drawn(self):
        windows = subprocess.check_output(["xwininfo", "-root", "-tree"], text=True)
        for match in re.finditer(r'(0x[\da-f]+) .*?"BattlePlan\.Recorder"\).*?\s(\d+)x(\d+)[+-]', windows):
            window, width, height = int(match[1], 16), int(match[2]), int(match[3])
            info = subprocess.check_output(["xwininfo", "-id", match[1]], text=True)
            if "Map State: IsViewable" not in info:
                continue
            image = c.c_void_p(self.x.XGetImage(self.display, window, 0, 0, width, height, c.c_ulong(-1), 2))
            if not image:
                continue
            try:
                colors = {self.x.XGetPixel(image, x, y) for y in range(0, height, 3) for x in range(0, width, 3)}
            finally:
                self.x.XDestroyImage(image)
            if len(colors) > 2:
                print(f"BattlePlan Recorder {width}x{height}, {len(colors)} colors", flush=True)
                return window
        return None

    def close(self, window):
        message = (c.c_long * 24)()
        message[0], message[3], message[4] = 33, self.display.value, window
        message[5] = self.x.XInternAtom(self.display, b"WM_PROTOCOLS", 0)
        message[6] = 32
        message[7] = self.x.XInternAtom(self.display, b"WM_DELETE_WINDOW", 0)
        self.x.XSendEvent(self.display, window, 0, 0, message)
        self.x.XFlush(self.display)


def panel(command):
    display = Display()
    with tempfile.TemporaryFile() as log, open(os.environ["XAUTHORITY"], "rb") as auth:
        child = subprocess.Popen([*command, "--recorder", "--data", "/tmp/profile"], stdin=auth, stdout=log, stderr=log)
        try:
            until = time.monotonic() + 60
            while child.poll() is None and time.monotonic() < until:
                window = display.drawn()
                if window:
                    display.close(window)
                    if child.wait(timeout=15) == 1:
                        return
                    break
                time.sleep(0.1)
            log.seek(0)
            raise RuntimeError(f"Recorder panel failed (exit {child.poll()})\n{log.read().decode(errors='replace')}")
        finally:
            if child.poll() is None:
                child.kill()
            child.wait()
            display.x.XCloseDisplay(display.display)


def exercise(root, version, deb, image, sudo_bwrap):
    base = isolated(root, sudo_bwrap)
    require([*base, LOADER, "--version"], f" {version}")
    application = [*base, "--ro-bind", str(image), "/BattlePlan.AppImage", "/BattlePlan.AppImage"]
    require([*application, "--dev-check-shader"], "BattlePlan compiled SPIR-V")
    panel(application)
    package = ["dpkg", "--force-not-root", "--root", str(root)]
    subprocess.run([*package, "--unpack", str(deb)], check=True)
    app = [*base, "/usr/bin/battleplan"]
    require([*app, "--dev-check-shader"], "BattlePlan compiled SPIR-V")
    require([*base, "/usr/bin/battleplan-cli", "dev", "--help"], "battleplan-cli dev:")
    lib = "/usr/lib/battleplan"
    require([*base, "--setenv", "LD_PRELOAD", f"{lib}/libbattleplan_collector.so:libasound.so.2",
             f"{lib}/battleplan-linux-recorder", "--help"], "Use battleplan-linux-recorder", (2,))
    panel(app)
    subprocess.run([*package, "--purge", "battleplan"], check=True)
    if any(os.path.lexists(root / path) for path in ("usr/bin/battleplan", "usr/bin/battleplan-cli", "usr/lib/battleplan")):
        raise RuntimeError("dpkg left a BattlePlan launcher or library behind")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("deb", type=Path)
    parser.add_argument("image", type=Path)
    parser.add_argument("--sudo-bwrap", action="store_true",
                        help="Have sudo create the namespaces on hosted runners and run the guest with the caller’s IDs")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir="/tmp" if args.sudo_bwrap else None) as folder:
        work = Path(folder)
        image = args.image.resolve()
        if args.sudo_bwrap:
            # Host root maps to the guest UID. It needs search access through both temporary
            # directories, and the runner's own directories may be private.
            work.chmod(0o711)
            image = work / "BattlePlan.AppImage"
            shutil.copyfile(args.image, image)
            image.chmod(0o755)
        for root, version in prepare(work):
            if args.sudo_bwrap:
                root.parent.chmod(0o711)
            print(f"Checking {root.name} on glibc {version}", flush=True)
            exercise(root, version, args.deb.resolve(), image, args.sudo_bwrap)


if __name__ == "__main__":
    main()
