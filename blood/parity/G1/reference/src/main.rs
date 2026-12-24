mod answers;
mod catalogue;
mod cost;
mod disk;
mod documents;
mod listed;
mod old;
mod pure;
mod random;
mod scripts;
mod tell;

const USAGE: &str = "make FOLDER SEED COUNT | documents FOLDER | app FOLDER | pure SEED COUNT | listed FOLDER | events FOLDER | disk FOLDER NEW | cost FOLDER small|middle|large  [--only WORD] [--full] [--to FILE]";

pub struct Sheet {
    out: String,
    only: Option<String>,
    full: bool,
    pub count: usize,
}

impl Sheet {
    pub fn tell(&mut self, key: &str, text: &str) {
        self.count += 1;
        if self.only.as_ref().is_some_and(|only| !key.contains(only.as_str())) {
            return;
        }
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for byte in text.bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.out.push_str(&format!("{key}\t{}\t{hash:016x}\n", text.len()));
        if self.full {
            for line in text.split('\n') {
                self.out.push_str(&format!("  {line}\n"));
            }
        }
    }
}

fn main() {
    ::catalogue::install(&catalogue_native::REGISTRY);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let behind = |word: &str| args.iter().position(|arg| arg == word).and_then(|at| args.get(at + 1)).cloned();
    let mut sheet = Sheet { out: String::new(), only: behind("--only"), full: args.iter().any(|arg| arg == "--full"), count: 0 };
    let whole = |at: usize| args.get(at).and_then(|word| word.parse::<u64>().ok()).expect(USAGE);
    match args.first().map(String::as_str) {
        Some("make") => scripts::make(std::path::Path::new(&args[1]), whole(2), whole(3)),
        Some("documents") => documents::answer(std::path::Path::new(&args[1]), &mut sheet),
        Some("app") => answers::answer(std::path::Path::new(&args[1]), &mut sheet),
        Some("disk") => disk::answer(std::path::Path::new(&args[1]), std::path::Path::new(&args[2]), &mut sheet),
        Some("pure") => pure::answer(whole(1), whole(2), &mut sheet),
        Some("events") => answers::events(std::path::Path::new(&args[1]), &mut sheet),
        Some("listed") => listed::answer(std::path::Path::new(&args[1]), &mut sheet),
        Some("cost") => return cost::tell(std::path::Path::new(&args[1]), &args[2]),
        _ => panic!("{USAGE}"),
    }
    if args.first().is_some_and(|word| word == "make") {
        return;
    }
    let path = behind("--to").unwrap_or_else(|| "answers.txt".to_owned());
    std::fs::write(path, &sheet.out).unwrap();
    println!("{} answers", sheet.count);
}
