use engine_executable::build::hash_executable;
use engine_sites::Located;
use std::path::Path;

pub(crate) fn locate(path: &Path, base: usize) -> Result<&'static Located, String> {
    let file = std::fs::read(path).map_err(|e| e.to_string())?;
    let exe = hash_executable(file.as_slice()).map_err(|e| e.to_string())?;
    engine_sites::install_file(&file, &exe.sha256, base, engine_executable::fixed_tokens::check).map_err(|withheld| withheld.to_string())
}

