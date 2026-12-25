"""python plots.py OUT FIRST_SEED GAMES HOURS [postern] [faults]: writes made-up games of events and decisions, for `parity_k3 plots` and Rust's `plots`.

The script is that of `made.py` with other calls:

- `H place a b c d e f r15 rsi rdi rbp rsp`: a function is called, or a call in the middle of one; what stands up to `E result` happens inside it.
- `T place r15 .. flags rsp`: the game passes a place in the middle of a function, with all its registers.
- `D kind definition country selector`: an effect of a decision runs (politics' hooks), up to `E`. `Q country number before after`: political power changes. `Y country`: a country is made anew.
- `N`: another save is loaded.

A game's functions do here what their names say, on lists that lie as the game's do. The places inside them come with the registers that the hooks read.
"""
import struct
import sys

from made import BASE, COUNTRY, SINGLETON, Ground

EVENT, SCOPE, DELAYED, COMMAND = 0x2A16008, 0x2852168, 0x2864858, 0x29B6CE0
DECISION, STATUS, COOLDOWN, MISSION, TARGETED, TARGET, POLITICS = 0x2868570, 0x2868760, 0x28685F0, 0x2868640, 0x28686A8, 0x27E3640, 0x29CCB08
TAKEN, REENABLE, REMOVAL, TIMED, AGAINST, AGAINST_TIMED = range(6)
LISTS = (0x40, 0x58, 0x70, 0xA0, 0xE8, 0x100)
CANDIDATES = (0x160, 0x178, 0x190, 0x1A8)
REGISTERS = ("r15", "r14", "r13", "r12", "r11", "r10", "r9", "r8", "rdi", "rsi", "rbp", "rbx", "rdx", "rcx", "rax", "flags", "rsp")


class Plot(Ground):
    def __init__(self, seed, postern, faults):
        super().__init__(seed, postern)
        self.faults, self.stack = faults, 0x7000_0000
        self.state = self.take(0x800)
        self.u64(BASE + SINGLETON, self.state)
        self.u8(BASE + 0x33DDAA2, 0)
        self.u32(self.state + 0x720, seed)
        self.clock()
        self.countries, self.pending, self.fired, self.reserved = [], [], [], self.take(0x2000)
        self.u64(self.reserved, BASE + COUNTRY)
        self.next_instance = 1
        self.events = [self.event(i) for i in range(6)]
        self.decisions = [self.decision(i) for i in range(10)]
        for i in range(self.draw.randint(1, 4)):
            self.countries.append(self.country(i + 1))
        self.world()
        self.scopes = [self.scope(self.draw.choice(self.countries)) for _ in range(5)]
        for scope in self.scopes:
            for at in (0x18, 0x20, 0x28):
                self.u64(scope + at, self.draw.choice(self.scopes) if self.draw.random() < 0.4 else scope)
        for _ in range(self.draw.randrange(4)):
            self.wait(told=False)
        for event in self.events[:2]:
            if self.draw.random() < 0.5:
                self.fired.append(event)
        self.store_fired()
        for country in self.countries:
            self.fill(country)

    def world(self):
        data, links = self.take(8 * (len(self.countries) + 1)), self.take(4 * 64)
        self.u64(data, self.reserved)
        for country in self.countries:
            self.u64(data + country["slot"] * 8, country["at"])
            self.u32(links + country["slot"] * 4, country["slot"])
            self.u32(links + country["id"] * 4, country["slot"])
        self.list(self.state + 0x310, data, len(self.countries) + 1)
        self.list(self.state + 0x340, links, 64)

    def event(self, i):
        at = self.take(0x440)
        self.u64(at, BASE + EVENT)
        self.u64(at + 8, (i + 1) << 32 | 9)
        self.text(at + 0x20, self.draw.choice((b"news.%d" % i, b"a_long_name_of_events.%d" % i, b"Upper.%d" % i)))
        self.list(at + 0x368, 0, 0)
        self.u32(at + 0x374, self.draw.randrange(3))
        self.u8(at + 0x424, int(self.draw.random() < 0.3))
        return at

    def decision(self, i):
        """The first five are missions and plain ones, the others are aimed at somebody."""
        at = self.take(0xB08)
        self.u64(at, BASE + DECISION)
        self.text(at + 0x120, b"decision_%d" % i if i % 3 else b"a_decision_with_a_long_name_%d" % i)
        self.u8(at + 0x960, int(self.draw.random() < 0.3))
        self.u8(at + 0xB00, int(i >= 8))
        self.u8(at + 0x21, int(i == 6))
        return at

    def country(self, slot):
        at, status, politics = self.take(0x2000), self.take(0x1D0), self.take(0x200)
        own = slot if self.draw.random() < 0.7 else 40 + slot
        country = {"at": at, "id": own, "slot": slot, "status": status, "lists": [[] for _ in range(6)], "coming": [], "candidates": [[] for _ in range(4)], "ignored": [], "power": 5_000_000}
        self.u64(at, BASE + COUNTRY)
        self.u32(at + 8, own)
        self.u32(at + 0xC, self.draw.randrange(3))
        self.text(at + 0x10, b"Land %d" % slot)
        self.text(at + 0x30, b"Landish %d" % slot)
        self.text(at + 0x50, b"the long and definite Land %d" % slot)
        self.u64(at + 0xFA0, status)
        self.u64(at + 0xF90, politics)
        self.u64(politics, BASE + POLITICS)
        self.u64(politics + 0xC8, at)
        self.u64(politics + 0xE0, country["power"])
        self.u64(status, BASE + STATUS)
        self.u64(status + 8, at)
        number = self.take(16)
        self.u32(number, own)
        country["number"] = number
        self.list(at + 0x14F8, 0, 0)
        return country

    def fill(self, country):
        draw = self.draw
        for _ in range(draw.randrange(3)):
            country["lists"][TAKEN].append(draw.choice(self.decisions[:5]))
        for kind, make in ((REENABLE, self.cooldown), (REMOVAL, self.cooldown), (TIMED, self.mission), (AGAINST, self.against), (AGAINST_TIMED, self.against_timed)):
            country["lists"][kind] = [make() for _ in range(draw.randrange(4))]
        for kind in range(6):
            self.store(country, kind)
        count = draw.randrange(3)
        items = self.take(0x18 * count) if count else 0
        for i in range(count):
            self.u64(items + i * 0x18, BASE + 0x2868710)
            self.u64(items + i * 0x18 + 8, draw.choice(self.decisions))
            self.u32(items + i * 0x18 + 0x10, draw.randrange(5))
            self.u32(items + i * 0x18 + 0x14, draw.randrange(5))
        self.list(country["status"] + 0x148, items, count)
        for kind in range(4):
            country["candidates"][kind] = [self.candidate() for _ in range(draw.randrange(3))]
            self.store_candidates(country, kind)
        country["ignored"] = [b"token_%d" % i for i in range(draw.randrange(3))]
        self.store_ignored(country)
        for _ in range(draw.randrange(3)):
            country["coming"].append(self.coming())
        self.store_coming(country)

    def scope(self, country):
        at = self.take(0xB0)
        self.u64(at, BASE + SCOPE)
        self.u32(at + 8, country["id"])
        self.u64(at + 0xC, self.draw.randrange(1 << 40))
        self.u32(at + 0xA8, self.draw.randrange(9))
        for offset in (0x18, 0x20, 0x28):
            self.u64(at + offset, at)
        for offset in (0x50, 0x68, 0x88):
            if self.draw.random() < 0.3:
                self.u64(at + offset, self.draw.randrange(1 << 40))
        return at

    def someone(self): return self.draw.choice(self.countries)
    def days(self): return self.draw.randint(-1, 60)

    def cooldown(self, definition=None):
        at = self.take(0x18)
        self.u64(at, BASE + COOLDOWN)
        self.u64(at + 8, definition or self.draw.choice(self.decisions[:5]))
        self.u32(at + 0x10, self.days())
        return at

    def mission(self, definition=None, days=None):
        at = self.take(0x20)
        self.u64(at, BASE + MISSION)
        self.u64(at + 0x10, definition or self.draw.choice(self.decisions[:5]))
        self.u32(at + 0x18, self.days() if days is None else days)
        self.u32(at + 0x1C, self.draw.randrange(5) if days is None else 0)
        return at

    def against(self, timed=False, definition=None):
        at = self.take(0x38)
        self.u64(at, BASE + TARGETED)
        self.u64(at + 0x10, definition or self.draw.choice(self.decisions[8:] if timed else self.decisions[5:8]))
        self.u64(at + 0x18, BASE + TARGET)
        self.u32(at + 0x20, self.someone()["id"] if self.draw.random() < 0.6 else self.draw.choice((0, 0xFFFF_FFFF)))
        self.u32(at + 0x24, self.draw.randrange(9))
        self.u32(at + 0x28, self.draw.randrange(4))
        self.u8(at + 0x2C, int(self.draw.random() < 0.2))
        self.u32(at + 0x30, self.days())
        return at

    def against_timed(self): return self.against(True)

    def store(self, country, kind):
        entries = country["lists"][kind]
        data = self.take(8 * len(entries)) if entries else 0
        for i, one in enumerate(entries):
            self.u64(data + i * 8, one)
        self.list(country["status"] + LISTS[kind], data, len(entries))
        return data

    def candidate(self):
        definition = self.draw.choice(self.decisions[5:])
        return self.someone()["id"], definition, self.someone()["id"]

    def store_candidates(self, country, kind):
        rows = country["candidates"][kind]
        data = self.take(0x18 * len(rows)) if rows else 0
        for i, (target, definition, root) in enumerate(rows):
            self.write(data + i * 0x18, struct.pack("<IIQII", target, 0, definition, root, 0))
        self.list(country["status"] + CANDIDATES[kind], data, len(rows))

    def store_ignored(self, country):
        rows = country["ignored"]
        data = self.take(40 * len(rows)) if rows else 0
        for i, token in enumerate(rows):
            self.text(data + i * 40, token)
        self.list(country["at"] + 0x14F8, data, len(rows))

    def coming(self):
        at = self.take(0xD0)
        inner = self.scope(self.someone())
        self.write(at + 0x10, struct.pack("<QIQ", BASE + SCOPE, self.someone()["id"], 7))
        for offset in (0x18, 0x20, 0x28):
            self.u64(at + 0x10 + offset, inner)
        self.u64(at, BASE + DELAYED)
        self.u64(at + 8, self.draw.choice(self.events))
        self.u32(at + 0xC0, self.someone()["id"])
        self.u32(at + 0xC4, self.draw.randint(0, 40))
        return at

    def store_coming(self, country):
        rows = country["coming"]
        data = self.take(8 * len(rows)) if rows else 0
        for i, one in enumerate(rows):
            self.u64(data + i * 8, one)
        self.list(country["at"] + 0x1290, data, len(rows))

    def store_pending(self):
        data = self.take(0x38 * len(self.pending)) if self.pending else 0
        for i, (instance, event, scope, actor, due) in enumerate(self.pending):
            self.write(data + i * 0x38, struct.pack("<IIQQIIQII", instance, 0, event, scope, actor, 0, 0, due, 0))
        self.list(self.state + 0x560, data, len(self.pending))

    def store_fired(self):
        heads = self.take(8 * 4)
        buckets = {}
        for event in self.fired:
            node, bucket = self.take(0x10), event // 16 % 4
            self.write(node, struct.pack("<QQ", event, buckets.get(bucket, 0)))
            buckets[bucket] = node
        for bucket, node in buckets.items():
            self.u64(heads + bucket * 8, node)
        self.write(self.state + 0x538, struct.pack("<IIQ", len(self.fired), 4, heads))

    def call(self, place, *arguments, result=0, inside=None, r15=0, rsi=0, rdi=0, rbp=0, rsp=0):
        words = [*arguments, *(self.draw.randrange(99) for _ in range(6 - len(arguments))), r15, rsi, rdi, rbp, rsp]
        self.lines.append(f"H {place:x} " + " ".join(f"{word & 0xFFFF_FFFF_FFFF_FFFF:x}" for word in words))
        if inside:
            found = inside()
            result = found if isinstance(found, int) and not isinstance(found, bool) else result
        self.lines.append(f"E {result:x}")

    def passes(self, place, **registers):
        """A place in the middle of a function. In the moved build some of the registers are others."""
        words = [registers.get(name, self.draw.randrange(1 << 20)) & 0xFFFF_FFFF_FFFF_FFFF for name in REGISTERS]
        self.lines.append(f"T {place:x} " + " ".join(f"{word:x}" for word in words))

    def runs(self, kind, definition, country, selector=0, inside=None):
        self.lines.append(f"D {kind} {definition:x} {country['at']:x} {selector:x}")
        if inside:
            inside()
        self.lines.append("E 0")

    def drop(self, country, kind, at):
        """The last one takes the place of the one that goes."""
        entries = country["lists"][kind]
        last = entries.pop()
        if at < len(entries):
            entries[at] = last
        self.store(country, kind)

    def forget(self, one, size): self.give(one, size)

    def place(self, one):
        at = self.take(16)
        self.u64(at, one)
        return at

    def wait(self, told=True):
        event, scope = self.draw.choice(self.events), self.draw.choice(self.scopes) if hasattr(self, "scopes") and self.scopes else 0
        instance, actor = self.next_instance, self.someone()["id"]
        self.next_instance += 1

        def settle():
            self.pending.append((instance, event, scope, actor, self.hour + 24 * self.draw.randrange(1, 9)))
            self.store_pending()

        if told:
            self.call(0x1E1650, self.state, event, 0, scope, result=instance, inside=settle)
        elif scope:
            settle()
        return instance, event

    def fire(self, effect=None):
        """An event fires: at the scope and the receiver that its function keeps in its frame."""
        event, scope, actor, target = self.draw.choice(self.events), self.draw.choice(self.scopes), self.someone(), self.someone()
        frame = self.take(0x200)
        self.u64(frame + 0x1A0, actor["number"])
        self.u64(frame + 0x1B0, scope)
        self.passes(0xA5B163, rsi=event, rbp=frame, r13=target["number"])
        choice = self.draw.random()
        if choice < 0.5:
            instance = self.next_instance
            self.next_instance += 1

            def settle():
                self.pending.append((instance, event, scope, actor["id"], self.hour + 24))
                self.store_pending()

            self.call(0x1E1650, self.state, event, 0, scope, result=instance, inside=settle)
        elif choice < 0.7 and self.pending:
            self.passes(0xA5B389, rsi=event, rbp=frame, rdi=self.draw.choice(self.pending)[0])
        if self.draw.random() < 0.3:
            self.insert_fired(event)
        if effect:
            effect()

    def insert_fired(self, event):
        def settle():
            if event not in self.fired:
                self.fired.append(event)
            self.store_fired()

        self.call(0x1E0810, self.state + 0x538, event, inside=settle)

    def retire_fired(self):
        def settle():
            for event in list(self.fired):
                if self.draw.random() < 0.5:
                    self.passes(0x1F061F, rsi=self.state, rdi=event)
                    self.fired.remove(event)
            self.store_fired()

        self.call(0xA5A6A7, self.state, 0, 0, inside=settle)

    def answer(self):
        if not self.pending:
            return
        at = self.draw.randrange(len(self.pending))
        instance, event, _, _, _ = self.pending[at]
        command = self.take(0x100)
        self.u64(command, BASE + COMMAND)
        self.u32(command + 0x28, instance)
        self.u32(command + 0x34, self.someone()["id"])
        own = command + 0x38
        self.u64(own, BASE + SCOPE)
        self.u32(own + 8, self.someone()["id"])
        for offset in (0x18, 0x20, 0x28):
            self.u64(own + offset, self.draw.choice(self.scopes))
        self.passes(self.draw.choice((0x120C6C2, 0x120C67D)), rbx=event, rsi=own, rdi=self.draw.randrange(4))
        if self.draw.random() < 0.7:
            def settle():
                self.pending.pop(at)
                self.store_pending()

            self.call(0x201BD0, self.state, instance, inside=settle if self.draw.random() < 0.9 else None)

    def expire(self):
        if not self.pending:
            return
        at = self.draw.randrange(len(self.pending))

        def settle():
            self.pending.pop(at)
            self.store_pending()

        self.call(0x2062B0, self.state + 0x560, at, inside=settle)

    def schedule(self, country):
        def settle():
            country["coming"].append(self.coming())
            self.store_coming(country)

        self.call(0x7183D0, country["at"], 5, 0, 1, inside=settle)

    def count_down(self, country):
        def settle():
            at = 0
            while at < len(country["coming"]):
                event = country["coming"][at]
                fate = self.draw.random()
                if fate < 0.6:
                    at += 1
                    continue
                fires = fate < 0.85
                if fires:
                    self.passes(0x744856, rdi=country["at"], rsi=at, rbx=event)
                    if self.draw.random() < 0.6:
                        self.fire()
                self.passes(0x744912, rdi=country["at"], r8=at, rbx=event)
                country["coming"][at] = country["coming"][-1]
                country["coming"].pop()
                self.store_coming(country)
                self.call(0x716AE0, event, 1, inside=lambda: self.forget(event, 0xD0))

        self.call(0x744760, country["at"], inside=settle)

    def effects(self):
        if self.draw.random() < 0.25:
            self.fire()

    def hourly(self, country):
        """All that the game does with a country's decisions in an hour, in its order."""
        status, draw, lists = country["status"], self.draw, country["lists"]
        is_daily = draw.random() < 0.5

        def cooldowns():
            at = 0
            while at < len(lists[REENABLE]):
                if draw.random() < 0.3:
                    one, last = lists[REENABLE][at], len(lists[REENABLE]) - 1
                    if at < last:
                        self.passes(0x777F51 if is_hourly else 0x77F59D, r8=one, rbp=status, r14=status)
                        lists[REENABLE][at], lists[REENABLE][last] = lists[REENABLE][last], 0
                        self.store(country, REENABLE)
                    # The last one has nothing to be swapped for, so the game goes past that place and only erases it.
                    self.call(0x77D750, status + LISTS[REENABLE], last, last + 1, inside=lambda: self.keep(country, REENABLE, last))
                    self.forget(one, 0x18)
                else:
                    at += 1

        is_hourly = draw.random() < 0.8

        def inside():
            if draw.random() < 0.9:
                self.passes(0x777F07 if is_hourly else 0x77F542, rbp=status, r14=status)
                cooldowns()
            if not is_daily:
                return
            self.call(0x77F130, status, self.hour, inside=lambda: self.missions(country))
            self.call(0x77ECD0, status, self.hour, inside=lambda: self.aimed(country))
            self.call(0x77EE10, status, self.hour, inside=lambda: self.aimed_missions(country))
            self.call(0x77F660, status, self.hour, inside=lambda: self.removals(country))
            self.call(0x780140, status, self.hour, inside=lambda: self.taken_away(country))
            if draw.random() < 0.7:
                self.candidates(country)

        self.call(0x777E30 if is_hourly else 0x77F510, status, self.hour, inside=inside)

    def missions(self, country):
        status, draw, entries = country["status"], self.draw, country["lists"][TIMED]
        at = 0
        while at < len(entries):
            one = entries[at]
            fate = draw.random()
            if fate < 0.5:
                at += 1
                continue
            definition = self.definition_of(one, 0x10)
            if fate < 0.58:
                self.passes(draw.choice((0x77F2CA, 0x77F305)), rbx=one)
                self.passes(0x77F23A, rbx=one, rsi=status)
                self.call(0x770360, definition, country["at"], 0, inside=self.effects)
            elif fate < 0.68:
                self.passes(draw.choice((0x77F295, 0x77F344)), rbx=one)
                self.passes(0x77F371, rbx=one, rsi=status)
                self.call(0x770120, definition, country["at"], 0, inside=self.effects)
            elif fate < 0.82:
                self.u32(one + 0x1C, 1)
                self.passes(0x77F3E9, rbx=one, rsi=status)
                self.runs("mission", definition, country, inside=self.effects)
            else:
                self.u32(one + 0x1C, 3)
                self.passes(0x77F4B8, rbx=one, rsi=status)
                self.runs("timeout", definition, country, self.target(), inside=self.effects)
            if draw.random() < 0.7:
                self.passes(0x77F1BF, rbx=one)
                self.drop(country, TIMED, at)
                self.forget(one, 0x20)
            else:
                at += 1

    def target(self):
        at = self.take(0x10)
        self.u64(at, BASE + TARGET)
        self.u32(at + 8, self.someone()["id"] if self.draw.random() < 0.6 else 0)
        self.u32(at + 0xC, self.draw.randrange(9))
        return at

    def definition_of(self, one, offset):
        return self.known[one + offset]

    def aimed(self, country):
        status, draw, entries = country["status"], self.draw, country["lists"][AGAINST]
        at = 0
        while at < len(entries):
            one, fate = entries[at], draw.random()
            if fate < 0.5:
                at += 1
                continue
            definition = self.definition_of(one, 0x10)
            if fate < 0.65:
                self.passes(0x77ED46, rbx=one, rsi=status)
                self.u32(one + 0x28, 0)
            elif fate < 0.8:
                self.passes(0x77ED67, rbx=one)
                self.call(0x7705A0, definition, country["at"], one + 0x18, inside=self.effects)
            else:
                self.passes(0x77ED97, rbx=one)
                self.passes(0x77EDCA, rbx=one, rsi=status)
                self.call(0x770BE0, definition, country["at"], one + 0x18, inside=self.effects)
            at += 1
        for at in reversed(range(len(entries))):
            if draw.random() < 0.3:
                one = entries[at]
                self.call(0x7805FE, status + LISTS[AGAINST], self.place(one), 0, result=1, inside=lambda: self.drop(country, AGAINST, at))
                self.forget(one, 0x38)

    def aimed_missions(self, country):
        status, draw, entries = country["status"], self.draw, country["lists"][AGAINST_TIMED]
        own = {"rbp": status, "rsi": status}
        for one in list(entries):
            fate = draw.random()
            definition = self.definition_of(one, 0x10)
            if fate < 0.4:
                continue
            if fate < 0.5:
                self.u32(one + 0x30, 0)
                self.passes(0x77EF1A, rbx=one, **own)
                self.u32(one + 0x28, 0)
            elif fate < 0.6:
                self.passes(draw.choice((0x77EF4B, 0x77EFB9)), rbx=one)
                self.passes(0x77EFE9, rbx=one, rax=self.days(), **own)
                self.u32(one + 0x28, 2)
                self.call(0x7705A0, definition, country["at"], one + 0x18, inside=self.effects)
            elif fate < 0.7:
                self.passes(0x77EF75, rbx=one)
                self.passes(0x77EEBF, rbx=one, **own)
                self.call(0x770BE0, definition, country["at"], one + 0x18, inside=self.effects)
            elif fate < 0.8:
                self.u32(one + 0x28, 1)
                self.passes(0x77F03F, rbx=one, rcx=1, **own)
                self.call(0x7708C0, definition, country["at"], one + 0x18, inside=self.effects)
            elif fate < 0.9:
                self.u32(one + 0x28, 3)
                self.passes(0x77F079, rbx=one, rcx=3, **own)
                self.call(0x7708C0, definition, country["at"], one + 0x18, inside=self.effects)
            else:
                self.u32(one + 0x30, self.days())
                self.passes(0x77F0ED, rbx=one, **own)
        for at in reversed(range(len(entries))):
            if draw.random() < 0.3:
                one = entries[at]
                self.call(0x78060E, status + LISTS[AGAINST_TIMED], self.place(one), 0, result=1, inside=lambda: self.drop(country, AGAINST_TIMED, at))
                self.forget(one, 0x38)

    def removals(self, country):
        status, draw, entries = country["status"], self.draw, country["lists"][REMOVAL]
        self.u8(status + 0x1C1, 1 if draw.random() < 0.1 else 0)
        at = 0
        while at < len(entries):
            one, fate = entries[at], draw.random()
            if fate < 0.5:
                at += 1
                continue
            definition, place = self.definition_of(one, 8), self.place(one)
            taken = definition in country["lists"][TAKEN]
            self.passes(0x77F770, r14=place, rax=int(taken), rdi=status, rbx=definition)
            if taken:
                self.drop(country, TAKEN, country["lists"][TAKEN].index(definition))
            self.passes(0x77F79A, rbx=definition, rdi=status)
            self.call(0x770360, definition, country["at"], 0, inside=self.effects)
            if fate < 0.75:
                def move():
                    country["lists"][REENABLE].append(one)
                    self.store(country, REENABLE)

                self.call(0x77F7D3, status + LISTS[REENABLE], place, 0, inside=move)
                self.drop(country, REMOVAL, at)
            else:
                self.passes(0x77F7FB, r8=one)
                self.drop(country, REMOVAL, at)
                self.forget(one, 0x18)
        self.u8(status + 0x1C1, 0)

    def taken_away(self, country):
        status, draw, entries = country["status"], self.draw, country["lists"][TAKEN]
        for at in reversed(range(len(entries))):
            if draw.random() < 0.3:
                definition = entries[at]
                self.passes(0x7802C5, r13=at * 8, rsi=status, rdi=definition)
                self.drop(country, TAKEN, at)
                timer = next((one for one in country["lists"][REMOVAL] if self.definition_of(one, 8) == definition), None)
                if timer and draw.random() < 0.6:
                    at_timer = country["lists"][REMOVAL].index(timer)

                    def move():
                        country["lists"][REENABLE].append(timer)
                        self.store(country, REENABLE)

                    self.call(0x7802F7, status + LISTS[REENABLE], self.place(timer), 0, inside=move)
                    self.drop(country, REMOVAL, at_timer)
                elif timer:
                    self.passes(0x78037C, r8=self.place(timer))
                    self.drop(country, REMOVAL, country["lists"][REMOVAL].index(timer))
                    self.forget(timer, 0x18)
                elif draw.random() < 0.4:
                    fresh = self.cooldown(definition)

                    def put():
                        country["lists"][REENABLE].append(fresh)
                        self.store(country, REENABLE)

                    self.call(0x780336, status + LISTS[REENABLE], self.place(fresh), 0, inside=put)
                elif draw.random() < 0.3:
                    self.passes(0x78037C, r8=self.place(0))

    def candidates(self, country):
        status, draw = country["status"], self.draw

        def more(kind, count):
            country["candidates"][kind] += [self.candidate() for _ in range(count)]
            self.store_candidates(country, kind)

        for kind in range(4):
            country["candidates"][kind] = []
            self.store_candidates(country, kind)
        self.call(0x76EF60, status, 0, 0) if draw.random() < 0.5 else None
        first = status + CANDIDATES[0]
        for _ in range(draw.randrange(3)):
            self.call(0x76A610, first, 1, 2, 3, inside=lambda: more(0, draw.choice((0, 1, 2, 40))))
        for definition in self.decisions[5:8]:
            if draw.random() < 0.4:
                self.call(0x76F400, 0, definition, 0, first, inside=lambda: more(0, draw.randrange(3)))
        for place in (0x76CEF0, 0x76D180, 0x76D310, 0x76D4A0):
            if draw.random() < 0.3:
                kind = draw.randrange(2)
                closure = self.place(self.place(status + CANDIDATES[kind]))
                self.call(place, closure, 0, inside=lambda: more(kind, draw.randrange(3)))

        def sift():
            for kind in (2, 3):
                country["candidates"][kind] = country["candidates"][kind - 2][::2]
                self.store_candidates(country, kind)

        self.call(0x77A4E0, status, inside=sift)
        self.call(0x780440, status, 0, 0)

    def take_decision(self, country):
        """Somebody takes a decision: it goes among those taken, with the timers that it has."""
        status, draw, definition = country["status"], self.draw, self.draw.choice(self.decisions[:5])

        def settle():
            self.effects()
            country["lists"][TAKEN].append(definition)
            self.call(0x77D9B7, status + LISTS[TAKEN], self.place(definition), 0, inside=lambda: self.store(country, TAKEN) and None)
            if draw.random() < 0.6:
                timer = self.cooldown(definition)

                def put():
                    country["lists"][REMOVAL].append(timer)
                    self.store(country, REMOVAL)

                self.call(0x77DA64, status + LISTS[REMOVAL], self.place(timer), 0, inside=put)
            self.power(country, -draw.randrange(9) * 100_000)

        self.runs("decision", definition, country, inside=settle)

    def power(self, country, change):
        before = country["power"]
        country["power"] += change
        politics = self.known[country["at"] + 0xF90]
        self.u64(politics + 0xE0, country["power"])
        self.lines.append(f"Q {country['at']:x} {country['id']} {before} {country['power']}")

    def take_against(self, country):
        """One against somebody: carried out, activated, and the player's choice of one that runs."""
        status, draw = country["status"], self.draw
        timed = draw.random() < 0.5
        kind = AGAINST_TIMED if timed else AGAINST
        definition = draw.choice(self.decisions[8:] if timed else self.decisions[5:8])
        target = self.target()

        def activate():
            one = self.against(timed, definition)
            self.u32(one + 0x28, 0)
            country["lists"][kind].append(one)
            self.store(country, kind)

        def settle():
            entries = country["lists"][kind]
            if entries and draw.random() < 0.5:
                one = draw.choice(entries)
                self.u32(one + 0x30, self.days())
                self.passes(0x77DD79, rsi=one)
            else:
                self.call(0x7708C0, definition, country["at"], target, inside=self.effects)
                self.call(0x76DE20, status, definition, target, inside=activate)

        self.call(0x77DAB0, status, definition, target, 0, 1, inside=settle)

    def activate(self, country):
        """Missions begin by themselves, or because a script says so."""
        status, draw = country["status"], self.draw
        scripted = draw.random() < 0.5
        definition, days, entries = draw.choice(self.decisions[:5]), self.days(), country["lists"][TIMED]
        registers = {"rbp": definition if self.moved else 5, "r14": 5 if self.moved else definition, "r15": status, "r12": days} if scripted else {"rbp": status, "rsi": definition, "r12": days}

        def settle():
            own = [one for one in entries if self.definition_of(one, 0x10) == definition]
            if own and draw.random() < 0.6:
                one = own[0]
                self.passes(0x76E0B0 if scripted else 0x77FA7D, rdi=one, **registers)
                self.u32(one + 0x18, days)
                self.u32(one + 0x1C, 0)
            else:
                entries.append(self.mission(definition, days))
                self.store(country, TIMED)
                self.passes(0x76E082 if scripted else 0x77FA2B, **registers)

        self.call(0x76DFD0 if scripted else 0x77F850, status, definition, 0, inside=settle)

    def select(self, country):
        if country["lists"][TIMED]:
            one = self.draw.choice(country["lists"][TIMED])

            def settle():
                self.passes(0x77DE4B, rdi=5 if self.moved else one, rbx=one if self.moved else 5)
                self.u32(one + 0x18, self.days())
                self.u32(one + 0x1C, 1)

            self.call(0x77DDC0, country["status"], 0, 0, inside=settle)

    def commands(self, country):
        status, draw = country["status"], self.draw
        against = country["lists"][AGAINST] + country["lists"][AGAINST_TIMED]
        choice = draw.randrange(9)
        if choice == 0 and against:
            one, now = draw.choice(against), draw.randrange(2)
            self.call(0x11E1280, 1, 2, 3, inside=lambda: (self.passes(0x11E138F, rcx=one), self.u8(one + 0x2C, now)) and None)
        elif choice == 1 and against:
            def all_of_them():
                for one in against:
                    chosen = draw.random() < 0.6
                    self.call(0x11E0DCC, 1, one, 0, result=0x100 + int(chosen))
                    if chosen:
                        self.u8(one + 0x2C, draw.randrange(2))

            self.call(0x11E0D10, 1, 2, 3, inside=all_of_them)
        elif choice == 2 and against:
            def ask():
                one = draw.choice(against)
                self.call(draw.choice((0x377989, 0x377990)), status, 0, 0, result=one if draw.random() < 0.8 else 0)
                self.u8(one + 0x2D, 1)

            self.call(0x377860, 1, 2, 3, inside=ask)
        elif choice == 3 and against:
            one = draw.choice(against)
            is_timed = one in country["lists"][AGAINST_TIMED]
            state, days = draw.randrange(4), self.days()
            if is_timed or draw.random() < 0.5:
                self.call(0x3606DB, one, days, 0, inside=lambda: self.u32(one + 0x30, days))
            self.call(0x3606E5, one, state, 0, inside=lambda: self.u32(one + 0x28, state))
        elif choice == 4 and against:
            one, days = draw.choice(against), self.days()
            self.call(draw.choice((0x272008, 0x27208D)), one, days, 0, inside=lambda: self.u32(one + 0x30, days))
        elif choice == 5 and country["lists"][TIMED]:
            one, scope = draw.choice(country["lists"][TIMED]), draw.choice(self.scopes)
            if draw.random() < 0.5:
                self.call(0x3623E1, one, 5, r15=scope, inside=lambda: self.u32(one + 0x18, self.days()))
            else:
                self.call(0x77E200, one, country["number"], inside=lambda: self.u32(one + 0x18, self.days()))
        elif choice == 6 and country["lists"][REMOVAL]:
            one, scope = draw.choice(country["lists"][REMOVAL]), draw.choice(self.scopes)
            self.call(0x36245C, one, 5, rsi=scope, inside=lambda: self.u32(one + 0x10, self.days()))
        elif choice == 7:
            token = self.take(0x40)
            self.text(token, draw.choice((b"token_1", b"another_token_that_is_long")))
            ignores = draw.random() < 0.6

            def settle():
                if ignores and len(country["ignored"]) < 5:
                    country["ignored"].append(b"token_%d" % len(country["ignored"]))
                elif not ignores and country["ignored"]:
                    country["ignored"].pop()
                self.store_ignored(country)

            self.call(0x1581A10 if ignores else 0x1581EA0, country["at"] + 0x14F0, token, inside=settle)
        elif choice == 8:
            self.call(0x77FFE0, status, draw.choice(self.decisions), draw.randrange(5))

    def scripts(self, country):
        """Effects of scripts that take decisions, missions and cooldowns away."""
        status, draw, lists = country["status"], self.draw, country["lists"]
        choice = draw.randrange(4)
        if choice == 0 and lists[TAKEN]:
            definition = draw.choice(lists[TAKEN])

            def settle():
                lists[TAKEN][:] = [one for one in lists[TAKEN] if one != definition]
                self.store(country, TAKEN)

            self.call(0x77D520, status, definition, 0, inside=settle)
        elif choice == 1 and lists[TIMED]:
            one = draw.choice(lists[TIMED])

            def settle():
                self.passes(0x77D8AC, r14=one)
                self.drop(country, TIMED, lists[TIMED].index(one))
                self.forget(one, 0x20)

            self.call(0x77D840, status, self.definition_of(one, 0x10), 0, inside=settle)
        elif choice == 2 and (lists[REENABLE] or lists[REMOVAL]):
            definition = self.definition_of(draw.choice(lists[REENABLE] + lists[REMOVAL]), 8)

            def settle():
                for kind in (REMOVAL, REENABLE):
                    own = [one for one in lists[kind] if self.definition_of(one, 8) == definition]
                    if not own:
                        continue
                    rest = [one for one in lists[kind] if one not in own]
                    lists[kind][:] = rest + own
                    self.store(country, kind)
                    self.call(0x77D750, status + LISTS[kind], len(rest), len(rest) + len(own), inside=lambda: self.keep(country, kind, len(rest)))
                    for one in own:
                        self.forget(one, 0x18)

            self.call(0x77D5F0, status, definition, inside=settle)
        elif choice == 3 and draw.random() < 0.2:
            self.call(draw.choice((0x76EF60, 0x77BBC0)), status, 1, 0)

    def keep(self, country, kind, count):
        del country["lists"][kind][count:]
        self.store(country, kind)

    def annex(self):
        frame, winner, loser = self.take(0x200), self.someone(), self.someone()
        for at, country in ((0xA0, winner), (0x150, loser)):
            self.u64(frame + at, BASE + SCOPE)
            self.u32(frame + at + 8, country["id"])
        for offset in (0x18, 0x20, 0x28):
            self.u64(frame + 0xA0 + offset, frame + 0x150)
            self.u64(frame + 0x150 + offset, frame + 0x150)
        self.call(0x71D4C8, 1, 2, frame + 0xA0, 0, rbp=frame, inside=self.effects)

    def break_something(self):
        country, choice = self.someone(), self.draw.randrange(6)
        if choice == 0:
            self.passes(0x77F371, rbx=0x7000_0000_0000, rsi=country["status"])
        elif choice == 1:
            self.call(0x77F130, 0x7000_0000_0000, 5)
        elif choice == 2 and self.pending:
            self.call(0x201BD0, self.state, self.pending[0][0], inside=lambda: (self.pending.clear(), self.store_pending()) and None)
        elif choice == 3 and country["lists"][TIMED]:
            one = country["lists"][TIMED][0]
            self.u64(one, 1)
            self.passes(0x77F3E9, rbx=one, rsi=country["status"])
            self.u64(one, BASE + MISSION)
        elif choice == 4:
            self.passes(0x77FA7D, rbp=country["status"], rsi=self.decisions[0], rdi=5)
        elif choice == 5:
            self.lines.append(f"Y {country['at']:x}")

    def step(self):
        draw, country, chance = self.draw, self.someone(), self.draw.random()
        if chance < 0.12:
            self.fire()
        elif chance < 0.2:
            self.answer()
        elif chance < 0.24:
            self.expire()
        elif chance < 0.28:
            self.schedule(country)
        elif chance < 0.3:
            self.retire_fired()
        elif chance < 0.42:
            self.take_decision(country)
        elif chance < 0.52:
            self.take_against(country)
        elif chance < 0.6:
            self.activate(country)
        elif chance < 0.64:
            self.select(country)
        elif chance < 0.8:
            self.commands(country)
        elif chance < 0.88:
            self.scripts(country)
        elif chance < 0.9:
            self.annex()
        elif chance < 0.93:
            self.power(country, draw.randint(-9, 9) * 100_000)

    def play(self, hours):
        self.look()
        for _ in range(hours):
            draw, jump = self.draw, 1
            if self.faults and draw.random() < 0.02:
                jump = draw.randint(2, 9)
            if jump != 1 or self.faults and draw.random() < 0.02:
                self.branch += 1
                self.lines.append("N")
            self.hour += jump
            self.clock()
            for country in self.countries:
                self.hourly(country)
                self.count_down(country)
            for _ in range(draw.choice((0, 1, 3, 8))):
                self.step()
            if self.faults and draw.random() < 0.08:
                self.break_something()
            self.look(forced=self.faults and draw.random() < 0.03, lost=self.faults and draw.random() < 0.04)

    def look(self, forced=False, lost=False): self.lines.append(f"B {self.hour} {int(forced)} {int(lost)} {self.branch}")

    def u64(self, at, value):
        if not hasattr(self, "known"):
            self.known = {}
        self.known[at] = value
        super().u64(at, value)


class Day(Plot):
    """For the cost: hours with the calls that the recorded day has most of. 794 looks at one target that add nothing to a list, 173 updates of a
    country's decisions and 58 looks at states, of 1,250 calls an hour."""

    def play(self, hours):
        self.look()
        for _ in range(hours):
            self.hour += 1
            self.clock()
            for i in range(173):
                status = self.countries[i % len(self.countries)]["status"]

                def inside(first=status + CANDIDATES[0], turn=i):
                    for _ in range(794 // 173 + (turn % 173 < 794 % 173)):
                        self.call(0x76A610, first, 1, 2, 3)
                    if turn % 3 == 0:
                        self.call(0x76F400, 0, self.decisions[5], 0, first)

                self.call(0x777E30, status, self.hour, inside=inside)
            self.look()


def main():
    out, first, games, hours = sys.argv[1], *(int(word) for word in sys.argv[2:5])
    with open(out, "w", encoding="ascii", newline="\n") as file:
        for seed in range(first, first + games):
            plot = (Day if "day" in sys.argv else Plot)(seed, "postern" in sys.argv, "faults" in sys.argv)
            plot.play(hours)
            file.write(plot.script_text())


if __name__ == "__main__":
    main()
