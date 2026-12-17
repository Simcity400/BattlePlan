
use content_reader_layers::content::diagnostics::{self, Diagnostics};
use content_reader_layers::{ResolvedLayers, script_files::ScriptPath};
use mlua::{HookTriggers, Lua, LuaOptions, StdLib, Table, Value, VmState};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

fn invalid(message: impl Into<String>) -> io::Error {
    content_reader_layers::content_error(message)
}

pub fn is_script_error(error: &io::Error) -> bool {
    content_reader_layers::is_content_error(error)
}

const HOOK_INTERVAL: u32 = 1_000_000;
const HOOK_LIMIT: u32 = 100;
const BUDGET_SPENT: &str = "define script exceeded its instruction limit";

const BUDGET_GUARD: &str = r#"
local spent, message = ...
local raise, catch, handled = error, pcall, xpcall
local function guard(...)
    if spent() then
        raise(message, 0)
    end
    return ...
end
pcall = function(...) return guard(catch(...)) end
xpcall = function(...) return guard(handled(...)) end
if type(coroutine) == "table" and coroutine.resume then
    local resume = coroutine.resume
    coroutine.resume = function(...) return guard(resume(...)) end
end
"#;

const MEMORY_LIMIT: usize = 256 << 20;

#[derive(Clone)]
pub struct Defines {
    lua: Lua,
    sealed: bool,
    spent: Arc<AtomicBool>,
}

impl std::fmt::Debug for Defines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn value(item: Value, active: &mut Vec<usize>) -> io::Result<String> {
            Ok(match item {
                Value::Nil => "nil".into(),
                Value::Boolean(v) => format!("{v:?}"),
                Value::Integer(v) => format!("{v:?}"),
                Value::Number(v) => format!("{v:?}"),
                Value::String(v) => format!("string:{:?}", v.as_bytes()),
                Value::Table(table) => {
                    let id = table.to_pointer() as usize;
                    if active.contains(&id) {
                        return Err(invalid("cyclic NDefines table"));
                    }
                    active.push(id);
                    let mut entries = Vec::new();
                    for pair in table.pairs::<Value, Value>() {
                        let (key, item) = pair.map_err(lua_error)?;
                        entries.push((value(key, active)?, value(item, active)?));
                    }
                    active.pop();
                    entries.sort();
                    format!("table:{entries:?}")
                }
                other => {
                    return Err(invalid(format!(
                        "unsupported NDefines {}",
                        other.type_name()
                    )));
                }
            })
        }
        let values = self
            .lua
            .globals()
            .raw_get::<Value>("NDefines")
            .map_err(lua_error)
            .and_then(|v| value(v, &mut Vec::new()));
        f.debug_tuple("Defines").field(&values).finish()
    }
}

#[derive(Clone)]
struct CachedDefines {
    defines: Defines,
    scripts: Vec<(ScriptPath, [u8; 32])>,
}

#[derive(Default)]
struct UnscopedDefines(std::sync::Mutex<Option<CachedDefines>>);

#[derive(Default)]
pub struct LayerDefines {
    settled: std::sync::OnceLock<(Result<Defines, Arc<io::Error>>, Diagnostics)>,
    reading: std::sync::Mutex<()>,
}

impl LayerDefines {
    fn entry((result, diagnostics): &(Result<Defines, Arc<io::Error>>, Diagnostics)) -> io::Result<&Defines> {
        diagnostics.credit();
        match result {
            Ok(defines) => Ok(defines),
            Err(error) => Err(io::Error::new(error.kind(), Arc::clone(error))),
        }
    }

    pub fn is_settled(&self) -> bool {
        self.settled.get().is_some()
    }

    pub fn read(&self, layers: &ResolvedLayers) -> io::Result<&Defines> {
        if let Some(entry) = self.settled.get() {
            return Self::entry(entry);
        }
        let _guard = self.reading.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(entry) = self.settled.get() {
            return Self::entry(entry);
        }
        let (result, diagnostics) = diagnostics::capture(|| read(layers));
        match result {
            Ok(defines) => {
                let entry = self.settled.get_or_init(|| (Ok(defines), diagnostics));
                Self::entry(entry)
            }
            Err(error) if is_script_error(&error) => {
                let entry = self.settled.get_or_init(|| (Err(Arc::new(error)), diagnostics));
                Self::entry(entry)
            }
            Err(error) => {
                diagnostics.credit();
                Err(error)
            }
        }
    }
}

pub fn for_layers(layers: &ResolvedLayers) -> io::Result<Defines> {
    layers.derived::<LayerDefines>().read(layers).cloned()
}

pub fn read(layers: &ResolvedLayers) -> io::Result<Defines> {
    if layers.is_generation_scoped() {
        let build = |layers: &ResolvedLayers| {
            let mut defines = Defines::new()?;
            for path in script_paths(layers)? {
                defines.load(&path.text(), &path.read(layers)?)?;
            }
            defines.sealed = true;
            Ok(defines)
        };
        let defines = if layers.reads_visual_defines() {
            layers.retained_product("defines Lua 5.1", 1, &[], build)?
        } else {
            layers.retained_recorded_product("defines Lua 5.1", 1, &[], build)?
        };
        return Ok(defines.as_ref().clone());
    }
    let target = if layers.reads_visual_defines() {
        layers.clone()
    } else {
        layers.recorded_or_self()?
    };
    let paths = script_paths(&target)?;
    let cache = target.derived::<UnscopedDefines>();
    let cached = cache
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    let same_paths = cached.as_ref().is_some_and(|cached| {
        cached.scripts.len() == paths.len()
            && cached
                .scripts
                .iter()
                .zip(&paths)
                .all(|((cached_path, _), path)| cached_path == path)
    });
    let (defines, digests) = if let Some(cached) = cached.filter(|_| same_paths) {
        let mut verified = Vec::with_capacity(paths.len());
        let mut changed_at = None;
        for (index, path) in paths.iter().enumerate() {
            let bytes = path.read(&target)?;
            let digest = bytes.digest();
            if digest != cached.scripts[index].1 {
                changed_at = Some((index, bytes, digest));
                break;
            }
            verified.push((path.clone(), bytes, digest));
        }
        let Some((index, changed_bytes, changed_digest)) = changed_at else {
            return Ok(cached.defines);
        };
        let mut defines = Defines::new()?;
        let mut digests = Vec::with_capacity(paths.len());
        for (path, bytes, digest) in verified {
            defines.load(&path.text(), &bytes)?;
            digests.push((path, digest));
        }
        let changed_path = &paths[index];
        defines.load(&changed_path.text(), &changed_bytes)?;
        digests.push((changed_path.clone(), changed_digest));
        for path in &paths[index + 1..] {
            let bytes = path.read(&target)?;
            defines.load(&path.text(), &bytes)?;
            digests.push((path.clone(), bytes.digest()));
        }
        defines.sealed = true;
        (defines, digests)
    } else {
        let mut defines = Defines::new()?;
        let mut digests = Vec::with_capacity(paths.len());
        for path in paths {
            let bytes = path.read(&target)?;
            defines.load(&path.text(), &bytes)?;
            digests.push((path, bytes.digest()));
        }
        defines.sealed = true;
        (defines, digests)
    };
    let mut guard = cache.0.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(cached) = guard.as_ref()
        && cached.scripts == digests
    {
        return Ok(cached.defines.clone());
    }
    *guard = Some(CachedDefines {
        defines: defines.clone(),
        scripts: digests,
    });
    Ok(defines)
}

pub(crate) fn script_paths(layers: &ResolvedLayers) -> io::Result<Vec<ScriptPath>> {
    let listed = layers.listed_layer_paths(b"common/defines/")?;
    Ok(
        load_order_paths(b"common/defines/", b"lua", listed.iter().map(Vec::as_slice))
            .into_iter()
            .map(ScriptPath::new)
            .collect(),
    )
}

pub fn load_order<'a>(
    root: &str,
    filter: &str,
    paths: impl IntoIterator<Item = &'a ScriptPath>,
) -> Vec<ScriptPath> {
    load_order_paths(
        root.as_bytes(),
        filter.as_bytes(),
        paths.into_iter().map(ScriptPath::as_bytes),
    )
    .into_iter()
    .map(ScriptPath::new)
    .collect()
}

pub fn load_order_paths<'a>(
    root: &[u8],
    filter: &[u8],
    paths: impl Iterator<Item = &'a [u8]>,
) -> Vec<Vec<u8>> {
    let mut paths: Vec<&[u8]> = paths
        .filter(|path| {
            path.len() > root.len()
                && path[..root.len()].eq_ignore_ascii_case(root)
                && path.ends_with(filter)
        })
        .map(|path| &path[root.len()..])
        .collect();
    paths.sort_by(|a, b| {
        let (a, b) = (
            a.split(|byte| *byte == b'/').collect::<Vec<_>>(),
            b.split(|byte| *byte == b'/').collect::<Vec<_>>(),
        );
        for (index, (x, y)) in a.iter().zip(&b).enumerate() {
            let (x_file, y_file) = (index + 1 == a.len(), index + 1 == b.len());
            if x != y || x_file != y_file {
                return y_file.cmp(&x_file).then_with(|| x.cmp(y));
            }
        }
        a.len().cmp(&b.len())
    });
    paths
        .into_iter()
        .map(|path| [root, path].concat())
        .collect()
}

impl Defines {
    pub fn new() -> io::Result<Self> {
        let setup_error = |error: mlua::Error| {
            io::Error::new(io::ErrorKind::InvalidData, error.to_string())
        };
        let lua = Lua::new_with(
            StdLib::STRING | StdLib::TABLE | StdLib::MATH,
            LuaOptions::default(),
        )
        .map_err(setup_error)?;
        lua.set_memory_limit(MEMORY_LIMIT).map_err(setup_error)?;
        let globals = lua.globals();
        for name in ["dofile", "loadfile", "print"] {
            globals.raw_remove(name).map_err(setup_error)?;
        }
        let hooks = Arc::new(AtomicU32::new(0));
        let spent = Arc::new(AtomicBool::new(false));
        let spending = Arc::clone(&spent);
        lua.set_global_hook(
            HookTriggers::new().every_nth_instruction(HOOK_INTERVAL),
            move |_, _| {
                if hooks.fetch_add(1, Ordering::Relaxed) >= HOOK_LIMIT {
                    spending.store(true, Ordering::Relaxed);
                    Err(mlua::Error::runtime(BUDGET_SPENT))
                } else {
                    Ok(VmState::Continue)
                }
            },
        )
        .map_err(setup_error)?;
        let checked = Arc::clone(&spent);
        let check = lua
            .create_function(move |_, ()| Ok(checked.load(Ordering::Relaxed)))
            .map_err(setup_error)?;
        lua.load(BUDGET_GUARD)
            .set_name("define instruction limit")
            .call::<()>((check, BUDGET_SPENT))
            .map_err(setup_error)?;
        Ok(Self {
            lua,
            sealed: false,
            spent,
        })
    }

    pub fn load(&self, path: &str, source: &[u8]) -> io::Result<()> {
        if self.sealed {
            return Err(invalid(
                "resolved defines are immutable; use Defines::new for a new script load",
            ));
        }
        self.run(path, source)
            .map_err(|error| invalid(format!("defines unavailable in {path}: {error}")))
    }

    fn run(&self, name: &str, source: &[u8]) -> io::Result<()> {
        self.lua
            .load(source)
            .set_name(name)
            .exec()
            .map_err(lua_error)?;
        if self.spent.load(Ordering::Relaxed) {
            return Err(invalid(BUDGET_SPENT));
        }
        Ok(())
    }

    fn value(&self, section: &str, name: &str) -> io::Result<Value> {
        let missing = || invalid(format!("missing NDefines.{section}.{name}"));
        let table = |value: Value| match value {
            Value::Table(table) => Ok(table),
            _ => Err(missing()),
        };
        let defines: Table = table(self.lua.globals().get("NDefines").map_err(lua_error)?)?;
        let section_table = table(defines.get(section).map_err(lua_error)?)?;
        section_table.get(name).map_err(lua_error)
    }

    pub fn number(&self, section: &str, name: &str) -> io::Result<f64> {
        number(self.value(section, name)?)
            .ok_or_else(|| invalid(format!("NDefines.{section}.{name} is not a number")))
    }

    pub fn int32(&self, section: &str, name: &str) -> io::Result<i32> {
        let Some(value) = number(self.value(section, name)?) else {
            return Ok(0);
        };
        let value = value.trunc();
        let wide = if (-(2.0_f64.powi(63))..2.0_f64.powi(63)).contains(&value) {
            value as i64
        } else {
            i64::MIN
        };
        Ok(wide as i32)
    }

    pub fn boolean(&self, section: &str, name: &str) -> io::Result<bool> {
        match self.value(section, name)? {
            Value::Boolean(value) => Ok(value),
            _ => Err(invalid(format!(
                "NDefines.{section}.{name} is not a boolean"
            ))),
        }
    }

    pub fn text(&self, section: &str, name: &str) -> io::Result<String> {
        match self.value(section, name)? {
            Value::String(text) => Ok(text.to_str().map_err(lua_error)?.to_owned()),
            _ => Err(invalid(format!(
                "NDefines.{section}.{name} is not a string"
            ))),
        }
    }

    pub fn numbers(&self, section: &str, name: &str) -> io::Result<Vec<f64>> {
        let refuse = |what: &str| invalid(format!("NDefines.{section}.{name} {what}"));
        let Value::Table(table) = self.value(section, name)? else {
            return Err(refuse("is not a table"));
        };
        table
            .pairs::<Value, Value>()
            .map(|pair| {
                number(pair.map_err(lua_error)?.1).ok_or_else(|| refuse("holds a non-number"))
            })
            .collect()
    }

    pub fn number_lists(&self, section: &str, name: &str) -> io::Result<Vec<Vec<f64>>> {
        let refuse = |what: &str| invalid(format!("NDefines.{section}.{name} {what}"));
        let Value::Table(table) = self.value(section, name)? else {
            return Err(refuse("is not a table"));
        };
        table
            .pairs::<Value, Value>()
            .map(|pair| {
                let Value::Table(inner) = pair.map_err(lua_error)?.1 else {
                    return Err(refuse("holds a non-table"));
                };
                inner
                    .pairs::<Value, Value>()
                    .map(|pair| {
                        number(pair.map_err(lua_error)?.1)
                            .ok_or_else(|| refuse("holds a non-number"))
                    })
                    .collect()
            })
            .collect()
    }

    pub fn strings(&self, section: &str, name: &str) -> io::Result<Vec<String>> {
        let refuse = |what: &str| invalid(format!("NDefines.{section}.{name} {what}"));
        let Value::Table(table) = self.value(section, name)? else {
            return Err(refuse("is not a table"));
        };
        table
            .pairs::<Value, Value>()
            .map(|pair| match pair.map_err(lua_error)?.1 {
                Value::String(text) => Ok(text.to_str().map_err(lua_error)?.to_owned()),
                _ => Err(refuse("holds a non-string")),
            })
            .collect()
    }

    pub fn fixed5_array(&self, section: &str, name: &str) -> io::Result<Vec<i64>> {
        self.numbers(section, name)?
            .into_iter()
            .map(|value| {
                fixed5(value)
                    .map_err(|error| invalid(format!("NDefines.{section}.{name}: {error}")))
            })
            .collect()
    }

    pub fn fixed5(&self, section: &str, name: &str) -> io::Result<i64> {
        fixed5(self.number(section, name)?)
            .map_err(|error| invalid(format!("NDefines.{section}.{name}: {error}")))
    }
}

fn number(value: Value) -> Option<f64> {
    match value {
        Value::Number(value) => Some(value),
        Value::Integer(value) => Some(value as f64),
        _ => None,
    }
}

fn lua_error(error: mlua::Error) -> io::Error {
    invalid(error.to_string())
}

pub const GRAPHICS_SECTIONS: [&str; 6] = [
    "NGraphics",
    "NAirGfx",
    "NInterface",
    "NFrontend",
    "NMapMode",
    "NMapIcons",
];

impl Defines {
    pub fn graphics_for(&self, layers: &ResolvedLayers) -> Defines {
        let Some(stack) = layers.presentation_defines() else {
            return self.clone();
        };
        match read(stack).and_then(|shown| self.with_graphics_of(&shown)) {
            Ok((graphics, kept)) => {
                for why in kept {
                    layers.note_overlay_refusal(format!(
                        "graphics define {why}, from {}",
                        stack.visual_mod_names().join(", ")
                    ));
                }
                graphics
            }
            Err(error) => {
                layers.note_overlay_refusal(format!(
                    "graphics defines of {} ({error})",
                    stack.visual_mod_names().join(", ")
                ));
                self.clone()
            }
        }
    }

    pub fn with_graphics_of(&self, shown: &Defines) -> io::Result<(Defines, Vec<String>)> {
        let mut graphics = Defines::new()?;
        let lua = &graphics.lua;
        let root = |defines: &Defines| -> io::Result<Option<Table>> {
            match defines
                .lua
                .globals()
                .raw_get::<Value>("NDefines")
                .map_err(lua_error)?
            {
                Value::Table(table) => Ok(Some(table)),
                _ => Ok(None),
            }
        };
        let section = |table: &Option<Table>, name: &str| -> io::Result<Option<Table>> {
            match table {
                Some(table) => match table.raw_get::<Value>(name).map_err(lua_error)? {
                    Value::Table(section) => Ok(Some(section)),
                    _ => Ok(None),
                },
                None => Ok(None),
            }
        };
        let field = |table: &Option<Table>, name: &str| -> io::Result<Value> {
            match table {
                Some(table) => table.raw_get::<Value>(name).map_err(lua_error),
                None => Ok(Value::Nil),
            }
        };
        let (recorded, mods) = (root(self)?, root(shown)?);
        let into = lua.create_table().map_err(lua_error)?;
        let mut from_recording = Copier::new(lua);
        let mut graphics_from_recording = Copier::new(lua);
        let mut from_mods = Copier::new(lua);
        let mut in_recording = Copier::new(&self.lua);
        let mut in_mods = Copier::new(&shown.lua);
        if let Some(recorded) = &recorded {
            for pair in recorded.pairs::<Value, Value>() {
                let (key, value) = pair.map_err(lua_error)?;
                let copier = if graphics_section(&key) {
                    &mut graphics_from_recording
                } else {
                    &mut from_recording
                };
                into.raw_set(copier.copy(key)?, copier.copy(value)?)
                    .map_err(lua_error)?;
            }
        }
        let mut kept = Vec::new();
        for name in GRAPHICS_SECTIONS {
            let ours = section(&recorded, name)?;
            let theirs = match field(&mods, name)? {
                Value::Table(theirs) => theirs,
                Value::Nil if ours.is_none() => continue,
                other => {
                    kept.push(format!(
                        "NDefines.{name} ({})",
                        change(&other, &field(&recorded, name)?)
                    ));
                    continue;
                }
            };
            let target = match into.raw_get::<Value>(name).map_err(lua_error)? {
                Value::Table(table) => table,
                _ => {
                    let table = lua.create_table().map_err(lua_error)?;
                    into.raw_set(name, table.clone()).map_err(lua_error)?;
                    table
                }
            };
            for pair in theirs.pairs::<Value, Value>() {
                let (key, value) = pair.map_err(lua_error)?;
                let recorded_value = match &ours {
                    Some(ours) => ours
                        .raw_get::<Value>(in_recording.copy(key.clone())?)
                        .map_err(lua_error)?,
                    None => Value::Nil,
                };
                if !recorded_value.is_nil() && kind(&recorded_value) != kind(&value) {
                    kept.push(format!(
                        "NDefines.{name}.{} ({})",
                        key_text(&key),
                        change(&value, &recorded_value)
                    ));
                    continue;
                }
                target
                    .raw_set(from_mods.copy(key)?, from_mods.copy(value)?)
                    .map_err(lua_error)?;
            }
            if let Some(ours) = &ours {
                for pair in ours.pairs::<Value, Value>() {
                    let (key, value) = pair.map_err(lua_error)?;
                    let theirs_value = theirs
                        .raw_get::<Value>(in_mods.copy(key.clone())?)
                        .map_err(lua_error)?;
                    if theirs_value.is_nil() {
                        kept.push(format!(
                            "NDefines.{name}.{} ({})",
                            key_text(&key),
                            change(&Value::Nil, &value)
                        ));
                    }
                }
            }
        }
        lua.globals().raw_set("NDefines", into).map_err(lua_error)?;
        graphics.sealed = true;
        kept.sort();
        Ok((graphics, kept))
    }
}

fn graphics_section(key: &Value) -> bool {
    matches!(key, Value::String(name) if GRAPHICS_SECTIONS
        .iter()
        .any(|section| &*name.as_bytes() == section.as_bytes()))
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Integer(_) | Value::Number(_) => "number",
        other => other.type_name(),
    }
}

fn key_text(key: &Value) -> String {
    match key {
        Value::String(text) => String::from_utf8_lossy(&text.as_bytes()).into_owned(),
        Value::Integer(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        other => other.type_name().to_owned(),
    }
}

fn change(theirs: &Value, ours: &Value) -> String {
    if theirs.is_nil() {
        format!("deleted where the recording has {}", kind(ours))
    } else {
        format!("{} where the recording has {}", kind(theirs), kind(ours))
    }
}

struct Copier<'a> {
    into: &'a Lua,
    copied: std::collections::HashMap<*const std::ffi::c_void, Table>,
}

impl<'a> Copier<'a> {
    fn new(into: &'a Lua) -> Self {
        Self {
            into,
            copied: std::collections::HashMap::new(),
        }
    }

    fn copy(&mut self, value: Value) -> io::Result<Value> {
        Ok(match value {
            Value::Nil | Value::Boolean(_) | Value::Integer(_) | Value::Number(_) => value,
            Value::String(text) => Value::String(
                self.into
                    .create_string(&*text.as_bytes())
                    .map_err(lua_error)?,
            ),
            Value::Table(table) => {
                let id = table.to_pointer();
                if let Some(copied) = self.copied.get(&id) {
                    return Ok(Value::Table(copied.clone()));
                }
                let copied = self.into.create_table().map_err(lua_error)?;
                self.copied.insert(id, copied.clone());
                for pair in table.pairs::<Value, Value>() {
                    let (key, item) = pair.map_err(lua_error)?;
                    let (key, item) = (self.copy(key)?, self.copy(item)?);
                    copied.raw_set(key, item).map_err(lua_error)?;
                }
                Value::Table(copied)
            }
            other => {
                return Err(invalid(format!(
                    "unsupported NDefines {}",
                    other.type_name()
                )));
            }
        })
    }
}

pub fn fixed5(value: f64) -> io::Result<i64> {
    let value = value as f32;
    let sign = if value >= 0.0 { 1.0_f32 } else { 0.0 };
    let rounded = (sign + value * 100_000.0_f32) - 0.5_f32;
    if !rounded.is_finite() || rounded < i64::MIN as f32 || rounded >= -(i64::MIN as f32) {
        return Err(invalid("numeric define is outside signed fixed5 range"));
    }
    Ok(rounded as i64)
}
