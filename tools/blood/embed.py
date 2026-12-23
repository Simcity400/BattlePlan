"""Write a file as a Blood constant: python tools/blood.py embed NAMESPACE NAME FILE OUT.blood

The constant lies in the program's read-only data, so it costs no memory of its own. Files up to 600 KB work; Blood 0.0.19
refuses 1 MB ("inconsistent access input").
"""
from pathlib import Path
import sys


def embedded(namespace, name, file, data):
    text = "".join(chr(byte) if 32 <= byte < 127 and byte not in b'"\\' else f"\\x{byte:02x}" for byte in data)
    return f'/// {file}, written by tools/blood/embed.py.\nnamespace {namespace}\n\npub const {name}: [u8; {len(data)}] = b"{text}"\n'


def main(arguments):
    if len(arguments) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    namespace, name, file, out = arguments
    Path(out).write_text(embedded(namespace, name, Path(file).name, Path(file).read_bytes()), encoding="utf-8", newline="\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
