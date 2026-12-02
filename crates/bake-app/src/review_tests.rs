use dataset::State;

#[test]
fn item_r3_6_the_picture_check_sees_a_wrong_time_chip_or_progress_label() {
    use widget_core::{Body, TimeChip};
    let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
    let styles = scene_style::FamilyStyles::at(scene_style::Scale::ONE);
    let text = widget_core::testing::MonoMeasure { em: 0.55 };
    let cx = widget_core::Ctx::new(&tokens, &styles, &text, 0);
    let view = catalogue::view("factories", "race").unwrap();
    let rect = scene_marks::Rect::new(0.0, 0.0, 520.0, 340.0);
    let broken: [fn(&mut widget_core::FrameContent); 2] = [|f| f.time = Some(TimeChip::Held { hour: 5 }), |f| f.summary = Some("Baked 50% hourly, 0% daily".into())];
    for (case, break_it) in broken.into_iter().enumerate() {
        let mut shown = crate::pictures::reference(view, rect);
        let mut frame = shown.frame().clone();
        break_it(&mut frame);
        shown.set_frame(frame);
        let mut direct = crate::pictures::reference(view, rect);
        for panel in [&mut shown, &mut direct] {
            panel.set_body(Body::NotRecorded { reason: Some("not recorded".into()), span: None });
            panel.rebuild(&cx, scene_marks::Fades::NONE);
            panel.pose(&cx, &widget_core::Clock::still(0.0));
        }
        assert!(crate::pictures::difference(&shown, &direct).is_some(), "case {case}: a wrong frame on the page went unseen");
    }
}

#[test]
fn item_r3_8_configured_content_that_cannot_be_keyed_is_refused_by_name() {
    let configured = |game: &str| dashboard_base::products::LoadContext {
        content: Some(dashboard_base::products::ContentOptions {
            options: content_reader_layers::ResolveOptions { game_dir: game.into(), user_dir: "user".into(), cache_dir: "cache".into() },
            allow_unverified: false,
            presentation: Default::default(),
        }),
    };
    let none = dashboard_base::products::LoadContext { content: None };
    assert_eq!(crate::open::content_key(&none, |_| panic!("nothing is configured, nothing is resolved")).unwrap(), None);
    let refused = crate::open::content_key(&configured(""), |_| Err(std::io::Error::other("the recording carries no game facts"))).expect_err("facts that fail to resolve must not be keyed as no content");
    assert!(refused.to_string().contains("the recording carries no game facts") && refused.to_string().contains("game facts cannot be read"), "the refusal names what failed: {refused}");
    let digest = ([4; 32], "english".to_owned());
    assert_eq!(crate::open::content_key(&configured(""), |_| Ok(digest.clone())).unwrap(), Some(digest));
}

#[test]
fn item_r4_4_the_picture_check_expects_the_choose_body_when_no_country_is_chosen() {
    use widget_core::Body;
    use widget_core::body::Choice;
    let view = catalogue::view("factories", "country").unwrap();
    let options = view.options([("country".to_owned(), views::OptionValue::Country(None))]).unwrap();
    let mut direct = crate::pictures::reference(view, scene_marks::Rect::new(0.0, 0.0, 520.0, 340.0));
    let mut missing = State::default();
    missing.missing = Some("the hour is not recorded".into());
    for state in [State::default(), missing] {
        crate::pictures::expect(&mut direct, view, &options, &state, &views::Beside::NONE, 0);
        assert_eq!(*direct.body(), Body::Choose { choice: Choice::Country { prompt: Some("Choose a country to see its factories".into()) } }, "missing {:?}", state.missing);
    }
}

#[test]
fn the_baker_takes_the_main_history_else_the_lowest_branch() {
    let branch = |id: &str, last_hour: i32, main: bool| dashboard_core::dto::BranchMetadata {
        id: id.into(),
        session_id: "1".into(),
        first_hour: 0,
        last_hour,
        main,
        fork: None,
        joins: Vec::new(),
        sample_boundary: "end".into(),
        gaps: Vec::new(),
        event_losses: None,
        catalogue_hour: None,
    };
    let branches = [branch("7", 99_999, false), branch("3", 10, true), branch("2", 50, false)];
    assert_eq!(crate::open::chosen(&branches, None).map(|b| b.id.as_str()), Some("3"), "the main history, not the longest branch");
    let side = [branch("7", 99_999, false), branch("12", 10, false), branch("4", 50, false)];
    assert_eq!(crate::open::chosen(&side, None).map(|b| b.id.as_str()), Some("4"), "with no main history, the lowest id");
    assert_eq!(crate::open::chosen(&side, Some(12)).map(|b| b.id.as_str()), Some("12"), "a named branch is that branch");
}
