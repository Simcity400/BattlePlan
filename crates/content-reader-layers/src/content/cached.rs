use super::{ContentRead, ReadOutcome, ReadPayload, ReadTrace, ResolvedLayers};
use crate::disk_cache::{self, Digest, KeyHasher, Witness, WitnessOutcome, Witnesses};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

impl ResolvedLayers {
    pub fn cached_content<T: Serialize + DeserializeOwned>(
        &self,
        namespace: &str,
        name: &str,
        version: u32,
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<T> {
        self.cached_content_in(false, namespace, name, version, build)
    }

    pub fn cached_recorded_content<T: Serialize + DeserializeOwned>(
        &self,
        namespace: &str,
        name: &str,
        version: u32,
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<T> {
        self.cached_content_in(true, namespace, name, version, build)
    }

    fn cached_content_in<T: Serialize + DeserializeOwned>(
        &self,
        recorded: bool,
        namespace: &str,
        name: &str,
        version: u32,
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut hasher = KeyHasher::new();
        hasher.update_str(namespace);
        hasher.update_str(name);
        hasher.update_u32(version);
        if recorded {
            hasher.update_recorded(self);
        } else {
            hasher.update_fixed(&self.context);
        }
        hasher.update_u8(u8::from(super::is_strict()));
        self.cached_serde(namespace, name, version, hasher.finish(), build)
    }

    pub fn cached_serde<T: Serialize + DeserializeOwned>(
        &self,
        namespace: &str,
        name: &str,
        version: u32,
        key: Digest,
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<T> {
        self.cached_bytes(
            namespace,
            name,
            version,
            key,
            build,
            |value| disk_cache::encode_serde(value).ok(),
            |payload| disk_cache::decode_serde(payload),
        )
    }

    pub fn cached_serde_lazy<T: Serialize + DeserializeOwned + Clone + Send + 'static>(
        &self,
        namespace: &str,
        name: &str,
        version: u32,
        key: Digest,
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<T> {
        self.cached_bytes_lazy(
            namespace,
            name,
            version,
            key,
            build,
            |value| {
                let cloned = value.clone();
                Some(move || disk_cache::encode_serde(&cloned).ok())
            },
            |payload| disk_cache::decode_serde(payload),
        )
    }


    pub fn cached_bytes<T>(
        &self,
        namespace: &str,
        name: &str,
        version: u32,
        key: Digest,
        build: impl FnOnce(&Self) -> io::Result<T>,
        encode: impl FnOnce(&T) -> Option<Vec<u8>>,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> io::Result<T> {
        let Some(path) = self.cache_entry_path_for(namespace, name, key) else {
            return build(self);
        };
        if let Some(value) =
            self.cached_entry_at(&path, version, key, |bytes, at| decode(&bytes[at..]))
        {
            return Ok(value);
        }
        let (value, witnesses) = self.witnessed(build);
        let value = value?;
        if !crate::stop::requested()
            && let Some(payload) = encode(&value)
        {
            disk_cache::write_witnessed(path, version, key, &witnesses, &payload);
        }
        Ok(value)
    }

    pub fn cached_bytes_lazy<T, F>(
        &self,
        namespace: &str,
        name: &str,
        version: u32,
        key: Digest,
        build: impl FnOnce(&Self) -> io::Result<T>,
        encode: impl FnOnce(&T) -> Option<F>,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> io::Result<T>
    where
        F: FnOnce() -> Option<Vec<u8>> + Send + 'static,
    {
        let Some(path) = self.cache_entry_path_for(namespace, name, key) else {
            return build(self);
        };
        if let Some(value) =
            self.cached_entry_at(&path, version, key, |bytes, at| decode(&bytes[at..]))
        {
            return Ok(value);
        }
        let (value, witnesses) = self.witnessed(build);
        let value = value?;
        if !crate::stop::requested()
            && let Some(job) = encode(&value)
        {
            disk_cache::write_witnessed_lazy(path, version, key, witnesses, job);
        }
        Ok(value)
    }

    pub fn cache_entry_path_for(&self, namespace: &str, name: &str, key: Digest) -> Option<PathBuf> {
        self.saved().map(|saved| saved.keyed(namespace, name, key))
    }

    pub fn cache_entry_path(&self, namespace: &str, name: &str) -> Option<PathBuf> {
        self.cache_entry_path_for(namespace, name, Digest::of(self.context))
    }

    pub fn cached_entry<T>(
        &self,
        namespace: &str,
        name: &str,
        version: u32,
        key: Digest,
        decode: impl FnOnce(&Arc<Vec<u8>>, usize) -> Option<T>,
    ) -> Option<T> {
        self.cached_entry_at(&self.cache_entry_path(namespace, name)?, version, key, decode)
    }

    pub fn cached_entry_at<T>(
        &self,
        path: &Path,
        version: u32,
        key: Digest,
        decode: impl FnOnce(&Arc<Vec<u8>>, usize) -> Option<T>,
    ) -> Option<T> {
        let (tracing, overlaid) = (self.tracing_reads(), self.shows_visual_mods());
        let (witnesses, bytes, at) = disk_cache::read_witnessed(path, version, key, tracing || overlaid)?;
        let value = decode(&bytes, at)?;
        for witness in witnesses.reads {
            let layer = witness.layer.and_then(|layer| usize::try_from(layer).ok());
            if let Some(layer) = layer.filter(|layer| overlaid && self.is_overlay_layer(*layer))
                && matches!(witness.outcome, WitnessOutcome::Bytes { .. })
            {
                self.supplied(&witness.path, |file| {
                    if file.layer == layer {
                        self.note_overlay(layer, self.layers[layer].record_name(&file.path));
                    }
                });
            }
            if tracing {
                self.trace_read(&witness.path, layer, outcome(witness.outcome));
            }
        }
        Some(value)
    }

    pub fn witnessed<T>(&self, build: impl FnOnce(&Self) -> T) -> (T, Witnesses) {
        let standing = self.standing();
        let reads = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&reads);
        let original = self.read_trace.clone();
        let mut trace = original
            .clone()
            .unwrap_or_else(|| ReadTrace::new(Arc::new(|_| {}), String::new(), None));
        trace.callback = Arc::new(move |read: ContentRead| {
            kept.lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(witness(&read));
            if let Some(original) = &original {
                (original.callback)(read);
            }
        });
        let mut reader = self.clone();
        reader.read_trace = Some(trace);
        let value = build(&reader);
        drop(reader);
        let reads = std::mem::take(&mut *reads.lock().unwrap_or_else(|error| error.into_inner()));
        (value, Witnesses { reads, standing })
    }
}

fn witness(read: &ContentRead) -> Witness {
    Witness {
        path: read.path.clone(),
        layer: read.layer.map(|layer| layer as u64),
        outcome: match &read.outcome {
            ReadOutcome::Bytes { length, digest } => WitnessOutcome::Bytes {
                length: *length,
                digest: *digest,
            },
            ReadOutcome::Probe(present) => WitnessOutcome::Probe(*present),
            ReadOutcome::Error { kind, message, payload } => WitnessOutcome::Error {
                kind: kind.clone(),
                message: message.clone(),
                payload: payload.as_ref().map(|payload| (payload.length, payload.digest)),
            },
        },
    }
}

fn outcome(witness: WitnessOutcome) -> ReadOutcome {
    match witness {
        WitnessOutcome::Bytes { length, digest } => ReadOutcome::Bytes { length, digest },
        WitnessOutcome::Probe(present) => ReadOutcome::Probe(present),
        WitnessOutcome::Error { kind, message, payload } => ReadOutcome::Error {
            kind,
            message,
            payload: payload.map(|(length, digest)| ReadPayload { length, digest }),
        },
    }
}
