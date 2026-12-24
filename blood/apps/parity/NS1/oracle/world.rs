//! The made-up game of the pull request's tests with its recording, written to a folder, once without a mod and once with each of its four.

use crate::navy;
use std::path::Path;

/// DIR/game, and for each of the five DIR/users/NAME and DIR/recordings/NAME.battleplan. The game is the same for all of them.
pub fn write(into: &Path) -> Result<(), String> {
    let worlds = [
        ("plain", None),
        ("guns", Some(navy::gun_mod())),
        ("no-admiral", Some(navy::no_admiral_mod())),
        ("rough-sea", Some(navy::rough_sea_mod())),
        ("long-dusk", Some(navy::long_dusk_mod())),
    ];
    let room = std::env::temp_dir().join(format!("navy-world-{}", std::process::id()));
    std::fs::create_dir_all(&room).map_err(|error| format!("{}: {error}", room.display()))?;
    std::fs::create_dir_all(into.join("recordings")).map_err(|error| format!("{}: {error}", into.display()))?;
    for (name, layer) in worlds {
        let world = navy::world(&room, name, layer.into_iter().collect());
        if name == "plain" {
            copy(&world.game.game_dir, &into.join("game"))?;
        }
        copy(&world.game.user_dir, &into.join("users").join(name))?;
        let recording = into.join("recordings").join(format!("{name}.battleplan"));
        std::fs::copy(&world.recording, &recording).map_err(|error| format!("{}: {error}", recording.display()))?;
        println!("{name}: {} bytes recorded", std::fs::metadata(&recording).map_or(0, |held| held.len()));
    }
    let _ = std::fs::remove_dir_all(&room);
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("{} to {}: {error}", from.display(), to.display());
    std::fs::create_dir_all(to).map_err(failed)?;
    for entry in std::fs::read_dir(from).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target).map_err(failed)?;
        }
    }
    Ok(())
}
