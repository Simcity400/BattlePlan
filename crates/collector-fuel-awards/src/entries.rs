use engine_fuel::fuel_awards as native;

#[derive(Clone, Copy, Debug, Default)]
pub struct Entry {
    pub root: u64,
    pub country: u32,
    pub recipient: Option<native::Recipient>,
    pub amount: i64,
    pub started: native::Started,
    pub settled: native::Settled,
    pub refused: bool,
    pub reset: bool,
    pub name: Option<(usize, usize)>,
    pub name_reason: Option<&'static str>,
}

pub(crate) const NO_NAME: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RootData {
    pub started: native::Started,
    pub settled: native::Settled,
    #[cfg(windows)]
    pub amount: i64,
    #[cfg(windows)]
    pub name: Option<(usize, usize)>,
    #[cfg(windows)]
    pub name_reason: Option<&'static str>,
    pub refused: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CompactPayload {
    Recipient {
        reference: u64,
        host: u64,
        amount: i64,
        name_reason: Option<&'static str>,
        country: u32,
        owner: u32,
        kind: u32,
        name_start: u32,
        name_len: u32,
    },
    Root {
        country: u32,
        index: u32,
    },
    Reset {
        #[cfg(windows)]
        country: u32,
        status: usize,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CompactEntry {
    pub root: u64,
    pub payload: CompactPayload,
}

impl Default for CompactEntry {
    fn default() -> Self {
        Self {
            root: 0,
            payload: CompactPayload::Reset {
                #[cfg(windows)]
                country: 0,
                status: 0,
            },
        }
    }
}

impl CompactEntry {
    pub(crate) fn from_entry(entry: Entry, roots: &mut Vec<RootData>) -> std::io::Result<Self> {
        if entry.reset {
            return Ok(Self {
                root: entry.root,
                payload: CompactPayload::Reset {
                    #[cfg(windows)]
                    country: entry.country,
                    status: entry.started.status,
                },
            });
        }
        if let Some(recipient) = entry.recipient {
            let (name_start, name_len) = match entry.name {
                Some((start, len)) => (
                    u32::try_from(start).unwrap_or(NO_NAME),
                    u32::try_from(len).unwrap_or(0),
                ),
                None => (NO_NAME, 0),
            };
            return Ok(Self {
                root: entry.root,
                payload: CompactPayload::Recipient {
                    reference: recipient.reference,
                    amount: entry.amount,
                    name_reason: entry.name_reason,
                    country: entry.country,
                    owner: recipient.owner,
                    host: recipient.host,
                    name_start,
                    name_len,
                    kind: recipient.kind,
                },
            });
        }
        let index = u32::try_from(roots.len()).map_err(|_| engine_allocation::oom())?;
        engine_allocation::reserve(roots, 1)?;
        roots.push(RootData {
            started: entry.started,
            settled: entry.settled,
            #[cfg(windows)]
            amount: entry.amount,
            #[cfg(windows)]
            name: entry.name,
            #[cfg(windows)]
            name_reason: entry.name_reason,
            refused: entry.refused,
        });
        Ok(Self {
            root: entry.root,
            payload: CompactPayload::Root {
                country: entry.country,
                index,
            },
        })
    }
}
