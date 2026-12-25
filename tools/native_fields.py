"""List every game-object field offset read by Blood readers, per class vtable key, and map tables to layouts."""
import argparse
import collections
import re
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ENGINE_DIR = ROOT / "blood" / "pkg" / "engine"
COLLECTOR_DIR = ROOT / "blood" / "pkg" / "collector"
RUST_GENERATED = ROOT / "crates" / "engine-sites" / "src" / "generated.rs"

FIELD_RE = re.compile(
    r"(?:pub\s+|priv\s+)?const\s+(?:(\w+)\.)?(\w+)\s*:\s*engine\.memory\.Field<([^,>]+),\s*([^>]+)>\s*=\s*"
    r"engine\.memory\.Field\s*\{\s*offset:\s*(0x[0-9a-fA-F_]+|\d+)\s*\}"
)
MOVED_RE = re.compile(
    r"(?:pub\s+|priv\s+)?const\s+(?:(\w+)\.)?(\w+)\s*:\s*engine\.memory\.Moved<([^,>]+),\s*([^>]+)>\s*=\s*"
    r"engine\.memory\.Moved\s*\{\s*original:\s*(0x[0-9a-fA-F_]+|\d+)\s*\}"
)
EXACT_VTABLE_RE = re.compile(
    r"(?:pub\s+|priv\s+)?const\s+(\w+)\.(VTABLE_RVA|VTABLE)\s*:\s*exe\.Rva\s*=\s*"
    r"exe\.Rva\s*\{\s*at:\s*(0x[0-9a-fA-F_]+|\d+)\s*\}"
)
ANY_RVA_RE = re.compile(
    r"(?:pub\s+|priv\s+)?const\s+(?:(\w+)\.)?(\w+)\s*:\s*exe\.Rva\s*=\s*"
    r"exe\.Rva\s*\{\s*at:\s*(0x[0-9a-fA-F_]+|\d+)\s*\}"
)
PART_RE = re.compile(
    r"engine\.memory\.Part\s*\{\s*from:\s*(0x[0-9a-fA-F_]+|\d+)\s*,\s*length:\s*(0x[0-9a-fA-F_]+|\d+)\s*\}"
)
SHAPE_START_RE = re.compile(
    r"(?:pub\s+|priv\s+)?const\s+[\w.]+\s*:\s*engine\.memory\.(Shape|MovedShape)<([^>]+)>\s*="
)
VTABLE_KEY_RE = re.compile(r'Key \{ rva: (0x[0-9a-f]+), name: "([^"]*)", kind: Kind::Vtable\((\d+)\) \}')
VTABLE_ROW_RE = re.compile(
    r"Vtable \{ name: (0x[0-9a-f]+), offset: (\d+), slots: (\d+), witnesses: \((\d+), (\d+)\), veto: (true|false) \}"
)

RAW_WIDTHS = {
    "u8": 1, "i8": 1, "bool": 1,
    "u16": 2, "i16": 2,
    "u32": 4, "i32": 4, "f32": 4,
    "u64": 8, "i64": 8, "f64": 8,
    "engine.memory.List": 16,
    "engine.memory.Text": 32,
    "engine.memory.Place": 8,
}

STRUCT_VTABLE_ALIASES = {
    "engine.equipment.ProductionStatusEquipmentLine": [
        0x29f8520, 0x29f86a0, 0x29f8800, 0x29f8c60,
    ],
    "engine.parts.ProductionLine": [
        0x29f8520, 0x29f86a0, 0x29f8800, 0x29f8c60,
    ],
    "engine.events.PeaceParticipant": [
        0x2a3c848, 0x2a3c900, 0x2a3c968,
    ],
    "engine.events.PeaceAction": [
        0x2a4c7b0, 0x2a4c8d0, 0x2a4c9f0, 0x2a4cb10, 0x2a4cc30,
    ],
    "engine.equipment.BonusSource": [
        0x27969f0, 0x2867878, 0x29ecff8,
    ],
    "engine.army.UnitAdjuster": [0x28075d8],
    "engine.army.NameGroup": [0x29b3cd8],
    "engine.events.DelayedEvent": [0x2864858],
    "engine.events.IncomingDiplomaticAction": [0x2aaf838],
    "engine.events.SavedTarget": [0x279f280],
    "engine.projects.History": [0x29ff3b0],
    "engine.research.Conveyor": [0x29daa08],
    "engine.research.Line": [0x29da9b0],
    "engine.research.Gathering": [0x29da928],
    "engine.research.SharingTemplate": [0x29c11e0],
    "engine.ship.ConvoyVariant": [0x2ab2d48],
    "engine.ship.HitVariant": [0x2a56fd8],
    "engine.world.RaidDatabase": [0x29be3f8],
    "engine.equipment.WarParticipant": [0x29dcc08],
    "engine.army.Combat": [0x2a23848],
    "engine.ship.NavalCombat": [0x2a56db8],
    "engine.world.Province": [0x29b4528],
    "engine.country.Relation": [
        0x29dcc08, 0x29dccc8, 0x29dcd88, 0x29dce48, 0x29dcf08, 0x29dcfc8,
        0x29dd088, 0x29dd148, 0x29dd208, 0x29dd2c8, 0x29dd388, 0x29dd4e0,
        0x2a9a8d0, 0x2a9a990, 0x2a9aac0, 0x2a9ab80, 0x2a9ac68, 0x2a9ad50, 0x2a9ae18,
    ],
}

RAW_CONST_FIELDS = {
    0x29fb128: [(0x8, 8, "SCIENTIST_CHARACTER_AT", "blood/pkg/engine/events/country_input_mutations_countries.blood")],
    0x29f1860: [(0x118, 16, "SHARING_ROSTER_AT", "blood/pkg/engine/events/country_input_mutations_countries.blood")],
    0x29f17a0: [
        (0xb0, 16, "TECHNOLOGY_DEPENDENTS_AT", "blood/pkg/engine/events/country_input_mutations_countries.blood"),
        (0xc8, 16, "TECHNOLOGY_PREDECESSORS_AT", "blood/pkg/engine/events/country_input_mutations_countries.blood"),
    ],
    0x2ac66b8: [
        (0x10, 16, "FACTION_SHARING_BASE_AT", "blood/pkg/engine/events/country_input_mutations_countries.blood"),
        (0x48, 8, "FACTION_SHARING_FACTION_AT", "blood/pkg/engine/events/country_input_mutations_countries.blood"),
    ],
}


def load_vtable_metadata(rust_path=RUST_GENERATED):
    """Return ({rva: key_name}, {rva: row_dict}) from crates/engine-sites/src/generated.rs."""
    text = Path(rust_path).read_text(encoding="utf-8")
    rows = []
    for m in VTABLE_ROW_RE.finditer(text):
        rows.append({
            "index": len(rows),
            "name_hash": int(m[1], 16),
            "offset": int(m[2]),
            "slots": int(m[3]),
            "witnesses": int(m[5]),
            "veto": m[6] == "true",
        })
    keys = {}
    meta = {}
    for m in VTABLE_KEY_RE.finditer(text):
        rva = int(m[1], 16)
        idx = int(m[3])
        keys[rva] = m[2]
        meta[rva] = dict(rows[idx], key=rva, key_name=m[2])
    return keys, meta


def field_width(type_expr):
    t = type_expr.strip()
    if t.startswith("engine.memory.Object<"):
        return 8
    return RAW_WIDTHS.get(t, 8)


def _resolve_struct(raw, ns):
    name = raw.strip()
    if "." in name:
        return name
    return f"{ns}.{name}" if ns else name


def parse_blood_fields(roots=(ENGINE_DIR, COLLECTOR_DIR), postern_1_20_2=True):
    """Parse Field<>, Moved<>, Shape<>, MovedShape<>, and exact VTABLE_RVA declarations.

    Returns (struct_fields, struct_vtables, vtable_structs, const_rvas) where:
      - struct_fields[struct_name] = {(offset, width, field_name, rel_path)}
      - struct_vtables[struct_name] = {vtable_rva}
      - vtable_structs[vtable_rva] = {struct_name}
      - const_rvas[full_const_name] = rva
    """
    vt_keys, vt_meta = load_vtable_metadata()
    struct_fields = collections.defaultdict(set)
    struct_vtables = collections.defaultdict(set)
    const_rvas = {}
    parsed = []

    for root in roots:
        if not Path(root).exists():
            continue
        for path in sorted(Path(root).rglob("*.blood")):
            if path.name.endswith("_tests.blood"):
                continue
            text = path.read_text(encoding="utf-8")
            ns_m = re.search(r"^namespace\s+([\w.]+)", text, re.M)
            ns = ns_m[1] if ns_m else ""
            rel = path.relative_to(ROOT).as_posix()
            parsed.append((path, rel, ns, text))
            for m in ANY_RVA_RE.finditer(text):
                rva = int(m[3].replace("_", ""), 0)
                if m[1]:
                    const_rvas[f"{ns}.{m[1]}.{m[2]}"] = rva
                    const_rvas[f"{m[1]}.{m[2]}"] = rva
                else:
                    const_rvas[f"{ns}.{m[2]}"] = rva
            for m in EXACT_VTABLE_RE.finditer(text):
                rva = int(m[3].replace("_", ""), 0)
                if rva in vt_keys:
                    cls = _resolve_struct(m[1], ns)
                    struct_vtables[cls].add(rva)

    for _, rel, ns, text in parsed:
        for m in FIELD_RE.finditer(text):
            cls = _resolve_struct(m[3], ns)
            off = int(m[5].replace("_", ""), 0)
            w = field_width(m[4])
            if off > 0:
                struct_fields[cls].add((off, w, m[2], rel))
        for m in MOVED_RE.finditer(text):
            cls = _resolve_struct(m[3], ns)
            off = int(m[5].replace("_", ""), 0) + (8 if postern_1_20_2 else 0)
            w = field_width(m[4])
            if off > 0:
                struct_fields[cls].add((off, w, m[2], rel))
        for m in SHAPE_START_RE.finditer(text):
            kind, raw_cls = m[1], m[2]
            cls = _resolve_struct(raw_cls, ns)
            start = m.end()
            end = text.find("\n\n", start)
            snippet = text[start:end if end != -1 else start + 2500]
            behind_m = re.search(r"MovedShape\.behind\([^)]*\],\s*(0x[0-9a-fA-F_]+|\d+)\)", snippet, re.S)
            inserted = int(behind_m[1].replace("_", ""), 0) if behind_m else None
            for pm in PART_RE.finditer(snippet):
                off = int(pm[1].replace("_", ""), 0)
                ln = int(pm[2].replace("_", ""), 0)
                if kind == "MovedShape" and postern_1_20_2 and inserted is not None and off >= inserted:
                    off += 8
                if off > 0:
                    struct_fields[cls].add((off, ln, "shape_part", rel))

    by_short_vt = collections.defaultdict(set)
    for cls, rvas in struct_vtables.items():
        short = cls.rsplit(".", 1)[-1]
        by_short_vt[short] |= rvas

    norm_primary_vt = collections.defaultdict(set)
    for rva, row in vt_meta.items():
        if row["offset"] != 0:
            continue
        kname = row["key_name"]
        if not kname.endswith(("::VTABLE_RVA", "::VTABLE")):
            continue
        stem = kname.rsplit("::", 1)[0].rsplit("::", 1)[-1]
        candidates = {stem.replace("_", "").lower()}
        if stem.startswith(("c", "s")) and len(stem) > 1:
            candidates.add(stem[1:].replace("_", "").lower())
        if "_c" in stem:
            candidates.add(stem.split("_c", 1)[1].replace("_", "").lower())
        if "_s" in stem:
            candidates.add(stem.split("_s", 1)[1].replace("_", "").lower())
        for c in candidates:
            norm_primary_vt[c].add(rva)

    for cls in list(struct_fields):
        if cls in STRUCT_VTABLE_ALIASES:
            struct_vtables[cls] |= {r for r in STRUCT_VTABLE_ALIASES[cls] if r in vt_keys}
        if not struct_vtables.get(cls):
            short = cls.rsplit(".", 1)[-1]
            if len(by_short_vt.get(short, ())) == 1:
                struct_vtables[cls] |= by_short_vt[short]
            else:
                norm = short.replace("_", "").lower()
                if len(norm_primary_vt.get(norm, ())) == 1:
                    struct_vtables[cls] |= norm_primary_vt[norm]

    vtable_structs = collections.defaultdict(set)
    for cls, rvas in struct_vtables.items():
        for rva in rvas:
            vtable_structs[rva].add(cls)
    return struct_fields, struct_vtables, vtable_structs, const_rvas


def elf_base_hierarchy(elf):
    """Return {derived_typeinfo: [(base_typeinfo, base_offset)]} from ELF .rela.dyn."""
    if not all(name in elf.sections for name in (".dynsym", ".dynstr", ".rela.dyn")):
        return {}
    def sdata(name):
        _, off, sz = elf.sections[name][:3]
        return elf.raw[off:off + sz]

    dynsym, dynstr, rela = sdata(".dynsym"), sdata(".dynstr"), sdata(".rela.dyn")

    def sym_idx(target):
        tb = target.encode()
        for i in range(len(dynsym) // 24):
            st_name = struct.unpack_from("<I", dynsym, i * 24)[0]
            end = dynstr.find(b"\x00", st_name)
            if dynstr[st_name:end] == tb:
                return i
        return None

    one = sym_idx("_ZTVN10__cxxabiv120__si_class_type_infoE")
    sev = sym_idx("_ZTVN10__cxxabiv121__vmi_class_type_infoE")
    bases = collections.defaultdict(list)
    for i in range(len(rela) // 24):
        r_off, r_info, r_add = struct.unpack_from("<QQq", rela, i * 24)
        rtype, rsym = r_info & 0xffffffff, r_info >> 32
        if rtype != 1 or r_add != 16:
            continue
        if rsym == one:
            b = elf.u64(r_off + 16)
            if b:
                bases[r_off].append((b, 0))
        elif rsym == sev:
            count = struct.unpack_from("<I", elf.raw, elf.vaddr_to_offset(r_off + 20))[0]
            for j in range(min(count, 16)):
                b = elf.u64(r_off + 24 + j * 16)
                flags_off = struct.unpack_from("<q", elf.raw, elf.vaddr_to_offset(r_off + 32 + j * 16))[0]
                is_virtual = (flags_off & 1) != 0
                boff = flags_off >> 8
                if b and not is_virtual and boff >= 0:
                    bases[r_off].append((b, boff))
    return bases


def read_fields_by_vtable(postern_1_20_2=True, elf=None, key_to_class=None):
    """Return {vtable_rva: sorted_list_of_read_offsets} across all Blood readers.

    When `elf` and `key_to_class` ({key: (typeinfo_addr, vtable_offset)}) are given,
    fields read from any base C++ class are propagated to every derived vtable key
    at the appropriate base offset, and secondary vtable keys share their class's
    primary fields (shifted by -vtable_offset when positive).
    """
    struct_fields, struct_vtables, _, _ = parse_blood_fields(postern_1_20_2=postern_1_20_2)
    by_vt = collections.defaultdict(set)
    for cls, fields in struct_fields.items():
        for rva in struct_vtables.get(cls, ()):
            for off, _, _, _ in fields:
                by_vt[rva].add(off)
    for rva, extras in RAW_CONST_FIELDS.items():
        for off, _, _, _ in extras:
            by_vt[rva].add(off)

    if elf is not None and key_to_class:
        bases = elf_base_hierarchy(elf)
        class_fields = collections.defaultdict(set)
        for key, offs in by_vt.items():
            if key in key_to_class:
                cls_ti, vt_off = key_to_class[key]
                if vt_off == 0:
                    class_fields[cls_ti] |= offs

        def inherited_fields(ti, seen=None):
            if seen is None:
                seen = set()
            if ti in seen:
                return set()
            seen.add(ti)
            out = set(class_fields.get(ti, ()))
            for base_ti, base_off in bases.get(ti, ()):
                for off in inherited_fields(base_ti, seen):
                    out.add(base_off + off)
            return out

        for key, (cls_ti, vt_off) in key_to_class.items():
            if vt_off == 0:
                all_offs = inherited_fields(cls_ti)
                if all_offs:
                    by_vt[key] |= all_offs

    return {rva: sorted(offs) for rva, offs in by_vt.items()}


TABLE_EXTRA_LAYOUTS = {
    "Countries": [0x2864730],
    "CountryLinks": [0x2864730],
    "Provinces": [0x29ee358],
    "Factions": [0x2864730, 0x29de5e8, 0x29e2b58],
    "FactionMembers": [0x2864730, 0x29de5e8, 0x29e2b58],
    "ProductionLines": [0x2864730, 0x29b5e20, 0x29ce250, 0x29f8520, 0x29f86a0, 0x29f8800, 0x29f8c60],
    "PeaceConferences": [
        0x2864730, 0x29eaec0, 0x2a3c848, 0x2a3c900, 0x2a3c968,
        0x2a4c7b0, 0x2a4c8d0, 0x2a4c9f0, 0x2a4cb10, 0x2a4cc30,
    ],
    "BorderConflicts": [0x29b4d58, 0x2a371b0],
}


def table_layouts():
    """Trace every record.tables.Table reader in blood/pkg/collector to the class vtables it rests on."""
    vt_keys, _ = load_vtable_metadata()
    _, sv, _, _ = parse_blood_fields()
    table_enum_text = (ROOT / "blood/pkg/record/tables/table.blood").read_text(encoding="utf-8")
    m_enum = re.search(r"pub enum Table \{(.*?)\}", table_enum_text, re.S)
    all_tables = [line.strip() for line in m_enum[1].splitlines() if re.fullmatch(r"[A-Z][A-Za-z0-9]*", line.strip())]

    fn_def_re = re.compile(r"^(?:pub\s+|priv\s+)?fn\s+([A-Z]\w*\.\w+|\w+)\s*(?:<[^>]*>)?\s*\(", re.M)
    qual_call_re = re.compile(r"\b(engine(?:\.[a-z0-9_]+)+)\.([A-Z]\w*\.\w+|\w+)\s*\(")
    qual_field_re = re.compile(r"\b(engine(?:\.[a-z0-9_]+)+)\.([A-Z]\w*)\.[A-Z][A-Z0-9_]+\b")
    same_ns_call_re = re.compile(r"\b([A-Z]\w*\.\w+)\s*\(")
    short_field_re = re.compile(r"\b([A-Z]\w*)\.[A-Z][A-Z0-9_]+\b")

    fn_to_file = {}
    file_ns = {}
    file_text = {}
    file_vts = collections.defaultdict(set)
    file_calls = collections.defaultdict(set)

    for p in sorted(ENGINE_DIR.rglob("*.blood")):
        if p.name.endswith("_tests.blood"):
            continue
        text = p.read_text(encoding="utf-8")
        ns_m = re.search(r"^namespace\s+([\w.]+)", text, re.M)
        if not ns_m:
            continue
        ns = ns_m[1]
        rel = p.relative_to(ROOT).as_posix()
        file_ns[rel] = ns
        file_text[rel] = text
        for m in fn_def_re.finditer(text):
            fn_to_file[f"{ns}.{m[1]}"] = rel

    for rel, text in file_text.items():
        ns = file_ns[rel]
        for m in re.finditer(r"exe\.Rva\s*\{\s*at:\s*(0x[0-9a-fA-F_]+|\d+)\s*\}", text):
            rva = int(m[1].replace("_", ""), 0)
            if rva in vt_keys:
                file_vts[rel].add(rva)
        for m in qual_field_re.finditer(text):
            full = f"{m[1]}.{m[2]}"
            if full in sv:
                file_vts[rel] |= sv[full]
        for m in short_field_re.finditer(text):
            full = f"{ns}.{m[1]}"
            if full in sv:
                file_vts[rel] |= sv[full]
        for m in qual_call_re.finditer(text):
            target = f"{m[1]}.{m[2]}"
            if target in fn_to_file and m[1] != "engine.memory" and not target.startswith("engine.world.GameState."):
                file_calls[rel].add(fn_to_file[target])
        for m in same_ns_call_re.finditer(text):
            target = f"{ns}.{m[1]}"
            if target in fn_to_file and file_ns[fn_to_file[target]] != "engine.memory":
                file_calls[rel].add(fn_to_file[target])

    def vts_from_engine_files(seed_files):
        seen = set()
        queue = list(seed_files)
        out = set()
        while queue:
            f = queue.pop()
            if f in seen:
                continue
            seen.add(f)
            out |= file_vts.get(f, set())
            for nf in file_calls.get(f, set()):
                if nf not in seen:
                    queue.append(nf)
        return out

    coll_files = {}
    for p in sorted(COLLECTOR_DIR.rglob("*.blood")):
        if p.name.endswith("_tests.blood"):
            continue
        coll_files[p.relative_to(ROOT).as_posix()] = p.read_text(encoding="utf-8")

    reading_re = re.compile(r"\.reading\(\s*(\.[A-Z]\w+|[A-Z][A-Z0-9_]+)\s*,")
    const_table_re = re.compile(r"priv\s+const\s+([A-Z0-9_]+)\s*:\s*record\.tables\.Table\s*=\s*\.([A-Z]\w+)")
    local_fn_re = re.compile(r"^(?:pub\s+|priv\s+)?fn\s+(?:[A-Z]\w*\.)?(\w+)\s*(?:<[^>]*>)?\s*\(", re.M)

    def balanced_call_arg(text, start_idx):
        depth = 1
        i = start_idx
        n = len(text)
        while i < n and depth > 0:
            ch = text[i]
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
            i += 1
        return text[start_idx:i]

    def extract_local_fns(text):
        fns = {}
        matches = list(local_fn_re.finditer(text))
        for idx, m in enumerate(matches):
            end = matches[idx + 1].start() if idx + 1 < len(matches) else len(text)
            fns[m[1]] = text[m.start():end]
        return fns

    table_snippets = collections.defaultdict(list)
    for rel, text in coll_files.items():
        const_map = {m[1]: m[2] for m in const_table_re.finditer(text)}
        local_fns = extract_local_fns(text)
        for m in reading_re.finditer(text):
            tok = m[1]
            tname = tok[1:] if tok.startswith(".") else const_map.get(tok)
            if not tname:
                continue
            snippet = balanced_call_arg(text, m.end())
            expanded = [snippet]
            seen_local = set()
            for _ in range(2):
                added = []
                for chunk in expanded:
                    for cm in re.finditer(r"\b([a-z_][a-z0-9_]*)\s*\(", chunk):
                        fn_name = cm[1]
                        if fn_name in local_fns and fn_name not in seen_local:
                            seen_local.add(fn_name)
                            added.append(local_fns[fn_name])
                if not added:
                    break
                expanded.extend(added)
            table_snippets[tname].append("\n".join(expanded))
        for pm in re.finditer(r"Phases\.new\(\[([^\]]+)\]\)", text):
            enclosing_end = min(len(text), pm.end() + 1200)
            chunk = text[pm.start():enclosing_end]
            for tok in re.findall(r"\.[A-Z]\w+|[A-Z][A-Z0-9_]+", pm[1]):
                tname = tok[1:] if tok.startswith(".") else const_map.get(tok)
                if tname:
                    table_snippets[tname].append(chunk)

    result = {}
    for t in all_tables:
        seeds = set()
        direct = set(r for r in TABLE_EXTRA_LAYOUTS.get(t, ()) if r in vt_keys)
        for snippet in table_snippets.get(t, ()):
            for m in qual_call_re.finditer(snippet):
                target = f"{m[1]}.{m[2]}"
                if target in fn_to_file and m[1] != "engine.memory":
                    seeds.add(fn_to_file[target])
            for m in qual_field_re.finditer(snippet):
                full = f"{m[1]}.{m[2]}"
                if full in sv:
                    direct |= sv[full]
        result[t] = sorted(direct | vts_from_engine_files(seeds))
    return result


def emit_table_layouts_blood(layouts):
    """Render blood/pkg/collector/memory/layouts.blood declaring every table's layout dependencies."""
    lines = [
        "/// Which class layouts each table reader rests on. Generated by `python tools/native_fields.py --write-layouts`.",
        "namespace collector.memory",
        "",
    ]
    arms = []
    for table, rvas in layouts.items():
        if not rvas:
            continue
        const_name = f"LAYOUTS_{table.upper()}"
        items = ", ".join(f"exe.Rva {{ at: {r:#x} }}" for r in rvas)
        lines.append(f"priv const {const_name}: [exe.Rva; {len(rvas)}] = [{items}]")
        arms.append(f"        .{table} => exe.sites.has_all({const_name})")
    lines.append("")
    lines.append("/// Checks every method table key whose class layout must be proved before `table` may be recorded.")
    lines.append("pub fn check_table_layouts(table: record.tables.Table) -> bool needs { exe.sites.Sites } {")
    lines.append("    match table {")
    lines.extend(arms)
    lines.append("        _ => true")
    lines.append("    }")
    lines.append("}")
    lines.append("")
    return "\n".join(lines)


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--exe", help="Optional Linux hoi4 ELF for C++ inheritance propagation")
    p.add_argument("--key", help="Show fields for one vtable key RVA (hex)")
    p.add_argument("--write-layouts", action="store_true", help="Write blood/pkg/collector/memory/layouts.blood")
    args = p.parse_args(argv)
    if args.write_layouts:
        layouts = table_layouts()
        out_path = COLLECTOR_DIR / "memory" / "layouts.blood"
        out_path.write_text(emit_table_layouts_blood(layouts), encoding="utf-8", newline="\n")
        non_empty = sum(1 for v in layouts.values() if v)
        print(f"wrote {out_path.relative_to(ROOT).as_posix()} ({non_empty}/{len(layouts)} tables with class layouts)")
        return
    keys, meta = load_vtable_metadata()
    elf = None
    key_to_class = None
    if args.exe:
        sys.path.insert(0, str(ROOT / "tools"))
        import sites
        elf = sites.ElfImage(Path(args.exe).read_bytes())
        _, rows = sites.read_sites_tsv(ROOT / "blood/pkg/exe/linux/sites.tsv")
        class_ov = {}
        for r in rows:
            if r[1] == "class" and r[0] != "-":
                m = re.fullmatch(r"(\w+)(?:\+(\d+))?", r[2])
                if m:
                    class_ov[int(r[0], 16)] = (m[1], int(m[2] or 0))
        tables = elf.tables()
        by_cname = collections.defaultdict(list)
        first_map, second_map = {}, {}
        wanted_h = {row["name_hash"] for row in meta.values()}
        for vt, off, cls, cname in tables:
            by_cname[cname].append((off, vt, cls))
            w = sites.elf_windows_name(cname)
            if w:
                mh = next((sites.fingerprint(x.encode()) for x in (w, ".?AU" + w[4:]) if sites.fingerprint(x.encode()) in wanted_h), None)
                if mh is not None:
                    b = first_map if off == 0 else second_map
                    b[mh] = "SEVERAL" if mh in b else (vt, off, cls, cname)
        key_to_class = {}
        for k, row in meta.items():
            if k in class_ov:
                cn, num = class_ov[k]
                if cn in by_cname and num < len(by_cname[cn]):
                    off, vt, cls = sorted(by_cname[cn])[num]
                    key_to_class[k] = (cls, off)
            else:
                hit = (first_map if row["offset"] == 0 else second_map).get(row["name_hash"])
                if isinstance(hit, tuple):
                    key_to_class[k] = (hit[2], hit[1])

    by_vt = read_fields_by_vtable(postern_1_20_2=True, elf=elf, key_to_class=key_to_class)
    if args.key:
        k = int(args.key, 16)
        print(f"{k:#x} {keys.get(k)}: {len(by_vt.get(k, []))} offsets -> {[hex(x) for x in by_vt.get(k, [])]}")
        return
    vetos = [r for r, m in meta.items() if m["veto"]]
    print(f"vtables with read fields: {len(by_vt)} / {len(keys)} total ({sum(1 for r in vetos if r in by_vt)} / {len(vetos)} veto)")
    for k in sorted(by_vt):
        if k in meta:
            offs = ", ".join(f"{o:#x}" for o in by_vt[k])
            print(f"{k:#x}\t{meta[k]['key_name']}\t{len(by_vt[k])}\t{offs}")


if __name__ == "__main__":
    main()
