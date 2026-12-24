"""Copies fonts without their hinting programs, so that the automatic hinter has to fit them: python strip_fonts.py OUT FONT [FONT ..]

Needs fontTools. FONT may be NAME#2 for the third face of a collection. A font without programs is left out."""
import sys
from pathlib import Path

from fontTools.ttLib import TTFont


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for word in sys.argv[2:]:
        file, _, face = word.partition("#")
        try:
            font = TTFont(file, fontNumber=int(face or 0), recalcBBoxes=False, recalcTimestamp=False)
            if "glyf" not in font or not any(tag in font for tag in ("fpgm", "prep")):
                continue
            for tag in ("fpgm", "prep", "cvt ", "cvar", "hdmx", "VDMX", "LTSH", "DSIG"):
                if tag in font:
                    del font[tag]
            for name in font.getGlyphOrder():
                font["glyf"][name].removeHinting()
            font["maxp"].maxSizeOfInstructions = 0
            font.save(out / f"{Path(file).stem}{'-' + face if face else ''}-stripped.ttf")
        except Exception as error:
            print(f"{word}: {error}", file=sys.stderr)


main()
