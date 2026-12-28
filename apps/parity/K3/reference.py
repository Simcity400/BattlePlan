"""python reference.py CHECKOUT [as-it-is]: lays Rust's side of the made-up games into a checkout of blood/Z6-recorder, as the examples `trade` and `plots` of collector-ledger-tables, and
makes the hooks' own callbacks reachable for it.

One fault of Rust's is repaired there, or most games would end at it: the reader of a contract's cost waits for a refusal in words that its reader never uses ("market selected
destination differs" for "market selected destination variant differs"), and gives up all contracts. With `as-it-is` it stays.

A second one is mended as well: today's collector doesn't say that a decision can be taken again when its waiting time was the last of the list, for the game goes past the tap that tells it (bugs-found.md, LX7). Where the game
erases that timer it says so now, as the tap does."""
from pathlib import Path
import shutil
import sys

here = Path(__file__).resolve().parent
crates = Path(sys.argv[1]).resolve() / "crates"
crate = crates / "collector-ledger-tables"
for name in ("trade", "plots"):
    into = crate / "examples" / name
    into.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(here / f"{name}.rs", into / "main.rs")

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


scripts = crates / "collector-observers" / "src" / "script_event_observer"
LAST = ("observe_erase_range(&memory, header, first, last, feed::decisions::retire)", '''observe_erase_range(&memory, header, first, last, |timer, swap, visited| {
        if !visited {
            feed::decisions::retire(timer, swap, visited);
        } else if let Err(reason) = super::lifecycle::waiting_over(timer, REENABLE.get()) {
            feed::refuse(reason);
        }
    })''')
if "as-it-is" not in sys.argv and "waiting_over" not in (scripts / "decisions.rs").read_text(encoding="utf-8"):
    text = (scripts / "decisions.rs").read_text(encoding="utf-8")
    assert text.count(LAST[0]) == 1
    (scripts / "decisions.rs").write_text(text.replace(*LAST), encoding="utf-8", newline="\n")
    with open(scripts / "lifecycle.rs", "a", encoding="utf-8", newline="\n") as out:
        out.write('''
pub(super) fn waiting_over(timer: usize, status: usize) -> Result<(), &'static str> {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let (definition, days) = cooldown_result(&memory, BASE.load(Ordering::Acquire), timer)?;
    feed::decisions::retire(timer, true, true);
    decision_result(EventFeedSource::DecisionReenabled, definition, owner(status)?, None, None, Some(days));
    Ok(())
}
''')


def list_behind(text, words):
    """The callbacks of a list in the program's own code, from behind `words` to its end."""
    begin = text.index(words) + len(words)
    return text[begin:text.index("]", begin)]


def add(path, code):
    text = path.read_text(encoding="utf-8")
    if "fn played" not in text and "mod played" not in text:
        path.write_text(text + code(text), encoding="utf-8", newline="\n")


observers = crates / "collector-observers" / "src"
scripts = observers / "script_event_observer"
add(scripts / "decisions.rs", lambda text: """
pub(super) fn played(original: usize) -> Vec<(usize, usize)> {
    for one in ORIGINAL.iter().chain(&CALL) {
        one.store(original, Ordering::SeqCst);
    }
    let entries = [""" + list_behind(text, "let callbacks = [") + """];
    let calls = [""" + list_behind(text[text.index("let callbacks = [") + 20:], "let callbacks = [").replace("event_feed_extend_", "extend_") + """];
    let entries = sites::ENTRIES.into_iter().zip(entries);
    entries.chain(sites::CALLS.into_iter().zip(calls)).map(|(site, callback)| (site.rva.0, callback)).collect()
}
pub(super) unsafe fn played_tap(place: usize, registers: &Registers, moved: bool) -> bool {
    let Some(index) = sites::TAPS.into_iter().position(|site| site.rva.0 == place) else { return false };
    if moved && index == 15 { unsafe { tap_timed_selection_postern(registers, index) } } else { unsafe { tap(registers, index) } }
    true
}
""")
add(scripts / "lifecycle.rs", lambda text: """
pub(super) fn played(original: usize) -> Vec<(usize, usize)> {
    for one in &ORIGINAL {
        one.store(original, Ordering::SeqCst);
    }
    let callbacks = [""" + list_behind(text, ".zip([") + """];
    native::LIFECYCLE_ENTRIES.into_iter().zip(callbacks).map(|(site, callback)| (site.rva.0, callback)).collect()
}
pub(super) unsafe fn played_tap(place: usize, registers: &Registers, moved: bool) -> bool {
    let Some(index) = native::LIFECYCLE_TAPS.into_iter().position(|site| site.rva.0 == place) else { return false };
    if moved { unsafe { tap_postern(registers, index) } } else { unsafe { tap(registers, index) } }
    true
}
""")
add(scripts / "delayed.rs", lambda text: """
pub(super) fn played(original: usize) -> Vec<(usize, usize)> {
    for one in &ORIGINAL {
        one.store(original, Ordering::SeqCst);
    }
    let callbacks = [""" + list_behind(text, ".zip([") + """];
    native::DELAYED_ENTRIES.into_iter().zip(callbacks).map(|(site, callback)| (site.rva.0, callback)).collect()
}
pub(super) unsafe fn played_tap(place: usize, registers: &Registers) -> bool {
    let Some(index) = native::DELAYED_TAPS.into_iter().position(|site| site.rva.0 == place) else { return false };
    unsafe { tap(registers, index) };
    true
}
""")
add(observers / "script_event_observer.rs", lambda text: """
pub mod played {
    use super::*;
    pub fn callbacks(base: usize, original: usize) -> Vec<(usize, usize)> {
        BASE.store(base, Ordering::SeqCst);
        for one in REGISTRY_ORIGINAL.iter().chain(&DECISION_ORIGINAL).chain([&REGISTER_ORIGINAL, &ACTIVATION_ORIGINAL]) {
            one.store(original, Ordering::SeqCst);
        }
        let mut all = vec![
            (native::REGISTER.rva.0, register as *const () as usize),
            (native::ACTIVATE_TARGETED.rva.0, activate_targeted as *const () as usize),
            (native::REMOVE_PENDING.rva.0, remove_pending as *const () as usize),
            (native::RETIRE_PENDING.rva.0, retire_pending as *const () as usize),
            (native::INSERT_FIRED.rva.0, insert_fired as *const () as usize),
        ];
        let effects = [""" + list_behind(text, "EVENT_FEED_ENTRIES\n        .into_iter()\n        .zip([") + """];
        all.extend(engine_decisions::cdecision::EVENT_FEED_ENTRIES.into_iter().zip(effects).map(|((_, rva), callback)| (rva.0, callback)));
        all.extend(delayed::played(original));
        all.extend(lifecycle::played(original));
        all.extend(decisions::played(original));
        all
    }
    pub unsafe fn tap(place: usize, registers: &Registers, moved: bool) -> bool {
        if let Some(index) = native::TAPS.into_iter().position(|site| site.rva.0 == place) {
            if moved { unsafe { super::tap_postern(registers, index) } } else { unsafe { super::tap(registers, index) } }
            return true;
        }
        unsafe { delayed::played_tap(place, registers) || lifecycle::played_tap(place, registers, moved) || decisions::played_tap(place, registers, moved) }
    }
}
""")
names = observers / "country_input_changes.rs"
text = names.read_text(encoding="utf-8")
names.write_text(text.replace("#[cfg(test)]\npub(crate) fn observe_names()", "pub(crate) fn observe_names()"), encoding="utf-8", newline="\n")
add(observers / "event_feed_observer.rs", lambda text: """
pub mod played {
    use super::*;
    pub fn open(base: usize) -> Result<(), String> {
        let mut store = Store::new(None)?;
        store.restore_counts(Default::default());
        store.prepare_capacity(1024).map_err(|_| "room")?;
        store.prepare_scripts(2048, 64, 8).map_err(|_| "room")?;
        store.prepare_delayed(1024).map_err(|_| "room")?;
        store.prepare_decisions_sized(1024, 256).map_err(|_| "room")?;
        script_capacities(&store);
        let owner = Owner::new(base, store);
        owner.armed.store(true, Ordering::SeqCst);
        crate::country_input_changes::observe_names();
        SHARED.store(Arc::into_raw(owner).cast_mut(), Ordering::SeqCst);
        for one in &FORWARDERS {
            one.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
    pub unsafe fn tie(site: u32, words: [usize; 7], original: impl FnOnce()) {
        let [rcx, rdx, r8, r9, rdi, rbp, rsp] = words;
        let mut frame: Frame = unsafe { std::mem::zeroed() };
        (frame.rcx, frame.rdx, frame.r8, frame.r9, frame.rdi, frame.rbp, frame.rsp_before_call) = (rcx, rdx, r8, r9, rdi, rbp, rsp);
        frame.site = site;
        frame.owned_flight = 1;
        FLIGHT.fetch_add(1, Ordering::SeqCst);
        unsafe { hoi4_event_before(&mut frame) };
        original();
        if frame.terminal == 1 {
            unsafe { hoi4_event_returned(&mut frame) };
        }
        FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}
""")
manifest = crate / "Cargo.toml"
text = manifest.read_text(encoding="utf-8")
if "engine-sites.workspace" not in text:
    manifest.write_text(text.replace("[dev-dependencies]\n", "[dev-dependencies]\ncollector-hooks.workspace = true\nengine-sites.workspace = true\n", 1), encoding="utf-8", newline="\n")
