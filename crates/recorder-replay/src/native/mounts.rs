use engine_native_memory::{Memory, read};
use engine_sites::Rva;

use super::game::Game;

const SEARCH_PATH: Rva = Rva(0x481a3f0);

impl Game {
    pub(super) fn verify_content(&self, expected: &[String]) -> Result<(), String> {
        let search = read::<u64>(self, self.site(SEARCH_PATH)?)
            .filter(|&address| address != 0)
            .ok_or("Native HOI4 content search path unavailable")?;
        verify_mounts(self, search as usize, expected)
    }
}

// The engine returns a null-terminated list, highest priority first. Compare
// the actual mounted paths, including the user folder and integrated DLC.
fn verify_mounts(memory: &impl Memory, list: usize, expected: &[String]) -> Result<(), String> {
    let entry = |index: usize| {
        list.checked_add(index.checked_mul(8)?)
            .and_then(|at| read::<u64>(memory, at))
            .and_then(|address| usize::try_from(address).ok())
    };
    for (index, path) in expected.iter().enumerate() {
        let address = entry(index)
            .filter(|&value| value != 0)
            .ok_or_else(|| format!("Missing HOI4 content mount {path} at priority {index}"))?;
        let name = path.trim_end_matches('/');
        let mut bytes = vec![0; name.len() + 1];
        let matches = memory.copy(address, &mut bytes)
            && bytes[..name.len()] == *name.as_bytes()
            && match bytes[name.len()] {
                0 => true,
                b'/' => address.checked_add(bytes.len()).and_then(|at| read::<u8>(memory, at)) == Some(0),
                _ => false,
            };
        if !matches {
            return Err(format!(
                "Mounted HOI4 content differs at priority {index}, expected {path}"
            ));
        }
    }
    if entry(expected.len()) != Some(0) {
        return Err("HOI4 has extra or unreadable content mounts".to_owned());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn recorder_oracle_native_content_requires_the_complete_ordered_mounts() {
    use engine_native_memory::memory::SliceMemory;

    let mut bytes = [0; 80];
    bytes[..8].copy_from_slice(&32_u64.to_le_bytes());
    bytes[8..16].copy_from_slice(&56_u64.to_le_bytes());
    bytes[24..32].copy_from_slice(b"/mods/X/");
    bytes[48..53].copy_from_slice(b"/game");
    let memory = SliceMemory { base: 8, bytes: &bytes };
    let expected = ["/mods/X".to_owned(), "/game".to_owned()];
    verify_mounts(&memory, 8, &expected).unwrap();
    assert!(verify_mounts(&memory, 8, &expected[..1]).is_err());
    assert!(verify_mounts(&memory, 8, &["/mods/x".into(), "/game".into()]).is_err());
    assert!(verify_mounts(&memory, 8, &["/game".into(), "/mods/X".into()]).is_err());
    assert!(verify_mounts(&memory, 8, &["/mods/X".into(), "/game".into(), "/extra".into()]).is_err());
}
