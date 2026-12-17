use content_reader_layers::{ResolvedLayers, content::LayerSource};
use content_reader_image::native::Decode;
use std::{
    cmp::Ordering,
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

#[derive(Clone, Debug, Default)]
pub struct AssetKey(Option<Arc<Identity>>);

#[derive(Debug)]
struct Identity {
    entity: Arc<str>,
    namespace: Arc<[ContentLayer]>,
    role: Role,
    contract: (u32, bool),
    fingerprint: u64,
    display: OnceLock<Arc<map_display_data::buildings::AssetKey>>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct ContentLayer {
    id: String,
    source: PathBuf,
    archive: bool,
    replace_paths: Vec<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Role {
    Selected,
    RecordedRetry,
    RecordedCounterpart,
}

#[derive(Default)]
struct Namespaces(Mutex<Vec<Arc<[ContentLayer]>>>);

pub type ActorAddress = (u64, AssetKey, u32, u32);

pub(super) fn namespace(layers: &ResolvedLayers) -> Arc<[ContentLayer]> {
    namespace_for(layers, layers)
}

pub(super) fn namespace_for(
    layers: &ResolvedLayers,
    session: &ResolvedLayers,
) -> Arc<[ContentLayer]> {
    let cache = session.derived::<Namespaces>();
    let mut namespaces = cache.0.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(known) = namespaces.iter().find(|known| {
        known.len() == layers.layers.len()
            && known.iter().zip(&layers.layers).all(|(known, layer)| {
                let (source, archive) = match &layer.source {
                    LayerSource::Folder(path) => (path, false),
                    LayerSource::Archive(path) => (path, true),
                };
                known.id == layer.id
                    && &known.source == source
                    && known.archive == archive
                    && known.replace_paths == layer.replace_paths
            })
    }) {
        return Arc::clone(known);
    }
    let namespace: Arc<[ContentLayer]> = layers
        .layers
        .iter()
        .map(|layer| {
            let (source, archive) = match &layer.source {
                LayerSource::Folder(path) => (path.clone(), false),
                LayerSource::Archive(path) => (path.clone(), true),
            };
            ContentLayer {
                id: layer.id.clone(),
                source,
                archive,
                replace_paths: layer.replace_paths.clone(),
            }
        })
        .collect();
    namespaces.push(Arc::clone(&namespace));
    namespace
}

impl Identity {
    fn key(
        entity: Arc<str>,
        namespace: Arc<[ContentLayer]>,
        role: Role,
        contract: (u32, bool),
    ) -> AssetKey {
        let mut hash = DefaultHasher::new();
        (&entity, &namespace, role, contract).hash(&mut hash);
        AssetKey(Some(Arc::new(Self {
            entity,
            namespace,
            role,
            contract,
            fingerprint: hash.finish(),
            display: OnceLock::new(),
        })))
    }

    fn compare(&self, other: &Self) -> Ordering {
        self.entity
            .cmp(&other.entity)
            .then_with(|| {
                if Arc::ptr_eq(&self.namespace, &other.namespace) {
                    Ordering::Equal
                } else {
                    self.namespace.cmp(&other.namespace)
                }
            })
            .then_with(|| self.role.cmp(&other.role))
            .then_with(|| self.contract.cmp(&other.contract))
    }
}

impl PartialEq for AssetKey {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.compare(b) == Ordering::Equal,
            (None, None) => true,
            _ => false,
        }
    }
}
impl Eq for AssetKey {}
impl PartialOrd for AssetKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for AssetKey {
    fn cmp(&self, other: &Self) -> Ordering {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => Ordering::Equal,
            (Some(a), Some(b)) => a.compare(b),
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
        }
    }
}
impl Hash for AssetKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0
            .as_ref()
            .map_or(0, |identity| identity.fingerprint)
            .hash(state);
    }
}

impl AssetKey {
    pub fn display(&self) -> Arc<map_display_data::buildings::AssetKey> {
        use map_display_data::buildings::{AssetKey, AssetLayer};
        match &self.0 {
            None => Arc::new(AssetKey::Unbound {}),
            Some(identity) => Arc::clone(identity.display.get_or_init(|| {
                Arc::new(AssetKey::Selected {
                    entity: identity.entity.to_string(),
                    namespace: identity
                        .namespace
                        .iter()
                        .map(|layer| AssetLayer {
                            id: layer.id.clone(),
                            source: layer.source.as_os_str().as_encoded_bytes().to_vec(),
                            platform: std::env::consts::OS.into(),
                            archive: layer.archive,
                            replace_paths: layer.replace_paths.clone(),
                        })
                        .collect(),
                    role: match identity.role {
                        Role::Selected => 0,
                        Role::RecordedRetry => 1,
                        Role::RecordedCounterpart => 2,
                    },
                    contract: identity.contract.0,
                    force_pow2_textures: identity.contract.1,
                })
            })),
        }
    }
    pub(super) fn selected(name: &str, namespace: Arc<[ContentLayer]>, decode: Decode) -> Self {
        Identity::key(
            name.into(),
            namespace,
            Role::Selected,
            (1, decode.force_pow2_textures),
        )
    }

    pub(super) fn recorded(&mut self, counterpart: bool) {
        let identity = self.0.as_ref().expect("a baked asset has an identity");
        *self = Identity::key(
            Arc::clone(&identity.entity),
            Arc::clone(&identity.namespace),
            if counterpart {
                Role::RecordedCounterpart
            } else {
                Role::RecordedRetry
            },
            identity.contract,
        );
    }

}
