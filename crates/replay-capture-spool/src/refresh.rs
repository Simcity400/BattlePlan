use std::{
    fs, io,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const DIRECTORY: &str = "refresh-requests";

pub fn request(session: &Path, check: impl Fn() -> Result<(), String>) -> Result<(), String> {
    check()?;
    let token = format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_nanos()
    );
    let folder = session.join(DIRECTORY);
    match fs::create_dir(&folder) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.to_string()),
    }
    let ack = folder.join(format!("{token}.ack"));
    let request = folder.join(format!("{token}.request"));
    let temporary = folder.join(format!("{token}.tmp"));
    fs::write(&temporary, &token).map_err(|error| error.to_string())?;
    if let Err(error) = fs::rename(&temporary, &request) {
        let _ = fs::remove_file(&temporary);
        return Err(error.to_string());
    }
    let published = Instant::now();
    let result = loop {
        if let Err(error) = check() {
            break Err(error);
        }
        if fs::read_to_string(&ack).is_ok_and(|text| text.trim() == token) {
            break Ok(());
        }
        if published.elapsed() >= Duration::from_secs(30) {
            break Err("the collector did not acknowledge the refresh request".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let _ = fs::remove_file(&request);
    let _ = fs::remove_file(&ack);
    result
}

#[derive(Default)]
pub struct Requests {
    accepted: Vec<(String, bool)>,
}

impl Requests {
    pub fn poll(&mut self, session: &Path, mut accept: impl FnMut()) -> io::Result<()> {
        let directory = session.join(DIRECTORY);
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.accepted.clear();
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let mut tokens = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension() == Some(std::ffi::OsStr::new("request")) {
                let token = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
                tokens.push(token.to_owned());
            }
        }
        self.accepted.retain(|(token, _)| tokens.contains(token));
        let mut removal_error = None;
        for token in tokens {
            let at = match self.accepted.iter().position(|(known, _)| *known == token) {
                Some(at) => at,
                None => {
                    accept();
                    self.accepted.push((token.clone(), false));
                    self.accepted.len() - 1
                }
            };
            let just_acknowledged = !self.accepted[at].1;
            if just_acknowledged {
                fs::write(directory.join(format!("{token}.ack")), token.as_bytes())?;
                self.accepted[at].1 = true;
            }
            match fs::remove_file(directory.join(format!("{token}.request"))) {
                Err(error) if just_acknowledged && error.kind() != io::ErrorKind::NotFound => {
                    removal_error.get_or_insert(error);
                }
                _ => {}
            }
        }
        removal_error.map_or(Ok(()), Err)
    }
}
