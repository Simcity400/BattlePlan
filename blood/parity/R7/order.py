"""Tells whether a program brings the contents of a new file to the disk before the file takes another's place.

    WINEDEBUG=+relay PROGRAM files WORK INPUTS --to ANSWERS 2>&1 | python3 order.py

Reads what Wine tells of a Windows program's calls. A replacement is a rename that may take the place of a file
(SetFileInformationByHandle with class 22, or MoveFileExW with the flag 1). It is safe when the program flushed a file after the
last write that came before it. Both sides have to answer that none was unsafe. Ours counts more
replacements, because the questions themselves write their files through Blood's library, which replaces as well."""
import re
import sys

CALL = re.compile(r"Call \w+\.(WriteFile|NtWriteFile|FlushFileBuffers|SetFileInformationByHandle|MoveFileExW)\((.*)\) ret=")


def main():
    replacements, unsafe, dirty = 0, 0, False
    for line in sys.stdin.buffer:
        held = CALL.search(line.decode("utf-8", "replace"))
        if not held:
            continue
        name, words = held[1], held[2].split(",")
        if name in ("WriteFile", "NtWriteFile"):
            dirty = True
        elif name == "FlushFileBuffers":
            dirty = False
        elif (int(words[1], 16) == 22) if name == "SetFileInformationByHandle" else int(words[-1], 16) & 1:
            replacements += 1
            unsafe += dirty
    print(f"{replacements} replacements, {unsafe} of them before the contents were on the disk")
    return 1 if unsafe or not replacements else 0


if __name__ == "__main__":
    sys.exit(main())
