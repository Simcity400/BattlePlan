
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use replay_identity::Identity;
use sha2::{Digest, Sha256};

use super::{
    LayerPath, LayerRole, LayerSource, ResolveOptions, ResolvedLayer, ResolvedLayers, below,
    display, invalid, physfs_zip, record_digest, replaced_by,
};

pub const EQUIPMENT_VERSION: u32 = 1;

#[cfg(any(test, feature = "layer-fixtures"))]
pub const MAGIC_FOR_FIXTURES: &[u8; 4] = MAGIC;
const MAGIC: &[u8; 4] = b"H4FP";
#[cfg(any(test, feature = "layer-fixtures"))]
pub const VERSION_FOR_FIXTURES: u16 = VERSION;
const VERSION: u16 = 1;
const ART_POLICY: u32 = 1;
pub const INSTALL_BACKED_POLICY: u32 = 2;
const CHUNK_BYTES: usize = 2 << 20;
const HELD_BYTES: usize = 16 * CHUNK_BYTES;
const LEVEL: i32 = 19;
pub(crate) const KEPT_CHUNKS: usize = 1;
pub(crate) const LOADING_KEPT_CHUNKS: usize = 16;
const MAX_MANIFEST: usize = 1 << 30;

static FACTS_ZSTD: engine_allocation::zstd::Holder = engine_allocation::zstd::Holder::new("fact-pack");

thread_local! {
    static FACT_DECOMPRESSOR: RefCell<Option<engine_allocation::zstd::Decompressor>> = const { RefCell::new(None) };
}

fn decompress_fact(compressed: &[u8], raw_len: usize) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(raw_len);
    decompress_fact_into(compressed, raw_len, &mut out)?;
    Ok(out)
}

fn decompress_fact_into(compressed: &[u8], raw_len: usize, out: &mut Vec<u8>) -> io::Result<()> {
    FACT_DECOMPRESSOR.with(|slot| {
        let mut guard = slot.borrow_mut();
        let decompressor = match guard.as_mut() {
            Some(existing) => existing,
            None => guard.insert(engine_allocation::zstd::Decompressor::new(&FACTS_ZSTD)?),
        };
        out.clear();
        if out.capacity() < raw_len {
            out.reserve_exact(raw_len - out.capacity());
        }
        decompressor.decompress_append(compressed, out)?;
        Ok(())
    })
}

pub(super) fn unused_by_playback(path: &[u8]) -> bool {
    let lower = path.to_ascii_lowercase();
    if below(&lower, b"history/units")
        || below(&lower, b"history/general")
        || below(&lower, b"common/ai_strategy")
        || below(&lower, b"common/ai_strategy_plans")
        || below(&lower, b"common/ai_equipment")
        || below(&lower, b"common/ai_areas")
        || below(&lower, b"common/ai_templates")
        || below(&lower, b"common/ai_peace")
        || below(&lower, b"common/ai_focuses")
        || below(&lower, b"common/ai_faction_theaters")
        || below(&lower, b"common/scripted_guis")
        || below(&lower, b"common/bookmarks")
        || below(&lower, b"common/units/names")
    {
        return true;
    }
    if below(&lower, b"interface") && lower.ends_with(b".sfx") {
        return true;
    }
    if below(&lower, b"localisation") && !lower.ends_with(b".yml") {
        return true;
    }
    false
}

pub fn is_art(path: &[u8]) -> bool {
    is_art_under(ART_POLICY, path)
}

fn is_art_under(policy: u32, path: &[u8]) -> bool {
    let lower = path.to_ascii_lowercase();
    is_art_under_lower(policy, &lower)
}

pub(super) fn is_art_under_lower(_policy: u32, lower: &[u8]) -> bool {
    if below(lower, b"gfx") {
        return !(lower.ends_with(b".gfx") || lower.ends_with(b".asset") || lower.ends_with(b".txt"));
    }
    if below(lower, b"map/terrain") || lower.starts_with(b"map/world_normal.") {
        return true;
    }
    let extension = lower
        .rsplit(|byte| *byte == b'/')
        .next()
        .and_then(|name| name.iter().rposition(|byte| *byte == b'.').map(|at| &name[at..]))
        .unwrap_or_default();
    matches!(
        extension,
        b".dds"
            | b".tga"
            | b".png"
            | b".jpg"
            | b".jpeg"
            | b".mesh"
            | b".anim"
            | b".fnt"
            | b".ttf"
            | b".otf"
            | b".fx"
            | b".fxh"
            | b".shader"
            | b".wav"
            | b".ogg"
            | b".mp3"
            | b".cur"
            | b".ani"
            | b".ico"
            | b".psd"
            | b".pdn"
            | b".bik"
            | b".webm"
            | b".mp4"
    )
}

#[derive(Debug)]
pub struct CarriedFiles {
    bytes: Box<[u8]>,
    entries: Box<[(u32, u32, u32)]>,
    folded: Box<[u32]>,
}

fn cmp_ascii_lower(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    for (&x, &y) in a.iter().zip(b.iter()) {
        let ord = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

impl CarriedFiles {
    fn build(raw: Vec<(&[u8], u32)>, archive: bool) -> io::Result<Self> {
        let mut by_exact: Vec<(usize, &[u8], u32)> = raw
            .into_iter()
            .enumerate()
            .map(|(order, (path, file))| (order, path, file))
            .collect();
        by_exact.sort_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(&b.0)));
        let mut deduped: Vec<(usize, &[u8], u32)> = Vec::with_capacity(by_exact.len());
        for item in by_exact {
            if let Some(last) = deduped.last_mut()
                && last.1 == item.1
            {
                *last = item;
            } else {
                deduped.push(item);
            }
        }
        let total_bytes: usize = deduped.iter().map(|(_, path, _)| path.len()).sum();
        let _ = u32::try_from(total_bytes).map_err(|_| invalid("fact pack paths exceed 4 GiB"))?;
        let mut bytes = Vec::with_capacity(total_bytes);
        let mut entries = Vec::with_capacity(deduped.len());
        for &(_, path, file) in &deduped {
            let start = bytes.len() as u32;
            bytes.extend_from_slice(path);
            let len = u32::try_from(path.len()).map_err(|_| invalid("fact pack path too long"))?;
            entries.push((start, len, file));
        }
        let folded = if archive {
            Vec::new()
        } else {
            let mut order_idx: Vec<(usize, u32)> = deduped
                .iter()
                .enumerate()
                .map(|(idx, (order, _, _))| (*order, idx as u32))
                .collect();
            order_idx.sort_by(|&(ord_a, idx_a), &(ord_b, idx_b)| {
                let (sa, la, _) = entries[idx_a as usize];
                let (sb, lb, _) = entries[idx_b as usize];
                cmp_ascii_lower(
                    &bytes[sa as usize..(sa + la) as usize],
                    &bytes[sb as usize..(sb + lb) as usize],
                )
                .then(ord_a.cmp(&ord_b))
            });
            let mut folded = Vec::with_capacity(order_idx.len());
            for (_, idx) in order_idx {
                if let Some(&last_idx) = folded.last() {
                    let (sa, la, _) = entries[last_idx as usize];
                    let (sb, lb, _) = entries[idx as usize];
                    if cmp_ascii_lower(
                        &bytes[sa as usize..(sa + la) as usize],
                        &bytes[sb as usize..(sb + lb) as usize],
                    ) == std::cmp::Ordering::Equal
                    {
                        *folded.last_mut().unwrap() = idx;
                        continue;
                    }
                }
                folded.push(idx);
            }
            folded
        };
        Ok(Self {
            bytes: bytes.into_boxed_slice(),
            entries: entries.into_boxed_slice(),
            folded: folded.into_boxed_slice(),
        })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn path(&self, entry: (u32, u32, u32)) -> &[u8] {
        let start = entry.0 as usize;
        &self.bytes[start..start + entry.1 as usize]
    }

    fn find_exact(&self, target: &[u8]) -> Option<(&[u8], u32)> {
        let idx = self
            .entries
            .binary_search_by(|&entry| self.path(entry).cmp(target))
            .ok()?;
        let entry = self.entries[idx];
        Some((self.path(entry), entry.2))
    }

    fn find_folded(&self, target: &[u8]) -> Option<(&[u8], u32)> {
        let pos = self
            .folded
            .binary_search_by(|&idx| cmp_ascii_lower(self.path(self.entries[idx as usize]), target))
            .ok()?;
        let entry = self.entries[self.folded[pos] as usize];
        Some((self.path(entry), entry.2))
    }

    fn paths(&self) -> impl Iterator<Item = &[u8]> {
        self.entries.iter().map(|&entry| self.path(entry))
    }

    fn paths_with_prefix<'a>(&'a self, lower_prefix: &'a [u8]) -> impl Iterator<Item = &'a [u8]> + 'a {
        let matches = move |path: &&[u8]| path.len() >= lower_prefix.len() && path[..lower_prefix.len()].eq_ignore_ascii_case(lower_prefix);
        let archive = self.folded.is_empty();
        let start = self
            .folded
            .partition_point(|&idx| cmp_ascii_lower(self.path(self.entries[idx as usize]), lower_prefix) == std::cmp::Ordering::Less);
        let folded = self.folded[start..].iter().map(|&idx| self.path(self.entries[idx as usize])).take_while(matches);
        let exact = self.entries.iter().take(if archive { self.entries.len() } else { 0 }).map(|&entry| self.path(entry)).filter(matches);
        folded.chain(exact)
    }

    fn file_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.entries.iter().map(|&(_, _, file)| file)
    }
}

#[derive(Debug)]
pub enum LayerFacts {
    Carried(CarriedFiles),
    Withheld(String),
}

#[derive(Debug)]
pub struct PackLayer {
    pub role: LayerRole,
    pub id: String,
    pub archive: bool,
    pub hash: [u8; 32],
    pub replace_paths: Vec<LayerPath>,
    pub dlc_name: Option<String>,
    pub facts: LayerFacts,
}

impl PackLayer {
    pub(super) fn find(&self, path: &[u8]) -> io::Result<Option<(&[u8], u32)>> {
        match &self.facts {
            LayerFacts::Withheld(reason) => Err(withheld(&self.id, reason)),
            LayerFacts::Carried(files) => Ok(if self.archive {
                files.find_exact(path)
            } else {
                files.find_folded(path)
            }),
        }
    }

    pub(super) fn paths(&self) -> io::Result<impl Iterator<Item = &[u8]>> {
        match &self.facts {
            LayerFacts::Withheld(reason) => Err(withheld(&self.id, reason)),
            LayerFacts::Carried(files) => Ok(files.paths()),
        }
    }

    pub(super) fn paths_with_prefix<'a>(
        &'a self,
        lower_prefix: &'a [u8],
    ) -> io::Result<impl Iterator<Item = &'a [u8]> + 'a> {
        match &self.facts {
            LayerFacts::Withheld(reason) => Err(withheld(&self.id, reason)),
            LayerFacts::Carried(files) => Ok(files.paths_with_prefix(lower_prefix)),
        }
    }

    pub fn withheld(&self) -> Option<&str> {
        match &self.facts {
            LayerFacts::Withheld(reason) => Some(reason),
            LayerFacts::Carried { .. } => None,
        }
    }
}

fn withheld(id: &str, reason: &str) -> io::Error {
    invalid(format!("game facts of {id} are withheld: {reason}"))
}

#[derive(Clone, Copy, Debug)]
struct FileEntry {
    digest: [u8; 32],
    offset: u64,
    length: u64,
}

#[derive(Clone, Copy, Debug)]
struct Chunk {
    at: u64,
    compressed: u32,
    raw: u32,
    start: u64,
}

pub trait PackSource: Send + Sync {
    fn read_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()>;
    fn release(&self) {}
}

impl PackSource for Vec<u8> {
    fn read_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        let start = usize::try_from(offset).map_err(|_| invalid("fact pack offset"))?;
        let bytes = start
            .checked_add(out.len())
            .and_then(|end| self.get(start..end))
            .ok_or_else(|| invalid("fact pack is truncated"))?;
        out.copy_from_slice(bytes);
        Ok(())
    }
}

pub struct Pack {
    pub language: String,
    pub exe_hash: [u8; 32],
    pub vanilla_hash: [u8; 32],
    pub layers: Vec<PackLayer>,
    executable: Mutex<Result<Option<Vec<u8>>, String>>,
    fingerprint: [u8; 32],
    equipment: Result<u32, String>,
    pub bytes: u64,
    art_policy: u32,
    files: Vec<FileEntry>,
    verified_files: Box<[AtomicU64]>,
    chunks: Vec<Chunk>,
    source: Arc<dyn PackSource>,
    kept: Mutex<Vec<(usize, Arc<Vec<u8>>)>>,
    chunk_locks: Vec<Mutex<()>>,
    keeps: AtomicUsize,
    loading_holders: AtomicUsize,
    tables: std::sync::OnceLock<Result<engine_executable::executable_tables::Tables, String>>,
}

impl std::fmt::Debug for Pack {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Pack")
            .field("language", &self.language)
            .field("layers", &self.layers.len())
            .field("files", &self.files.len())
            .field("bytes", &self.bytes)
            .finish()
    }
}

impl Pack {
    fn compute_fingerprint(
        language: &str,
        exe_hash: [u8; 32],
        vanilla_hash: [u8; 32],
        bytes: u64,
        art_policy: u32,
        executable: Result<&[u8], &str>,
        equipment: &Result<u32, String>,
        layers: &[PackLayer],
        files: &[FileEntry],
        chunks: &[Chunk],
    ) -> [u8; 32] {
        let mut hasher = Sha256::new();
        let put_bytes = |hasher: &mut Sha256, bytes: &[u8]| {
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        };
        put_bytes(&mut hasher, language.as_bytes());
        hasher.update(exe_hash);
        hasher.update(vanilla_hash);
        hasher.update(bytes.to_le_bytes());
        hasher.update(art_policy.to_le_bytes());
        match executable {
            Ok(bytes) => {
                hasher.update([1]);
                put_bytes(&mut hasher, bytes);
            }
            Err(reason) => {
                hasher.update([0]);
                put_bytes(&mut hasher, reason.as_bytes());
            }
        }
        match equipment {
            Ok(version) => {
                hasher.update([1]);
                hasher.update(version.to_le_bytes());
            }
            Err(reason) => {
                hasher.update([0]);
                put_bytes(&mut hasher, reason.as_bytes());
            }
        }
        hasher.update((layers.len() as u64).to_le_bytes());
        for layer in layers {
            hasher.update([layer.role.byte(), u8::from(layer.archive)]);
            put_bytes(&mut hasher, layer.id.as_bytes());
            hasher.update(layer.hash);
            hasher.update((layer.replace_paths.len() as u64).to_le_bytes());
            for path in &layer.replace_paths {
                put_bytes(&mut hasher, path);
            }
            match &layer.dlc_name {
                Some(name) => {
                    hasher.update([1]);
                    put_bytes(&mut hasher, name.as_bytes());
                }
                None => hasher.update([0]),
            }
            match &layer.facts {
                LayerFacts::Carried(files) => {
                    hasher.update([1]);
                    hasher.update((files.len() as u64).to_le_bytes());
                }
                LayerFacts::Withheld(reason) => {
                    hasher.update([0]);
                    put_bytes(&mut hasher, reason.as_bytes());
                }
            }
        }
        hasher.update((files.len() as u64).to_le_bytes());
        for entry in files {
            hasher.update(entry.digest);
            hasher.update(entry.offset.to_le_bytes());
            hasher.update(entry.length.to_le_bytes());
        }
        hasher.update((chunks.len() as u64).to_le_bytes());
        hasher.finalize().into()
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }

    pub fn open_shared(
        key: (usize, u64, u64),
        source: Arc<dyn PackSource>,
        offset: u64,
        length: u64,
    ) -> io::Result<Arc<Self>> {
        static CACHE: OnceLock<Mutex<HashMap<(usize, u64, u64), Weak<Pack>>>> = OnceLock::new();
        let cache = CACHE.get_or_init(Mutex::default);
        {
            let mut map = cache.lock().unwrap_or_else(|error| error.into_inner());
            map.retain(|_, weak| weak.strong_count() > 0);
            if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
                return Ok(existing);
            }
        }
        let opened = Arc::new(Self::open(source, offset, length)?);
        let mut map = cache.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
            return Ok(existing);
        }
        map.insert(key, Arc::downgrade(&opened));
        Ok(opened)
    }

    pub fn open(source: Arc<dyn PackSource>, offset: u64, length: u64) -> io::Result<Self> {
        let mut prefix = [0; 14];
        source.read_at(offset, &mut prefix)?;
        if &prefix[..4] != MAGIC {
            return Err(invalid("not a fact pack"));
        }
        let version = u16::from_le_bytes([prefix[4], prefix[5]]);
        if version != VERSION {
            return Err(invalid(format!(
                "fact pack version {version} is not one this build reads ({VERSION})"
            )));
        }
        let compressed = u32::from_le_bytes(prefix[6..10].try_into().unwrap()) as usize;
        let raw = u32::from_le_bytes(prefix[10..14].try_into().unwrap()) as usize;
        if 14 + compressed as u64 > length || raw > MAX_MANIFEST {
            return Err(invalid("fact pack manifest lies outside its pack"));
        }
        let mut manifest = vec![0; compressed];
        source.read_at(offset + 14, &mut manifest)?;
        let manifest = decompress_fact(&manifest, raw)?;
        let mut input = Input(&manifest);
        let art_policy = input.u32()?;
        if art_policy != ART_POLICY && art_policy != INSTALL_BACKED_POLICY {
            return Err(invalid(format!(
                "fact pack art rule {art_policy} is not one this build reads (1 or 2)"
            )));
        }
        let exe_hash = input.digest()?;
        let vanilla_hash = input.digest()?;
        let language = input.string()?;
        let mut layers = Vec::new();
        for _ in 0..input.u32()? {
            let role = LayerRole::from_byte(input.u8()?)?;
            let id = input.string()?;
            let archive = input.u8()? != 0;
            let hash = input.digest()?;
            let mut replace_paths = Vec::new();
            for _ in 0..input.u32()? {
                replace_paths.push(input.bytes()?.to_vec());
            }
            let dlc_name = (input.u8()? != 0).then(|| input.string()).transpose()?;
            let facts = if input.u8()? == 0 {
                let count = input.u32()? as usize;
                let mut raw = Vec::with_capacity(count);
                for _ in 0..count {
                    let path = input.bytes()?;
                    let file = input.u32()?;
                    raw.push((path, file));
                }
                LayerFacts::Carried(CarriedFiles::build(raw, archive)?)
            } else {
                LayerFacts::Withheld(input.string()?)
            };
            layers.push(PackLayer {
                role,
                id,
                archive,
                hash,
                replace_paths,
                dlc_name,
                facts,
            });
        }
        let mut files = Vec::new();
        for _ in 0..input.u32()? {
            files.push(FileEntry {
                digest: input.digest()?,
                offset: input.u64()?,
                length: input.u64()?,
            });
        }
        let data = offset + 14 + compressed as u64;
        let mut chunks = Vec::new();
        let mut start = 0;
        let mut at = data;
        for _ in 0..input.u32()? {
            let compressed = input.u32()?;
            let raw = input.u32()?;
            if raw as usize > CHUNK_BYTES {
                return Err(invalid("fact pack chunk is larger than any written"));
            }
            chunks.push(Chunk {
                at,
                compressed,
                raw,
                start,
            });
            at += u64::from(compressed);
            start += u64::from(raw);
        }
        let executable = match input.u8()? {
            0 => Ok(input.bytes()?.to_vec()),
            _ => Err(input.string()?),
        };
        let equipment = match input.u8()? {
            0 => {
                let packed = input.u32()?;
                let held = input.u32()?;
                if held as usize >= files.len() {
                    return Err(invalid("fact pack names a file it does not hold"));
                }
                match packed {
                    EQUIPMENT_VERSION => Ok(held),
                    _ => Err(format!(
                        "the recording's game facts carry equipment facts of version {packed}; this build reads version {}",
                        EQUIPMENT_VERSION
                    )),
                }
            }
            _ => Err(input.string()?),
        };
        if !input.0.is_empty() || at != offset + length {
            return Err(invalid("fact pack manifest does not match its length"));
        }
        for layer in &layers {
            if let LayerFacts::Carried(carried) = &layer.facts
                && carried.file_ids().any(|file| file as usize >= files.len())
            {
                return Err(invalid("fact pack names a file it does not hold"));
            }
        }
        if files
            .iter()
            .any(|file| file.offset.checked_add(file.length).is_none_or(|end| end > start))
        {
            return Err(invalid("fact pack file lies outside its chunks"));
        }
        let fingerprint = Self::compute_fingerprint(
            &language,
            exe_hash,
            vanilla_hash,
            length,
            art_policy,
            executable.as_deref().map_err(String::as_str),
            &equipment,
            &layers,
            &files,
            &chunks,
        );
        Ok(Self {
            language,
            exe_hash,
            vanilla_hash,
            layers,
            executable: Mutex::new(executable.map(Some)),
            fingerprint,
            equipment,
            bytes: length,
            art_policy,
            verified_files: (0..files.len().div_ceil(64)).map(|_| AtomicU64::new(0)).collect(),
            files,
            chunk_locks: (0..chunks.len()).map(|_| Mutex::new(())).collect(),
            chunks,
            source,
            kept: Mutex::new(Vec::new()),
            keeps: AtomicUsize::new(KEPT_CHUNKS),
            loading_holders: AtomicUsize::new(0),
            tables: Default::default(),
        })
    }

    pub fn withheld(identity: &Identity, reason: &str, builtins: Vec<(LayerRole, String)>) -> Self {
        let layer = |role, id: &str, hash| PackLayer {
            role,
            id: id.to_owned(),
            archive: false,
            hash,
            replace_paths: Vec::new(),
            dlc_name: None,
            facts: LayerFacts::Withheld(reason.to_owned()),
        };
        let mut layers = vec![layer(LayerRole::Vanilla, "vanilla", identity.vanilla_hash)];
        let (below, above): (Vec<_>, Vec<_>) = builtins
            .into_iter()
            .partition(|(role, _)| *role != LayerRole::AboveMods);
        for (role, id) in below {
            layers.push(layer(role, &id, [0; 32]));
        }
        for dlc in &identity.dlc {
            layers.push(layer(LayerRole::Dlc, &dlc.id, dlc.hash));
        }
        for recorded in &identity.mods {
            layers.push(layer(LayerRole::Mod, &recorded.id, recorded.hash));
        }
        for (role, id) in above {
            layers.push(layer(role, &id, [0; 32]));
        }
        Self::of_withheld(&identity.language, identity.exe_hash, identity.vanilla_hash, layers, reason)
    }

    pub(super) fn withheld_layer(recorded: PackLayer, reason: &str) -> Self {
        let layer = PackLayer { facts: LayerFacts::Withheld(reason.to_owned()), ..recorded };
        Self::of_withheld("", [0; 32], [0; 32], vec![layer], reason)
    }

    fn of_withheld(language: &str, exe_hash: [u8; 32], vanilla_hash: [u8; 32], layers: Vec<PackLayer>, reason: &str) -> Self {
        let equipment = Err(reason.to_owned());
        let fingerprint = Self::compute_fingerprint(
            language,
            exe_hash,
            vanilla_hash,
            0,
            ART_POLICY,
            Err(reason),
            &equipment,
            &layers,
            &[],
            &[],
        );
        Self {
            language: language.to_owned(),
            exe_hash,
            vanilla_hash,
            layers,
            executable: Mutex::new(Err(reason.to_owned())),
            fingerprint,
            equipment,
            bytes: 0,
            art_policy: ART_POLICY,
            verified_files: Box::new([]),
            files: Vec::new(),
            chunks: Vec::new(),
            chunk_locks: Vec::new(),
            source: Arc::new(Vec::new()),
            kept: Mutex::new(Vec::new()),
            keeps: AtomicUsize::new(KEPT_CHUNKS),
            loading_holders: AtomicUsize::new(0),
            tables: Default::default(),
        }
    }

    pub fn binding_differs(&self, identity: &Identity) -> Option<String> {
        if self.exe_hash != identity.exe_hash || self.vanilla_hash != identity.vanilla_hash {
            return Some("the recording's facts belong to another game build or base game".to_owned());
        }
        let dlc = self
            .layers
            .iter()
            .filter(|layer| layer.role == LayerRole::Dlc)
            .map(|layer| (layer.id.as_str(), layer.hash));
        if !dlc.eq(identity.dlc.iter().map(|dlc| (dlc.id.as_str(), dlc.hash))) {
            return Some("the recording's facts name other DLC than it recorded".to_owned());
        }
        let mods = self
            .layers
            .iter()
            .filter(|layer| layer.role == LayerRole::Mod)
            .map(|layer| (layer.id.as_str(), layer.hash));
        if !mods.map(|(id, hash)| (super::mod_id_key(id), hash)).eq(identity.mods.iter().map(|layer| (super::mod_id_key(&layer.id), layer.hash))) {
            return Some("the recording's facts name other mods than it recorded".to_owned());
        }
        None
    }

    pub fn keeping(self, chunks: usize) -> Self {
        self.set_keeps(chunks);
        self
    }

    pub fn set_keeps(&self, chunks: usize) {
        let mut kept = self.kept.lock().unwrap_or_else(|error| error.into_inner());
        self.keeps.store(chunks, Ordering::Release);
        while kept.len() > chunks {
            kept.remove(0);
        }
    }

    pub(crate) fn acquire_loading(&self) {
        let kept = self.kept.lock().unwrap_or_else(|error| error.into_inner());
        if self.loading_holders.fetch_add(1, Ordering::AcqRel) == 0 {
            self.keeps.store(LOADING_KEPT_CHUNKS, Ordering::Release);
        }
        drop(kept);
    }

    pub(crate) fn release_loading(&self) {
        let evicted = {
            let mut kept = self.kept.lock().unwrap_or_else(|error| error.into_inner());
            if self.loading_holders.fetch_sub(1, Ordering::AcqRel) == 1 {
                self.keeps.store(KEPT_CHUNKS, Ordering::Release);
                if kept.len() > KEPT_CHUNKS {
                    let drop_count = kept.len() - KEPT_CHUNKS;
                    kept.drain(..drop_count).collect::<Vec<_>>()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            }
        };
        drop(evicted);
    }

    pub fn clear_kept(&self) {
        let mut kept = self.kept.lock().unwrap_or_else(|error| error.into_inner());
        kept.clear();
        kept.shrink_to_fit();
        self.source.release();
    }

    pub fn tables(&self) -> Result<engine_executable::executable_tables::Tables, String> {
        self.tables
            .get_or_init(|| {
                let bytes = {
                    let mut slot = self.executable.lock().unwrap_or_else(|error| error.into_inner());
                    match slot.as_mut() {
                        Ok(held) => held.take().ok_or_else(|| "the recorded tables were already consumed".to_owned())?,
                        Err(why) => return Err(why.clone()),
                    }
                };
                let tables = engine_executable::executable_tables::initialize_recorded(&bytes)
                    .map_err(|error| format!("the recorded tables cannot be read: {error}"))?;
                if tables.identity().sha256 != self.exe_hash {
                    return Err("the recorded tables are another executable's".to_owned());
                }
                Ok(tables)
            })
            .clone()
    }

    pub fn is_art(&self, path: &[u8]) -> bool {
        is_art_under(self.art_policy, path)
    }

    pub fn is_install_backed(&self) -> bool {
        self.art_policy == INSTALL_BACKED_POLICY
    }

    pub(super) fn is_art_lower(&self, lower: &[u8]) -> bool {
        is_art_under_lower(self.art_policy, lower)
    }

    pub fn language_name(&self) -> &str {
        self.language.strip_prefix("l_").unwrap_or(&self.language)
    }

    fn file_verified(&self, file: u32) -> bool {
        let idx = file as usize;
        self.verified_files
            .get(idx / 64)
            .is_some_and(|word| (word.load(Ordering::Acquire) & (1u64 << (idx % 64))) != 0)
    }

    fn mark_file_verified(&self, file: u32) {
        let idx = file as usize;
        if let Some(word) = self.verified_files.get(idx / 64) {
            word.fetch_or(1u64 << (idx % 64), Ordering::Release);
        }
    }

    pub(super) fn read_payload(&self, file: u32) -> io::Result<(Vec<u8>, super::ReadPayload)> {
        let entry = *self
            .files
            .get(file as usize)
            .ok_or_else(|| invalid("fact pack file is absent"))?;
        let mut bytes = Vec::with_capacity(entry.length as usize);
        let mut whole_chunks: Option<std::ops::Range<usize>> = None;
        let end = entry.offset + entry.length;
        let mut index = self.chunks.partition_point(|chunk| chunk.start + u64::from(chunk.raw) <= entry.offset);
        while (bytes.len() as u64) < entry.length {
            let chunk = *self
                .chunks
                .get(index)
                .ok_or_else(|| invalid("fact pack file runs past its chunks"))?;
            let raw = self.chunk(index, chunk)?;
            let from = (entry.offset + bytes.len() as u64 - chunk.start) as usize;
            let to = (end.min(chunk.start + u64::from(chunk.raw)) - chunk.start) as usize;
            bytes.extend_from_slice(&raw[from..to]);
            if from == 0 && to == raw.len() {
                whole_chunks.get_or_insert(index..index).end = index + 1;
            }
            index += 1;
        }
        if let Some(whole_chunks) = whole_chunks {
            self.kept.lock().unwrap_or_else(|error| error.into_inner())
                .retain(|(index, _)| !whole_chunks.contains(index));
        }
        let digest = if self.file_verified(file) {
            entry.digest
        } else {
            let computed: [u8; 32] = Sha256::digest(&bytes).into();
            if computed != entry.digest {
                return Err(invalid("a recorded game fact does not match its digest; the recording is damaged"));
            }
            self.mark_file_verified(file);
            computed
        };
        Ok((bytes, super::ReadPayload { length: entry.length, digest }))
    }

    pub(super) fn read_pieces(&self, file: u32, piece: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        let entry = *self
            .files
            .get(file as usize)
            .ok_or_else(|| invalid("fact pack file is absent"))?;
        let end = entry.offset + entry.length;
        let mut at = entry.offset;
        let verify = !self.file_verified(file);
        let mut digest = verify.then(Sha256::new);
        let mut index = self.chunks.partition_point(|chunk| chunk.start + u64::from(chunk.raw) <= entry.offset);
        while at < end {
            let chunk = *self
                .chunks
                .get(index)
                .ok_or_else(|| invalid("fact pack file runs past its chunks"))?;
            let raw = self.decompressed(index, chunk, false)?;
            let from = (at - chunk.start) as usize;
            let to = (end.min(chunk.start + u64::from(chunk.raw)) - chunk.start) as usize;
            if let Some(hasher) = digest.as_mut() {
                hasher.update(&raw[from..to]);
            }
            piece(&raw[from..to])?;
            at += (to - from) as u64;
            index += 1;
        }
        if let Some(hasher) = digest {
            let computed: [u8; 32] = hasher.finalize().into();
            if computed != entry.digest {
                return Err(invalid("a recorded game fact does not match its digest; the recording is damaged"));
            }
            self.mark_file_verified(file);
        }
        Ok(())
    }

    pub(super) fn chunk_span(&self, file: u32) -> Option<(usize, usize, u64, u64, [u8; 32])> {
        let entry = *self.files.get(file as usize)?;
        let first = self
            .chunks
            .partition_point(|chunk| chunk.start + u64::from(chunk.raw) <= entry.offset);
        let chunk = *self.chunks.get(first)?;
        let end = entry.offset + entry.length;
        if end <= chunk.start + u64::from(chunk.raw) {
            return Some((first, first, entry.offset - chunk.start, entry.length, entry.digest));
        }
        let mut last = first;
        while last < self.chunks.len()
            && self.chunks[last].start + u64::from(self.chunks[last].raw) < end
        {
            last += 1;
        }
        if last >= self.chunks.len() {
            return None;
        }
        Some((first, last, entry.offset, entry.length, entry.digest))
    }

    pub(super) fn chunk_start_raw(&self, index: usize) -> Option<(u64, u32)> {
        self.chunks.get(index).map(|c| (c.start, c.raw))
    }

    pub(super) fn decompress_chunk_uncached(&self, index: usize) -> io::Result<Arc<Vec<u8>>> {
        let chunk = *self
            .chunks
            .get(index)
            .ok_or_else(|| invalid("fact pack chunk index is out of range"))?;
        self.decompressed(index, chunk, false)
    }

    pub(super) fn decompress_chunk_shared(&self, index: usize) -> io::Result<Arc<Vec<u8>>> {
        let chunk = *self
            .chunks
            .get(index)
            .ok_or_else(|| invalid("fact pack chunk index is out of range"))?;
        self.decompressed(index, chunk, true)
    }

    pub(super) fn with_chunk_uncached<R>(
        &self,
        index: usize,
        comp_buf: &mut Vec<u8>,
        raw_buf: &mut Vec<u8>,
        f: impl FnOnce(&[u8]) -> io::Result<R>,
    ) -> io::Result<R> {
        let chunk = *self
            .chunks
            .get(index)
            .ok_or_else(|| invalid("fact pack chunk index is out of range"))?;
        let keeps = self.keeps.load(Ordering::Acquire);
        if keeps > 0 {
            let kept = self.kept.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(at) = kept.iter().position(|(kept, _)| *kept == index) {
                let raw = Arc::clone(&kept[at].1);
                drop(kept);
                return f(&raw);
            }
        }
        comp_buf.resize(chunk.compressed as usize, 0);
        self.source.read_at(chunk.at, comp_buf)?;
        let raw_len = chunk.raw as usize;
        decompress_fact_into(comp_buf, raw_len, raw_buf)?;
        if raw_buf.len() != raw_len {
            return Err(invalid("a fact pack chunk is damaged"));
        }
        f(raw_buf)
    }

    pub(super) fn verify_slice(&self, file: u32, slice: &[u8], expected: [u8; 32]) -> io::Result<()> {
        if !self.file_verified(file) {
            let computed: [u8; 32] = Sha256::digest(slice).into();
            if computed != expected {
                return Err(invalid("a recorded game fact does not match its digest; the recording is damaged"));
            }
            self.mark_file_verified(file);
        }
        Ok(())
    }

    fn chunk(&self, index: usize, chunk: Chunk) -> io::Result<Arc<Vec<u8>>> {
        self.decompressed(index, chunk, true)
    }

    fn decompressed(&self, index: usize, chunk: Chunk, keep: bool) -> io::Result<Arc<Vec<u8>>> {
        let keeps = self.keeps.load(Ordering::Acquire);
        if keeps > 0 {
            let mut kept = self.kept.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(at) = kept.iter().position(|(kept, _)| *kept == index) {
                let raw = Arc::clone(&kept[at].1);
                if keep {
                    let entry = kept.remove(at);
                    kept.push(entry);
                }
                return Ok(raw);
            }
        }
        let _chunk_guard = if keep && keeps > 0 {
            self.chunk_locks
                .get(index)
                .map(|lock| lock.lock().unwrap_or_else(|error| error.into_inner()))
        } else {
            None
        };
        if keep && keeps > 0 {
            let mut kept = self.kept.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(at) = kept.iter().position(|(kept, _)| *kept == index) {
                let entry = kept.remove(at);
                let raw = Arc::clone(&entry.1);
                kept.push(entry);
                return Ok(raw);
            }
        }
        let mut compressed = vec![0; chunk.compressed as usize];
        self.source.read_at(chunk.at, &mut compressed)?;
        let raw = decompress_fact(&compressed, chunk.raw as usize)?;
        if raw.len() != chunk.raw as usize {
            return Err(invalid("a fact pack chunk is damaged"));
        }
        let raw = Arc::new(raw);
        if !keep {
            return Ok(raw);
        }
        let mut kept = self.kept.lock().unwrap_or_else(|error| error.into_inner());
        let keeps = self.keeps.load(Ordering::Acquire);
        if keeps == 0 {
            return Ok(raw);
        }
        if !kept.iter().any(|(kept, _)| *kept == index) {
            while kept.len() >= keeps {
                kept.remove(0);
            }
            kept.push((index, Arc::clone(&raw)));
        }
        Ok(raw)
    }

    pub fn equipment_section(&self) -> Result<Vec<u8>, String> {
        let file = *self.equipment.as_ref().map_err(Clone::clone)?;
        let length = self.files.get(file as usize).map_or(0, |entry| entry.length as usize);
        let mut bytes = Vec::with_capacity(length);
        self.read_pieces(file, &mut |piece| {
            bytes.extend_from_slice(piece);
            Ok(())
        })
        .map_err(|error| format!("the recording's sub-unit needs cannot be read: {error}"))?;
        Ok(bytes)
    }

    pub fn stats(&self) -> (usize, u64) {
        (
            self.files.len(),
            self.chunks.iter().map(|chunk| u64::from(chunk.raw)).sum(),
        )
    }
}

#[derive(Clone, Debug, Default)]
pub struct WriteStats {
    pub files: usize,
    pub raw_bytes: u64,
    pub pack_bytes: u64,
    pub cached_chunks: usize,
    pub chunks: usize,
    pub withheld_layers: usize,
    pub held_bytes: u64,
}

pub struct Source<'a> {
    pub layers: &'a ResolvedLayers,
    pub withheld: BTreeMap<usize, String>,
    pub loaded: replay_identity::Loaded,
}

struct Planned<'a> {
    layer: &'a ResolvedLayer,
    index: usize,
    files: Vec<(LayerPath, [u8; 32])>,
    sizes: HashMap<LayerPath, u64>,
}

struct GameOrder {
    priority: Vec<usize>,
    absent: Vec<bool>,
    whole: Vec<bool>,
    unproven: Vec<bool>,
}

fn game_order(planned: &[Planned<'_>], loaded: &replay_identity::Loaded) -> GameOrder {
    let band = |plan: &Planned<'_>| match plan.layer.role {
        LayerRole::Dlc => Some(true),
        LayerRole::Mod => Some(false),
        _ => None,
    };
    let absent: Vec<bool> = planned.iter().map(|plan| band(plan).is_some_and(|dlc| loaded.absent(dlc, &plan.layer.id))).collect();
    let mut priority: Vec<usize> = (0..planned.len()).filter(|&position| !absent[position]).collect();
    for dlc in [true, false] {
        let order = if dlc { &loaded.order.dlc } else { &loaded.order.mods };
        if order.is_empty() {
            continue;
        }
        let slots: Vec<usize> = (0..priority.len()).filter(|&at| band(&planned[priority[at]]) == Some(dlc)).collect();
        let mut ranked: Vec<(usize, usize)> = slots
            .iter()
            .map(|&at| {
                let id = &planned[priority[at]].layer.id;
                let rank = order.iter().position(|held| if dlc { held == id } else { replay_identity::same_mod_id(held, id) }).unwrap_or(usize::MAX);
                (rank, priority[at])
            })
            .collect();
        ranked.sort_unstable();
        for (&slot, (_, position)) in slots.iter().zip(ranked) {
            priority[slot] = position;
        }
    }
    let mut whole = absent.clone();
    let expected = (0..planned.len()).filter(|&position| !absent[position]);
    for (expected, &position) in expected.zip(&priority) {
        whole[position] |= expected != position;
    }
    let unproven = planned.iter().map(|plan| band(plan).is_some_and(|dlc| loaded.unproven(dlc, &plan.layer.id))).collect();
    GameOrder { priority, absent, whole, unproven }
}

fn visible_files(planned: &[Planned<'_>], order: &GameOrder, excluded: impl Fn(usize) -> bool) -> Vec<Vec<usize>> {
    let mut visible = vec![Vec::new(); planned.len()];
    let mut higher_folder_exact: HashSet<&[u8]> = HashSet::new();
    let mut higher_archive_exact: HashSet<&[u8]> = HashSet::new();
    let mut higher_replaces: Vec<Vec<u8>> = Vec::new();
    for (position, plan) in planned.iter().enumerate() {
        if order.absent[position] && !excluded(plan.index) {
            visible[position] = (0..plan.files.len()).collect();
        }
    }
    for &position in order.priority.iter().rev() {
        let plan = &planned[position];
        if excluded(plan.index) {
            continue;
        }
        let is_archive = matches!(plan.layer.source, LayerSource::Archive(_));
        let whole = order.whole[position];
        let kept = &mut visible[position];
        kept.reserve(plan.files.len());
        for (file_index, (path, _)) in plan.files.iter().enumerate() {
            let exact = path.as_slice();
            if whole {
                kept.push(file_index);
                continue;
            }
            if higher_folder_exact.contains(exact)
                || (is_archive && higher_archive_exact.contains(exact))
            {
                continue;
            }
            if !higher_replaces.is_empty() {
                let lower = path.to_ascii_lowercase();
                if higher_replaces.iter().any(|root| replaced_by(&lower, root)) {
                    continue;
                }
            }
            kept.push(file_index);
        }
        if order.unproven[position] {
            continue;
        }
        if is_archive {
            for (path, _) in &plan.files {
                higher_archive_exact.insert(path.as_slice());
            }
        } else {
            for (path, _) in &plan.files {
                higher_folder_exact.insert(path.as_slice());
            }
        }
        for replace in &plan.layer.replace_paths {
            higher_replaces.push(replace.to_ascii_lowercase());
        }
    }
    visible
}

pub fn write(
    source: &Source<'_>,
    identity: &Identity,
    executable: Result<Vec<u8>, String>,
    cache_dir: &Path,
    cancelled: &(dyn Fn() -> bool + Sync),
    gather_equipment_section: impl FnOnce(&ResolvedLayers) -> Result<Vec<u8>, String>,
) -> io::Result<(Vec<u8>, WriteStats)> {
    let mut pack = Vec::new();
    let stats = write_to(source, identity, executable, cache_dir, cancelled, gather_equipment_section, &mut pack)?;
    Ok((pack, stats))
}

pub fn write_to(
    source: &Source<'_>,
    identity: &Identity,
    executable: Result<Vec<u8>, String>,
    cache_dir: &Path,
    cancelled: &(dyn Fn() -> bool + Sync),
    gather_equipment_section: impl FnOnce(&ResolvedLayers) -> Result<Vec<u8>, String>,
    out: &mut dyn Write,
) -> io::Result<WriteStats> {
    write_holding(source, identity, executable, cache_dir, cancelled, gather_equipment_section, HELD_BYTES, out)
}

pub fn write_manifest_only(
    source: &Source<'_>,
    identity: &Identity,
    executable: Result<Vec<u8>, String>,
    equipment_reason: &str,
) -> io::Result<(Vec<u8>, WriteStats)> {
    let mut pack = Vec::new();
    let stats = write_manifest_only_to(source, identity, executable, equipment_reason, &mut pack)?;
    Ok((pack, stats))
}

pub fn write_manifest_only_to(
    source: &Source<'_>,
    identity: &Identity,
    executable: Result<Vec<u8>, String>,
    equipment_reason: &str,
    out: &mut dyn Write,
) -> io::Result<WriteStats> {
    let mut planned = Vec::new();
    for (index, layer) in source.layers.layers.iter().enumerate() {
        if matches!(layer.role, LayerRole::UserDirectory | LayerRole::Visual) {
            continue;
        }
        planned.push((index, layer));
    }
    let mut head = Vec::new();
    put_u32(&mut head, INSTALL_BACKED_POLICY);
    head.extend_from_slice(&identity.exe_hash);
    head.extend_from_slice(&identity.vanilla_hash);
    put_bytes(&mut head, identity.language.as_bytes())?;
    put_u32(&mut head, count(planned.len())?);
    let mut withheld_layers = 0usize;
    for &(index, layer) in &planned {
        head.push(layer.role.byte());
        put_bytes(&mut head, layer.id.as_bytes())?;
        head.push(u8::from(matches!(layer.source, LayerSource::Archive(_))));
        head.extend_from_slice(&layer_identity_hash(layer, identity)?);
        put_u32(&mut head, count(layer.replace_paths.len())?);
        for path in &layer.replace_paths {
            put_bytes(&mut head, path)?;
        }
        match layer.dlc_name()? {
            Some(name) => {
                head.push(1);
                put_bytes(&mut head, name.as_bytes())?;
            }
            None => head.push(0),
        }
        match source.withheld.get(&index) {
            Some(reason) => {
                withheld_layers += 1;
                head.push(1);
                put_bytes(&mut head, reason.as_bytes())?;
            }
            None => {
                head.push(0);
                put_u32(&mut head, 0);
            }
        }
    }
    let equipment: Result<u32, String> = Err(equipment_reason.to_owned());
    let pack = prefix(&head, &[], &[], &executable, &equipment, LEVEL)?;
    out.write_all(&pack)?;
    Ok(WriteStats {
        files: 0,
        raw_bytes: 0,
        pack_bytes: pack.len() as u64,
        cached_chunks: 0,
        chunks: 0,
        withheld_layers,
        held_bytes: pack.len() as u64,
    })
}

fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "stopped")
}

fn localisation(path: &[u8]) -> bool {
    let lower = path.to_ascii_lowercase();
    below(&lower, b"localisation") && lower.ends_with(b".yml")
}

fn read_verified(layer: &ResolvedLayer, path: &[u8], digest: &[u8; 32]) -> io::Result<Vec<u8>> {
    let bytes = read_layer_file(layer, path)?;
    let actual: [u8; 32] = Sha256::digest(&bytes).into();
    if actual != *digest {
        return Err(invalid(format!("{} changed while its facts were gathered: {}", layer.id, display(path))));
    }
    Ok(bytes)
}

struct Layout {
    layer_files: Vec<Result<BTreeMap<LayerPath, u32>, String>>,
    stream: Vec<(usize, LayerPath, [u8; 32])>,
}

fn layout(
    planned: &[Planned<'_>],
    visible: &[Vec<usize>],
    excluded: impl Fn(usize) -> Option<String>,
    other_language: &HashMap<[u8; 32], bool>,
) -> io::Result<Layout> {
    let dropped = |digest: &[u8; 32]| other_language.get(digest).copied().unwrap_or(false);
    let mut carried_paths = BTreeSet::new();
    for (plan, indices) in planned.iter().zip(visible) {
        for &file_index in indices {
            let (path, digest) = &plan.files[file_index];
            if localisation(path) && !dropped(digest) {
                carried_paths.insert(path.to_ascii_lowercase());
            }
        }
    }
    let carries = |path: &LayerPath, digest: &[u8; 32]| {
        !(localisation(path) && dropped(digest) && !carried_paths.contains(&path.to_ascii_lowercase()))
    };
    let mut index_of: HashMap<[u8; 32], u32> = HashMap::new();
    let mut stream = Vec::new();
    let mut layer_files = Vec::new();
    for (position, (plan, indices)) in planned.iter().zip(visible).enumerate() {
        if let Some(reason) = excluded(plan.index) {
            layer_files.push(Err(reason));
            continue;
        }
        let mut carried = BTreeMap::new();
        for &file_index in indices {
            let (path, digest) = &plan.files[file_index];
            if !carries(path, digest) {
                continue;
            }
            let file = match index_of.get(digest) {
                Some(file) => *file,
                None => {
                    let file = count(stream.len()).map_err(|_| invalid("too many fact files"))?;
                    stream.push((position, path.clone(), *digest));
                    index_of.insert(*digest, file);
                    file
                }
            };
            carried.insert(path.clone(), file);
        }
        layer_files.push(Ok(carried));
    }
    fn ext_of(p: &[u8]) -> &[u8] {
        p.rsplit(|&byte| byte == b'/')
            .next()
            .and_then(|name| name.iter().rposition(|&byte| byte == b'.').map(|at| &name[at..]))
            .unwrap_or_default()
    }
    let mut order: Vec<usize> = (0..stream.len()).collect();
    order.sort_by(|&a, &b| {
        let pa = stream[a].1.to_ascii_lowercase();
        let pb = stream[b].1.to_ascii_lowercase();
        ext_of(&pa).cmp(ext_of(&pb)).then_with(|| pa.cmp(&pb)).then_with(|| a.cmp(&b))
    });
    let mut remap = vec![0u32; stream.len()];
    let mut sorted_stream = Vec::with_capacity(stream.len());
    let mut old_stream: Vec<Option<(usize, LayerPath, [u8; 32])>> = stream.into_iter().map(Some).collect();
    for (new_idx, old_idx) in order.into_iter().enumerate() {
        remap[old_idx] = new_idx as u32;
        sorted_stream.push(old_stream[old_idx].take().expect("unique index"));
    }
    for carried in layer_files.iter_mut().flatten() {
        for file in carried.values_mut() {
            *file = remap[*file as usize];
        }
    }
    Ok(Layout { layer_files, stream: sorted_stream })
}

struct Spool {
    path: PathBuf,
    file: Arc<Mutex<std::fs::File>>,
    length: u64,
}

impl Spool {
    fn create(cache_dir: &Path) -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("fact-pack-{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let mut last = None;
        for folder in [cache_dir.to_owned(), std::env::temp_dir()] {
            let path = folder.join(&name);
            match std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path) {
                Ok(file) => return Ok(Self { path, file: Arc::new(Mutex::new(file)), length: 0 }),
                Err(error) => last = Some(error),
            }
        }
        Err(last.unwrap_or_else(|| io::ErrorKind::NotFound.into()))
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut file = self.file.lock().unwrap_or_else(|error| error.into_inner());
        file.seek(SeekFrom::Start(self.length))?;
        file.write_all(bytes)?;
        self.length += bytes.len() as u64;
        Ok(())
    }

    fn copy_to(&self, out: &mut dyn Write) -> io::Result<()> {
        let mut file = self.file.lock().unwrap_or_else(|error| error.into_inner());
        file.seek(SeekFrom::Start(0))?;
        let copied = io::copy(&mut Read::by_ref(&mut *file).take(self.length), out)?;
        if copied != self.length {
            return Err(invalid("the fact pack's staged chunks are truncated"));
        }
        Ok(())
    }
}

impl Drop for Spool {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

struct Staged {
    prefix: Vec<u8>,
    chunks: Arc<Mutex<std::fs::File>>,
    length: u64,
}

impl PackSource for Staged {
    fn read_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        let split = self.prefix.len() as u64;
        let mut filled = 0;
        if offset < split {
            let from = offset as usize;
            let take = out.len().min(self.prefix.len() - from);
            out[..take].copy_from_slice(&self.prefix[from..from + take]);
            filled = take;
        }
        if filled < out.len() {
            let at = offset + filled as u64 - split;
            if at + (out.len() - filled) as u64 > self.length {
                return Err(invalid("fact pack is truncated"));
            }
            let mut file = self.chunks.lock().unwrap_or_else(|error| error.into_inner());
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut out[filled..])?;
        }
        Ok(())
    }
}

enum Interrupted {
    Layer(usize, String),
    Stopped(io::Error),
}

impl From<io::Error> for Interrupted {
    fn from(error: io::Error) -> Self {
        Self::Stopped(error)
    }
}

#[derive(Default)]
struct Streamed {
    files: Vec<FileEntry>,
    chunks: Vec<(usize, usize)>,
    cached_chunks: usize,
    held_bytes: u64,
}

fn compress_chunks(
    raws: &[&[u8]],
    cache: &Path,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> io::Result<Vec<(Vec<u8>, bool)>> {
    crate::parallel::map(raws, |raw| {
        if cancelled() {
            return Err(stopped());
        }
        let key: [u8; 32] = Sha256::new()
            .chain_update(LEVEL.to_le_bytes())
            .chain_update(raw)
            .finalize()
            .into();
        let path = cache.join(hex(&key));
        if let Ok(bytes) = std::fs::read(&path)
            && zstd::bulk::decompress(&bytes, raw.len()).is_ok_and(|back| back == *raw)
        {
            return Ok((bytes, true));
        }
        let bytes = zstd::bulk::compress(raw, LEVEL)?;
        let staged = path.with_extension(format!("{}.tmp", std::process::id()));
        if std::fs::write(&staged, &bytes).is_ok() && std::fs::rename(&staged, &path).is_err() {
            let _ = std::fs::remove_file(&staged);
        }
        Ok((bytes, false))
    })
    .into_iter()
    .collect()
}

fn stream(
    planned: &[Planned<'_>],
    order: &[(usize, LayerPath, [u8; 32])],
    spool: &mut Spool,
    cache: &Path,
    cancelled: &(dyn Fn() -> bool + Sync),
    held: usize,
) -> Result<Streamed, Interrupted> {
    let mut streamed = Streamed::default();
    let mut pending: Vec<u8> = Vec::new();
    let mut offset = 0u64;
    let mut emit = |raws: &[&[u8]], streamed: &mut Streamed| -> io::Result<()> {
        for (raw, (bytes, cached)) in raws.iter().zip(compress_chunks(raws, cache, cancelled)?) {
            spool.append(&bytes)?;
            streamed.chunks.push((raw.len(), bytes.len()));
            streamed.cached_chunks += usize::from(cached);
        }
        Ok(())
    };
    let batch = held.max(CHUNK_BYTES) / CHUNK_BYTES * CHUNK_BYTES;
    let flush = |emit: &mut dyn FnMut(&[&[u8]], &mut Streamed) -> io::Result<()>, pending: &mut Vec<u8>, last: bool, streamed: &mut Streamed| -> io::Result<()> {
        let whole = if last { pending.len() } else { pending.len() / CHUNK_BYTES * CHUNK_BYTES };
        if whole == 0 {
            return Ok(());
        }
        let raws: Vec<&[u8]> = pending[..whole].chunks(CHUNK_BYTES).collect();
        emit(&raws, streamed)?;
        pending.drain(..whole);
        Ok(())
    };
    let mut at = 0;
    while at < order.len() {
        let mut end = at;
        let mut planned_bytes = 0usize;
        while end < order.len() {
            let (position, path, _) = &order[end];
            let size = planned[*position].sizes.get(path).copied().unwrap_or(0) as usize;
            if end > at && planned_bytes.saturating_add(size) > held {
                break;
            }
            planned_bytes = planned_bytes.saturating_add(size);
            end += 1;
        }
        let group = &order[at..end];
        let read = crate::parallel::map(group, |(position, path, digest)| {
            if cancelled() {
                return Err(stopped());
            }
            read_verified(planned[*position].layer, path, digest)
        });
        let mut remaining = 0u64;
        let mut contents = Vec::with_capacity(group.len());
        for ((position, _, _), bytes) in group.iter().zip(read) {
            match bytes {
                Ok(bytes) => {
                    remaining += bytes.len() as u64;
                    contents.push(bytes);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error.into()),
                Err(error) => return Err(Interrupted::Layer(planned[*position].index, error.to_string())),
            }
        }
        for ((_, _, digest), bytes) in group.iter().zip(contents) {
            streamed.files.push(FileEntry { digest: *digest, offset, length: bytes.len() as u64 });
            offset += bytes.len() as u64;
            let mut rest = bytes.as_slice();
            if rest.len() >= CHUNK_BYTES {
                let fill = (CHUNK_BYTES - pending.len() % CHUNK_BYTES) % CHUNK_BYTES;
                pending.extend_from_slice(&rest[..fill]);
                rest = &rest[fill..];
                streamed.held_bytes = streamed.held_bytes.max(pending.len() as u64 + remaining);
                flush(&mut emit, &mut pending, false, &mut streamed)?;
                let whole = rest.len() / CHUNK_BYTES * CHUNK_BYTES;
                for piece in rest[..whole].chunks(batch) {
                    emit(&piece.chunks(CHUNK_BYTES).collect::<Vec<_>>(), &mut streamed)?;
                }
                rest = &rest[whole..];
            }
            pending.extend_from_slice(rest);
            streamed.held_bytes = streamed.held_bytes.max(pending.len() as u64 + remaining);
            remaining -= bytes.len() as u64;
            drop(bytes);
            if pending.len() >= batch {
                flush(&mut emit, &mut pending, false, &mut streamed)?;
            }
        }
        at = end;
    }
    flush(&mut emit, &mut pending, true, &mut streamed)?;
    Ok(streamed)
}

#[expect(clippy::too_many_arguments, reason = "the public writer's inputs plus the bound tests lower")]
fn write_holding(
    source: &Source<'_>,
    identity: &Identity,
    executable: Result<Vec<u8>, String>,
    cache_dir: &Path,
    cancelled: &(dyn Fn() -> bool + Sync),
    gather_equipment_section: impl FnOnce(&ResolvedLayers) -> Result<Vec<u8>, String>,
    held: usize,
    out: &mut dyn Write,
) -> io::Result<WriteStats> {
    let language = identity.language.strip_prefix("l_").unwrap_or(&identity.language);
    let mut planned = Vec::new();
    for (index, layer) in source.layers.layers.iter().enumerate() {
        if matches!(layer.role, LayerRole::UserDirectory | LayerRole::Visual) {
            continue;
        }
        let files: Vec<(LayerPath, [u8; 32])> = layer
            .hashes
            .iter()
            .filter(|(path, _)| super::fact_class(path) && !is_art(path) && !unused_by_playback(path))
            .map(|(path, digest)| (path.clone(), *digest))
            .collect();
        let sizes = files
            .iter()
            .filter_map(|(path, _)| Some((path.clone(), layer.files.get(path.as_slice())?.size)))
            .collect();
        planned.push(Planned { layer, index, files, sizes });
    }
    let order = game_order(&planned, &source.loaded);
    let cache = cache_dir.join("fact-chunks");
    let _ = std::fs::create_dir_all(&cache);
    let mut other_language: HashMap<[u8; 32], bool> = HashMap::new();
    let mut failed: BTreeMap<usize, String> = BTreeMap::new();
    let excluded = |failed: &BTreeMap<usize, String>, index: usize| {
        source.withheld.get(&index).or_else(|| failed.get(&index)).cloned()
    };
    let (layout, mut spool, streamed) = loop {
        let visible = visible_files(&planned, &order, |index| excluded(&failed, index).is_some());
        let mut wanted: Vec<(usize, LayerPath, [u8; 32])> = Vec::new();
        let mut seen = BTreeSet::new();
        for (position, indices) in visible.iter().enumerate() {
            let plan = &planned[position];
            if excluded(&failed, plan.index).is_some() {
                continue;
            }
            for &file_index in indices {
                let (path, digest) = &plan.files[file_index];
                if localisation(path) && !other_language.contains_key(digest) && seen.insert(*digest) {
                    wanted.push((position, path.clone(), *digest));
                }
            }
        }
        let read = crate::parallel::map(&wanted, |(position, path, digest)| {
            if cancelled() {
                return Err(stopped());
            }
            read_verified(planned[*position].layer, path, digest).map(|bytes| other_language_only(&bytes, language))
        });
        let before_failed = failed.len();
        for ((position, _, digest), other) in wanted.iter().zip(read) {
            match other {
                Ok(other) => {
                    other_language.insert(*digest, other);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
                Err(error) => {
                    failed.entry(planned[*position].index).or_insert_with(|| error.to_string());
                }
            }
        }
        if failed.len() != before_failed {
            continue;
        }
        let layout = layout(&planned, &visible, |index| excluded(&failed, index), &other_language)?;
        let mut spool = Spool::create(cache_dir)?;
        match stream(&planned, &layout.stream, &mut spool, &cache, cancelled, held) {
            Ok(streamed) => break (layout, spool, streamed),
            Err(Interrupted::Layer(index, reason)) => {
                failed.insert(index, reason);
            }
            Err(Interrupted::Stopped(error)) => return Err(error),
        }
    };
    trim_cache(&cache);
    let Streamed { mut files, mut chunks, cached_chunks, held_bytes } = streamed;
    let mut offset = files.last().map_or(0, |file| file.offset + file.length);
    let mut head = Vec::new();
    put_u32(&mut head, ART_POLICY);
    head.extend_from_slice(&identity.exe_hash);
    head.extend_from_slice(&identity.vanilla_hash);
    put_bytes(&mut head, identity.language.as_bytes())?;
    put_u32(&mut head, count(planned.len())?);
    for (plan, carried) in planned.iter().zip(&layout.layer_files) {
        let layer = plan.layer;
        head.push(layer.role.byte());
        put_bytes(&mut head, layer.id.as_bytes())?;
        head.push(u8::from(matches!(layer.source, LayerSource::Archive(_))));
        head.extend_from_slice(&layer_identity_hash(layer, identity)?);
        put_u32(&mut head, count(layer.replace_paths.len())?);
        for path in &layer.replace_paths {
            put_bytes(&mut head, path)?;
        }
        match layer.dlc_name()? {
            Some(name) => {
                head.push(1);
                put_bytes(&mut head, name.as_bytes())?;
            }
            None => head.push(0),
        }
        match carried {
            Ok(carried) => {
                head.push(0);
                put_u32(&mut head, count(carried.len())?);
                for (path, file) in carried {
                    put_bytes(&mut head, path)?;
                    put_u32(&mut head, *file);
                }
            }
            Err(reason) => {
                head.push(1);
                put_bytes(&mut head, reason.as_bytes())?;
            }
        }
    }
    let unequipped = prefix(&head, &files, &chunks, &executable, &Err("they are being gathered".to_owned()), 1)?;
    let staged = Staged { prefix: unequipped, chunks: Arc::clone(&spool.file), length: spool.length };
    let equipment = match gather_equipment(staged, identity, &source.loaded, gather_equipment_section) {
        Ok(gathered) => {
            if cancelled() {
                return Err(stopped());
            }
            let file = count(files.len())?;
            files.push(FileEntry {
                digest: Sha256::digest(&gathered).into(),
                offset,
                length: gathered.len() as u64,
            });
            offset += gathered.len() as u64;
            for piece in gathered.chunks(CHUNK_BYTES) {
                let bytes = zstd::bulk::compress(piece, LEVEL)?;
                spool.append(&bytes)?;
                chunks.push((piece.len(), bytes.len()));
            }
            Ok(file)
        }
        Err(why) => Err(why),
    };
    let head = prefix(&head, &files, &chunks, &executable, &equipment, LEVEL)?;
    out.write_all(&head)?;
    spool.copy_to(out)?;
    Ok(WriteStats {
        files: files.len(),
        raw_bytes: offset,
        pack_bytes: head.len() as u64 + spool.length,
        cached_chunks,
        chunks: chunks.len(),
        withheld_layers: layout.layer_files.iter().filter(|layer| layer.is_err()).count(),
        held_bytes,
    })
}

fn prefix(
    head: &[u8],
    files: &[FileEntry],
    chunks: &[(usize, usize)],
    executable: &Result<Vec<u8>, String>,
    equipment: &Result<u32, String>,
    level: i32,
) -> io::Result<Vec<u8>> {
    let mut manifest = head.to_vec();
    put_u32(&mut manifest, count(files.len())?);
    for file in files {
        manifest.extend_from_slice(&file.digest);
        manifest.extend_from_slice(&file.offset.to_le_bytes());
        manifest.extend_from_slice(&file.length.to_le_bytes());
    }
    put_u32(&mut manifest, count(chunks.len())?);
    for (raw, compressed) in chunks {
        put_u32(&mut manifest, count(*compressed)?);
        put_u32(&mut manifest, count(*raw)?);
    }
    match executable {
        Ok(bytes) => {
            manifest.push(0);
            put_bytes(&mut manifest, bytes)?;
        }
        Err(reason) => {
            manifest.push(1);
            put_bytes(&mut manifest, reason.as_bytes())?;
        }
    }
    match equipment {
        Ok(needs) => {
            manifest.push(0);
            put_u32(&mut manifest, EQUIPMENT_VERSION);
            put_u32(&mut manifest, *needs);
        }
        Err(reason) => {
            manifest.push(1);
            put_bytes(&mut manifest, reason.as_bytes())?;
        }
    }
    let packed_manifest = zstd::bulk::compress(&manifest, level)?;
    let mut pack = Vec::with_capacity(14 + packed_manifest.len());
    pack.extend_from_slice(MAGIC);
    pack.extend_from_slice(&VERSION.to_le_bytes());
    put_u32(&mut pack, count(packed_manifest.len())?);
    put_u32(&mut pack, count(manifest.len())?);
    pack.extend_from_slice(&packed_manifest);
    Ok(pack)
}

fn gather_equipment(
    staged: Staged, identity: &Identity, loaded: &replay_identity::Loaded,
    gather: impl FnOnce(&ResolvedLayers) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let mut identity = identity.clone();
    if *loaded != replay_identity::Loaded::default() {
        identity.verification = replay_identity::Verification::Partial {
            reason: "the game loaded its content as its mounts show".to_owned(),
            launcher: identity.roster(),
            memory: identity.roster(),
            loaded: loaded.clone(),
        };
    }
    let identity = &identity;
    let length = staged.prefix.len() as u64 + staged.length;
    let pack = Pack::open(Arc::new(staged), 0, length).map_err(|error| format!("the pack being written cannot be read back: {error}"))?;
    let tables = pack.tables().map_err(|why| format!("the equipment database needs the executable's tables: {why}"))?;
    let options = ResolveOptions { game_dir: PathBuf::new(), user_dir: PathBuf::new(), cache_dir: PathBuf::new() };
    let content = super::playback(identity, Ok(Arc::new(pack)), &options).map_err(|error| format!("the pack being written cannot be mounted: {error}"))?;
    engine_executable::executable_tables::scope(Some(tables), || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| gather(&content.layers))).unwrap_or_else(|panic| {
            let text = panic.downcast_ref::<&str>().map(|text| (*text).to_owned()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_default();
            Err(format!("the sub-unit needs' reader stopped: {text}"))
        })
    })
}

fn layer_identity_hash(layer: &ResolvedLayer, identity: &Identity) -> io::Result<[u8; 32]> {
    Ok(match layer.role {
        LayerRole::Dlc => identity
            .dlc
            .iter()
            .find(|dlc| dlc.id == layer.id)
            .map(|dlc| dlc.hash)
            .ok_or_else(|| invalid(format!("DLC {} is not in the recording's identity", layer.id)))?,
        LayerRole::Mod => identity
            .mods
            .iter()
            .find(|layer_mod| super::same_mod_id(&layer_mod.id, &layer.id))
            .map(|layer_mod| layer_mod.hash)
            .ok_or_else(|| invalid(format!("Mod {} is not in the recording's identity", layer.id)))?,
        _ => super::layer_hash(&layer.hashes)?,
    })
}

pub(super) fn read_layer_file(layer: &ResolvedLayer, path: &[u8]) -> io::Result<Vec<u8>> {
    match &layer.source {
        LayerSource::Folder(root) => {
            let (mut file, _) = super::folder_file(root, super::folder_text(path)?)?;
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut bytes)?;
            Ok(bytes)
        }
        LayerSource::Archive(archive_path) => {
            let entry = layer
                .files
                .get(path)
                .and_then(|member| member.archive_entry.clone())
                .ok_or_else(|| invalid(format!("{} is not in its archive", display(path))))?;
            let mut archive = physfs_zip::Archive::open(archive_path)?;
            let (_, bytes, _) = record_digest(&mut archive, &entry)?;
            bytes.ok_or_else(|| {
                invalid(format!(
                    "{} is an archive record the game does not open without a password",
                    display(path)
                ))
            })
        }
    }
}

fn other_language_only(bytes: &[u8], language: &str) -> bool {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut headers = 0;
    for line in text.split(|byte| *byte == b'\n') {
        let line = line.trim_ascii();
        let Some(rest) = line.strip_prefix(b"l_") else {
            continue;
        };
        let name_end = rest
            .iter()
            .position(|byte| !(byte.is_ascii_lowercase() || *byte == b'_'))
            .unwrap_or(rest.len());
        let (name, after) = rest.split_at(name_end);
        let Some(after) = after.strip_prefix(b":") else {
            continue;
        };
        let after = after.trim_ascii_start();
        let after = &after[after.iter().take_while(|byte| byte.is_ascii_digit()).count()..];
        let after = after.trim_ascii();
        if !(after.is_empty() || after.starts_with(b"#")) {
            continue;
        }
        if name == language.as_bytes() {
            return false;
        }
        headers += 1;
    }
    headers > 0
}

fn trim_cache(cache: &Path) {
    const KEEP: u64 = 1 << 30;
    let Ok(entries) = std::fs::read_dir(cache) else {
        return;
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            Some((metadata.modified().ok()?, metadata.len(), entry.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut total = 0;
    for (_, length, path) in files {
        total += length;
        if total > KEEP {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn count(value: usize) -> io::Result<u32> {
    u32::try_from(value).map_err(|_| invalid("fact pack field is too large"))
}

pub fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> io::Result<()> {
    put_u32(out, count(bytes.len())?);
    out.extend_from_slice(bytes);
    Ok(())
}

pub struct Input<'a>(pub &'a [u8]);

impl<'a> Input<'a> {
    pub fn take(&mut self, count: usize) -> io::Result<&'a [u8]> {
        if self.0.len() < count {
            return Err(invalid("fact pack manifest is truncated"));
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(taken)
    }

    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn digest(&mut self) -> io::Result<[u8; 32]> {
        Ok(self.take(32)?.try_into().unwrap())
    }

    fn bytes(&mut self) -> io::Result<&'a [u8]> {
        let length = self.u32()? as usize;
        self.take(length)
    }

    pub fn string(&mut self) -> io::Result<String> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| invalid("fact pack text is not UTF-8"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_is_told_from_facts() {
        assert!(is_art(b"gfx/interface/goals/a.dds"));
        assert!(is_art(b"gfx/fonts/hoi_18.fnt"));
        assert!(is_art(b"map/terrain/colormap_rgb_cityemissivemask_a.dds"));
        assert!(is_art(b"map/world_normal.bmp"));
        assert!(!is_art(b"gfx/interface/goals.gfx"));
        assert!(!is_art(b"gfx/entities/units.asset"));
        assert!(!is_art(b"gfx/posteffect_volumes.txt"));
        assert!(!is_art(b"map/provinces.bmp"));
        assert!(!is_art(b"common/units/infantry.txt"));
        assert!(!is_art(b"interface/topbar.gui"));
        assert!(is_art(b"interface/images/a.dds"));
    }

    #[test]
    fn other_languages_are_told_by_their_headers() {
        assert!(other_language_only(b"\xef\xbb\xbfl_german:\n A:0 \"x\"\n", "english"));
        assert!(!other_language_only(b"l_english:\n A:0 \"x\"\n", "english"));
        assert!(!other_language_only(b"l_german:\n A:0 \"x\"\nl_english:\n B:0 \"y\"\n", "english"));
        assert!(!other_language_only(b"# no header\n", "english"));
        assert!(!other_language_only(b"l_english:0\n A:0 \"x\"\nl_german:\n", "english"));
        assert!(other_language_only(b"l_german:0 # note\n A:0 \"x\"\n", "english"));
    }

    fn pack(raws: &[&[u8]], from: u64, to: u64, digest: Option<[u8; 32]>) -> Pack {
        let (mut bytes, mut chunks, mut stream) = (Vec::new(), Vec::new(), Vec::new());
        for raw in raws {
            let compressed = zstd::bulk::compress(raw, 1).unwrap();
            chunks.push(Chunk { at: bytes.len() as u64, compressed: compressed.len() as u32, raw: raw.len() as u32, start: stream.len() as u64 });
            bytes.extend_from_slice(&compressed);
            stream.extend_from_slice(raw);
        }
        let own: [u8; 32] = Sha256::digest(&stream[from as usize..to as usize]).into();
        Pack {
            language: "l_english".into(),
            exe_hash: [0; 32],
            vanilla_hash: [0; 32],
            layers: Vec::new(),
            executable: Mutex::new(Err("none".into())),
            fingerprint: [0; 32],
            equipment: Err("none".into()),
            bytes: bytes.len() as u64,
            art_policy: ART_POLICY,
            verified_files: Box::new([AtomicU64::new(0)]),
            files: vec![FileEntry { digest: digest.unwrap_or(own), offset: from, length: to - from }],
            chunk_locks: (0..chunks.len()).map(|_| Mutex::new(())).collect(),
            chunks,
            source: Arc::new(bytes),
            kept: Mutex::new(Vec::new()),
            keeps: AtomicUsize::new(KEPT_CHUNKS),
            loading_holders: AtomicUsize::new(0),
            tables: Default::default(),
        }
    }

    #[test]
    fn a_fact_read_in_pieces_is_the_fact_read_whole_and_keeps_no_chunk() {
        let raws: [&[u8]; 3] = [b"0123456789", b"abcdefghij", b"KLMNOPQRST"];
        let read = pack(&raws, 4, 26, None).keeping(1);
        let mut pieces = Vec::new();
        read.read_pieces(0, &mut |piece| {
            pieces.push(piece.to_vec());
            Ok(())
        })
        .unwrap();
        assert_eq!(pieces, [b"456789".to_vec(), b"abcdefghij".to_vec(), b"KLMNOP".to_vec()]);
        assert!(read.kept.lock().unwrap().is_empty(), "a piecewise read keeps no chunk");
        assert_eq!(read.read_payload(0).unwrap().0, pieces.concat());
        assert_eq!(read.kept.lock().unwrap().iter().map(|(index, _)| *index).collect::<Vec<_>>(), [2]);
        assert_eq!(read.read_payload(0).unwrap().0, pieces.concat());
        let roomy = pack(&raws, 4, 26, None).keeping(3);
        assert_eq!(roomy.read_payload(0).unwrap().0, pieces.concat());
        assert_eq!(roomy.kept.lock().unwrap().iter().map(|(index, _)| *index).collect::<Vec<_>>(), [0, 2]);
        let aligned = pack(&raws, 10, 20, None);
        assert_eq!(aligned.read_payload(0).unwrap().0, raws[1]);
        assert!(aligned.kept.lock().unwrap().is_empty());
        let unkept = pack(&raws, 4, 26, None).keeping(0);
        assert_eq!(unkept.read_payload(0).unwrap().0, pieces.concat());
        assert!(unkept.kept.lock().unwrap().is_empty());
        let damaged = pack(&raws, 4, 26, Some([7; 32]));
        let refused = damaged.read_pieces(0, &mut |_| Ok(())).unwrap_err().to_string();
        assert!(refused.contains("does not match its digest"), "{refused}");
    }

    #[test]
    fn shadowed_lower_layer_facts_are_omitted_without_changing_playback() {
        let root = std::env::temp_dir().join(format!("hoi4_facts_shadowed_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let base = root.join("base");
        let mod_dir = root.join("mod");
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let mut vanilla = super::super::fixtures::folder_of(
            "vanilla",
            &base,
            &[
                ("common/kept.txt", b"vanilla kept"),
                ("common/overridden.txt", b"vanilla overridden payload"),
                ("events/replaced_out.txt", b"vanilla replaced payload"),
                ("events/deeper/kept_below.txt", b"vanilla below the replaced folder"),
            ],
        );
        vanilla.role = LayerRole::Vanilla;
        let mut overhaul = super::super::fixtures::folder_of(
            "overhaul",
            &mod_dir,
            &[
                ("common/overridden.txt", b"mod override"),
                ("events/mod_only.txt", b"mod event"),
            ],
        );
        overhaul.role = LayerRole::Mod;
        overhaul.replace_paths = vec![b"events".to_vec()];
        let vanilla_hash = super::super::layer_hash(&vanilla.hashes).unwrap();
        let mod_hash = super::super::layer_hash(&overhaul.hashes).unwrap();
        let layers = ResolvedLayers::from_test_layers(vec![vanilla, overhaul]).unwrap();
        let identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [1; 32],
            exe_size: 1,
            vanilla_hash,
            dlc: Vec::new(),
            mods: vec![replay_identity::Mod {
                id: "overhaul".into(),
                display_name: "Overhaul".into(),
                declared_version: "1.0".into(),
                hash: mod_hash,
            }],
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: replay_identity::Verification::Unchecked,
        };
        let source = Source {
            layers: &layers,
            withheld: BTreeMap::new(),
            loaded: Default::default(),
        };
        let (bytes, stats) = write(
            &source,
            &identity,
            Err("none".to_owned()),
            &cache,
            &|| false,
            |_| Err("none".to_owned()),
        )
        .unwrap();
        assert_eq!(stats.files, 4);
        let mut older = Pack::open(Arc::new(bytes.clone()), 0, stats.pack_bytes).unwrap();
        let opened = Arc::new(Pack::open(Arc::new(bytes), 0, stats.pack_bytes).unwrap());
        assert_eq!(opened.stats().0, 4);
        let options = ResolveOptions {
            game_dir: root.join("empty_game"),
            user_dir: root.join("empty_user"),
            cache_dir: cache.clone(),
        };
        std::fs::create_dir_all(&options.game_dir).unwrap();
        std::fs::create_dir_all(&options.user_dir).unwrap();
        let playback = super::super::playback(&identity, Ok(opened), &options).unwrap();
        assert_eq!(playback.layers.read("common/kept.txt").unwrap(), b"vanilla kept");
        assert_eq!(playback.layers.read("common/overridden.txt").unwrap(), b"mod override");
        assert_eq!(playback.layers.read("events/mod_only.txt").unwrap(), b"mod event");
        assert_eq!(
            playback.layers.read("events/replaced_out.txt").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            playback.layers.read("events/deeper/kept_below.txt").unwrap(),
            b"vanilla below the replaced folder"
        );
        let withheld_source = Source {
            layers: &layers,
            withheld: BTreeMap::from([(1, "mod withheld".to_owned())]),
            loaded: Default::default(),
        };
        let (withheld, withheld_stats) = write(
            &withheld_source,
            &identity,
            Err("none".to_owned()),
            &cache,
            &|| false,
            |_| Err("none".to_owned()),
        )
        .unwrap();
        assert_eq!(withheld_stats.files, 4);
        let withheld = Arc::new(Pack::open(Arc::new(withheld), 0, withheld_stats.pack_bytes).unwrap());
        let partial = super::super::playback(&identity, Ok(withheld), &options).unwrap();
        let cached_mod = |layers: &ResolvedLayers| {
            layers.set_cache_dir(&cache);
            layers.cached_content("test", "overridden", 1, |layers| {
                layers.read("common/overridden.txt").map(|bytes| bytes.to_vec())
            })
        };
        assert_eq!(cached_mod(&playback.layers).unwrap(), b"mod override");
        crate::disk_cache::flush_async();
        let error = cached_mod(&partial.layers).unwrap_err();
        assert!(error.to_string().contains("mod withheld"), "{error}");
        let LayerFacts::Carried(carried) = &older.layers[0].facts else {
            unreachable!("the vanilla facts are carried")
        };
        let before_the_rule: Vec<(Vec<u8>, u32)> = carried
            .paths()
            .zip(carried.file_ids())
            .filter(|(path, _)| *path != b"events/deeper/kept_below.txt")
            .map(|(path, file)| (path.to_vec(), file))
            .collect();
        older.layers[0].facts = LayerFacts::Carried(
            CarriedFiles::build(
                before_the_rule.iter().map(|(path, file)| (path.as_slice(), *file)).collect(),
                false,
            )
            .unwrap(),
        );
        older.fingerprint = Pack::compute_fingerprint(
            &older.language,
            older.exe_hash,
            older.vanilla_hash,
            older.bytes,
            older.art_policy,
            Err("none"),
            &older.equipment,
            &older.layers,
            &older.files,
            &older.chunks,
        );
        let older = super::super::playback(&identity, Ok(Arc::new(older)), &options).unwrap();
        assert_eq!(
            older.layers.read("events/deeper/kept_below.txt").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let cached_below = |layers: &ResolvedLayers| {
            layers.set_cache_dir(&cache);
            layers.cached_content("test", "below", 1, |layers| {
                Ok(layers.read("events/deeper/kept_below.txt").is_ok())
            })
        };
        assert!(cached_below(&playback.layers).unwrap());
        crate::disk_cache::flush_async();
        assert!(
            !cached_below(&older.layers).unwrap(),
            "a pack written before the direct-children rule keeps its nested files absent, whatever a newer pack of the same stack cached"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_visual_mod_over_a_played_recording_keeps_listing_the_recorded_art() {
        let root = std::env::temp_dir().join(format!("hoi4_facts_visual_listing_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let base = root.join("base");
        let user = root.join("user");
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let mut vanilla = super::super::fixtures::folder_of(
            "vanilla",
            &base,
            &[
                ("common/kept.txt", b"vanilla kept"),
                ("gfx/flags/small/GER.tga", b"recorded flag"),
                ("interface/mapicons.gui", b"recorded layout"),
                ("localisation/english/names_l_english.yml", b"recorded names"),
            ],
        );
        vanilla.role = LayerRole::Vanilla;
        let vanilla_hash = super::super::layer_hash(&vanilla.hashes).unwrap();
        let layers = ResolvedLayers::from_test_layers(vec![vanilla]).unwrap();
        let identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [1; 32],
            exe_size: 1,
            vanilla_hash,
            dlc: Vec::new(),
            mods: Vec::new(),
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: replay_identity::Verification::Unchecked,
        };
        let source = Source { layers: &layers, withheld: BTreeMap::new(), loaded: Default::default() };
        let (bytes, stats) = write(&source, &identity, Err("none".to_owned()), &cache, &|| false, |_| Err("none".to_owned())).unwrap();
        let opened = Arc::new(Pack::open(Arc::new(bytes), 0, stats.pack_bytes).unwrap());
        let look = root.join("look");
        std::fs::create_dir_all(look.join("gfx/interface")).unwrap();
        std::fs::write(look.join("gfx/interface/plate.dds"), b"mod plate").unwrap();
        std::fs::create_dir_all(look.join("interface")).unwrap();
        std::fs::write(look.join("interface/mapicons.gui"), b"mod layout").unwrap();
        std::fs::create_dir_all(look.join("localisation/english")).unwrap();
        std::fs::write(look.join("localisation/english/names_l_english.yml"), b"mod names").unwrap();
        std::fs::create_dir_all(look.join("common")).unwrap();
        std::fs::write(look.join("common/kept.txt"), b"mod rule").unwrap();
        std::fs::create_dir_all(user.join("mod")).unwrap();
        std::fs::write(
            user.join("mod/look.mod"),
            format!("name=\"Look\"\npath=\"{}\"\n", look.to_string_lossy().replace('\\', "/")),
        )
        .unwrap();
        let options = ResolveOptions { game_dir: base, user_dir: user, cache_dir: cache };
        let mut played = super::super::playback(&identity, Ok(opened), &options).unwrap();
        let recorded: BTreeSet<Vec<u8>> = played.layers.art_paths().map(<[u8]>::to_vec).collect();
        assert!(recorded.contains(b"gfx/flags/small/GER.tga".as_slice()), "{recorded:?}");
        let plan = super::super::visual::apply(
            &mut played.layers,
            &options,
            &[super::super::visual::Choice { id: "mod/look.mod".into(), name: "Look".into() }],
            &[],
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
        let shown: BTreeSet<Vec<u8>> = played.layers.presentation().art_paths().map(<[u8]>::to_vec).collect();
        assert!(shown.contains(b"gfx/interface/plate.dds".as_slice()), "{shown:?}");
        assert!(
            recorded.is_subset(&shown),
            "a visual mod hides recorded art from listings: {:?}",
            recorded.difference(&shown).collect::<Vec<_>>()
        );
        let presentation = played.layers.presentation();
        assert_eq!(presentation.read("interface/mapicons.gui").unwrap(), b"mod layout", "a visual mod's interface layout is shown");
        assert_eq!(
            presentation.read("localisation/english/names_l_english.yml").unwrap(),
            b"mod names",
            "a visual mod's text is shown"
        );
        assert_eq!(presentation.read("common/kept.txt").unwrap(), b"vanilla kept", "a visual mod never changes a recorded rule");
        assert_eq!(played.layers.read("interface/mapicons.gui").unwrap(), b"recorded layout");
        assert_eq!(played.layers.read("localisation/english/names_l_english.yml").unwrap(), b"recorded names");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_recorded_mod_updated_to_another_map_is_refused_as_a_visual_mod() {
        let root = std::env::temp_dir().join(format!("hoi4_facts_recorded_mod_map_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (base, look, user, cache) = (root.join("base"), root.join("look"), root.join("user"), root.join("cache"));
        std::fs::create_dir_all(&cache).unwrap();
        let mut vanilla = super::super::fixtures::folder_of("vanilla", &base, &[("map/provinces.bmp", b"recorded provinces")]);
        vanilla.role = LayerRole::Vanilla;
        let mut recorded_mod = super::super::fixtures::folder_of(
            "look.mod",
            &look,
            &[("gfx/flags/GER.tga", b"mod flag"), ("map/provinces.bmp", b"recorded provinces")],
        );
        recorded_mod.role = LayerRole::Mod;
        let identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [1; 32],
            exe_size: 1,
            vanilla_hash: super::super::layer_hash(&vanilla.hashes).unwrap(),
            dlc: Vec::new(),
            mods: vec![replay_identity::Mod {
                id: "look.mod".into(),
                display_name: "Look".into(),
                declared_version: "1.0".into(),
                hash: super::super::layer_hash(&recorded_mod.hashes).unwrap(),
            }],
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: replay_identity::Verification::Unchecked,
        };
        let layers = ResolvedLayers::from_test_layers(vec![vanilla, recorded_mod]).unwrap();
        let source = Source { layers: &layers, withheld: BTreeMap::new(), loaded: Default::default() };
        let (bytes, stats) = write(&source, &identity, Err("none".to_owned()), &cache, &|| false, |_| Err("none".to_owned())).unwrap();
        drop(layers);
        let opened = Arc::new(Pack::open(Arc::new(bytes), 0, stats.pack_bytes).unwrap());
        std::fs::create_dir_all(user.join("mod")).unwrap();
        std::fs::write(
            user.join("mod/look.mod"),
            format!("name=\"Look\"\npath=\"{}\"\n", look.to_string_lossy().replace('\\', "/")),
        )
        .unwrap();
        let options = ResolveOptions { game_dir: base, user_dir: user, cache_dir: cache };
        let chosen = |opened: Arc<Pack>| {
            let mut played = super::super::playback(&identity, Ok(opened), &options).unwrap();
            super::super::visual::apply(
                &mut played.layers,
                &options,
                &[super::super::visual::Choice { id: "mod/look.mod".into(), name: "Look".into() }],
                &[super::super::visual::RecordedMod { id: "look.mod".into(), name: "Look".into() }],
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap()
        };
        let unchanged = chosen(Arc::clone(&opened));
        assert_eq!(unchanged.order.len(), 1, "the recording's own mod, unchanged, is shown: {unchanged:?}");
        assert!(unchanged.warnings.is_empty(), "{:?}", unchanged.warnings);
        std::fs::write(look.join("map/provinces.bmp"), b"provinces of a later version").unwrap();
        let plan = chosen(opened);
        assert!(plan.order.is_empty(), "{plan:?}");
        assert_eq!(
            super::super::visual::not_shown_reason(&plan.warnings[0], "mod/look.mod"),
            Some(super::super::visual::ANOTHER_MAP),
            "{:?}",
            plan.warnings
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_over_folder_keeps_lower_folder_file_for_case_folded_lookups() {
        let root = std::env::temp_dir().join(format!(
            "hoi4_facts_archive_case_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let base = root.join("base");
        let zip_path = root.join("mod.zip");
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let mut vanilla = super::super::fixtures::folder_of(
            "vanilla",
            &base,
            &[("common/foo.txt", b"vanilla folder payload")],
        );
        vanilla.role = LayerRole::Vanilla;
        let zip = super::super::fixtures::raw_zip(&[(b"common/foo.txt", 0, b"mod archive payload")]);
        std::fs::write(&zip_path, zip).unwrap();
        let mut archive = super::super::fixtures::archive_layer("archive_mod", &zip_path, &[]);
        archive.role = LayerRole::Mod;
        let vanilla_hash = super::super::layer_hash(&vanilla.hashes).unwrap();
        let mod_hash = super::super::layer_hash(&archive.hashes).unwrap();
        let layers = ResolvedLayers::from_test_layers(vec![vanilla, archive]).unwrap();
        let identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [1; 32],
            exe_size: 1,
            vanilla_hash,
            dlc: Vec::new(),
            mods: vec![replay_identity::Mod {
                id: "archive_mod".into(),
                display_name: "Archive Mod".into(),
                declared_version: "1.0".into(),
                hash: mod_hash,
            }],
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: replay_identity::Verification::Unchecked,
        };
        let source = Source {
            layers: &layers,
            withheld: BTreeMap::new(),
            loaded: Default::default(),
        };
        let (bytes, stats) = write(
            &source,
            &identity,
            Err("none".to_owned()),
            &cache,
            &|| false,
            |_| Err("none".to_owned()),
        )
        .unwrap();
        assert_eq!(stats.files, 2);
        let opened = Arc::new(Pack::open(Arc::new(bytes), 0, stats.pack_bytes).unwrap());
        let options = ResolveOptions {
            game_dir: root.join("empty_game"),
            user_dir: root.join("empty_user"),
            cache_dir: cache,
        };
        std::fs::create_dir_all(&options.game_dir).unwrap();
        std::fs::create_dir_all(&options.user_dir).unwrap();
        let playback = super::super::playback(&identity, Ok(opened), &options).unwrap();
        assert_eq!(
            playback.layers.read("common/foo.txt").unwrap(),
            b"mod archive payload"
        );
        assert_eq!(
            playback.layers.read("common/FOO.txt").unwrap(),
            b"vanilla folder payload"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn folder_over_folder_keeps_case_variant_for_descriptor_listings() {
        let root = std::env::temp_dir().join(format!(
            "hoi4_facts_folder_case_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let base = root.join("base");
        let mod_dir = root.join("mod");
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let mut vanilla = super::super::fixtures::folder_of(
            "vanilla",
            &base,
            &[("common/Foo.txt", b"vanilla payload")],
        );
        vanilla.role = LayerRole::Vanilla;
        let mut addon = super::super::fixtures::folder_of(
            "addon",
            &mod_dir,
            &[("common/foo.txt", b"mod payload")],
        );
        addon.role = LayerRole::Mod;
        let vanilla_hash = super::super::layer_hash(&vanilla.hashes).unwrap();
        let mod_hash = super::super::layer_hash(&addon.hashes).unwrap();
        let layers = ResolvedLayers::from_test_layers(vec![vanilla, addon]).unwrap();
        let expected_descriptors = layers.descriptor_paths("common", &[".txt"]).unwrap();
        let expected_listed = layers.listed_paths("common");
        let identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [1; 32],
            exe_size: 1,
            vanilla_hash,
            dlc: Vec::new(),
            mods: vec![replay_identity::Mod {
                id: "addon".into(),
                display_name: "Addon".into(),
                declared_version: "1.0".into(),
                hash: mod_hash,
            }],
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: replay_identity::Verification::Unchecked,
        };
        let source = Source {
            layers: &layers,
            withheld: BTreeMap::new(),
            loaded: Default::default(),
        };
        let (bytes, stats) = write(
            &source,
            &identity,
            Err("none".to_owned()),
            &cache,
            &|| false,
            |_| Err("none".to_owned()),
        )
        .unwrap();
        assert_eq!(stats.files, 2);
        let opened = Arc::new(Pack::open(Arc::new(bytes), 0, stats.pack_bytes).unwrap());
        let options = ResolveOptions {
            game_dir: root.join("empty_game"),
            user_dir: root.join("empty_user"),
            cache_dir: cache,
        };
        std::fs::create_dir_all(&options.game_dir).unwrap();
        std::fs::create_dir_all(&options.user_dir).unwrap();
        let playback = super::super::playback(&identity, Ok(opened), &options).unwrap();
        assert_eq!(
            playback.layers.descriptor_paths("common", &[".txt"]).unwrap(),
            expected_descriptors
        );
        assert_eq!(playback.layers.listed_paths("common"), expected_listed);
        assert_eq!(playback.layers.read("common/foo.txt").unwrap(), b"mod payload");
        assert_eq!(playback.layers.read("common/Foo.txt").unwrap(), b"mod payload");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_layer_the_game_did_not_prove_withholds_only_the_files_it_carries() {
        let root = std::env::temp_dir().join(format!("hoi4_facts_unproven_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let layer = |id: &str, role, files: &[(&str, &[u8])]| {
            let mut layer = super::super::fixtures::folder_of(id, &root.join(id), files);
            layer.role = role;
            layer
        };
        let vanilla = layer("vanilla", LayerRole::Vanilla, &[("common/kept.txt", b"vanilla kept")]);
        let utility = layer("utility", LayerRole::Mod, &[("common/utility.txt", b"utility")]);
        let overhaul = layer("overhaul", LayerRole::Mod, &[("common/overhaul.txt", b"overhaul")]);
        let recorded = |layer: &ResolvedLayer, name: &str| replay_identity::Mod {
            id: layer.id.clone(),
            display_name: name.into(),
            declared_version: String::new(),
            hash: super::super::layer_hash(&layer.hashes).unwrap(),
        };
        let mut identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [4; 32],
            exe_size: 1,
            vanilla_hash: super::super::layer_hash(&vanilla.hashes).unwrap(),
            dlc: Vec::new(),
            mods: vec![recorded(&utility, "Utility"), recorded(&overhaul, "Overhaul")],
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: replay_identity::Verification::Unchecked,
        };
        let layers = ResolvedLayers::from_test_layers(vec![vanilla, utility, overhaul]).unwrap();
        let source = Source { layers: &layers, withheld: BTreeMap::new(), loaded: Default::default() };
        let (bytes, stats) = write(&source, &identity, Err("none".to_owned()), &cache, &|| false, |_| Err("none".to_owned())).unwrap();
        let opened = Arc::new(Pack::open(Arc::new(bytes), 0, stats.pack_bytes).unwrap());
        identity.verification = replay_identity::Verification::Partial {
            reason: "mod utility was not mounted".into(),
            launcher: identity.roster(),
            memory: identity.roster(),
            loaded: replay_identity::Loaded { unproven: replay_identity::Roster { dlc: Vec::new(), mods: vec!["utility".into()] }, ..Default::default() },
        };
        identity.validate().unwrap();
        let options = ResolveOptions { game_dir: root.join("no game"), user_dir: root.join("no user"), cache_dir: cache };
        let played = super::super::playback(&identity, Ok(opened), &options).unwrap();
        assert_eq!(played.layers.read("common/overhaul.txt").unwrap(), b"overhaul");
        assert_eq!(played.layers.read("common/kept.txt").unwrap(), b"vanilla kept", "a file the layer does not carry reads through it");
        let refused = played.layers.read("common/utility.txt").unwrap_err().to_string();
        assert!(refused.contains("utility") && refused.contains("did not prove"), "{refused}");
        let listed: Vec<&[u8]> = played.layers.effective_paths().unwrap().map(|(path, _)| path).collect();
        assert!(listed.contains(&b"common/kept.txt".as_slice()) && listed.contains(&b"common/overhaul.txt".as_slice()), "a listing keeps the proven layers");
        assert!(!listed.contains(&b"common/utility.txt".as_slice()), "a catalogue never reads a file the game may not have loaded");
        let described = played.layers.descriptor_paths("common", &[".txt"]).unwrap();
        assert_eq!(described.len(), 2, "{described:?}");
        assert_eq!(played.layers.unproven_paths(), [(b"common/utility.txt".to_vec(), 1)]);
        assert!(
            played.notes.iter().any(|note| note.contains("mod Utility") && note.contains("withheld")),
            "{:?}",
            played.notes
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_layer_the_game_did_not_load_is_left_out_and_layers_follow_the_games_mount_order() {
        let root = std::env::temp_dir().join(format!("hoi4_facts_as_loaded_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let layer = |id: &str, role, files: &[(&str, &[u8])]| {
            let mut layer = super::super::fixtures::folder_of(id, &root.join(id), files);
            layer.role = role;
            layer
        };
        let vanilla = layer("vanilla", LayerRole::Vanilla, &[("common/shared.txt", b"vanilla")]);
        let utility = layer("utility", LayerRole::Mod, &[("common/shared.txt", b"utility")]);
        let overhaul = layer("overhaul", LayerRole::Mod, &[("common/shared.txt", b"overhaul"), ("common/overhaul.txt", b"overhaul only")]);
        let recorded = |layer: &ResolvedLayer, name: &str| replay_identity::Mod {
            id: layer.id.clone(),
            display_name: name.into(),
            declared_version: String::new(),
            hash: super::super::layer_hash(&layer.hashes).unwrap(),
        };
        let mut identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [4; 32],
            exe_size: 1,
            vanilla_hash: super::super::layer_hash(&vanilla.hashes).unwrap(),
            dlc: Vec::new(),
            mods: vec![recorded(&utility, "Utility"), recorded(&overhaul, "Overhaul")],
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: replay_identity::Verification::Unchecked,
        };
        let layers = ResolvedLayers::from_test_layers(vec![vanilla, utility, overhaul]).unwrap();
        let options = ResolveOptions { game_dir: root.join("no game"), user_dir: root.join("no user"), cache_dir: cache.clone() };
        let mods = |ids: &[&str]| replay_identity::Roster { dlc: Vec::new(), mods: ids.iter().map(|id| (*id).to_owned()).collect() };
        let mut as_loaded = |loaded: replay_identity::Loaded| {
            let source = Source { layers: &layers, withheld: BTreeMap::new(), loaded: loaded.clone() };
            let (bytes, stats) = write(&source, &identity, Err("none".to_owned()), &cache, &|| false, |_| Err("none".to_owned())).unwrap();
            let opened = Arc::new(Pack::open(Arc::new(bytes), 0, stats.pack_bytes).unwrap());
            identity.verification = replay_identity::Verification::Partial {
                reason: "the game loaded its content another way than the launcher listed".into(),
                launcher: identity.roster(),
                memory: identity.roster(),
                loaded,
            };
            identity.validate().unwrap();
            super::super::playback(&identity, Ok(opened), &options).unwrap()
        };

        let played = as_loaded(replay_identity::Loaded { absent: mods(&["overhaul"]), ..Default::default() });
        assert_eq!(played.layers.read("common/shared.txt").unwrap(), b"utility", "without the mod the game left out, the value is the game's own, never withheld");
        let missing = played.layers.read("common/overhaul.txt").unwrap_err().to_string();
        assert!(!missing.contains("withheld"), "a file of a mod the game did not load is simply not there: {missing}");
        assert!(played.layers.unproven_paths().is_empty());
        assert!(played.notes.iter().any(|note| note.contains("mod Overhaul was not loaded by the game")), "{:?}", played.notes);

        let played = as_loaded(replay_identity::Loaded { order: mods(&["overhaul", "utility"]), ..Default::default() });
        assert_eq!(played.layers.read("common/shared.txt").unwrap(), b"utility", "the mod the game mounted last answers, as in the game");
        assert_eq!(played.layers.read("common/overhaul.txt").unwrap(), b"overhaul only");
        assert!(played.layers.unproven_paths().is_empty(), "the game's order settles it, so nothing is withheld");
        assert!(played.notes.iter().any(|note| note.contains("Mods follow the order the game mounted them in")), "{:?}", played.notes);

        let split = as_loaded(replay_identity::Loaded { unproven: mods(&["overhaul"]), ..Default::default() });
        let refused = split.layers.read("common/shared.txt").unwrap_err().to_string();
        assert!(refused.contains("did not prove"), "a mod no mount evidence settles withholds what it could override: {refused}");
        let utility = split.layers.layers.iter().find(|layer| layer.id == "utility").unwrap();
        assert!(utility.listed_keys().any(|path| path == b"common/shared.txt"), "the pack keeps what an unproven layer would hide, so playback can tell what it could touch");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unproven_archive_over_a_folder_lists_no_file_a_read_refuses() {
        let root = std::env::temp_dir().join(format!("hoi4_facts_unproven_archive_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let mut vanilla = super::super::fixtures::folder_of(
            "vanilla",
            &root.join("vanilla"),
            &[("common/foo.txt", b"vanilla foo"), ("common/kept.txt", b"vanilla kept")],
        );
        vanilla.role = LayerRole::Vanilla;
        let zip_path = root.join("utility.zip");
        std::fs::write(&zip_path, super::super::fixtures::raw_zip(&[(b"common/foo.txt", 0, b"utility foo"), (b"common/Only.txt", 0, b"utility only")])).unwrap();
        let mut utility = super::super::fixtures::archive_layer("utility", &zip_path, &[]);
        utility.role = LayerRole::Mod;
        let mut identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [9; 32],
            exe_size: 1,
            vanilla_hash: [10; 32],
            dlc: Vec::new(),
            mods: vec![replay_identity::Mod { id: "utility".into(), display_name: "Utility".into(), declared_version: String::new(), hash: [11; 32] }],
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: replay_identity::Verification::Unchecked,
        };
        let layers = ResolvedLayers::from_test_layers(vec![vanilla, utility]).unwrap();
        let source = Source { layers: &layers, withheld: BTreeMap::new(), loaded: Default::default() };
        let (bytes, stats) = write(&source, &identity, Err("none".to_owned()), &cache, &|| false, |_| Err("none".to_owned())).unwrap();
        let opened = Arc::new(Pack::open(Arc::new(bytes), 0, stats.pack_bytes).unwrap());
        let options = ResolveOptions { game_dir: root.join("no game"), user_dir: root.join("no user"), cache_dir: cache };
        identity.verification = replay_identity::Verification::Verified { launcher: identity.roster(), memory: identity.roster() };
        let proven = super::super::playback(&identity, Ok(Arc::clone(&opened)), &options).unwrap();
        for listed in [proven.layers.listed_layer_paths(b"common").unwrap(), proven.layers.listed_layer_paths_with_suffix(b"common", b".txt").unwrap()] {
            assert!(listed.contains(b"common/Only.txt".as_slice()), "a recorded archive's files are listed by prefix, in their exact spelling: {listed:?}");
        }
        identity.verification = replay_identity::Verification::Partial {
            reason: "mod utility was not mounted".into(),
            launcher: identity.roster(),
            memory: identity.roster(),
            loaded: replay_identity::Loaded { unproven: replay_identity::Roster { dlc: Vec::new(), mods: vec!["utility".into()] }, ..Default::default() },
        };
        let played = super::super::playback(&identity, Ok(opened), &options).unwrap();
        for listed in [played.layers.listed_layer_paths(b"common").unwrap(), played.layers.listed_layer_paths_with_suffix(b"common", b".txt").unwrap()] {
            assert_eq!(listed, BTreeSet::from([b"common/kept.txt".to_vec()]), "the unproven archive's own file and the proven copy it overrides stay unlisted");
            for path in &listed {
                played.layers.read_path(path).unwrap();
            }
        }
        let described = played.layers.descriptor_paths("common", &[".txt"]).unwrap();
        let effective: Vec<Vec<u8>> = played.layers.effective_paths().unwrap().map(|(path, _)| path.to_vec()).collect();
        for path in described.iter().map(|path| path.as_bytes().to_vec()).chain(effective) {
            played.layers.read_path(&path).unwrap_or_else(|error| panic!("{} is listed but refused: {error}", String::from_utf8_lossy(&path)));
        }
        assert_eq!(described.len(), 1, "only the proven file the unproven archive does not override is listed: {described:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_pack_larger_than_the_writer_may_hold_keeps_its_bytes() {
        let root = std::env::temp_dir().join(format!("hoi4_facts_streamed_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let text = |seed: &str, bytes: usize| {
            let mut out = Vec::with_capacity(bytes + 64);
            let mut line = 0u64;
            while out.len() < bytes {
                out.extend_from_slice(format!("{seed} = {{ value = {} weight = {} }}\n", line, line * 7 % 13).as_bytes());
                line += 1;
            }
            out.truncate(bytes);
            out
        };
        let large = text("vanilla_large", 3 * CHUNK_BYTES + 17);
        let shared = text("shared", CHUNK_BYTES / 2 + 3);
        let english = b"\xef\xbb\xbfl_english:\n KEY:0 \"English\"\n".to_vec();
        let german = b"l_german:\n KEY:0 \"Deutsch\"\n".to_vec();
        let mut vanilla = super::super::fixtures::folder_of(
            "vanilla",
            &root.join("base"),
            &[
                ("common/large.txt", &large),
                ("common/shared.txt", &shared),
                ("common/small.txt", b"small"),
                ("localisation/english/a_l_english.yml", &english),
                ("localisation/german/a_l_german.yml", &german),
                ("localisation/german/kept_l_german.yml", &german),
            ],
        );
        vanilla.role = LayerRole::Vanilla;
        let overhaul_large = text("overhaul", 2 * CHUNK_BYTES - 5);
        let mut overhaul = super::super::fixtures::folder_of(
            "overhaul",
            &root.join("mod"),
            &[
                ("common/large_mod.txt", &overhaul_large),
                ("common/copy_of_shared.txt", &shared),
                ("localisation/german/kept_l_german.yml", b"l_english:\n KEY:0 \"Kept\"\n"),
            ],
        );
        overhaul.role = LayerRole::Mod;
        let vanilla_hash = super::super::layer_hash(&vanilla.hashes).unwrap();
        let mod_hash = super::super::layer_hash(&overhaul.hashes).unwrap();
        let layers = ResolvedLayers::from_test_layers(vec![vanilla, overhaul]).unwrap();
        let identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [3; 32],
            exe_size: 1,
            vanilla_hash,
            dlc: Vec::new(),
            mods: vec![replay_identity::Mod {
                id: "overhaul".into(),
                display_name: "Overhaul".into(),
                declared_version: "1.0".into(),
                hash: mod_hash,
            }],
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: replay_identity::Verification::Unchecked,
        };
        let source = Source { layers: &layers, withheld: BTreeMap::new(), loaded: Default::default() };
        let mut bytes = Vec::new();
        let stats = write_holding(&source, &identity, Err("none".to_owned()), &cache, &|| false, |_| Err("none".to_owned()), CHUNK_BYTES, &mut bytes).unwrap();
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(hex(&digest), "3f8a4ec73da1dfbb79312954a8c64213f6a6d7593c71397ccb4a45483ff1a040", "the pack's bytes changed");
        assert_eq!(stats.pack_bytes, bytes.len() as u64);
        assert!(
            stats.held_bytes <= (CHUNK_BYTES + large.len()) as u64 && stats.held_bytes < stats.raw_bytes,
            "the writer held {} of {} fact bytes at once",
            stats.held_bytes,
            stats.raw_bytes
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unused_by_playback_omits_dead_directories_and_keeps_needed_facts() {
        assert!(unused_by_playback(b"history/units/GER_1936.txt"));
        assert!(unused_by_playback(b"history/general/generic_advisors.txt"));
        assert!(unused_by_playback(b"common/ai_strategy/GER.txt"));
        assert!(unused_by_playback(b"common/ai_equipment/generic_tank.txt"));
        assert!(unused_by_playback(b"common/scripted_guis/mod_gui.txt"));
        assert!(unused_by_playback(b"common/bookmarks/the_gathering_storm.txt"));
        assert!(unused_by_playback(b"common/units/names/00_GER_names.txt"));
        assert!(unused_by_playback(b"interface/sound.sfx"));
        assert!(unused_by_playback(b"localisation/readme.txt"));

        assert!(!unused_by_playback(b"map/supplyareas/1-SupplyArea.txt"));
        assert!(!unused_by_playback(b"map/supply_nodes.txt"));
        assert!(!unused_by_playback(b"history/states/1-Corsica.txt"));
        assert!(!unused_by_playback(b"history/countries/GER - Germany.txt"));
        assert!(!unused_by_playback(b"common/units/names_divisions/GER_names_divisions.txt"));
        assert!(!unused_by_playback(b"common/ideas/germany.txt"));
        assert!(!unused_by_playback(b"common/national_focus/germany.txt"));
        assert!(!unused_by_playback(b"localisation/english/core_l_english.yml"));
        assert!(!unused_by_playback(b"map/provinces.bmp"));
        assert!(!unused_by_playback(b"interface/goals.gfx"));
    }

    #[test]
    fn open_shared_reuses_live_pack_and_evicts_after_drop() {
        let root = std::env::temp_dir().join(format!(
            "facts-open-shared-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let vanilla_dir = root.join("vanilla");
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let mut vanilla = super::super::fixtures::folder_of("vanilla", &vanilla_dir, &[("common/a.txt", b"hello")]);
        vanilla.role = LayerRole::Vanilla;
        let vanilla_hash = super::super::layer_hash(&vanilla.hashes).unwrap();
        let layers = ResolvedLayers::from_test_layers(vec![vanilla]).unwrap();
        let identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [2; 32],
            exe_size: 1,
            vanilla_hash,
            dlc: Vec::new(),
            mods: Vec::new(),
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: replay_identity::Verification::Unchecked,
        };
        let source = Source { layers: &layers, withheld: BTreeMap::new(), loaded: Default::default() };
        let (bytes, stats) = write(&source, &identity, Err("none".to_owned()), &cache, &|| false, |_| Err("none".to_owned())).unwrap();
        let shared_bytes: Arc<dyn PackSource> = Arc::new(bytes);
        let key = (0x51A2_ED01usize, 0u64, stats.pack_bytes);
        let first = Pack::open_shared(key, Arc::clone(&shared_bytes), 0, stats.pack_bytes).unwrap();
        let second = Pack::open_shared(key, Arc::clone(&shared_bytes), 0, stats.pack_bytes).unwrap();
        assert!(Arc::ptr_eq(&first, &second), "live Pack::open_shared call must reuse the existing Arc<Pack>");
        let weak = Arc::downgrade(&first);
        drop(first);
        drop(second);
        assert!(weak.upgrade().is_none(), "Pack::open_shared must hold only a Weak reference");
        let third = Pack::open_shared(key, shared_bytes, 0, stats.pack_bytes).unwrap();
        assert_eq!(third.layers.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn install_backed_manifest_embeds_zero_game_files_and_resolves_or_refuses_by_name() {
        let root = std::env::temp_dir().join(format!(
            "facts-install-backed-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let game = root.join("game");
        let user = root.join("user");
        let cache = root.join("cache");
        let write_file = |path: PathBuf, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write_file(game.join("hoi4.exe"), "synthetic");
        std::fs::create_dir_all(game.join("dlc")).unwrap();
        write_file(game.join("common/ideas/base.txt"), "ideas = { base = {} }");
        write_file(game.join("common/ideas/only_vanilla.txt"), "ideas = { vanilla = {} }");
        write_file(user.join("settings.txt"), "language=l_english");
        write_file(
            user.join("dlc_load.json"),
            r#"{"enabled_mods":["mod/overhaul.mod"],"disabled_dlcs":[]}"#,
        );
        write_file(
            user.join("mod/overhaul.mod"),
            r#"name="Overhaul" path="overhaul""#,
        );
        write_file(
            user.join("overhaul/common/ideas/base.txt"),
            "ideas = { modded = {} }",
        );

        let gathered = super::super::gather(&super::super::GatherOptions {
            game_dir: game.clone(),
            user_dir: user.clone(),
            cache_dir: cache.clone(),
            dlc_order: None,
        })
        .unwrap();
        let exe_hash: [u8; 32] = Sha256::digest(b"synthetic").into();
        let identity = gathered
            .identity("build".into(), exe_hash, 9, "test".into(), [2; 32])
            .unwrap();
        let source = Source {
            layers: &gathered.layers,
            withheld: BTreeMap::new(),
            loaded: Default::default(),
        };
        let (bytes, stats) = write_manifest_only(
            &source,
            &identity,
            Err("none".to_owned()),
            "awaiting",
        )
        .unwrap();
        assert_eq!(stats.files, 0);
        assert_eq!(stats.chunks, 0);
        assert_eq!(stats.raw_bytes, 0);

        let pack = Arc::new(Pack::open(Arc::new(bytes), 0, stats.pack_bytes).unwrap());
        assert!(pack.is_install_backed());
        assert!(pack.files.is_empty());
        assert!(pack.chunks.is_empty());

        let played = super::super::playback(
            &identity,
            Ok(Arc::clone(&pack)),
            &super::super::ResolveOptions {
                game_dir: game.clone(),
                user_dir: user.clone(),
                cache_dir: cache.clone(),
            },
        )
        .unwrap();
        assert_eq!(
            played.layers.read("common/ideas/base.txt").unwrap(),
            b"ideas = { modded = {} }"
        );
        assert_eq!(
            played.layers.read("common/ideas/only_vanilla.txt").unwrap(),
            b"ideas = { vanilla = {} }"
        );
        assert!(played.changed.is_empty(), "unchanged install reports no mismatch: {:?}", played.changed);
        let original_context = played.layers.context_digest();
        let listed = played.layers.listed_layer_paths(b"common/ideas").unwrap();
        assert_eq!(listed.len(), 2);

        let same_size_edit = "ideas = { edited = {} }";
        assert_eq!(same_size_edit.len(), "ideas = { modded = {} }".len());
        let mod_file = user.join("overhaul/common/ideas/base.txt");
        let previous = std::fs::metadata(&mod_file).unwrap().modified().unwrap();
        write_file(mod_file.clone(), same_size_edit);
        let bumped = previous + std::time::Duration::from_secs(2);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&mod_file)
            .unwrap()
            .set_modified(bumped)
            .unwrap();
        let edited = super::super::playback(
            &identity,
            Ok(Arc::clone(&pack)),
            &super::super::ResolveOptions {
                game_dir: game.clone(),
                user_dir: user.clone(),
                cache_dir: cache.clone(),
            },
        )
        .unwrap();
        assert_ne!(
            edited.layers.context_digest(),
            original_context,
            "same-size edit on install-backed mod must invalidate context_digest"
        );
        assert!(
            edited.changed.iter().any(|c| c.kind == "Mod" && c.id == "overhaul.mod"),
            "changed mod must be reported in changed: {:?}",
            edited.changed
        );
        let mut warnings = Vec::new();
        edited.append_changed_to(&mut warnings);
        assert_eq!(
            warnings.iter().filter(|w| w.contains("overhaul.mod")).count(),
            1,
            "mismatch warning must not be duplicated by append_changed_to: {warnings:?}"
        );
        let mut unproven_identity = identity.clone();
        let mod_roster = replay_identity::Roster { dlc: Vec::new(), mods: vec!["overhaul.mod".into()] };
        unproven_identity.verification = replay_identity::Verification::Partial {
            reason: "order unproven".into(),
            launcher: identity.roster(),
            memory: identity.roster(),
            loaded: replay_identity::Loaded { unproven: mod_roster, ..Default::default() },
        };
        let unproven_played = super::super::playback(
            &unproven_identity,
            Ok(Arc::clone(&pack)),
            &super::super::ResolveOptions {
                game_dir: game.clone(),
                user_dir: user.clone(),
                cache_dir: cache.clone(),
            },
        )
        .unwrap();
        let unproven_idx = unproven_played
            .layers
            .layers
            .iter()
            .position(|l| l.role == LayerRole::Mod)
            .unwrap();
        assert_eq!(
            unproven_played
                .layers
                .read_unproven(unproven_idx, b"common/ideas/base.txt")
                .unwrap(),
            same_size_edit.as_bytes()
        );
        write_file(mod_file, "ideas = { modded = {} }");
        let desc_file = user.join("mod/overhaul.mod");
        let desc_prev = std::fs::metadata(&desc_file).unwrap().modified().unwrap();
        write_file(
            desc_file.clone(),
            r#"name="Overhaul" path="overhaul" replace_path="common/ideas""#,
        );
        std::fs::OpenOptions::new()
            .write(true)
            .open(&desc_file)
            .unwrap()
            .set_modified(desc_prev + std::time::Duration::from_secs(2))
            .unwrap();
        let desc_edited = super::super::playback(
            &identity,
            Ok(Arc::clone(&pack)),
            &super::super::ResolveOptions {
                game_dir: game.clone(),
                user_dir: user.clone(),
                cache_dir: cache.clone(),
            },
        )
        .unwrap();
        assert!(
            desc_edited.changed.iter().any(|c| c.kind == "Mod" && c.id == "overhaul.mod"),
            "descriptor-only replace_path edit must be reported in changed: {:?}",
            desc_edited.changed
        );
        write_file(desc_file, r#"name="Overhaul" path="overhaul""#);
        let scoped = super::super::with_install_dirs(game.clone(), user.clone(), || {
            super::super::playback(
                &identity,
                Ok(Arc::clone(&pack)),
                &super::super::ResolveOptions {
                    game_dir: PathBuf::new(),
                    user_dir: PathBuf::new(),
                    cache_dir: cache.clone(),
                },
            )
            .unwrap()
        });
        assert_eq!(
            scoped.layers.read("common/ideas/base.txt").unwrap(),
            b"ideas = { modded = {} }"
        );

        let missing_mod = super::super::playback(
            &identity,
            Ok(Arc::clone(&pack)),
            &super::super::ResolveOptions {
                game_dir: game.clone(),
                user_dir: root.join("empty-user"),
                cache_dir: cache.clone(),
            },
        )
        .unwrap();
        let err = missing_mod.layers.read("common/ideas/base.txt").unwrap_err().to_string();
        assert!(
            err.contains("overhaul.mod") && err.contains("not installed"),
            "missing mod must refuse by name instead of falling through to vanilla: {err}"
        );
        let list_err = missing_mod
            .layers
            .listed_layer_paths(b"common/ideas")
            .unwrap_err()
            .to_string();
        assert!(
            list_err.contains("overhaul.mod") && list_err.contains("not installed"),
            "listing must refuse missing mod by name: {list_err}"
        );

        let missing_game = super::super::playback(
            &identity,
            Ok(Arc::clone(&pack)),
            &super::super::ResolveOptions {
                game_dir: root.join("missing-game"),
                user_dir: user.clone(),
                cache_dir: cache.clone(),
            },
        )
        .unwrap();
        let game_err = missing_game
            .layers
            .read("common/ideas/only_vanilla.txt")
            .unwrap_err()
            .to_string();
        assert!(
            game_err.contains("not installed"),
            "missing game folder must refuse cleanly: {game_err}"
        );

        let mod_index = gathered
            .layers
            .layers
            .iter()
            .position(|layer| layer.role == LayerRole::Mod)
            .unwrap();
        let mut withheld = BTreeMap::new();
        withheld.insert(mod_index, "changed mid-session".to_owned());
        let withheld_source = Source {
            layers: &gathered.layers,
            withheld,
            loaded: Default::default(),
        };
        let (w_bytes, w_stats) = write_manifest_only(
            &withheld_source,
            &identity,
            Err("none".to_owned()),
            "awaiting",
        )
        .unwrap();
        let w_pack = Arc::new(Pack::open(Arc::new(w_bytes), 0, w_stats.pack_bytes).unwrap());
        let w_played = super::super::playback(
            &identity,
            Ok(w_pack),
            &super::super::ResolveOptions {
                game_dir: game,
                user_dir: user,
                cache_dir: cache,
            },
        )
        .unwrap();
        let w_err = w_played
            .layers
            .read("common/ideas/base.txt")
            .unwrap_err()
            .to_string();
        assert!(
            w_err.contains("withheld") && w_err.contains("changed mid-session"),
            "withheld layer must refuse even when present on disk: {w_err}"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
