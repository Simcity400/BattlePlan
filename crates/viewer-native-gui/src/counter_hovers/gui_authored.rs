
use super::refuse;
use viewer_foundation::tooltip_text::ensure_newlines;
use viewer_foundation::tooltip_text::{TextIcons, Tooltip, displayable, localise};
use content_reader_localisation::localisation::Localisation;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AuthoredKey {
    hash: u64,
    bytes: Vec<u8>,
    bound: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Authored {
    path: String,
    title: Option<AuthoredKey>,
    body: Option<AuthoredKey>,
    refusal: Option<String>,
}

impl Authored {
    pub fn read(element: &content_reader_gui::gui::native::Element, disabled: bool) -> Option<Self> {
        use content_reader_script::localization_binding::FormattedLocalization;
        use content_reader_gui::gui::native::tooltip_hash;
        let common = &element.common;
        let mut out = Self {
            path: element.path.clone(),
            title: None,
            body: None,
            refusal: None,
        };
        if !common.bound_tooltip.is_empty() {
            if !common.context_aware_tooltip
                && common.bound_tooltip.nodes.len() == 1
                && common.bound_tooltip.nodes[0].arguments.is_empty()
                && let FormattedLocalization::Key(key) = &common.bound_tooltip.nodes[0].key
            {
                out.title = Some(AuthoredKey {
                    hash: tooltip_hash(key),
                    bytes: key.clone(),
                    bound: true,
                });
            } else {
                out.refusal =
                    Some("occupied bound/context-aware GUI tooltip form is not supported".into());
            }
            return Some(out);
        }
        if common.tooltip == 0
            && common.delayed_tooltip == 0
            && !(disabled && (common.disabled_tooltip != 0 || common.disabled_tooltip_delayed != 0))
        {
            return None;
        }
        let key = |normal_hash, normal: &[u8], disabled_hash, disabled_key: &[u8]| {
            let (hash, bytes) = if disabled && disabled_hash != 0 {
                (disabled_hash, disabled_key)
            } else {
                (normal_hash, normal)
            };
            (hash != 0).then(|| AuthoredKey {
                hash,
                bytes: bytes.to_vec(),
                bound: false,
            })
        };
        out.title = key(
            common.tooltip,
            &common.tooltip_key,
            common.disabled_tooltip,
            &common.disabled_tooltip_key,
        );
        out.body = key(
            common.delayed_tooltip,
            &common.delayed_tooltip_key,
            common.disabled_tooltip_delayed,
            &common.disabled_tooltip_delayed_key,
        );
        Some(out)
    }

    pub fn fallback(&self, loc: &Localisation, icons: &dyn TextIcons, out: &mut Tooltip) {
        if let Some(reason) = &self.refusal {
            refuse(out, "authored tooltip", format!("{}: {reason}", self.path));
            return;
        }
        for (body, key) in [(false, &self.title), (true, &self.body)] {
            let Some(key) = key else { continue };
            let text = (|| {
                if content_reader_gui::gui::native::tooltip_hash(&key.bytes) != key.hash {
                    return Err(format!(
                        "{} stored tooltip hash does not match its key",
                        self.path
                    ));
                }
                let text_key = std::str::from_utf8(content_reader_parser::parser::c_string(&key.bytes))
                    .map_err(|_| format!("{} tooltip key is not UTF-8", self.path))?;
                if key.bound {
                    localise(loc, text_key, &[]).map(Some)
                } else {
                    Ok(loc.get(text_key).map(|text| {
                        std::str::from_utf8(content_reader_parser::parser::c_string(text.as_bytes()))
                            .expect("a UTF-8 string split at NUL remains UTF-8")
                            .to_owned()
                    }))
                }
            })();
            match text.and_then(|text| text.map(|text| displayable(icons, text)).transpose()) {
                Ok(Some(text)) => {
                    let field = if body { &mut out.body } else { &mut out.title };
                    if key.bound {
                        field.push_str(&text);
                    } else {
                        *field = text;
                    }
                    ensure_newlines(field, 1);
                }
                Ok(None) => (),
                Err(reason) => refuse(out, "authored tooltip", reason),
            }
        }
    }
}
