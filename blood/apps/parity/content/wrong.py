"""Puts one wrong value after the other into a worktree that nobody else uses, and runs the tests that have to see it. usage: wrong.py TREE [LETTER ..]
or wrong.py TREE together LETTER .. for several in one build.
i and l show on Windows alone, where a folder may not have heard of what was written: HERE=1 runs the tests on this computer."""
import pathlib, subprocess, sys
T = pathlib.Path(sys.argv[1]).resolve()
L, G, I = "pkg/content/layers", "pkg/content/gui", "pkg/map/gui/files"
WRONG = {
    "a": ("a kept piece is taken whatever its files are now", f"{L}/trail.blood", "    if own.bytes is .Some(a) && other.bytes is .Some(b) { return a == b }\n", "    if own.bytes is .Some(_) && other.bytes is .Some(_) { return true }\n", L),
    "b": ("the key of a piece forgets the app's version", f"{L}/pieces.blood", "    push_field(mut key, program)\n", "", L),
    "c": ("a kept piece says nothing of what was noted", f"{L}/pieces.blood", "                    layers.notes.add { mut all => all.merge(notes) }\n", "", L),
    "d": ("a folder that can be listed counts as unchanged", f"{L}/shelf.blood", "sys.files.glance(kept.path, kept.volume) == .Some(kept.glanced) { return .Same }", "sys.files.glance(kept.path, kept.volume) is .Some(_) { return .Same }", L),
    "e": ("a search for DLC is believed without a look", f"{L}/shelf.blood", "        if sound[at] { shelf.searches.push(one) }\n", "        shelf.searches.push(one)\n", L),
    "f": ("a damaged file of ours is believed", "pkg/content/kept/kept.blood", "    if std.hash.xxh64(bytes[HEAD..], 0) != std.bytes.load_u64_le(bytes, 48) { return .None }\n", "", "pkg/content/kept"),
    "g": ("a load asks the disk nowhere", f"{L}/stack.blood", "            if settled && known is .None && is_walked(path, lower) { return .None }\n", "            if settled && known is .None { return .None }\n", L),
    "h": ("another size of the window begins with the last one's windows", f"{G}/native.blood", "    unlay(mut files, guis.unlaid)\n", "", I),
    "i": ("a file with a second name is not watched by itself", f"{L}/inventory.blood", "                            inventory.several.push(index)\n", "", L),
    "j": ("what a recording's own files give is written", f"{L}/pieces.blood", "    if mount.recording is .Some(own) { waiting = as_installed(mount, own, move waiting) }\n", "", L),
    "o": ("a piece forgets a file that it asked for in vain", "pkg/content/layers/reading.blood", "    layers.asks(.File(path.clone()))\n    let read = try read_found(", "    if covered(path) { layers.asks(.File(path.clone())) }\n    let read = try read_found(", "pkg/content/map"),
    "p": ("a piece forgets what it is made of behind another", f"{L}/pieces.blood", "    if before is .Some(more) { for row in more { all.push(row.clone()) } }\n", "", L),
    "q": ("other keywords never matter", f"{L}/trail.blood", "!own.others.any({ word => may_hold(words, word) })", "true", L),
    "r": ("each thread unpacks the chunk that it needs", f"{L}/pack.blood", "        if pack.held_part(index, from, to) is .Some(bytes) { bytes } else {", "        if false { [] } else {", L),
    "t": ("a listing forgets one name more", f"{L}/trail.blood", "            push_framed(mut all, layer.inventory.path(at))\n", "", L),
    "k": ("descriptors come from the topmost layer first", f"{L}/reading.blood", "    while by_layer.len() > 0 {\n        let own = std.Vec.pop(mut by_layer) ?? []\n        for path in move own { out.push(path) }\n    }\n", "    for own in by_layer { for path in own { out.push(path.clone()) } }\n", L),
    "l": ("a folder is believed about a file that somebody is writing", f"{L}/inventory.blood", "    if told is .Some(state) && !doubted.contains(book_name(path)) { return stamp_in(state) }\n", "    if told is .Some(state) { return stamp_in(state) }\n", L),
    "n": ("a layer that is gone keeps its file", f"{L}/pieces.blood", "    if untidy != \"\" { tidy(untidy) }\n", "", L),
    "A": ("a part that a recording's own file gave is written", f"{L}/pieces.blood", "    one.leaves.retain { leaf => leaf.rests.all({ row => may(row) }) }\n", "", L),
    "B": ("a recording pushes out the parts that the installed game has kept", f"{L}/leaves.blood", "    if is_carried { if shelf.bytes.len() > FIRST_LEAF", "    if false { if shelf.bytes.len() > FIRST_LEAF", L),
    "C": ("a piece behind a piece forgets what the first one lost", f"{L}/pieces.blood", "    if beside is .None { return value }\n", "", L),
    "D": ("the installed words are looked for by the first reader", f"{L}/pieces.blood", "    if folder != \"\" { mount.find_installed_words() }\n", "", L),
    "E": ("one chunk stays unpacked whoever reads", f"{L}/pack.blood", "kept.room = std.num.min(kept.room * 2, CHUNKS_IN_LOAD) }", "kept.room = CHUNKS_IN_REST }", L),
    "G": ("shader stages with the size of a recording's own map are written", "pkg/shade/store.blood", "&& answer is .Ok(_) && !text.is_own {", "&& answer is .Ok(_) {", "pkg/shade"),
    "H": ("the last file with a text counts", "pkg/content/texts/localisation.blood", "            if replaces { all.rows[at] =", "            if true { all.rows[at] =", "pkg/content/texts"),
    "J": ("two stacks that are read side by side share one name for the words of their sprites", f"{G}/sprites.blood", '"dynamic words shown"', '"dynamic words"', I),
    "K": ("of two readers in one opening the later one's parts alone are written", f"{L}/pieces.blood", "if own[0].leaves.is_empty() || other.path", "if true || other.path", L),
    "M": ("a reader drops the parts that only another one asks for", f"{L}/leaves.blood", "        if shelf.is_shared {", "        if false {", L),
    "S": ("the sort of the sprites copies every name that it looks at", f"{G}/resources.blood", "std.slice.cmp(name_in(files, a.file, a.at), name_in(files, b.file, b.at))", "std.slice.cmp(sprite_at(files, a.file, a.at).name, sprite_at(files, b.file, b.at).name)", G),
    "T": ("an installation keeps parts beside what it has joined", f"{L}/leaves.blood", "    if layers.trail is .Some(_) && shelf.bytes.is_empty() && !layers.mount.carries_files() { return PartShelf { name: name.clone(), place: .None } }\n", "", L),
    "I": ("the first sprite of a name counts", f"{G}/resources.blood", ".then(a.file.cmp(b.file)).then(a.at.cmp(b.at))", ".then(b.file.cmp(a.file)).then(b.at.cmp(a.at))", G),
}
if sys.argv[2:3] == ["together"]:
    # In one build and one run: each has to fail a test of its own.
    right, folders = {}, set()
    try:
        for letter in sys.argv[3:]:
            what, name, old, new, where = WRONG[letter]
            path = T / "blood" / name
            right.setdefault(path, path.read_bytes())
            text = path.read_bytes().decode()
            assert text.count(old) == 1, (letter, text.count(old))
            path.write_bytes(text.replace(old, new).encode())
            folders.add(where)
        said = subprocess.run([sys.executable, "../tools/blood.py", "test", *sorted(folders)], cwd=T / "blood", stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace").stdout
    finally:
        for path, own in right.items(): path.write_bytes(own)
    print("\n".join(line.strip() for line in said.splitlines() if "native" in line and "rerun" not in line or "passed=" in line or "rejected" in line))
    sys.exit()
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
