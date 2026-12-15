
mod fingerprint;
mod generated;
mod image;
mod locate;
#[cfg(target_os = "linux")]
pub mod linux;

pub use image::{Image, OwnedImage};
pub use locate::{Located, Summary};
pub use engine_executable::availability::{Verified, Withheld};
pub use engine_executable::fixed_tokens::FixedToken;

use std::cell::Cell;
use std::sync::atomic::{AtomicPtr, AtomicU8, Ordering};
use engine_executable::native_values::equipment_variant::{MAX_STAT_COUNT, MAX_STRENGTH_FACTOR_NATIVE, STAT_COUNT};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Rva(pub usize);

impl Rva {
    pub const fn after(self, delta: usize) -> Self {
        Self(self.0 + delta)
    }

    pub const fn before(self, delta: usize) -> Self {
        Self(self.0 - delta)
    }
}

pub const ORIGINAL: usize = 32;

const LAYOUT_CHECKED: &[[u8; 32]] = &[
    [
        0x70, 0x9f, 0x91, 0x6a, 0xfb, 0xeb, 0xcf, 0xe6, 0x4a, 0x26, 0x67, 0x87, 0x02, 0x69, 0x1a, 0xeb,
        0x40, 0x94, 0x5d, 0x20, 0x60, 0x74, 0xc2, 0xa8, 0x0d, 0xe8, 0xe9, 0xd6, 0x01, 0xfc, 0xe1, 0x48,
    ],
    [
        0xbc, 0xcc, 0x62, 0x90, 0x9b, 0x6a, 0x1e, 0xc2, 0xc1, 0xd5, 0xa4, 0x6e, 0xf1, 0x86, 0x08, 0xe4,
        0xd0, 0xc7, 0xcd, 0xc8, 0x9a, 0xd3, 0x41, 0xb7, 0x40, 0x2a, 0x23, 0xc4, 0x0f, 0x7a, 0x80, 0x37,
    ],
];

pub fn layout_checked(sha256: &[u8; 32]) -> bool {
    LAYOUT_CHECKED.contains(sha256)
}

const SYNTHETIC: u8 = 0;
const PENDING: u8 = 1;
const INSTALLED: u8 = 2;
static MODE: AtomicU8 = AtomicU8::new(SYNTHETIC);
static LOCATED: AtomicPtr<Located> = AtomicPtr::new(std::ptr::null_mut());

pub fn production() {
    let _ = MODE.compare_exchange(SYNTHETIC, PENDING, Ordering::AcqRel, Ordering::Acquire);
}

pub fn install(located: Located) -> &'static Located {
    let leaked: &'static mut Located = Box::leak(Box::new(located));
    LOCATED.store(leaked, Ordering::Release);
    MODE.store(INSTALLED, Ordering::Release);
    leaked
}

pub fn install_file(file: &[u8], sha256: &[u8; 32], base: usize) -> Verified<&'static Located> {
    production();
    if let Some(located) = located()
        && located.base() == base
        && located.identity() == Some(sha256)
    {
        return Ok(located);
    }
    let owned = OwnedImage::new(file)?;
    Ok(install(Located::locate_build(&owned.image(base), sha256)))
}

#[inline]
pub fn located() -> Option<&'static Located> {
    // SAFETY: only `install` stores, a leaked and never freed table.
    unsafe { LOCATED.load(Ordering::Acquire).as_ref() }
}

#[inline]
pub fn postern_1_20_2() -> bool {
    match located() {
        Some(game) => game.postern_1_20_2,
        None => SYNTHETIC_POSTERN.try_with(Cell::get).unwrap_or(false),
    }
}

#[inline]
pub fn after_strength(offset: usize) -> usize {
    offset + usize::from(postern_1_20_2()) * size_of::<i64>()
}

#[inline]
pub fn stat_count() -> usize {
    if postern_1_20_2() { MAX_STAT_COUNT } else { STAT_COUNT }
}

#[inline]
pub fn stat_index(native_index: usize) -> usize {
    if !postern_1_20_2() || !(MAX_STRENGTH_FACTOR_NATIVE..MAX_STAT_COUNT).contains(&native_index) {
        return native_index;
    }
    if native_index == MAX_STRENGTH_FACTOR_NATIVE { STAT_COUNT } else { native_index - 1 }
}

#[inline]
pub fn native_stat_index(index: usize) -> usize {
    if !postern_1_20_2() || !(MAX_STRENGTH_FACTOR_NATIVE..MAX_STAT_COUNT).contains(&index) {
        return index;
    }
    if index == STAT_COUNT { MAX_STRENGTH_FACTOR_NATIVE } else { index + 1 }
}

#[inline]
pub fn resolve(base: usize, key: Rva) -> Verified<usize> {
    match MODE.load(Ordering::Acquire) {
        SYNTHETIC => {
            if SYNTHETIC_WITHHELD.try_with(Cell::get).ok().flatten() == Some(key) {
                return Err(Withheld::new(name(key), "withheld in synthetic test"));
            }
            base.checked_add(key.0)
                .ok_or_else(|| Withheld::new(name(key), "synthetic address overflows"))
        }
        INSTALLED => located()
            .ok_or_else(|| Withheld::new(name(key), "no located image"))?
            .resolve(base, key),
        _ => Err(Withheld::new(name(key), "the executable has not been located yet")),
    }
}

#[inline]
pub fn at(base: usize, key: Rva) -> Option<usize> {
    match resolve(base, key) {
        Ok(address) => Some(address),
        Err(_) => {
            taint(key);
            None
        }
    }
}

#[inline]
pub fn proven(token: FixedToken) -> Result<u32, &'static str> {
    if MODE.load(Ordering::Acquire) != SYNTHETIC {
        return engine_executable::fixed_tokens::check(token);
    }
    match SYNTHETIC_FIXED_WITHHELD.try_with(Cell::get).ok().flatten() {
        Some(withheld) if withheld == token => Err(token.mismatch()),
        _ => Ok(token.id()),
    }
}

#[inline]
pub fn fixed(token: FixedToken) -> u32 {
    if proven(token).is_err() {
        let _ = FIXED_TAINT.try_with(|cell| {
            if cell.get().is_none() {
                cell.set(Some(token));
            }
        });
    }
    token.id()
}

#[inline]
pub fn fixed_row(id: u32) -> Option<FixedToken> {
    let token = FixedToken::row(id)?;
    fixed(token);
    Some(token)
}

#[derive(Clone, Copy, Debug)]
pub struct Code {
    pub address: usize,
    pub function: usize,
    pub end: usize,
    original: [u8; ORIGINAL],
    verified: usize,
    alternate: bool,
}

impl Code {
    pub fn is_alternate(&self) -> bool {
        self.alternate
    }

    pub fn original<const N: usize>(&self) -> Verified<[u8; N]> {
        if N > self.verified {
            return Err(Withheld::new(
                "site bytes",
                format!("{N} bytes requested, {} verified", self.verified),
            ));
        }
        let mut out = [0; N];
        out.copy_from_slice(&self.original[..N]);
        Ok(out)
    }
    pub fn sentinel<const N: usize>(&self) -> Result<[u8; N], &'static str> {
        self.original::<N>()
            .map_err(|_| "site withheld: its function verifies fewer bytes than the hook replaces")
    }
}

pub fn code(base: usize, key: Rva) -> Verified<Code> {
    match MODE.load(Ordering::Acquire) {
        INSTALLED => located()
            .ok_or_else(|| Withheld::new(name(key), "no located image"))?
            .code(base, key),
        _ => Err(Withheld::new(name(key), "the executable has not been located yet")),
    }
}

pub fn hook(base: usize, key: Rva) -> Result<Code, &'static str> {
    code(base, key).map_err(|_| match located() {
        Some(l) => l.message(key).unwrap_or("site withheld: not a located code site"),
        None => "site withheld: the executable has not been located yet",
    })
}

pub fn require(base: usize, keys: &[Rva]) -> Result<(), &'static str> {
    for &key in keys {
        if resolve(base, key).is_err() {
            return Err(match located() {
                Some(l) => l.message(key).unwrap_or("site withheld: a classification site is not located"),
                None => "site withheld: the executable has not been located yet",
            });
        }
    }
    Ok(())
}

#[inline]
pub fn reference(base: usize, address: usize) -> Option<Rva> {
    match MODE.load(Ordering::Acquire) {
        SYNTHETIC => address.checked_sub(base).map(Rva),
        INSTALLED => located()?.reference(base, address),
        _ => None,
    }
}

#[inline]
pub fn classify(base: usize, address: usize, candidates: &[Rva]) -> Verified<Option<Rva>> {
    if MODE.load(Ordering::Acquire) == INSTALLED
        && let Some(located) = located()
        && base == located.base()
        && located.layouts().is_ok()
    {
        if let Some(key) = located.live_key(base, address) {
            return Ok(candidates.contains(&key).then_some(key));
        }
        if located.all_keys_verified() && candidates.len() <= 8 {
            let mut all_known = true;
            for &candidate in candidates {
                if let Some(live) = located.resolved_key(candidate) {
                    if live == address {
                        return Ok(Some(candidate));
                    }
                } else {
                    all_known = false;
                    break;
                }
            }
            if all_known {
                return Ok(None);
            }
        }
    }
    let found = reference(base, address);
    if let Some(key) = found
        && candidates.contains(&key)
    {
        return Ok(Some(key));
    }
    if MODE.load(Ordering::Acquire) == SYNTHETIC {
        return Ok(None);
    }
    if found.is_some() {
        return Ok(None);
    }
    for &candidate in candidates {
        resolve(base, candidate)?;
    }
    Ok(None)
}

#[inline]
pub fn which(base: usize, address: usize, candidates: &[Rva]) -> Option<Rva> {
    match classify(base, address, candidates) {
        Ok(found) => found,
        Err(_) => {
            for &candidate in candidates {
                if resolve(base, candidate).is_err() {
                    taint(candidate);
                    break;
                }
            }
            None
        }
    }
}

pub fn name(key: Rva) -> std::borrow::Cow<'static, str> {
    match locate::key(key) {
        Some(entry) => entry.name.into(),
        None => format!("site {:#x}", key.0).into(),
    }
}

thread_local! {
    static TAINT: Cell<Option<Rva>> = const { Cell::new(None) };
    static SYNTHETIC_WITHHELD: Cell<Option<Rva>> = const { Cell::new(None) };
    static FIXED_TAINT: Cell<Option<FixedToken>> = const { Cell::new(None) };
    static SYNTHETIC_FIXED_WITHHELD: Cell<Option<FixedToken>> = const { Cell::new(None) };
    static SYNTHETIC_POSTERN: Cell<bool> = const { Cell::new(false) };
}

pub fn with_postern_1_20_2<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            SYNTHETIC_POSTERN.set(self.0);
        }
    }
    let _restore = Restore(SYNTHETIC_POSTERN.replace(true));
    f()
}

pub fn with_synthetic_withheld<R>(key: Rva, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Rva>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = SYNTHETIC_WITHHELD.try_with(|cell| cell.set(self.0));
        }
    }
    let previous = SYNTHETIC_WITHHELD.with(|cell| cell.replace(Some(key)));
    let _restore = Restore(previous);
    f()
}

fn taint(key: Rva) {
    let _ = TAINT.try_with(|cell| {
        if cell.get().is_none() {
            cell.set(Some(key));
        }
    });
}

pub fn take_taint() -> Option<Rva> {
    TAINT.try_with(Cell::take).ok().flatten()
}

pub fn take_fixed_taint() -> Option<FixedToken> {
    FIXED_TAINT.try_with(Cell::take).ok().flatten()
}

pub fn with_synthetic_fixed_withheld<R>(token: FixedToken, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<FixedToken>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = SYNTHETIC_FIXED_WITHHELD.try_with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(SYNTHETIC_FIXED_WITHHELD.with(|cell| cell.replace(Some(token))));
    f()
}

pub fn withheld(key: Rva) -> Withheld {
    located()
        .and_then(|l| l.withheld_key(key))
        .unwrap_or_else(|| Withheld::new(name(key), "the executable has not been located"))
}
