//! What the Rust site locator says about a game build, as text. `main.blood` writes the same.
//! usage: sites KEYS.txt PLAN.txt EXE...
use engine_sites::{Image, Located, OwnedImage, Rva};
use std::fmt::Write as _;

const BASE: usize = 0x1_4000_0000;
/// A live image lies elsewhere than its file says.
const LIVE: usize = 0x7ff6_1234_0000;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn overview(out: &mut String, title: &str, located: &Located) {
    let s = located.summary();
    let _ = writeln!(
        out,
        "{title}: functions {}/{} keys {}/{} withheld {} {} {} checked {} verified {}",
        s.functions_found, s.functions, s.keys_verified, s.keys, s.code_withheld, s.vtables_withheld, s.data_withheld,
        s.layout_checked, s.layout_verified
    );
    match located.layouts() {
        Ok(()) => out.push_str("layouts ok\n"),
        Err(withheld) => { let _ = writeln!(out, "{withheld}"); }
    }
    for (site, withheld) in located.withheld() {
        let _ = writeln!(out, "withheld {:#x} {withheld}", site.0);
    }
}

fn text<T, E: std::fmt::Display>(result: Result<T, E>, show: impl FnOnce(T) -> String) -> String {
    match result {
        Ok(value) => show(value),
        Err(error) => format!("! {error}"),
    }
}

/// Everything the lookups answer for one key and for the places beside it.
fn details(out: &mut String, base: usize, keys: &[usize]) {
    for (index, &key) in keys.iter().enumerate() {
        let site = Rva(key);
        let _ = write!(out, "{:#x} {}", key, engine_sites::name(site));
        let _ = write!(out, " at {}", text(engine_sites::resolve(base, site), |at| format!("{at:#x}")));
        let _ = write!(out, " code {}", text(engine_sites::code(base, site), |code| {
            let mut line = format!("{:#x} {:#x} {:#x} {}", code.address, code.function, code.end, code.is_alternate());
            macro_rules! bytes { ($($n:literal)*) => { $(let _ = write!(line, " {}", text(code.original::<$n>(), |b| hex(&b)));)* } }
            bytes!(1 5 16 32);
            let _ = write!(line, " {}", text(code.sentinel::<14>(), |b| hex(&b)));
            line
        }));
        let _ = write!(out, " hook {}", text(engine_sites::hook(base, site), |code| format!("{:#x}", code.address)));
        out.push('\n');
        for beside in [key + 1, key + 7, key.wrapping_sub(1), key + 0x400] {
            let found = text(engine_sites::resolve(base, Rva(beside)), |at| format!("{at:#x}"));
            let hook = text(engine_sites::hook(base, Rva(beside)), |code| format!("{:#x}", code.address));
            let _ = writeln!(out, " {beside:#x} {found} {hook}");
        }
        if let Ok(at) = engine_sites::resolve(base, site) {
            for address in [at, at + 3, at.wrapping_sub(2), at + 0x90] {
                let back = engine_sites::reference(base, address).map_or("-".into(), |site| format!("{:#x}", site.0));
                let near: Vec<Rva> = (0..12).filter_map(|i| keys.get(index + i)).map(|&key| Rva(key)).collect();
                let one = text(engine_sites::classify(base, address, &near[..1]), |site| format!("{site:?}"));
                let all = text(engine_sites::classify(base, address, &near), |site| format!("{site:?}"));
                let _ = engine_sites::take_taint();
                let which = engine_sites::which(base, address, &near);
                let _ = writeln!(out, " {address:#x} {back} {one} {all} {which:?} {:?}", engine_sites::take_taint());
            }
        }
        let _ = engine_sites::at(base, site);
        let _ = writeln!(out, " taint {:?} require {}", engine_sites::take_taint(),
            text(engine_sites::require(base, &[site, Rva(key + 1), Rva(5)]), |()| "ok".into()));
    }
    for odd in [0, 1, 0xffff_ffff, 0x1_0000_0000, usize::MAX] {
        let _ = writeln!(out, "{odd:#x} {} {}", engine_sites::name(Rva(odd)),
            text(engine_sites::resolve(base, Rva(odd)), |at| format!("{at:#x}")));
    }
}

fn sha(bytes: &[u8]) -> [u8; 32] {
    engine_build::ExecutableIdentity::of(bytes).sha256
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let numbers = |path: &str| -> Vec<Vec<usize>> {
        std::fs::read_to_string(path).unwrap().lines()
            .map(|line| line.split(' ').map(|n| usize::from_str_radix(n, 16).unwrap()).collect()).collect()
    };
    let keys: Vec<usize> = numbers(&arguments[0]).into_iter().map(|row| row[0]).collect();
    let plan = numbers(&arguments[1]);
    engine_sites::production(|token| Ok(token.id()));
    for path in &arguments[2..] {
        let mut out = String::new();
        let file = std::fs::read(path).unwrap();
        let identity = sha(&file);
        let _ = writeln!(out, "== {} {}", file.len(), hex(&identity));
        let owned = match OwnedImage::new(&file) {
            Ok(owned) => owned,
            Err(withheld) => { print!("{out}{withheld}\n"); continue; }
        };
        overview(&mut out, "without a name, trusted", &Located::locate(&owned.image(BASE), true));
        overview(&mut out, "without a name, by witnesses", &Located::locate(&owned.image(BASE), false));
        let located = Located::locate_build(&owned.image(BASE), &identity);
        overview(&mut out, "this build", &located);
        for (site, live) in located.moved() {
            let _ = writeln!(out, "moved {:#x} {live:#x}", site.0);
        }
        engine_sites::install(located);
        let _ = writeln!(out, "postern {} after {} stats {} {:?} {:?}", engine_sites::postern_1_20_2(), engine_sites::after_strength(0x100),
            engine_sites::stat_count(), (0..82).map(engine_sites::stat_index).collect::<Vec<_>>(),
            (0..82).map(engine_sites::native_stat_index).collect::<Vec<_>>());
        details(&mut out, BASE, &keys);

        // The file laid out as the running game, for live reads: whole, and with a hole.
        let pe = u32::from_le_bytes(file[0x3c..0x40].try_into().unwrap()) as usize;
        let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let mut laid = vec![0u8; word(pe + 80)];
        laid[..0x400].copy_from_slice(&file[..0x400]);
        let table = pe + 24 + (word(pe + 20) & 0xffff);
        for index in 0..word(pe + 4) >> 16 {
            let row = table + 40 * index;
            let (size, rva, raw_size, raw) = (word(row + 8), word(row + 12), word(row + 16), word(row + 20));
            let count = size.min(raw_size);
            laid[rva..rva + count].copy_from_slice(&file[raw..raw + count]);
        }
        // Pointers of a loaded image count from where it lies.
        let rdata = (0..word(pe + 4) >> 16).map(|index| table + 40 * index).filter(|&row| &file[row..row + 6] == b".rdata").map(|row| (word(row + 12), word(row + 8))).next().unwrap();
        for at in (rdata.0..rdata.0 + rdata.1 - 7).step_by(8) {
            let value = u64::from_le_bytes(laid[at..at + 8].try_into().unwrap());
            if value >= BASE as u64 && value < (BASE + laid.len()) as u64 {
                laid[at..at + 8].copy_from_slice(&(value - BASE as u64 + LIVE as u64).to_le_bytes());
            }
        }
        for hole in [0..0, 0x1000..0x1001, rdata.0 + 0x5000..rdata.0 + 0x5001, laid.len() - 1..laid.len()] {
            let copy = |address: usize, to: &mut [u8]| {
                let at = address - LIVE;
                if at + to.len() > laid.len() || at < hole.end && hole.start < at + to.len() { return false; }
                to.copy_from_slice(&laid[at..at + to.len()]);
                true
            };
            let image = Image::live(LIVE, &copy).unwrap();
            overview(&mut out, &format!("running with a hole at {:#x}", hole.start), &Located::locate_build(&image, &identity));
        }

        // The plan changes one byte of the file at a time: which section row, which place in it, what is flipped.
        for row in &plan {
            let section = table + 40 * row[0];
            let mut damaged = file.clone();
            let at = word(section + 20) + row[1] % word(section + 16);
            damaged[at] ^= row[2] as u8;
            let owned = OwnedImage::new(&damaged).unwrap();
            overview(&mut out, &format!("changed at {at:#x}"), &Located::locate_build(&owned.image(BASE), &identity));
        }
        // And one in the middle of each chosen site's function, which must be noticed.
        for &key in keys.iter().step_by(97) {
            let Ok(site) = engine_sites::code(BASE, Rva(key)) else { continue };
            let rva = site.function + (site.end - site.function) / 2 - BASE;
            let row = (0..word(pe + 4) >> 16).map(|index| table + 40 * index)
                .find(|&row| rva >= word(row + 12) && rva < word(row + 12) + word(row + 8)).unwrap();
            let at = rva - word(row + 12) + word(row + 20);
            let mut damaged = file.clone();
            damaged[at] ^= 0x11;
            let owned = OwnedImage::new(&damaged).unwrap();
            overview(&mut out, &format!("changed in the function of {key:#x}"), &Located::locate_build(&owned.image(BASE), &identity));
        }
        // Cut files are refused or read in the same way.
        for length in [0, 1, 0x40, 0x3ff, 0x1000, file.len() / 2, file.len() - 1] {
            let _ = writeln!(out, "cut to {length}: {}", text(OwnedImage::new(&file[..length]), |_| "ok".into()));
        }
        print!("{out}");
    }
}
