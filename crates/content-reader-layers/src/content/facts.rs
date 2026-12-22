
use std::{
    cell::RefCell,
    collections::HashMap,
    io,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

use replay_identity::Identity;
use sha2::{Digest, Sha256};

use super::{
    LayerPath, LayerRole, LayerSource, ResolvedLayer, below,
    display, invalid, physfs_zip, record_digest,
};

#[cfg(feature = "recording")]
mod writer;
#[cfg(feature = "recording")]
pub use writer::{Source, WriteStats, write_manifest_only, write_manifest_only_to};

#[cfg(feature = "test-support")]
mod carried;
#[cfg(feature = "test-support")]
pub use carried::{write, write_to};

pub const EQUIPMENT_VERSION: u32 = 1;

const MAGIC: &[u8; 4] = b"H4FP";
const VERSION: u16 = 1;
const ART_POLICY: u32 = 1;
pub const INSTALL_BACKED_POLICY: u32 = 2;
const CHUNK_BYTES: usize = 2 << 20;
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
        out.reserve_exact(raw_len);
        decompressor.decompress_append(compressed, out)?;
        Ok(())
    })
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
    fn recording(&self) -> Option<&std::path::Path> {
        None
    }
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

    pub fn recording(&self) -> Option<&std::path::Path> {
        self.source.recording()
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

pub(super) fn read_layer_file(layer: &ResolvedLayer, path: &[u8]) -> io::Result<Vec<u8>> {
    match &layer.source {
        LayerSource::Folder(root) => {
            let mut file = super::opened_file(root, super::folder_text(path)?)?;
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
