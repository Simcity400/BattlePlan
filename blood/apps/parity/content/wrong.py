"""Puts one wrong value after the other into a worktree that nobody else uses, and runs the tests that have to see it. usage: wrong.py TREE [LETTER ..]
i and l show on Windows alone, where a folder may not have heard of what was written: HERE=1 runs the tests on this computer."""
import pathlib, subprocess, sys
T = pathlib.Path(sys.argv[1]).resolve()
L, G, I = "pkg/content/layers", "pkg/content/gui", "pkg/map/gui/files"
WRONG = {
    "a": ("the key of a piece forgets the files", f"{L}/pieces.blood", "    if by_facts { key.update(layers.files_name()?) }\n", "", L),
    "b": ("the key of a piece forgets the app's version", f"{L}/pieces.blood", "    push_field(mut key, program)\n", "", L),
    "c": ("a kept piece says nothing of what was noted", f"{L}/pieces.blood", "                layers.notes.add { mut all => all.merge(notes) }\n                return value\n", "                return value\n", L),
    "d": ("a folder that can be listed counts as unchanged", f"{L}/shelf.blood", "sys.files.glance(kept.path, kept.volume) == .Some(kept.glanced) { return .Same }", "sys.files.glance(kept.path, kept.volume) is .Some(_) { return .Same }", L),
    "e": ("a search for DLC is believed without a look", f"{L}/shelf.blood", "        if sound[at] { shelf.searches.push(one) }\n", "        shelf.searches.push(one)\n", L),
    "f": ("a damaged file of ours is believed", "pkg/content/kept/kept.blood", "    if std.hash.xxh64(bytes[HEAD..], 0) != std.bytes.load_u64_le(bytes, 48) { return .None }\n", "", "pkg/content/kept"),
    "g": ("a load asks the disk nowhere", f"{L}/stack.blood", "            if settled && known is .None && is_walked(path, lower) { return .None }\n", "            if settled && known is .None { return .None }\n", L),
    "h": ("another size of the window begins with the last one's windows", f"{G}/native.blood", "    unlay(mut files, guis.unlaid)\n", "", I),
    "i": ("a file with a second name is not watched by itself", f"{L}/inventory.blood", "                            inventory.several.push(index)\n", "", L),
    "j": ("nothing is kept of a recording that carries its files", f"{L}/pieces.blood", "    if waiting.is_empty() { return [] }\n", "    if waiting.is_empty() || !mount.layers().reads_installed() { return [] }\n", L),
    "o": ("a piece forgets the files that are no facts", f"{L}/pieces.blood", "for path in if by_facts { notes.beside_the_facts() } else { asked } {", "for path in if by_facts { [] } else { asked } {", "pkg/content/map"),
    "k": ("descriptors come from the topmost layer first", f"{L}/reading.blood", "    while by_layer.len() > 0 {\n        let own = std.Vec.pop(mut by_layer) ?? []\n        for path in move own { out.push(path) }\n    }\n", "    for own in by_layer { for path in own { out.push(path.clone()) } }\n", L),
    "l": ("a folder is believed about a file that somebody is writing", f"{L}/inventory.blood", "    if told is .Some(state) && !doubted.contains(book_name(path)) { return stamp_in(state) }\n", "    if told is .Some(state) { return stamp_in(state) }\n", L),
    "m": ("the pieces of one recording take the place of another's", f"{L}/pieces.blood", "            is_recorded = true\n", "", L),
    "n": ("a layer that is gone keeps its file", f"{L}/pieces.blood", "    if untidy != \"\" { tidy(untidy) }\n", "", L),
}
found = 0
for letter in sys.argv[2:] or WRONG:
    what, name, old, new, where = WRONG[letter]
    path = T / "blood" / name
    right = path.read_bytes()
    text = right.decode()
    assert text.count(old) == 1, (letter, text.count(old))
    path.write_bytes(text.replace(old, new).encode())
    try: said = subprocess.run([sys.executable, "../tools/blood.py", "test", where, "--timeout=500"], cwd=T / "blood", stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace")
    finally: path.write_bytes(right)
    failed = [line.strip() for line in said.stdout.splitlines() if "native" in line or "passed=" in line or "refused " in line]
    seen = said.returncode != 0 and any("failed=" in line and "failed=0" not in line for line in failed)
    found += seen
    print(f"{letter} {'FOUND' if seen else 'NOT FOUND'}: {what}: {' | '.join(failed)[-300:]}", flush=True)
print(f"{found} wrong values were found")
