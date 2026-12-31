"""The folder that a script was given to work in, empty: made, or emptied when this very script made it before.

A folder named on the command line may be anything, somebody's recordings too. So one that holds something is emptied only if it has the mark that the same script left in it, and a link is
never followed. Every other one is refused by name, and nothing in it is touched."""
import os
import shutil
import stat
from pathlib import Path

MARK = ".made-by-this-script"


def is_link(path):
    """Also a junction of Windows, which `Path.is_symlink` doesn't see."""
    try:
        found = os.lstat(path)
    except FileNotFoundError:
        return False
    return stat.S_ISLNK(found.st_mode) or getattr(found, "st_reparse_tag", 0) == getattr(stat, "IO_REPARSE_TAG_MOUNT_POINT", -1)


def writable(remove, path, _):
    """Windows deletes no file that is read-only, as a script leaves one that broke off."""
    os.chmod(path, stat.S_IWRITE)
    remove(path)


def emptied(folder, script):
    """`folder` as the command line has it, for `script` (its `__file__`). Ends the script when the folder isn't its own. Not the folder that a
    link leads to (`resolve`): then nobody sees the link. The mark is written before anything goes, so that a
    folder that couldn't be emptied whole is still known the next time."""
    given, name = Path(os.path.abspath(folder)), Path(script).name
    mark = given / MARK
    if is_link(given):
        raise SystemExit(f"{given} is a link to another folder: give {name} a folder of its own. Nothing was deleted.")
    if given.exists() and not given.is_dir():
        raise SystemExit(f"{given} is a file: give {name} a folder of its own. Nothing was deleted.")
    found = list(given.iterdir()) if given.is_dir() else []
    held = [one for one in found if one != mark]
    if found and (is_link(mark) or not mark.is_file() or mark.read_text(encoding="utf-8", errors="replace") != name):
        raise SystemExit(f"{given} holds things that {name} didn't make, {(held or found)[0].name} among them: give it an empty folder or a new one. Nothing was deleted.")
    given.mkdir(parents=True, exist_ok=True)
    mark.write_text(name, encoding="utf-8")
    for one in held:
        if is_link(one):
            one.rmdir() if one.is_dir() and os.name == "nt" else one.unlink()
        elif one.is_dir():
            shutil.rmtree(one, onerror=writable)
        else:
            one.chmod(stat.S_IWRITE)
            one.unlink()
    return given
