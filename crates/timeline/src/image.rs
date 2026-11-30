use memmap2::Mmap;
use std::{fs::File, io};

pub(crate) struct Image(Mmap);

impl Image {
    pub(crate) fn map(file: &File) -> io::Result<Self> {
        // SAFETY: the map is read-only, and only a settled reader makes one, after it has read a
        // commit that completes the timeline. Every byte it then reads lies below that commit's data
        // end and is never written again: nothing is appended to a complete timeline, a resume only
        // cuts uncommitted bytes past the data end, and a rebuild needs exclusive presence while this
        // reader holds it shared. No reference to mapped bytes outlives a read.
        Ok(Self(unsafe { Mmap::map(file)? }))
    }

    pub(crate) fn bytes(&self, offset: u64, len: usize) -> Option<&[u8]> {
        let start = usize::try_from(offset).ok()?;
        self.0.get(start..start.checked_add(len)?)
    }
}
