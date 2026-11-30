use crate::format::SLOT_LEN;
use memmap2::Mmap;
use std::{fs::File, io};

pub(crate) struct Image {
    map: Option<Mmap>,
}

impl Image {
    pub(crate) fn map(file: &File) -> io::Result<Self> {
        if file.metadata()?.len() == 0 {
            return Ok(Self { map: None });
        }
        // SAFETY: the map is read-only. While it lives, writers change only the two commit slots,
        // which `slot` copies with volatile reads and a checksum, and bytes past the committed data
        // end and directory slots past the committed frontier, which no reader dereferences; every
        // other byte is immutable once committed, and truncation only ever removes uncommitted tail
        // bytes.
        let map = unsafe { Mmap::map(file)? };
        Ok(Self { map: Some(map) })
    }

    pub(crate) fn len(&self) -> u64 {
        self.map.as_ref().map_or(0, |map| map.len() as u64)
    }

    pub(crate) fn bytes(&self, offset: u64, len: usize) -> Option<&[u8]> {
        let map = self.map.as_ref()?;
        let start = usize::try_from(offset).ok()?;
        map.get(start..start.checked_add(len)?)
    }

    pub(crate) fn slot(&self, offset: usize) -> Option<[u8; SLOT_LEN]> {
        let map = self.map.as_ref()?;
        if offset.checked_add(SLOT_LEN)? > map.len() {
            return None;
        }
        let mut out = [0u8; SLOT_LEN];
        let base = map.as_ptr();
        for (at, byte) in out.iter_mut().enumerate() {
            // SAFETY: `offset + at` is inside the mapping (checked above), and a volatile byte read
            // of mapped memory that another process may be rewriting yields some byte value without
            // forming a reference; the checksum rejects torn copies.
            *byte = unsafe { base.add(offset + at).read_volatile() };
        }
        Some(out)
    }
}
