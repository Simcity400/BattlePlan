use std::sync::Arc;

pub trait Lookup: Sync {
    fn defines(&self, key: &str) -> bool;
    fn withheld(&self, key: &str) -> Option<&str>;
    fn is_empty(&self) -> bool;
    fn localise(&self, key: &[u8]) -> Result<String, String>;
    fn localise_texts(
        &self,
        key: &[u8],
        texts: &[(&str, &str)],
        deferred: &[&str],
    ) -> Result<Result<String, String>, usize>;
}

impl<T: Lookup + ?Sized> Lookup for &T {
    fn defines(&self, key: &str) -> bool {
        (**self).defines(key)
    }
    fn withheld(&self, key: &str) -> Option<&str> {
        (**self).withheld(key)
    }
    fn is_empty(&self) -> bool {
        (**self).is_empty()
    }
    fn localise(&self, key: &[u8]) -> Result<String, String> {
        (**self).localise(key)
    }
    fn localise_texts(
        &self,
        key: &[u8],
        texts: &[(&str, &str)],
        deferred: &[&str],
    ) -> Result<Result<String, String>, usize> {
        (**self).localise_texts(key, texts, deferred)
    }
}

impl<T: Lookup + Send + ?Sized> Lookup for Arc<T> {
    fn defines(&self, key: &str) -> bool {
        (**self).defines(key)
    }
    fn withheld(&self, key: &str) -> Option<&str> {
        (**self).withheld(key)
    }
    fn is_empty(&self) -> bool {
        (**self).is_empty()
    }
    fn localise(&self, key: &[u8]) -> Result<String, String> {
        (**self).localise(key)
    }
    fn localise_texts(
        &self,
        key: &[u8],
        texts: &[(&str, &str)],
        deferred: &[&str],
    ) -> Result<Result<String, String>, usize> {
        (**self).localise_texts(key, texts, deferred)
    }
}
