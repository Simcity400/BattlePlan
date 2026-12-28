"""Folders and lists that the inputs of unit C1 are made of."""
import json
import os
from pathlib import Path
import shutil
import zipfile


def forget(folder):
    """Removes a folder. Links in it go first, and what they lead to stays."""
    for path, folders, _ in os.walk(folder):
        for name in list(folders):
            at = Path(path, name)
            if os.lstat(at).st_reparse_tag:
                os.rmdir(at)
                folders.remove(name)
    shutil.rmtree(folder, ignore_errors=True)


def put(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text if isinstance(text, bytes) else text.encode())


def user(folder, enabled=()):
    put(folder / "settings.txt", 'language="l_english"\n')
    put(folder / "dlc_load.json", json.dumps({"disabled_dlcs": [], "enabled_mods": list(enabled)}))
    (folder / "mod").mkdir(exist_ok=True)
    return folder


def descriptor(folder, file, name, body):
    put(folder / "mod" / file, f'name="{name}"\n' + body)


def zipped(path, files):
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w") as out:
        for name, data, link in files:
            info = zipfile.ZipInfo(name)
            if link:
                info.create_system, info.external_attr = 3, 0o120777 << 16
            out.writestr(info, data)


def row(*cells):
    return "\t".join(cell.as_posix() if isinstance(cell, Path) else str(cell) for cell in cells)


def write(path, rows):
    path.write_text("".join(line + "\n" for line in rows), encoding="utf-8", newline="\n")
