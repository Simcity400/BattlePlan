use std::io;

pub trait ReadAt {
    fn len(&self) -> io::Result<u64>;

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()>;

    fn path(&self) -> Option<&std::path::Path> {
        None
    }
}

impl ReadAt for [u8] {
    fn len(&self) -> io::Result<u64> {
        Ok(<[u8]>::len(self) as u64)
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        let bytes = usize::try_from(at)
            .ok()
            .and_then(|at| self.get(at..)?.get(..out.len()))
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        out.copy_from_slice(bytes);
        Ok(())
    }
}

impl ReadAt for Vec<u8> {
    fn len(&self) -> io::Result<u64> {
        Ok(self.as_slice().len() as u64)
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        self.as_slice().read_at(at, out)
    }
}

impl ReadAt for std::fs::File {
    fn len(&self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }

    fn read_at(&self, mut at: u64, mut out: &mut [u8]) -> io::Result<()> {
        while !out.is_empty() {
            #[cfg(windows)]
            let count = std::os::windows::fs::FileExt::seek_read(self, out, at)?;
            #[cfg(unix)]
            let count = std::os::unix::fs::FileExt::read_at(self, out, at)?;
            if count == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            at += count as u64;
            out = &mut out[count..];
        }
        Ok(())
    }
}
