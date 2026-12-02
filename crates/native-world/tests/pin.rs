#[test]
fn world_score_stored_bytes_and_version_pin() {
    let planned = bake::testing::fixed_campaign();
    let wide = bake::testing::countries_campaign(40, 100);
    let registration = dataset::Registration::Stream(&native_world::score::DATASET);
    let instance = native_world::score::SCORE.instance(native_world::score::SCORE.defaults());
    bake::testing::check_dataset(&planned, registration, &instance, &[50, 120]).unwrap();
    bake::testing::check_dataset(&wide, registration, &instance, &[45]).unwrap();
    bake::testing::assert_pin(&planned, registration, &instance, &[50, 120], 5, "18553 bytes 430bf9b32fdd8b8f4d57cd4c6aa62f2714c71232067151fb1d9550049c3a66a9");
    bake::testing::assert_pin(&wide, registration, &instance, &[45], 5, "1414 bytes 804900d1e1115645bc1915801534d7e719135a85d5a4be058a9d6ee78375232c");
}
