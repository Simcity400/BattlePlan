#[test]
fn diplomacy_subjects_stored_bytes_and_version_pin() {
    let planned = bake::testing::fixed_campaign();
    let wide = bake::testing::countries_campaign(40, 100);
    let registration = dataset::Registration::Stream(&native_diplomacy::subjects::DATASET);
    let instance = native_diplomacy::subjects::SUBJECTS.instance(native_diplomacy::subjects::SUBJECTS.defaults());
    bake::testing::check_dataset(&planned, registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&planned, registration, &instance, &[50, 120], 6, "4457 bytes d1d86fde9c5da2f4e54032ae007403e2e99856c45e0ce1d14912b9ff9611ff8a");
    bake::testing::assert_pin(&wide, registration, &instance, &[45], 6, "846 bytes fe4b83466c58948feb2d75a5ada569a85dafed2ac2c9fdfbb5dbd36efb52d239");
}
