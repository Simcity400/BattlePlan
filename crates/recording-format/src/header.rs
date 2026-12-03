use crate::refused::Refused;

pub const MAGIC: &[u8; 8] = b"H4COLUMN";

pub const FORMAT: u32 = 13;

pub const HEADER_BYTES: usize = 12;

pub const OLDER_LAYOUT_MAGIC: &[u8; 4] = b"H4RP";

pub fn header() -> [u8; HEADER_BYTES] {
    let mut bytes = [0; HEADER_BYTES];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..].copy_from_slice(&FORMAT.to_le_bytes());
    bytes
}

pub fn check(header: &[u8]) -> Result<(), Refused> {
    if header.starts_with(OLDER_LAYOUT_MAGIC) {
        return Err(Refused::OlderFormat { format: None });
    }
    if header.len() < HEADER_BYTES || header[..8] != *MAGIC {
        return Err(Refused::NotARecording);
    }
    let format = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    match format.cmp(&FORMAT) {
        std::cmp::Ordering::Equal => Ok(()),
        std::cmp::Ordering::Less => Err(Refused::OlderFormat { format: Some(format) }),
        std::cmp::Ordering::Greater => Err(Refused::NewerFormat { format }),
    }
}
