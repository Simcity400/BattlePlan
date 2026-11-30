use crate::{
    CacheKey, Error, Span,
    format::{Commit, FIXED_HEADER, Header, Kind, SLOT_LEN, SLOT_OFFSETS},
    image::Image,
    sys::{self, Lock},
    view::View,
};
use std::{
    fs::{self, File, OpenOptions},
    hash::{BuildHasher, RandomState},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) fn creation_value() -> u64 {
    RandomState::new().hash_one((std::process::id(), std::time::SystemTime::now()))
}

fn temp_name(path: &Path) -> Result<PathBuf, Error> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().and_then(|name| name.to_str()).ok_or(Error::Mismatch("timeline path"))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(path.with_file_name(format!("{name}.{}-{stamp:x}-{count}.tmp", std::process::id())))
}

pub(crate) fn create<T>(path: &Path, build: impl FnOnce(&Path, File) -> Result<T, Error>) -> Result<T, Error> {
    let path = &std::path::absolute(path)?;
    let mut build = Some(build);
    for _ in 0..4 {
        let temp = temp_name(path)?;
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(&temp)?;
        #[cfg(test)]
        sys::pause(&temp);
        let file = match claim(&temp, file) {
            Ok(Some(file)) => file,
            Ok(None) | Err(Error::WriterBusy | Error::InUse) => continue,
            Err(error) => {
                let _ = fs::remove_file(&temp);
                return Err(error);
            }
        };
        let build = build.take().expect("a file is built once");
        let result = build(path, file).and_then(|built| {
            match fs::hard_link(&temp, path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(Error::Exists),
                Err(error) => return Err(error.into()),
            }
            match fs::remove_file(&temp) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
            sys::sync_directory(path)?;
            Ok(built)
        });
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        return result;
    }
    Err(Error::InUse)
}

pub(crate) fn claim(path: &Path, file: File) -> Result<Option<File>, Error> {
    if !sys::try_lock(&file, Lock::Writer, true)? {
        return Err(Error::WriterBusy);
    }
    Ok(sys::named(path, &file)?.then_some(file))
}

pub(crate) fn claim_existing(path: &Path) -> Result<(PathBuf, File), (Error, Option<File>)> {
    let path = std::path::absolute(path).map_err(|error| (error.into(), None))?;
    for _ in 0..4 {
        let file = OpenOptions::new().read(true).write(true).open(&path).map_err(|error| (error.into(), None))?;
        if let Some(file) = claim(&path, file).map_err(|error| (error, None))? {
            return Ok((path, file));
        }
    }
    Err((Error::InUse, None))
}

pub(crate) fn resumable(file: &File, key: &CacheKey, kind: Kind) -> Result<(Header, Commit), Error> {
    let header = read_header(file)?;
    if header.key != key.canonical() {
        return Err(Error::ForeignKey);
    }
    if header.kind != kind {
        return Err(Error::Mismatch("timeline kind"));
    }
    let mut slots = [0u8; 2 * SLOT_LEN];
    sys::read_exact_at(file, &mut slots, SLOT_OFFSETS[0] as u64)?;
    let newest = match [0, SLOT_LEN].map(|at| Commit::decode(slots[at..at + SLOT_LEN].try_into().expect("a slot is SLOT_LEN bytes"), header.creation)) {
        [Some(even), Some(odd)] if even.seq % 2 == 0 && even.seq.abs_diff(odd.seq) == 1 => {
            if even.seq > odd.seq { even } else { odd }
        }
        _ => return Err(Error::Corrupt("the commit slots are not two consecutive commits in their own slots")),
    };
    if !newest.fits(&header, file.metadata()?.len()) {
        return Err(Error::Corrupt("the newest commit does not fit the file"));
    }
    Ok((header, newest))
}

pub(crate) fn cut_tail(file: &File, end: u64) -> io::Result<()> {
    if file.metadata()?.len() > end {
        let _ = file.set_len(end);
    }
    Ok(())
}

pub(crate) fn read_header(file: &File) -> Result<Header, Error> {
    let read = |offset: u64, len: usize| {
        let mut bytes = vec![0; len];
        sys::read_exact_at(file, &mut bytes, offset).map(|()| bytes)
    };
    let fixed = match read(0, FIXED_HEADER) {
        Ok(fixed) => fixed,
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Err(Error::Mismatch("not a timeline file")),
        Err(error) => return Err(error.into()),
    };
    Header::decode(&fixed, |offset, len| match read(offset, len) {
        Ok(key) => Ok(Some(key)),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(error) => Err(error.into()),
    })
}

pub(crate) fn read_slots(file: &File, header: &Header) -> Result<Vec<Commit>, Error> {
    let mut bytes = [0u8; 2 * SLOT_LEN];
    sys::read_exact_at(file, &mut bytes, SLOT_OFFSETS[0] as u64)?;
    Ok(SLOT_OFFSETS
        .into_iter()
        .zip(bytes.chunks_exact(SLOT_LEN))
        .filter_map(|(at, slot)| {
            Commit::decode(slot.try_into().expect("a slot is SLOT_LEN bytes"), header.creation).filter(|commit| commit.slot() == at)
        })
        .collect())
}

pub(crate) fn latest_commit(file: &File, header: &Header, current: Option<Commit>) -> Result<Option<Commit>, Error> {
    for _ in 0..4 {
        let newer: Vec<Commit> =
            read_slots(file, header)?.into_iter().filter(|commit| current.is_none_or(|current| commit.seq > current.seq)).collect();
        if !newer.is_empty() {
            let len = file.metadata()?.len();
            if let Some(found) = newer.iter().filter(|commit| commit.fits(header, len)).max_by_key(|commit| commit.seq) {
                return Ok(Some(*found));
            }
            break;
        }
        if current.is_some() {
            break;
        }
    }
    Ok(current)
}

pub(crate) enum Source {
    Following,
    Settled(Image),
}

pub(crate) struct Timeline {
    pub(crate) file: File,
    pub(crate) header: Header,
    pub(crate) commit: Commit,
    pub(crate) source: Source,
}

impl Timeline {
    pub(crate) fn open(path: &Path, key: &CacheKey, span: Span) -> Result<Self, Error> {
        for _ in 0..4 {
            let file = File::open(path)?;
            #[cfg(test)]
            sys::pause(path);
            if !sys::try_lock(&file, Lock::Presence, false)? {
                return Err(Error::InUse);
            }
            if sys::named(path, &file)? {
                return Self::open_held(file, key, span);
            }
        }
        Err(Error::InUse)
    }

    fn open_held(file: File, key: &CacheKey, span: Span) -> Result<Self, Error> {
        let header = read_header(&file)?;
        if header.key != key.canonical() {
            return Err(Error::ForeignKey);
        }
        if header.span != span {
            return Err(Error::Mismatch("branch span"));
        }
        let commit = latest_commit(&file, &header, None)?.ok_or(Error::Corrupt("no valid commit"))?;
        let mut timeline = Self { file, header, commit, source: Source::Following };
        timeline.settle()?;
        timeline.view().initial()?;
        Ok(timeline)
    }

    pub(crate) fn of(self, kind: Kind) -> Result<Self, Error> {
        if self.header.kind == kind { Ok(self) } else { Err(Error::Mismatch("timeline kind")) }
    }

    pub(crate) fn refresh(&mut self) -> Result<(), Error> {
        if matches!(self.source, Source::Settled(_)) {
            return Ok(());
        }
        self.commit = latest_commit(&self.file, &self.header, Some(self.commit))?.unwrap_or(self.commit);
        self.settle()
    }

    fn settle(&mut self) -> Result<(), Error> {
        if self.commit.fine_frontier == self.header.span.last() {
            self.source = Source::Settled(Image::map(&self.file, self.header.directory, self.commit.data_end)?);
        }
        Ok(())
    }

    pub(crate) fn view(&self) -> View<'_> {
        let image = match &self.source {
            Source::Settled(image) => Some(image),
            Source::Following => None,
        };
        View { file: &self.file, image, header: &self.header, commit: &self.commit }
    }
}
