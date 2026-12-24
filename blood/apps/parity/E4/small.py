"""Makes a small world out of a recorded run of the game, with what the recorded runs lack (Python 3.11+ with zstandard).

    python blood/apps/parity/E4/small.py TRACE OUT --game DIR --rust trace-replay.exe

It takes the memory of the 26th capture of TRACE and leaves thirteen countries in it (STAY: both sides of several wars, overlords
with their subjects, members of a faction, countries that may use the land of another) and the reserved one, with the relations
between them. A table then reads some hundred words instead of some ten thousand, so that a few thousand seeds of damage hit every
word of it. Into this world it puts, each with its own values:
- troops and volunteers sent, hosts of volunteers with a modifier, civil wars, advisors of a faction, deliveries, naval bases, a
  modifier on rivers, a government in exile, a capitulation, a justification of a war goal, a goal that frees countries;
- a war of the player's country that is over, and a war that his former enemy goes on with, so that what the war window shows of
  a country's strength depends on it;
- states that the reserved country owns, and numbers that mean another country's slot.
While the memory is collected that war still goes on, so that the strength of every country in it can be read. What a reader asks
for beyond that is taken from the recorded memory, or is zero where the trace has nothing: the Rust program is run until it misses
nothing.

OUT/small.trace has 26 captures of this world, because the Rust side damages the 26th. In OUT/asks0.trace and those after it words
of the relations are changed or cannot be read, other ones in each capture. `compare.py --asks` compares only the single questions
there, because a whole table has many faults at once then. No file of the game and nothing recorded goes into the repository.
"""
import argparse
import os
from pathlib import Path
import random
import re
import struct
import subprocess

import zstandard

PAGE = 4096
MARK, MARK_WITH_LATE = b"BPTRACK1", b"BPTRACK2"
GATE_CLOSED, MORE, LOOSE, SITES, LATE = 8, 100, 101, 102, 103
KINDS = {*range(1, 12), MORE, LOOSE, SITES}
FREE, FREE_LENGTH = 0x300_0000_0000, 1 << 32
COUNTRIES, LINKS, TAGS = 0x310, 0x340, 0x358
STATES, FACTION_SYSTEM, PLAYER, NAVY_MANAGER = 0x2c8, 0x3f8, 0x520, 0x698
ID, DIPLOMACY = 0x8, 0xf88
FIRST, SECOND, RETIRED = 0x10, 0x14, 0x49
TARGET, SUBRELATIONS, SERIALIZABLE, OWNER, WAR = 0x50, 0xd0, 0xe8, 0x1f0, 0x2e8
MODIFIERS, SUBJECT, ACCESS, OPINION = 0x140, 0x288, 0x2a0, 0x300
OWNED, ENEMIES, ALLIES, GOALS = 0x20, 0x98, 0xb0, 0x80
VOLUNTEER_CAPACITY, RIVER_CROSSING = 0xf5, 0x16d
STAY = [1, 2, 5, 77, 85, 33, 48, 52, 113, 343, 38, 17, 47]


class Memory:
    """The game's memory: for each page its bytes and which of them are known."""

    def __init__(self):
        self.pages = {}
        self.free = FREE

    def put(self, address, data, change=False):
        done = 0
        while done < len(data):
            page, at = divmod(address + done, PAGE)
            count = min(len(data) - done, PAGE - at)
            held, known = self.pages.setdefault(page, (bytearray(PAGE), bytearray(PAGE)))
            part = data[done:done + count]
            if change:
                part = (int.from_bytes(part, "little") ^ int.from_bytes(held[at:at + count], "little")).to_bytes(count, "little")
            held[at:at + count] = part
            known[at:at + count] = b"\1" * count
            done += count

    def add(self, address, data):
        """The same, but what is known already stays."""
        done = 0
        while done < len(data):
            page, at = divmod(address + done, PAGE)
            count = min(len(data) - done, PAGE - at)
            held, known = self.pages.setdefault(page, (bytearray(PAGE), bytearray(PAGE)))
            for i in range(count):
                if not known[at + i]:
                    held[at + i], known[at + i] = data[done + i], 1
            done += count

    def forget(self, address, count):
        """These bytes could not be read. A trace gives the next ones as changes to those from before all the same."""
        while count > 0:
            page, at = divmod(address, PAGE)
            some = min(count, PAGE - at)
            if page in self.pages:
                self.pages[page][1][at:at + some] = bytes(some)
            address, count = address + some, count - some

    def get(self, address, count):
        """The bytes, or None when one of them is not known."""
        out = bytearray()
        while count:
            page, at = divmod(address, PAGE)
            some = min(count, PAGE - at)
            held = self.pages.get(page)
            if held is None or b"\0" in held[1][at:at + some]:
                return None
            out += held[0][at:at + some]
            address, count = address + some, count - some
        return bytes(out)

    def number(self, address, width=8):
        data = self.get(address, width)
        return 0 if data is None else int.from_bytes(data, "little")

    def set(self, address, value, width=8):
        self.put(address, (value & (1 << width * 8) - 1).to_bytes(width, "little"))

    def new(self, count):
        """Memory that nobody has yet, all of it zero."""
        address = self.free
        self.free += (count + 31) // 16 * 16
        self.put(address, bytes(count))
        return address

    def list(self, address, width=8):
        header = self.get(address, 16)
        if header is None:
            return []
        data, _, count = struct.unpack("<QII", header)
        return [self.number(data + i * width, width) for i in range(count)]

    def set_list(self, address, values, width=8):
        """A new list with these numbers, or with these elements when they are bytes."""
        data = b"".join(value if isinstance(value, bytes) else (value & (1 << width * 8) - 1).to_bytes(width, "little") for value in values)
        start = self.new(len(data)) if data else 0
        self.put(start, data)
        self.put(address, struct.pack("<QII", start, len(values), len(values)))

    def known(self, address, count):
        """Each stretch of known bytes between these addresses."""
        end = address + count
        while address < end:
            page, at = divmod(address, PAGE)
            until = min(end - page * PAGE, PAGE)
            held = self.pages.get(page)
            while held and at < until:
                at = held[1].find(1, at, until)
                if at < 0:
                    break
                stop = held[1].find(0, at, until)
                stop = until if stop < 0 else stop
                yield page * PAGE + at, bytes(held[0][at:stop])
                at = stop
            address = (page + 1) * PAGE


def steps(path):
    """Each step of a trace, as trace.rs of the Rust side describes them. What a hook read late is left out: the same reads follow
    at their own place, and their bytes are changes to what was known without the late ones."""
    file, at = path.read_bytes(), 16
    if file[:8] not in (MARK, MARK_WITH_LATE):
        raise SystemExit(f"{path} is not a packed trace that this program knows")
    unpack = zstandard.ZstdDecompressor()
    while True:
        raw, packed = struct.unpack_from("<II", file, at)
        if raw == 0:
            return
        block, here = unpack.decompress(file[at + 8:at + 8 + packed], max_output_size=raw), 0
        at += 8 + packed
        while here < raw:
            number, kind, what, thread, hour, body, spans, refused, payload = struct.unpack_from("<QIIIiIIII", block, here)
            here += 40 + body
            gaps = struct.unpack_from(f"<{spans}Q", block, here)
            lengths = struct.unpack_from(f"<{spans}I", block, here + 8 * spans)
            unread = zip(struct.unpack_from(f"<{refused}Q", block, here + 12 * spans), struct.unpack_from(f"<{refused}I", block, here + 12 * spans + 8 * refused))
            begin = here
            here += 12 * (spans + refused) + payload
            if kind == LATE and file[:8] == MARK_WITH_LATE:
                continue
            if kind not in KINDS:
                raise SystemExit(f"{path}: step {number} is of the unknown kind {kind}")
            yield kind, what, thread, hour, block[begin - body:begin], [*unread], gaps, lengths, memoryview(block)[here - payload:here]


def last_capture(path):
    memory, sites, captures = Memory(), b"", 0
    found = None
    for kind, what, thread, hour, body, unread, gaps, lengths, payload in steps(path):
        if found and kind != MORE:
            break
        for address, count in unread:
            memory.forget(address, count)
        end = at = 0
        for gap, length in zip(gaps, lengths):
            memory.put(end + gap, payload[at:at + length], change=True)
            end, at = end + gap + length, at + length
        if kind == SITES:
            sites = body
        if kind == GATE_CLOSED and what == 1:
            captures += 1
            found = (thread, hour, body) if captures == 26 else None
    if not found:
        raise SystemExit(f"{path} has {captures} captures, and the world is made out of the 26th")
    return memory, sites, found


class World:
    def __init__(self, recorded, state):
        self.recorded, self.memory, self.state = recorded, Memory(), state
        old = [recorded.number(recorded.number(state + COUNTRIES) + slot * 8) for slot in range(len(recorded.list(state + COUNTRIES)))]
        self.slots = {raw: raw for raw in STAY if raw <= len(STAY)}
        free = [slot for slot in range(1, len(STAY) + 1) if slot not in self.slots]
        self.slots |= {raw: free.pop(0) for raw in STAY if raw > len(STAY)}
        self.raws = [0, *(raw for _, raw in sorted((slot, raw) for raw, slot in self.slots.items()))]
        self.objects = [old[raw] for raw in self.raws]
        strangers = [raw for raw, country in zip(self.raws, self.objects) if recorded.get(country + ID, 4) != raw.to_bytes(4, "little")]
        if strangers:
            raise SystemExit(f"this trace has no country of its own in the slots {strangers}")
        if any(FREE <= page * PAGE < FREE + FREE_LENGTH for page in recorded.pages):
            raise SystemExit(f"the trace has memory at {FREE:#x}, where new things go")
        self.diplomacies = [recorded.number(country + DIPLOMACY) for country in self.objects]
        self.statuses = [[recorded.number(recorded.number(diplomacy + 8) + raw * 8) for raw in self.raws] for diplomacy in self.diplomacies]
        for address, count, depth in [(state, 0x800, 1), *((country, 0x1700, 5) for country in self.objects), *((diplomacy, 0x400, 5) for diplomacy in self.diplomacies), *((status, 0x320, 3) for row in self.statuses for status in row)]:
            self.take(address, count, depth)

    def take(self, address, count, depth):
        """Takes over what is known there, and what its pointers lead to. What the world has already stays as it is: it may be changed."""
        seen, open_ = set(), [(address, count, depth)]
        while open_:
            address, count, depth = open_.pop()
            if not 0x10000 <= address < 1 << 47 or (address, count) in seen or address // PAGE not in self.recorded.pages:
                continue
            seen.add((address, count))
            for start, data in self.recorded.known(address, count):
                self.memory.add(start, data)
                if depth > 0:
                    first = -start % 8
                    for pointer in struct.unpack_from(f"<{(len(data) - first) // 8}Q", data, first) if len(data) >= first + 8 else ():
                        open_.append((pointer, 0x200 if depth > 1 else 0x100, depth - 1))

    def country(self, raw):
        return self.objects[self.slots[raw]]

    def status(self, raw, against):
        return self.statuses[self.slots[raw]][self.slots.get(against, 0)]

    def shrink(self):
        """Leaves the countries of STAY, and of every list what is about them."""
        memory, stay = self.memory, {0, *STAY}
        memory.set_list(self.state + COUNTRIES, self.objects)
        links = [0] * (max(STAY) + 1)
        for slot, raw in enumerate(self.raws):
            links[slot] = slot
        for raw, slot in self.slots.items():
            links[raw] = slot
        memory.set_list(self.state + LINKS, links, 4)
        memory.put(self.state + TAGS + 8, struct.pack("<II", len(links), len(links)))
        between = lambda relation: relation and {memory.number(relation + FIRST, 4), memory.number(relation + SECOND, 4)} <= stay
        for diplomacy, statuses in zip(self.diplomacies, self.statuses):
            memory.set_list(diplomacy + 8, statuses)
            memory.set_list(diplomacy + OWNED, [relation for relation in memory.list(diplomacy + OWNED) if between(relation)])
            for offset in (ENEMIES, ALLIES):
                memory.set_list(diplomacy + offset, [raw for raw in memory.list(diplomacy + offset, 4) if raw in stay], 4)
        for country in self.objects:
            intel = memory.number(country + 0xfe8)
            memory.put(intel + 0x18, struct.pack("<II", 9, 9))
        system = memory.number(self.state + FACTION_SYSTEM)
        factions = []
        for faction in memory.list(system + 0x20):
            members = [member for member in memory.list(faction + 0x58) if member in self.objects]
            if members:
                memory.set_list(faction + 0x58, members)
                factions.append(faction)
        memory.set_list(system + 0x20, factions)
        accounts, _, count = struct.unpack("<QII", self.recorded.get(system + 8, 16))
        accounts = [accounts + i * 0xd0 for i in range(count) if self.recorded.number(accounts + i * 0xd0, 4) in STAY]
        kept = memory.new(len(accounts) * 0xd0)
        for index, account in enumerate(accounts):
            for address, data in self.recorded.known(account, 0xd0):
                memory.put(kept + index * 0xd0 + address - account, data)
        memory.put(system + 8, struct.pack("<QII", kept, len(accounts), len(accounts)))
        self.factions = factions

    def fight(self, first, second):
        """A war between two countries that had none, in every list that must hold it."""
        memory = self.memory
        model = next(memory.number(self.status(a, b) + WAR) for a, b in [(48, 38), (2, 5)] if memory.number(self.status(a, b) + WAR))
        war = memory.new(0x1a0)
        for address, data in memory.known(model, 0x1a0):
            memory.put(war + address - model, data)
        memory.set(war + FIRST, first, 4)
        memory.set(war + SECOND, second, 4)
        for offset in (0x168, 0x180):
            memory.set_list(war + offset, [])
        for raw, other in ((first, second), (second, first)):
            diplomacy, status = self.diplomacies[self.slots[raw]], self.status(raw, other)
            memory.set(status + WAR, war)
            memory.set_list(diplomacy + OWNED, [*memory.list(diplomacy + OWNED), war])
            memory.set_list(diplomacy + ENEMIES, [*memory.list(diplomacy + ENEMIES, 4), other], 4)
            memory.set_list(status + SUBRELATIONS, [*memory.list(status + SUBRELATIONS), war])
        memory.set_list(self.status(first, second) + SERIALIZABLE, [*memory.list(self.status(first, second) + SERIALIZABLE), war])

    def fill(self):
        """What the recorded runs lack."""
        memory = self.memory
        memory.set(self.state + PLAYER, 2, 4)
        self.fight(5, 33)
        handles = [2 ** 64 - 1, 0, 4713 << 32 | 88, 7 << 32 | 88]
        memory.set_list(self.country(1) + 0x2f8, handles)
        memory.set_list(self.country(77) + 0x2f8, handles[2:3])
        memory.set_list(self.country(2) + 0x310, [51 << 32 | 9, 51 << 32 | 8, 2 ** 64 - 2])
        memory.set_list(self.country(48) + 0x310, [51 << 32 | 7])
        modifiers = lambda entries: [struct.pack("<IIq", key, 0, value) for key, value in entries]
        memory.set_list(self.status(1, 2) + MODIFIERS, modifiers([(3, 5000), (VOLUNTEER_CAPACITY, -70_000), (RIVER_CROSSING, 12_345), (0x400, 1)]), 16)
        memory.set_list(self.status(1, 5) + MODIFIERS, modifiers([(RIVER_CROSSING, -8_000_000_000)]), 16)
        memory.set_list(self.country(1) + 0x1428, [2, 5, 0, 77, 344], 4)
        memory.set_list(self.country(1) + 0x1440, [3, 1, -2, 9, 4], 4)
        memory.set_list(self.country(5) + 0x12f0, [2, 77, 2 ** 32 - 1], 4)
        memory.set_list(self.country(343) + 0x12f0, [38], 4)
        slots = memory.new(4 * 0x1a8)
        for index, token in ((0, b"advisor_one"), (2, b"an_advisor_with_a_longer_token")):
            advisor = memory.new(0x60)
            memory.set(advisor, self.sites[0x2a231d0])
            self.text(advisor + 0x30, token)
            memory.set(slots + index * 0x1a8, advisor)
        memory.put(self.factions[0] + 0x8d0, struct.pack("<QII", slots, 4, 4))
        table = memory.number(self.status(1, 2))
        for diplomacy, statuses in zip(self.diplomacies, self.statuses):
            for raw, status in zip(self.raws, statuses):
                for offset, width, value in ((0, 8, table), (TARGET, 4, raw), (OWNER, 8, diplomacy), *((offset, 8, 0) for offset in (0x240, 0x248, 0x250, 0x258))):
                    if memory.get(status + offset, width) is None:
                        memory.set(status + offset, value, width)
        for raw, other, sent in ((1, 77, (1, -2, 3, 4)), (2, 33, (0, 0, 0, 9)), (5, 0, (2 ** 40, 0, 0, 0))):
            memory.put(self.status(raw, other) + 0x240, struct.pack("<4q", *sent))
        goal = next(goal for diplomacy in self.diplomacies for goal in memory.list(diplomacy + GOALS) if goal)
        memory.set_list(goal + 0x60, [2, 77, 2 ** 32 - 1], 4)
        other, activity = memory.new(0xa0), memory.new(0xa0)
        memory.set(activity, self.sites[0x29c1d40])
        memory.put(activity + 0x10, struct.pack("<IIqqq", 2, 38, 9_000_000, 100_000, -1_700_000))
        memory.set(activity + 0x38, 43_800_024, 4)
        memory.set(activity + 0x50, 43_802_160, 4)
        memory.set(activity + 0x60, 1, 1)
        memory.set_list(activity + 0x68, [9, 3, 2 ** 32 - 1], 4)
        memory.set(activity + 0x80, memory.number(goal + 0x40))
        memory.set(activity + 0x88, 76_543)
        memory.set_list(memory.number(self.country(2) + 0xf90) + 8, [other, activity])
        navy = memory.new(0x40)
        bases = []
        for province in (3838, 0, 11_401):
            harbour = memory.new(0x40)
            memory.set(harbour, self.sites[0x29ef8b0])
            memory.set(harbour + 8, navy)
            memory.set(harbour + 0x10, province, 4)
            bases.append(harbour)
        memory.set(navy + 0x10, 77, 4)
        memory.set_list(navy + 0x18, bases)
        manager = memory.number(self.state + NAVY_MANAGER)
        navies = memory.list(manager + 8)[:3]
        memory.set_list(manager + 8, [*navies, navy, 0, bases[1]])
        states, _, count = struct.unpack("<QII", self.recorded.get(self.state + STATES, 16))
        table = next(self.recorded.number(state) for state in self.recorded.list(self.state + STATES) if self.recorded.number(state))
        owned = []
        for number in (9, 3, count - 1):
            state = self.recorded.number(states + number * 8)
            memory.set(states + number * 8, state)
            memory.set(state, table)
            memory.set(state + 0x58, number, 4)
            owned.append(state)
        memory.set_list(self.objects[0] + 0x478, [*owned, owned[1]])
        exiled = self.diplomacies[self.slots[85]]
        memory.set(exiled + 0x1f0, 2, 4)
        memory.put(exiled + 0x1f8, struct.pack("<qi", 5_432_100, 3))
        memory.put(self.country(85) + 0x340, struct.pack("<ii", -9, 8123))
        memory.set(self.diplomacies[self.slots[113]] + 0x328, 1, 1)
        memory.set(self.diplomacies[self.slots[113]] + 0x338, -7, 4)
        for raw, offset, value in ((2, 0x10d0, -1), (5, 0x10d8, -(2 ** 40)), (33, 0x1f0, -123_456), (33, 0x1f8, -5)):
            memory.set(self.country(raw) + offset, value)

    def text(self, address, data):
        memory = self.memory
        memory.put(address, bytes(32))
        if len(data) < 16:
            memory.put(address, data)
        else:
            source = memory.new(len(data) + 1)
            memory.put(source, data)
            memory.set(address, source)
        memory.put(address + 16, struct.pack("<QQ", len(data), max(15, len(data))))


def write(path, base, sites, last, captures):
    """A trace with these captures: what each changes, and what cannot be read in it."""
    thread, hour, body = last
    raw, held = bytearray(), Memory()

    def step(number, kind, what, hour, body, spans, refused):
        nonlocal raw
        raw += struct.pack("<QIIIiIIII", number, kind, what, thread, hour, len(body), len(spans), len(refused), sum(len(data) for _, data in spans)) + body
        end = 0
        for address, data in spans:
            raw += struct.pack("<Q", address - end)
            end = address + len(data)
        raw += b"".join(struct.pack("<I", len(data)) for _, data in spans)
        raw += b"".join(struct.pack("<Q", address) for address, _ in refused) + b"".join(struct.pack("<I", count) for _, count in refused)
        for address, data in spans:
            before = b"".join(held.pages.get((address + i) // PAGE, (bytes(PAGE),))[0][(address + i) % PAGE:(address + i) % PAGE + 1] for i in range(len(data))) if held.pages else bytes(len(data))
            raw += (int.from_bytes(data, "little") ^ int.from_bytes(before, "little")).to_bytes(len(data), "little")
        for address, data in spans:
            held.put(address, data)

    step(0, SITES, 0, 0, sites, [], [])
    for index, (spans, refused) in enumerate(captures):
        step(index + 1, GATE_CLOSED, 1, hour - len(captures) + 1 + index, body, spans, refused)
    packed = zstandard.ZstdCompressor(3).compress(bytes(raw))
    path.write_bytes(b"BPTRACK1" + struct.pack("<QII", base, len(raw), len(packed)) + packed + bytes(8))


def whole(memory):
    """All that is known, as the spans of a capture."""
    spans = []
    for page in sorted(memory.pages):
        for address, data in memory.known(page * PAGE, PAGE):
            if spans and spans[-1][0] + len(spans[-1][1]) == address:
                spans[-1] = (spans[-1][0], spans[-1][1] + data)
            else:
                spans.append((address, data))
    return spans


def broken(world, seed):
    """Some words of the relations changed or gone, all others as they are. A pointer to a list is null or gone: another one leads
    to rows of which the trace holds some, and `gather` goes on behind a row that cannot be read, where Rust stops."""
    choice, memory = random.Random(seed), world.memory
    words = [(country + DIPLOMACY, 8) for country in world.objects[1:]]
    words += [(diplomacy + offset, 8) for diplomacy in world.diplomacies for offset in (0, 8, 16, 0x2d0, 0x2d8)]
    for row in world.statuses:
        for status in row:
            words += [(status + offset, width) for offset, width in ((0, 8), (TARGET, 4), (OWNER, 8), (WAR, 8), (SUBJECT, 8), (ACCESS, 8), (MODIFIERS, 8), (MODIFIERS + 8, 8), (0x240, 8), (0x258, 8))]
            for relation in (memory.number(status + WAR), memory.number(status + SUBJECT)):
                words += [(relation + offset, width) for offset, width in ((0, 8), (8, 4), (FIRST, 4), (SECOND, 4), (RETIRED, 1))] if relation else []
    lists = {diplomacy + 8 for diplomacy in world.diplomacies}
    navy = memory.list(memory.number(world.state + NAVY_MANAGER) + 8)[-3]
    words += [(navy + offset, 8) for offset in (0x10, 0x18, 0x20)] + [(harbour + offset, 8) for harbour in memory.list(navy + 0x18) for offset in (0, 8, 0x10)]
    lists |= {navy + 0x18}
    spans, refused = {}, []
    for address, width in choice.sample(sorted(set(words)), len(set(words)) // 25):
        old = memory.get(address, width)
        if old is None:
            continue
        how = choice.randrange(3 if address in lists else 5)
        if how < 2:
            refused.append((address, width))
        else:
            value = int.from_bytes(old, "little")
            spans[address] = [0, value ^ 1 << choice.randrange(width * 8), value ^ 1 << choice.randrange(3)][how - 2].to_bytes(width, "little")
    refused = [(address, width) for address, width in sorted(refused) if not any(address < at + 8 and at < address + width for at in spans)]
    return sorted(spans.items()), refused


def main():
    options = argparse.ArgumentParser()
    options.add_argument("trace", type=Path)
    options.add_argument("out", type=Path)
    options.add_argument("--game", type=Path, required=True)
    options.add_argument("--rust", type=Path, required=True)
    options.add_argument("--seed", type=int, default=1, help="the first seed of the damage in the traces of questions")
    options.add_argument("--asks", type=int, default=8, help="how many traces of questions")
    options = options.parse_args()
    options.out.mkdir(parents=True, exist_ok=True)
    recorded, sites, last = last_capture(options.trace)
    world = World(recorded, struct.unpack_from("<Q", last[2])[0])
    world.sites = dict(struct.iter_unpack("<QQ", sites))
    base = struct.unpack("<Q", options.trace.read_bytes()[8:16])[0]
    world.shrink()
    world.fill()
    empty = [([], [])] * 24
    small, zeros = options.out / "small.trace", 0
    over = world.memory.number(world.status(2, 5) + WAR) + RETIRED
    for turn in range(100):
        write(small, base, sites, last, [*empty, (whole(world.memory), []), ([], [])])
        done = subprocess.run([options.rust, "countries", options.game / "hoi4.exe", small], capture_output=True, env={**os.environ, "E4_FROM": "25", "E4_SEEDS": "0"})
        told = done.stderr.decode(errors="replace")
        holes = {(int(address, 16), int(count)) for count, address in re.findall(r"reads (\d+) bytes at (0x[0-9a-f]+)", told)}
        if done.returncode:
            raise SystemExit(told[-2000:])
        if not holes and world.memory.number(over, 1):
            break
        if not holes:
            world.memory.set(over, 1, 1)
        print(turn, *(f"{name}" for name in re.findall(r"hour \d+: (\w+) reads", told)), flush=True)
        for address, count in holes:
            world.take(address - 0x40, count + 0x2000, 3)
            for i in range(count):
                if world.memory.get(address + i, 1) is None:
                    world.memory.put(address + i, b"\0")
                    zeros += 1
    else:
        raise SystemExit(f"the readers still miss {sorted(holes)[:5]}")
    all_of_it = whole(world.memory)
    for number in range(options.asks):
        asks, before = [], {}
        for index in range(26):
            spans, refused = broken(world, options.seed + number * 26 + index)
            now = {**{address: world.memory.get(address, len(data)) for address, data in before.items()}, **dict(spans)}
            before = {**dict(spans), **{address: world.memory.get(address, width) for address, width in refused}}
            asks.append((merged(all_of_it, now) if index == 0 else sorted(now.items()), refused))
        write(options.out / f"asks{number}.trace", base, sites, last, asks)
    print(f"{small}: {sum(len(data) for _, data in all_of_it)} bytes in {len(all_of_it)} stretches after {turn + 1} runs, {zeros} bytes that the trace does not hold are zero")


def merged(spans, changes):
    """The spans with some words changed."""
    memory = Memory()
    for address, data in spans:
        memory.put(address, data)
    for address, data in changes.items():
        memory.put(address, data)
    return whole(memory)


if __name__ == "__main__":
    main()
