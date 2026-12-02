use std::ffi::OsString;
use std::io::{Read, Write};
use std::process::{Command, Stdio};

pub const MAX_FEED_BYTES: u64 = 4 * 1024 * 1024;
const COPY_CHUNK: usize = 64 * 1024;
const STDERR_LIMIT: usize = 8 * 1024;

pub trait Transport: Send + Sync {
    fn get_feed(&self, url: &str) -> Result<Vec<u8>, String>;
    fn download_into(&self, url: &str, expected_bytes: u64, dest: &mut dyn Write, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String>;
}

pub fn copy_bounded(
    source: &mut dyn Read,
    dest: &mut dyn Write,
    max_bytes: u64,
    exact: bool,
    what: &str,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<u64, String> {
    let mut written = 0_u64;
    let mut buffer = vec![0_u8; COPY_CHUNK];
    loop {
        let read = source.read(&mut buffer).map_err(|error| format!("{what} was interrupted: {error}"))?;
        if read == 0 {
            break;
        }
        let next = written.saturating_add(read as u64);
        if next > max_bytes {
            return Err(format!("{what} ran past the {max_bytes} bytes it declared"));
        }
        dest.write_all(&buffer[..read]).map_err(|error| format!("{what} couldn’t be written: {error}"))?;
        written = next;
        progress(written, max_bytes);
    }
    if exact && written < max_bytes {
        return Err(format!("{what} stopped at {written} of the {max_bytes} bytes it declared"));
    }
    dest.flush().map_err(|error| format!("{what} couldn’t be flushed: {error}"))?;
    Ok(written)
}

pub struct CurlTransport {
    program: OsString,
    user_agent: String,
}

struct Request<'a> {
    url: &'a str,
    accept: &'a str,
    max_time: Option<&'a str>,
    max_bytes: u64,
    exact: bool,
    what: &'a str,
}

impl CurlTransport {
    pub fn new(version: &str) -> Self {
        Self::with_program("curl", version)
    }

    pub fn with_program(program: impl Into<OsString>, version: &str) -> Self {
        Self { program: program.into(), user_agent: format!("battleplan/{version}") }
    }

    fn stream(&self, request: Request<'_>, dest: &mut dyn Write, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
        let Request { url, accept, max_time, max_bytes, exact, what } = request;
        if !url.starts_with("https://") {
            return Err(format!("{what} URL {url} is not HTTPS"));
        }
        let mut command = Command::new(&self.program);
        command.args([
            "--proto", "=https",
            "--proto-redir", "=https",
            "--tlsv1.2",
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--connect-timeout", "30",
            "--user-agent", &self.user_agent,
            "--header", &format!("Accept: {accept}"),
        ]);
        if let Some(limit) = max_time {
            command.args(["--max-time", limit]);
        } else {
            command.args(["--speed-limit", "1", "--speed-time", "60"]);
        }
        command.arg("--").arg(url).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| format!("curl couldn’t start to fetch {what}: {error}"))?;
        let mut stdout = child.stdout.take().ok_or_else(|| format!("curl opened no output stream for {what}"))?;
        let stderr = child.stderr.take();
        let errors = std::thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(err) = stderr {
                let _ = err.take(STDERR_LIMIT as u64).read_to_end(&mut text);
            }
            String::from_utf8_lossy(&text).trim().to_owned()
        });
        let copied = copy_bounded(&mut stdout, dest, max_bytes, exact, what, progress);
        drop(stdout);
        if copied.is_err() {
            let _ = child.kill();
        }
        let status = child.wait();
        let detail = errors.join().unwrap_or_default();
        if let Err(error) = copied {
            if !detail.is_empty() {
                return Err(format!("{error} ({detail})"));
            }
            return Err(error);
        }
        match status {
            Ok(exit) if exit.success() => Ok(()),
            Ok(exit) if !detail.is_empty() => Err(format!("{what} transfer failed: {detail} (exit {})", exit.code().unwrap_or(-1))),
            Ok(exit) => Err(format!("{what} transfer failed (exit {})", exit.code().unwrap_or(-1))),
            Err(error) => Err(format!("{what} transfer couldn’t be waited on: {error}")),
        }
    }
}

impl Transport for CurlTransport {
    fn get_feed(&self, url: &str) -> Result<Vec<u8>, String> {
        let mut body = Vec::new();
        self.stream(
            Request { url, accept: "application/json", max_time: Some("30"), max_bytes: MAX_FEED_BYTES, exact: false, what: "the update feed" },
            &mut body,
            &mut |_, _| {},
        )?;
        Ok(body)
    }

    fn download_into(&self, url: &str, expected_bytes: u64, dest: &mut dyn Write, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
        self.stream(
            Request { url, accept: "application/octet-stream", max_time: None, max_bytes: expected_bytes, exact: true, what: "the update download" },
            dest,
            progress,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{CurlTransport, Transport, copy_bounded};
    use std::io::{self, Cursor, Read};

    struct BrokenAfter {
        data: &'static [u8],
        pos: usize,
    }

    impl Read for BrokenAfter {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.pos < self.data.len() {
                let n = (self.data.len() - self.pos).min(buf.len());
                buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
                self.pos += n;
                Ok(n)
            } else {
                Err(io::Error::new(io::ErrorKind::ConnectionReset, "peer reset"))
            }
        }
    }

    #[test]
    fn non_https_urls_are_refused_before_starting_transport() {
        let transport = CurlTransport::with_program("nonexistent-curl-binary-for-test", "0.2.0");
        assert!(transport.get_feed("http://example.invalid/latest-linux.json").unwrap_err().contains("not HTTPS"));
        let mut sink = Vec::new();
        assert!(transport.download_into("file:///etc/passwd", 4, &mut sink, &mut |_, _| {}).unwrap_err().contains("not HTTPS"));
        assert!(transport.get_feed("https://example.invalid/latest-linux.json").unwrap_err().contains("curl couldn’t start"));
    }

    #[test]
    fn bounded_copy_stops_oversized_and_truncated_transfers_and_reports_progress() {
        let mut out = Vec::new();
        let mut seen = Vec::new();
        let count = copy_bounded(&mut Cursor::new(b"hello world"), &mut out, 11, true, "the update", &mut |done, total| seen.push((done, total))).unwrap();
        assert_eq!((count, out.as_slice(), seen.as_slice()), (11, &b"hello world"[..], &[(11, 11)][..]));

        let mut short = Vec::new();
        assert!(copy_bounded(&mut Cursor::new(b"hi"), &mut short, 11, true, "the update", &mut |_, _| {}).unwrap_err().contains("stopped at 2 of the 11 bytes"));

        let mut over = Vec::new();
        assert!(copy_bounded(&mut Cursor::new(b"hello world!"), &mut over, 11, true, "the update", &mut |_, _| {}).unwrap_err().contains("ran past the 11 bytes"));

        let mut broken = Vec::new();
        let mut reader = BrokenAfter { data: b"part", pos: 0 };
        assert!(copy_bounded(&mut reader, &mut broken, 10, true, "the update", &mut |_, _| {}).unwrap_err().contains("interrupted"));
    }
}
