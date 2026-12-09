use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

pub use recording_format::{FACT_TABLE, Fact, FactTable};

pub type FactLoader = Arc<dyn Fn() -> io::Result<Vec<u8>> + Send + Sync>;

#[derive(Clone)]
pub enum FactSlice {
    Bytes(Arc<Vec<u8>>),
    File {
        read: Arc<dyn crate::ReadAt + Send + Sync>,
        offset: u64,
        length: u64,
    },
    Deferred {
        length: u64,
        load: FactLoader,
        cached: Arc<Mutex<Option<Arc<Vec<u8>>>>>,
    },
}

impl FactSlice {
    pub fn len(&self) -> u64 {
        match self {
            FactSlice::Bytes(bytes) => bytes.len() as u64,
            FactSlice::File { length, .. } | FactSlice::Deferred { length, .. } => *length,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn release(&self) {
        if let FactSlice::Deferred { cached, .. } = self {
            *cached.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }

    pub fn read_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        match self {
            FactSlice::Bytes(bytes) => {
                let start = usize::try_from(offset).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "fact slice offset"))?;
                let slice = start
                    .checked_add(out.len())
                    .and_then(|end| bytes.get(start..end))
                    .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "fact slice truncated"))?;
                out.copy_from_slice(slice);
                Ok(())
            }
            FactSlice::File { read, offset: base, length } => {
                if offset.checked_add(out.len() as u64).is_none_or(|end| end > *length) {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "fact slice truncated"));
                }
                read.read_at(base + offset, out)
            }
            FactSlice::Deferred { load, cached, .. } => {
                let bytes = {
                    let mut guard = cached.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(held) = guard.as_ref() {
                        Arc::clone(held)
                    } else {
                        let loaded = Arc::new(load()?);
                        *guard = Some(Arc::clone(&loaded));
                        loaded
                    }
                };
                let start = usize::try_from(offset).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "fact slice offset"))?;
                let slice = start
                    .checked_add(out.len())
                    .and_then(|end| bytes.get(start..end))
                    .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "fact slice truncated"))?;
                out.copy_from_slice(slice);
                Ok(())
            }
        }
    }
}

#[derive(Clone)]
pub enum Pack {
    Table(FactTable),
    Raw(Arc<Vec<u8>>),
    Sliced {
        read: Arc<dyn crate::ReadAt + Send + Sync>,
        offset: u64,
        length: u64,
        loaded: Arc<OnceLock<Arc<Vec<u8>>>>,
    },
    Deferred {
        length: u64,
        load: FactLoader,
        cached: Arc<Mutex<Option<Arc<Vec<u8>>>>>,
        loaded: Arc<OnceLock<Arc<Vec<u8>>>>,
    },
}

impl std::fmt::Debug for Pack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Pack::Table(t) => f.debug_tuple("Table").field(t).finish(),
            Pack::Raw(b) => f.debug_tuple("Raw").field(&b.len()).finish(),
            Pack::Sliced { offset, length, .. } => f.debug_struct("Sliced").field("offset", offset).field("length", length).finish(),
            Pack::Deferred { length, .. } => f.debug_struct("Deferred").field("length", length).finish(),
        }
    }
}

impl PartialEq for Pack {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Pack::Table(a), Pack::Table(b)) => a == b,
            (Pack::Raw(a), Pack::Raw(b)) => a == b,
            (Pack::Sliced { offset: oa, length: la, .. }, Pack::Sliced { offset: ob, length: lb, .. }) => oa == ob && la == lb,
            (Pack::Deferred { length: la, .. }, Pack::Deferred { length: lb, .. }) => la == lb,
            _ => false,
        }
    }
}

impl Eq for Pack {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactPack {
    pub name: String,
    pub format: u32,
    pub pack: Pack,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub packs: Vec<FactPack>,
}

impl Facts {
    pub fn pack(&self, name: &str) -> Option<&FactPack> {
        self.packs.iter().find(|pack| pack.name == name)
    }

    pub fn table(&self, name: &str) -> Option<&FactTable> {
        match &self.pack(name)?.pack {
            Pack::Table(table) => Some(table),
            Pack::Raw(_) | Pack::Sliced { .. } | Pack::Deferred { .. } => None,
        }
    }

    pub fn raw(&self, name: &str) -> Option<(u32, &[u8])> {
        let held = self.pack(name)?;
        match &held.pack {
            Pack::Raw(bytes) => Some((held.format, bytes)),
            Pack::Sliced { read, offset, length, loaded } => {
                let bytes = loaded.get_or_init(|| {
                    let mut buf = vec![0u8; usize::try_from(*length).unwrap_or(0)];
                    let _ = read.read_at(*offset, &mut buf);
                    Arc::new(buf)
                });
                Some((held.format, bytes))
            }
            Pack::Deferred { load, loaded, .. } => {
                let bytes = loaded.get_or_init(|| Arc::new(load().unwrap_or_default()));
                Some((held.format, bytes))
            }
            Pack::Table(_) => None,
        }
    }

    pub fn shared(&self, name: &str) -> Option<(u32, Arc<Vec<u8>>)> {
        let held = self.pack(name)?;
        match &held.pack {
            Pack::Raw(bytes) => Some((held.format, Arc::clone(bytes))),
            Pack::Sliced { read, offset, length, loaded } => {
                let bytes = loaded.get_or_init(|| {
                    let mut buf = vec![0u8; usize::try_from(*length).unwrap_or(0)];
                    let _ = read.read_at(*offset, &mut buf);
                    Arc::new(buf)
                });
                Some((held.format, Arc::clone(bytes)))
            }
            Pack::Deferred { load, cached, .. } => {
                let mut guard = cached.lock().unwrap_or_else(PoisonError::into_inner);
                let bytes = if let Some(held) = guard.as_ref() {
                    Arc::clone(held)
                } else {
                    let loaded = Arc::new(load().ok()?);
                    *guard = Some(Arc::clone(&loaded));
                    loaded
                };
                Some((held.format, bytes))
            }
            Pack::Table(_) => None,
        }
    }

    pub fn slice(&self, name: &str) -> Option<(u32, FactSlice)> {
        let held = self.pack(name)?;
        match &held.pack {
            Pack::Raw(bytes) => Some((held.format, FactSlice::Bytes(Arc::clone(bytes)))),
            Pack::Sliced { read, offset, length, .. } => Some((
                held.format,
                FactSlice::File {
                    read: Arc::clone(read),
                    offset: *offset,
                    length: *length,
                },
            )),
            Pack::Deferred { length, load, cached, .. } => Some((
                held.format,
                FactSlice::Deferred {
                    length: *length,
                    load: Arc::clone(load),
                    cached: Arc::clone(cached),
                },
            )),
            Pack::Table(_) => None,
        }
    }

    pub fn release_deferred(&self) {
        for pack in &self.packs {
            if let Pack::Deferred { cached, .. } = &pack.pack {
                *cached.lock().unwrap_or_else(PoisonError::into_inner) = None;
            }
        }
    }

    pub fn held(&self) -> usize {
        self.packs
            .iter()
            .map(|pack| match &pack.pack {
                Pack::Raw(bytes) => bytes.capacity(),
                Pack::Sliced { loaded, .. } => loaded.get().map_or(0, |b| b.capacity()),
                Pack::Deferred { cached, loaded, .. } => {
                    let c = cached.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(0, |b| b.capacity());
                    let l = loaded.get().map_or(0, |b| b.capacity());
                    c.max(l)
                }
                Pack::Table(table) => table.rows.iter().map(|(_, facts)| facts.len() * std::mem::size_of::<Fact>() + 16).sum::<usize>() + table.columns.iter().map(String::capacity).sum::<usize>(),
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn fact_slice_reads_deferred_and_releases_cache() {
        let loads = Arc::new(AtomicUsize::new(0));
        let loads_in = Arc::clone(&loads);
        let payload = b"hello-battleplan-facts".to_vec();
        let len = payload.len() as u64;
        let payload_in = payload.clone();
        let mut facts = Facts::default();
        facts.packs.push(FactPack {
            name: "session".to_owned(),
            format: 1,
            pack: Pack::Deferred {
                length: len,
                load: Arc::new(move || {
                    loads_in.fetch_add(1, Ordering::Relaxed);
                    Ok(payload_in.clone())
                }),
                cached: Arc::new(Mutex::new(None)),
                loaded: Arc::new(OnceLock::new()),
            },
        });
        assert_eq!(facts.held(), 0);
        let (fmt, slice) = facts.slice("session").unwrap();
        assert_eq!(fmt, 1);
        assert_eq!(slice.len(), len);
        let mut buf = [0u8; 6];
        slice.read_at(6, &mut buf).unwrap();
        assert_eq!(&buf, b"battle");
        assert_eq!(loads.load(Ordering::Relaxed), 1);
        assert!(facts.held() >= payload.len());
        facts.release_deferred();
        assert_eq!(facts.held(), 0);
    }
}
