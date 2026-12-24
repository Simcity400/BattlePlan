use crate::{dump, play::POOLS, tell::Told};
use content_reader_gui::gui::native::{self, Kind};
use std::{alloc::{GlobalAlloc, Layout as Room, System}, hint::black_box, sync::atomic::{AtomicU64, Ordering}};
use viewer_native_gui::native_gui::{lifecycle::{Admission, Instance, Pool, Tick}, pointer::{LAST, Place, PointerState, Step}};

pub struct Counting;
static ASKED: AtomicU64 = AtomicU64::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, room: Room) -> *mut u8 { ASKED.fetch_add(1, Ordering::Relaxed); unsafe { System.alloc(room) } }
    unsafe fn dealloc(&self, at: *mut u8, room: Room) { unsafe { System.dealloc(at, room) } }
    unsafe fn realloc(&self, at: *mut u8, room: Room, size: usize) -> *mut u8 { ASKED.fetch_add(1, Ordering::Relaxed); unsafe { System.realloc(at, room, size) } }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn GetProcessTimes(process: *mut std::ffi::c_void, made: *mut u64, ended: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    fn GetCurrentThread() -> *mut std::ffi::c_void;
    fn QueryThreadCycleTime(thread: *mut std::ffi::c_void, cycles: *mut u64) -> i32;
}
pub fn process_us() -> u64 {
    let mut times = [0u64; 4];
    let at = times.as_mut_ptr();
    unsafe { GetProcessTimes(GetCurrentProcess(), at, at.add(1), at.add(2), at.add(3)); }
    (times[2] + times[3]) / 10
}
pub fn opened<T>(what: &str, work: impl FnOnce() -> T) -> T {
    let (begun, spent) = (std::time::Instant::now(), process_us());
    let done = work();
    println!("open {what} {} us, {} us of all threads", begun.elapsed().as_micros(), process_us() - spent);
    done
}
fn cycles() -> u64 { let mut now = 0; unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut now); } now }

pub const WINDOWS: [&str; 12] = ["unit_counter_navy", "GFX_mapicon_tiny_unit_counter", "air_wing_counter", "land_combat_mapicon", "naval_combat_mapicon", "victory_point_mapicon", "naval_base_mapicon", "air_mission_mapicon", "resource_mapicon", "navalcombatview", "equipment_designer_modern_tank_amphibious_chassis_usa", "techtree_infantry_folder"];
const ROUNDS: usize = 7;
const ENOUGH: u64 = 60_000_000;

fn measure(out: &mut String, window: &str, what: &str, mut work: impl FnMut(usize)) {
    let (mut least, mut most, mut asked) = (u64::MAX, 0, 0);
    let mut count = 1;
    loop { let begun = cycles(); for at in 0..count { work(at) } if cycles() - begun > ENOUGH || count > 1 << 22 { break } count *= 2 }
    for _ in 0..ROUNDS {
        let (before, begun) = (ASKED.load(Ordering::Relaxed), cycles());
        for at in 0..count { work(at) }
        let own = (cycles() - begun) / count as u64;
        asked = (ASKED.load(Ordering::Relaxed) - before) / count as u64;
        least = least.min(own);
        most = most.max(own);
    }
    use std::fmt::Write as _;
    writeln!(out, "{window} {what} {least} {most} {asked}").unwrap();
}

pub fn cost(told: &Told<'_>, guis: &native::Guis, viewport: [i32; 2]) -> String {
    let mut out = String::new();
    for name in WINDOWS {
        let Some(root) = guis.template(name.as_bytes()) else { continue };
        let all = dump::elements(root);
        let Ok(mut own) = Instance::construct(root, viewport, told) else { continue };
        measure(&mut out, name, "make", |_| { black_box(Instance::construct(root, viewport, told).unwrap()); });
        own.gui_show(root, root).unwrap();
        own.settle_transitions();
        let mut time = 1.0f32;
        for _ in 0..8 { time += 9.0; own.tick(root, told, Tick { time, dt: 9.0 }).unwrap() }
        if own.layout(root, told, None).is_err() { continue }
        let text = all.iter().copied().find(|own| matches!(own.kind, Kind::TextBox | Kind::Button) && !own.hide);
        let icon = all.iter().copied().find(|own| own.kind == Kind::Icon && !own.hide);
        let _ = own.layout_kept_arc_flagged(root, told, true, 1, None);
        let mut step = |own: &mut Instance| { time += 0.0069; own.tick(root, told, Tick { time, dt: 0.0069 }).unwrap(); black_box(own.layout_kept_arc_flagged(root, told, true, 1, None).is_ok()); };
        measure(&mut out, name, "quiet", |_| step(&mut own));
        measure(&mut out, name, "same", |_| { if let Some(icon) = icon { own.control(root, icon).unwrap().offset = Some([1, 1]) } if let Some(text) = text { own.set_text(root, text, "4th Army", told).unwrap() } step(&mut own) });
        measure(&mut out, name, "other", |at| { if let Some(icon) = icon { own.control(root, icon).unwrap().offset = Some([at as i32 & 7, 1]) } if let Some(text) = text { own.set_text(root, text, if at % 2 == 0 { "4th Army" } else { "12th Mountain Corps" }, told).unwrap() } step(&mut own) });
        let mut pointer = PointerState::default();
        measure(&mut out, name, "pointer", |at| {
            pointer.new_frame();
            let at = Place::new([(at * 7 % 90) as f32, (at * 3 % 40) as f32]);
            let asked = pointer.begin(&mut own, Step { place: Some(at), press: false, held: false, order: LAST });
            if let Ok(Some(layout)) = own.layout_with_regions(root, told, Some(asked), true) { black_box(pointer.end(&layout)); }
        });
        if all.len() > 40 { continue }
        let Ok(mut pool) = Pool::<u32>::new(root, viewport, POOLS[0], Box::new(|_, _| Ok(())), told) else { continue };
        for owner in 0..192 { pool.request(owner); }
        pool.update(root, |owner, _| Admission::Inside([*owner as i32, 5])).unwrap();
        for _ in 0..8 { time += 9.0; pool.tick(root, told, Tick { time, dt: 9.0 }).unwrap() }
        measure(&mut out, name, "pool-move", |at| { black_box(pool.update(root, |owner, _| Admission::Inside([*owner as i32 + at as i32 % 64, 5])).unwrap()); });
        measure(&mut out, name, "pool-quiet", |_| {
            time += 0.0069;
            pool.tick(root, told, Tick { time, dt: 0.0069 }).unwrap();
            for (_, _, own) in pool.live() { black_box(own.layout_kept_arc_flagged(root, told, true, 1, None).is_ok()); }
        });
        measure(&mut out, name, "pool-other", |at| {
            time += 0.0069;
            let slots: Vec<_> = pool.live().map(|(_, slot, _)| slot).collect();
            for slot in slots { if let (Some(own), Some(icon)) = (pool.get(slot), icon) { own.control(root, icon).unwrap().offset = Some([at as i32 & 7, 1]) } }
            pool.tick(root, told, Tick { time, dt: 0.0069 }).unwrap();
            for (_, _, own) in pool.live() { black_box(own.layout_kept_arc_flagged(root, told, true, 1, None).is_ok()); }
        });
    }
    out
}
