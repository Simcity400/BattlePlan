use super::{Compiled, Compiler};
use content_reader_layers::content::diagnostics::{Diagnostics as ContentDiagnostics, Once};
use content_reader_gui::pdxshader::program::{Program, Technique};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

const ABI: &str = "pdxshader-14/dxc-1.9.0.5402-0d3ee6b55/hlsl2016/dx-layout/naga-30.0.1";

pub trait Compile: Send + Sync {
    fn compile(
        &self,
        source: &Program,
        technique: &Technique,
        defines: &[String],
    ) -> Result<Compiled, String>;
    fn retry(&self) {}
}
impl Compile for Compiler {
    fn compile(&self, p: &Program, t: &Technique, d: &[String]) -> Result<Compiled, String> {
        Compiler::compile(self, p, t, d)
    }
}
struct Runtime {
    discover: fn() -> Result<Compiler, String>,
    found: Mutex<Option<Arc<Result<Compiler, String>>>>,
}
impl Default for Runtime {
    fn default() -> Self {
        Self {
            discover: Compiler::discover,
            found: Mutex::new(None),
        }
    }
}
impl Compile for Runtime {
    fn compile(&self, p: &Program, t: &Technique, d: &[String]) -> Result<Compiled, String> {
        let found = Arc::clone(
            self.found
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get_or_insert_with(|| Arc::new((self.discover)())),
        );
        match &*found {
            Ok(compiler) => compiler.compile(p, t, d),
            Err(reason) => Err(format!(
                "effect {:?}, technique {:?}: {reason}",
                p.effect, t.name
            )),
        }
    }
    fn retry(&self) {
        let mut found = self.found.lock().unwrap_or_else(|error| error.into_inner());
        if found.as_deref().is_some_and(Result::is_err) {
            *found = None;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Diagnostics {
    pub compiled: u64,
    pub disk_hits: u64,
    pub generated_bytes: u64,
    pub refused: BTreeMap<String, u64>,
    pub warnings: BTreeMap<String, u64>,
}

const SHADER_CACHE_VERSION: u32 = 3;

fn shader_entry_key(key: &str) -> content_reader_layers::disk_cache::Digest {
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("shader_cache/v3");
    hasher.update_str(ABI);
    hasher.update_str(key);
    hasher.finish()
}

type Cached = Arc<Once<Result<Arc<Compiled>, String>>>;

static COMPILED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static DISK_HITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn totals() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (COMPILED.load(Relaxed), DISK_HITS.load(Relaxed))
}

pub(crate) fn persisted_cache_dir() -> Option<PathBuf> {
    PERSISTED
        .get()
        .and_then(|res| res.as_ref().ok())
        .and_then(|root| root.parent())
        .and_then(|root| root.parent())
        .map(PathBuf::from)
}

pub struct Cache {
    root: Option<PathBuf>,
    compiler: Arc<dyn Compile>,
    diagnostics: Mutex<Diagnostics>,
    entries: Mutex<BTreeMap<String, Cached>>,
    warning: Option<String>,
}

static PERSISTED: std::sync::OnceLock<Result<PathBuf, String>> = std::sync::OnceLock::new();

pub fn persist_in(folders: &platform::Folders) {
    PERSISTED.get_or_init(|| {
        folders.cache().map(|root| root.join("shader-cache").join("v2")).map_err(|error| error.to_string())
    });
}

static UNCHOSEN: std::sync::Once = std::sync::Once::new();

impl Default for Cache {
    fn default() -> Self {
        let Some(root) = PERSISTED.get() else {
            UNCHOSEN.call_once(|| {
                eprintln!("shader cache: this process chose no folder for compiled shaders, so they are compiled again on every run");
            });
            return Self::new(None, Arc::new(Runtime::default()));
        };
        let mut cache = Self::new(root.as_ref().ok().cloned(), Arc::new(Runtime::default()));
        if let Err(unset) = root {
            let warning = format!("{unset}: compiled shaders are not persisted");
            cache.warn(warning.clone());
            cache.warning = Some(warning);
        }
        cache
    }
}

impl Cache {
    pub fn new(root: Option<PathBuf>, compiler: Arc<dyn Compile>) -> Self {
        Self {
            root,
            compiler,
            diagnostics: Mutex::new(Diagnostics::default()),
            entries: Mutex::new(BTreeMap::new()),
            warning: None,
        }
    }
    pub fn diagnostics(&self) -> Diagnostics {
        self.diagnostics.lock().unwrap().clone()
    }
    pub fn retry_failures(&self) {
        self.compiler.retry();
        self.entries
            .lock()
            .unwrap()
            .retain(|_, entry| !matches!(entry.peek(), Some(Err(_))));
    }
    fn warn(&self, warning: String) {
        ContentDiagnostics::shader(warning.clone());
        *self
            .diagnostics
            .lock()
            .unwrap()
            .warnings
            .entry(warning)
            .or_default() += 1;
    }
    pub fn refuse(&self, reason: &str) {
        *self
            .diagnostics
            .lock()
            .unwrap()
            .refused
            .entry(reason.into())
            .or_default() += 1;
    }
    pub fn key(
        source: &Program,
        technique: &Technique,
        defines: &[String],
    ) -> Result<String, String> {
        let mut hash = Sha256::new();
        hash.update(ABI);
        hash.update(source.identity);
        for stage in [
            content_reader_gui::pdxshader::program::Stage::Vertex,
            content_reader_gui::pdxshader::program::Stage::Pixel,
        ] {
            let text = source.hlsl(technique, stage, defines)?;
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
        }
        let bytes: [u8; 32] = hash.finalize().into();
        Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
    }
    pub fn get(
        &self,
        source: &Program,
        technique: &Technique,
        defines: &[String],
    ) -> Result<Arc<Compiled>, String> {
        if let Some(warning) = &self.warning {
            ContentDiagnostics::shader(warning.clone());
        }
        let key = Self::key(source, technique, defines)?;
        let entry = self
            .entries
            .lock()
            .unwrap()
            .entry(key.clone())
            .or_default()
            .clone();
        entry
            .get_or_init(|| self.load_or_compile(key, source, technique, defines))
            .clone()
    }
    fn load_or_compile(
        &self,
        key: String,
        source: &Program,
        technique: &Technique,
        defines: &[String],
    ) -> Result<Arc<Compiled>, String> {
        let path = self
            .root
            .as_ref()
            .map(|root| root.join(format!("{key}.bin")));
        let entry_key = shader_entry_key(&key);
        if let Some(path) = &path
            && path.exists()
        {
            if let Some(program) = content_reader_layers::disk_cache::read_verified_serde::<Compiled>(
                path,
                SHADER_CACHE_VERSION,
                entry_key,
            ) {
                self.diagnostics.lock().unwrap().disk_hits += 1;
                DISK_HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Ok(Arc::new(program));
            }
            self.warn(format!(
                "invalid shader cache {}: recompiling",
                path.display()
            ));
        }
        let compiled = self.compiler.compile(source, technique, defines)?;
        {
            let mut stats = self.diagnostics.lock().unwrap();
            stats.compiled += 1;
            COMPILED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            stats.generated_bytes +=
                (compiled.vertex.wgsl.len() + compiled.pixel.wgsl.len()) as u64;
        }
        if let Some(path) = path
            && let Err(error) = content_reader_layers::disk_cache::write_verified_serde(
                &path,
                SHADER_CACHE_VERSION,
                entry_key,
                &compiled,
            )
        {
            self.warn(format!("shader cache {}: {error}", path.display()));
        }
        Ok(Arc::new(compiled))
    }
}
