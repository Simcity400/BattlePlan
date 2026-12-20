use super::*;
use super::writer::{LEVEL, layer_identity_hash, prefix};
use crate::content::{ResolveOptions, ResolvedLayers, replaced_by};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const HELD_BYTES: usize = 16 * CHUNK_BYTES;

fn unused_by_playback(path: &[u8]) -> bool {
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
            .filter(|(path, _)| crate::content::fact_class(path) && !is_art(path) && !unused_by_playback(path))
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
    let content = crate::content::playback(identity, Ok(Arc::new(pack)), &options).map_err(|error| format!("the pack being written cannot be mounted: {error}"))?;
    engine_executable::executable_tables::scope(Some(tables), || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| gather(&content.layers))).unwrap_or_else(|panic| {
            let text = panic.downcast_ref::<&str>().map(|text| (*text).to_owned()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_default();
            Err(format!("the sub-unit needs' reader stopped: {text}"))
        })
    })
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
