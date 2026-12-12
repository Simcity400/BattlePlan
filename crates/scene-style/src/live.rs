use std::collections::BTreeSet;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use serde_json::{Map, Value};

use crate::appearance::{Appearance, ChartMotion};
use crate::colour::{Colour, Srgb8};
use crate::generated::{
    BUILT_IN_THEMES, Blurs, BlurRole, COMPILED_TOKENS, CONTRAST_RANGE, ColourRole, ElevationRole, FamilyStyles, FocusRingDesign, Followers, FollowerRole, GATE,
    GlassFinish, GlassSpec, GlassSurface, Grid, LensFaceRole, MOTIONS, Motions, MotionRole, NEUTRAL_CHROMA_MIN, ROUND, RadiusRole, SERIES,
    SHADOW_LAYERS, STROKE_DEVICE, Space, SpaceRole, StrokeRole, Strokes, TypeRole,
};
use crate::glass::{Bevel, Ellipse, FaceDesign, FrostDesign, HoverDesign, LensDesign, LensSpecular, Refraction, ShadowInk, ShadowSpec, VeilDesign};
use crate::library::{BackdropStyle, BuiltInTheme, Corners, PanelStyle, Pattern, ThemeFonts, ThemeHalf, ThemeKind, ThemeStyle};
use crate::motion::{CubicBezier, Easing, Motion};
use crate::palette::RampKind;
use crate::scale::ByDensity;
use crate::theme::{Anchor, Ends, Floor, FloorOn, Input, Keep, Mode, ModeDesign, Rule, Source, Theme, ThemeInputs};
use crate::type_scale::TypeSpec;

pub const REBUILD: &str = "this needs `python tools/design.py generate` and a rebuild";
const LIVE_SECTIONS: [&str; 21] = [
    "themeInputs", "colour", "series", "sequential", "diverging", "type", "typeMinSize", "space", "grid", "controlDensity", "radius", "stroke", "focusRing", "blur", "lens", "glass", "elevation",
    "motion", "spring", "followers", "themes",
];
const DENSITIES: [&str; 3] = ["compact", "normal", "comfortable"];
const MODES: [Mode; 2] = [Mode::Dark, Mode::Light];

static LIVE: AtomicPtr<Design> = AtomicPtr::new(std::ptr::null_mut());
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub struct Design {
    pub(crate) inputs: [ThemeInputs; 2],
    pub(crate) sources: [[Source; ColourRole::COUNT]; 2],
    pub(crate) order: [[ColourRole; ColourRole::COUNT]; 2],
    pub(crate) series: [Vec<Srgb8>; 2],
    pub(crate) sequential: [Vec<Srgb8>; 2],
    pub(crate) diverging: [Vec<Srgb8>; 2],
    pub(crate) sequential_keep: Keep,
    pub(crate) type_specs: [TypeSpec; TypeRole::COUNT],
    pub(crate) space: Space,
    pub(crate) blur: Blurs,
    pub(crate) stroke: Strokes,
    pub(crate) elevations: [[[ShadowSpec; SHADOW_LAYERS]; ElevationRole::COUNT]; 2],
    pub(crate) motions: Motions,
    pub(crate) spring: f32,
    pub(crate) followers: Followers,
    pub(crate) type_min_size: f32,
    pub(crate) grid: Grid,
    pub(crate) control_density: f32,
    pub(crate) focus_ring: FocusRingDesign,
    pub(crate) glass: [GlassSpec; GlassSurface::COUNT],
    pub(crate) glass_finish: GlassFinish,
    pub(crate) lens: LensDesign,
    pub(crate) themes: &'static [BuiltInTheme],
    pub(crate) families: FamilyStyles,
    pub(crate) appearance: Appearance,
    pub(crate) built: [Theme; 2],
    stale: Vec<String>,
}

impl Design {
    pub fn stale(&self) -> &[String] {
        &self.stale
    }

    pub(crate) fn mode_design(&self, mode: Mode) -> ModeDesign<'_> {
        let i = mode.index();
        ModeDesign {
            sources: &self.sources[i],
            order: &self.order[i],
            reference: self.inputs[i],
            series: &self.series[i],
            sequential: &self.sequential[i],
            sequential_keep: self.sequential_keep,
            diverging: &self.diverging[i],
            neutral_chroma_min: NEUTRAL_CHROMA_MIN,
            contrast_range: CONTRAST_RANGE,
            gate: &GATE,
            appearance: self.appearance,
        }
    }
}

pub(crate) fn get() -> Option<&'static Design> {
    let live = LIVE.load(Ordering::Acquire);
    // SAFETY: LIVE is null or a pointer `install` leaked from a Box, which is never freed, so it is valid for 'static.
    (!live.is_null()).then(|| unsafe { &*live })
}

pub fn install(design: Box<Design>) {
    LIVE.store(Box::into_raw(design), Ordering::Release);
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

pub fn read(tokens: &str, styles: &str) -> Result<Design, String> {
    let tokens: Value = serde_json::from_str(tokens).map_err(|error| format!("tokens.json: {error}"))?;
    let styles: Value = serde_json::from_str(styles).map_err(|error| format!("family-styles.json: {error}"))?;
    let compiled: Value = serde_json::from_str(COMPILED_TOKENS).map_err(|error| format!("the built-in tokens.json: {error}"))?;
    let mut stale: Vec<String> = object(&tokens, "tokens.json")?.keys().chain(object(&compiled, "the built-in tokens.json")?.keys()).filter(|key| !LIVE_SECTIONS.contains(&key.as_str())).collect::<BTreeSet<_>>().into_iter().filter(|key| tokens.get(key.as_str()) != compiled.get(key.as_str())).cloned().collect();
    let tokens = pinned(tokens, &compiled, &mut stale);
    let t = object(&tokens, "tokens.json")?;
    let reader = Reader { styles: object(&styles, "family-styles.json")?, tokens: &tokens };
    let given = object(field(t, "themeInputs", "tokens.json")?, "tokens.json themeInputs")?;
    let inputs = |mode: Mode| {
        let at = format!("tokens.json themeInputs.{}", mode_name(mode));
        theme_inputs(object(field(given, mode_name(mode), &at)?, &at)?, mode, &at)
    };
    let inputs = [inputs(Mode::Dark)?, inputs(Mode::Light)?];
    let (sources, order) = colours(t)?;
    let series = palette(t, "series", SERIES[0].len()..=SERIES[0].len())?;
    let sequential = palette(t, "sequential", 2..=crate::generated::RENDERER_RAMP_STOPS)?;
    let diverging = palette(t, "diverging", 2..=crate::generated::RENDERER_RAMP_STOPS)?;
    let (stroke, devices) = strokes(t)?;
    stale.extend(devices);
    let themes = themes(t, &inputs)?;
    let appearance = Appearance::of(&themes[0].style, ChartMotion::Smooth);
    let mut design = Design {
        inputs,
        sources,
        order,
        series,
        sequential,
        diverging,
        sequential_keep: sequential_keep(t)?,
        type_specs: type_specs(t)?,
        space: roles(t, "space", &SpaceRole::ALL, SpaceRole::name, |at, value| size(value, at)).map(|values| crate::generated::SPACE.map(|role, _| values[role as usize]))?,
        blur: roles(t, "blur", &BlurRole::ALL, BlurRole::name, |at, value| size(value, at)).map(|values| crate::generated::BLUR.map(|role, _| values[role as usize]))?,
        stroke,
        elevations: elevations(t)?,
        motions: motions(t)?,
        spring: section(t, "spring").and_then(|(spring, at)| positive(field(spring, "omegaSettle", &at)?, &format!("{at}.omegaSettle")))?,
        followers: Followers::read(&reader)?,
        type_min_size: size(field(t, "typeMinSize", "tokens.json")?, "tokens.json typeMinSize")?,
        grid: grid(t)?,
        control_density: control_density(t)?,
        focus_ring: focus_ring(t)?,
        glass: glass(t)?,
        glass_finish: glass_finish(t)?,
        lens: lens(t)?,
        themes,
        families: FamilyStyles::read(&reader)?,
        appearance,
        built: [Theme::dark().clone(), Theme::light().clone()],
        stale,
    };
    for mode in MODES {
        let theme = Theme::derive(design.inputs[mode.index()], &design.mode_design(mode)).map_err(|error| format!("the {} theme: {error}", mode_name(mode)))?;
        design.built[mode.index()] = theme;
    }
    Ok(design)
}

pub(crate) struct Reader<'a> {
    styles: &'a Map<String, Value>,
    tokens: &'a Value,
}

impl<'a> Reader<'a> {
    pub(crate) fn families(&self, names: &[&str]) -> Result<(), String> {
        match self.styles.keys().find(|key| !names.contains(&key.as_str())) {
            Some(key) => Err(format!("family-styles.json {key}: a new family; {REBUILD}")),
            None => Ok(()),
        }
    }

    pub(crate) fn family(&self, name: &'static str, keys: &[&str]) -> Result<Family<'a>, String> {
        let table = object(field(self.styles, name, "family-styles.json")?, &format!("family-styles.json {name}"))?;
        Family::of(format!("family-styles.json {name}"), table, keys, &[])
    }

    pub(crate) fn followers(&self) -> Result<(), String> {
        entries(object(self.tokens, "tokens.json")?, "followers", &FollowerRole::ALL, FollowerRole::name).map(|_| ())
    }

    pub(crate) fn follower(&self, name: &str, keys: &[&str]) -> Result<Family<'a>, String> {
        let at = format!("tokens.json followers.{name}");
        let listed = self.tokens.get("followers").and_then(Value::as_array).ok_or("tokens.json followers: missing")?;
        let table = listed.iter().filter_map(Value::as_object).find(|entry| entry.get("role").and_then(Value::as_str) == Some(name)).ok_or_else(|| format!("{at}: missing"))?;
        Family::of(at, table, keys, &["role", "use"])
    }

    pub(crate) fn panel_tint(&self) -> Result<ColourRole, String> {
        let tint = self.tokens.pointer("/glass/surfaces/panel/tint").ok_or("tokens.json glass.surfaces.panel.tint: missing")?;
        named(&ColourRole::ALL, ColourRole::name, text(tint, "tokens.json glass.surfaces.panel.tint")?, "tokens.json glass.surfaces.panel.tint")
    }
}

pub(crate) struct Family<'a> {
    at: String,
    table: &'a Map<String, Value>,
}

impl<'a> Family<'a> {
    fn of(at: String, table: &'a Map<String, Value>, keys: &[&str], notes: &[&str]) -> Result<Self, String> {
        if let Some(key) = table.keys().find(|key| !keys.contains(&key.as_str()) && !notes.contains(&key.as_str())) {
            return Err(format!("{at}.{key}: a new key; {REBUILD}"));
        }
        if let Some(key) = keys.iter().find(|key| !table.contains_key(**key)) {
            return Err(format!("{at}.{key}: missing; removing a key {REBUILD}"));
        }
        Ok(Family { at, table })
    }
}

impl Family<'_> {
    fn at(&self, key: &str) -> (String, &Value) {
        (format!("{}.{key}", self.at), &self.table[key])
    }

    pub(crate) fn real(&self, key: &str) -> Result<f32, String> {
        let (at, value) = self.at(key);
        real(value, &at)
    }

    pub(crate) fn whole(&self, key: &str) -> Result<u32, String> {
        let (at, value) = self.at(key);
        whole(value, &at)
    }

    pub(crate) fn flag(&self, key: &str) -> Result<bool, String> {
        let (at, value) = self.at(key);
        flag(value, &at)
    }

    pub(crate) fn list<const N: usize>(&self, key: &str) -> Result<[f32; N], String> {
        let (at, value) = self.at(key);
        let items = value.as_array().filter(|items| items.len() == N).ok_or_else(|| format!("{at}: give a list of {N} numbers"))?;
        let mut out = [0.0; N];
        for (slot, item) in out.iter_mut().zip(items) {
            *slot = real(item, &at)?;
        }
        Ok(out)
    }

    pub(crate) fn density(&self, key: &str) -> Result<ByDensity, String> {
        let (at, value) = self.at(key);
        let table = object(value, &at)?;
        let get = |density: &str| field(table, density, &at).and_then(|value| size(value, &format!("{at}.{density}")));
        Ok(ByDensity { compact: get("compact")?, normal: get("normal")?, comfortable: get("comfortable")? })
    }

    pub(crate) fn colour(&self, key: &str) -> Result<ColourRole, String> {
        let (at, value) = self.at(key);
        let role = value.get("role").unwrap_or(value);
        named(&ColourRole::ALL, ColourRole::name, text(role, &at)?, &at)
    }

    pub(crate) fn role<T: Copy>(&self, key: &str, all: &[T], name: fn(T) -> &'static str) -> Result<T, String> {
        let (at, value) = self.at(key);
        named(all, name, text(value, &at)?, &at)
    }

    pub(crate) fn keyword<T: Copy>(&self, key: &str, options: &[(&str, T)]) -> Result<T, String> {
        let (at, value) = self.at(key);
        let word = text(value, &at)?;
        options.iter().find(|(name, _)| *name == word).map(|&(_, value)| value).ok_or_else(|| format!("{at}: {word:?} is not one of {}", options.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ")))
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Dark => "dark",
        Mode::Light => "light",
    }
}

fn object<'a>(value: &'a Value, at: &str) -> Result<&'a Map<String, Value>, String> {
    value.as_object().ok_or_else(|| format!("{at}: expected an object"))
}

fn field<'a>(table: &'a Map<String, Value>, key: &str, at: &str) -> Result<&'a Value, String> {
    table.get(key).ok_or_else(|| format!("{at}.{key}: missing"))
}

fn text<'a>(value: &'a Value, at: &str) -> Result<&'a str, String> {
    value.as_str().ok_or_else(|| format!("{at}: expected text, got {value}"))
}

fn list<'a>(value: &'a Value, at: &str) -> Result<&'a Vec<Value>, String> {
    value.as_array().ok_or_else(|| format!("{at}: expected a list"))
}

fn decimal<T: std::str::FromStr>(value: &Value, at: &str) -> Result<T, String> {
    match value {
        Value::Number(number) => number.to_string().parse().map_err(|_| format!("{at}: {number} is not a number this field can hold")),
        other => Err(format!("{at}: expected a number, got {other}")),
    }
}

fn real(value: &Value, at: &str) -> Result<f32, String> {
    let out: f32 = decimal(value, at)?;
    if out.is_finite() { Ok(out) } else { Err(format!("{at}: {value} is too large")) }
}

fn size(value: &Value, at: &str) -> Result<f32, String> {
    let out = real(value, at)?;
    if out >= 0.0 { Ok(out) } else { Err(format!("{at}: {value} is below 0; a size is 0 or above")) }
}

fn positive(value: &Value, at: &str) -> Result<f32, String> {
    let out = real(value, at)?;
    if out > 0.0 { Ok(out) } else { Err(format!("{at}: {value} is not above 0")) }
}

fn bounded(value: &Value, at: &str, low: f32, high: Option<f32>) -> Result<f32, String> {
    let out = real(value, at)?;
    if out >= low && high.is_none_or(|high| out <= high) {
        Ok(out)
    } else {
        Err(format!("{at}: {value} is outside {low} to {}", high.map_or_else(|| "any".to_owned(), |high| high.to_string())))
    }
}

fn flag(value: &Value, at: &str) -> Result<bool, String> {
    value.as_bool().ok_or_else(|| format!("{at}: true or false"))
}

fn whole(value: &Value, at: &str) -> Result<u32, String> {
    value.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| format!("{at}: {value} is not a whole number"))
}

fn named<T: Copy>(all: &[T], name: fn(T) -> &'static str, wanted: &str, at: &str) -> Result<T, String> {
    all.iter().copied().find(|&item| name(item) == wanted).ok_or_else(|| format!("{at}: {wanted:?} names nothing; a new name {REBUILD}"))
}

fn rgb(text: &str, at: &str) -> Result<(Srgb8, f32), String> {
    if let Some(hex) = text.strip_prefix('#').filter(|hex| hex.len() == 6) {
        let n = u32::from_str_radix(hex, 16).map_err(|_| format!("{at}: {text:?} is not #rrggbb"))?;
        return Ok((Srgb8::new((n >> 16) as u8, (n >> 8) as u8, n as u8), 1.0));
    }
    let inner = text.strip_prefix("rgba(").and_then(|rest| rest.strip_suffix(')')).ok_or_else(|| format!("{at}: {text:?} is not #rrggbb or rgba(r,g,b,a)"))?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    let [r, g, b, a] = parts[..] else { return Err(format!("{at}: {text:?} is not rgba(r,g,b,a)")) };
    let channel = |part: &str| part.parse::<u8>().map_err(|_| format!("{at}: {text:?} has a channel outside 0 to 255"));
    let alpha: f32 = a.parse().map_err(|_| format!("{at}: {text:?} has no alpha"))?;
    if !(0.0..=1.0).contains(&alpha) {
        return Err(format!("{at}: {text:?} has an alpha outside 0 to 1"));
    }
    Ok((Srgb8::new(channel(r)?, channel(g)?, channel(b)?), alpha))
}

fn opaque(value: &Value, at: &str) -> Result<Srgb8, String> {
    match rgb(text(value, at)?, at)? {
        (srgb, alpha) if alpha == 1.0 => Ok(srgb),
        _ => Err(format!("{at}: this colour is opaque")),
    }
}

fn input(name: &str) -> Option<Input> {
    match name {
        "canvas" => Some(Input::Canvas),
        "accent" => Some(Input::Accent),
        "glow" => Some(Input::Glow),
        _ => None,
    }
}

fn theme_inputs(table: &Map<String, Value>, mode: Mode, at: &str) -> Result<ThemeInputs, String> {
    let colour = |key: &str| field(table, key, at).and_then(|value| opaque(value, &format!("{at}.{key}")));
    Ok(ThemeInputs { mode, canvas: colour("canvas")?, accent: colour("accent")?, glow: colour("glow")?, contrast: real(field(table, "contrast", at)?, &format!("{at}.contrast"))? })
}

fn entries<'a, T: Copy>(t: &'a Map<String, Value>, key: &str, all: &[T], name: fn(T) -> &'static str) -> Result<Vec<&'a Map<String, Value>>, String> {
    let items = list(field(t, key, "tokens.json")?, &format!("tokens.json {key}"))?;
    let out: Vec<&Map<String, Value>> = items.iter().map(|item| object(item, &format!("tokens.json {key}"))).collect::<Result<_, _>>()?;
    let listed: Vec<&str> = out.iter().map(|entry| entry.get("role").and_then(Value::as_str).unwrap_or_default()).collect();
    if listed != all.iter().map(|&role| name(role)).collect::<Vec<_>>() {
        return Err(format!("tokens.json {key}: the roles changed; adding, removing or reordering a role {REBUILD}"));
    }
    Ok(out)
}

fn roles<T: Copy, V>(t: &Map<String, Value>, key: &str, all: &[T], name: fn(T) -> &'static str, read: impl Fn(&str, &Value) -> Result<V, String>) -> Result<Vec<V>, String> {
    entries(t, key, all, name)?.into_iter().map(|entry| {
        let at = format!("tokens.json {key}.{}", entry["role"].as_str().unwrap_or_default());
        read(&at, field(entry, "value", &at)?)
    }).collect()
}

fn strokes(t: &Map<String, Value>) -> Result<(Strokes, Vec<String>), String> {
    let mut stale = Vec::new();
    let values = entries(t, "stroke", &StrokeRole::ALL, StrokeRole::name)?.into_iter().enumerate().map(|(i, entry)| {
        let at = format!("tokens.json stroke.{}", entry["role"].as_str().unwrap_or_default());
        if entry.get("device").and_then(Value::as_bool) != Some(STROKE_DEVICE[i]) {
            stale.push(format!("{at}.device"));
        }
        size(field(entry, "value", &at)?, &at)
    }).collect::<Result<Vec<f32>, String>>()?;
    Ok((crate::generated::STROKE.map(|role, _| values[role as usize]), stale))
}

fn type_specs(t: &Map<String, Value>) -> Result<[TypeSpec; TypeRole::COUNT], String> {
    let mut out = crate::generated::TYPE_SPECS;
    for (slot, entry) in out.iter_mut().zip(entries(t, "type", &TypeRole::ALL, TypeRole::name)?) {
        let at = format!("tokens.json type.{}", entry["role"].as_str().unwrap_or_default());
        let get = |key: &str| field(entry, key, &at);
        let tracking = text(get("tracking")?, &at)?;
        let tracking = if tracking == "0" { 0.0 } else { tracking.strip_suffix("em").and_then(|em| em.parse().ok()).ok_or_else(|| format!("{at}.tracking: give 0 or a number of em, as -0.02em"))? };
        let weight = u16::try_from(whole(get("weight")?, &at)?).map_err(|_| format!("{at}.weight: too large"))?;
        *slot = TypeSpec { size: size(get("size")?, &at)?, line: size(get("line")?, &at)?, weight, tracking, tabular: get("tabular")?.as_bool().ok_or_else(|| format!("{at}.tabular: true or false"))? };
    }
    Ok(out)
}

fn palette(t: &Map<String, Value>, key: &str, lengths: std::ops::RangeInclusive<usize>) -> Result<[Vec<Srgb8>; 2], String> {
    let block = object(field(t, key, "tokens.json")?, &format!("tokens.json {key}"))?;
    let read = |mode: Mode| -> Result<Vec<Srgb8>, String> {
        let at = format!("tokens.json {key}.{}", mode_name(mode));
        let colours: Vec<Srgb8> = list(field(block, mode_name(mode), &at)?, &at)?.iter().map(|value| opaque(value, &at)).collect::<Result<_, _>>()?;
        if !lengths.contains(&colours.len()) {
            return Err(format!("{at}: {} colours; changing the count to outside {} to {} {REBUILD}", colours.len(), lengths.start(), lengths.end()));
        }
        Ok(colours)
    };
    let (dark, light) = (read(Mode::Dark)?, read(Mode::Light)?);
    if dark.len() != light.len() {
        return Err(format!("tokens.json {key}: dark and light need the same number of colours"));
    }
    Ok([dark, light])
}

fn sequential_keep(t: &Map<String, Value>) -> Result<Keep, String> {
    let Some(spec) = t.get("sequential").and_then(|block| block.get("derive")) else { return Ok(Keep::Fixed) };
    let at = "tokens.json sequential.derive";
    let from = spec.get("from").and_then(Value::as_str).and_then(input);
    match (spec.get("keep").and_then(Value::as_str), from) {
        (Some("fixed"), _) => Ok(Keep::Fixed),
        (Some("offset"), Some(from)) => Ok(Keep::Offset(Anchor::Input(from))),
        (Some("hue"), Some(from)) => Ok(Keep::Hue(Anchor::Input(from))),
        _ => Err(format!("{at}: keep fixed, or offset or hue from a theme input")),
    }
}

fn reference(text: &str) -> Option<(&str, Option<&str>, Option<&str>)> {
    let rest = text.strip_prefix('=')?;
    let (rest, alpha) = rest.split_once('/').map_or((rest, None), |(rest, alpha)| (rest, Some(alpha)));
    let (name, step) = rest.split_once('.').map_or((rest, None), |(name, step)| (name, Some(step)));
    let good = name.starts_with(|c: char| c.is_ascii_lowercase()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    (good && step.is_none_or(|step| !step.is_empty() && step.chars().all(|c| c.is_ascii_digit()))).then_some((name, step, alpha))
}

fn alpha(text: Option<&str>, at: &str) -> Result<Option<f32>, String> {
    text.map(|text| text.parse::<f32>().ok().filter(|alpha| (0.0..=1.0).contains(alpha)).ok_or_else(|| format!("{at}: alpha {text} is not a number from 0 to 1"))).transpose()
}

type Sources = ([[Source; ColourRole::COUNT]; 2], [[ColourRole; ColourRole::COUNT]; 2]);

fn colours(t: &Map<String, Value>) -> Result<Sources, String> {
    let entries = entries(t, "colour", &ColourRole::ALL, ColourRole::name)?;
    let role = |name: &str, at: &str| named(&ColourRole::ALL, ColourRole::name, name, at);
    let pointer = |path: &str| t.get("glass").and_then(|glass| glass.pointer(path)).and_then(Value::as_str).ok_or_else(|| format!("tokens.json glass{}: missing", path.replace('/', ".")));
    let lights: Vec<&str> = t.get("glass").and_then(|glass| glass.pointer("/backdrop/lights")).and_then(Value::as_array).map(|lights| lights.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let (tint, flat, canvas) = (pointer("/surfaces/panel/tint")?, pointer("/surfaces/panel/flatTint")?, pointer("/backdrop/canvas")?);
    let panel_roles: Vec<&str> = [tint, flat, canvas].into_iter().chain(lights).collect();
    let calm_roles = [tint, canvas];
    let steps = |key: &str| t.get(key).and_then(|block| block.get("dark")).and_then(Value::as_array).map_or(0, Vec::len);
    let mut sources = [[Source::Input { input: Input::Canvas, alpha: None }; ColourRole::COUNT]; 2];
    let mut order = [[ColourRole::ALL[0]; ColourRole::COUNT]; 2];
    for mode in MODES {
        let m = mode_name(mode);
        let mut deps: Vec<BTreeSet<String>> = vec![BTreeSet::new(); ColourRole::COUNT];
        for (i, entry) in entries.iter().enumerate() {
            let name = ColourRole::ALL[i].name();
            let at = format!("tokens.json colour.{name}.{m}");
            let value = text(field(entry, m, &at)?, &at)?;
            let spec = match entry.get("derive") {
                Some(Value::Object(spec)) if spec.keys().all(|key| key == "dark" || key == "light") => spec.get(m),
                other => other,
            };
            let floor = |spec: &Value, at: &str, deps: &mut BTreeSet<String>| -> Result<Floor, String> {
                let on = text(spec.get("on").ok_or_else(|| format!("{at}.floor.on: missing"))?, at)?;
                let target = match on {
                    "calm" => {
                        deps.extend(calm_roles.map(str::to_owned));
                        FloorOn::Calm
                    }
                    "panels" => {
                        deps.extend(panel_roles.iter().map(|&role| role.to_owned()));
                        FloorOn::Panels
                    }
                    other => FloorOn::Role(role(other, at).inspect(|_| {
                        deps.insert(on.to_owned());
                    })?),
                };
                Ok(Floor { ratio: decimal(spec.get("ratio").ok_or_else(|| format!("{at}.floor.ratio: missing"))?, at)?, on: target })
            };
            sources[mode.index()][i] = if value.starts_with('=') {
                let (target, step, alpha_text) = reference(value).ok_or_else(|| format!("{at}: {value:?} is not a reference"))?;
                match (input(target), target, step) {
                    (Some(input), _, None) => Source::Input { input, alpha: alpha(alpha_text, &at)? },
                    (None, "sequential" | "diverging", Some(step)) => {
                        let n: usize = step.parse().map_err(|_| format!("{at}: {step} is not a step"))?;
                        if !(1..=steps(target)).contains(&n) {
                            return Err(format!("{at}: {target} has steps 1 to {}", steps(target)));
                        }
                        Source::Ramp { ramp: if target == "sequential" { RampKind::Sequential } else { RampKind::Diverging }, step: n - 1 }
                    }
                    (None, _, None) => {
                        let referent = role(target, &at)?;
                        deps[i].insert(target.to_owned());
                        match spec.and_then(|spec| spec.get("floor")) {
                            Some(f) => Source::Floored { role: referent, alpha: alpha(alpha_text, &at)?, floor: floor(f, &at, &mut deps[i])? },
                            None => Source::Role { role: referent, alpha: alpha(alpha_text, &at)? },
                        }
                    }
                    _ => return Err(format!("{at}: {value:?} names nothing")),
                }
            } else {
                let (srgb, literal_alpha) = rgb(value, &at)?;
                let spec = object(spec.ok_or_else(|| format!("{at}: a literal role needs a derive rule"))?, &at)?;
                let anchor = |from: &str, deps: &mut BTreeSet<String>| -> Result<Anchor, String> {
                    match (input(from), from) {
                        (Some(input), _) => Ok(Anchor::Input(input)),
                        (None, "neutral") => Ok(Anchor::Neutral),
                        (None, other) => {
                            let anchored = role(other, &at)?;
                            deps.insert(other.to_owned());
                            Ok(Anchor::Role(anchored))
                        }
                    }
                };
                let from = spec.get("from").and_then(Value::as_str).unwrap_or_default();
                let keep = match spec.get("keep").and_then(Value::as_str) {
                    Some("fixed") => Keep::Fixed,
                    Some("offset") => Keep::Offset(anchor(from, &mut deps[i])?),
                    Some("hue") => Keep::Hue(anchor(from, &mut deps[i])?),
                    _ => return Err(format!("{at}: keep is fixed, offset or hue")),
                };
                let floor = spec.get("floor").map(|f| floor(f, &at, &mut deps[i])).transpose()?;
                let contrast = match entry.get("contrast").and_then(|ends| ends.get(m)) {
                    Some(pair) => {
                        let ends = list(pair, &at)?;
                        let end = |k: usize| -> Result<Colour, String> {
                            let (srgb, alpha) = rgb(text(ends.get(k).ok_or_else(|| format!("{at}.contrast: give two colours"))?, &at)?, &at)?;
                            Ok(Colour::new(srgb, alpha))
                        };
                        Some(Ends { soft: end(0)?, strong: end(1)? })
                    }
                    None => None,
                };
                Source::Literal { srgb, alpha: literal_alpha, rule: Rule { keep, floor, contrast } }
            };
        }
        let mut state = [0u8; ColourRole::COUNT];
        let mut out = Vec::with_capacity(ColourRole::COUNT);
        fn visit(i: usize, deps: &[BTreeSet<String>], state: &mut [u8], out: &mut Vec<ColourRole>, mode: &str) -> Result<(), String> {
            match state[i] {
                2 => return Ok(()),
                1 => return Err(format!("tokens.json colour: roles depend on each other in a cycle in {mode} through {}", ColourRole::ALL[i].name())),
                _ => {}
            }
            state[i] = 1;
            for name in &deps[i] {
                let d = ColourRole::ALL.iter().position(|role| role.name() == *name).ok_or_else(|| format!("tokens.json colour: {name:?} names nothing"))?;
                if d == i {
                    return Err(format!("tokens.json colour.{name}: a role cannot derive from itself"));
                }
                visit(d, deps, state, out, mode)?;
            }
            state[i] = 2;
            out.push(ColourRole::ALL[i]);
            Ok(())
        }
        for i in 0..ColourRole::COUNT {
            visit(i, &deps, &mut state, &mut out, m)?;
        }
        order[mode.index()].copy_from_slice(&out);
    }
    Ok((sources, order))
}

fn shadow(text: &str, at: &str) -> Result<ShadowSpec, String> {
    let start = text.find("rgba(").or_else(|| text.rfind(char::is_whitespace).map(|i| i + 1)).ok_or_else(|| format!("{at}: {text:?} is not 'x y blur [spread] colour'"))?;
    let (numbers, colour) = text.split_at(start);
    let numbers: Vec<f32> = numbers.split_whitespace().map(|n| n.strip_suffix("px").unwrap_or(n).parse::<f32>()).collect::<Result<_, _>>().map_err(|_| format!("{at}: {text:?} is not 'x y blur [spread] colour'"))?;
    let colour = colour.trim();
    let ink = match reference(colour) {
        Some((name, None, alpha_text)) => ShadowInk::Role { role: named(&ColourRole::ALL, ColourRole::name, name, at)?, alpha: alpha(alpha_text, at)? },
        Some(_) => return Err(format!("{at}: {colour:?}: a shadow names a colour role, not a ramp step")),
        None => {
            let (srgb, alpha) = rgb(colour, at)?;
            ShadowInk::Literal(Colour::new(srgb, alpha))
        }
    };
    match numbers[..] {
        [x, y, blur] => Ok(ShadowSpec { x, y, blur, spread: 0.0, ink }),
        [x, y, blur, spread] => Ok(ShadowSpec { x, y, blur, spread, ink }),
        _ => Err(format!("{at}: {text:?} is not 'x y blur [spread] colour'")),
    }
}

fn split_top(text: &str) -> Vec<&str> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0, 0);
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

fn elevations(t: &Map<String, Value>) -> Result<[[[ShadowSpec; SHADOW_LAYERS]; ElevationRole::COUNT]; 2], String> {
    let mut out = crate::generated::ELEVATIONS;
    for (r, entry) in entries(t, "elevation", &ElevationRole::ALL, ElevationRole::name)?.into_iter().enumerate() {
        for mode in MODES {
            let at = format!("tokens.json elevation.{}.{}", ElevationRole::ALL[r].name(), mode_name(mode));
            let layers: Vec<ShadowSpec> = split_top(text(field(entry, mode_name(mode), &at)?, &at)?).into_iter().map(|part| shadow(part.trim(), &at)).collect::<Result<_, _>>()?;
            out[mode.index()][r] = layers.try_into().map_err(|_| format!("{at}: changing the number of shadow layers {REBUILD}"))?;
        }
    }
    Ok(out)
}

fn motions(t: &Map<String, Value>) -> Result<Motions, String> {
    let parsed: Vec<Motion> = entries(t, "motion", &MotionRole::ALL, MotionRole::name)?.into_iter().map(|entry| {
        let at = format!("tokens.json motion.{}", entry["role"].as_str().unwrap_or_default());
        let easing = text(field(entry, "easing", &at)?, &at)?;
        let easing = match easing {
            "none" => Easing::None,
            "spring(critical)" => Easing::Spring,
            other => {
                let inner = other.strip_prefix("cubic-bezier(").and_then(|rest| rest.strip_suffix(')')).ok_or_else(|| format!("{at}: easing is none, spring(critical) or cubic-bezier(x1, y1, x2, y2)"))?;
                let n: Vec<f32> = inner.split(',').map(|n| n.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| format!("{at}: {other:?} is not cubic-bezier(x1, y1, x2, y2)"))?;
                let [x1, y1, x2, y2] = n[..] else { return Err(format!("{at}: a cubic-bezier takes four numbers")) };
                Easing::CubicBezier(CubicBezier { x1, y1, x2, y2 })
            }
        };
        Ok(Motion { duration_ms: whole(field(entry, "ms", &at)?, &at)?, easing })
    }).collect::<Result<_, String>>()?;
    Ok(MOTIONS.map(|role, _| parsed[role as usize]))
}

fn themes(t: &Map<String, Value>, inputs: &[ThemeInputs; 2]) -> Result<&'static [BuiltInTheme], String> {
    let radius = entries(t, "radius", &RadiusRole::ALL, RadiusRole::name)?;
    let corners_setting = t.get("appearance").and_then(|a| a.get("corners")).ok_or("tokens.json appearance.corners: missing")?;
    let role_max = real(corners_setting.get("roleMax").ok_or("tokens.json appearance.corners.roleMax: missing")?, "tokens.json appearance.corners.roleMax")?;
    let corner_scale = real(corners_setting.get("reference").ok_or("tokens.json appearance.corners.reference: missing")?, "tokens.json appearance.corners.reference")?;
    let reference_radii = BUILT_IN_THEMES[0].style.corners.radii;
    let mut out = Vec::new();
    let listed = list(field(t, "themes", "tokens.json")?, "tokens.json themes")?;
    let ids: Vec<&str> = listed.iter().map(|value| value.get("id").and_then(Value::as_str).unwrap_or_default()).collect();
    if ids != BUILT_IN_THEMES.iter().map(|theme| theme.id).collect::<Vec<_>>() {
        return Err(format!("tokens.json themes: the themes changed; adding, removing or reordering a theme {REBUILD}"));
    }
    for (value, built) in listed.iter().zip(&BUILT_IN_THEMES) {
        let e = object(value, "tokens.json themes")?;
        let id = text(field(e, "id", "tokens.json themes")?, "tokens.json themes")?;
        let at = format!("tokens.json themes.{id}");
        let word = |table: &Map<String, Value>, key: &str, at: &str| field(table, key, at).and_then(|v| text(v, &format!("{at}.{key}")).map(str::to_owned));
        let kind = match word(e, "kind", &at)?.as_str() {
            "built-in" => ThemeKind::BuiltIn,
            "palette" => ThemeKind::Palette,
            "signature" => ThemeKind::Signature,
            other => return Err(format!("{at}.kind: {other:?} is not built-in, palette or signature")),
        };
        let built_in = kind == ThemeKind::BuiltIn;
        let half = |mode: Mode| -> Result<ThemeHalf, String> {
            if built_in {
                return Ok(ThemeHalf { inputs: inputs[mode.index()], colours: &[], series: &[] });
            }
            let at = format!("{at}.{}", mode_name(mode));
            let h = object(field(e, mode_name(mode), &at)?, &at)?;
            let colours = object(field(h, "colours", &at)?, &at)?.iter().map(|(name, value)| {
                let at = format!("{at}.colours.{name}");
                let (srgb, alpha) = rgb(text(value, &at)?, &at)?;
                Ok((named(&ColourRole::ALL, ColourRole::name, name, &at)?, Colour::new(srgb, alpha)))
            }).collect::<Result<Vec<_>, String>>()?;
            let series = list(field(h, "series", &at)?, &at)?.iter().map(|value| opaque(value, &format!("{at}.series"))).collect::<Result<Vec<_>, String>>()?;
            if series.len() > SERIES[0].len() {
                return Err(format!("{at}.series: {} colours; the palette has {} slots", series.len(), SERIES[0].len()));
            }
            Ok(ThemeHalf { inputs: theme_inputs(h, mode, &at)?, colours: Vec::leak(colours), series: Vec::leak(series) })
        };
        let st = object(field(e, "style", &at)?, &format!("{at}.style"))?;
        let sat = format!("{at}.style");
        let backdrop = match word(st, "backdrop", &sat)?.as_str() {
            "ambient" => BackdropStyle::Ambient,
            "solid" => BackdropStyle::Solid,
            "image" => BackdropStyle::Image,
            "clear" => BackdropStyle::Clear,
            other => return Err(format!("{sat}.backdrop: {other:?} is not ambient, solid, image or clear")),
        };
        let pattern = match word(st, "pattern", &sat)?.as_str() {
            "none" => Pattern::None,
            "grid" => Pattern::Grid,
            "grain" => Pattern::Grain,
            "contours" => Pattern::Contours,
            "scanlines" => Pattern::Scanlines,
            other => return Err(format!("{sat}.pattern: {other:?} is not none, grid, grain, contours or scanlines")),
        };
        let panels = match word(st, "panels", &sat)?.as_str() {
            "glass" => PanelStyle::Glass,
            "flat" => PanelStyle::Flat,
            "outlined" => PanelStyle::Outlined,
            other => return Err(format!("{sat}.panels: {other:?} is not glass, flat or outlined")),
        };
        let mut values = [0.0; RadiusRole::COUNT];
        for (r, slot) in values.iter_mut().enumerate() {
            let short = RadiusRole::ALL[r].name().trim_start_matches("radius-");
            let (value, cat) = if built_in {
                let cat = format!("tokens.json radius.{}", RadiusRole::ALL[r].name());
                (field(radius[r], "value", &cat)?.clone(), cat)
            } else {
                let cat = format!("{sat}.corners.{short}");
                (field(object(field(st, "corners", &sat)?, &sat)?, short, &sat)?.clone(), cat)
            };
            *slot = match value.as_str() {
                Some("round") => ROUND,
                _ => size(&value, &cat).map(|v| if built_in && v > role_max { ROUND } else { v })?,
            };
        }
        let fonts = object(field(st, "fonts", &sat)?, &sat)?;
        let fat = format!("{sat}.fonts");
        let kept = |now: String, built: &'static str| if now == built { built } else { String::leak(now) };
        out.push(BuiltInTheme {
            id: built.id,
            name: kept(word(e, "name", &at)?, built.name),
            mood: kept(word(e, "mood", &at)?, built.mood),
            kind,
            halves: [half(Mode::Dark)?, half(Mode::Light)?],
            style: ThemeStyle { backdrop, pattern, panels, glass: real(field(st, "glass", &sat)?, &format!("{sat}.glass"))?, corners: Corners { scale: corner_scale, radii: reference_radii.map(|role, _| values[role as usize]) } },
            fonts: ThemeFonts { titles: kept(word(fonts, "titles", &fat)?, built.fonts.titles), text: kept(word(fonts, "text", &fat)?, built.fonts.text), figures: kept(word(fonts, "figures", &fat)?, built.fonts.figures) },
        });
    }
    if out.first().is_none_or(|first| first.kind != ThemeKind::BuiltIn) || out.iter().skip(1).any(|theme| theme.kind == ThemeKind::BuiltIn) {
        return Err("tokens.json themes: the built-in theme comes first and only once".into());
    }
    Ok(Vec::leak(out))
}

fn pinned(mut tokens: Value, compiled: &Value, stale: &mut Vec<String>) -> Value {
    let mut paths: Vec<String> = ["/focusRing/colour", "/glass/saturation", "/glass/legible", "/glass/backdrop", "/lens/veil/fill", "/lens/veil/inks"].map(str::to_owned).into();
    paths.extend(GlassSurface::ALL.into_iter().flat_map(|surface| ["tint", "flatTint", "blur"].map(|key| format!("/glass/surfaces/{}/{key}", surface.name()))));
    paths.extend(LensFaceRole::ALL.into_iter().flat_map(|face| ["fill", "fillEdge", "opacity", "inks"].map(|key| format!("/lens/faces/{}/{key}", face.name()))));
    for path in paths {
        let built = compiled.pointer(&path).cloned();
        if tokens.pointer(&path).cloned() == built {
            continue;
        }
        stale.push(path.trim_start_matches('/').replace('/', "."));
        let Some((parent, key)) = path.rsplit_once('/') else { continue };
        if let Some(Value::Object(table)) = tokens.pointer_mut(parent) {
            match built {
                Some(value) => table.insert(key.to_owned(), value),
                None => table.remove(key),
            };
        }
    }
    tokens
}

fn section<'a>(t: &'a Map<String, Value>, key: &str) -> Result<(&'a Map<String, Value>, String), String> {
    let at = format!("tokens.json {key}");
    Ok((object(field(t, key, "tokens.json")?, &at)?, at))
}

fn grid(t: &Map<String, Value>) -> Result<Grid, String> {
    let (g, at) = section(t, "grid")?;
    Ok(Grid { row: size(field(g, "row", &at)?, &format!("{at}.row"))?, gap: size(field(g, "gap", &at)?, &format!("{at}.gap"))?, least: size(field(g, "least", &at)?, &format!("{at}.least"))? })
}

fn control_density(t: &Map<String, Value>) -> Result<f32, String> {
    let (d, at) = section(t, "controlDensity")?;
    let choice = text(field(d, "choice", &at)?, &format!("{at}.choice"))?;
    let scales = object(field(d, "scale", &at)?, &format!("{at}.scale"))?;
    let [compact, normal, comfortable] = DENSITIES.map(|density| field(scales, density, &format!("{at}.scale")).and_then(|value| positive(value, &format!("{at}.scale.{density}"))));
    let scale = [compact?, normal?, comfortable?];
    if !(scale[0] <= scale[1] && scale[1] <= scale[2]) {
        return Err(format!("{at}.scale: give compact <= normal <= comfortable"));
    }
    DENSITIES.iter().position(|density| *density == choice).map(|i| scale[i]).ok_or_else(|| format!("{at}.choice: {choice:?} is not one of {}", DENSITIES.join(", ")))
}

fn focus_ring(t: &Map<String, Value>) -> Result<FocusRingDesign, String> {
    let (f, at) = section(t, "focusRing")?;
    let get = |key: &str| field(f, key, &at).map(|value| (value, format!("{at}.{key}")));
    let role = |key: &str| -> Result<ColourRole, String> {
        let (value, at) = get(key)?;
        named(&ColourRole::ALL, ColourRole::name, text(value, &at)?, &at)
    };
    let (width, wat) = get("width")?;
    let (radius, rat) = get("rowRadius")?;
    let (offset, oat) = get("offset")?;
    let (gap, gat) = get("gap")?;
    Ok(FocusRingDesign {
        width: named(&StrokeRole::ALL, StrokeRole::name, text(width, &wat)?, &wat)?,
        offset: real(offset, &oat)?,
        gap: real(gap, &gat)?,
        row_radius: named(&RadiusRole::ALL, RadiusRole::name, text(radius, &rat)?, &rat)?,
        colour: role("colour")?,
        gap_colour: role("gapColour")?,
    })
}

fn per_mode(value: &Value, at: &str, read: impl Fn(&Value, &str) -> Result<f32, String>) -> Result<[f32; 2], String> {
    let table = object(value, at)?;
    let read = |mode: Mode| field(table, mode_name(mode), at).and_then(|value| read(value, &format!("{at}.{}", mode_name(mode))));
    Ok([read(Mode::Dark)?, read(Mode::Light)?])
}

fn glass(t: &Map<String, Value>) -> Result<[GlassSpec; GlassSurface::COUNT], String> {
    let (g, at) = section(t, "glass")?;
    let surfaces = object(field(g, "surfaces", &at)?, &format!("{at}.surfaces"))?;
    if let Some(name) = surfaces.keys().find(|name| !GlassSurface::ALL.iter().any(|surface| surface.name() == name.as_str())) {
        return Err(format!("{at}.surfaces.{name}: a new surface; {REBUILD}"));
    }
    let mut out = crate::generated::GLASS_SPECS;
    for (slot, surface) in out.iter_mut().zip(GlassSurface::ALL) {
        let sat = format!("{at}.surfaces.{}", surface.name());
        let spec = object(field(surfaces, surface.name(), &format!("{at}.surfaces"))?, &sat)?;
        let get = |key: &str| field(spec, key, &sat).map(|value| (value, format!("{sat}.{key}")));
        let role = |key: &str| -> Result<String, String> { get(key).and_then(|(value, at)| text(value, &at).map(str::to_owned)) };
        let (saturation, sat_at) = get("saturation")?;
        let (rim, rim_at) = get("rim")?;
        let (solid, solid_at) = get("solid")?;
        *slot = GlassSpec {
            tint: named(&ColourRole::ALL, ColourRole::name, &role("tint")?, &sat)?,
            flat_tint: named(&ColourRole::ALL, ColourRole::name, &role("flatTint")?, &sat)?,
            blur: named(&BlurRole::ALL, BlurRole::name, &role("blur")?, &sat)?,
            saturation: per_mode(saturation, &sat_at, |value, at| bounded(value, at, 0.0, Some(4.0)))?,
            rim: bounded(rim, &rim_at, 0.0, Some(1.0))?,
            solid: flag(solid, &solid_at)?,
            radius: named(&RadiusRole::ALL, RadiusRole::name, &role("radius")?, &sat)?,
            elevation: named(&ElevationRole::ALL, ElevationRole::name, &role("elevation")?, &sat)?,
        };
    }
    Ok(out)
}

fn glass_finish(t: &Map<String, Value>) -> Result<GlassFinish, String> {
    let (g, at) = section(t, "glass")?;
    let word = |key: &str| field(g, key, &at).and_then(|value| text(value, &format!("{at}.{key}")));
    Ok(GlassFinish {
        highlight: named(&ColourRole::ALL, ColourRole::name, word("highlight")?, &format!("{at}.highlight"))?,
        edge: named(&ColourRole::ALL, ColourRole::name, word("edge")?, &format!("{at}.edge"))?,
        edge_width: named(&StrokeRole::ALL, StrokeRole::name, word("edgeWidth")?, &format!("{at}.edgeWidth"))?,
        grain: bounded(field(g, "grain", &at)?, &format!("{at}.grain"), 0.0, Some(3.9))?,
    })
}

fn lens(t: &Map<String, Value>) -> Result<LensDesign, String> {
    let (g, at) = section(t, "lens")?;
    let part = |key: &str| -> Result<(&Map<String, Value>, String), String> {
        let at = format!("{at}.{key}");
        Ok((object(field(g, key, "tokens.json lens")?, &at)?, at))
    };
    let num = |table: &Map<String, Value>, key: &str, at: &str, read: fn(&Value, &str) -> Result<f32, String>| field(table, key, at).and_then(|value| read(value, &format!("{at}.{key}")));
    let unit = |value: &Value, at: &str| bounded(value, at, 0.0, Some(4.0));
    let pair = |table: &Map<String, Value>, key: &str, at: &str, read: fn(&Value, &str) -> Result<f32, String>| -> Result<[f32; 2], String> {
        let at = format!("{at}.{key}");
        let items = list(field(table, key, &at)?, &at)?;
        match &items[..] {
            [a, b] => Ok([read(a, &at)?, read(b, &at)?]),
            _ => Err(format!("{at}: give two numbers")),
        }
    };
    let ellipse = |table: &Map<String, Value>, at: &str| -> Result<Ellipse, String> { Ok(Ellipse { centre: pair(table, "centre", at, real)?, radii: pair(table, "radii", at, positive)? }) };
    let colour = |table: &Map<String, Value>, key: &str, at: &str| -> Result<ColourRole, String> {
        let at = format!("{at}.{key}");
        named(&ColourRole::ALL, ColourRole::name, text(field(table, key, &at)?, &at)?, &at)
    };
    let elevation = |table: &Map<String, Value>, key: &str, at: &str| -> Result<ElevationRole, String> {
        let at = format!("{at}.{key}");
        named(&ElevationRole::ALL, ElevationRole::name, text(field(table, key, &at)?, &at)?, &at)
    };
    let (fill, fat) = part("fill")?;
    let stops = pair(fill, "stops", &fat, real)?;
    if !(0.0 <= stops[0] && stops[0] < stops[1]) {
        return Err(format!("{fat}.stops: give two stops from 0, lowest first"));
    }
    let (sheen, shat) = part("sheen")?;
    let (spec, spat) = part("specular")?;
    let (bevel, bat) = part("bevel")?;
    let (bend, rat) = part("refraction")?;
    let refraction = Refraction { fraction: num(bend, "fraction", &rat, |v, a| bounded(v, a, 0.0, None))?, min: num(bend, "min", &rat, size)?, max: num(bend, "max", &rat, size)? };
    if refraction.min > refraction.max {
        return Err(format!("{rat}.min: {} is above {rat}.max ({})", refraction.min, refraction.max));
    }
    let (frost, frat) = part("frost")?;
    let (hover, hat) = part("hover")?;
    let (veil, vat) = part("veil")?;
    let (faces, faces_at) = part("faces")?;
    if let Some(name) = faces.keys().find(|name| !LensFaceRole::ALL.iter().any(|face| face.name() == name.as_str())) {
        return Err(format!("{faces_at}.{name}: a new face; {REBUILD}"));
    }
    let mut out_faces = crate::generated::LENS.faces;
    for (slot, face) in out_faces.iter_mut().zip(LensFaceRole::ALL) {
        let fat = format!("{faces_at}.{}", face.name());
        let f = object(field(faces, face.name(), &faces_at)?, &fat)?;
        let layer = |key: &str| f.get(key).map(|_| colour(f, key, &fat)).transpose();
        let inks = list(field(f, "inks", &fat)?, &format!("{fat}.inks"))?;
        let ink = inks.first().ok_or_else(|| format!("{fat}.inks: empty; a face names the inks drawn on it"))?;
        *slot = FaceDesign {
            fill: colour(f, "fill", &fat)?,
            fill_edge: colour(f, "fillEdge", &fat)?,
            opacity: f.get("opacity").map_or(Ok(1.0), |value| bounded(value, &format!("{fat}.opacity"), 0.0, Some(1.0)))?,
            lit: layer("lit")?,
            shade: layer("shade")?,
            ring: layer("ring")?,
            glow: layer("glow")?,
            sheen: layer("sheen")?,
            ink: named(&ColourRole::ALL, ColourRole::name, text(ink, &format!("{fat}.inks"))?, &format!("{fat}.inks"))?,
            shadow: elevation(f, "shadow", &fat)?,
        };
    }
    Ok(LensDesign {
        fill: ellipse(fill, &fat)?,
        fill_stops: stops,
        sheen: ellipse(sheen, &shat)?,
        sheen_reach: num(sheen, "reach", &shat, positive)?,
        specular: LensSpecular { offset: num(spec, "offset", &spat, real)?, spread: num(spec, "spread", &spat, real)?, blur: num(spec, "blur", &spat, size)?, ring: num(spec, "ring", &spat, size)?, glow: num(spec, "glow", &spat, size)? },
        bevel: Bevel { fraction: num(bevel, "fraction", &bat, |v, a| bounded(v, a, 0.0, Some(0.5)))?, min: num(bevel, "min", &bat, size)? },
        refraction,
        frost: FrostDesign { blur: num(frost, "blur", &frat, size)?, saturation: per_mode(field(frost, "saturation", &frat)?, &format!("{frat}.saturation"), unit)?, brightness: per_mode(field(frost, "brightness", &frat)?, &format!("{frat}.brightness"), unit)? },
        faces: out_faces,
        hover: HoverDesign {
            glow: colour(hover, "glow", &hat)?,
            lift: per_mode(field(hover, "lift", &hat)?, &format!("{hat}.lift"), unit)?,
            raise: num(hover, "raise", &hat, real)?,
            shadow: elevation(hover, "shadow", &hat)?,
            press_scale: num(hover, "pressScale", &hat, positive)?,
            press_lift: num(hover, "pressLift", &hat, unit)?,
        },
        veil: VeilDesign {
            fill: colour(veil, "fill", &vat)?,
            blur: num(veil, "blur", &vat, size)?,
            saturation: num(veil, "saturation", &vat, unit)?,
            brightness: num(veil, "brightness", &vat, unit)?,
            fade: num(veil, "fade", &vat, |v, a| bounded(v, a, 0.0, Some(1.0)))?,
            reach: num(veil, "reach", &vat, size)?,
        },
        flat: colour(g, "flat", &at)?,
    })
}
