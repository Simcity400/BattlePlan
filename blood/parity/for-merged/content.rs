use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use content_reader_events::events::LazyEvents;
use content_reader_key_names::key_name_products::shared_key_names;
use content_reader_layers::{GatherOptions, gather};
use content_reader_politics::power_balance;
use content_reader_script::{modifiers, scope_tables};
use engine_executable::executable_tables;

fn names_in(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut rest = bytes;
    let mut found = Vec::new();
    while let Some((length, behind)) = rest.split_first_chunk::<4>() {
        let (name, after) = behind.split_at(u32::from_le_bytes(*length) as usize);
        found.push(name.to_vec());
        rest = after;
    }
    found
}

fn spread(what: &str, mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    format!("{what}: {:.1} [{:.1}, {:.1}] us\n", times[times.len() / 2], times[0], times[times.len() - 1])
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ids = names_in(&std::fs::read(&args[3]).expect("the names of the events"));
    let rounds: usize = args[4].parse().expect("a count");
    let tables = executable_tables::installed(std::path::Path::new(&args[0])).expect("the tables of the program").tables;
    let told = scope_tables(Some(tables), || {
        let options = GatherOptions { game_dir: args[0].clone().into(), user_dir: PathBuf::from(&args[1]), cache_dir: PathBuf::from(&args[2]), dlc_order: None };
        let layers = Arc::new(gather(&options).expect("the layers").layers);
        let names = shared_key_names(&layers, content_reader_defines::defines::read).expect("the names");
        let registry = |key: &[u8]| modifiers::registered(key, Some(&names));
        let (mut index, mut alone, mut ahead, mut balances, mut found) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0);
        let since = |start: Instant| start.elapsed().as_secs_f64() * 1e6;
        for _ in 0..rounds {
            for (all, times) in [(false, &mut alone), (true, &mut ahead)] {
                let events = LazyEvents::new(Arc::clone(&layers), |layers| shared_key_names(layers, content_reader_defines::defines::read));
                let start = Instant::now();
                let _ = events.is_hidden(&ids[0]);
                index.push(since(start));
                let start = Instant::now();
                if all {
                    events.prefetch(ids.iter().map(Vec::as_slice), &AtomicBool::new(false));
                }
                for id in &ids {
                    found += usize::from(events.get(id).is_ok());
                }
                times.push(since(start));
            }
            let start = Instant::now();
            let database = power_balance::read(&layers, &registry).expect("the balances");
            balances.push(since(start));
            found += database.notes.len();
        }
        spread("index of the events", index) + &spread("events one by one", alone) + &spread("events read ahead", ahead) + &spread("balances of power", balances) + &format!("{found} found\n")
    });
    std::fs::write(&args[5], told).expect("the answer is written");
}
