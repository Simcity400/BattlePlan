use std::ffi::OsString;
use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, Stdio};

const SHOW_ITEMS: [&str; 6] = [
    "--session",
    "--print-reply",
    "--reply-timeout=5000",
    "--dest=org.freedesktop.FileManager1",
    "/org/freedesktop/FileManager1",
    "org.freedesktop.FileManager1.ShowItems",
];

pub fn reveal(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(format!("{} is not a full path", path.display()));
    }
    let shown = match finished("dbus-send", &show_items(path)) {
        Ok(()) => return Ok(()),
        Err(why) => why,
    };
    let folder = path.parent().unwrap_or(path);
    let mut opener = Command::new("xdg-open");
    opener.arg(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    match opener.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
            Ok(())
        }
        Err(error) => Err(format!(
            "{} could not be shown: the file manager did not answer ({shown}), and xdg-open could not start to open {}: {error}",
            path.display(),
            folder.display()
        )),
    }
}

pub fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

pub fn show_items(path: &Path) -> Vec<OsString> {
    SHOW_ITEMS
        .iter()
        .map(OsString::from)
        .chain([OsString::from(format!("array:string:{}", file_uri(path))), OsString::from("string:")])
        .collect()
}

fn finished(program: &str, arguments: &[OsString]) -> Result<(), String> {
    let output = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("{program} could not start: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(format!("{program} {}: {}", output.status, said.trim()))
}

#[cfg(test)]
mod tests {
    use super::{file_uri, reveal, show_items};
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    #[test]
    fn a_path_becomes_a_file_uri_byte_for_byte() {
        let path = Path::new(OsStr::from_bytes(b"/home/invented user/Campaign, part 2/\xc3\xa9t\xe9 #1.battleplan"));
        assert_eq!(
            file_uri(path),
            "file:///home/invented%20user/Campaign%2C%20part%202/%C3%A9t%E9%20%231.battleplan"
        );
    }

    #[test]
    fn the_file_manager_is_asked_to_show_exactly_one_item() {
        let arguments = show_items(Path::new("/srv/recordings/a,b.battleplan"));
        let text: Vec<_> = arguments.iter().map(|argument| argument.to_str().unwrap()).collect();
        assert_eq!(
            text,
            [
                "--session",
                "--print-reply",
                "--reply-timeout=5000",
                "--dest=org.freedesktop.FileManager1",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowItems",
                "array:string:file:///srv/recordings/a%2Cb.battleplan",
                "string:",
            ]
        );
    }

    #[test]
    fn a_relative_path_is_refused_by_name() {
        assert_eq!(reveal(Path::new("recordings/a.battleplan")), Err("recordings/a.battleplan is not a full path".to_owned()));
    }
}
