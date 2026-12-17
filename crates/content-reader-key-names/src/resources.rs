
use content_reader_parser::{Diagnostic, DiagnosticKind, coverage::Gap, crt::{Scanned, scan_i32}, fields::invalid};
use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_script::{modifiers, native::{self, Shape}};
use std::io;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resource {
    pub token: String,
    pub icon_frame: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resources {
    pub declarations: Vec<Resource>,
    numbered: usize,
    gaps: Vec<Gap>,
}

impl Resources {
    pub fn new(declarations: Vec<Resource>) -> Self {
        Self {
            numbered: declarations.len(),
            declarations,
            gaps: Vec::new(),
        }
    }

    pub fn numbered(&self) -> &[Resource] {
        &self.declarations[..self.numbered]
    }

    pub fn gap(&self) -> Option<&Gap> {
        self.gaps.first()
    }

    pub fn declaration(&self, token: &str, ordinal: u32) -> Result<Option<&Resource>, &Gap> {
        let found = ordinal.checked_sub(1).and_then(|index| {
            self.numbered()
                .iter()
                .filter(|resource| resource.token == token)
                .nth(index as usize)
        });
        match (found, self.gap()) {
            (Some(resource), _) => Ok(Some(resource)),
            (None, Some(gap)) if ordinal > 0 => Err(gap),
            (None, _) => Ok(None),
        }
    }
}

pub fn parse(input: &[u8]) -> io::Result<Vec<Resource>> {
    match parse_file(input) {
        (resources, _, None) => Ok(resources),
        (_, _, Some((_, why))) => Err(invalid(why)),
    }
}

type FileRead = (
    Vec<Resource>,
    Vec<Diagnostic>,
    Option<(DiagnosticKind, String)>,
);

fn parse_file(input: &[u8]) -> FileRead {
    #[derive(Clone, Copy)]
    enum Node {
        File,
        Resources,
        Resource,
        Modifier(modifiers::Node),
    }
    let mut undecided = Vec::new();
    let mut started = 0_usize;
    let mut stop: Option<(usize, DiagnosticKind, String)> = None;
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Node::File),
        None,
        &mut |node, field| {
            let shape = match node {
                Node::File if field.keyword_is("resources") => Shape::Object(Node::Resources),
                Node::File => Shape::Skip,
                Node::Resources => {
                    started += 1;
                    Shape::Object(Node::Resource)
                }
                Node::Resource => match field.keyword().as_deref() {
                    Some(b"icon_frame" | b"cic" | b"convoys") => Shape::One,
                    Some(b"modifier") => modifiers::shape(
                        modifiers::Node::Modifier,
                        field,
                        modifiers::UNKNOWN,
                        &mut undecided,
                    )
                    .map(Node::Modifier),
                    _ => Shape::Skip,
                },
                Node::Modifier(node) => {
                    modifiers::shape(node, field, modifiers::UNKNOWN, &mut undecided)
                        .map(Node::Modifier)
                }
            };
            if stop.is_none()
                && let Some(first) = undecided.first()
            {
                stop = Some((
                    started.saturating_sub(1),
                    DiagnosticKind::Unsettled,
                    first.to_string(),
                ));
            }
            shape
        },
    );
    if stop.is_none()
        && let Some(cause) = &read.unsettled
    {
        stop = Some((started.saturating_sub(1), cause.kind, cause.to_string()));
    }
    let mut resources = Vec::new();
    let mut scans = modifiers::ScanFailures::default();
    let entries = read
        .items
        .iter()
        .filter(|item| item.keyword_is("resources"))
        .flat_map(|root| root.value.items().unwrap_or_default());
    for (index, item) in entries.enumerate() {
        if stop.as_ref().is_some_and(|(at, _, _)| index >= *at) {
            break;
        }
        let token = match item.key_str() {
            Ok(token) => token,
            Err(error) => {
                stop = Some((
                    index,
                    DiagnosticKind::Refused,
                    format!("resource name: {error}"),
                ));
                break;
            }
        };
        let mut icon_frame = 0;
        for field in item.value.items().unwrap_or_default() {
            if field.keyword_is("icon_frame") {
                scans.int32(token, field);
                if let Some(text) = field.value.scalar()
                    && let Scanned::Stored(value) = scan_i32(text)
                {
                    icon_frame = value;
                }
            }
        }
        resources.push(Resource {
            token: token.to_owned(),
            icon_frame: (icon_frame > 0).then_some(icon_frame as u32),
        });
    }
    let mut warnings: Vec<_> = read
        .misreads
        .iter()
        .map(|note| (note.kind, note.to_string()))
        .collect();
    warnings.extend(
        scans
            .warning()
            .map(|message| (DiagnosticKind::Misread, message)),
    );
    (resources, warnings, stop.map(|(_, kind, why)| (kind, why)))
}

pub fn read(layers: &ResolvedLayers) -> io::Result<(Resources, Vec<Diagnostic>)> {
    layers.recorded_product("strategic resources", 1, &[], read_resources).map(|resources| resources.as_ref().clone())
}

fn read_resources(layers: &ResolvedLayers) -> io::Result<(Resources, Vec<Diagnostic>)> {
    let mut warnings = Vec::new();
    let mut result = Resources::default();
    for path in script_files::paths(layers, "common/resources/", Some(".txt"))? {
        let path_text = path.to_string();
        let (resources, notes, stop) = parse_file(&path.read(layers)?);
        result.declarations.extend(resources);
        if result.gaps.is_empty() {
            result.numbered = result.declarations.len();
        }
        warnings.extend(
            notes
                .into_iter()
                .map(|(kind, note)| (kind, format!("Resources in {path_text}: {note}"))),
        );
        if let Some((kind, why)) = stop {
            warnings.push((
                kind,
                format!(
                    "Resources in {path_text} are unknown from {why}; no later declaration has a known place in the resource order."
                ),
            ));
            result.gaps.push(Gap {
                path: path_text,
                cause: why,
            });
        }
    }
    Ok((result, warnings))
}
