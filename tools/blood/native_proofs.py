"""Compile the reviewed Linux save/load paths for the attach-time verifier.

Run with the 1.20.2.1 ELF file and Capstone 5. This is an offline catalogue
generator, not part of building or running the recorder. Addresses here name
the exemplar only. The game in hand supplies all slots, branches and data.
"""
from functools import cache
from hashlib import sha256
from pathlib import Path
from struct import unpack_from
import argparse
import capstone
from capstone.x86 import X86_OP_IMM, X86_OP_MEM, X86_REG_RIP

TARGET = Path(__file__).resolve().parents[2] / "pkg/exe/linux/proofs.blood"
IDENTITY = "a81f82331a2b3a46e8d47546deadffbc5f4fdb4990dfb3cce7fe14589ed7e297"

# The two serialisation slots are on the persistent base, sometimes behind
# adjusting thunks. Pin the base adjustment as well as each concrete slot.
PAIRS = {
    "10CGameState": (0x20ec3e0, 0x20eeaf0),
    "8CCountry": (0xd4d300, 0xd42c60),
    "16CCountryManpower": (0x21e4ef0, 0x21e4f60),
    "16CPoliticalStatus": (0xf377a0, 0xf36430),
    "6CState": (0xdbbaa0, 0xdbc0f0),
    "14CStateManpower": (0x23e10f0, 0x23e10a0),
    "17CTechnologyStatus": (0x1285900, 0x12849e0),
    "13CResearchSlot": (0x12838b0, 0x1283840),
    "15CProductionLine": (0x2ef4ca0, 0x2ef4d10),
    "10CTaskForce": (0x24d4b90, 0x24d4530),
    "11CRailwayGun": (0x1415ec0, 0x1415d10),
    "17CProductionStatus": (0xfd9410, 0xfd63c0),
    "23CMilitaryProductionLine": (0x273c400, 0x273c410),
    "20CNavalProductionLine": (0x273cca0, 0x273cd20),
    "24CShipRefitProductionLine": (0xfab960, 0xfab9a0),
    "25CRailwayGunProductionLine": (0x273d840, 0x273d880),
    "5CArmy": (0x1b65070, 0x1b64d10),
    "14CCombatManager": (0x1c1aad0, 0x1c1ab50),
    "11CLandCombat": (0x1c02350, 0x1c02330),
    "20CLandBorderWarCombat": (0x1b91c00, 0x1b91b70),
    "14CLandCombatant": (0x1bf3590, 0x1bf2fc0),
    "23CLandBorderWarCombatant": (0x1b90a20, 0x1b90020),
}
METHODS = {
    0x20dd3a0: ("10CGameState", 0, 0),
    0x1427a70: ("5CUnit", 0, 28),
    0x142b970: ("5CUnit", 0, 26),
    0x14275b0: ("5CUnit", 16, 8),
    0x2134eb0: ("10CGameState", 0, 11),
    0x2134ef0: ("10CGameState", 0, 13),
    0x1285c70: ("17CTechnologyStatus", 0, 8),
    0x2505660: ("13CTheaterGroup", 0, 8),
    0xd1bba0: ("17CEquipmentVariant", 0, 8),
    0x1c060d0: ("11CLandCombat", 0, 14),
    0x1b94ff0: ("20CLandBorderWarCombat", 0, 14),
    0x1ae7330: ("12CNavalCombat", 0, 14),
    0x1beb3f0: ("14CLandCombatant", 0, 24),
    0x1c02530: ("11CLandCombat", 0, 16),
    0x1c05f60: ("11CLandCombat", 0, 19),
    0x1c06050: ("11CLandCombat", 0, 20),
    0x1bed5a0: ("11CLandCombat", 0, 21),
    0x1b90d10: ("20CLandBorderWarCombat", 0, 19),
}
for owner, pair in PAIRS.items():
    secondary = owner in ("5CArmy", "10CTaskForce", "11CRailwayGun", "11CLandCombat", "20CLandBorderWarCombat")
    for slot, entry in zip((3, 5), pair):
        METHODS[entry] = (owner, 16 if secondary else 0, slot)

# A target is reached only by this edge of an already identified method.
# A common helper is checked on every concrete path to it.
EDGES = {
    0x20ec3e0: (0x20ec5b0, 0x20ec460),
    0x20ec460: (0x215d2c0,),
    0x14275b0: (0x1427440,),
    0x20ec5b0: (0xdaa9e0, 0xd566c0, 0xd241d0, 0xfd1ab0, 0xfd38c0),
    0x20eeaf0: (0x2f1dda0, 0xd566d0, 0xd241e0, 0xfd1ac0, 0xfd38d0),
    0x2505660: (0xd566a0,),
    # Country insertions and state save/setters must use the same tag
    # translation and link lookups as the verified registry.
    0x210df60: (0xdaa9e0,),
    0xdbbaa0: (0xdaa9e0,),
    0xdbc0f0: (0xdbc900, 0xdbd370, 0xdd49c0),
    0xdbc900: (0xdaa230, 0xdaa3c0, 0xdaa9e0),
    0xdbd370: (0xdaa3c0, 0xdaa9e0),
    0x12849e0: (0x12835b0, 0x12836e0),
    0x273c400: (0xfa2740,), 0x273c410: (0xfa2220,),
    0x273cca0: (0xfa2740,), 0x273cd20: (0xfa2220,),
    0xfab960: (0xfa2740,), 0xfab9a0: (0xfa2220,),
    0x273d840: (0xfa2740,), 0x273d880: (0xfa2220,),
    0xfa2740: (0xfab0a0,), 0xfa2220: (0xfaafd0,),
    0x1b65070: (0x1b64d20,), 0x1b64d10: (0x1b640e0,),
    0x1b64d20: (0x14275c0,), 0x1b640e0: (0x1425870,),
    0x1415ec0: (0x1415d20,), 0x1415d10: (0x1415710,),
    0x1415d20: (0x14275c0,), 0x1415710: (0x1425870,),
    0x24d4b90: (0x24d4540,), 0x24d4530: (0x24d31c0,),
    0x24d4540: (0x14275c0,), 0x24d31c0: (0x1425870,),
    0x1c1ab50: (0x1c021f0, 0x1b8e540),
    0x1c021f0: (0x1bec240,), 0x1b8e540: (0x1c021f0,),
    0x1c02350: (0x1bec790,), 0x1c02330: (0x1bec450,),
    0x1b91c00: (0x1c02340,), 0x1b91b70: (0x1b91ab0,),
    0x1c02340: (0x1bec790,), 0x1b91ab0: (0x1c02320,),
    0x1c02320: (0x1bec450,), 0x1b90d10: (0x1c05f60,),
    0x1b90a20: (0x1bf3590,), 0x1b90020: (0x1bf2fc0,),
    0x1bf3590: (0x1bea7b0,), 0x1bf2fc0: (0x1bea5d0, 0x1bee7a0),
    0x1bea5d0: (0x1bee7a0,),
}
# These routines must be unique by their whole form, including the type
# words of the references they allocate. Never select a generic getter here.
FREE = (0x20dbdc0, 0x2175580, 0x2536160, 0x2157bb0, 0x215d2c0, 0x215ca20,
        0x21b6200, 0x28ba850, 0xdaa230, 0xdaa3c0, 0x210df60,
        0x23d3f20, 0x2354090, 0x251c810, 0x250df60, 0xfd1a70, 0xfd3880,
        0xd14ce0, 0x2044440, 0x2ef3cf0, 0x2f1daa0, 0x2f1dd00)
# A serializer changing signedness or width can have identical call-site
# bytes after relocation. Check the destination too.
CONVERSIONS = {0x3609500, 0x360a800, 0x360aa20, 0x3608b40, 0x3608c20, 0x3608cc0, 0x360b820,
               0x360b1c0, 0x360ad60, 0x3610b90, 0x3610830,
               0x36108e0, 0x3610c20, 0x3610e60, 0x3610720, 0x3614b50, 0x2ef4ca0, 0x2ef4d10,
               0x2ef4ce0, 0x2ef4d40, 0x2ef58d0}

# A signed and an unsigned wrapper can be byte-for-byte alike after
# relocation. Their converters write different type tags or use different
# scan strings. Inspect the call and the conversion at its destination.
SCALAR_FORMATS = {
    0x360a800: 0x3614230, 0x360aa20: 0x36140f0, 0x3609500: 0x3614860,
    0x360ad60: 0x3614390, 0x360b1c0: 0x3614230, 0x3610b90: 0x3614af0,
    0x3610c20: 0x3615190, 0x36108e0: 0x3614fd0, 0x3610e60: 0x3614d00,
    0x3610720: 0x36150a0,
}
SCAN_SPECIFIERS = {0x3615190: "%u", 0x3614fd0: "%i", 0x3614d00: "%lli"}

# The active state overrides other virtual functions. Its read and write
# slots and the specified inherited slots must still reach the same bodies.
INHERITED = {
    "17CCurrentGameState": (0x20ec3e0, 0x20eeaf0, 0x2134eb0, 0x2134ef0),
    "20CLandBorderWarCombat": (0x1c02530, 0x1c06050, 0x1bed5a0),
    "23CLandBorderWarCombatant": (0x1beb3f0,),
    "5CArmy": (0x142b970,),
    "10CTaskForce": (0x142b970,),
}

# Each word is identified independently of its neighbours. The references
# from the save, load and allocation paths must all lead to the same word.
COUNTERS = {
    0x453cd08: ("theater_group_index", (0xd566c0, 0xd566d0, 0xd566a0)),
    0x453cd00: ("equipment_variant_index", (0xd241d0, 0xd241e0, 0xd1bba0, 0xd14ce0)),
    0x453ce60: ("military_deployment_line_index", (0xfd1ab0, 0xfd1ac0, 0xfd1a70)),
    0x453ce64: ("military_deployment_conveyor_index", (0xfd38c0, 0xfd38d0, 0xfd3880)),
    0x453cd04: ("unit", (0x20ec5b0, 0x20eeaf0, 0x23d3f20, 0x1427440)),
    0x454f5f4: ("order_index", (0x20ec5b0, 0x20eeaf0, 0x2354090)),
    0x454f5f8: ("front_index", (0x20ec5b0, 0x20eeaf0, 0x251c810)),
    0x454f5fc: ("theatre_index", (0x20ec5b0, 0x20eeaf0, 0x250df60)),
    0x453ce38: ("country_leader_index", (0x20ec5b0, 0x20eeaf0, 0x2044440)),
    # The live word is consumed by the reference allocator's lock xadd.
    0x45be658: ("debug_current_ref_id", (0x20ec5b0, 0x2ef3cf0)),
    0x45d4d08: ("multiplayer_random_count", (0x20ec5b0, 0x2f1dda0, 0x2f1daa0, 0x2f1dd00)),
    0x45b6d20: ("", (0x215d2c0, 0x215ca20)),
}
# Functions that clock.blood follows when their form has changed, and the
# known callers that lead there. What they have to do to the state stands there.
CLOCK = {
    0x2157bb0: (0x21b6200, 0x28ba850),
    0x20f7c10: (0x2175580, 0x2536160),
}


def digest(data):
    return int.from_bytes(sha256(data).digest()[:8], "little")


def generate(image):
    if sha256(image).hexdigest() != IDENTITY:
        raise ValueError("Expected the 1.20.2.1 native Linux executable")
    def read(form, at):
        return unpack_from("<" + form, image, at)[0]
    sections = read("Q", 40)
    names = read("Q", sections + 64 * read("H", 62) + 24)
    header = next(read("Q", s + 24) for s in range(sections, sections + 64 * read("H", 60), 64)
                  if image.startswith(b".eh_frame_hdr\0", names + read("I", s)))
    sizes = {}
    for i in range(read("I", header + 8)):
        entry = header + 12 + 8 * i
        start = header + read("i", entry)
        frame = header + read("i", entry + 4)
        sizes[start] = read("I", frame + 12)
    decoder = capstone.Cs(capstone.CS_ARCH_X86, capstone.CS_MODE_64)
    decoder.detail = True

    @cache
    def instructions(start, end=None):
        return list(decoder.disasm(image[start:end or start + sizes[start]], start))

    @cache
    def code(start, end=None):
        end = end or start + sizes[start]
        data = bytearray(image[start:end])
        for ins in instructions(start, end):
            field = None
            if rip(ins):
                field = ins.disp_offset
            elif jump(ins) and not start <= ins.operands[0].imm < end:
                field = ins.imm_offset
            if field:
                pos = ins.address - start + field
                data[pos:pos + 4] = bytes(4)
        return digest(data)

    def rip(ins):
        return any(op.type == X86_OP_MEM and op.mem.base == X86_REG_RIP for op in ins.operands)

    def jump(ins):
        return ((ins.group(capstone.CS_GRP_JUMP) or ins.group(capstone.CS_GRP_CALL))
                and ins.imm_size == 4 and ins.operands[0].type == X86_OP_IMM)

    def edges(source, target):
        offsets = [i.address - source + i.imm_offset for i in instructions(source)
                   if jump(i) and i.operands[0].imm == target]
        if not offsets:
            raise ValueError(f"Missing edge {source:x} to {target:x}")
        return offsets

    methods, calls, tables, converters, data, words, callers = [], [], [], [], [], [], []
    for entry in FREE:
        methods.append((entry, "", 0, 0, 0, 0, sizes[entry], code(entry)))
    for entry, (owner, adjustment, slot) in METHODS.items():
        methods.append((entry, owner, adjustment, slot, 0, 0, sizes[entry], code(entry)))
    seen = set(FREE) | set(METHODS)
    for source, children in EDGES.items():
        assert source in seen
        for child in children:
            for offset in edges(source, child):
                if child in seen:
                    calls.append((source, offset, child))
                else:
                    methods.append((child, "", 0, 0, source, offset, sizes[child], code(child)))
                    seen.add(child)
    for entry in sorted(seen):
        seq = instructions(entry)
        for k, ins in enumerate(seq):
            if jump(ins) and (target := ins.operands[0].imm) in CONVERSIONS:
                converters.append((entry, ins.address - entry + ins.imm_offset, target))
            if ins.mnemonic != "jmp" or ins.operands[0].type == X86_OP_IMM or k < 5 or seq[k-2].mnemonic != "movsxd":
                continue
            cmp, bound, lea = seq[k-5:k-2]
            if bound.mnemonic == "mov" and bound.op_str == "eax, eax":
                cmp, bound = seq[k-6:k-4]
            if not rip(lea) or cmp.mnemonic != "cmp" or bound.mnemonic != "ja":
                raise ValueError(f"Unaudited switch at {ins.address:x}")
            count = cmp.operands[1].imm + 1
            base = lea.address + lea.size + lea.disp
            for n in range(count):
                delta = base + read("i", base + n * 4) - entry
                assert 0 <= delta < sizes[entry]
                tables.append((entry, lea.address - entry + lea.disp_offset, n, delta))
    formats, spellings = [], []
    for converter in sorted(CONVERSIONS):
        leaf = SCALAR_FORMATS.get(converter)
        route = (0, 0, 0)
        if leaf:
            field, = edges(converter, leaf)
            route = (field, sizes[leaf], code(leaf))
        formats.append((converter, sizes[converter], code(converter), *route))
        if leaf in SCAN_SPECIFIERS:
            spec = SCAN_SPECIFIERS[leaf]
            locations = [ins.address - leaf + ins.disp_offset for ins in instructions(leaf)
                         if rip(ins) and image.startswith(spec.encode() + b"\0", ins.address + ins.size + ins.disp)]
            assert locations
            spellings.extend((converter, offset, spec) for offset in locations)

    roots = []
    for entry in (0xdaa230, 0xdaa3c0, 0xdaa9e0, 0x1bec450):
        fields = [ins.address - entry + ins.disp_offset for ins in instructions(entry)
                  if rip(ins) and ins.address + ins.size + ins.disp == 0x45b6a70]
        assert fields
        roots.extend((entry, offset) for offset in fields)

    for addr, (name, users) in COUNTERS.items():
        for entry in users:
            offsets = [i.address - entry + i.disp_offset for i in instructions(entry)
                       if rip(i) and i.address + i.size + i.disp == addr and i.disp_offset + 4 == i.size]
            assert offsets, (hex(addr), hex(entry))
            data.extend((addr, entry, offset) for offset in offsets)
        token = next((read("I", p + 18) for p in range(0x67e1bb, 0x6c5150, 27)
                      if image.startswith(name.encode() + b"\0", p + 14 + read("i", p + 10))), 0)
        assert token or not name
        words.append((addr, token, name))
    for entry, parents in CLOCK.items():
        for source in parents:
            callers.extend((entry, source, field) for field in edges(source, entry))

    lines = ["/// Generated by tools/blood/native_proofs.py. Method numbers identify the exemplar, never addresses to read.",
             "namespace exe.linux", ""]
    def emit(label, kinds, rows):
        lines.append(f"priv const {label}: [({kinds}); {len(rows)}] = [")
        for row in rows:
            values = [f'"{v}"' if isinstance(v, str) else hex(v) if v > 255 else str(v) for v in row]
            lines.append("    (" + ", ".join(values) + ")")
        lines.extend(["]", ""])
    emit("PROOF_METHODS", "u32, str, u32, u64, u32, u32, u32, u64", methods)
    emit("PROOF_CALLS", "u32, u32, u32", calls)
    emit("PROOF_SWITCHES", "u32, u32, u32, u32", tables)
    emit("PROOF_ENCODINGS", "u32, u32, u32", converters)
    emit("PROOF_FORMATS", "u32, u32, u64, u32, u32, u64", formats)
    emit("PROOF_SPECIFIERS", "u32, u32, str", spellings)
    emit("PROOF_ROOTS", "u32, u32", roots)
    emit("PROOF_INHERITED", "u32, str, u32, u64",
         [(entry, owner, *METHODS[entry][1:]) for owner, entries in INHERITED.items() for entry in entries])
    emit("PROOF_COUNTERS", "u32, u32, str", words)
    emit("PROOF_DATA", "u32, u32, u32", data)
    emit("CLOCK_CALLERS", "u32, u32, u32", callers)
    return "\n".join(lines)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    args = parser.parse_args()
    TARGET.write_bytes(generate(args.game.read_bytes()).encode("ascii"))
