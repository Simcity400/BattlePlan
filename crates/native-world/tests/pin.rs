#[test]
fn world_score_stored_bytes_and_version_pin() {
    let planned = bake::testing::fixed_campaign();
    let wide = bake::testing::countries_campaign(40, 100);
    let registration = dataset::Registration::Stream(&native_world::score::DATASET);
    let instance = native_world::score::SCORE.instance(native_world::score::SCORE.defaults());
    bake::testing::check_dataset(&planned, registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&planned, registration, &instance, &[50, 120], 2, "6750 bytes 4c84ed32c5ce16a0edcd14b9072e041c5253788be5c689f7fae3ff72d7507191");
    bake::testing::assert_pin(&wide, registration, &instance, &[45], 2, "1414 bytes 804900d1e1115645bc1915801534d7e719135a85d5a4be058a9d6ee78375232c");
}
