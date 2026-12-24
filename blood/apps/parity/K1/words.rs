use engine_executable::{executable_tables, fixed_tokens::{FixedToken, check}};
use std::{error::Error, fmt::Write as _, path::Path};

pub fn run(game: &str, out: &str) -> Result<(), Box<dyn Error>> {
    executable_tables::initialize_executable(Path::new(game))?;
    let mut text = String::new();
    for &token in FixedToken::ALL {
        match check(token) {
            Ok(id) => writeln!(text, "{id} proven")?,
            Err(why) => writeln!(text, "{} {why}", token.id())?,
        }
    }
    std::fs::write(out, text)?;
    Ok(())
}
