use crate::fingerprint::{fingerprint, head};
use crate::generated::{
    BUILD_EVIDENCE, CHECKS, CODE_ALTERNATIVES, DATA, EDGES, FUNCTIONS, KEYS, LAYOUT_ALTERNATIVES, MASKS, VTABLES,
    WITNESSES,
};
use crate::image::Image;
use crate::{Verified, Withheld};
use crate::{Code, ORIGINAL, Rva};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(crate) struct Function {
    pub reference: u32,
    pub len: u32,
    pub head: u64,
    pub hash: u64,
    pub masks: (u32, u32),
    pub tail: u32,
    pub tail_hash: u64,
    pub tail_masks: (u32, u32),
    pub pdata: bool,
    pub root: bool,
    pub edges: (u32, u32),
}

pub(crate) enum Edge {
    Field { from: u16, field: u32, end: u32 },
    Slot { vtable: u16, slot: u16 },
    After { function: u16, delta: u32 },
}

pub(crate) struct Vtable {
    pub name: u64,
    pub offset: u32,
    pub slots: u16,
    pub witnesses: (u32, u32),
    pub veto: bool,
}

impl Vtable {
    fn verify_layout(
        &self,
        index: u16,
        table: &mut Result<u32, Reason>,
        layout: &mut Result<(), Reason>,
        functions: &[Result<u32, Reason>],
        matches_alternative: impl FnOnce(u32) -> bool,
    ) {
        let witnesses = slice(&WITNESSES, self.witnesses);
        if !witnesses.is_empty() && witnesses.iter().all(|&w| functions[w as usize].is_ok()) {
            return;
        }
        if table.is_ok_and(matches_alternative) {
            return;
        }
        if witnesses.is_empty() {
            *table = table.and(Err(Reason::Unwitnessed));
        } else if self.veto {
            *layout = layout.and(Err(Reason::Layout(index)));
        } else {
            *table = table.and(Err(Reason::Layout(index)));
        }
    }
}

pub(crate) struct LayoutWitness {
    pub len: u32,
    pub hash: u64,
    pub position_hash: u64,
    pub slot: Option<u16>,
    pub callee: Option<LayoutCallee>,
}

pub(crate) struct LayoutCallee {
    pub call_end: u32,
    pub len: u32,
    pub hash: u64,
}

pub(crate) struct CodeAlternative {
    pub len: u32,
    pub head: u64,
    pub hash: u64,
    pub sites: &'static [(u32, u32)],
}

pub(crate) struct BuildEvidence {
    pub identity: [u8; 32],
    pub functions: &'static [(usize, u64, u64, u64)],
    pub slots: &'static [(usize, u16)],
    pub callees: &'static [(u16, CodeAlternative)],
}

impl CodeAlternative {
    fn locate(&self, image: &Image<'_>, pdata: &[(u32, u32)]) -> Result<(u32, u32), Reason> {
        let mut matching = pdata.iter().copied().filter(|&(start, end)| {
            end - start == self.len
                && image.section_of(start) == Some(b".text")
                && image.bytes(start, self.len as usize).is_some_and(|bytes| {
                    head(&bytes, &[]) == self.head && fingerprint(&bytes, &[]) == self.hash
                })
        });
        match (matching.next(), matching.next()) {
            (Some(range), None) => Ok(range),
            (Some(_), Some(_)) => Err(Reason::Ambiguous),
            _ => Err(Reason::Changed),
        }
    }
}

#[derive(Clone, Copy)]
struct CodeLocation {
    rva: u32,
    function: u32,
    end: u32,
}

impl LayoutWitness {
    fn matches(&self, image: &Image<'_>, pdata: &[(u32, u32)], table: u32) -> bool {
        let slot_start = if let Some(slot) = self.slot {
            let Some(start) = table.checked_add(8 * u32::from(slot)).and_then(|at| image.pointer(at))
            else {
                return false;
            };
            Some(start)
        } else {
            None
        };
        pdata.iter().any(|&(start, end)| {
            end - start == self.len
                && slot_start.is_none_or(|target| start == target)
                && fingerprint(&start.wrapping_sub(table).to_le_bytes(), &[]) == self.position_hash
                && image.section_of(start) == Some(b".text")
                && image
                    .bytes(start, self.len as usize)
                    .is_some_and(|bytes| {
                        fingerprint(&bytes, &[]) == self.hash
                            && self.callee.as_ref().is_none_or(|callee| callee.matches(image, start, &bytes))
                    })
        })
    }
}

impl LayoutCallee {
    fn matches(&self, image: &Image<'_>, start: u32, caller: &[u8]) -> bool {
        let end = self.call_end as usize;
        let displacement = i32::from_le_bytes(caller[end - 4..end].try_into().expect("generated call range"));
        start
            .checked_add(self.call_end)
            .and_then(|address| address.checked_add_signed(displacement))
            .filter(|&address| image.section_of(address) == Some(b".text"))
            .and_then(|address| image.bytes(address, self.len as usize))
            .is_some_and(|bytes| fingerprint(&bytes, &[]) == self.hash)
    }
}

pub(crate) struct Check {
    pub function: u16,
    pub field: u32,
    pub end: u32,
    pub target: Target,
}

pub(crate) enum Target {
    Function(u16),
    Data(u16),
    Vtable(u16),
    Internal(u32),
    Inside(u16, u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    Text,
    Rdata,
    Data,
}

pub(crate) struct Data {
    pub section: Section,
    pub edges: (u32, u32),
}

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Code(u16),
    Vtable(u16),
    Data(u16),
}

pub(crate) struct Key {
    pub rva: u32,
    pub name: &'static str,
    pub kind: Kind,
}

pub(crate) fn key(key: Rva) -> Option<&'static Key> {
    index(key).map(|i| &KEYS[i])
}

fn index(key: Rva) -> Option<usize> {
    let rva = u32::try_from(key.0).ok()?;
    KEYS.binary_search_by_key(&rva, |k| k.rva).ok()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Reason {
    Changed,
    Ambiguous,
    Unreached,
    Disagree,
    Section,
    Shape,
    Retargeted,
    Dependent,
    Unwitnessed,
    Unreadable,
    Layout(u16),
}

impl Reason {
    fn text(self) -> String {
        match self {
            Self::Changed => "its code differs from the reference build beyond moved addresses".into(),
            Self::Ambiguous => "its code occurs more than once and no unique reference reaches it".into(),
            Self::Unreached => "no located code references it".into(),
            Self::Disagree => "references from located code disagree".into(),
            Self::Section => "its reference leaves the expected section".into(),
            Self::Shape => "its vtable has a different number of slots".into(),
            Self::Retargeted => {
                "an operand reaches a different function or global than in the reference build".into()
            }
            Self::Dependent => "an operand reaches a function or global that is withheld".into(),
            Self::Unwitnessed => "no constructor witnesses its class layout on this build".into(),
            Self::Unreadable => "part of the running image could not be read".into(),
            Self::Layout(vtable) => format!(
                "struct layouts are unverified on this build: the constructor of {} changed",
                vtable_name(vtable)
            ),
        }
    }
}

fn vtable_name(index: u16) -> &'static str {
    KEYS.iter()
        .find(|k| matches!(k.kind, Kind::Vtable(v) if v == index))
        .map_or("a class", |k| k.name)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Summary {
    pub functions: usize,
    pub functions_found: usize,
    pub keys: usize,
    pub keys_verified: usize,
    pub code_withheld: usize,
    pub vtables_withheld: usize,
    pub data_withheld: usize,
    pub layout_checked: bool,
    pub layout_verified: bool,
    pub elapsed: Duration,
}

struct RvaMap {
    entries: Box<[(u32, u32)]>,
    mask: usize,
    shift: u32,
}

impl RvaMap {
    const EMPTY_KEY: u32 = u32::MAX;

    fn empty() -> Self {
        Self {
            entries: Box::new([]),
            mask: 0,
            shift: 0,
        }
    }

    fn from_pairs(count: usize, pairs: impl Iterator<Item = (u32, u32)>) -> Self {
        if count == 0 {
            return Self::empty();
        }
        let capacity = (count.saturating_mul(2).max(16)).next_power_of_two();
        let mask = capacity - 1;
        let shift = 32 - capacity.trailing_zeros();
        let mut entries = vec![(Self::EMPTY_KEY, 0_u32); capacity].into_boxed_slice();
        for (key, value) in pairs {
            if key == Self::EMPTY_KEY {
                continue;
            }
            let mut slot = (key.wrapping_mul(0x9E37_79B1) >> shift) as usize & mask;
            loop {
                let stored = entries[slot].0;
                if stored == Self::EMPTY_KEY {
                    entries[slot] = (key, value);
                    break;
                }
                if stored == key {
                    break;
                }
                slot = (slot + 1) & mask;
            }
        }
        Self {
            entries,
            mask,
            shift,
        }
    }

    #[inline]
    fn get(&self, key: u32) -> Option<u32> {
        if key == Self::EMPTY_KEY || self.entries.is_empty() {
            return None;
        }
        let mask = self.mask;
        let mut slot = (key.wrapping_mul(0x9E37_79B1) >> self.shift) as usize & mask;
        loop {
            let (stored, value) = self.entries[slot];
            if stored == key {
                return Some(value);
            }
            if stored == Self::EMPTY_KEY {
                return None;
            }
            slot = (slot + 1) & mask;
        }
    }
}

pub struct Located {
    base: usize,
    identity: Option<[u8; 32]>,
    pub(crate) postern_1_20_2: bool,
    functions: Vec<Result<u32, Reason>>,
    vtables: Vec<Result<u32, Reason>>,
    data: Vec<Result<u32, Reason>>,
    by_live: Vec<(u32, u32, u16)>,
    live_code_min: u32,
    live_code_max: u32,
    resolved_keys: RvaMap,
    live_keys: RvaMap,
    all_keys_verified: bool,
    originals: Vec<([u8; ORIGINAL], u8)>,
    alternate_code: HashMap<u32, Result<CodeLocation, Reason>>,
    layout: Result<(), Reason>,
    messages: Vec<Option<String>>,
    summary: Summary,
}

fn slice<'a>(table: &'a [u32], (start, count): (u32, u32)) -> &'a [u32] {
    &table[start as usize..(start + count) as usize]
}

impl Located {
    pub fn locate(image: &Image<'_>, layout_checked: bool) -> Self {
        Self::locate_image(image, layout_checked, None)
    }

    pub fn locate_build(image: &Image<'_>, identity: &[u8; 32]) -> Self {
        Self::locate_image(image, crate::layout_checked(identity), Some(*identity))
    }

    fn locate_image(image: &Image<'_>, layout_checked: bool, identity: Option<[u8; 32]>) -> Self {
        let started = Instant::now();
        image.begin();
        let pdata = pdata(image);
        let ends: HashMap<u32, u32> = pdata.iter().copied().collect();
        let mut functions: Vec<Result<u32, Reason>> = vec![Err(Reason::Unreached); FUNCTIONS.len()];
        let evidence = BUILD_EVIDENCE.iter().find(|item| Some(item.identity) == identity);
        let mut signatures = std::borrow::Cow::Borrowed(FUNCTIONS);
        let mut callees = HashMap::new();
        if let Some(build) = evidence {
            let signatures = signatures.to_mut();
            for &(index, head, hash, tail_hash) in build.functions {
                let f = &mut signatures[index];
                f.head = head;
                f.hash = hash;
                f.masks = (0, 0);
                f.tail_masks = (0, 0);
                f.tail_hash = tail_hash;
            }
            for (index, callee) in build.callees {
                callees.insert(*index, callee.locate(image, &pdata).map(|(start, _)| start));
            }
        }

        let mut wanted: HashMap<u32, Vec<u16>> = HashMap::new();
        for (index, f) in FUNCTIONS.iter().enumerate() {
            if f.root {
                wanted.entry(f.len).or_default().push(index as u16);
            }
        }
        let mut hits: Vec<(u32, u32)> = vec![(0, 0); FUNCTIONS.len()];
        for &(begin, end) in &pdata {
            let Some(candidates) = wanted.get(&(end - begin)) else { continue };
            let Some(bytes) = image.bytes(begin, (end - begin) as usize) else { continue };
            for &index in candidates {
                let f = &signatures[index as usize];
                let mask = slice(&MASKS, f.masks);
                if head(&bytes, mask) == f.head && fingerprint(&bytes, mask) == f.hash {
                    let hit = &mut hits[index as usize];
                    hit.0 = begin;
                    hit.1 += 1;
                }
            }
        }
        for (index, f) in FUNCTIONS.iter().enumerate() {
            if f.root {
                functions[index] = match hits[index] {
                    (start, 1) => Ok(start),
                    (_, 0) => Err(Reason::Changed),
                    _ => Err(Reason::Ambiguous),
                };
            }
        }

        let mut vtables = rtti(image);
        let by_rtti = vtables.clone();
        for (index, v) in VTABLES.iter().enumerate() {
            let slots = evidence.and_then(|build| build.slots.iter().find(|(i, _)| *i == index))
                .map_or(v.slots, |&(_, count)| count);
            if let Ok(table) = vtables[index]
                && slot_count(image, table) != u32::from(slots)
            {
                vtables[index] = Err(Reason::Shape);
            }
        }

        let roots = functions;
        let mut banned: Vec<Option<Reason>> = vec![None; FUNCTIONS.len()];
        let field = |from: u16, at: u32, end: u32, functions: &[Result<u32, Reason>]| -> Option<u32> {
            let start = *functions[from as usize].as_ref().ok()?;
            let disp = image.i32(start.checked_add(at)?)?;
            start.checked_add(end)?.checked_add_signed(disp)
        };
        let follow = |edge: &Edge, functions: &[Result<u32, Reason>]| -> Option<u32> {
            match *edge {
                Edge::After { function, delta } => functions[function as usize].as_ref().ok()?.checked_add(delta),
                Edge::Field { from, field: at, end } => field(from, at, end, functions),
                Edge::Slot { vtable, slot } => {
                    let table = *vtables[vtable as usize].as_ref().ok()?;
                    image.pointer(table.checked_add(8 * u32::from(slot))?)
                }
            }
        };
        let (functions, data) = loop {
            let mut functions: Vec<Result<u32, Reason>> = roots
                .iter()
                .zip(&banned)
                .map(|(root, ban)| ban.map_or(*root, Err))
                .collect();
            let mut changed = true;
            while changed {
                changed = false;
                for (index, f) in signatures.iter().enumerate() {
                    if functions[index].is_ok()
                        || f.edges.1 == 0
                        || functions[index] == Err(Reason::Changed)
                        || banned[index].is_some()
                    {
                        continue;
                    }
                    let mut found = None;
                    let mut disagree = false;
                    for edge in &EDGES[f.edges.0 as usize..(f.edges.0 + f.edges.1) as usize] {
                        let Some(target) = follow(edge, &functions) else { continue };
                        if f.pdata && ends.get(&target) != Some(&(target + f.len)) {
                            continue;
                        }
                        let Some(bytes) = image.bytes(target, f.len as usize) else { continue };
                        if fingerprint(&bytes, slice(&MASKS, f.masks)) != f.hash {
                            continue;
                        }
                        match found {
                            None => found = Some(target),
                            Some(t) if t != target => disagree = true,
                            _ => {}
                        }
                    }
                    if disagree {
                        functions[index] = Err(Reason::Disagree);
                    } else if let Some(target) = found {
                        functions[index] = Ok(target);
                        changed = true;
                    }
                }
            }

            let mut failed = false;
            for (index, f) in signatures.iter().enumerate() {
                let Ok(start) = functions[index] else { continue };
                if f.root || banned[index].is_some() {
                    continue;
                }
                let elsewhere = EDGES[f.edges.0 as usize..(f.edges.0 + f.edges.1) as usize].iter().any(|edge| {
                    follow(edge, &functions).is_some_and(|target| {
                        target != start
                            && (!f.pdata || ends.get(&target) == Some(&(target + f.len)))
                            && image
                                .bytes(target, f.len as usize)
                                .is_some_and(|bytes| fingerprint(&bytes, slice(&MASKS, f.masks)) == f.hash)
                    })
                });
                if elsewhere {
                    banned[index] = Some(Reason::Disagree);
                    failed = true;
                }
            }

            let data: Vec<Result<u32, Reason>> = DATA
                .iter()
                .map(|d| {
                    let mut found = None;
                    for edge in &EDGES[d.edges.0 as usize..(d.edges.0 + d.edges.1) as usize] {
                        let Some(target) = follow(edge, &functions) else { continue };
                        match found {
                            None => found = Some(target),
                            Some(t) if t != target => return Err(Reason::Disagree),
                            _ => {}
                        }
                    }
                    let target = found.ok_or(Reason::Unreached)?;
                    let section = match image.section_of(target) {
                        Some(b".text") => Some(Section::Text),
                        Some(b".rdata") => Some(Section::Rdata),
                        Some(b".data") => Some(Section::Data),
                        _ => None,
                    };
                    if section == Some(d.section) { Ok(target) } else { Err(Reason::Section) }
                })
                .collect();

            for check in CHECKS {
                let source = check.function as usize;
                let Ok(start) = functions[source] else { continue };
                let operand = || field(check.function, check.field, check.end, &functions);
                let verdict = match check.target {
                    Target::Internal(offset) => {
                        let stored = start.checked_add(check.field).and_then(|at| image.u32(at));
                        (stored != start.checked_add(offset)).then_some(Reason::Retargeted)
                    }
                    Target::Function(f) => reached(callees.get(&f).copied().unwrap_or(functions[f as usize]), operand()),
                    Target::Data(d) => reached(data[d as usize], operand()),
                    Target::Vtable(v) => reached(by_rtti[v as usize], operand()),
                    Target::Inside(f, offset) => reached(
                        functions[f as usize].and_then(|start| start.checked_add(offset).ok_or(Reason::Unreached)),
                        operand(),
                    ),
                };
                if let Some(reason) = verdict
                    && banned[source].is_none()
                {
                    banned[source] = Some(reason);
                    failed = true;
                }
            }
            if !failed {
                break (functions, data);
            }
        };

        let mut layout = Ok(());
        if !layout_checked {
            for (index, v) in VTABLES.iter().enumerate() {
                v.verify_layout(index as u16, &mut vtables[index], &mut layout, &functions, |table| {
                    LAYOUT_ALTERNATIVES.iter().any(|&(build, vtable, alternative)| {
                        usize::from(vtable) == index
                            && build.is_none_or(|id| identity.as_ref() == Some(id))
                            && alternative.iter().all(|w| w.matches(image, &pdata, table))
                    })
                });
            }
        }

        let mut alternate_code = HashMap::new();
        if layout.is_ok()
            && let Some((_, alternatives)) = CODE_ALTERNATIVES.iter().find(|(build, _)| Some(*build) == identity)
        {
            for alternative in *alternatives {
                let location = alternative.locate(image, &pdata);
                alternate_code.extend(alternative.sites.iter().map(|&(key, offset)| {
                    (key, location.map(|(function, end)| CodeLocation { rva: function + offset, function, end }))
                }));
            }
        }
        let mut by_live: Vec<(u32, u32, u16)> = functions
            .iter()
            .enumerate()
            .filter_map(|(i, f)| f.ok().map(|s| (s, s + FUNCTIONS[i].len, i as u16)))
            .collect();
        by_live.sort_unstable();
        let originals = KEYS
            .iter()
            .map(|k| {
                let Kind::Code(f) = k.kind else { return ([0; ORIGINAL], 0) };
                if let Some(location) = alternate_code.get(&k.rva) {
                    let Ok(location) = location else { return ([0; ORIGINAL], 0) };
                    return read_original(image, location.rva, location.end);
                }
                let Ok(start) = functions[f as usize] else { return ([0; ORIGINAL], 0) };
                let function = &signatures[f as usize];
                let offset = k.rva - function.reference;
                let tail = image
                    .bytes(start + function.len, function.tail as usize)
                    .filter(|bytes| function.tail > 0 && fingerprint(bytes, slice(&MASKS, function.tail_masks)) == function.tail_hash)
                    .map_or(0, |_| function.tail);
                read_original(image, start + offset, start + function.len + tail)
            })
            .collect::<Vec<_>>();

        let (mut functions, mut data, mut originals) = (functions, data, originals);
        if image.unreadable() {
            functions.fill(Err(Reason::Unreadable));
            vtables.fill(Err(Reason::Unreadable));
            data.fill(Err(Reason::Unreadable));
            by_live.clear();
            originals.fill(([0; ORIGINAL], 0));
            alternate_code.clear();
            layout = Err(Reason::Unreadable);
        }
        let live_code_min = by_live.first().map_or(u32::MAX, |&(start, _, _)| start);
        let live_code_max = by_live.iter().map(|&(_, end, _)| end).max().unwrap_or(0);
        let mut located = Self {
            base: image.base,
            identity,
            postern_1_20_2: engine_executable::build::POSTERN_1_20_2.iter().any(|build| identity == Some(build.exe_sha256)),
            functions,
            vtables,
            data,
            by_live,
            live_code_min,
            live_code_max,
            resolved_keys: RvaMap::empty(),
            live_keys: RvaMap::empty(),
            all_keys_verified: false,
            originals,
            alternate_code,
            layout,
            messages: Vec::new(),
            summary: Summary::default(),
        };
        if located.layout.is_ok() {
            let mut forward = Vec::with_capacity(KEYS.len());
            let mut reverse = Vec::with_capacity(KEYS.len());
            for k in KEYS {
                if let Some(live) = located.key_address(k) {
                    forward.push((k.rva, live));
                    reverse.push((live, k.rva));
                }
            }
            located.resolved_keys = RvaMap::from_pairs(forward.len(), forward.into_iter());
            located.live_keys = RvaMap::from_pairs(reverse.len(), reverse.into_iter());
        }
        located.messages = KEYS
            .iter()
            .map(|k| located.why(k).map(|r| Withheld::new(k.name, r.text()).to_string()))
            .collect();
        let mut summary = Summary {
            functions: FUNCTIONS.len(),
            functions_found: located.functions.iter().filter(|f| f.is_ok()).count(),
            keys: KEYS.len(),
            layout_checked,
            layout_verified: located.layout.is_ok(),
            ..Summary::default()
        };
        for k in KEYS {
            match (located.why(&k), k.kind) {
                (None, _) => summary.keys_verified += 1,
                (Some(_), Kind::Code(_)) => summary.code_withheld += 1,
                (Some(_), Kind::Vtable(_)) => summary.vtables_withheld += 1,
                (Some(_), Kind::Data(_)) => summary.data_withheld += 1,
            }
        }
        located.all_keys_verified = located.layout.is_ok() && summary.keys_verified == summary.keys;
        summary.elapsed = started.elapsed();
        located.summary = summary;
        located
    }

    pub fn summary(&self) -> Summary {
        self.summary
    }

    pub fn identity(&self) -> Option<&[u8; 32]> {
        self.identity.as_ref()
    }

    pub fn base(&self) -> usize {
        self.base
    }

    pub fn withheld(&self) -> impl Iterator<Item = (Rva, Withheld)> + '_ {
        KEYS.iter().filter_map(|k| {
            self.why(k)
                .map(|reason| (Rva(k.rva as usize), Withheld::new(k.name, reason.text())))
        })
    }

    pub fn moved(&self) -> impl Iterator<Item = (Rva, u32)> + '_ {
        KEYS.iter().filter_map(|k| {
            let live = self.key_address(k)?;
            (live != k.rva).then_some((Rva(k.rva as usize), live))
        })
    }

    pub fn withheld_key(&self, key: Rva) -> Option<Withheld> {
        match crate::locate::key(key) {
            Some(k) => self.why(k).map(|reason| Withheld::new(k.name, reason.text())),
            None => self.resolve(self.base, key).err(),
        }
    }

    fn why(&self, k: &Key) -> Option<Reason> {
        if let Some(location) = self.alternate_code.get(&k.rva) {
            return location.as_ref().err().copied();
        }
        match k.kind {
            Kind::Code(f) => self.functions[f as usize].err().or(self.layout.err()),
            Kind::Vtable(v) => self.vtables[v as usize].err().or(self.layout.err()),
            Kind::Data(d) => self.data[d as usize].err().or(self.layout.err()),
        }
    }

    #[inline]
    pub(crate) fn resolve(&self, base: usize, key: Rva) -> Verified<usize> {
        if base == self.base
            && let Ok(rva) = u32::try_from(key.0)
            && let Some(live) = self.resolved_keys.get(rva)
        {
            return Ok(self.base + live as usize);
        }
        self.resolve_slow(base, key)
    }

    #[cold]
    #[inline(never)]
    fn resolve_slow(&self, base: usize, key: Rva) -> Verified<usize> {
        if base != self.base {
            return Err(Withheld::new(crate::name(key), "image base differs from the located module"));
        }
        let rva = u32::try_from(key.0)
            .map_err(|_| Withheld::new(crate::name(key), "not a position in the reference build"))?;
        let live = match crate::locate::key(key) {
            Some(k) => {
                if let Some(reason) = self.why(k) {
                    return Err(Withheld::new(k.name, reason.text()));
                }
                self.key_address(k)
            }
            None => {
                let i = FUNCTIONS.partition_point(|f| f.reference <= rva).checked_sub(1);
                match i {
                    Some(i) if rva < FUNCTIONS[i].reference + FUNCTIONS[i].len => {
                        if let Err(reason) = self.functions[i] {
                            return Err(Withheld::new(crate::name(key), reason.text()));
                        }
                        self.code_address(i as u16, rva)
                    }
                    _ => {
                        return Err(Withheld::new(
                            crate::name(key),
                            "not a generated site; run tools/sites.py generate",
                        ));
                    }
                }
            }
        };
        live.map(|rva| self.base + rva as usize)
            .ok_or_else(|| Withheld::new(crate::name(key), "unresolved"))
    }

    fn code_address(&self, function: u16, rva: u32) -> Option<u32> {
        let start = self.functions[function as usize].ok()?;
        Some(start + (rva - FUNCTIONS[function as usize].reference))
    }

    fn key_address(&self, key: &Key) -> Option<u32> {
        if let Some(location) = self.alternate_code.get(&key.rva) {
            return location.as_ref().ok().map(|code| code.rva);
        }
        match key.kind {
            Kind::Code(f) => self.code_address(f, key.rva),
            Kind::Vtable(v) => self.vtables[v as usize].ok(),
            Kind::Data(d) => self.data[d as usize].ok(),
        }
    }

    pub(crate) fn code(&self, base: usize, key: Rva) -> Verified<Code> {
        let address = self.resolve(base, key)?;
        let k = crate::locate::key(key)
            .ok_or_else(|| Withheld::new(crate::name(key), "not a generated code site"))?;
        let Kind::Code(f) = k.kind else {
            return Err(Withheld::new(k.name, "not a code site"));
        };
        let (original, verified) = index(key).map_or(([0; ORIGINAL], 0), |i| self.originals[i]);
        let alternate = self.alternate_code.get(&k.rva).and_then(|location| location.as_ref().ok());
        let (function, end) = alternate.map_or_else(
            || {
                let start = self.functions[f as usize].unwrap_or(0);
                (start, start + FUNCTIONS[f as usize].len)
            },
            |location| (location.function, location.end),
        );
        Ok(Code {
            address,
            function: self.base + function as usize,
            end: self.base + end as usize,
            original,
            verified: usize::from(verified),
            alternate: alternate.is_some(),
        })
    }

    pub fn layouts(&self) -> Verified<()> {
        self.layout
            .map_err(|reason| Withheld::new("struct layouts", reason.text()))
    }

    pub fn message(&self, key: Rva) -> Option<&str> {
        let i = index(key).or_else(|| {
            let rva = u32::try_from(key.0).ok()?;
            let f = FUNCTIONS.partition_point(|f| f.reference <= rva).checked_sub(1)?;
            (rva < FUNCTIONS[f].reference + FUNCTIONS[f].len).then_some(())?;
            KEYS.iter().position(|k| matches!(k.kind, Kind::Code(c) if usize::from(c) == f))
        })?;
        self.messages[i].as_deref()
    }

    #[inline]
    pub(crate) fn live_key(&self, base: usize, address: usize) -> Option<Rva> {
        let rva = u32::try_from(address.checked_sub(base)?).ok()?;
        if base != self.base || self.layout.is_err() {
            return None;
        }
        self.live_keys.get(rva).map(|key| Rva(key as usize))
    }

    #[inline]
    pub(crate) fn resolved_key(&self, key: Rva) -> Option<usize> {
        let rva = u32::try_from(key.0).ok()?;
        self.resolved_keys
            .get(rva)
            .map(|live| self.base + live as usize)
    }

    #[inline]
    pub(crate) fn all_keys_verified(&self) -> bool {
        self.all_keys_verified
    }

    #[inline]
    pub(crate) fn reference(&self, base: usize, address: usize) -> Option<Rva> {
        let rva = u32::try_from(address.checked_sub(base)?).ok()?;
        if base != self.base || self.layout.is_err() {
            return None;
        }
        if let Some(key) = self.live_keys.get(rva) {
            return Some(Rva(key as usize));
        }
        if rva >= self.live_code_min && rva < self.live_code_max {
            let i = self.by_live.partition_point(|&(s, _, _)| s <= rva).checked_sub(1);
            if let Some(i) = i {
                let (start, end, f) = self.by_live[i];
                if rva < end {
                    return Some(Rva((FUNCTIONS[f as usize].reference + (rva - start)) as usize));
                }
            }
        }
        None
    }
}

fn read_original(image: &Image<'_>, at: u32, end: u32) -> ([u8; ORIGINAL], u8) {
    let verified = (end - at).min(ORIGINAL as u32) as usize;
    let mut original = [0; ORIGINAL];
    if let Some(bytes) = image.bytes(at, verified) {
        original[..verified].copy_from_slice(&bytes);
        (original, verified as u8)
    } else {
        ([0; ORIGINAL], 0)
    }
}

fn reached(target: Result<u32, Reason>, operand: Option<u32>) -> Option<Reason> {
    match target {
        Err(_) => Some(Reason::Dependent),
        Ok(target) => (operand != Some(target)).then_some(Reason::Retargeted),
    }
}

fn pdata(image: &Image<'_>) -> Vec<(u32, u32)> {
    let Some((_, bytes)) = image.section(b".pdata") else { return Vec::new() };
    let mut out: Vec<(u32, u32)> = bytes
        .chunks_exact(12)
        .map(|e| {
            (
                u32::from_le_bytes([e[0], e[1], e[2], e[3]]),
                u32::from_le_bytes([e[4], e[5], e[6], e[7]]),
            )
        })
        .take_while(|&(b, _)| b != 0)
        .filter(|&(b, e)| e > b)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn rtti(image: &Image<'_>) -> Vec<Result<u32, Reason>> {
    let mut want: HashMap<(u64, u32), u16> = HashMap::with_capacity(VTABLES.len());
    for (i, v) in VTABLES.iter().enumerate() {
        want.insert((v.name, v.offset), i as u16);
    }
    let mut out = vec![Err(Reason::Changed); VTABLES.len()];
    let Some((rdata, bytes)) = image.section(b".rdata") else { return out };
    let mut locators: HashMap<u32, u16> = HashMap::new();
    let mut counts = vec![0_u32; VTABLES.len()];
    for (i, w) in bytes.chunks_exact(4).enumerate() {
        if w != [1, 0, 0, 0] {
            continue;
        }
        let at = rdata + 4 * i as u32;
        if image.u32(at + 20) != Some(at) {
            continue;
        }
        let (Some(descriptor), Some(offset)) = (image.u32(at + 12), image.u32(at + 4)) else { continue };
        let Some(name) = image.cstring(descriptor + 16) else { continue };
        if let Some(&index) = want.get(&(fingerprint(&name, &[]), offset)) {
            locators.insert(at, index);
        }
    }
    let first = (8 - rdata % 8) % 8;
    for (i, q) in bytes[first as usize..].chunks_exact(8).enumerate() {
        let value = u64::from_le_bytes(q.try_into().unwrap_or([0; 8]));
        let Some(target) = value.checked_sub(image.pointer_base()) else { continue };
        let Ok(target) = u32::try_from(target) else { continue };
        if let Some(&index) = locators.get(&target) {
            counts[index as usize] += 1;
            out[index as usize] = Ok(rdata + first + 8 * i as u32 + 8);
        }
    }
    for (i, c) in counts.iter().enumerate() {
        if *c > 1 {
            out[i] = Err(Reason::Ambiguous);
        }
    }
    out
}

fn slot_count(image: &Image<'_>, table: u32) -> u32 {
    let mut n = 0;
    while let Some(target) = image.pointer(table + 8 * n) {
        if image.section_of(target) != Some(b".text") {
            break;
        }
        n += 1;
        if n > 4096 {
            break;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::{Reason, Vtable};

    #[test]
    fn a_veto_table_without_witnesses_withholds_only_its_own_key() {
        let definition = Vtable {
            name: 1,
            offset: 0,
            slots: 2,
            witnesses: (0, 0),
            veto: true,
        };
        let mut layout = Ok(());
        let mut table = Ok(400);
        definition.verify_layout(1, &mut table, &mut layout, &[], |_| false);
        assert_eq!(layout, Ok(()));
        assert_eq!(table, Err(Reason::Unwitnessed));
    }
}
