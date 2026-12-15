use crate::feed::{MAX_FEED_BYTES, Release};
use std::{io::Read, sync::Arc, time::Duration};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const FEED_TIMEOUT: Duration = Duration::from_secs(30);
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
const CHUNK: usize = 64 * 1024;
const UNBOUNDED: u64 = isize::MAX as u64;

pub(crate) struct Client {
    agent: ureq::Agent,
}

impl Client {
    pub(crate) fn new(version: &str, allow_loopback_http: bool) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .build();
        let agent = ureq::Agent::config_builder()
            .user_agent(format!("battleplan/{version}"))
            .https_only(!allow_loopback_http)
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_per_read(Some(STALL_TIMEOUT))
            .proxy(ureq::Proxy::try_from_env().or_else(crate::os::system_proxy))
            .tls_config(tls)
            .build()
            .new_agent();
        Self { agent }
    }

    pub(crate) fn feed(&self, url: &str) -> Result<Option<Vec<u8>>, String> {
        let response = self
            .agent
            .get(url)
            .header("Accept", "application/json")
            .config()
            .timeout_global(Some(FEED_TIMEOUT))
            .build()
            .call()
            .map_err(|error| format!("it couldn’t be reached: {error}"))?;
        let status = response.status();
        if status.as_u16() == 404 {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(format!("it answered HTTP {status}"));
        }
        let mut body = response.into_body();
        let held = Body::new("its answer", body.content_length(), MAX_FEED_BYTES)?;
        held.fill(&mut body.as_reader(), |error| format!("its answer was cut off: {error}"), |_, _| {}).map(Some)
    }

    pub(crate) fn package(&self, release: &Release, progress: impl FnMut(u64, Option<u64>)) -> Result<Vec<u8>, String> {
        let response = self
            .agent
            .get(&release.url)
            .header("Accept", "application/octet-stream")
            .call()
            .map_err(|error| format!("the download couldn’t start: {error}"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("the download answered HTTP {status}"));
        }
        let mut body = response.into_body();
        let declared = match (release.bytes, body.content_length()) {
            (Some(feed), Some(sent)) if feed != sent => {
                return Err(format!("the download declares {sent} bytes, not the {feed} its feed declares"));
            }
            (feed, sent) => feed.or(sent),
        };
        let held = Body::new("the download", declared, UNBOUNDED)?;
        held.fill(&mut body.as_reader(), |error| format!("the download was cut off: {error}"), progress)
    }
}

struct Body {
    what: &'static str,
    declared: Option<usize>,
    cap: usize,
    bytes: Vec<u8>,
}

impl Body {
    fn new(what: &'static str, declared: Option<u64>, cap: u64) -> Result<Self, String> {
        let cap = usize::try_from(cap.min(UNBOUNDED)).unwrap_or(isize::MAX as usize);
        let declared = declared
            .map(|declared| {
                usize::try_from(declared)
                    .ok()
                    .filter(|&declared| declared <= cap)
                    .ok_or_else(|| format!("{what} declares {declared} bytes, more than {}", Self::most(cap)))
            })
            .transpose()?;
        Ok(Self { what, declared, cap, bytes: Vec::new() })
    }

    fn most(cap: usize) -> String {
        if cap == isize::MAX as usize {
            "this app can hold".to_owned()
        } else {
            format!("the {cap} bytes it may be")
        }
    }

    fn take(&mut self, chunk: &[u8]) -> Result<(), String> {
        let what = self.what;
        let limit = self.declared.unwrap_or(self.cap);
        let needed = self
            .bytes
            .len()
            .checked_add(chunk.len())
            .filter(|&needed| needed <= limit)
            .ok_or_else(|| match self.declared {
                Some(declared) => format!("{what} ran past the {declared} bytes it declared"),
                None => format!("{what} is larger than {}", Self::most(self.cap)),
            })?;
        if needed > self.bytes.capacity() {
            let grown = needed.max(self.bytes.capacity().saturating_mul(2)).min(limit);
            self.bytes
                .try_reserve_exact(grown - self.bytes.len())
                .map_err(|_| format!("{what} needs more memory than is free"))?;
        }
        self.bytes.extend_from_slice(chunk);
        Ok(())
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        if let Some(declared) = self.declared.filter(|&declared| self.bytes.len() < declared) {
            return Err(format!(
                "{} stopped at {} of the {declared} bytes it declared",
                self.what,
                self.bytes.len()
            ));
        }
        Ok(self.bytes)
    }

    fn fill(
        mut self,
        source: &mut dyn Read,
        cut_off: impl Fn(std::io::Error) -> String,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, String> {
        let total = self.declared.map(|declared| declared as u64);
        let mut chunk = vec![0_u8; CHUNK];
        loop {
            let read = match source.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(cut_off(error)),
            };
            self.take(&chunk[..read])?;
            progress(self.bytes.len() as u64, total);
        }
        self.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::{Body, UNBOUNDED};
    use std::io::{self, Cursor, Read};

    struct BrokenAfter(&'static [u8]);

    impl Read for BrokenAfter {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return Err(io::Error::new(io::ErrorKind::ConnectionReset, "peer reset"));
            }
            let n = self.0.len().min(buf.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    fn read(declared: Option<u64>, cap: u64, source: &mut dyn Read) -> Result<Vec<u8>, String> {
        Body::new("the download", declared, cap)?.fill(source, |error| format!("cut off: {error}"), |_, _| {})
    }

    #[test]
    fn a_body_is_held_to_the_length_it_declares_and_to_its_cap() {
        let mut seen = Vec::new();
        let body = Body::new("the download", Some(6), UNBOUNDED).unwrap();
        let held = body.fill(&mut Cursor::new(b"abcdef"), |error| error.to_string(), |done, total| seen.push((done, total)));
        assert_eq!((held, seen), (Ok(b"abcdef".to_vec()), vec![(6, Some(6))]));
        assert_eq!(read(Some(4), UNBOUNDED, &mut Cursor::new(b"abcdef")), Err("the download ran past the 4 bytes it declared".to_owned()));
        assert_eq!(read(Some(5), UNBOUNDED, &mut Cursor::new(b"abc")), Err("the download stopped at 3 of the 5 bytes it declared".to_owned()));
        assert_eq!(read(None, UNBOUNDED, &mut Cursor::new(b"abcdef")), Ok(b"abcdef".to_vec()));
        assert!(read(Some(u64::MAX), UNBOUNDED, &mut Cursor::new(b"abc")).unwrap_err().contains("more than this app can hold"));
        assert!(read(Some(isize::MAX as u64), UNBOUNDED, &mut Cursor::new(b"abc")).is_err());
        assert_eq!(read(Some(9), 8, &mut Cursor::new(b"abc")), Err("the download declares 9 bytes, more than the 8 bytes it may be".to_owned()));
        assert_eq!(read(None, 8, &mut Cursor::new(b"abcdefghi")), Err("the download is larger than the 8 bytes it may be".to_owned()), "an undeclared body over its cap is refused");
        assert_eq!(read(Some(10), UNBOUNDED, &mut BrokenAfter(b"part")), Err("cut off: peer reset".to_owned()));
    }
}
