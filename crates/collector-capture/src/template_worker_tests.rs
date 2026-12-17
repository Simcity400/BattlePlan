use collector_division_templates::extended::division_templates::{
    Captured,
    tests::{fixture, set_name, template_outcomes},
};
use engine_native::creferenced_division_template as native;
use engine_native_memory::{memory::SliceMemory, walk::Outcome};
use replay_data::rows::Recorded;
use replay_frame::frame::TableView;

#[test]
fn hourly_template_job_publishes_direct_walk_rows() {
    use crate::acquisition_countries::TemplatesRequest;
    use engine_native_intelligence::country_memory::Cache;

    let mut source = fixture();
    let mut capture = Captured::vacant();
    for (hour, literal, custom_icon) in [(7, &b"Alpha"[..], 11_i32), (8, &b"Bravo"[..], 22)] {
        set_name(&mut source, literal, b"fallback");
        source.bytes[0x5000 + native::CUSTOM_ICON..][..4]
            .copy_from_slice(&custom_icon.to_le_bytes());
        let mut countries =
            engine_allocation::shared(Cache::try_with_capacity(256).unwrap()).unwrap();
        let countries = Cache::prepare_shared(&mut countries, &source, 0, 0x1000).unwrap();
        let mut request = TemplatesRequest::take(&countries, 0, 0x1000, &mut capture, hour, false);
        request.run(&source);
        request.restore(&mut capture, None);
        // SAFETY: Isolated template test owns its synthetic fixture.
        unsafe {
            capture.capture(
                &SliceMemory {
                    base: 0,
                    bytes: &[],
                },
                0,
                0x1000,
                hour,
                false,
            );
        }
        assert_eq!(template_outcomes(&capture), [Outcome::Rows { len: 1 }; 2]);
        let [
            TableView::Complete(replay_data::rows::TableRows::DivisionTemplates(dictionary)),
            TableView::Complete(replay_data::rows::TableRows::DivisionTemplateIcons(icons)),
        ] = capture.tables()
        else {
            panic!("complete template job tables at {hour}");
        };
        assert_eq!(dictionary.len(), 1);
        assert_eq!(dictionary[0].name, literal);
        assert_eq!(
            dictionary[0].name_key,
            Recorded::Value(b"fallback".to_vec())
        );
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].template, dictionary[0].template);
        assert_eq!(icons[0].custom_icon, custom_icon);
        assert_eq!(icons[0].priority_unit_name, b"infantry");
        assert_eq!(
            icons[0]
                .display_name_inputs(hour, Some(&dictionary[0]))
                .unwrap()
                .literal,
            literal
        );
    }
}
