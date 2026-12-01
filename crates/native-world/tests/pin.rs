#[test]
fn world_score_stored_bytes_and_version_pin() {
    let planned = bake::testing::fixed_campaign();
    let wide = bake::testing::countries_campaign(40, 100);
    let registration = dataset::Registration::Stream(&native_world::score::DATASET);
    let instance = native_world::score::SCORE.instance(native_world::score::SCORE.defaults());
    bake::testing::check_dataset(&planned, registration, &instance, &[50, 120]).unwrap();
    bake::testing::check_dataset(&wide, registration, &instance, &[45]).unwrap();
    bake::testing::assert_pin(&planned, registration, &instance, &[50, 120], 4, "7783 bytes 1bc3f9b10882effd092557600669325956ed4d4ddf17e121c32596cc346b48df");
    bake::testing::assert_pin(&wide, registration, &instance, &[45], 4, "1414 bytes 804900d1e1115645bc1915801534d7e719135a85d5a4be058a9d6ee78375232c");
}
