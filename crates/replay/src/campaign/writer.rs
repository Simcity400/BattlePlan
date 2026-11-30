
use super::Revision;
use replay_recording::records::Records;
#[cfg(any(test, feature = "recording"))]
use replay_journal::columnar_file::FileWriter;
#[cfg(any(test, feature = "recording"))]
use replay_settings::compression::Settings;
#[cfg(any(test, feature = "recording"))]
use replay_recording::schema::schema as tables;
#[cfg(any(test, feature = "recording"))]
use replay_data::identity::IdentityCodec;
use replay_recording::columnar_frames::Recording;
use replay_data::format::FormatVersion;
use replay_columnar::{
    container::{ContainerWriter, Root, SectionKey, Tags, schema},
    envelope::{self, Kind},
};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

#[derive(Default)]
pub struct Addition<'a> {
    pub records: Option<&'a Records>,
    pub facts: Option<&'a [u8]>,
}

pub fn revise(path: &Path, recording: &Recording, addition: &Addition<'_>, saved: bool, level: i32) -> io::Result<Revision> {
    revise_under(&replay_settings::exit::EXIT, path, recording, addition, saved, level)
}

pub(crate) fn revise_under(exit: &replay_settings::exit::Exit, path: &Path, recording: &Recording, addition: &Addition<'_>, saved: bool, level: i32) -> io::Result<Revision> {
    let _receipt = exit.admit(replay_settings::exit::What::Change)?;
    let (root, before): (&Root, Revision) = (recording.root(), recording.revision());
    let records = match addition.records.filter(|records| !records.is_empty()) {
        Some(records) => Some(records.encode(FormatVersion::read(recording.format())?)?),
        None => None,
    };
    let mut file = open_for_writing(OpenOptions::new().read(true).write(true), path)?;
    check_revision(&mut file, before)?;
    if file.seek(SeekFrom::End(0))? != before.length {
        return Err(invalid(
            "The recording grew after it was opened; nothing added",
        ));
    }
    let mut rollback = file.try_clone()?;
    let written = (|| {
        let mut container = ContainerWriter::resume(file, root.clone(), before, level, None)?;
        container.section(SectionKey::RECORDS, schema::RECORDS)?;
        container.section(SectionKey::FACTS, schema::FACTS)?;
        if let Some(pack) = addition.facts {
            let extent = container.put(Kind::Facts, Tags::default(), pack.len() as u64, pack)?;
            container.append(SectionKey::FACTS, extent)?;
        }
        if let Some(bytes) = &records {
            let extent = container.put_zstd(Kind::Controls, Tags::default(), bytes, level)?;
            container.append(SectionKey::RECORDS, extent)?;
        }
        let revision = container.commit_carrying(saved, |file| file.sync_data())?;
        container.into_inner().sync_all()?;
        Ok(revision)
    })();
    if written.is_err() {
        cut_back_held(&mut rollback, before)?;
    }
    written
}

#[cfg(any(test, feature = "recording"))]
pub fn create(path: &Path, campaign: &[u8], records: &Records, level: i32) -> io::Result<Revision> {
    let session = records
        .sessions
        .first()
        .ok_or_else(|| invalid("A recording holds a session"))?;
    let tables = tables()?;
    let mut content = Vec::new();
    session.identity.encode(&mut content)?;
    let identity = envelope::Identity {
        schema: envelope::schema_digest(&tables),
        campaign: campaign.to_vec(),
        content,
        capture_mode: session.capture_mode.byte(),
    };
    let file = open_for_writing(OpenOptions::new().read(true).write(true).create_new(true), path)?;
    let held = file.try_clone()?;
    let written = (|| {
        let mut writer = FileWriter::create(file, identity, tables.len(), Settings { level }, None)?;
        let bytes = records.encode(FormatVersion::CURRENT)?;
        let container = writer.container();
        let extent = container.put_zstd(Kind::Controls, Tags::default(), &bytes, level)?;
        container.append(SectionKey::RECORDS, extent)?;
        let (file, revision, _) = writer.finish_runs(&[], false, |file| file.sync_data())?;
        file.sync_all()?;
        Ok(revision)
    })();
    if written.is_err() {
        std::fs::remove_file(path)?;
    }
    drop(held);
    written
}

pub fn holds_revision(path: &Path, revision: Revision) -> io::Result<bool> {
    let mut file = File::open(path)?;
    if file.seek(SeekFrom::End(0))? < revision.length {
        return Ok(false);
    }
    match check_revision(&mut file, revision) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(false),
        Err(error) => Err(error),
    }
}

fn check_revision(file: &mut File, revision: Revision) -> io::Result<()> {
    let start = revision
        .length
        .checked_sub(envelope::FOOTER_BYTES as u64)
        .ok_or_else(|| invalid("A revision ends before its footer"))?;
    let mut footer = [0; envelope::FOOTER_BYTES];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut footer)?;
    if &footer[32..] != envelope::FOOTER_MAGIC || footer[16..32] != revision.root {
        return Err(invalid("The recording does not hold the revision"));
    }
    Ok(())
}

pub fn cut_back(path: &Path, revision: Revision) -> io::Result<()> {
    cut_back_held(&mut open_for_writing(OpenOptions::new().read(true).write(true), path)?, revision)
}

fn cut_back_held(file: &mut File, revision: Revision) -> io::Result<()> {
    check_revision(file, revision)?;
    file.set_len(revision.length)?;
    file.sync_all()
}

pub(crate) fn open_for_writing(options: &OpenOptions, path: &Path) -> io::Result<File> {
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
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Err(busy()),
        Err(std::fs::TryLockError::Error(error)) => return Err(error),
    }
    Ok(file)
}
