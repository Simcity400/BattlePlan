use std::io;
use std::sync::Arc;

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

    fn flush_sink(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn reader(&self) -> Option<Arc<dyn ReadAt + Send + Sync>> {
        None
    }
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

const SINK_BUF_CAP: usize = 4 << 20;

pub struct FileSink {
    file: std::fs::File,
    length: u64,
    disk_length: u64,
    buf: Vec<u8>,
}

fn write_all_at(file: &std::fs::File, offset: u64, bytes: &[u8]) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let (mut offset, mut bytes) = (offset, bytes);
        while !bytes.is_empty() {
            let n = file.seek_write(bytes, offset)?;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::WriteZero, "failed to write whole buffer"));
            }
            offset += n as u64;
            bytes = &bytes[n..];
        }
        Ok(())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.write_all_at(bytes, offset)
    }
}

impl FileSink {
    pub fn new(file: std::fs::File) -> io::Result<FileSink> {
        let length = file.metadata()?.len();
        Ok(FileSink { file, length, disk_length: length, buf: Vec::new() })
    }

    fn flush_buf(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        write_all_at(&self.file, self.disk_length, &self.buf)?;
        self.disk_length += self.buf.len() as u64;
        self.buf.clear();
        Ok(())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.flush_buf()
    }

    pub fn into_inner(mut self) -> io::Result<std::fs::File> {
        self.flush_buf()?;
        Ok(self.file)
    }
}

impl Sink for FileSink {
    fn len(&self) -> u64 {
        self.length
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if bytes.len() >= SINK_BUF_CAP {
            self.flush_buf()?;
            write_all_at(&self.file, self.disk_length, bytes)?;
            self.disk_length += bytes.len() as u64;
            self.length = self.disk_length;
            return Ok(());
        }
        if self.buf.len() + bytes.len() > SINK_BUF_CAP {
            self.flush_buf()?;
        }
        self.buf.extend_from_slice(bytes);
        self.length += bytes.len() as u64;
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        self.flush_buf()?;
        self.file.sync_data()
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        within(at, out.len(), self.length)?;
        if out.is_empty() {
            return Ok(());
        }
        let file = &self.file;
        let end = at + out.len() as u64;
        if end <= self.disk_length {
            return ReadAt::read_at(file, at, out);
        }
        let from_disk = self.disk_length.saturating_sub(at) as usize;
        if from_disk > 0 {
            ReadAt::read_at(file, at, &mut out[..from_disk])?;
        }
        let buf_start = at.saturating_sub(self.disk_length) as usize;
        let buf_len = out.len() - from_disk;
        out[from_disk..].copy_from_slice(&self.buf[buf_start..buf_start + buf_len]);
        Ok(())
    }

    fn write_at(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        within(at, bytes.len(), self.length)?;
        self.flush_buf()?;
        write_all_at(&self.file, at, bytes)?;
        Ok(())
    }

    fn set_len(&mut self, length: u64) -> io::Result<()> {
        self.flush_buf()?;
        self.file.set_len(length)?;
        self.length = length;
        self.disk_length = length;
        Ok(())
    }

    fn flush_sink(&mut self) -> io::Result<()> {
        self.flush_buf()
    }

    fn reader(&self) -> Option<Arc<dyn ReadAt + Send + Sync>> {
        self.file
            .try_clone()
            .ok()
            .map(|file| Arc::new(file) as Arc<dyn ReadAt + Send + Sync>)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sink_append_after_read_at_preserves_prefix() {
        let dir = std::env::temp_dir().join(format!("bp-filesink-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("sink.bin");
        let file = std::fs::OpenOptions::new().create(true).truncate(true).read(true).write(true).open(&path).unwrap();
        let mut sink = FileSink::new(file).unwrap();
        sink.append(b"0123456789abcdef").unwrap();
        sink.sync().unwrap();
        let mut head = [0u8; 4];
        sink.read_at(0, &mut head).unwrap();
        assert_eq!(&head, b"0123");
        sink.append(b"GHIJ").unwrap();
        sink.sync().unwrap();
        let mut all = [0u8; 20];
        sink.read_at(0, &mut all).unwrap();
        assert_eq!(&all, b"0123456789abcdefGHIJ");
        drop(sink);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn file_sink_concurrent_reader_and_append_preserves_bytes() {
        let dir = std::env::temp_dir().join(format!("bp-filesink-race-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("race.bin");
        let file = std::fs::OpenOptions::new().create(true).truncate(true).read(true).write(true).open(&path).unwrap();
        let mut sink = FileSink::new(file).unwrap();
        let prefix = vec![0xA5u8; 4096];
        sink.append(&prefix).unwrap();
        sink.flush_sink().unwrap();
        let reader = sink.reader().unwrap();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_r = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            while !stop_r.load(std::sync::atomic::Ordering::Relaxed) {
                reader.read_at(0, &mut buf).unwrap();
                assert!(buf.iter().all(|&b| b == 0xA5), "prefix overwritten by concurrent append");
            }
        });
        let chunk = [0x5Au8; 1024];
        for _ in 0..2000 {
            sink.append(&chunk).unwrap();
            sink.flush_sink().unwrap();
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        handle.join().unwrap();
        let mut check = vec![0u8; 4096];
        sink.read_at(0, &mut check).unwrap();
        assert_eq!(check, prefix);
        drop(sink);
        let _ = std::fs::remove_file(&path);
    }
}
