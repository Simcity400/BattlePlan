mod answer;
mod cases;
mod form;
mod recorded;
mod scene;
mod writers;

use std::io;

const USAGE: &str = "parity-v1 cases RECORDING RUN FIRST HOURS SEED CASE [--writers NAME,..]\nparity-v1 answer CASE OUT [--show TABLE:FROM:TO] [--times FILE]\nparity-v1 scene SCENE CASE TOLD\nparity-v1 both RECORDING RUN FIRST HOURS SEED CASE OUT [--writers NAME,..] [--show TABLE:FROM:TO]\nparity-v1 runs RECORDING\nparity-v1 define RECORDING OUT";

fn main() -> io::Result<()> {
    let mut words: Vec<String> = std::env::args().skip(1).collect();
    let mut option = |name: &str| {
        let at = words.iter().position(|word| word == name)?;
        words.remove(at);
        Some(words.remove(at))
    };
    let (chosen, show, times) = (option("--writers"), option("--show"), option("--times"));
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["cases", recording, run, first, hours, seed, case] => {
            let number = |word: &str| word.parse::<i64>().map_err(io::Error::other);
            cases::write(recording, number(run)? as u32, number(first)? as i32, number(hours)? as i32, number(seed)? as u64, chosen.as_deref(), case).map(drop)
        }
        ["both", recording, run, first, hours, seed, case, out] => {
            let number = |word: &str| word.parse::<i64>().map_err(io::Error::other);
            let definitions = cases::write(recording, number(run)? as u32, number(first)? as i32, number(hours)? as i32, number(seed)? as u64, chosen.as_deref(), case)?;
            answer::write(case, out, show.as_deref(), times.as_deref(), false, Some(definitions))
        }
        ["answer", case, out] => answer::write(case, out, show.as_deref(), times.as_deref(), false, None),
        ["scene", scene, case, told] => {
            scene::write(scene, case)?;
            answer::write(case, told, None, None, true, None)
        }
        ["runs", recording] => recorded::print_runs(recording),
        ["define", recording, out] => cases::define(recording, out),
        _ => Err(io::Error::other(USAGE)),
    }
}
