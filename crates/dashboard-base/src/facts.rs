use content_reader_layers::content::facts::Pack;

pub fn in_scope<T>(pack: Option<&Pack>, work: impl FnOnce() -> T) -> T {
    engine_executable::executable_tables::scope(pack.and_then(|pack| pack.tables().ok()), work)
}
