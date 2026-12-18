use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_layers::ResolvedLayers;
use content_reader_parser::{fields::invalid, fixed5::decimal_i32, parser::{self, Item}};
use content_reader_script::{key_names::KeyNames, modifiers, native::{self, Shape}, scope::ScopeKind};
use std::{collections::BTreeMap, io};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    CoreResistance = 0,
    StateResistance = 1,
    CoreCompliance = 2,
    StateCompliance = 3,
    #[default]
    Invalid = 4,
}

impl Kind {
    pub fn is_core(self) -> bool {
        matches!(self, Self::CoreResistance | Self::CoreCompliance)
    }

    fn read(value: &[u8]) -> Option<Self> {
        [
            (b"core_resistance_modifier".as_slice(), Self::CoreResistance),
            (
                b"state_resistance_modifier".as_slice(),
                Self::StateResistance,
            ),
            (b"core_compliance_modifier".as_slice(), Self::CoreCompliance),
            (
                b"state_compliance_modifier".as_slice(),
                Self::StateCompliance,
            ),
        ]
        .into_iter()
        .find_map(|(name, kind)| name.eq_ignore_ascii_case(value).then_some(kind))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub token: String,
    pub kind: Kind,
    pub threshold: i64,
    pub margin: i64,
    pub sprite: String,
    pub frame: i32,
    pub tooltip: String,
    pub state_modifier: Vec<Item>,
    pub on_enable: Vec<Item>,
    pub on_disable: Vec<Item>,
    pub visible: Vec<Item>,
    pub enabled: Vec<Item>,
}

impl Default for Definition {
    fn default() -> Self {
        Self {
            token: String::new(),
            kind: Kind::Invalid,
            threshold: 0,
            margin: 0,
            sprite: "GFX_occupation_modifier_strip".into(),
            frame: 1,
            tooltip: String::new(),
            state_modifier: Vec::new(),
            on_enable: Vec::new(),
            on_disable: Vec::new(),
            visible: Vec::new(),
            enabled: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Definitions {
    pub definitions: BTreeMap<String, Definition>,
    pub notes: Vec<String>,
    pub refusals: Vec<String>,
}

impl Definitions {
    pub fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        let names = layers.key_names(content_reader_defines::defines::read)?;
        let mut out = Self::default();
        for path in layers.directory_files("common/resistance_compliance_modifiers", ".txt")? {
            match parse_with_notes(&path.read(layers)?, &names) {
                Ok((definitions, notes)) => {
                    out.notes
                        .extend(notes.into_iter().map(|why| format!("{path}: {why}")));
                    for definition in definitions {
                        let token = definition.token.clone();
                        if out.definitions.insert(token.clone(), definition).is_some() {
                            out.notes.push(format!("{path}: duplicate occupation modifier {token} replaced (1 definition)"));
                        }
                    }
                }
                Err(why) => {
                    out.definitions.clear();
                    out.refusals.push(format!("{path}: {why} (1 refused file)"));
                }
            }
        }
        Ok(out)
    }

    pub fn find(&self, token: &str) -> Result<Option<&Definition>, String> {
        if let Some(definition) = self.definitions.get(token) {
            return Ok(Some(definition));
        }
        if !self.refusals.is_empty() {
            return Err(format!(
                "occupation modifier {token}: {} refused files: {}",
                self.refusals.len(),
                self.refusals.join("; ")
            ));
        }
        Ok(None)
    }
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Definitions> {
    Definitions::read(layers)
}

pub fn parse(input: &[u8], names: &KeyNames) -> io::Result<Vec<Definition>> {
    parse_with_notes(input, names).map(|(definitions, _)| definitions)
}

fn parse_with_notes(input: &[u8], names: &KeyNames) -> io::Result<(Vec<Definition>, Vec<String>)> {
    #[derive(Clone, Copy)]
    enum Node {
        File,
        Definition,
        Modifier(modifiers::Node),
    }
    let mut unsettled = Vec::new();
    let registry = |key: &[u8]| modifiers::registered(key, Some(names));
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Node::File),
        Some(names),
        &mut |node, field| match node {
            Node::File => Shape::Object(Node::Definition),
            Node::Definition => match field.keyword().as_deref() {
                Some(
                    b"type" | b"tooltip" | b"icon" | b"small_icon" | b"threshold" | b"margin"
                    | b"is_dynamic" | b"alert_level" | b"alert_margin",
                ) => Shape::One,
                Some(b"visible" | b"enabled") => Shape::Trigger,
                Some(b"on_enable" | b"on_disable") => {
                    Shape::EffectIn(ScopeKind::Country.bit() | ScopeKind::State.bit())
                }
                Some(b"state_modifier") => Shape::Object(Node::Modifier(modifiers::Node::Modifier)),
                _ => Shape::Skip,
            },
            Node::Modifier(node) => {
                modifiers::shape(node, field, &registry, &mut unsettled).map(Node::Modifier)
            }
        },
    );
    if let Some(why) = read.unsettled {
        return Err(invalid(format!("occupation modifiers: {why}")));
    }
    if !unsettled.is_empty() {
        return Err(invalid(format!(
            "occupation modifiers: {} unsupported forms: {}",
            unsettled.len(),
            unsettled
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }
    let mut notes: Vec<_> = read.misreads.iter().map(ToString::to_string).collect();
    let mut definitions = Vec::new();
    for entry in read.items {
        let mut definition = Definition {
            token: parser::text(parser::c_string(entry.key.as_deref().unwrap_or_default()))
                .map_err(|why| invalid(format!("occupation modifier name: {why}")))?
                .into(),
            ..Default::default()
        };
        for field in entry.value.items().unwrap_or_default() {
            let bytes = parser::c_string(field.value.scalar().unwrap_or_default());
            match field.keyword().map(|keyword| keyword.folded()).as_deref() {
                Some(b"type") => {
                    if field.kind == native::Kind::Bare
                        && let Some(kind) = Kind::read(bytes)
                    {
                        definition.kind = kind;
                    }
                }
                Some(b"threshold" | b"margin") => {
                    if let Some(value) = field.value.scalar().and_then(content_reader_parser::fixed5::script_fixed5)
                    {
                        if field.keyword_is("threshold") {
                            definition.threshold = value;
                        } else {
                            definition.margin = value;
                        }
                    }
                }
                Some(b"tooltip") => {
                    definition.tooltip = parser::text(parser::read_string(bytes))
                        .map_err(|why| invalid(format!("{} tooltip: {why}", definition.token)))?
                        .into()
                }
                Some(b"icon") => read_icon(bytes, &mut definition)?,
                Some(
                    b"state_modifier" | b"on_enable" | b"on_disable" | b"visible" | b"enabled",
                ) => {
                    let destination = if field.keyword_is("state_modifier") {
                        &mut definition.state_modifier
                    } else if field.keyword_is("on_enable") {
                        &mut definition.on_enable
                    } else if field.keyword_is("on_disable") {
                        &mut definition.on_disable
                    } else if field.keyword_is("visible") {
                        &mut definition.visible
                    } else {
                        &mut definition.enabled
                    };
                    destination.extend_from_slice(field.value.items().unwrap_or_default());
                }
                _ => {}
            }
        }
        if definition.kind == Kind::Invalid {
            notes.push(format!(
                "occupation modifier {} has invalid type and is not registered (1 definition)",
                definition.token
            ));
        } else {
            definitions.push(definition);
        }
    }
    Ok((definitions, notes))
}

fn read_icon(bytes: &[u8], definition: &mut Definition) -> io::Result<()> {
    if !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit) {
        definition.frame = decimal_i32(bytes);
    } else if let Some(colon) = bytes.iter().position(|byte| *byte == b':') {
        definition.sprite = parser::text(&bytes[..colon])
            .map_err(|why| invalid(format!("{} icon: {why}", definition.token)))?
            .into();
        definition.frame = decimal_i32(&bytes[colon + 1..]);
    } else {
        definition.sprite = parser::text(bytes)
            .map_err(|why| invalid(format!("{} icon: {why}", definition.token)))?
            .into();
    }
    Ok(())
}
