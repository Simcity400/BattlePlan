
use sha2::{Digest as _, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{Debug, Write as _},
    fs,
    io::{self, BufRead, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

fn sha256_hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(text, "{byte:02x}").expect("writing to a string cannot fail");
    }
    text
}

const OWNED: &str = ".mod-corpus-owned";
const OWNED_HEADER: &str = "mod-corpus values";
const NONE_COLLECTED: &str = "mod-corpus values: none collected";

pub(super) struct Output {
    root: PathBuf,
    error: Mutex<Option<io::Error>>,
    owned: Mutex<Owned>,
}

struct Owned {
    manifest: fs::File,
    written: BTreeSet<PathBuf>,
    open: BTreeMap<PathBuf, fs::File>,
}

impl Output {
    pub fn prepare(root: &Path) -> io::Result<Arc<Self>> {
        fs::create_dir_all(root)?;
        unlinked(root)?;
        let path = root.join(OWNED);
        unlinked(&path)?;
        if !path.exists()
            && let Some(report) = unowned_reports(root)?.into_iter().next()
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is from an earlier run that this drive cannot confirm; remove it or choose another --out", report.display()),
            ));
        }
        let mut manifest = sole_writer(&path).map_err(|error| match error.kind() {
            io::ErrorKind::WouldBlock => io::Error::new(error.kind(), format!("another mod-corpus run is writing {}", root.display())),
            _ => error,
        })?;
        let mut text = String::new();
        manifest.read_to_string(&mut text)?;
        if text.lines().next() == Some(NONE_COLLECTED)
            && let Some(report) = unowned_reports(root)?.into_iter().next()
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is from an earlier run that this drive cannot confirm; remove it or choose another --out", report.display()),
            ));
        }
        let mut owned: Vec<(PathBuf, fs::File)> = Vec::new();
        for (relative, identity) in owned_files(&path, &text)? {
            if let Some(stack) = relative.parent().filter(|stack| !stack.as_os_str().is_empty())
                && !unlinked(&root.join(stack))?
            {
                continue;
            }
            let report = root.join(&relative);
            match (open_owned(&report)?, identity) {
                (None, _) => {}
                (Some(file), Some(identity)) if file_identity(&file)? == identity => owned.push((relative, file)),
                (Some(_), _) => {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("{} is from an earlier run that this drive cannot confirm; remove it or choose another --out", report.display()),
                    ));
                }
            }
        }
        #[cfg(unix)]
        if !owned.is_empty() {
            let named: Vec<String> = owned.iter().map(|(relative, _)| root.join(relative).display().to_string()).collect();
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} are from an earlier run; mod-corpus does not delete files on this system, so remove them or choose another --out", named.join(", ")),
            ));
        }
        #[cfg(windows)]
        for (relative, file) in owned {
            delete_held(&file, &root.join(relative))?;
        }
        manifest.set_len(0)?;
        manifest.seek(io::SeekFrom::Start(0))?;
        writeln!(manifest, "{OWNED_HEADER}")?;
        Ok(Arc::new(Self {
            root: root.to_owned(),
            error: Mutex::default(),
            owned: Mutex::new(Owned { manifest, written: BTreeSet::new(), open: BTreeMap::new() }),
        }))
    }

    pub fn clear(root: &Path) -> io::Result<()> {
        if root.join(OWNED).is_file() {
            match Self::prepare(root) {
                Ok(output) => drop(output),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        } else if !unlinked(root).unwrap_or(false) {
            return Ok(());
        }
        #[cfg(unix)]
        {
            let mut manifest = sole_writer(&root.join(OWNED))?;
            manifest.set_len(0)?;
            writeln!(manifest, "{NONE_COLLECTED}")?;
            manifest.sync_all()
        }
        #[cfg(windows)]
        {
            let _ = fs::write(root.join(OWNED), format!("{NONE_COLLECTED}\n"));
            Ok(())
        }
    }

    pub fn take_error(&self) -> Option<io::Error> {
        self.error.lock().unwrap().take()
    }

    fn open(&self, path: &Path) -> io::Result<fs::File> {
        let mut owned = self.owned.lock().unwrap();
        if owned.written.contains(path) {
            return owned.open.get(path).ok_or_else(|| io::Error::other(format!("{} was already finished", path.display())))?.try_clone();
        }
        let name = path
            .strip_prefix(&self.root)
            .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            .ok()
            .filter(|name| owned_path(name).is_some())
            .ok_or_else(|| io::Error::other(format!("{} is outside the values mod-corpus writes", path.display())))?;
        if let Some(stack) = path.parent().filter(|stack| *stack != self.root)
            && !unlinked(stack)?
        {
            return Err(io::Error::other(format!("{} is a link; mod-corpus writes only into its own folders", stack.display())));
        }
        let file = fs::OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(path)
            .map_err(|error| match error.kind() {
                io::ErrorKind::AlreadyExists => io::Error::new(
                    error.kind(),
                    format!("{} was not written by mod-corpus; move it or choose another --out", path.display()),
                ),
                _ => error,
            })?;
        let claimed = stable_identity(&file)
            .and_then(|identity| match identity {
                Some(identity) => writeln!(owned.manifest, "{name}\t{identity}"),
                None => writeln!(owned.manifest, "{name}"),
            })
            .and_then(|()| owned.manifest.flush());
        if let Err(error) = claimed {
            drop(file);
            #[cfg(windows)]
            let _ = fs::remove_file(path);
            return Err(error);
        }
        owned.written.insert(path.to_owned());
        owned.open.insert(path.to_owned(), file.try_clone()?);
        Ok(file)
    }

    fn close(&self, stack: &Path) {
        let mut owned = self.owned.lock().unwrap();
        owned.open.retain(|path, _| path.parent() != Some(stack) && path.with_extension("") != stack);
    }
}

#[cfg(windows)]
fn sole_writer(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ: u32 = 0x1;
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(SHARE_READ)
        .open(path)
        .map_err(|error| match error.raw_os_error() {
            Some(32) => io::Error::new(io::ErrorKind::WouldBlock, error),
            _ => error,
        })
}

#[cfg(unix)]
fn sole_writer(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).custom_flags(libc::O_NOFOLLOW).open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(io::ErrorKind::WouldBlock.into()),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.file_type().is_symlink()
}

fn unlinked(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if is_link(&metadata) => Err(io::Error::other(format!(
            "{} is a link; mod-corpus does not follow links out of its output",
            path.display()
        ))),
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn file_identity(file: &fs::File) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    Ok(format!("{:016x}{:032x}", metadata.dev(), u128::from(metadata.ino())))
}

#[cfg(unix)]
fn stable_identity(file: &fs::File) -> io::Result<Option<String>> {
    file_identity(file).map(Some)
}

#[cfg(unix)]
fn open_owned(path: &Path) -> io::Result<Option<fs::File>> {
    use std::os::unix::fs::OpenOptionsExt;
    match fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn file_identity(file: &fs::File) -> io::Result<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx};
    let mut info: FILE_ID_INFO = unsafe { std::mem::zeroed() };
    let size = size_of::<FILE_ID_INFO>() as u32;
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo, (&raw mut info).cast(), size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut identity = format!("{:016x}", info.VolumeSerialNumber);
    for byte in info.FileId.Identifier {
        let _ = write!(identity, "{byte:02x}");
    }
    Ok(identity)
}

fn identity_text(text: &str) -> Option<String> {
    (text.len() == 48 && text.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| text.to_ascii_lowercase())
}

#[cfg(windows)]
fn stable_identity(file: &fs::File) -> io::Result<Option<String>> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationByHandleW;
    const SUPPORTS_OPEN_BY_FILE_ID: u32 = 0x0100_0000;
    let mut flags = 0_u32;
    let read = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut flags,
            std::ptr::null_mut(),
            0,
        )
    };
    if read == 0 || flags & SUPPORTS_OPEN_BY_FILE_ID == 0 {
        return Ok(None);
    }
    file_identity(file).map(Some)
}

#[cfg(windows)]
fn open_owned(path: &Path) -> io::Result<Option<fs::File>> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE};
    match fs::OpenOptions::new()
        .access_mode(DELETE | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn delete_held(file: &fs::File, _path: &Path) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FileDispositionInfo, FileDispositionInfoEx, SetFileInformationByHandle,
    };
    let info = FILE_DISPOSITION_INFO_EX { Flags: 0x1 | 0x2 };
    let size = size_of::<FILE_DISPOSITION_INFO_EX>() as u32;
    if unsafe { SetFileInformationByHandle(file.as_raw_handle(), FileDispositionInfoEx, (&raw const info).cast(), size) } != 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if !matches!(error.raw_os_error(), Some(1 | 50 | 87)) {
        return Err(error);
    }
    let info = FILE_DISPOSITION_INFO { DeleteFile: true as _ };
    let size = size_of::<FILE_DISPOSITION_INFO>() as u32;
    if unsafe { SetFileInformationByHandle(file.as_raw_handle(), FileDispositionInfo, (&raw const info).cast(), size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn owned_files(manifest: &Path, text: &str) -> io::Result<Vec<(PathBuf, Option<String>)>> {
    let mut lines = text.lines();
    if !text.is_empty() && !matches!(lines.next(), Some(OWNED_HEADER | NONE_COLLECTED)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} was not written by mod-corpus; choose another --out", manifest.display()),
        ));
    }
    lines
        .map(|line| {
            let (name, identity) = line.split_once('\t').map_or((line, None), |(name, identity)| (name, Some(identity)));
            let identity = identity.map(identity_text);
            owned_path(name)
                .filter(|_| identity != Some(None))
                .map(|file| (file, identity.flatten()))
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("{} names {line:?}, which mod-corpus never writes", manifest.display()),
                    )
                })
        })
        .collect()
}

fn listed(root: &Path) -> io::Result<Option<Vec<PathBuf>>> {
    let manifest = root.join(OWNED);
    match fs::read_to_string(&manifest) {
        Ok(text) => owned_files(&manifest, &text).map(|files| Some(files.into_iter().map(|(file, _)| file).filter(|file| root.join(file).is_file()).collect())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn unowned_reports(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_dir() {
            for file in fs::read_dir(entry.path())? {
                let file = file?;
                if owned_path(&format!("{name}/{}", file.file_name().to_string_lossy())).is_some() {
                    found.push(file.path());
                }
            }
        } else if owned_path(&name).is_some() {
            found.push(entry.path());
        }
    }
    found.sort();
    Ok(found)
}

fn owned_path(line: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = line.split('/').collect();
    let safe = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && !part.contains(['\\', ':', '\0'])
    };
    let shaped = match parts.as_slice() {
        [file] => file.ends_with(".sha256"),
        [_, file] => file.ends_with(".txt"),
        _ => false,
    };
    (shaped && parts.iter().all(|part| safe(part))).then(|| parts.iter().collect())
}

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Digest,
    Text,
}

#[derive(Default)]
struct Fingerprint {
    hash: Sha256,
    bytes: u64,
}

impl Write for Fingerprint {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.hash.update(bytes);
        self.bytes += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Writer {
    dir: PathBuf,
    scratch: Vec<String>,
    output: Arc<Output>,
    mode: Mode,
    digests: Arc<Mutex<BTreeMap<String, Fingerprint>>>,
}

impl Writer {
    pub fn new(output: &Arc<Output>, stack: &str, mode: Mode) -> Self {
        let dir = output.root.join(stack);
        if matches!(mode, Mode::Text)
            && let Err(why) = fs::create_dir_all(&dir)
        {
            output.error.lock().unwrap().get_or_insert(why);
        }
        let scratch = output
            .root
            .parent()
            .unwrap()
            .join("scratch")
            .join(stack);
        let mut prefixes = vec![scratch.to_string_lossy().into_owned()];
        if let Ok(absolute) = fs::canonicalize(&scratch) {
            let absolute = absolute.to_string_lossy();
            prefixes.push(absolute.into_owned());
        }
        let mut scratch: Vec<_> = prefixes
            .into_iter()
            .flat_map(|prefix| {
                let windows = prefix.replace('/', "\\");
                let short = windows.strip_prefix("\\\\?\\").unwrap_or(&windows);
                [
                    windows.replace('\\', "\\\\"),
                    short.replace('\\', "\\\\"),
                    short.replace('\\', "/"),
                    prefix.replace('\\', "\\\\"),
                ]
            })
            .collect();
        scratch.sort_by_key(|prefix| std::cmp::Reverse(prefix.len()));
        scratch.dedup();
        Self {
            dir,
            scratch,
            output: Arc::clone(output),
            mode,
            digests: Arc::default(),
        }
    }

    pub fn write(&self, reader: &str, value: &impl Debug) {
        let result = (|| match self.mode {
            Mode::Text => {
                let file = self.output.open(&self.dir.join(format!("{reader}.txt")))?;
                self.write_to(io::BufWriter::new(file), value)
            }
            Mode::Digest => {
                let mut digests = self.digests.lock().unwrap();
                self.write_to(digests.entry(reader.into()).or_default(), value)
            }
        })();
        self.record(result);
    }

    fn write_to(&self, output: impl Write, value: &impl Debug) -> io::Result<()> {
        let mut text = Normalized::new(output, &self.scratch);
        writeln!(text, "{value:?}").map_err(|_| {
            text.error
                .take()
                .unwrap_or_else(|| io::Error::other("reader Debug failed"))
        })?;
        text.finish()
    }

    pub fn finish(&self) {
        if matches!(self.mode, Mode::Text) {
            self.output.close(&self.dir);
            return;
        }
        let result = (|| {
            let path = self.dir.parent().unwrap().join(format!(
                "{}.sha256",
                self.dir.file_name().unwrap().to_string_lossy()
            ));
            let mut file = io::BufWriter::new(self.output.open(&path)?);
            for (reader, digest) in self.digests.lock().unwrap().iter() {
                writeln!(
                    file,
                    "{reader} {} {}",
                    sha256_hex(&digest.hash.clone().finalize()),
                    digest.bytes
                )?;
            }
            file.flush()
        })();
        self.output.close(&self.dir);
        self.record(result);
    }

    fn record(&self, result: io::Result<()>) {
        if let Err(error) = result {
            self.output.error.lock().unwrap().get_or_insert(error);
        }
    }
}

struct Normalized<'a, W> {
    output: W,
    prefixes: &'a [String],
    pending: String,
    error: Option<io::Error>,
}

impl<'a, W: Write> Normalized<'a, W> {
    fn new(output: W, prefixes: &'a [String]) -> Self {
        Self {
            output,
            prefixes,
            pending: String::new(),
            error: None,
        }
    }

    fn drain(&mut self, final_chunk: bool) -> io::Result<()> {
        let keep = self
            .prefixes
            .iter()
            .map(String::len)
            .max()
            .unwrap_or(0)
            .saturating_sub(1);
        let mut end = if final_chunk {
            self.pending.len()
        } else {
            self.pending.len().saturating_sub(keep)
        };
        while !self.pending.is_char_boundary(end) {
            end -= 1;
        }
        let mut at = 0;
        while at < end {
            let next = self
                .prefixes
                .iter()
                .filter_map(|prefix| self.pending[at..].find(prefix).map(|i| (at + i, prefix)))
                .min_by_key(|(i, prefix)| (*i, std::cmp::Reverse(prefix.len())));
            let Some((i, prefix)) = next.filter(|(i, _)| *i < end) else {
                break;
            };
            self.output.write_all(&self.pending.as_bytes()[at..i])?;
            self.output.write_all(b"<stack-user>")?;
            at = i + prefix.len();
        }
        if at < end {
            self.output.write_all(&self.pending.as_bytes()[at..end])?;
            at = end;
        }
        self.pending.drain(..at);
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        self.drain(true)?;
        self.output.flush()
    }
}

impl<W: Write> std::fmt::Write for Normalized<'_, W> {
    fn write_str(&mut self, mut text: &str) -> std::fmt::Result {
        while !text.is_empty() {
            let mut end = text.len().min(65536);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            self.pending.push_str(&text[..end]);
            text = &text[end..];
            if self.pending.len() >= 65536 {
                self.drain(false).map_err(|error| {
                    self.error = Some(error);
                    std::fmt::Error
                })?;
            }
        }
        Ok(())
    }
}

fn changed(base: &Path, head: &Path) -> io::Result<Option<(usize, String, String)>> {
    let mut a = io::BufReader::with_capacity(1 << 20, fs::File::open(base)?);
    let mut b = io::BufReader::with_capacity(1 << 20, fs::File::open(head)?);
    let (mut at, mut line, mut start) = (0u64, 1, 0);
    loop {
        let (left, right) = (a.fill_buf()?, b.fill_buf()?);
        if left.is_empty() && right.is_empty() {
            return Ok(None);
        }
        let n = left.len().min(right.len());
        let same = if left[..n] == right[..n] {
            n
        } else {
            left[..n]
                .iter()
                .zip(right)
                .position(|(a, b)| a != b)
                .unwrap()
        };
        line += left[..same].iter().filter(|&&byte| byte == b'\n').count();
        if let Some(i) = left[..same].iter().rposition(|&byte| byte == b'\n') {
            start = at + i as u64 + 1;
        }
        at += same as u64;
        if same < n || n == 0 {
            break;
        }
        a.consume(same);
        b.consume(same);
    }
    let excerpt = |path: &Path| -> io::Result<String> {
        let mut file = fs::File::open(path)?;
        let eof = at == file.metadata()?.len();
        file.seek(io::SeekFrom::Start(start.max(at.saturating_sub(80))))?;
        let mut bytes = Vec::new();
        file.take(240).read_to_end(&mut bytes)?;
        if let Some(i) = bytes.iter().position(|&byte| byte == b'\n') {
            bytes.truncate(i + 1);
        }
        Ok(format!(
            "{:?}{}",
            String::from_utf8_lossy(&bytes),
            if eof { " <end of file>" } else { "" }
        ))
    };
    Ok(Some((line, excerpt(base)?, excerpt(head)?)))
}

fn files(dir: &Path) -> io::Result<BTreeSet<PathBuf>> {
    let mut files = BTreeSet::new();
    if let Some(listed) = listed(dir)? {
        return Ok(listed.into_iter().collect());
    }
    for stack in fs::read_dir(dir)? {
        let stack = stack?;
        if stack.file_type()?.is_dir() {
            for file in fs::read_dir(stack.path())? {
                let file = file?;
                files.insert(PathBuf::from(stack.file_name()).join(file.file_name()));
            }
        } else {
            files.insert(PathBuf::from(stack.file_name()));
        }
    }
    Ok(files)
}

fn manifest(path: &Path) -> io::Result<BTreeMap<String, String>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error),
    };
    let mut entries = BTreeMap::new();
    for line in text.lines() {
        let Some((reader, digest)) = line.split_once(' ') else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid value manifest",
            ));
        };
        if entries.insert(reader.into(), digest.into()).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "duplicate value reader",
            ));
        }
    }
    Ok(entries)
}

pub(super) fn diff(base: &Path, head: &Path) -> io::Result<String> {
    let (base, head) = (base.join("values"), head.join("values"));
    if !base.is_dir() || !head.is_dir() {
        return Ok(String::new());
    }
    if [&base, &head].into_iter().any(|side| fs::read_to_string(side.join(OWNED)).is_ok_and(|text| text.lines().next() == Some(NONE_COLLECTED))) {
        return Ok(String::new());
    }
    let (before, after) = (files(&base)?, files(&head)?);
    let mut out = String::new();
    for file in before.union(&after) {
        if file.extension().is_some_and(|ext| ext == "sha256") {
            let held = |side: &Path, files: &BTreeSet<PathBuf>| if files.contains(file) { manifest(&side.join(file)) } else { Ok(BTreeMap::new()) };
            let (a, b) = (held(&base, &before)?, held(&head, &after)?);
            for reader in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
                let name = format!("{}/{reader}", file.file_stem().unwrap().to_string_lossy());
                match (a.get(reader), b.get(reader)) {
                    (Some(a), Some(b)) if a != b => {
                        let _ =
                            writeln!(out, "- value {name}: differs\n  - base: {a}\n  - head: {b}");
                    }
                    (None, Some(_)) => {
                        let _ = writeln!(out, "- value {name}: only in head");
                    }
                    (Some(_), None) => {
                        let _ = writeln!(out, "- value {name}: only in base");
                    }
                    _ => {}
                }
            }
            continue;
        }
        let name = file.to_string_lossy().replace('\\', "/");
        if !before.contains(file) || !after.contains(file) {
            let _ = writeln!(
                out,
                "- value {name}: only in {}",
                if before.contains(file) {
                    "base"
                } else {
                    "head"
                }
            );
            continue;
        }
        let Some((line, a, b)) = changed(&base.join(file), &head.join(file))? else {
            continue;
        };
        let _ = writeln!(
            out,
            "- value {name}: differs at line {}\n  - base: {}\n  - head: {}",
            line, a, b
        );
    }
    if out.is_empty() {
        out.push_str("values identical\n");
    }
    Ok(out)
}
