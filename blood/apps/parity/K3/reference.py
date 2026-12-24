"""python reference.py CHECKOUT [as-it-is]: lays Rust's side of the market's comparison into a checkout of blood/Z6-recorder, as the example `trade` of collector-ledger-tables, and
makes the hooks' own callbacks reachable for it.

One fault of Rust's is repaired there, or most games would end at it: the reader of a contract's cost waits for a refusal in words that its reader never uses ("market selected
destination differs" for "market selected destination variant differs"), and gives up all contracts. With `as-it-is` it stays."""
from pathlib import Path
import shutil
import sys

here = Path(__file__).resolve().parent
crates = Path(sys.argv[1]).resolve() / "crates"
crate = crates / "collector-ledger-tables"
into = crate / "examples" / "trade"
into.mkdir(parents=True, exist_ok=True)
shutil.copyfile(here / "trade.rs", into / "main.rs")

PLAYED = '''
pub mod played {
    use super::*;
    pub fn start(base: usize, original: usize) {
        BASE.store(base, Ordering::SeqCst);
        for one in &ORIGINAL {
            one.store(original, Ordering::SeqCst);
        }
        OCCURRENCE.store(0, Ordering::SeqCst);
        OUTPUT_SEQUENCE.store(0, Ordering::SeqCst);
        CONTRACT_DELIVERY.set(None);
        LEDGER.reset();
        held::invalidate();
    }
    pub unsafe fn call(site: usize, args: [usize; 6]) -> usize {
        run(site, args)
    }
    pub unsafe fn fuel(lost: bool, rsi: usize, rax: usize) {
        let mut registers: Registers = unsafe { std::mem::zeroed() };
        registers.rsi = rsi;
        registers.rax = rax;
        unsafe { fuel_write(&registers, if lost { native::FUEL_LOST_SITE } else { native::FUEL_SENT_SITE }) };
    }
    pub fn reset(country: usize, original: impl FnOnce()) {
        let marks = country_reset(country);
        original();
        drop(marks);
    }
}
'''
source = crates / "collector-observers" / "src" / "market_changes.rs"
text = source.read_text(encoding="utf-8")
if "pub mod played" not in text:
    source.write_text(text.replace('\n#[cfg(any(test, feature = "test-support"))]\npub mod test_support', PLAYED + '\n#[cfg(any(test, feature = "test-support"))]\npub mod test_support', 1), encoding="utf-8", newline="\n")
REPAIRED = ('"market selected destination differs",', '"market selected destination differs"\n                    | "market selected destination variant differs",')
source = crates / "collector-observers" / "src" / "market_changes" / "held" / "worker.rs"
text = source.read_text(encoding="utf-8")
if "as-it-is" not in sys.argv and REPAIRED[1] not in text:
    assert REPAIRED[0] in text
    source.write_text(text.replace(*REPAIRED, 1), encoding="utf-8", newline="\n")
manifest = crate / "Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "engine-sites.workspace" not in text:
    manifest.write_text(text.replace("[dev-dependencies]\n", "[dev-dependencies]\ncollector-hooks.workspace = true\nengine-sites.workspace = true\n", 1), encoding="utf-8", newline="\n")
