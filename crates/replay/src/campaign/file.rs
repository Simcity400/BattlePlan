use replay_columnar::leaf::Writer as Bytes;
use replay_columnar::{envelope, leaf::Reader};
use replay_data::{BranchId, Hour};
use replay_recording::records::Records;
use recording_format::{ReadAt, RecordingFile, Revision, RunId};
use recording_writer::records;
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

pub use playback_reader::SESSION_FACTS;

pub const SESSION_FACTS_FORMAT: u32 = 1;

const RESUME_FORMAT: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub segment: u32,
    pub read: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunEntry {
    pub run: RunId,
    pub branch: BranchId,
    pub epoch: u8,
    pub first_hour: Hour,
}

pub fn read_records(file: &RecordingFile) -> io::Result<(Records, Vec<RunEntry>)> {
    let mut held = Records::default();
    let mut runs = Vec::new();
    for chunk in records::read(file)? {
        let mut reader = Reader::new(&chunk);
        let length = reader.count()?;
        held.decode_into(reader.raw(length)?)?;
        let count = reader.count()?;
        if count > chunk.len() {
            return Err(invalid("The recording's records count more runs than they hold"));
        }
        for _ in 0..count {
            runs.push(RunEntry {
                run: RunId(reader.varint_u32()?),
                branch: reader.varint()?,
                epoch: reader.u8()?,
                first_hour: reader.varint_u32()? as i32,
            });
        }
        reader.finish()?;
    }
    Ok((held, runs))
}

pub fn reading(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE};
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE);
    }
    options.open(path)
}

#[cfg(windows)]
pub fn reading_same(file: &File) -> io::Result<File> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{FILE_GENERIC_READ, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, ReOpenFile};
    // SAFETY: the handle is open for this call; `ReOpenFile` makes an independent file object on the very same file.
    let opened = unsafe { ReOpenFile(file.as_raw_handle(), FILE_GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, 0) };
    if opened.is_null() || opened == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a handle this call just opened, which nothing else owns.
    Ok(unsafe { File::from_raw_handle(opened) })
}

#[cfg(unix)]
pub fn reading_same(file: &File) -> io::Result<File> {
    use std::os::fd::AsRawFd;
    File::open(format!("/dev/fd/{}", file.as_raw_fd()))
}

pub fn reading_again(file: &File) -> io::Result<File> {
    reading_same(file).or_else(|_| file.try_clone())
}

pub fn open_same(file: &File) -> io::Result<RecordingFile> {
    Ok(RecordingFile::open(open_pooled(reading_again(file)?)?)?)
}

pub fn place_of(file: &File, known: &Path) -> Option<PathBuf> {
    let own = same_file::Handle::from_file(file.try_clone().ok()?).ok()?;
    let deleted = |path: &Path| path.iter().any(|part| part.eq_ignore_ascii_case("$Recycle.Bin"));
    path_of(file).into_iter().chain([known.to_owned()]).find(|path| !deleted(path) && same_file::Handle::from_path(path).is_ok_and(|there| there == own))
}

#[cfg(windows)]
fn path_of(file: &File) -> io::Result<PathBuf> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let mut name = vec![0u16; 1024];
    loop {
        // SAFETY: the handle is open for this call, and the length passed is the buffer's own.
        let length = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), name.as_mut_ptr(), name.len() as u32, 0) } as usize;
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        if length < name.len() {
            return Ok(std::ffi::OsString::from_wide(&name[..length]).into());
        }
        name.resize(length + 1, 0);
    }
}

#[cfg(unix)]
fn path_of(file: &File) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

pub(super) struct PooledFile {
    handles: Vec<File>,
}

impl PooledFile {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        Self::from_file(reading(path)?)
    }

    pub(super) fn from_file(file: File) -> io::Result<Self> {
        #[cfg(windows)]
        {
            let count = std::thread::available_parallelism().map_or(8, |n| n.get().clamp(4, 16));
            let mut handles = Vec::with_capacity(count);
            handles.push(file);
            for _ in 1..count {
                match reading_same(&handles[0]) {
                    Ok(own) => handles.push(own),
                    Err(_) => break,
                }
            }
            Ok(Self { handles })
        }
        #[cfg(not(windows))]
        {
            Ok(Self { handles: vec![file] })
        }
    }

    #[inline]
    fn slot(&self) -> &File {
        if self.handles.len() <= 1 {
            return &self.handles[0];
        }
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT_SLOT: AtomicUsize = AtomicUsize::new(0);
        thread_local! {
            static THREAD_SLOT: usize = NEXT_SLOT.fetch_add(1, Ordering::Relaxed);
        }
        let idx = THREAD_SLOT.with(|&slot| slot) % self.handles.len();
        &self.handles[idx]
    }
}

impl ReadAt for PooledFile {
    fn len(&self) -> io::Result<u64> {
        <File as ReadAt>::len(&self.handles[0])
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        <File as ReadAt>::read_at(self.slot(), at, out)
    }
}

pub fn put_blob(out: &mut Bytes, bytes: &[u8]) -> io::Result<()> {
    out.varint(bytes.len() as u64)?;
    out.raw(bytes)
}

pub fn blob(reader: &mut Reader<'_>) -> io::Result<Vec<u8>> {
    let length = reader.count()?;
    Ok(reader.raw(length)?.to_vec())
}

pub enum Saved {
    No,
    This,
    Earlier(Revision),
}

pub struct ResumeState {
    pub source: Vec<u8>,
    pub capture: u32,
    pub at: Position,
    pub saved: Saved,
    pub identity: Vec<u8>,
    pub campaign: Vec<u8>,
    pub records: Vec<u8>,
    pub run: Option<RunEntry>,
    pub adapter: Vec<u8>,
    pub writers: Vec<u8>,
}

impl ResumeState {
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let mut out = Bytes::new();
        out.varint(u64::from(RESUME_FORMAT))?;
        put_blob(&mut out, &self.source)?;
        out.varint(u64::from(self.capture))?;
        out.varint(u64::from(self.at.segment))?;
        out.varint(self.at.read)?;
        match self.saved {
            Saved::No => out.u8(0)?,
            Saved::This => out.u8(1)?,
            Saved::Earlier(saved) => {
                out.u8(2)?;
                out.varint(saved.number)?;
                out.varint(saved.length)?;
                out.raw(&saved.root)?;
            }
        }
        put_blob(&mut out, &self.identity)?;
        put_blob(&mut out, &self.campaign)?;
        put_blob(&mut out, &self.records)?;
        match &self.run {
            None => out.u8(0)?,
            Some(run) => {
                out.u8(1)?;
                out.varint(u64::from(run.run.0))?;
                out.varint(run.branch)?;
                out.u8(run.epoch)?;
                out.varint(u64::from(run.first_hour as u32))?;
            }
        }
        put_blob(&mut out, &self.adapter)?;
        put_blob(&mut out, &self.writers)?;
        Ok(out.into_bytes())
    }

    pub fn decode(raw: &[u8]) -> io::Result<ResumeState> {
        let mut reader = Reader::new(raw);
        let format = reader.varint_u32()?;
        if format != RESUME_FORMAT {
            return Err(invalid(format!("The recording's resume entry is of format {format}; this build takes up format {RESUME_FORMAT}")));
        }
        let source = blob(&mut reader)?;
        let capture = reader.varint_u32()?;
        let at = Position { segment: reader.varint_u32()?, read: reader.varint()? };
        let saved = match reader.u8()? {
            0 => Saved::No,
            1 => Saved::This,
            _ => Saved::Earlier(Revision { number: reader.varint()?, length: reader.varint()?, root: reader.raw(16)?.try_into().expect("sixteen bytes") }),
        };
        let identity = blob(&mut reader)?;
        let campaign = blob(&mut reader)?;
        let records = blob(&mut reader)?;
        let run = match reader.u8()? {
            0 => None,
            _ => Some(RunEntry { run: RunId(reader.varint_u32()?), branch: reader.varint()?, epoch: reader.u8()?, first_hour: reader.varint_u32()? as i32 }),
        };
        let adapter = blob(&mut reader)?;
        let writers = blob(&mut reader)?;
        reader.finish()?;
        Ok(ResumeState { source, capture, at, saved, identity, campaign, records, run, adapter, writers })
    }

    pub fn campaign_named(&self) -> io::Result<Option<Vec<u8>>> {
        if !self.campaign.is_empty() {
            return Ok(Some(self.campaign.clone()));
        }
        if self.identity.is_empty() {
            return Ok(None);
        }
        Ok(Some(envelope::Identity::read_capture(&self.identity)?.campaign))
    }

    pub fn outside(campaign: &[u8]) -> ResumeState {
        ResumeState {
            source: Vec::new(),
            capture: 0,
            at: Position::default(),
            saved: Saved::No,
            identity: Vec::new(),
            campaign: campaign.to_vec(),
            records: Vec::new(),
            run: None,
            adapter: Vec::new(),
            writers: Vec::new(),
        }
    }
}

pub fn saved_revision(file: &RecordingFile) -> io::Result<Option<Revision>> {
    let Some(caller) = recording_writer::caller_state(file)? else { return Ok(None) };
    Ok(match ResumeState::decode(&caller)?.saved {
        Saved::No => None,
        Saved::This => Some(file.revision()),
        Saved::Earlier(revision) => Some(revision),
    })
}

pub fn open_for_writing(options: &fs::OpenOptions, path: &Path) -> io::Result<File> {
    let busy = || io::Error::new(io::ErrorKind::ResourceBusy, format!("{}: another writer has this recording open", path.display()));
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::{Foundation::ERROR_SHARING_VIOLATION, Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ}};
        let mut options = options.clone();
        match options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE).open(path) {
            Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => return Err(busy()),
            opened => opened?,
        }
    };
    #[cfg(not(windows))]
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(busy()),
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
        let held = file.metadata()?;
        let named = fs::metadata(path)?;
        if (held.dev(), held.ino()) != (named.dev(), named.ino()) {
            return Err(busy());
        }
    }
    Ok(file)
}

pub fn holds_no_revision(path: &Path) -> bool {
    reading(path).is_ok_and(|file| matches!(RecordingFile::open(Arc::new(file)), Err(recording_format::Refused::NoRevision)))
}

pub(crate) fn open_pooled(file: File) -> io::Result<Arc<dyn ReadAt + Send + Sync>> {
    Ok(Arc::new(PooledFile::from_file(file)?))
}

pub fn open_reading(path: &Path) -> io::Result<RecordingFile> {
    let read = open_pooled(reading(path)?)?;
    Ok(RecordingFile::open(read)?)
}

struct Prefix {
    file: File,
    length: u64,
}

impl ReadAt for Prefix {
    fn len(&self) -> io::Result<u64> {
        Ok(self.length)
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        if offset.checked_add(buffer.len() as u64).is_none_or(|end| end > self.length) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "a read past the revision asked"));
        }
        <File as ReadAt>::read_at(&self.file, offset, buffer)
    }
}

pub(crate) fn holds_revision(path: &Path, revision: Revision) -> io::Result<bool> {
    Ok(prefix(reading(path)?, revision)?.is_some())
}

pub fn prefix(file: File, revision: Revision) -> io::Result<Option<RecordingFile>> {
    if file.metadata()?.len() < revision.length {
        return Ok(None);
    }
    let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(Prefix { file, length: revision.length });
    let held = RecordingFile::open(read)?;
    Ok((held.revision() == revision).then_some(held))
}

pub struct Newest {
    pub revision: Revision,
    pub saved: Option<Revision>,
    pub identity: Option<Revision>,
    pub campaign: Option<Vec<u8>>,
    pub damaged_roots: usize,
}

fn open_once(file: File) -> io::Result<RecordingFile> {
    Ok(RecordingFile::open(Arc::new(file))?)
}

pub fn newest(path: &Path) -> io::Result<Newest> {
    newest_in(&open_once(reading(path)?)?)
}

pub fn newest_of(file: &File) -> io::Result<Newest> {
    newest_in(&open_once(reading_again(file)?)?)
}

pub fn require_intact(recording: &RecordingFile) -> Result<(), recording_format::Refused> {
    if recording.damaged_roots() > 0 {
        return Err(recording_format::Refused::Damaged { what: "the latest revision", detail: "failed its integrity check. Start a new file to continue recording.".into() });
    }
    Ok(())
}

pub fn intact_newest(path: &Path) -> io::Result<Newest> {
    let recording = open_once(reading(path)?)?;
    require_intact(&recording)?;
    newest_in(&recording)
}

pub(super) fn newest_in(recording: &RecordingFile) -> io::Result<Newest> {
    let (saved, campaign) = match recording_writer::caller_state(recording)? {
        Some(caller) => {
            let state = ResumeState::decode(&caller)?;
            let saved = match state.saved {
                Saved::No => None,
                Saved::This => Some(recording.revision()),
                Saved::Earlier(revision) => Some(revision),
            };
            (saved, state.campaign_named()?)
        }
        None => (None, None),
    };
    Ok(Newest { revision: recording.revision(), saved, identity: saved.map(|saved| recording.identity_of(saved)), campaign, damaged_roots: recording.damaged_roots() })
}
