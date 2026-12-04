use std::io;

pub trait ReadAt {
    fn len(&self) -> io::Result<u64>;

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()>;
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

pub trait Sink {
    fn len(&self) -> u64;

    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;

    fn sync(&mut self) -> io::Result<()>;

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()>;

    fn write_at(&mut self, at: u64, bytes: &[u8]) -> io::Result<()>;

    fn set_len(&mut self, length: u64) -> io::Result<()>;
}

fn within(at: u64, count: usize, length: u64) -> io::Result<usize> {
    match at.checked_add(count as u64) {
        Some(end) if end <= length => Ok(at as usize),
        _ => Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
    }
}

pub struct SinkRead<'s, S: Sink + ?Sized>(pub &'s S);

impl<S: Sink + ?Sized> ReadAt for SinkRead<'_, S> {
    fn len(&self) -> io::Result<u64> {
        Ok(self.0.len())
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        self.0.read_at(at, out)
    }
}

impl Sink for Vec<u8> {
    fn len(&self) -> u64 {
        self.as_slice().len() as u64
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.extend_from_slice(bytes);
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        ReadAt::read_at(self.as_slice(), at, out)
    }

    fn write_at(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let at = within(at, bytes.len(), self.as_slice().len() as u64)?;
        self[at..at + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    fn set_len(&mut self, length: u64) -> io::Result<()> {
        self.resize(usize::try_from(length).map_err(io::Error::other)?, 0);
        Ok(())
    }
}

pub struct FileSink {
    file: std::fs::File,
    length: u64,
}

impl FileSink {
    pub fn new(file: std::fs::File) -> io::Result<FileSink> {
        let length = file.metadata()?.len();
        Ok(FileSink { file, length })
    }

    pub fn into_inner(self) -> std::fs::File {
        self.file
    }
}

impl Sink for FileSink {
    fn len(&self) -> u64 {
        self.length
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        self.file.seek(SeekFrom::Start(self.length))?;
        self.file.write_all(bytes)?;
        self.length += bytes.len() as u64;
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        self.file.sync_data()
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        within(at, out.len(), self.length)?;
        ReadAt::read_at(&self.file, at, out)
    }

    fn write_at(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        within(at, bytes.len(), self.length)?;
        self.file.seek(SeekFrom::Start(at))?;
        self.file.write_all(bytes)
    }

    fn set_len(&mut self, length: u64) -> io::Result<()> {
        self.file.set_len(length)?;
        self.length = length;
        Ok(())
    }
}
