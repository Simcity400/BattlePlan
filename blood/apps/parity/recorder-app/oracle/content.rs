
/// What the recorder does with the installation before a recording may begin, by its own functions: one line of JSON a round.
pub fn check_content(args: &[OsString]) -> Result<(), String> {
    let [game, user, cache, rounds] = args else { return Err("GAME USER CACHE ROUNDS".into()) };
    let (game, user, cache) = (PathBuf::from(game), PathBuf::from(user), PathBuf::from(cache));
    register_installed_content(Some(game.clone()), Some(user.clone()), Some(cache.clone()));
    for _ in 0..rounds.to_string_lossy().parse::<u32>().map_err(|error| error.to_string())? {
        let began = Instant::now();
        let scan = ContentScan::start(GatherOptions { game_dir: game.clone(), user_dir: user.clone(), cache_dir: cache.clone(), dlc_order: None });
        let content = scan.take()?.map_err(|error| error.to_string())?;
        let checked = began.elapsed().as_millis() as u64;
        let demand = scripted_map_capture(&content)?;
        let ready = began.elapsed().as_millis() as u64;
        println!("{}", json!({"checked": checked, "ready": ready, "files": content.stats.files, "bytes": content.stats.bytes, "hits": content.stats.cache_hits,
            "scripted_maps": demand, "mounts": content.expected_mounts, "descriptors": content.mod_descriptors}));
    }
    Ok(())
}
