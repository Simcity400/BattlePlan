use std::collections::{BTreeMap, BTreeSet};

use localisation_lookup::Lookup;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Operands {
    pub tag: String,
    pub cosmetic: String,
    pub overlord: Option<u32>,
    overlord_suffix: String,
    subtype_suffix: String,
    group_suffix: String,
    autonomy_suffix: String,
}

impl Operands {
    pub fn heap_bytes(&self) -> usize {
        [
            &self.tag,
            &self.cosmetic,
            &self.overlord_suffix,
            &self.subtype_suffix,
            &self.group_suffix,
            &self.autonomy_suffix,
        ]
        .into_iter()
        .map(String::capacity)
        .sum()
    }

    pub fn parts(&self) -> (Option<u32>, [&str; 6]) {
        (
            self.overlord,
            [
                &self.tag,
                &self.cosmetic,
                &self.overlord_suffix,
                &self.subtype_suffix,
                &self.group_suffix,
                &self.autonomy_suffix,
            ],
        )
    }

    pub fn from_parts(
        overlord: Option<u32>,
        [
            tag,
            cosmetic,
            overlord_suffix,
            subtype_suffix,
            group_suffix,
            autonomy_suffix,
        ]: [String; 6],
    ) -> Self {
        Self {
            tag,
            cosmetic,
            overlord,
            overlord_suffix,
            subtype_suffix,
            group_suffix,
            autonomy_suffix,
        }
    }


    pub fn name_key(&self, suffix: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
        (!self.cosmetic.is_empty())
            .then(|| self.choose(&self.cosmetic, suffix, &exists))
            .flatten()
            .or_else(|| self.choose(&self.tag, suffix, exists))
    }

    pub fn candidate(
        &self,
        base: &str,
        suffix: &str,
        localisation: &dyn Lookup,
    ) -> Option<String> {
        self.choose(base, suffix, |key| localisation.defines(key))
    }

    fn keys(&self, base: &str, suffix: &str) -> Vec<String> {
        let (o, t, g, a) = (
            &self.overlord_suffix,
            &self.subtype_suffix,
            &self.group_suffix,
            &self.autonomy_suffix,
        );
        let mut keys = Vec::new();
        if !o.is_empty() || !a.is_empty() {
            if !t.is_empty() {
                keys.push(format!("{base}{o}{t}{a}{suffix}"));
                keys.push(format!("{base}{o}{t}_subject{suffix}"));
            }
            keys.extend([
                format!("{base}{o}{g}{a}{suffix}"),
                format!("{base}{o}{g}_subject{suffix}"),
                format!("{base}{o}{a}{suffix}"),
                format!("COUNTRY{o}{a}{suffix}"),
                format!("{base}{o}_subject{suffix}"),
            ]);
            if !t.is_empty() {
                keys.push(format!("{base}{t}{a}{suffix}"));
                keys.push(format!("{base}{t}_subject{suffix}"));
            }
            keys.extend([
                format!("{base}{g}{a}{suffix}"),
                format!("{base}{g}_subject{suffix}"),
                format!("{base}{a}{suffix}"),
                format!("COUNTRY{a}{suffix}"),
                format!("{base}_subject{suffix}"),
            ]);
        }
        if !t.is_empty() {
            keys.push(format!("{base}{t}{suffix}"));
        }
        keys.extend([format!("{base}{g}{suffix}"), format!("{base}{suffix}")]);
        keys
    }

    fn choose(&self, base: &str, suffix: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
        let search = |suffix: &str| self.keys(base, suffix).into_iter().find(|k| exists(k));
        search(suffix).or_else(|| {
            let lower = suffix.to_ascii_lowercase();
            if lower != suffix {
                search(&lower)
            } else {
                let upper = suffix.to_ascii_uppercase();
                (upper != suffix).then(|| search(&upper)).flatten()
            }
        })
    }
}

const SUBJECT_ARGUMENTS: [&str; 5] = [
    "OVERLORDADJ",
    "OVERLORDNAMEDEF",
    "NONIDEOLOGY",
    "NONIDEOLOGYDEF",
    "NONIDEOLOGYADJ",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CountryName {
    Plain(String),
    Scripted { key: String, text: String },
}

#[derive(Default)]
struct Walk {
    active: BTreeSet<(u32, String)>,
    built: BTreeMap<(u32, String), Result<String, String>>,
}

struct Frame {
    identity: (u32, String),
    key: String,
    tag: String,
    overlord: u32,
    values: Vec<(&'static str, String)>,
    deferred: Vec<&'static str>,
    asked: Option<&'static str>,
}

enum Step {
    Done(Result<CountryName, String>),
    Subject(Frame),
}

pub struct CountryNames<'a> {
    localisation: &'a dyn Lookup,
    operands: BTreeMap<u32, Result<Operands, String>>,
    reserved_built: Option<u8>,
}

impl<'a> CountryNames<'a> {
    pub fn of_operands(
        localisation: &'a dyn Lookup,
        operands: BTreeMap<u32, Result<Operands, String>>,
    ) -> Self {
        Self {
            localisation,
            operands,
            reserved_built: None,
        }
    }
    pub fn recorded(
        localisation: &'a dyn Lookup,
        operands: BTreeMap<u32, Result<Operands, String>>,
        reserved_built: Option<u8>,
    ) -> Self {
        Self {
            localisation,
            operands,
            reserved_built,
        }
    }

    pub fn into_operands(self) -> BTreeMap<u32, Result<Operands, String>> {
        self.operands
    }

    pub fn operands(&self, slot: u32) -> Option<&Result<Operands, String>> {
        self.operands.get(&slot)
    }

    pub fn reserved_built(&self) -> Option<u8> {
        self.reserved_built
    }

    pub fn name(&self, slot: u32) -> Result<String, String> {
        self.resolve(slot, "", &mut Walk::default())
    }

    pub fn name_with(&self, slot: u32, suffix: &str) -> Result<String, String> {
        self.resolve(slot, suffix, &mut Walk::default())
    }

    pub fn resolve_name(&self, slot: u32) -> Result<CountryName, String> {
        self.resolve_name_with(slot, "")
    }

    pub(crate) fn resolve_name_with(&self, slot: u32, suffix: &str) -> Result<CountryName, String> {
        self.resolve_classified(slot, suffix, &mut Walk::default())
    }

    pub fn ruling_group(&self, slot: u32) -> Result<Option<&str>, String> {
        match self.operands.get(&slot) {
            Some(Ok(input)) => Ok(input
                .group_suffix
                .strip_prefix('_')
                .filter(|group| !group.is_empty())),
            Some(Err(reason)) => Err(reason.clone()),
            None => Err(format!("country slot {slot} has no naming operands")),
        }
    }

    fn resolve_classified(&self, slot: u32, suffix: &str, walk: &mut Walk) -> Result<CountryName, String> {
        let mut stack = Vec::new();
        let mut answer = match self.begin(slot, suffix, walk, true) {
            Step::Done(result) => return result,
            Step::Subject(frame) => {
                walk.active.insert(frame.identity.clone());
                stack.push(frame);
                None
            }
        };
        let mut root_answer: Option<Result<CountryName, String>> = None;
        while let Some(top) = stack.len().checked_sub(1) {
            if let Some(result) = answer.take() {
                match result {
                    Ok(value) => {
                        let name = stack[top].asked.take().expect("an answer follows a question");
                        stack[top].values.push((name, value));
                    }
                    Err(reason) => {
                        let frame = stack.pop().expect("a top frame");
                        let finished = self.finish(frame, Err(reason), walk, top == 0);
                        if top == 0 {
                            root_answer = Some(finished);
                        } else {
                            answer = Some(plain_only(finished));
                        }
                        continue;
                    }
                }
            }
            let reached = {
                let frame = &stack[top];
                let arguments: Vec<_> = frame
                    .values
                    .iter()
                    .map(|(name, value)| (*name, value.as_str()))
                    .collect();
                self.localisation
                    .localise_texts(frame.key.as_bytes(), &arguments, &frame.deferred)
            };
            let index = match reached {
                Ok(text) => {
                    let frame = stack.pop().expect("a top frame");
                    let finished = self.finish(frame, text, walk, top == 0);
                    if top == 0 {
                        root_answer = Some(finished);
                    } else {
                        answer = Some(plain_only(finished));
                    }
                    continue;
                }
                Err(index) => index,
            };
            let frame = &mut stack[top];
            let name = frame.deferred.remove(index);
            let value = match name {
                "OVERLORDADJ" | "OVERLORDNAMEDEF" => {
                    frame.asked = Some(name);
                    let suffix = if name == "OVERLORDADJ" { "_ADJ" } else { "_DEF" };
                    match self.begin(frame.overlord, suffix, walk, false) {
                        Step::Done(result) => answer = Some(plain_only(result)),
                        Step::Subject(next) => {
                            walk.active.insert(next.identity.clone());
                            stack.push(next);
                        }
                    }
                    continue;
                }
                "NONIDEOLOGY" => self.localised(&frame.tag),
                "NONIDEOLOGYDEF" => self.localised(&format!("{}_DEF", frame.tag)),
                _ => self.localised(&format!("{}_ADJ", frame.tag)),
            };
            match value {
                Ok(value) => frame.values.push((name, value)),
                Err(reason) => {
                    let frame = stack.pop().expect("a top frame");
                    let finished = self.finish(frame, Err(reason), walk, top == 0);
                    if top == 0 {
                        root_answer = Some(finished);
                    } else {
                        answer = Some(plain_only(finished));
                    }
                }
            }
        }
        root_answer.expect("the first frame's name")
    }

    fn resolve(&self, slot: u32, suffix: &str, walk: &mut Walk) -> Result<String, String> {
        plain_only(self.resolve_classified(slot, suffix, walk))
    }

    fn begin(&self, slot: u32, suffix: &str, walk: &mut Walk, allow_scripted: bool) -> Step {
        if slot == 0
            && let Some(built) = self.reserved_built
        {
            let bit = match suffix {
                "" => 1,
                "_DEF" => 2,
                "_ADJ" => 4,
                _ => 0,
            };
            if bit != 0 && built & bit == 0 {
                return Step::Done(Ok(CountryName::Plain(String::new())));
            }
        }
        let identity = (slot, suffix.to_owned());
        if let Some(built) = walk.built.get(&identity) {
            return Step::Done(built.clone().map(CountryName::Plain));
        }
        if walk.active.contains(&identity) {
            return Step::Done(Err("country names refer to each other in a cycle".into()));
        }
        let input = match self.operands.get(&slot) {
            Some(Ok(input)) => input,
            Some(Err(reason)) => return self.built(identity, Err(reason.clone()), walk),
            None => return self.built(identity, Err(format!("country slot {slot} has no naming operands")), walk),
        };
        let exists = |key: &str| self.localisation.defines(key);
        let Some(key) = input.name_key(suffix, exists) else {
            let result = if let Some(why) = self.localisation.withheld(&format!("{}{suffix}", input.tag)) {
                Err(why.to_owned())
            } else if self.localisation.is_empty() {
                Err(format!("no localisation key names {}{suffix}", input.tag))
            } else {
                Ok(CountryName::Plain(format!("{}{suffix}", input.tag)))
            };
            return self.built(identity, result, walk);
        };
        match input.overlord {
            None => {
                let text = self.localised(&key).and_then(|text| classify(&key, text, allow_scripted));
                self.built(identity, text, walk)
            }
            Some(overlord) => Step::Subject(Frame {
                identity,
                key,
                tag: input.tag.clone(),
                overlord,
                values: Vec::new(),
                deferred: SUBJECT_ARGUMENTS.to_vec(),
                asked: None,
            }),
        }
    }

    fn built(&self, identity: (u32, String), result: Result<CountryName, String>, walk: &mut Walk) -> Step {
        if let Ok(CountryName::Plain(ref plain)) = result {
            walk.built.insert(identity, Ok(plain.clone()));
        } else if let Err(ref err) = result {
            walk.built.insert(identity, Err(err.clone()));
        }
        Step::Done(result)
    }

    fn finish(&self, frame: Frame, text: Result<String, String>, walk: &mut Walk, allow_scripted: bool) -> Result<CountryName, String> {
        let result = text.and_then(|text| classify(&frame.key, text, allow_scripted));
        walk.active.remove(&frame.identity);
        if let Ok(CountryName::Plain(ref plain)) = result {
            walk.built.insert(frame.identity, Ok(plain.clone()));
        } else if let Err(ref err) = result {
            walk.built.insert(frame.identity, Err(err.clone()));
        }
        result
    }

    fn localised(&self, key: &str) -> Result<String, String> {
        if let Some(why) = self.localisation.withheld(key) {
            return Err(why.to_owned());
        }
        self.localisation.localise(key.as_bytes())
    }
}

fn plain_only(result: Result<CountryName, String>) -> Result<String, String> {
    match result {
        Ok(CountryName::Plain(text)) => Ok(text),
        Ok(CountryName::Scripted { key, .. }) => {
            Err(format!("localisation {key} uses unsupported scripted text"))
        }
        Err(reason) => Err(reason),
    }
}

fn classify(key: &str, text: String, allow_scripted: bool) -> Result<CountryName, String> {
    if text.contains('[') {
        if allow_scripted {
            return Ok(CountryName::Scripted {
                key: key.to_owned(),
                text,
            });
        }
        return Err(format!("localisation {key} uses unsupported scripted text"));
    }
    Ok(CountryName::Plain(text))
}

pub fn flag_keys(selected: Option<&str>, cosmetic: &str, group: Option<&str>) -> Vec<String> {
    let mut keys = Vec::new();
    for base in (!cosmetic.is_empty())
        .then_some(cosmetic)
        .into_iter()
        .chain(selected)
    {
        if let Some(group) = group {
            keys.push(format!("{base}_{group}"));
        }
        keys.push(base.to_owned());
    }
    keys
}
