use crate::refused::Refused;

pub const MAGIC: &[u8; 8] = b"H4COLUMN";

pub const CUTOVER_FORMAT: u32 = 19;

pub const FORMAT: u32 = 19;

pub const LEGACY_CONVERT_FORMAT: u32 = 18;

pub const HEADER_BYTES: usize = 12;

pub const OLDER_LAYOUT_MAGIC: &[u8; 4] = b"H4RP";

pub fn header() -> [u8; HEADER_BYTES] {
    let mut bytes = [0; HEADER_BYTES];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..].copy_from_slice(&FORMAT.to_le_bytes());
    bytes
}

pub fn format_of(header: &[u8]) -> Result<u32, Refused> {
    if header.starts_with(OLDER_LAYOUT_MAGIC) {
        return Err(Refused::OlderFormat { format: None });
    }
    if header.len() < HEADER_BYTES || header[..8] != *MAGIC {
        return Err(Refused::NotARecording);
    }
    Ok(u32::from_le_bytes([header[8], header[9], header[10], header[11]]))
}

pub fn check(header: &[u8]) -> Result<u32, Refused> {
    let format = format_of(header)?;
    if format < CUTOVER_FORMAT {
        return Err(Refused::OlderFormat { format: Some(format) });
    }
    if format > FORMAT {
        return Err(Refused::NewerFormat { format });
    }
    Ok(format)
}

pub fn check_legacy_v18(header: &[u8]) -> Result<(), Refused> {
    let format = format_of(header)?;
    if format == LEGACY_CONVERT_FORMAT {
        return Ok(());
    }
    if format < LEGACY_CONVERT_FORMAT {
        Err(Refused::OlderFormat { format: Some(format) })
    } else {
        Err(Refused::NewerFormat { format })
    }
}
