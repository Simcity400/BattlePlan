use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use content_reader_layers::content::facts::{Pack, PackSource};
use content_reader_layers::content::{ResolveOptions, ResolvedContent, playback};
use content_reader_localisation::localisation::{self, Localisation};
use dataset::army::Groups;
use dataset::Names;
use engine_executable::executable_tables::{self, Tables};
use replay_data::identity::Identity;

struct Opened {
    content: ResolvedContent,
    tables: Option<Tables>,
}

pub(crate) struct Content {
    pack: Arc<Vec<u8>>,
    identity: Identity,
    opened: OnceLock<Result<Opened, String>>,
    localisation: OnceLock<Result<Arc<Localisation>, String>>,
}

impl Content {
    pub(crate) fn new(pack: Arc<Vec<u8>>, identity: Identity) -> Self {
        Self { pack, identity, opened: OnceLock::new(), localisation: OnceLock::new() }
    }

    fn opened(&self) -> Result<&Opened, String> {
        self.opened
            .get_or_init(|| {
                let source: Arc<dyn PackSource> = Arc::clone(&self.pack) as Arc<dyn PackSource>;
                let pack = Pack::open(source, 0, self.pack.len() as u64).map_err(|error| format!("the recording's game facts cannot be read: {error}"))?;
                if let Some(why) = pack.binding_differs(&self.identity) {
                    return Err(why);
                }
                let tables = pack.tables().ok();
                let options = ResolveOptions { game_dir: PathBuf::new(), user_dir: PathBuf::new(), cache_dir: PathBuf::new() };
                let content = playback(&self.identity, Ok(Arc::new(pack)), &options).map_err(|error| format!("The recording's content stack is unreadable: {error}"))?;
                Ok(Opened { content, tables })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    fn language(&self) -> &str {
        let language = &self.identity.language;
        language.strip_prefix("l_").unwrap_or(language)
    }

    fn localisation(&self) -> Result<Arc<Localisation>, String> {
        self.localisation
            .get_or_init(|| {
                let opened = self.opened()?;
                executable_tables::scope(opened.tables, || {
                    localisation::read_shared(&opened.content.layers, self.language(), |layers, language| localisation::read(layers, language).and_then(Localisation::packed))
                })
                .map_err(|error| format!("The recording's localisation is unreadable: {error}"))
            })
            .clone()
    }

    pub(crate) fn names(&self) -> Names {
        match self.localisation() {
            Ok(localisation) => crate::names::recorded(localisation),
            Err(error) => Names::unavailable(format!("Content names are unavailable from the recording's own facts: {error}")),
        }
    }

    pub(crate) fn groups(&self) -> Groups {
        let Ok(opened) = self.opened() else { return Groups::default() };
        let localisation = self.localisation().ok();
        executable_tables::scope(opened.tables, || {
            let units = content_reader_key_names::unit_leader::sub_units(&opened.content.layers).ok();
            crate::groups::groups(units.as_ref(), localisation.as_deref())
        })
    }
}
