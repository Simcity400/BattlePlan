
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Defines {
    pub base: i64,
    pub upgrade: i64,
}

impl Defines {
    pub fn read(defines: &content_reader_defines::defines::Defines) -> Result<Self, String> {
        let read = |name| {
            defines
                .fixed5("NOperatives", name)
                .map_err(|e| e.to_string())
        };
        Ok(Self {
            base: read("CRYPTO_BASE_CRYPTO_LEVEL")?,
            upgrade: read("CRYPTO_CRYPTO_LEVEL_PER_CRYPTO_UPGRADE")?,
        })
    }
}

pub fn threshold(strength: i64, defines: Defines) -> i64 {
    (i64::from(crate::triggers::fixed_round(strength) as i32)
        .wrapping_mul(100_000)
        .wrapping_mul(defines.upgrade)
        / 100_000)
        .wrapping_add(defines.base)
}

pub fn fully_decrypted(amount: i64, active: u8, threshold: Option<i64>) -> Option<bool> {
    if active != 0 {
        Some(true)
    } else {
        threshold.map(|required| amount >= required)
    }
}

pub fn progress_percent(amount: i64, active: u8, threshold: i64) -> Option<u8> {
    let ratio = if threshold == 0
        || (amount as u64).wrapping_add(0x7fff_ffff_ffff_fffe) > 0xffff_ffff_ffff_fffc
    {
        0xffff_ffff
    } else {
        amount.wrapping_mul(100_000).checked_div(threshold)?
    };
    let ratio = if active != 0 { 100_000 } else { ratio };
    Some((crate::triggers::fixed_round(ratio.wrapping_mul(100)) as i32).clamp(1, 100) as u8)
}
