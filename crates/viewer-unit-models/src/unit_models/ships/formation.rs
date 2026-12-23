use std::{collections::BTreeMap, io};

use content_reader_parser::{Diagnostic, DiagnosticKind, parser};
use content_reader_script::native;

pub(super) const FILE: &str = "gfx/naval_combat.txt";

pub(super) struct Config {
    name: Vec<u8>,
    scale: f32,
}

impl Config {
    pub(super) fn read(bytes: &[u8], warnings: &mut Vec<Diagnostic>) -> Self {
        let mut config = Self { name: Vec::new(), scale: 1.0 };
        let mut reports = BTreeMap::<Diagnostic, usize>::new();
        let mut report = |kind, reason| *reports.entry((kind, reason)).or_default() += 1;
        let read = native::read(bytes, native::Mode::KeepMark, native::Top::Persistent(()), None, &mut |(), field| {
            let mut misread = |what: &str| {
                report(DiagnosticKind::Misread, format!("line {}: {:?}: {what}", field.key.line, String::from_utf8_lossy(field.key.c_str())));
            };
            match field.keyword().as_deref() {
                Some(b"naval_formation") => {
                    config.name = parser::read_string(&field.value.text).to_vec();
                    if field.value.c_str().contains(&b'\n') {
                        misread("newline stored as Unreadable String");
                        return native::Shape::Skip;
                    }
                    native::Shape::One
                }
                Some(b"naval_formation_scale") => match content_reader_parser::crt::scan_f32(&field.value.text) {
                    Some(scale) => {
                        config.scale = scale;
                        native::Shape::One
                    }
                    None => {
                        misread("no float stored, previous value retained");
                        if field.skips_block() { native::Shape::Skip } else { native::Shape::One }
                    }
                },
                _ => native::Shape::Skip,
            }
        });
        for misread in read.misreads {
            report(misread.kind, format!("line {}: {}", misread.line, misread.what));
        }
        warnings.extend(reports.into_iter().map(|((kind, reason), count)| (kind, format!("{FILE}: {count} reader reports: {reason}"))));
        config
    }

    pub(super) fn formation(&self) -> io::Result<(String, f32)> {
        let invalid = |why: String| io::Error::new(io::ErrorKind::InvalidData, format!("{FILE}: 1 refused {why}"));
        let name = parser::text(&self.name).map_err(|why| invalid(format!("naval_formation: {why}")))?;
        if !self.scale.is_finite() {
            return Err(invalid(format!("naval_formation_scale: non-finite stored value {}", self.scale)));
        }
        Ok((name.to_owned(), self.scale))
    }
}
