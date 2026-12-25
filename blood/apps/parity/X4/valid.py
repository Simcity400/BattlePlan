"""Whether finished modules keep the rules of SPIR-V that neither a comparison of values nor a driver tells about. A driver that is handed
a module that breaks one may draw something else or end the program, and walk.py only follows the way a run takes.

    python valid.py FOLDER..

It looks at what stands where; at every value being made on every way that leads to where it is read; at what depends on where the program
came from; at loops and choices; at the types of what is read, written and calculated; and at pictures and places in memory, which no value
may choose between. A loop must not say whether to unroll it either: the graphics library's translator never does."""
import collections, hashlib, re, struct, sys
from pathlib import Path

NO_RESULT = {0, 3, 4, 5, 6, 8, 10, 14, 15, 16, 17, 56, 62, 63, 64, 71, 72, 74, 75, 99, 218, 219, 220, 221, 224, 225, 228, 246, 247, 249, 250, 251, 252, 253, 254, 255, 256, 257, 317, 330, 331, 332, 4416, 5632, 5633}
UNTYPED = {7, 11, 73, 248} | set(range(19, 39))
ENDS = {249, 250, 251, 252, 253, 254, 255}


def result_at(op): return 0 if op in NO_RESULT else 1 if op in UNTYPED else 2


def reads(op, a):
    """The places of the values an instruction of a function reads."""
    n = len(a)
    if op in (61, 81): return [3]
    if op in (79, 82): return [3, 4]
    if op == 62: return [1, 2]
    if op in (250, 251, 254): return [1]
    if op == 59: return [4] if n > 4 else []
    if op in (87, 88, 89, 90, 95, 96, 97): return [k for k in range(3, n) if k != (6 if op in (89, 90, 96, 97) else 5)]
    if op == 245: return list(range(3, n, 2))
    if op == 12: return list(range(5, n))
    if op in (54, 55, 56, 71, 72, 246, 247, 248, 249, 252, 253): return []
    return list(range(result_at(op) + 1, n)) if op > 54 else []


def declared_by(op, a):
    """The types and constants a declaration needs to have stand before it."""
    if op in (30, 33): return list(a[2:])
    if op == 28: return [a[2], a[3]]
    if op in (23, 24, 25, 27, 29): return [a[2]]
    if op == 32: return [a[3]]
    if op in (1, 41, 42, 43, 46): return [a[1]]
    if op == 44: return [a[1], *a[3:]]
    if op == 59: return [a[1], *a[4:]]
    return []


class Module:
    def __init__(self, data):
        words = struct.unpack(f"<{len(data) // 4}I", data)
        self.bad, self.all, self.made, at = [], [], {}, 5
        while at < len(words):
            count = words[at] >> 16
            if count == 0 or at + count > len(words): self.bad.append("an instruction has no length"); return
            self.all.append((words[at] & 0xffff, words[at:at + count])); at += count
        for i, (op, a) in enumerate(self.all):
            place = result_at(op)
            if place == 0: continue
            if a[place] in self.made: self.bad.append(f"value {a[place]} is made twice")
            if a[place] >= words[3]: self.bad.append(f"value {a[place]} is past the module's own count")
            self.made[a[place]] = i
        first = next((i for i, (op, _) in enumerate(self.all) if op == 54), len(self.all))
        for i in range(first):
            for x in declared_by(*self.all[i]):
                if self.made.get(x, i) >= i: self.bad.append(f"declaration {self.all[i][0]} needs {x}, which doesn't stand before it")
            if self.all[i][0] == 44: self.composite(self.all[i][1])
        while first < len(self.all):
            if self.all[first][0] == 54: self.function(first)
            first += 1

    def type_of(self, x): return self.all[self.made[x]][1][1] if x in self.made and result_at(self.all[self.made[x]][0]) == 2 else 0

    def shape(self, t): op, a = self.all[self.made[t]]; return (op, *a[2:])

    def composite(self, a):
        """Whether a value is put together from as many parts as its type has, each of the type it has there. A vector may take vectors."""
        own, given = self.shape(a[1]), [self.type_of(x) for x in a[3:]]
        wanted = [own[1]] * own[2] if own[0] in (23, 24) else [own[1]] * (self.number(own[2]) or 0) if own[0] == 28 else list(own[1:]) if own[0] == 30 else None
        if wanted is None: self.bad.append(f"{a[2]} is put together, and its type has no parts"); return
        if own[0] == 23 and self.all[self.made[a[2]]][0] == 80: given = [part for t in given for part in ([self.shape(t)[1]] * self.shape(t)[2] if self.shape(t)[0] == 23 else [t])]
        if given != wanted: self.bad.append(f"{a[2]} is put together from {len(given)} parts, and its type has {len(wanted)}" if len(given) != len(wanted) else f"{a[2]} is put together from parts of another type")

    def number(self, x):
        op, a = self.all[self.made[x]]
        return a[3] if op == 43 else 0 if op == 46 else None

    def function(self, start):
        blocks, now, i = {}, None, start
        while self.all[i][0] != 56:
            op, a = self.all[i]
            if op == 248: now = a[1]; blocks[now] = []
            elif now is not None: blocks[now].append(i)
            i += 1
        ways, choices = self.ways(blocks)
        came, before = self.before(blocks, ways)
        where = {self.all[i][1][result_at(self.all[i][0])]: (b, i) for b, body in blocks.items() for i in body if result_at(self.all[i][0])}
        for b, body in blocks.items():
            if b not in came: continue
            for i in body: self.instruction(b, i, blocks, where, came, before)
        self.constructs(blocks, ways, choices, came, before)

    def ways(self, blocks):
        """Where each block goes on, and which ones choose without saying where the ways meet."""
        ways, choices = {}, []
        for b, body in blocks.items():
            if not body: self.bad.append(f"block {b} is empty"); ways[b] = []; continue
            op, a = self.all[body[-1]]
            ways[b] = {249: lambda: [a[1]], 250: lambda: [a[2], a[3]], 251: lambda: [a[2], *a[4::2]]}.get(op, list)()
            if op not in ENDS: self.bad.append(f"block {b} ends with {op}")
            for k, i in enumerate(body[:-1]):
                own = self.all[i][0]
                if own in ENDS: self.bad.append(f"block {b} goes on behind its end")
                if own in (246, 247) and k != len(body) - 2: self.bad.append(f"block {b} says where its ways meet, and then goes on")
                if own == 245 and k and self.all[body[k - 1]][0] != 245: self.bad.append(f"a choice by the way stands behind something else in block {b}")
            if op in (250, 251) and (len(body) < 2 or self.all[body[-2]][0] not in (246, 247)): choices.append(b)
            for to in ways[b]:
                if to not in blocks: self.bad.append(f"block {b} goes on to {to}, which is no block")
            ways[b] = [to for to in ways[b] if to in blocks]
        return ways, choices

    def before(self, blocks, ways):
        """From where each block that can be reached is reached, and whether one block lies on every way to another."""
        entry, came = next(iter(blocks)), collections.defaultdict(set)
        order, seen, stack = [], {entry}, [(entry, iter(ways[entry]))]
        while stack:
            b, rest = stack[-1]
            to = next((t for t in rest if t not in seen), None)
            if to is None: order.append(b); stack.pop()
            else: seen.add(to); stack.append((to, iter(ways[to])))
        came[entry] = set()
        for b in seen:
            for to in ways[b]: came[to].add(b)
        order = order[::-1]
        number, above, changed = {b: k for k, b in enumerate(order)}, {entry: entry}, True
        while changed:
            changed = False
            for b in order[1:]:
                own = None
                for p in (p for p in came[b] if p in above):
                    if own is None: own = p
                    while p != own:
                        while number[p] > number[own]: p = above[p]
                        while number[own] > number[p]: own = above[own]
                changed |= above.get(b) != own
                above[b] = own
        place = {b: k for k, b in enumerate(blocks)}
        for b in order[1:]:
            if place[above[b]] > place[b]: self.bad.append(f"block {b} stands before {above[b]}, which every way to it passes")

        def on_every_way(a, b):
            if a not in number or b not in number: return True
            while number[b] > number[a]: b = above[b]
            return a == b
        return came, on_every_way

    def instruction(self, b, i, blocks, where, came, before):
        op, a = self.all[i]
        if op == 59 and b != next(iter(blocks)): self.bad.append("a variable stands outside the first block")
        if op == 246 and a[3]: self.bad.append("a loop says whether to unroll it")
        if op == 245:
            if self.shape(a[1])[0] in (25, 26, 27, 32): self.bad.append(f"the way chooses {a[2]}, a picture or a place in memory")
            if sorted(a[4::2]) != sorted(came[b]): self.bad.append(f"{a[2]} in block {b} chooses between the ways from {sorted(a[4::2])}, and {sorted(came[b])} lead there")
            for x, p in zip(a[3::2], a[4::2]):
                if x not in self.made: self.bad.append(f"{a[2]} chooses {x}, which nothing makes")
                elif self.type_of(x) != a[1]: self.bad.append(f"{a[2]} chooses {x} of another type")
                elif x in where and not before(where[x][0], p): self.bad.append(f"{a[2]} chooses {x}, which isn't made on every way to the end of {p}")
            return
        for k in reads(op, a):
            x = a[k]
            if x not in self.made: self.bad.append(f"instruction {op} reads {x}, which nothing makes"); continue
            if x not in where: continue
            from_block, at = where[x]
            if from_block == b and at >= i: self.bad.append(f"instruction {op} in block {b} reads {x} before it is made")
            if from_block != b and not before(from_block, b): self.bad.append(f"instruction {op} in block {b} reads {x} of block {from_block}, which not every way passes")
        self.types(op, a)

    def types(self, op, a):
        if op == 61:
            t = self.shape(self.type_of(a[3]))
            if t[0] != 32 or t[2] != a[1]: self.bad.append(f"{a[2]} is read from a place of another type")
        if op == 62:
            t = self.shape(self.type_of(a[1]))
            if t[0] != 32 or t[2] != self.type_of(a[2]): self.bad.append(f"{a[2]} is written to a place of another type")
        if op in (65, 66):
            t, end = self.shape(self.type_of(a[3])), self.shape(a[1])
            now = t[2]
            for step in a[4:]:
                own = self.shape(now)
                if own[0] == 30:
                    n = self.number(step)
                    if n is None or n + 1 >= len(own): self.bad.append(f"{a[2]} goes to a part that a struct doesn't have"); return
                    now = own[1 + n]
                elif own[0] in (23, 24, 28, 29): now = own[1]
                else: self.bad.append(f"{a[2]} goes into something without parts"); return
            if now != end[2] or end[1] != t[1]: self.bad.append(f"{a[2]} says another type than what lies there")
        if op in (127, 129, 131, 133, 136) and any(self.type_of(x) != a[1] for x in a[3:]): self.bad.append(f"arithmetic {op} on another type than its answer")
        if op == 80: self.composite(a)
        if op == 148 and self.type_of(a[3]) != self.type_of(a[4]): self.bad.append("a product of two vectors of different types")
        if op == 169 and any(self.type_of(x) != a[1] for x in a[4:6]): self.bad.append(f"{a[2]} chooses between values of another type")

    def constructs(self, blocks, ways, choices, came, before):
        loops, meets = {}, collections.Counter()
        for b, body in blocks.items():
            if b not in came or len(body) < 2: continue
            op, a = self.all[body[-2]]
            if op == 246: loops[b] = a; meets[a[1]] += 1; meets[a[2]] += 1
            if op == 247: meets[a[1]] += 1
        self.bad += [f"block {b} ends {count} constructs" for b, count in meets.items() if count > 1]
        for b in list(came):
            for to in ways[b]:
                if before(to, b) and to not in loops: self.bad.append(f"block {b} goes back to {to}, which begins no loop")
        for head, a in loops.items():
            back = [p for p in came[head] if before(head, p)]
            if len(back) != 1 and a[2] in came: self.bad.append(f"loop {head} is gone back to from {sorted(back)}")
            if back and a[2] in came and not before(a[2], back[0]): self.bad.append(f"loop {head} goes back from {back[0]}, which its step {a[2]} doesn't lead to")
            if a[1] in came and not before(head, a[1]): self.bad.append(f"the end of loop {head} is reached without it")
        for b in choices:
            if b in came and not any(to in meets or to in loops for to in ways[b]): self.bad.append(f"block {b} chooses between ways and doesn't say where they meet")


def faults(data):
    try: return Module(data).bad
    except (KeyError, IndexError, struct.error) as error: return [f"it can't be followed: {type(error).__name__} {error}"]


def broken(folder):
    """How many different modules the folder holds, and for each one that breaks a rule its name and its faults."""
    seen, found = set(), {}
    for path in sorted(Path(folder).glob("*.spv")):
        data = path.read_bytes()
        key = hashlib.sha256(data).digest()
        if key in seen: continue
        seen.add(key)
        if bad := faults(data): found[path.name] = bad
    return len(seen), found


def told(title, folder):
    """Prints what `broken` finds, and answers how many modules are broken, or 1 when there is none at all."""
    count, found = broken(folder)
    kinds = collections.Counter(kind for bad in found.values() for kind in {re.sub(r"\d+", "N", one) for one in bad})
    for name, bad in list(found.items())[:12]: print(f"  {name}: {len(bad)} faults, the first: {bad[0][:200]}")
    print(f"{'FAIL' if found or not count else 'PASS'} {title}: {len(found)} of {count} different modules break a rule of SPIR-V" + (f" {dict(kinds.most_common(8))}" if found else ""))
    return len(found) or int(not count)


if __name__ == "__main__":
    sys.exit(1 if sum(told(folder, folder) for folder in sys.argv[1:]) else 0)
