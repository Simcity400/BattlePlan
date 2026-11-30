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
        // SAFETY: the map is read-only. Another process may write the file while it is mapped, but a
        // reader trusts mapped bytes only where they were final before this map was made: a settled
        // reader maps after reading a commit that completes the timeline, which nothing appends to
        // and nothing rolls back while the reader holds presence; a following reader takes all
        // metadata with positional reads and checks every mapped payload against the checksum that
        // metadata names. No reference to mapped bytes outlives a read.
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
}
