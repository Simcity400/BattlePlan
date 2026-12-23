use crate::refused::Refused;

pub const MAGIC: &[u8; 8] = b"BPRECORD";

pub const MIN_FORMAT: u32 = 6;

pub const FORMAT: u32 = 8;

pub const HEADER_BYTES: usize = 12;

pub(crate) const DEVELOPMENT_MAGICS: [&[u8]; 2] = [b"H4COLUMN", b"H4RP"];

pub fn header() -> [u8; HEADER_BYTES] {
    let mut bytes = [0; HEADER_BYTES];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..].copy_from_slice(&FORMAT.to_le_bytes());
    bytes
}

pub fn format_of(header: &[u8]) -> Result<u32, Refused> {
    if DEVELOPMENT_MAGICS.iter().any(|magic| header.starts_with(magic)) {
        return Err(Refused::DevelopmentBuild);
    }
    if header.len() < HEADER_BYTES || header[..8] != *MAGIC {
        return Err(Refused::NotARecording);
    }
    Ok(u32::from_le_bytes([header[8], header[9], header[10], header[11]]))
}

pub fn check(header: &[u8]) -> Result<u32, Refused> {
    let format = format_of(header)?;
    if format == 0 {
        return Err(Refused::NotARecording);
    }
    if format < MIN_FORMAT {
        return Err(Refused::OlderFormat { format });
    }
    if format > FORMAT {
        return Err(Refused::NewerFormat { format });
    }
    Ok(format)
}
