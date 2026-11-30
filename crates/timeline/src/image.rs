use memmap2::{Mmap, MmapOptions};
use std::{fs::File, io};

pub(crate) struct Image {
    map: Mmap,
    start: u64,
}

impl Image {
    pub(crate) fn map(file: &File, start: u64, end: u64) -> io::Result<Self> {
        let len = end.checked_sub(start).and_then(|len| usize::try_from(len).ok()).ok_or(io::ErrorKind::InvalidInput)?;
        // SAFETY: only a settled reader maps, after it has read a commit that completes the timeline,
        // and it maps exactly the directory (a stream's hour index) and the data below that commit's
        // data end. The directory holds a slot for every day of the span and the index an entry for
        // every hour, each written before that commit was published, and a complete timeline takes no
        // more passes or hours, so none is written again; the data below the data end is never
        // rewritten, a resume cuts only past it, and a rebuild needs exclusive presence while this
        // reader holds it shared. The commit slots and any tail are outside the map. The map is
        // read-only and no reference to mapped bytes outlives a read.
        let map = unsafe { MmapOptions::new().offset(start).len(len).map(file)? };
        Ok(Self { map, start })
    }

    pub(crate) fn bytes(&self, offset: u64, len: usize) -> Option<&[u8]> {
        let at = usize::try_from(offset.checked_sub(self.start)?).ok()?;
        self.map.get(at..at.checked_add(len)?)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}
