use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: synthetic-recording <out folder> <countries> <years>

Writes a synthetic recording of that many countries over that many game years into a new
folder, beside the synthetic game folder it was written against. Open it with
battleplan --game <out folder> --user <out folder>\\user.";

fn run(args: &[String]) -> Result<PathBuf, String> {
    let [out, countries, years] = args else { return Err(USAGE.into()) };
    let out = PathBuf::from(out);
    let countries: u32 = countries.parse().map_err(|_| USAGE.to_owned())?;
    let years: i32 = years.parse().map_err(|_| USAGE.to_owned())?;
    if out.exists() {
        return Err(format!("{} already exists; name a new folder.", out.display()));
    }
    std::fs::create_dir_all(&out).map_err(|error| format!("{}: {error}", out.display()))?;
    Ok(dashboard_base::test_fixtures::countries_recording(&out, countries, years * 365 * 24))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let started = std::time::Instant::now();
    match run(&args) {
        Ok(path) => {
            let bytes = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            println!("{} ({bytes} bytes, written in {:.1} s)", path.display(), started.elapsed().as_secs_f64());
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("synthetic-recording: {why}");
            ExitCode::FAILURE
        }
    }
}
