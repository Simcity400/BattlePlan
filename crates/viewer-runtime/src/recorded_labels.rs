use content_reader_layers::ResolvedLayers;
use content_reader_localisation::localisation::Localisation;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Unavailable(String),
    Unmatched,
    Ambiguous(usize),
    Localisation(String),
}

impl Refusal {
    fn reason(&self, recorded: &str, display: &str, what: &str) -> String {
        match self {
            Self::Unavailable(reason) => format!(
                "{what} is text the game stored in {recorded} without its key, and the {recorded} localisation that would recover its key for {display} is unavailable: {reason}"
            ),
            Self::Unmatched => format!(
                "{what} is text the game stored in {recorded} without its key, and no {recorded} localisation key renders to it, so it cannot show in {display}"
            ),
            Self::Ambiguous(count) => format!(
                "{what} is text the game stored in {recorded} without its key, and {count} {recorded} localisation readings render to it with different {display} texts"
            ),
            Self::Localisation(reason) => {
                format!("{what} cannot show its recovered {display} localisation: {reason}")
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct LabelIndex {
    by_text: HashMap<String, Vec<String>>,
}

impl LabelIndex {
    pub fn new(recorded: &Localisation) -> Self {
        let mut by_text: HashMap<String, Vec<String>> = HashMap::new();
        for (key, _) in recorded.iter() {
            if let Ok(text) = recorded.localise(key.as_bytes())
                && !text.is_empty()
            {
                by_text.entry(text).or_default().push(key.to_owned());
            }
        }
        Self { by_text }
    }

    pub fn recover(&self, label: &str, display: &Localisation) -> Result<String, Refusal> {
        let whole = self.recover_text(label, display);
        let (icon, text) = label.split_at(icon_prefix(label));
        if icon.is_empty() {
            return whole;
        }
        let prefixed = if text.is_empty() {
            Ok(label.to_owned())
        } else {
            self.recover_text(text, display)
                .map(|text| format!("{icon}{text}"))
        };
        match (whole, prefixed) {
            (Ok(whole), Ok(prefixed)) if whole == prefixed => Ok(whole),
            (Ok(_), Ok(_)) => Err(Refusal::Ambiguous(2)),
            (Err(Refusal::Ambiguous(count)), _) | (_, Err(Refusal::Ambiguous(count))) => {
                Err(Refusal::Ambiguous(count))
            }
            (Ok(text), Err(_)) | (Err(_), Ok(text)) => Ok(text),
            (Err(refusal), Err(_)) => Err(refusal),
        }
    }

    fn recover_text(&self, label: &str, display: &Localisation) -> Result<String, Refusal> {
        let keys = self.by_text.get(label).ok_or(Refusal::Unmatched)?;
        let mut shown: Option<String> = None;
        for key in keys {
            let text = display
                .localise_bytes(key.as_bytes(), &[])
                .map_err(|error| Refusal::Localisation(error.to_string()))?;
            let text = String::from_utf8(text).map_err(|_| Refusal::Unmatched)?;
            match &shown {
                Some(first) if *first != text => return Err(Refusal::Ambiguous(keys.len())),
                Some(_) => {}
                None => shown = Some(text),
            }
        }
        shown.ok_or(Refusal::Unmatched)
    }
}

fn icon_prefix(label: &str) -> usize {
    let Some(body) = label.strip_prefix('\u{13}') else {
        return 0;
    };
    let mut end = 1;
    for (count, character) in body.chars().enumerate() {
        if count == 128 {
            return end;
        }
        end += character.len_utf8();
        if !(character.is_ascii_alphanumeric() || character == '_' || character == '|') {
            return end;
        }
    }
    end
}

pub struct RecordedLabels {
    language: String,
    index: Result<Option<LabelIndex>, String>,
}

impl RecordedLabels {
    pub fn prepare(language: String, display: &str, layers: &ResolvedLayers) -> Self {
        let index = if display == language {
            Ok(None)
        } else {
            content_reader_localisation::localisation::read(layers, &language)
                .map(|recorded| Some(LabelIndex::new(&recorded)))
                .map_err(|error| error.to_string())
        };
        Self { language, index }
    }

    pub fn from_localisation(recorded: &Localisation) -> Self {
        Self {
            language: recorded.language.clone(),
            index: Ok(Some(LabelIndex::new(recorded))),
        }
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    pub fn text(&self, display: &Localisation, bytes: &[u8], what: &str) -> Result<String, String> {
        if bytes.is_empty() || display.language == self.language {
            return dashboard_text::scripted_text::stored_text(
                display,
                &self.language,
                bytes,
                what,
            );
        }
        let label = std::str::from_utf8(bytes).map_err(|_| format!("{what} is not UTF-8"))?;
        match &self.index {
            Ok(Some(index)) => index.recover(label, display),
            Ok(None) => Err(Refusal::Unavailable(format!(
                "it was prepared for {} only",
                self.language
            ))),
            Err(reason) => Err(Refusal::Unavailable(reason.clone())),
        }
        .map_err(|refusal| refusal.reason(&self.language, &display.language, what))
    }
}

