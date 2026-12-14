use super::*;

fn subject(pinned: bool) -> Subject {
    Subject {
        subject: "army losses".into(),
        things: "battles".into(),
        loading_label: None,
        pinned,
    }
}

fn open(reply: Reply, previous: Previous, wait: Wait) -> BodyFacts {
    BodyFacts {
        fault: None,
        gate: Gate::Open,
        coverage: Coverage::Inside,
        reply,
        previous,
        wait,
    }
}

fn reports_missing(input: &DecisionInput) -> bool {
    input.coverage != CoverageKind::Inside
        || matches!(
            input.reply,
            ReplyKind::NotRecorded
                | ReplyKind::NotApplicable
                | ReplyKind::Refused
                | ReplyKind::Failed
                | ReplyKind::Empty
        )
        || input.gate != GateKind::Open
        || input.fault == FaultKind::Fault
}

#[test]
fn every_input_combination_decides_exactly_one_honest_state() {
    let table = decision_table();
    assert_eq!(table.len(), 2 * 6 * 3 * 8 * 3 * 3);
    let mut seen = std::collections::HashSet::new();
    for row in &table {
        assert!(seen.insert(row.input), "duplicate row {:?}", row.input);
        let input = row.input;
        let facts = input.facts();
        assert_eq!(facts.input(), input);
        let body = decide(facts);
        assert_eq!(body.kind(), row.body);

        if row.body == BodyKind::Held {
            assert_ne!(
                input.previous,
                PreviousKind::None,
                "held without a picture: {input:?}"
            );
        }
        if matches!(row.body, BodyKind::Picture | BodyKind::Waiting) {
            assert!(
                !reports_missing(&input),
                "a picture over missing data: {input:?}"
            );
            assert!(
                input.reply == ReplyKind::Ready || input.previous == PreviousKind::Live,
                "{input:?}"
            );
        }
        if input.coverage == CoverageKind::Gap && row.body == BodyKind::Held {
            assert_eq!(input.fault, FaultKind::None);
        }
        if input.fault == FaultKind::Fault {
            assert_eq!(body.retry(), Some(Retry::Render));
        }
        if row.body == BodyKind::FailedRetry {
            assert!(body.retry().is_some());
            let text = body.text(&subject(false));
            assert!(
                text.actions
                    .iter()
                    .any(|action| matches!(action, Action::Retry(_))),
                "{input:?}"
            );
        }
        let text = body.text(&subject(true));
        assert!(
            body.shows_picture() || matches!(body, Body::Loading { .. }) || text.title.is_some() || !text.actions.is_empty(),
            "nothing shown for {input:?}"
        );
    }
    let csv = decision_table_csv();
    assert_eq!(csv.lines().count(), table.len() + 1);
    assert_eq!(
        csv.lines().next(),
        Some("fault,gate,coverage,reply,previous,wait,body")
    );
    assert!(
        csv.lines()
            .any(|line| line == "none,open,gap,ready,live,brief,held")
    );
    assert!(
        csv.lines()
            .any(|line| line == "none,open,inside,queued,none,long,loading-labelled")
    );
}

#[test]
fn precedence_follows_the_current_interface() {
    let failure = Failure {
        reason: None,
        detail: "socket closed".into(),
    };
    let mut facts = open(Reply::Ready, Previous::None, Wait::Brief);
    facts.fault = Some(failure.clone());
    facts.gate = Gate::Unbound {
        message: "Choose a campaign".into(),
    };
    assert_eq!(decide(facts).retry(), Some(Retry::Render));

    let mut facts = open(Reply::Ready, Previous::None, Wait::Brief);
    facts.gate = Gate::Unbound {
        message: "Choose a campaign".into(),
    };
    facts.coverage = Coverage::Outside { covers: None };
    assert_eq!(decide(facts).kind(), BodyKind::Empty);

    let mut facts = open(Reply::Ready, Previous::None, Wait::Brief);
    facts.gate = Gate::Absent { reason: None };
    facts.coverage = Coverage::Outside { covers: None };
    assert_eq!(decide(facts).kind(), BodyKind::OutsideRecording);

    let mut facts = open(Reply::Ready, Previous::None, Wait::Brief);
    facts.gate = Gate::Absent { reason: None };
    assert_eq!(
        decide(facts),
        Body::NotApplicable {
            reason: "This country does not exist at this date.".into()
        }
    );

    let mut facts = open(
        Reply::Failed {
            failure,
            origin: Origin::Local,
        },
        Previous::Live { hour: 9 },
        Wait::Brief,
    );
    assert_eq!(decide(facts.clone()).retry(), Some(Retry::Local));
    facts.coverage = Coverage::Gap {
        reason: None,
        span: None,
    };
    assert_eq!(decide(facts), Body::Held { since: 9 });

    assert_eq!(
        decide(open(
            Reply::Reading,
            Previous::Live { hour: 3 },
            Wait::Brief
        )),
        Body::Picture
    );
    assert_eq!(
        decide(open(
            Reply::Reading,
            Previous::Live { hour: 3 },
            Wait::Noticed
        )),
        Body::Waiting
    );
    assert_eq!(
        decide(open(
            Reply::Queued,
            Previous::Stale { hour: 3 },
            Wait::Brief
        )),
        Body::Held { since: 3 }
    );
    assert_eq!(
        decide(open(Reply::Queued, Previous::None, Wait::Noticed)),
        Body::Loading {
            label: LoadingLabel::Reading,
            label_shown: false
        }
    );
    assert_eq!(Wait::after(399), Wait::Brief);
    assert_eq!(Wait::after(400), Wait::Noticed);
    assert_eq!(Wait::after(2000), Wait::Long);
}

#[test]
fn each_state_carries_the_words_the_interface_shows_today() {
    let plain = subject(false);
    let pinned = subject(true);
    for label in [LoadingLabel::Loading, LoadingLabel::Reading] {
        for label_shown in [false, true] {
            assert_eq!(Body::Loading { label, label_shown }.text(&plain), StateText::default(), "loading is an animation, never a word");
        }
    }

    let first = game_base::calendar::engine_hour(game_base::calendar::GameDate {
        year: 1936,
        month: 1,
        day: 1,
        hour: 1,
    })
    .unwrap();
    let outside = Body::OutsideRecording {
        covers: Some(Span {
            first,
            last: first + 24,
        }),
    }
    .text(&pinned);
    assert_eq!(outside.title.as_deref(), Some(OUTSIDE_MESSAGE));
    assert_eq!(outside.detail.as_deref(), Some("1 Jan 1936 · 01:00 \u{2013} 2 Jan 1936 · 01:00"), "outside the recording keeps the range it covers, as a range");
    assert_eq!(outside.actions, [Action::ChangeTime]);
    let unbounded = Body::OutsideRecording { covers: None }.text(&plain);
    assert_eq!((unbounded.title.as_deref(), unbounded.detail, unbounded.actions), (Some(OUTSIDE_MESSAGE), None, Vec::new()));

    let gap = Body::NotRecorded {
        reason: Some("gap 12".into()),
        span: Some(Span {
            first,
            last: first + 5,
        }),
    }
    .text(&plain);
    assert_eq!(gap.title.as_deref(), Some("Recording Gap · 1 Jan 1936 · 01:00 to 06:00"));
    assert_eq!((gap.detail, gap.actions), (None, Vec::new()), "a gap keeps its dates and nothing else");
    let bare = Body::NotRecorded {
        reason: Some("table absent".into()),
        span: None,
    }
    .text(&pinned);
    assert_eq!(bare.title.as_deref(), Some(super::STATE_NOT_RECORDED));
    assert_eq!((bare.detail, bare.actions), (None, vec![Action::ChangeTime]), "no reason and no Details button");

    let refusal = |cause: Option<Cause>, reason: &str| Body::Refused {
        refusal: Refusal {
            subject: Some("convoy routes".into()),
            cause,
            reason: reason.into(),
            detail: "refused: build".into(),
        },
    };
    for refused in [refusal(Some(Cause::Dlc { dlc_name: "No Step Back".into() }), ""), refusal(None, "Routes were not read."), refusal(None, "")] {
        let said = refused.text(&plain);
        assert_eq!(said.title.as_deref(), Some(super::STATE_NOT_RECORDED));
        assert_eq!((said.detail, said.actions), (None, Vec::new()), "{refused:?}");
    }
    let words = format!("Operatives are {}", crate::missing::AT_HOUR_IN_PART);
    let unread = |missing: crate::missing::Missing| Body::NotRecorded { reason: Some(missing), span: None }.text(&plain);
    let in_part = unread(crate::missing::Missing::part(words.as_str()));
    assert_eq!(in_part.title.as_deref(), Some(crate::missing::PART_NOT_RECORDED), "an hour read only in part says Part Not Recorded, not Not Recorded");
    assert_eq!(in_part.why.as_deref(), Some(words.as_str()), "and gives its reason as written");
    assert_eq!(unread(crate::missing::Missing::whole(words.as_str())).title.as_deref(), Some(super::STATE_NOT_RECORDED), "the state comes from its type, never from what the reason says");
    assert_eq!(refusal(None, &words).text(&plain).title.as_deref(), Some(super::STATE_NOT_RECORDED), "a refusal whose words say in part is still read by its type");
    let refused_in_part = Body::Refused { refusal: Refusal { subject: None, cause: None, reason: crate::missing::Missing::part(words.as_str()), detail: String::new() } }.text(&plain);
    assert_eq!(refused_in_part.title.as_deref(), Some(crate::missing::PART_NOT_RECORDED), "a refused reply read in part says so from its type");
    let side: std::sync::Arc<str> = std::sync::Arc::from("Opinions are not up to date");
    let passed = crate::missing::Missing::from(&side);
    assert!(passed.why().is(&side), "a refusal a view passes on from a side is that side's own reason");
    assert!(!crate::missing::Missing::from("Opinions are not up to date").why().is(&side), "and one that only reads the same is not");
    let recording = std::sync::Arc::new(unheld::Unheld::default());
    let (none, unavailable) = {
        let _entered = recording.enter();
        let none = Body::NotApplicable {
            reason: "Estrel has no navy at this time.".into(),
        }
        .text(&pinned);
        let unavailable = Body::Unavailable {
            message: "This widget’s family isn’t built in the native app yet.".into(),
        }
        .text(&pinned);
        (none, unavailable)
    };
    assert_eq!(unavailable.title.as_deref(), Some("This widget’s family isn’t built in the native app yet."), "a state the user acts on keeps its plain sentence");
    assert_eq!((unavailable.detail, unavailable.actions), (None, Vec::new()));
    let lacking = Body::NotOverTime { detail: "land.army?count=owner&parts=none is not read live as a window".into() }.text(&Subject { subject: "army size".into(), ..plain.clone() });
    assert_eq!(lacking.title.as_deref(), Some(super::HISTORY_NOT_RECORDED), "a missing history is a named state, without its dataset key");
    assert_eq!((lacking.detail, lacking.actions, lacking.alert), (None, vec![Action::Details { technical: "land.army?count=owner&parts=none is not read live as a window".into() }], false), "the key stays in Details, and nothing is offered to retry");
    let unshown = Body::NotShown { detail: "intelligence.decryption is not in this recording format".into() }.text(&Subject { subject: "decryption".into(), ..plain.clone() });
    assert_eq!(unshown.title.as_deref(), Some(super::STATE_NOT_RECORDED), "what the recording cannot give is a named state, without its dataset key");
    assert_eq!((unshown.detail, unshown.actions, unshown.alert), (None, vec![Action::Details { technical: "intelligence.decryption is not in this recording format".into() }], false), "the reason stays in Details, and nothing is offered to retry");
    assert_eq!(none.title.as_deref(), Some(NOTHING_SHOWN), "not applicable is an empty state, never missing data");
    assert_eq!((none.detail, none.actions), (None, Vec::new()));
    assert!(recording.groups().is_empty(), "an empty state reports nothing to the collector");

    let failed = Body::Failed {
        failure: Failure {
            reason: Some("The reply was cut short.".into()),
            detail: "socket closed".into(),
        },
        retry: Retry::Stream,
    }
    .text(&plain);
    assert_eq!(failed.title.as_deref(), Some("Couldn’t load army losses."));
    assert_eq!(failed.detail.as_deref(), Some("The reply was cut short."));
    assert_eq!(
        failed.actions,
        [
            Action::Retry(Retry::Stream),
            Action::Details {
                technical: "socket closed".into()
            }
        ]
    );
    assert!(failed.alert);
    assert_eq!(failed.announcement(), None);
    let crashed = Body::Failed {
        failure: Failure {
            reason: None,
            detail: "panic".into(),
        },
        retry: Retry::Render,
    }
    .text(&plain);
    assert_eq!(crashed.title.as_deref(), Some("Couldn’t load this widget."));
    assert_eq!(crashed.detail, None);

    let empty = Body::Empty {
        reason: EmptyReason::Nothing {
            message: None,
            why: None,
        },
    }
    .text(&plain);
    assert_eq!(empty.title.as_deref(), Some("No Battles Yet"));
    assert_eq!(empty.detail, None, "an empty period says nothing about unrecorded hours");
    let members = Body::Empty {
        reason: EmptyReason::NoMembers(NoMembers::Yet),
    }
    .text(&plain);
    assert_eq!(members.title.as_deref(), Some(super::NO_GROUP_MEMBERS_YET));
    assert_eq!(members.actions, [Action::ChooseCountries]);
    let choose = Body::Choose {
        choice: Choice::Country { prompt: None },
    }
    .text(&plain);
    assert_eq!(choose.title, None, "the body never repeats its own action as a sentence");
    assert_eq!(choose.actions, [Action::ChooseCountry]);
    assert_eq!(choose.actions[0].label(), "Choose Country");

    let toggle = Action::Pick(Pick::toggle("showFactories", true, "Show Factories"));
    let blocked = [
        (Blocked::Choose(Ask::titled("No Columns Chosen").offering(toggle.clone())), BodyKind::Choose, Some(toggle)),
        (Blocked::Gone(Ask::titled("Chosen War Not Found").because(Why::sentence("The chosen war is not in this recording at this hour")).offering(Action::Choose("Choose A War"))), BodyKind::Gone, Some(Action::Choose("Choose A War"))),
        (Blocked::NoMatch(Ask::titled("No Matching Battles").offering(Action::Pick(Pick::every("country", "Clear Filter")))), BodyKind::NoMatch, Some(Action::Pick(Pick::every("country", "Clear Filter")))),
        (Blocked::NotHere(Ask::titled("No Faction").because(Why::sentence("Not in a faction at this date"))), BodyKind::NotHere, None),
    ];
    for (refusal, kind, control) in blocked {
        let (_, ask) = refusal.ask().expect("a refusal the user can act on carries its ask");
        let ask = ask.clone();
        let body = refusal.body();
        assert_eq!(body.kind(), kind);
        assert!(!matches!(body, Body::NotRecorded { .. }), "a refusal the user can act on is never Not Recorded: {body:?}");
        let said = body.text(&plain);
        assert_eq!((said.title.as_deref(), said.why.as_deref()), (ask.title.as_deref(), ask.why.as_deref()), "it says what blocks the view and why");
        assert_eq!(said.actions, control.into_iter().collect::<Vec<_>>(), "with at most one control");
        assert_eq!(body.reason(), ask.why.as_deref(), "the reason the agent and the hover give is the quiet line");
    }
    let missing = Blocked::not_recorded("Factories were not recorded at this hour");
    assert_eq!(missing.recorded_reason().map(|why| why.as_str()), Some("Factories were not recorded at this hour"), "the recording lacks something only when a view says so, with its reason");
    assert_eq!(missing.body(), Body::NotRecorded { reason: Some("Factories were not recorded at this hour".into()), span: None });

    for set in [Pick::new("rankBy", "land", "Rank By Land"), Pick::toggle("refits", true, "Count Refits"), Pick::every("country", "Clear Filter")] {
        let empty = Empty::new("One Ship Type At A Time").offering(Some(set));
        let mut w = crate::model::Writer::default();
        empty.encode(&mut w);
        let mut r = crate::model::Reader::new(&w.bytes);
        assert_eq!(Empty::decode(&mut r).expect("decodes"), empty, "a control round-trips through the model codec");
        assert!(r.is_done());
    }
    for scope in [
        NoMembers::Ever,
        NoMembers::Hour,
        NoMembers::Date,
        NoMembers::Span,
    ] {
        assert_eq!(scope.message(), super::NO_GROUP_MEMBERS);
    }

    let updating = Body::UpdatingAnalytics {
        progress: Some("12,340 Of 65,107 Hours · about 45 s left".into()),
        reason: "Bringing this recording's analytics up to date.".into(),
        quiet: false,
    };
    assert_eq!(updating.kind(), BodyKind::UpdatingAnalytics);
    assert_eq!(updating.kind().name(), "updating-analytics");
    let said = updating.text(&plain);
    assert_eq!(said.title.as_deref(), Some(super::UPDATING_ANALYTICS));
    assert_eq!(said.detail.as_deref(), Some("12,340 Of 65,107 Hours · about 45 s left"));
    assert_eq!(said.why.as_deref(), Some("Bringing this recording's analytics up to date."));
    assert_eq!(updating.reason(), Some("Bringing this recording's analytics up to date."));

    let quiet = Body::UpdatingAnalytics {
        progress: Some("12,340 Of 65,107 Hours · about 45 s left".into()),
        reason: "Bringing this recording's analytics up to date.".into(),
        quiet: true,
    };
    assert_eq!(quiet.text(&plain), super::StateText::default());
}
