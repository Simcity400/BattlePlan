"""Whether a built program copies one of these values when it hands it on: the lists of linear values that are too large for that.

    python copies.py PROGRAM.exe PUBLICS [TYPE ..]        PUBLICS: PROGRAM.exe.names as our linker writes it, or `llvm-pdbutil dump -publics` of the program's .pdb

Looks in the machine code for calls of the compiler's own copiers, `__blood_retain_t_TYPE` and `__blood_retain_t_Vec_TYPE`. A copy within the copy of another type is not told: name that type too. Without a TYPE it looks
at what a turn takes in from other tasks (CARRIERS) and tells the turn's own functions alone, where every such call runs; a list that is emptied elsewhere has one as well that never does. Nobody writes such a copy of a linear value: the compiler makes it where a list is taken out of a
case of an enum, and it is a whole one as soon as another task has made the list. Exit 1 and the places when there is one."""
import bisect, re, struct, sys
import numpy as np


# What comes to a turn with a campaign, a map or another state of the recording in it, and what lies in these. One that the program hasn't got is a fault: it is called otherwise now, and nobody would look for it.
CARRIERS = {"PieceOf": ("CampaignStarted", "CampaignCome", "Campaign"), "LiveOpened": ("LiveThere", "LiveMap"), "NewerHours": ("NewerState", "Hand")}
TAKERS = re.compile(r"app\.turn\.App\.take_(early|late|live|newer)")


def main():
    exe, publics, kinds = sys.argv[1], sys.argv[2], sys.argv[3:]; is_turn = not kinds
    if is_turn: kinds = [own for held in CARRIERS.values() for own in held] + list(CARRIERS)
    names, last = [], None
    for line in open(publics, errors="replace"):
        if found := re.fullmatch(r"(\d+) (.+)\n", line): names.append((int(found[1]), found[2])); continue
        found = re.search(r"S_PUB32 .*`(.*)`", line)
        if found: last = found[1]
        found = re.search(r"addr = 0001:(\d+)", line)
        if found and last: names.append((0x1000 + int(found[1]), last)); last = None
    names.sort(); places = [at for at, _ in names]
    if is_turn and (lost := [own for own in CARRIERS if not any(re.search(rf"_t_(Vec_)?{own}(_|$)", name) for _, name in names)]): sys.exit(f"the program has no {', '.join(lost)} any more: say in CARRIERS what brings it now")
    copiers = {at: name for at, name in names if re.fullmatch(rf"__blood_retain_t_(?:Vec_)?(?:{'|'.join(map(re.escape, kinds))})(?:_[0-9a-f]{{32}})?", name)}
    blob = open(exe, "rb").read(); head = struct.unpack_from("<I", blob, 0x3c)[0]; count = struct.unpack_from("<H", blob, head + 6)[0]; table = head + 24 + struct.unpack_from("<H", blob, head + 20)[0]
    sections = [struct.unpack_from("<8sIIII", blob, table + 40 * at) for at in range(count)]; _, _, start, size, raw = next(own for own in sections if own[0].startswith(b".text"))
    code = np.frombuffer(blob, np.uint8, size, raw); calls = np.flatnonzero(code[:-5] == 0xE8).astype(np.int64)
    far = sum(code[calls + byte + 1].astype(np.int64) << 8 * byte for byte in range(4)); far = np.where(far >= 1 << 31, far - (1 << 32), far) + calls + 5 + start
    hit = np.isin(far, np.array(sorted(copiers), np.int64)); bad = 0
    for at, to in zip(calls[hit], far[hit]):
        who = names[bisect.bisect_right(places, int(at) + start) - 1][1]
        if who.startswith("__blood_"): continue   # a copy within a copy
        if is_turn and not TAKERS.search(who): continue
        bad += 1; print(f"FAIL {who.split('$')[1] if '$' in who else who}: copies {copiers[int(to)][17:]}")
    print(f"{bad} copies of {', '.join(kinds)}"); return 1 if bad else 0


if __name__ == "__main__": sys.exit(main())
