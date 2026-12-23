//! The Rust side of `hashes.py`. `gather LIST OUT` mounts and tells what had to be read; `craft ROWS FILE` writes a file
//! of content hashes with any rows.
use content_reader_layers as layers;
use std::{fmt::Write as _, fs, path::Path};

fn told(out: &mut String, list: &[&str]) {
    let options = layers::GatherOptions { game_dir: list[0].into(), user_dir: list[1].into(), cache_dir: list[2].into(), dlc_order: None };
    match layers::gather(&options) {
        Err(error) => writeln!(out, "refused {}", error.to_string().replace(r"\\?\", "")).unwrap(),
        Ok(found) => {
            let hex = |hash: &[u8; 32]| hash.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
            writeln!(out, "vanilla {}", hex(&found.vanilla_hash)).unwrap();
            for dlc in &found.dlc { writeln!(out, "dlc {} {}", dlc.id, hex(&dlc.hash)).unwrap(); }
            for one in &found.mods { writeln!(out, "mod {} {}", one.id, hex(&one.hash)).unwrap(); }
            let stats = &found.stats;
            writeln!(out, "files {} bytes {} read {} {} known {} unsaved {:?}", stats.files, stats.bytes, stats.files_read, stats.bytes_read, stats.cache_hits, stats.cache_unsaved.is_some()).unwrap();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let input = fs::read_to_string(&args[1]).unwrap();
    if args[0] == "craft" {
        let (mut rows, mut count) = (Vec::new(), 0u64);
        for line in input.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            let key = parts[0].replace('|', "\0");
            rows.extend((key.len() as u32).to_le_bytes());
            rows.extend(key.as_bytes());
            rows.push(parts[1].parse().unwrap());
            for word in &parts[2..7] { rows.extend(word.parse::<u64>().unwrap().to_le_bytes()); }
            rows.extend((0..32).map(|at| u8::from_str_radix(&parts[7][at * 2..at * 2 + 2], 16).unwrap()));
            count += 1;
        }
        let body = [&count.to_le_bytes()[..], &rows].concat();
        let key = blake3::hash(&[&14u64.to_le_bytes()[..], b"content hashes"].concat());
        fs::write(&args[2], [&b"BPCACHE\x01"[..], &4u32.to_le_bytes(), key.as_bytes(), blake3::hash(&body).as_bytes(), &body].concat()).unwrap();
        return;
    }
    let mut out = String::new();
    for line in input.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        writeln!(out, "== {}", parts[3]).unwrap();
        if parts[3] == "held" {
            // As another program that is saving just then.
            let turn = fs::File::create(Path::new(parts[2]).join("content-hashes.lock")).unwrap();
            turn.lock().unwrap();
            told(&mut out, &parts);
            told(&mut out, &parts);
            writeln!(out, "saved {}", Path::new(parts[2]).join("content-hashes-v4.bin").exists()).unwrap();
            turn.unlock().unwrap();
        }
        told(&mut out, &parts);
    }
    fs::write(&args[2], out).unwrap();
}
