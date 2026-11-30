use std::io;
use std::path::Path;

pub fn refuse_overwriting(input: &Path, output: &Path) -> io::Result<()> {
    let Some(written) = identity(output)? else { return Ok(()) };
    match identity(input)? {
        Some(read) if read == written => Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is the input recording {}: it would be overwritten; choose another output", output.display(), input.display()))),
        Some(_) => Ok(()),
        None => Err(io::Error::new(io::ErrorKind::NotFound, format!("the input recording {} does not exist", input.display()))),
    }
}

fn absent(error: io::Error) -> io::Result<Option<(u64, u64)>> {
    if error.kind() == io::ErrorKind::NotFound { Ok(None) } else { Err(error) }
}

#[cfg(windows)]
fn identity(path: &Path) -> io::Result<Option<(u64, u64)>> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle};
    let opened = std::fs::OpenOptions::new().access_mode(0).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path);
    let file = match opened {
        Ok(file) => file,
        Err(error) => return absent(error),
    };
    // SAFETY: the information struct is plain data that the call fills; zero is a valid starting value.
    let mut information: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open for the life of `file` and the out-pointer is a correctly sized local.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Some((u64::from(information.dwVolumeSerialNumber), (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow))))
}

#[cfg(unix)]
fn identity(path: &Path) -> io::Result<Option<(u64, u64)>> {
    use std::os::unix::fs::MetadataExt;
    match std::fs::metadata(path) {
        Ok(metadata) => Ok(Some((metadata.dev(), metadata.ino()))),
        Err(error) => absent(error),
    }
}

#[cfg(test)]
mod tests {
    use super::refuse_overwriting;

    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_output_that_is_the_input_file_under_any_name_is_refused_by_name() {
        let dir = Scratch(std::env::temp_dir().join(format!("platform-same-file-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&dir.0);
        std::fs::create_dir_all(dir.0.join("sub")).unwrap();
        let input = dir.0.join("stand-in.battleplan");
        std::fs::write(&input, b"a temporary stand-in for a recording").unwrap();
        let linked = dir.0.join("linked.png");
        std::fs::hard_link(&input, &linked).unwrap();
        let mut names = vec![input.clone(), dir.0.join("sub").join("..").join("stand-in.battleplan"), dir.0.join(".").join("stand-in.battleplan"), linked];
        if cfg!(windows) {
            names.push(dir.0.join("STAND-IN.BATTLEPLAN"));
        }
        for name in &names {
            let refused = refuse_overwriting(&input, name).expect_err(&format!("{} names the input", name.display()));
            assert!(refused.to_string().contains(&name.display().to_string()), "the refusal names the output: {refused}");
        }
        let other = dir.0.join("other.png");
        std::fs::write(&other, b"another file").unwrap();
        refuse_overwriting(&input, &other).expect("another file may be written");
        refuse_overwriting(&input, &dir.0.join("new.png")).expect("a file that does not exist yet may be written");
        assert_eq!(std::fs::read(&input).unwrap(), b"a temporary stand-in for a recording");
    }
}
