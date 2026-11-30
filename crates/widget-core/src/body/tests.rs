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
    assert_eq!(table.len(), 2 * 7 * 3 * 8 * 3 * 3);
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
            body.shows_picture() || row.body == BodyKind::Loading || text.title.is_some(),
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
            reason: ABSENT_MESSAGE.into()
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
    let loading = Body::Loading {
        label: LoadingLabel::Loading,
        label_shown: true,
    };
    assert_eq!(
        loading.text(&plain).title.as_deref(),
        Some("Loading army losses…")
    );
    let reading = Body::Loading {
        label: LoadingLabel::Reading,
        label_shown: true,
    };
    assert_eq!(
        reading.text(&plain).title.as_deref(),
        Some("Reading army losses…")
    );
    let hidden = Body::Loading {
        label: LoadingLabel::Loading,
        label_shown: false,
    };
    assert_eq!(hidden.text(&plain).title, None);

    let first = game_model::calendar::engine_hour(game_model::calendar::GameDate {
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
    assert_eq!(
        outside.title.as_deref(),
        Some("This time is outside the recording.")
    );
    assert_eq!(
        outside.detail.as_deref(),
        Some("The recording covers 1 Jan 1936 · 01:00 to 2 Jan 1936 · 01:00.")
    );
    assert_eq!(outside.actions, [Action::ChangeTime]);

    let gap = Body::NotRecorded {
        reason: Some("gap 12".into()),
        span: Some(Span {
            first,
            last: first + 5,
        }),
    }
    .text(&plain);
    assert_eq!(gap.title.as_deref(), Some("Not recorded at this time."));
    assert_eq!(
        gap.detail.as_deref(),
        Some("From 1 Jan 1936 · 01:00 to 06:00.")
    );
    assert_eq!(
        gap.actions,
        [Action::Details {
            technical: "gap 12".into()
        }]
    );
    assert_eq!(
        gap.announcement().as_deref(),
        Some("Not recorded at this time. From 1 Jan 1936 · 01:00 to 06:00.")
    );
    let bare = Body::NotRecorded {
        reason: Some("table absent".into()),
        span: None,
    }
    .text(&plain);
    assert_eq!(
        bare.detail.as_deref(),
        Some("Details has the technical reason.")
    );

    let refusal = |subject: Option<&str>, cause: Option<Cause>, reason: &str| Body::Refused {
        refusal: Refusal {
            subject: subject.map(str::to_owned),
            cause,
            reason: reason.into(),
            detail: "refused: build".into(),
        },
    };
    let by_cause = refusal(
        None,
        Some(Cause::Dlc {
            dlc_name: "No Step Back".into(),
        }),
        "",
    )
    .text(&plain);
    assert_eq!(
        by_cause.title.as_deref(),
        Some("Army losses isn’t in this recording.")
    );
    assert_eq!(
        by_cause.detail.as_deref(),
        Some("This campaign was played without No Step Back, which army losses needs.")
    );
    let named = refusal(Some("convoy routes"), None, "Routes were not read.").text(&plain);
    assert_eq!(
        named.title.as_deref(),
        Some("Convoy routes can’t be shown.")
    );
    assert_eq!(named.detail.as_deref(), Some("Routes were not read."));
    let unknown = refusal(None, None, "").text(&plain);
    assert_eq!(unknown.detail.as_deref(), Some(UNKNOWN_REASON_FALLBACK));
    let causes = [
        (
            Cause::CaptureMode { mode: None },
            "This is a Map recording, which holds the campaign map and battle windows only.",
        ),
        (
            Cause::CaptureMode {
                mode: Some("Battle".into()),
            },
            "This is a Battle recording, which holds the campaign map and battle windows only.",
        ),
        (
            Cause::OlderFormat,
            "This recording was made before BattlePlan recorded army losses.",
        ),
        (
            Cause::FormatChanged,
            "BattlePlan changed how it records army losses after this recording was made, so it isn’t shown.",
        ),
        (
            Cause::Mod {
                mod_name: "Kaiserreich".into(),
                what: "states".into(),
            },
            "Kaiserreich changes states in a way BattlePlan can’t read yet.",
        ),
        (
            Cause::GameBuild {
                version: "1.15.3".into(),
            },
            "Army losses couldn’t be checked against game version 1.15.3, so it was withheld.",
        ),
        (
            Cause::Damage,
            "Part of this recording is damaged, so army losses is withheld.",
        ),
    ];
    for (cause, sentence) in causes {
        assert_eq!(cause_sentence(&cause, Some("army losses")), sentence);
    }
    assert_eq!(
        cause_sentence(&Cause::OlderFormat, None),
        "This recording was made before BattlePlan recorded this data."
    );
    assert_eq!(capitalise_subject("IC spent"), "IC spent");
    assert_eq!(capitalise_subject("ICBMs"), "ICBMs");
    assert_eq!(capitalise_subject("army"), "Army");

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
    assert_eq!(crashed.detail.as_deref(), Some(UNKNOWN_REASON_FALLBACK));

    let empty = Body::Empty {
        reason: EmptyReason::Nothing {
            message: None,
            partial: true,
        },
    }
    .text(&plain);
    assert_eq!(empty.title.as_deref(), Some("No battles yet."));
    assert_eq!(
        empty.detail.as_deref(),
        Some("Some hours in this period weren’t recorded.")
    );
    let members = Body::Empty {
        reason: EmptyReason::NoMembers(NoMembers::Yet),
    }
    .text(&plain);
    assert_eq!(
        members.title.as_deref(),
        Some("This group has no members yet.")
    );
    assert_eq!(members.actions, [Action::ChooseCountries]);
    let choose = Body::Choose {
        choice: Choice::Country { prompt: None },
    }
    .text(&plain);
    assert_eq!(
        choose.title.as_deref(),
        Some("Choose a country to see its army losses.")
    );
    assert_eq!(choose.actions, [Action::ChooseCountry]);
    let holder = Body::Choose {
        choice: Choice::Holder { tag: "GER".into() },
    }
    .text(&plain);
    assert_eq!(
        holder.title.as_deref(),
        Some("GER named more than one country in this campaign. Which one?")
    );
    assert_eq!(
        Body::NotApplicable {
            reason: "Estrel has no navy at this time.".into()
        }
        .text(&plain)
        .title
        .as_deref(),
        Some("Estrel has no navy at this time.")
    );
    for scope in [
        NoMembers::Ever,
        NoMembers::Hour,
        NoMembers::Date,
        NoMembers::Span,
    ] {
        assert!(scope.message().starts_with("This group has no members"));
    }
}
