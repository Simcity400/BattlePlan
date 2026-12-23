use crate::bits::{Bytes, check};
use crate::codec::{Codec, Compression};
use crate::header::HEADER_BYTES;
use crate::read_at::ReadAt;
use crate::refused::Refused;

pub use recording_index::Extent;

pub const FOOTER_MAGIC: &[u8; 8] = b"H4COLEND";

pub const FOOTER_BYTES: usize = 8 + 8 + 16 + 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SectionKind {
    Root,
    RunList,
    Facts,
    Lexicon,
    RunDirectory,
    DirectoryPage,
    YearPage,
    Epoch,
    Keys,
    LogRows,
    LogAmendments,
    Named,
    EpochPart,
    Bundle,
    Pack,
    LogRowsIndexed,
}

impl SectionKind {
    pub fn tag(self) -> u8 {
        match self {
            SectionKind::Root => 1,
            SectionKind::RunList => 2,
            SectionKind::Facts => 3,
            SectionKind::Lexicon => 4,
            SectionKind::RunDirectory => 5,
            SectionKind::DirectoryPage => 6,
            SectionKind::YearPage => 7,
            SectionKind::Epoch => 8,
            SectionKind::Keys => 9,
            SectionKind::LogRows => 10,
            SectionKind::LogAmendments => 11,
            SectionKind::Named => 12,
            SectionKind::EpochPart => 13,
            SectionKind::Bundle => 14,
            SectionKind::Pack => 15,
            SectionKind::LogRowsIndexed => 16,
        }
    }

    pub fn from_tag(tag: u8) -> Result<SectionKind, Refused> {
        Ok(match tag {
            1 => SectionKind::Root,
            2 => SectionKind::RunList,
            3 => SectionKind::Facts,
            4 => SectionKind::Lexicon,
            5 => SectionKind::RunDirectory,
            6 => SectionKind::DirectoryPage,
            7 => SectionKind::YearPage,
            8 => SectionKind::Epoch,
            9 => SectionKind::Keys,
            10 => SectionKind::LogRows,
            11 => SectionKind::LogAmendments,
            12 => SectionKind::Named,
            13 => SectionKind::EpochPart,
            14 => SectionKind::Bundle,
            15 => SectionKind::Pack,
            16 => SectionKind::LogRowsIndexed,
            _ => return Err(Refused::damaged("an extent", format!("names unknown section kind {tag}"))),
        })
    }
}

pub(crate) const BASE_BYTES: usize = 8 + 8 + 1 + 8;

pub(crate) fn name_base(base: &Extent) -> [u8; BASE_BYTES] {
    let mut out = [0; BASE_BYTES];
    out[..8].copy_from_slice(&base.offset.to_le_bytes());
    out[8..16].copy_from_slice(&(u64::from(base.stored) | u64::from(base.raw) << 32).to_le_bytes());
    out[16] = base.codec.tag();
    out[17..].copy_from_slice(&base.check.to_le_bytes());
    out
}

fn named_base(extent: &Extent, stored: &[u8]) -> Result<Extent, Refused> {
    let mut bytes = Bytes::new(stored);
    let (offset, sizes) = (bytes.u64()?, bytes.u64()?);
    let base = Extent { offset, stored: sizes as u32, raw: (sizes >> 32) as u32, codec: Codec::from_tag(bytes.u8()?)?, check: bytes.u64()? };
    if base.codec == Codec::ZstdOn || base.end() > extent.offset || base.raw as usize > crate::codec::BASE_MAX {
        return Err(Refused::damaged("a section", "builds on one it can't"));
    }
    Ok(base)
}

thread_local! {
    static STORED: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub trait ReadExtent {
    fn read_from<R: ReadAt + ?Sized>(&self, file: &R, committed: u64) -> Result<Vec<u8>, Refused>;
    fn read_from_checked<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, skip_check: bool) -> Result<Vec<u8>, Refused>;
    fn read_into<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, out: &mut Vec<u8>) -> Result<(), Refused>;
    fn read_into_checked<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, skip_check: bool, out: &mut Vec<u8>) -> Result<(), Refused>;
    fn read_on<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, skip_check: bool, stored: &[u8], out: &mut Vec<u8>) -> Result<(), Refused>;
    fn read_stored<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, stored: &mut [u8]) -> Result<(), Refused>;
    fn read_stored_checked<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, skip_check: bool, stored: &mut [u8]) -> Result<(), Refused>;
}

impl ReadExtent for Extent {
    fn read_from<R: ReadAt + ?Sized>(&self, file: &R, committed: u64) -> Result<Vec<u8>, Refused> {
        self.read_from_checked(file, committed, false)
    }

    fn read_from_checked<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, skip_check: bool) -> Result<Vec<u8>, Refused> {
        let mut stored = vec![0; self.stored as usize];
        self.read_stored_checked(file, committed, skip_check, &mut stored)?;
        if self.codec == Codec::ZstdOn {
            let mut out = Vec::new();
            self.read_on(file, committed, skip_check, &stored, &mut out)?;
            return Ok(out);
        }
        self.codec.decompress(stored, self.raw as usize)
    }

    fn read_into<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, out: &mut Vec<u8>) -> Result<(), Refused> {
        self.read_into_checked(file, committed, false, out)
    }

    fn read_into_checked<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, skip_check: bool, out: &mut Vec<u8>) -> Result<(), Refused> {
        if self.codec == Codec::Packed {
            out.clear();
            out.resize(self.stored as usize, 0);
            self.read_stored_checked(file, committed, skip_check, out)?;
            return if out.len() == self.raw as usize { Ok(()) } else { Err(Refused::damaged("a section", format!("decompresses to {} bytes, not {}", out.len(), self.raw))) };
        }
        if self.codec == Codec::ZstdOn {
            let mut stored = vec![0; self.stored as usize];
            self.read_stored_checked(file, committed, skip_check, &mut stored)?;
            return self.read_on(file, committed, skip_check, &stored, out);
        }
        let read = STORED.try_with(|held| {
            let mut stored = held.try_borrow_mut().ok()?;
            stored.clear();
            stored.resize(self.stored as usize, 0);
            Some(self.read_stored_checked(file, committed, skip_check, &mut stored).and_then(|()| self.codec.decompress_into(&stored, self.raw as usize, out)))
        });
        match read.ok().flatten() {
            Some(done) => done,
            None => {
                let mut stored = vec![0; self.stored as usize];
                self.read_stored_checked(file, committed, skip_check, &mut stored)?;
                self.codec.decompress_into(&stored, self.raw as usize, out)
            }
        }
    }

    fn read_on<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, skip_check: bool, stored: &[u8], out: &mut Vec<u8>) -> Result<(), Refused> {
        let base = named_base(self, stored)?.read_from_checked(file, committed, skip_check)?;
        crate::codec::decompress_on(&base, &stored[BASE_BYTES..], self.raw as usize, out)
    }

    fn read_stored<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, stored: &mut [u8]) -> Result<(), Refused> {
        self.read_stored_checked(file, committed, false, stored)
    }

    fn read_stored_checked<R: ReadAt + ?Sized>(&self, file: &R, committed: u64, skip_check: bool, stored: &mut [u8]) -> Result<(), Refused> {
        if self.offset < HEADER_BYTES as u64 || self.end() > committed {
            return Err(Refused::damaged("an extent", format!("at {} lies outside the committed file", self.offset)));
        }
        file.read_at(self.offset, stored)?;
        if !skip_check && check(stored) != self.check {
            return Err(Refused::damaged("an extent", format!("at {} differs from its check", self.offset)));
        }
        Ok(())
    }
}

pub(crate) fn section(kind: SectionKind, body: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(body.len() + 1);
    raw.push(kind.tag());
    raw.extend_from_slice(body);
    raw
}

pub(crate) fn open_section(kind: SectionKind, raw: &[u8]) -> Result<Bytes<'_>, Refused> {
    let mut bytes = Bytes::new(raw);
    let found = SectionKind::from_tag(bytes.u8()?)?;
    if found != kind {
        return Err(Refused::damaged("an extent", format!("holds a {found:?} section where a {kind:?} was named")));
    }
    Ok(bytes)
}

pub fn root_digest(bytes: &[u8]) -> [u8; 16] {
    let hash = blake3::hash(bytes);
    let mut digest = [0; 16];
    digest.copy_from_slice(&hash.as_bytes()[..16]);
    digest
}

pub fn footer(root: u64, stored: u64, digest: &[u8; 16]) -> [u8; FOOTER_BYTES] {
    let mut bytes = [0; FOOTER_BYTES];
    bytes[..8].copy_from_slice(&root.to_le_bytes());
    bytes[8..16].copy_from_slice(&stored.to_le_bytes());
    bytes[16..32].copy_from_slice(digest);
    bytes[32..].copy_from_slice(FOOTER_MAGIC);
    bytes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Footer {
    pub root: u64,
    pub stored: u64,
    pub digest: [u8; 16],
    pub end: u64,
}

impl Footer {
    fn fields(bytes: &[u8; FOOTER_BYTES], end: u64) -> Self {
        Self {
            root: u64::from_le_bytes(bytes[..8].try_into().expect("eight offset bytes")),
            stored: u64::from_le_bytes(bytes[8..16].try_into().expect("eight length bytes")),
            digest: bytes[16..32].try_into().expect("sixteen digest bytes"),
            end,
        }
    }

    fn fits(&self) -> bool {
        self.root >= HEADER_BYTES as u64 && self.root.checked_add(self.stored).and_then(|end| end.checked_add(FOOTER_BYTES as u64)) == Some(self.end)
    }
}

pub fn read_footer(bytes: &[u8; FOOTER_BYTES], end: u64) -> Option<Footer> {
    let footer = Footer::fields(bytes, end);
    (bytes[32..] == *FOOTER_MAGIC && footer.fits()).then_some(footer)
}

pub fn last_footer<R: ReadAt + ?Sized>(file: &R) -> Result<(Footer, Vec<u8>), Refused> {
    let (footer, root, _) = recover_root(file)?;
    Ok((footer, root))
}

pub(crate) fn recover_root<R: ReadAt + ?Sized>(file: &R) -> Result<(Footer, Vec<u8>, usize), Refused> {
    let mut tries = 0;
    loop {
        match scan_footers(file) {
            Err(Refused::Io { kind: std::io::ErrorKind::UnexpectedEof, .. }) if tries < 3 => tries += 1,
            found => return found,
        }
    }
}

fn scan_footers<R: ReadAt + ?Sized>(file: &R) -> Result<(Footer, Vec<u8>, usize), Refused> {
    const WINDOW: u64 = 1 << 16;
    let length = file.len()?;
    let lowest = (HEADER_BYTES + FOOTER_BYTES) as u64;
    if length >= lowest {
        let mut tail = [0u8; FOOTER_BYTES];
        file.read_at(length - FOOTER_BYTES as u64, &mut tail)?;
        if let Some(footer) = read_footer(&tail, length)
            && let Some(root) = verified_root(file, &footer)?
        {
            return Ok((footer, root, 0));
        }
    }
    let mut end = length;
    let mut window = Vec::new();
    let mut damaged_roots = 0;
    while end >= lowest {
        let start = end.saturating_sub(WINDOW).max(HEADER_BYTES as u64);
        window.resize((end - start) as usize, 0);
        file.read_at(start, &mut window)?;
        for (at, bytes) in window.array_windows::<FOOTER_BYTES>().enumerate().rev() {
            let offset = start + at as u64;
            let footer = Footer::fields(bytes, offset + FOOTER_BYTES as u64);
            let marker = bytes[32..] == *FOOTER_MAGIC;
            let fits = footer.fits();
            if marker && fits {
                if let Some(root) = verified_root(file, &footer)? {
                    return Ok((footer, root, damaged_roots));
                }
                damaged_roots += 1;
            } else if (marker || fits) && intact_root(file, offset, &footer)? {
                damaged_roots += 1;
            }
        }
        if start == HEADER_BYTES as u64 {
            break;
        }
        end = start + FOOTER_BYTES as u64 - 1;
    }
    if damaged_roots > 0 {
        return Err(Refused::damaged("every completed revision", "failed its integrity check"));
    }
    Err(Refused::NoRevision)
}

fn intact_root<R: ReadAt + ?Sized>(file: &R, end: u64, footer: &Footer) -> Result<bool, Refused> {
    let by_length = end.saturating_sub(footer.stored);
    let matches = |start: u64| -> Result<bool, Refused> {
        if start < HEADER_BYTES as u64 || start >= end {
            return Ok(false);
        }
        let mut hash = blake3::Hasher::new();
        let mut buffer = vec![0; (end - start).min(1 << 16) as usize];
        let mut at = start;
        while at < end {
            let count = (end - at).min(buffer.len() as u64) as usize;
            file.read_at(at, &mut buffer[..count])?;
            if at == start && buffer[0] != SectionKind::Root.tag() {
                return Ok(false);
            }
            hash.update(&buffer[..count]);
            at += count as u64;
        }
        Ok(hash.finalize().as_bytes()[..16] == footer.digest)
    };
    Ok(matches(footer.root.max(by_length))? || (footer.root != by_length && matches(footer.root.min(by_length))?))
}

pub(crate) fn verified_root<R: ReadAt + ?Sized>(file: &R, footer: &Footer) -> Result<Option<Vec<u8>>, Refused> {
    let Ok(stored) = usize::try_from(footer.stored) else { return Ok(None) };
    let mut root = vec![0; stored];
    file.read_at(footer.root, &mut root)?;
    Ok((root_digest(&root) == footer.digest).then_some(root))
}
