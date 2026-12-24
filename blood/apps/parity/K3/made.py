"""python made.py OUT FIRST_SEED GAMES HOURS [postern] [large] [quiet]: writes made-up games in which countries trade, for `parity_k3 made` and Rust's `trade`.

A game is a script: what the game's functions are called with, what they write, and when the collector looks. Each line has a letter and its numbers:

- `G seed postern`: another game begins. `P address bytes`: memory that it uses.
- `W address bytes`: the game writes.
- `C site a b c d e f`: a function is called, by its number in `MarketMutations.sites()`. What stands up to `E result` happens inside it, other calls too.
- `F lost rsi rax`: the place where an agreement's fuel is added up. `V address`: a script writes this store of variables. `U`: one was written, and nobody knows which.
- `R country`: politics makes a country anew, up to `E`. `B hour forced lost branch`: the collector looks; `lost`: the frame never reaches the recording.

`large`: 80 countries, 150 agreements, 120 contracts and 40 calls an hour. `quiet`: nothing happens, for the cost of looking.
"""
import random
import struct
import sys

BASE, ARENA = 0x10_0000_0000, 0x20_0000_0000
SINGLETON, PRICE_ANY, PRICE_LOW, PRICE_HIGH = 0x33DD6B0, 0x33E31C8, 0x33E3350, 0x33E3460
COUNTRY, RESOURCES, LEASE, POOL, VARIANT, TYPE, TRIGGER = 0x2864730, 0x29D8F00, 0x2A99CF8, 0x27C6EC8, 0x29CE250, 0x29B5E20, 0x29C00E8
CONTRACT, REQUEST, VARIABLES, NO_STORAGE = 0x29E83D0, 0x2AA1C88, 0x2853318, 0x30FD1A0
NOWHERE = 0x7000_0000_0000


class Ground:
    """The memory of a game, and what is written into it."""

    def __init__(self, seed, postern):
        self.draw, self.moved, self.lines = random.Random(seed), 8 if postern else 0, [f"G {seed} {int(postern)}"]
        self.top, self.free, self.blocks, self.hour, self.number, self.branch = ARENA + 0x1000, {}, set(), 1000 + seed % 500, 100, 1

    def take(self, size):
        size = (size + 15) & ~15
        if self.free.get(size) and self.draw.random() < 0.7:
            at = self.free[size].pop()
        else:
            at, self.top = self.top, self.top + size
        self.write(at, bytes(size))
        return at

    def give(self, at, size):
        size = (size + 15) & ~15
        self.write(at, b"\xdd" * size)
        self.free.setdefault(size, []).append(at)

    def write(self, at, data):
        for block in range(at >> 16, (at + len(data) - 1 >> 16) + 1):
            self.blocks.add(block)
        self.lines.append(f"W {at:x} {data.hex()}")

    def u8(self, at, value): self.write(at, struct.pack("<B", value))
    def u32(self, at, value): self.write(at, struct.pack("<I", value & 0xFFFF_FFFF))
    def u64(self, at, value): self.write(at, struct.pack("<Q", value & 0xFFFF_FFFF_FFFF_FFFF))
    def list(self, at, data, count): self.write(at, struct.pack("<QII", data, count, count))
    def clock(self): self.u32(self.state + 0x468, self.hour)
    def fresh(self): self.number += 1; return self.number

    def text(self, at, words):
        if len(words) < 16:
            self.write(at, words.ljust(16, b"\0") + struct.pack("<QQ", len(words), 15))
        else:
            data = self.take(len(words) + 1)
            self.write(data, words + b"\0")
            self.write(at, struct.pack("<QQQQ", data, 0, len(words), len(words) + 3))

    def script_text(self):
        pages, blocks = [], sorted(self.blocks)
        for block in blocks:
            if pages and pages[-1][0] + pages[-1][1] == block:
                pages[-1][1] += 1
            else:
                pages.append([block, 1])
        return "\n".join([self.lines[0], *(f"P {first << 16:x} {count << 16:x}" for first, count in pages), *self.lines[1:]]) + "\n"


class Game(Ground):
    def __init__(self, seed, postern, large):
        super().__init__(seed, postern)
        self.countries, self.contracts, self.requests, self.leases, self.repairs = {}, [], [], [], []
        self.large = large
        self.state = self.take(0x500)
        self.u64(BASE + SINGLETON, self.state)
        for place, value in ((PRICE_ANY, 150_000), (PRICE_LOW, 80_000), (PRICE_HIGH, 130_000)):
            self.u64(BASE + place, value + self.draw.randrange(5) * 1000)
        self.clock()
        self.types = [self.type(i) for i in range(6 if not large else 30)]
        self.designs = [self.design(i) for i in range(18 if not large else 400)]
        self.manager = self.take(0x80)
        self.u64(self.state + 0x3E8, self.manager)
        self.slots, self.links = [0], {0: 0}
        reserved = self.take(0x2000)
        self.u64(reserved, BASE + COUNTRY)
        self.slots[0] = reserved
        self.pending = []
        for _ in range(self.draw.randint(2, 7) if not large else 80):
            self.country()
        self.lists()
        for _ in range(self.draw.randint(0, 6) if not large else 150):
            self.lease(told=False)
        for _ in range(self.draw.randint(0, 6) if not large else 120):
            self.contract(told=False)
        for _ in range(self.draw.randint(0, 3)):
            self.request(told=False)

    def type(self, i):
        at = self.take(0x700)
        self.u64(at, BASE + TYPE)
        self.u32(at + 8, 500 + i)
        self.u32(at + 0x478 + self.moved, 10 + i * 3)
        self.u64(at + 0x538 + self.moved, at)
        return at, 10 + i * 3

    def design(self, i):
        at, kind = self.take(0x500), self.draw.choice(self.types)
        handle = (900 + i * 7) << 32 | 70
        self.u64(at, BASE + VARIANT)
        self.u64(at + 8, handle)
        creator, version = self.draw.randint(0, 2), self.draw.randrange(3)
        self.u32(at + 0x1C, creator)
        self.u64(at + 0x3F0 + self.moved, kind[0])
        self.u8(at + 0x41C + self.moved, version)
        price = self.draw.randint(1, 60) * 12_345
        self.u64(at + 0x3D0 + self.moved, price)
        return {"at": at, "id": handle, "kind": kind, "order": (kind[1], version, kind[1], creator, 0, i)}

    def some(self, most):
        return self.draw.sample(self.designs, self.draw.randint(0, min(most, len(self.designs))))

    def pool(self, at, entries, zero=False, groups=False):
        """`entries`: designs with their amounts, in the game's order."""
        entries = sorted(entries, key=lambda one: one[0]["order"])
        data = self.take(16 * len(entries)) if entries else 0
        for i, (design, amount) in enumerate(entries):
            self.write(data + i * 16, struct.pack("<Qq", design["at"], amount))
        self.u64(at, BASE + POOL)
        self.list(at + 0x20, data, len(entries))
        self.u8(at + 0x38, int(zero))
        parts = []
        if groups:
            for i, (design, amount) in enumerate(entries):
                if parts and parts[-1][0] == design["kind"][0]:
                    parts[-1][2] += 1
                    parts[-1][3] += amount
                else:
                    parts.append([design["kind"][0], i, 1, amount])
        rows = self.take(24 * len(parts)) if parts else 0
        for i, (kind, first, count, total) in enumerate(parts):
            self.write(rows + i * 24, struct.pack("<QIIq", kind, first, count, total))
        self.list(at + 8, rows, len(parts))

    def tree(self, at, levels):
        """The map from designs to price levels: `levels` as pairs."""
        head = self.take(0x30)
        self.write(at, struct.pack("<QQ", head, len(levels)))
        nodes = [(self.take(0x30), number, level) for number, level in sorted(levels)]

        def build(low, high, parent):
            if low >= high:
                return head
            middle = (low + high) // 2
            node, number, level = nodes[middle]
            left, right = build(low, middle, node), build(middle + 1, high, node)
            self.write(node, struct.pack("<QQQBB", left, parent, right, 1, 0))
            self.write(node + 0x1C, struct.pack("<QI", number, level))
            return node

        root = build(0, len(nodes), head)
        self.write(head, struct.pack("<QQQBB", nodes[0][0] if nodes else head, root, nodes[-1][0] if nodes else head, 1, 1))

    def subsidies(self, at):
        count = self.draw.randrange(4)
        data = self.take(0x30 * count) if count else 0
        for i in range(count):
            entry, kind = data + i * 0x30, self.draw.randrange(2)
            self.u64(entry, self.draw.randint(1, 900) * 1000)
            self.u64(entry + 8, self.draw.choice(self.types)[0])
            if kind == 0:
                targets = self.draw.sample(range(1, 50), self.draw.randrange(4))
                numbers = self.take(4 * len(targets)) if targets else 0
                for j, target in enumerate(targets):
                    self.u32(numbers + j * 4, target)
                self.list(entry + 0x10, numbers, len(targets))
            else:
                trigger = self.take(0x80)
                self.u64(trigger, BASE + TRIGGER)
                self.text(trigger + 0x60, self.draw.choice((b"is_major = yes", b"has_government = neutrality and more words")))
                self.u64(entry + 0x10, trigger)
            self.u8(entry + 0x28, kind)
        self.list(at, data, count)

    def levels(self): return [(design["id"], self.draw.randrange(3)) for design in self.some(5)]

    def variables(self, contract):
        store, names = contract["at"] + 0x2F0, contract["names"]
        if not names:
            self.u64(store, BASE + VARIABLES)
            self.write(store + 0x18, struct.pack("<QIIB", BASE + NO_STORAGE, 0, 0, 0))
            self.u32(store + 8, contract["seed"])
            return
        buckets = 2
        while buckets - 1 < len(names):
            buckets *= 2
        tail = buckets.bit_length() - 1 + 2
        storage = self.take((buckets + tail + 1) * 0x30)
        for i, (name, value) in enumerate(names.items()):
            node = storage + i * 0x30
            self.write(node, struct.pack("<IB", 0x1000 * buckets + i, 1))
            self.text(node + 8, name)
            self.u64(node + 0x28, value)
        self.u8(storage + (buckets + tail) * 0x30 + 4, 0xFF)
        self.u64(store, BASE + VARIABLES)
        self.write(store + 0x18, struct.pack("<QIIB", storage, len(names), buckets - 1, tail))
        self.u32(store + 8, contract["seed"])

    def country(self, number=None, old=None):
        """A new country, or the same one at another place."""
        slot = old["slot"] if old else len(self.slots)
        own = old["id"] if old else number or (slot if self.draw.random() < 0.7 else 600 + slot)
        at, status, stock = self.take(0x2000), self.take(0x90), self.take(0x90)
        resources = old["resources"] if old else self.take(0x800)
        country = {"at": at, "id": own, "slot": slot, "status": status, "stock": stock, "resources": resources, "goods": {}}
        self.u64(at, BASE + COUNTRY)
        self.u32(at + 8, own)
        self.u32(at + 0xC, self.draw.randrange(5))
        self.u64(at + 0xFB8, status)
        self.u64(at + 0x11F8, resources)
        if not old:
            self.u64(resources, BASE + RESOURCES)
            self.u32(resources + 0x20, own)
            country["given"] = []
        else:
            country["given"] = old["given"]
        self.u64(status, stock)
        self.u64(status + 0x68, at)
        self.u64(status + 0x70, self.manager)
        self.u32(stock + 0x20, own)
        self.goods(country, {design["id"]: (design, self.draw.randint(1, 900) * 100_000) for design in self.some(6)})
        self.tree(status + 0x10, self.levels())
        self.u64(status + 0x20, self.draw.randint(0, 99) * 1000)
        self.subsidies(status + 0x28)
        self.u8(status + 0x60, self.draw.randrange(2))
        if not old:
            self.slots.append(at)
            self.pending.append([])
        else:
            self.slots[slot] = at
        self.links[slot] = slot
        self.links[own] = slot
        self.countries[own] = country
        return country

    def goods(self, country, goods):
        country["goods"] = goods
        self.pool(country["stock"] + 0x38, list(goods.values()), zero=self.draw.random() < 0.1)

    def lists(self):
        data = self.take(8 * len(self.slots) + 64)
        for i, at in enumerate(self.slots):
            self.u64(data + i * 8, at)
        self.list(self.state + 0x310, data, len(self.slots))
        count = max(self.links) + 1
        links = self.take(4 * count)
        for number, slot in self.links.items():
            self.u32(links + number * 4, slot)
        self.list(self.state + 0x340, links, count)
        rows = self.take(0x18 * len(self.slots))
        for i in range(1, len(self.slots)):
            self.pointers(rows + i * 0x18, [request["at"] for request in self.pending[i - 1]])
        self.list(self.manager + 0x60, rows, len(self.slots))
        self.rows = rows

    def pointers(self, at, objects):
        data = self.take(8 * len(objects)) if objects else 0
        for i, one in enumerate(objects):
            self.u64(data + i * 8, one)
        self.list(at, data, len(objects))

    def owned(self): self.pointers(self.manager, [contract["at"] for contract in self.contracts])
    def waiting(self, slot): self.pointers(self.rows + slot * 0x18, [request["at"] for request in self.pending[slot - 1]])
    def given(self, country): self.pointers(country["resources"] + 0x758, [lease["at"] for lease in country["given"]])

    def call(self, site, *arguments, result=0, inside=None):
        words = [*arguments, *(self.draw.randrange(99) for _ in range(6 - len(arguments)))]
        self.lines.append(f"C {site} " + " ".join(f"{word:x}" for word in words))
        if inside:
            inside()
        self.lines.append(f"E {result:x}")

    def terms(self, lease):
        at = lease["at"]
        for i, offset in enumerate((0xD8, 0x118, 0x158)):
            self.pool(at + offset, [(design, self.draw.randint(0, 50) * 100_000) for design in self.some(4)], zero=self.draw.random() < 0.3)
        self.u32(at + 0x338, self.hour)
        self.u32(at + 0x320, self.hour)
        self.u64(at + 0x350, self.draw.randrange(5) * 10_000)
        self.u64(at + 0x358, self.draw.randrange(5) * 1_000)
        self.u64(at + 0x360, 0)
        lease["delivered"], lease["sunk"], lease["sent"] = {}, {}, 0
        self.pool(at + 0x2D8, [], zero=lease["zero"])
        self.pool(at + 0x298, [], zero=lease["zero"])

    def lease(self, told=True):
        giver, taker = self.draw.choice(list(self.countries.values())), self.draw.choice(list(self.countries))
        at = self.take(0x380)
        lease = {"at": at, "id": self.fresh() << 32 | 17, "giver": giver["id"], "taker": taker, "zero": self.draw.random() < 0.3, "delivered": {}, "sunk": {}, "sent": 0, "lost": 0}
        self.u64(at, BASE + LEASE)
        self.u64(at + 8, lease["id"])
        self.u64(at + 0xB0, giver["resources"])
        self.u32(at + 0xB8, taker)
        for offset in (0xD8, 0x118, 0x158, 0x2D8, 0x298):
            self.pool(at + offset, [], zero=lease["zero"])

        def settle():
            self.terms(lease)
            giver["given"].append(lease)
            self.given(giver)

        if told:
            self.call(0, at, inside=settle)
        else:
            settle()
            if self.draw.random() < 0.5:
                lease["delivered"] = {design["id"]: (design, 300_000) for design in self.some(4)}
                self.pool(at + 0x2D8, list(lease["delivered"].values()), zero=lease["zero"])
            if self.draw.random() < 0.3:
                self.u64(at + 0x370, 5_000)
        self.leases.append(lease)

    def deliver_lease(self, lease, lost):
        part, offset = ("sunk", 0x298) if lost else ("delivered", 0x2D8)

        def settle():
            for design in self.some(3) or self.designs[:1]:
                before = lease[part].get(design["id"], (design, 0))[1]
                lease[part][design["id"]] = (design, before + self.draw.randint(1, 30) * 100_000)
            self.pool(lease["at"] + offset, list(lease[part].values()), zero=lease["zero"])

        self.call(6 if lost else 5, lease["at"] + offset, inside=settle)
        if not lost:
            self.u32(lease["at"] + 0x320, self.hour)

    def fuel(self, lease, lost):
        amount = self.draw.choice((0, 700, 12_000, -40))
        self.lines.append(f"F {int(lost)} {lease['at']:x} {amount & 0xFFFF_FFFF_FFFF_FFFF:x}")
        key, offset = ("lost", 0x368) if lost else ("sent", 0x360)
        lease[key] += amount
        self.u64(lease["at"] + offset, lease[key])
        if not lost:
            self.u64(lease["at"] + 0x370, amount)

    def end_lease(self, lease):
        def settle():
            giver = self.countries[lease["giver"]]
            giver["given"].remove(lease)
            self.given(giver)
            self.give(lease["at"], 0x380)

        self.call(3, lease["at"], inside=settle)
        self.leases.remove(lease)

    def trade(self, kind):
        seller, buyer = self.draw.choice(list(self.countries.values())), self.draw.choice(list(self.countries))
        at = self.take(0x380)
        goods = [(design, self.draw.randint(1, 80) * 50_000) for design in self.some(5) or self.designs[:1]]
        trade = {"at": at, "id": self.fresh() << 32 | 81, "seller": seller, "buyer": buyer, "goods": goods, "names": {}, "seed": self.draw.randrange(1000), "progress": 0, "done": 0, "cost": 0}
        self.u64(at, BASE + (CONTRACT if kind else REQUEST))
        self.u32(at + 0x58, seller["id"])
        self.u32(at + 0x5C, buyer)
        self.u32(at + 0xC0, self.draw.randrange(4))
        prices = [] if self.draw.random() < 0.4 else [(design, self.draw.randint(1, 40) * 10_000) for design, _ in goods if self.draw.random() < 0.8]
        self.pool(at + 0x18, prices, zero=self.draw.random() < 0.2, groups=True)
        self.pool(at + 0x18 + 0x48, goods, zero=self.draw.random() < 0.2)
        self.tree(at + 0x18 + 0xB0, [(design["id"], self.draw.randrange(3)) for design, _ in goods if self.draw.random() < 0.6])
        self.subsidies(at + 0x18 + 0x90)
        trade["cost"] = self.draw.randint(1, 40) * 100_000
        if self.draw.random() < 0.5:
            self.u8(at + 0x18 + 0xC0, 1)
            self.u64(at + 0x18 + 0xD0, trade["cost"])
        self.pool(at + 0x170, [])
        self.variables(trade)
        return trade

    def contract(self, told=True):
        trade = self.trade(1)
        at = trade["at"]

        def settle():
            self.u64(at + 8, trade["id"])
            self.u8(at + 0x10, 1)
            self.contracts.append(trade)
            self.owned()

        if told:
            place = self.take(16)
            self.u64(place, at)
            if self.draw.random() < 0.3:
                self.u64(at + 8, trade["id"])
                self.route(trade)
            self.call(17, self.manager, place, inside=settle)
        else:
            settle()
            if self.draw.random() < 0.5:
                trade["progress"] = trade["cost"] // 2
                self.u64(at + 0x1E8, trade["progress"])
                self.runtime(trade)

    def request(self, told=True):
        trade = self.trade(0)
        self.u64(trade["at"] + 8, trade["id"])

        def settle():
            self.pending[trade["seller"]["slot"] - 1].append(trade)
            self.waiting(trade["seller"]["slot"])

        if told:
            self.call(18, self.manager, result=trade["at"], inside=settle)
        else:
            settle()
        self.requests.append(trade)

    def end_request(self, trade):
        def settle():
            self.pending[trade["seller"]["slot"] - 1].remove(trade)
            self.waiting(trade["seller"]["slot"])
            self.give(trade["at"], 0x380)

        self.call(19, self.manager, trade["at"], inside=settle)
        self.requests.remove(trade)

    def runtime(self, trade):
        at = trade["at"]
        self.u32(at + 0x1B0, self.draw.randrange(40))
        self.u8(at + 0x1B4, self.draw.randrange(3))
        self.u32(at + 0x168, self.draw.randrange(9))
        self.u32(at + 0x268, self.draw.randrange(31))
        for offset in (0x1C8, 0x210, 0x218, 0x220, 0x230, 0x238, 0x240):
            self.u64(at + offset, self.draw.randrange(1_000_000))

    def deliver(self, trade):
        at = trade["at"]

        def settle():
            for _ in range(self.draw.randrange(3)):
                self.call(23, self.manager, self.draw.randint(1, 900) * 10)
            if self.draw.random() < 0.8:
                trade["progress"] = min(trade["progress"] + trade["cost"] // self.draw.randint(2, 9), trade["cost"])
                self.u64(at + 0x1E8, trade["progress"])
                if trade["progress"] == trade["cost"]:
                    trade["done"] += 1
                    self.u32(at + 0x25C, trade["done"])
            if self.draw.random() < 0.4:
                self.stock(trade["seller"])
            self.runtime(trade)

        self.call(21, at, inside=settle)

    def daily(self, trade): self.call(24, trade["at"], inside=lambda: self.runtime(trade))

    def route(self, trade):
        self.call(25, trade["at"], inside=lambda: self.pool(trade["at"] + 0x170, [(design, self.draw.randint(1, 9) * 100_000) for design in self.some(3)], zero=self.draw.random() < 0.2))

    def end_contract(self, trade):
        at, retired = trade["at"], self.draw.random() < 0.7

        def unlist():
            if trade in self.contracts:
                self.contracts.remove(trade)
            self.owned()

        def retire():
            unlist()
            self.u32(at + 0xC, 0xFFFE)
            self.u8(at + 0x10, 0)

        if retired:
            self.call(30, self.manager, at, inside=retire)
        self.call(20, at, inside=lambda: (unlist(), self.give(at, 0x380)))

    def script(self, trade):
        trade["names"] = {name: self.draw.randrange(-9, 9) * 1000 for name in self.draw.sample((b"paid", b"a", b"a_name_that_is_longer_than_15", b"zeta", b"b"), self.draw.randrange(5))}
        trade["seed"] += 1
        if self.draw.random() < 0.1:
            self.lines.append("U")
        else:
            self.lines.append(f"V {trade['at'] + 0x2F0:x}")
        self.variables(trade)

    def stock(self, country):
        def settle():
            goods = dict(country["goods"])
            for design in self.some(2) or self.designs[:1]:
                before = goods.get(design["id"], (design, 0))[1]
                after = max(before + self.draw.randint(-300, 300) * 100_000, 0)
                goods.pop(design["id"], None)
                if after:
                    goods[design["id"]] = (design, after)
            self.goods(country, goods)

        self.call(self.draw.choice((7, 8, 9, 10)), country["stock"] + 0x38, 0, 5, inside=settle)

    def offer(self, country):
        status, site = country["status"], self.draw.choice((11, 12, 13, 14, 15))
        if site == 11:
            self.call(11, status, inside=lambda: self.tree(status + 0x10, self.levels()))
        elif site == 15:
            command = self.take(0x40)
            self.u32(command + 0x28, country["id"])
            self.call(15, command, inside=lambda: self.u8(status + 0x60, self.draw.randrange(2)))
        else:
            self.call(site, status, inside=lambda: (self.subsidies(status + 0x28), self.u64(status + 0x20, self.draw.randint(0, 99) * 1000)))

    def reset(self, country):
        """Politics makes the country anew, sometimes at another place."""
        moves = self.draw.random() < 0.6
        self.lines.append(f"R {country['at']:x}")
        if moves:
            self.country(old=country)
            self.lists()
            self.write(country["at"], b"\xdd" * 0x40)
        else:
            self.goods(country, {})
            self.u8(country["status"] + 0x60, 0)
        self.lines.append("E 0")

    def break_something(self):
        """Something that can't be read at the next look, or at a hook."""
        kind = self.draw.randrange(9)
        if kind == 0:
            self.call(self.draw.choice((5, 6, 16)), NOWHERE + 0x2D8)
        elif kind == 1:
            self.call(21, NOWHERE)
        elif kind == 2 and self.leases:
            lease = self.draw.choice(self.leases)
            self.deliver_lease(lease, lost=self.draw.random() < 0.5)
            offset = self.draw.choice((0x298, 0x2D8, 0xB0))
            self.spoil(lease["at"] + offset, BASE + POOL if offset != 0xB0 else self.countries[lease["giver"]]["resources"], lambda: lease in self.leases)
        elif kind == 3:
            country = self.draw.choice(list(self.countries.values()))
            self.offer(country) if self.draw.random() < 0.5 else self.stock(country)
            self.spoil(country["status"] + 0x68, country["at"], lambda: self.countries[country["id"]] is country)
        elif kind == 4 and self.contracts:
            trade = self.draw.choice(self.contracts)
            self.deliver(trade)
            self.spoil(trade["at"], BASE + CONTRACT, lambda: trade in self.contracts)
        elif kind == 5 and self.contracts:
            trade = self.draw.choice(self.contracts)
            self.script(trade)
            self.spoil(trade["at"] + 0x2F0, BASE + VARIABLES, lambda: trade in self.contracts)
        elif kind == 6:
            self.contract(told=False)
        elif kind == 7:
            self.call(23, self.manager, 5)
        elif kind == 8:
            country = self.draw.choice(list(self.countries.values()))
            self.spoil(country["at"], BASE + COUNTRY, lambda: self.countries[country["id"]] is country)

    def spoil(self, at, right, stands):
        self.u64(at, 1)
        self.repairs.append((at, right, stands, self.draw.randrange(2)))

    def mend(self):
        kept = []
        for at, right, stands, hours in self.repairs:
            if hours:
                kept.append((at, right, stands, hours - 1))
            elif stands():
                self.u64(at, right)
        self.repairs = kept

    def step(self):
        draw, chance = self.draw, self.draw.random()
        if chance < 0.2:
            self.stock(draw.choice(list(self.countries.values())))
        elif chance < 0.3:
            self.offer(draw.choice(list(self.countries.values())))
        elif chance < 0.38:
            self.lease()
        elif chance < 0.42 and self.leases:
            lease = draw.choice(self.leases)
            self.call(0, lease["at"], inside=lambda: self.terms(lease))
        elif chance < 0.55 and self.leases:
            self.deliver_lease(draw.choice(self.leases), draw.random() < 0.3)
        elif chance < 0.58 and self.leases:
            lease = draw.choice(self.leases)
            self.call(16, lease["at"] + 0x158, inside=lambda: self.pool(lease["at"] + 0x158, [(design, 100_000) for design in self.some(2)]))
        elif chance < 0.66 and self.leases:
            self.fuel(draw.choice(self.leases), draw.random() < 0.3)
        elif chance < 0.69 and self.leases:
            self.end_lease(draw.choice(self.leases))
        elif chance < 0.74:
            self.contract()
        elif chance < 0.86 and self.contracts:
            self.deliver(draw.choice(self.contracts))
        elif chance < 0.89 and self.contracts:
            draw.choice((self.daily, self.route, self.script))(draw.choice(self.contracts))
        elif chance < 0.91 and self.contracts:
            self.end_contract(draw.choice(self.contracts))
        elif chance < 0.94:
            self.request()
        elif chance < 0.96 and self.requests:
            self.end_request(draw.choice(self.requests))

    def play(self, hours, faults, steps):
        self.look()
        for _ in range(hours):
            draw = self.draw
            jump = 1 if draw.random() > 0.02 * faults else draw.randint(2, 9)
            if jump != 1 or draw.random() < 0.01 * faults:
                self.branch += 1
            self.hour += jump
            self.clock()
            self.mend()
            if steps is None:
                self.look()
                continue
            for _ in range(draw.choice((0, 0, 1, 2, 5, 12)) if not steps else steps):
                self.step()
            if draw.random() < 0.04:
                self.reset(draw.choice(list(self.countries.values())))
            if draw.random() < 0.03 and len(self.countries) < 40:
                new = self.country()
                self.lists()
                if draw.random() < 0.5:
                    self.leases_of(new)
            if draw.random() < 0.06 * faults:
                self.break_something()
            self.look(forced=draw.random() < 0.02 * faults, lost=draw.random() < 0.03 * faults)
        while self.repairs:
            self.mend()
        for _ in range(2):
            self.hour += 1
            self.clock()
            self.look()

    def leases_of(self, country):
        """A country that is new gives already, and that is told by the hooks of the same hour as well."""
        everyone, self.countries = self.countries, {country["id"]: country}
        self.lease()
        self.countries = everyone
        self.deliver_lease(self.leases[-1], False)

    def look(self, forced=False, lost=False): self.lines.append(f"B {self.hour} {int(forced)} {int(lost)} {self.branch}")


def main():
    out, first, games, hours = sys.argv[1], *(int(word) for word in sys.argv[2:5])
    postern, large, quiet = (word in sys.argv for word in ("postern", "large", "quiet"))
    with open(out, "w", encoding="ascii", newline="\n") as file:
        for seed in range(first, first + games):
            game = Game(seed, postern, large)
            game.play(hours, faults=0 if quiet else seed % 3, steps=None if quiet else 40 if large else 0)
            file.write(game.script_text())


if __name__ == "__main__":
    main()
