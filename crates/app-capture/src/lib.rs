use scene_render::{BackdropSpec, GlassTier, Renderer};
use scene_style::Tokens;
use std::path::Path;

pub mod capture;
pub mod present;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Difference {
    pub max: u8,
    pub over: u64,
}

impl Shot {
    pub fn write_png(&self, path: &Path) -> std::io::Result<()> {
        self.png_into(std::fs::File::create(path)?)
    }

    pub fn png_into<W: std::io::Write>(&self, out: W) -> std::io::Result<()> {
        self.encode_png(out, None)
    }

    pub fn png_fast_into<W: std::io::Write>(&self, out: W) -> std::io::Result<()> {
        self.encode_png(out, Some((png::Compression::Fastest, png::Filter::NoFilter)))
    }

    fn encode_png<W: std::io::Write>(&self, out: W, fast: Option<(png::Compression, png::Filter)>) -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::io::BufWriter::new(out);
        let mut e = png::Encoder::new(&mut f, self.width, self.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        if let Some((compression, filter)) = fast {
            e.set_compression(compression);
            e.set_filter(filter);
        }
        let mut w = e.write_header().map_err(std::io::Error::other)?;
        w.write_image_data(&self.rgba).map_err(std::io::Error::other)?;
        w.finish().map_err(std::io::Error::other)?;
        f.flush()
    }

    pub fn from_padded_rows(width: u32, height: u32, stride: usize, bgra: bool, data: &[u8]) -> Shot {
        let row_bytes = (width as usize) * 4;
        let mut rgba = vec![0_u8; row_bytes * (height as usize)];
        for (dst_row, src_row) in rgba.chunks_exact_mut(row_bytes).zip(data.chunks(stride).take(height as usize)) {
            let src = &src_row[..row_bytes];
            if bgra {
                for (dst, px) in dst_row.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                    dst[0] = px[2];
                    dst[1] = px[1];
                    dst[2] = px[0];
                    dst[3] = u8::MAX;
                }
            } else {
                dst_row.copy_from_slice(src);
                for px in dst_row.chunks_exact_mut(4) {
                    px[3] = u8::MAX;
                }
            }
        }
        Shot { width, height, rgba }
    }

    pub fn read_png(path: &Path) -> std::io::Result<Shot> {
        let d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?));
        let mut r = d.read_info().map_err(std::io::Error::other)?;
        let mut buf = vec![0; r.output_buffer_size().unwrap_or(0)];
        let info = r.next_frame(&mut buf).map_err(std::io::Error::other)?;
        buf.truncate(info.buffer_size());
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return Err(std::io::Error::other("picture is not 8-bit RGBA"));
        }
        Ok(Shot { width: info.width, height: info.height, rgba: buf })
    }

    pub fn compare(&self, other: &Shot, threshold: u8) -> Option<Difference> {
        if (self.width, self.height) != (other.width, other.height) {
            return None;
        }
        let mut max = 0u8;
        let mut over = 0u64;
        for (a, b) in self.rgba.chunks_exact(4).zip(other.rgba.chunks_exact(4)) {
            let d = (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
            max = max.max(d);
            if d > threshold {
                over += 1;
            }
        }
        Some(Difference { max, over })
    }

    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Result<Shot, String> {
        let inside = |at: u32, len: u32, max: u32| len > 0 && at.checked_add(len).is_some_and(|end| end <= max);
        if !inside(x, w, self.width) || !inside(y, h, self.height) {
            return Err(format!("crop {x},{y},{w},{h} is not inside the {}x{} picture", self.width, self.height));
        }
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in y..y + h {
            let a = ((row * self.width + x) * 4) as usize;
            rgba.extend_from_slice(&self.rgba[a..a + (w * 4) as usize]);
        }
        Ok(Shot { width: w, height: h, rgba })
    }
}

pub struct Look {
    pub backdrop: BackdropSpec,
    pub tier: GlassTier,
    pub text_gamma: (f32, f32),
    pub glass: scene_style::LiquidGlass,
}

impl Look {
    pub fn dress(&self, renderer: &mut Renderer) {
        renderer.set_backdrop(self.backdrop.clone());
        renderer.set_tier(self.tier);
        renderer.set_text_gamma(self.text_gamma.0, self.text_gamma.1);
        renderer.set_faces(&self.glass);
    }
}

pub fn ctx_revision(mode: scene_style::Mode, scale: f32) -> u64 {
    scene_marks::Key::of(("widget-ctx", mode, scale.to_bits())).0
}

pub fn text_gamma() -> (f32, f32) {
    (scene_render::TEXT_GAMMA[0], scene_render::TEXT_GAMMA[1])
}

pub fn look(tokens: &Tokens) -> Look {
    Look { backdrop: BackdropSpec::ambient(&tokens.backdrop(), tokens.glass_saturation), tier: GlassTier::Full, text_gamma: text_gamma(), glass: tokens.lens }
}

pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let staged = replay_settings::exit::stage_path(path).map_err(|error| format!("{}: {error}", path.display()))?;
    write_atomic_with(&staged, path, |out| {
        use std::io::Write;
        out.write_all(bytes)
    })
}

fn write_atomic_with(staged: &std::path::Path, path: &std::path::Path, write: impl FnOnce(&mut std::io::BufWriter<&std::fs::File>) -> std::io::Result<()>) -> Result<(), String> {
    replay_settings::exit::replace_at(staged, path, write)
        .map(drop)
        .map_err(|error| format!("{}: {error}", path.display()))
}

#[derive(Clone)]
pub struct PngSender {
    tx: std::sync::mpsc::Sender<(std::path::PathBuf, Shot)>,
    queued: std::sync::Arc<std::sync::Mutex<Vec<std::path::PathBuf>>>,
}

impl PngSender {
    pub fn send(&self, path: std::path::PathBuf, shot: Shot) -> Result<(), String> {
        use std::sync::PoisonError;
        self.queued.lock().unwrap_or_else(PoisonError::into_inner).push(path.clone());
        self.tx.send((path, shot)).map_err(|_| "PNG encoder stopped".to_owned())
    }
}

pub struct PngWriter {
    tx: Option<PngSender>,
    queued: std::sync::Arc<std::sync::Mutex<Vec<std::path::PathBuf>>>,
    completed: std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<std::path::PathBuf>>>,
    errors: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<std::path::PathBuf, String>>>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "PNG worker panicked".to_owned())
}

impl PngWriter {
    pub fn new(threads: usize) -> Self {
        use std::collections::{BTreeMap, BTreeSet};
        use std::path::PathBuf;
        use std::sync::{Arc, Mutex, PoisonError, mpsc};
        let (tx, rx) = mpsc::channel::<(PathBuf, Shot)>();
        let rx: Arc<Mutex<mpsc::Receiver<(PathBuf, Shot)>>> = Arc::new(Mutex::new(rx));
        let queued: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let completed: Arc<Mutex<BTreeSet<PathBuf>>> = Arc::default();
        let errors: Arc<Mutex<BTreeMap<PathBuf, String>>> = Arc::default();
        let mut workers = Vec::with_capacity(threads.max(1));
        for at in 0..threads.max(1) {
            let (rx, completed, errors) = (Arc::clone(&rx), Arc::clone(&completed), Arc::clone(&errors));
            if let Ok(handle) = std::thread::Builder::new().name(format!("battleplan png {at}")).spawn(move || {
                let mut bytes = Vec::with_capacity(1 << 20);
                loop {
                    let next = rx.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok((path, shot)) = next else { break };
                    bytes.clear();
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        shot.png_fast_into(&mut bytes)
                            .map_err(|error| error.to_string())
                            .and_then(|()| write_atomic(&path, &bytes))
                    }));
                    match outcome {
                        Ok(Ok(())) => {
                            completed.lock().unwrap_or_else(PoisonError::into_inner).insert(path);
                        }
                        Ok(Err(why)) => {
                            errors.lock().unwrap_or_else(PoisonError::into_inner).insert(path, why);
                        }
                        Err(payload) => {
                            errors.lock().unwrap_or_else(PoisonError::into_inner).insert(path, format!("PNG worker panicked: {}", panic_message(payload.as_ref())));
                        }
                    }
                }
            }) {
                workers.push(handle);
            }
        }
        Self { tx: Some(PngSender { tx, queued: Arc::clone(&queued) }), queued, completed, errors, workers }
    }

    pub fn sender(&self) -> Option<PngSender> {
        self.tx.clone()
    }

    pub fn finish(mut self) -> std::collections::BTreeMap<std::path::PathBuf, String> {
        use std::sync::PoisonError;
        self.tx.take();
        let mut join_error: Option<String> = None;
        for worker in self.workers.drain(..) {
            if let Err(payload) = worker.join()
                && join_error.is_none()
            {
                join_error = Some(format!("PNG worker panicked: {}", panic_message(payload.as_ref())));
            }
        }
        let queued = std::mem::take(&mut *self.queued.lock().unwrap_or_else(PoisonError::into_inner));
        let completed = self.completed.lock().unwrap_or_else(PoisonError::into_inner);
        let mut errors = std::mem::take(&mut *self.errors.lock().unwrap_or_else(PoisonError::into_inner));
        for path in queued {
            if !completed.contains(&path) && !errors.contains_key(&path) {
                errors.insert(path, join_error.clone().unwrap_or_else(|| "PNG worker stopped before writing the picture".to_owned()));
            }
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::Shot;

    #[test]
    fn fast_png_and_padded_rows_preserve_exact_pixels() {
        let stride = 256;
        let mut raw = vec![0x99_u8; stride * 2];
        raw[0..8].copy_from_slice(&[10, 20, 30, 0, 40, 50, 60, 128]);
        raw[stride..stride + 8].copy_from_slice(&[70, 80, 90, 1, 100, 110, 120, 255]);
        let bgra = Shot::from_padded_rows(2, 2, stride, true, &raw);
        assert_eq!(bgra.rgba, vec![30, 20, 10, 255, 60, 50, 40, 255, 90, 80, 70, 255, 120, 110, 100, 255]);
        let rgba = Shot::from_padded_rows(2, 2, stride, false, &raw);
        assert_eq!(rgba.rgba, vec![10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255]);

        let mut encoded = Vec::new();
        bgra.png_fast_into(&mut encoded).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(&encoded));
        let mut reader = decoder.read_info().unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();
        decoded.truncate(info.buffer_size());
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(decoded, bgra.rgba);

        let dir = std::env::temp_dir().join(format!("bp-png-writer-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let out = dir.join("nested").join("shot.png");
        let bad = dir.join("nested").join("is-a-dir");
        std::fs::create_dir_all(&bad).unwrap();
        let writer = super::PngWriter::new(2);
        let tx = writer.sender().unwrap();
        tx.send(out.clone(), bgra.clone()).unwrap();
        tx.send(bad.clone(), bgra.clone()).unwrap();
        drop(tx);
        let errors = writer.finish();
        assert!(!errors.contains_key(&out), "good path succeeded: {errors:?}");
        assert!(errors.contains_key(&bad), "directory target failed cleanly: {errors:?}");
        let siblings: Vec<_> = std::fs::read_dir(dir.join("nested")).unwrap().filter_map(Result::ok).map(|e| e.file_name()).collect();
        assert!(!siblings.iter().any(|n| n.to_string_lossy().ends_with(".tmp")), "no temp files left behind: {siblings:?}");
        let disk = std::fs::read(&out).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(&disk)).read_info().unwrap();
        let mut roundtrip = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut roundtrip).unwrap();
        roundtrip.truncate(info.buffer_size());
        assert_eq!(roundtrip, bgra.rgba);

        // Reconciliation: a queued path that never finishes (e.g. worker crash before completion) is reported as an error.
        let writer = super::PngWriter::new(1);
        let missing = dir.join("nested").join("never-finished.png");
        writer.queued.lock().unwrap().push(missing.clone());
        let errors = writer.finish();
        assert!(errors.contains_key(&missing), "uncompleted queued path must be reported: {errors:?}");

        // Atomic replacement of an existing regular PNG succeeds cleanly and leaves no temp sibling.
        let mut replacement = Vec::new();
        rgba.png_fast_into(&mut replacement).unwrap();
        super::write_atomic(&out, &replacement).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), replacement);
        let siblings: Vec<_> = std::fs::read_dir(dir.join("nested")).unwrap().filter_map(Result::ok).map(|e| e.file_name()).collect();
        assert!(!siblings.iter().any(|n| n.to_string_lossy().ends_with(".tmp")), "no temp files left behind after replacement: {siblings:?}");

        // Pre-existing temporary sibling: exclusive creation fails without deleting or altering either file.
        let existing_tmp = dir.join("nested").join("preexisting.tmp");
        std::fs::write(&existing_tmp, b"keep-temp").unwrap();
        let err = super::write_atomic_with(&existing_tmp, &out, |w| {
            use std::io::Write;
            w.write_all(b"overwrite")
        });
        assert!(err.is_err(), "pre-existing temp sibling must be rejected by exclusive creation");
        assert_eq!(std::fs::read(&existing_tmp).unwrap(), b"keep-temp", "pre-existing temp sibling must not be deleted or overwritten");
        assert_eq!(std::fs::read(&out).unwrap(), replacement, "existing regular PNG must remain intact");
        let _ = std::fs::remove_file(&existing_tmp);

        // Locked stage on Windows: replacing rename fails without deleting the existing regular PNG.
        #[cfg(windows)]
        {
            use std::io::Write;
            use std::os::windows::fs::OpenOptionsExt;
            let locked_tmp = dir.join("nested").join("locked-stage.tmp");
            let mut lock_handle: Option<std::fs::File> = None;
            let err = super::write_atomic_with(&locked_tmp, &out, |w| {
                w.write_all(&encoded)?;
                w.flush()?;
                // Hold the stage without FILE_SHARE_DELETE (0x1 | 0x2 = READ | WRITE) so replacing rename fails.
                lock_handle = Some(std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(&locked_tmp)?);
                Ok(())
            });
            assert!(err.is_err(), "locked stage must fail publication");
            assert_eq!(std::fs::read(&out).unwrap(), replacement, "existing regular PNG must never be deleted when staged rename fails");
            drop(lock_handle);
            let _ = std::fs::remove_file(&locked_tmp);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
