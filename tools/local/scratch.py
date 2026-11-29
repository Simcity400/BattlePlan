"""The scratch folder local runs build, copy and run in: named by --scratch or BATTLEPLAN_DEV_SCRATCH, never inside
the repository or the user's BattlePlan data. Deleting it clears read-only and hidden attributes first, removes links
(junctions and symbolic links) without following them, and says what could not be removed."""

import os
import shutil
import stat
from pathlib import Path

SCRATCH_ENV = "BATTLEPLAN_DEV_SCRATCH"
FREE_FLOOR = 8 * 2 ** 30
ROOT = Path(__file__).resolve().parents[2]


def protected(env=None):
    """The repository and the user's data: BattlePlan's local data, the Paradox user folders (Documents and OneDrive's)
    and any game or user folder the environment names."""
    source = os.environ if env is None else env
    folders = [ROOT]
    if source.get("LOCALAPPDATA"):
        folders.append(Path(source["LOCALAPPDATA"]) / "BattlePlan")
    for home in ("USERPROFILE", "OneDrive"):
        if source.get(home):
            folders.append(Path(source[home]) / "Documents" / "Paradox Interactive")
    folders += [Path(source[name]) for name in ("BATTLEPLAN_GAME_DIR", "HOI4_GAME_DIR", "BATTLEPLAN_USER_DIR", "HOI4_USER_DIR")
                if source.get(name)]
    return [Path(os.path.abspath(folder)) for folder in folders]


def forms(path):
    """The path as written and with every junction and link on it resolved."""
    return {Path(os.path.abspath(path)), Path(os.path.realpath(path))}


def inside(path, folder):
    return any(one == other or other in one.parents for one in forms(path) for other in forms(folder))


def check(path, env=None):
    """The scratch path, or ValueError when it is a drive root, the user's home, or overlaps a protected folder either as
    written or through a junction or link on the way. Device and extended-length path spellings are refused."""
    if str(path).replace("/", "\\").startswith(("\\\\?\\", "\\\\.\\")):
        raise ValueError(f"{path}: give a plain drive path, not a device or extended-length one")
    path = Path(os.path.abspath(path))
    if any(form.parent == form for form in forms(path)):
        raise ValueError(f"{path} is a drive root, not a scratch folder")
    home = (os.environ if env is None else env).get("USERPROFILE")
    if home and forms(path) & forms(home):
        raise ValueError(f"{path} is the user's home folder, not a scratch folder")
    for folder in protected(env):
        if inside(path, folder) or inside(folder, path):
            raise ValueError(f"{path} overlaps {folder}, which scratch must stay out of")
    return path


def within(path, scratch_root):
    """A path strictly inside the scratch folder, resolved, or ValueError."""
    path = check(path)
    pairs = ((Path(os.path.abspath(path)), Path(os.path.abspath(scratch_root))),
             (Path(os.path.realpath(path)), Path(os.path.realpath(scratch_root))))
    if not all(folder in one.parents for one, folder in pairs):
        raise ValueError(f"{path} is not inside the scratch folder {scratch_root}")
    return path


def root(given=None, env=None):
    folder = given or (os.environ if env is None else env).get(SCRATCH_ENV)
    if not folder:
        raise ValueError(f"name the scratch folder with --scratch or {SCRATCH_ENV}")
    path = check(folder, env)
    path.mkdir(parents=True, exist_ok=True)
    return path


def long_path(path):
    text = os.path.abspath(path)
    return text if os.name != "nt" or text.startswith("\\\\?\\") else "\\\\?\\" + text


def plain(text):
    return text[4:] if text.startswith("\\\\?\\") else text


def is_link(path):
    try:
        info = os.lstat(long_path(path))
    except OSError:
        return False
    return stat.S_ISLNK(info.st_mode) or bool(getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT)


def size(path):
    """Bytes and files under `path`, not following links."""
    total = files = 0
    if not os.path.lexists(long_path(path)):
        return 0, 0
    if not os.path.isdir(long_path(path)) or is_link(path):
        return os.lstat(long_path(path)).st_size, 1
    pending = [str(path)]
    while pending:
        for entry in os.scandir(long_path(pending.pop())):
            child = plain(entry.path)
            if not is_link(child) and entry.is_dir(follow_symlinks=False):
                pending.append(child)
                continue
            try:
                total += os.lstat(long_path(child)).st_size
                files += 1
            except OSError:
                pass
    return total, files


def writable(path):
    if os.name == "nt":
        import ctypes
        ctypes.windll.kernel32.SetFileAttributesW(long_path(path), 0x80)
    else:
        os.chmod(path, os.lstat(path).st_mode | stat.S_IWUSR, follow_symlinks=False)


def unlink(path):
    target = long_path(path)
    if is_link(path):
        try:
            os.rmdir(target)
            return
        except OSError:
            pass
    os.unlink(target)


def clean(path, env=None):
    """Deletes `path` and everything under it; returns what was left as (bytes, files, failures)."""
    path = check(path, env)
    failures = []
    if not os.path.lexists(long_path(path)):
        return 0, 0, failures

    def remove(target, is_dir):
        try:
            writable(target)
            os.rmdir(long_path(target)) if is_dir else unlink(target)
        except OSError as error:
            failures.append(f"{target}: {error.strerror or error}")

    def empty(directory):
        for entry in os.scandir(long_path(directory)):
            child = os.path.join(directory, entry.name)
            if is_link(child):
                remove(child, False)
            elif entry.is_dir(follow_symlinks=False):
                empty(child)
                remove(child, True)
            else:
                remove(child, False)

    if is_link(path) or not os.path.isdir(long_path(path)):
        remove(path, False)
    else:
        empty(path)
        remove(path, True)
    left_bytes, left_files = size(path)
    if os.path.lexists(long_path(path)) and not failures:
        failures.append(f"{path}: still present")
    return left_bytes, left_files, failures


def free(path):
    return shutil.disk_usage(path).free


def require_free(path, floor=FREE_FLOOR):
    left = free(path)
    if left < floor:
        raise RuntimeError(f"only {left / 2 ** 30:.1f} GiB free beside {path}; a build or run needs {floor / 2 ** 30:.0f} GiB")
    return left
