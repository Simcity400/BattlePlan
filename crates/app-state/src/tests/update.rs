use crate::check::{token, Explore};
use crate::machine::{Ignored, Machine, Outcome};
use crate::update::{Found, Offer, Told, Update, UpdateEffect, UpdateEvent, Updating, CHECK_EVERY_SECONDS, FIRST_CHECK_SECONDS, NOTHING_TO_INSTALL};

#[test]
fn the_update_status_follows_only_its_own_replies_and_never_sticks() {
    Explore::<Update> {
        seed: 0x0bda_7e00,
        cases: 1536,
        start: || Update::new(None),
        decode: |update, choice, pick| {
            let t = token(&update.awaiting(), pick);
            let version = || format!("1.{}.0", pick % 3);
            match choice % 13 {
                0 => UpdateEvent::Check,
                1 => UpdateEvent::Download,
                2 => UpdateEvent::Install,
                3 => UpdateEvent::ChannelChanged,
                4 => UpdateEvent::Tick([1.0, 20.0, 300.0, -1.0][pick as usize % 4]),
                5 | 6 => UpdateEvent::Checked {
                    token: t,
                    found: match pick / 3 % 5 {
                        0 => Found::UpToDate { version: version() },
                        1 => Found::Disabled { why: "Updates are off in builds made outside the release pipeline.".into() },
                        2 => Found::Available { version: version(), offer: Offer::Downgrade },
                        3 => Found::NoStableRelease,
                        _ => Found::Available { version: version(), offer: Offer::Update },
                    },
                },
                7 => UpdateEvent::NotChecked { token: t, why: "No connection.".into() },
                8 => UpdateEvent::Progress { token: t, percent: (pick % 120) as u8 },
                9 | 10 => UpdateEvent::Downloaded { token: t, blocked: (pick % 4 == 0).then(|| "The recorder is recording.".into()) },
                11 => UpdateEvent::NotDownloaded { token: t, why: "The download stopped.".into() },
                _ => UpdateEvent::NotInstalled { token: t, why: "The installer did not start.".into() },
            }
        },
        users: |_| vec![UpdateEvent::Check],
        holds: |update| {
            if let Updating::Downloading { percent, .. } = update.state() {
                assert!(*percent <= 100);
            }
            if let Updating::Checking { kept: Some(kept), .. } = update.state() {
                assert!(matches!(**kept, Updating::Available { .. } | Updating::DownloadFailed { .. }), "only an offer not yet downloaded is kept through a check: {kept:?}");
            }
        },
    }
    .run();
}

#[test]
fn checks_are_scheduled_from_ticks_and_an_old_check_reply_is_dropped() {
    let mut update = Update::new(None);
    assert_eq!(update.step(UpdateEvent::Tick(FIRST_CHECK_SECONDS - 1.0)), Outcome::none());
    let [UpdateEffect::Check { token: first }] = update.step(UpdateEvent::Tick(1.0)).effects()[..] else { panic!() };
    let [UpdateEffect::Check { token: second }] = update.step(UpdateEvent::Check).effects()[..] else { panic!() };
    let stale = UpdateEvent::Checked { token: first, found: Found::Available { version: "9.0.0".into(), offer: Offer::Update } };
    assert_eq!(update.step(stale), Outcome::Ignored(Ignored::Stale));
    update.step(UpdateEvent::Checked { token: second, found: Found::UpToDate { version: "1.0.0".into() } });
    update.step(UpdateEvent::Tick(CHECK_EVERY_SECONDS - 1.0));
    assert_eq!(update.kind(), "up-to-date");
    assert!(matches!(update.step(UpdateEvent::Tick(1.0)).effects()[..], [UpdateEffect::Check { .. }]));
}

fn offered(update: &mut Update, version: &str) {
    let [UpdateEffect::Check { token }] = update.step(UpdateEvent::Check).effects()[..] else { panic!() };
    update.step(UpdateEvent::Checked { token, found: Found::Available { version: version.into(), offer: Offer::Update } });
}

#[test]
fn a_shown_offer_is_checked_again_on_schedule_so_a_newer_nightly_replaces_it_and_a_failed_recheck_keeps_it() {
    let mut update = Update::new(None);
    offered(&mut update, "2.0.0");
    let [UpdateEffect::Check { token }] = update.step(UpdateEvent::Tick(CHECK_EVERY_SECONDS)).effects()[..] else { panic!("an offer waiting to be downloaded is checked again every few minutes") };
    assert_eq!(update.step(UpdateEvent::Download), Outcome::Ignored(Ignored::NotNow), "the offer waits for its recheck, as T3 Code's button does");
    update.step(UpdateEvent::NotChecked { token, why: "No connection.".into() });
    assert_eq!(update.state(), &Updating::Available { version: "2.0.0".into(), offer: Offer::Update }, "a failed recheck leaves the offer shown");
    let [UpdateEffect::Check { token }] = update.step(UpdateEvent::Tick(CHECK_EVERY_SECONDS)).effects()[..] else { panic!() };
    update.step(UpdateEvent::Checked { token, found: Found::Available { version: "2.0.1".into(), offer: Offer::Update } });
    assert_eq!(update.state(), &Updating::Available { version: "2.0.1".into(), offer: Offer::Update }, "the newer release replaces the older offer");
    let [UpdateEffect::Download { token }] = update.step(UpdateEvent::Download).effects()[..] else { panic!() };
    update.step(UpdateEvent::Downloaded { token, blocked: None });
    assert_eq!(update.step(UpdateEvent::Tick(CHECK_EVERY_SECONDS * 2.0)), Outcome::Ignored(Ignored::NotNow), "a download waiting for its restart is kept; a check would drop the staged package");
    assert!(update.installable());
}

#[test]
fn an_install_is_refused_until_a_download_lands_and_a_blocked_one_names_its_reason() {
    let mut update = Update::new(None);
    assert_eq!(update.install_refusal(), Some(NOTHING_TO_INSTALL));
    assert_eq!(update.step(UpdateEvent::Install), Outcome::refuse(NOTHING_TO_INSTALL));
    offered(&mut update, "2.0.0");
    let [UpdateEffect::Download { token }] = update.step(UpdateEvent::Download).effects()[..] else { panic!() };
    update.step(UpdateEvent::Downloaded { token, blocked: Some("Install it with sudo apt install.".into()) });
    assert_eq!(update.install_refusal(), Some("Install it with sudo apt install."), "the reason reaches the restart button, not a generic refusal");
    assert_eq!(update.step(UpdateEvent::Install), Outcome::refuse("Install it with sudo apt install."));
    assert_eq!(Update::new(Some("Off.".into())).step(UpdateEvent::Check), Outcome::Ignored(Ignored::NotNow));
}

#[test]
fn only_a_check_the_user_asked_for_reports_its_failure_and_a_finished_download_says_so() {
    let mut update = Update::new(None);
    let [UpdateEffect::Check { token }] = update.step(UpdateEvent::Tick(FIRST_CHECK_SECONDS)).effects()[..] else { panic!() };
    assert!(update.told(&UpdateEvent::NotChecked { token, why: "No connection.".into() }).is_none(), "a background check fails quietly, as T3 Code's does");
    let [UpdateEffect::Check { token }] = update.step(UpdateEvent::Check).effects()[..] else { panic!() };
    assert!(matches!(update.told(&UpdateEvent::NotChecked { token, why: "No connection.".into() }), Some(Told::CheckFailed(why)) if why == "No connection."));
    update.step(UpdateEvent::Checked { token, found: Found::Available { version: "2.0.0".into(), offer: Offer::Update } });
    let [UpdateEffect::Download { token }] = update.step(UpdateEvent::Download).effects()[..] else { panic!() };
    assert!(matches!(update.told(&UpdateEvent::Downloaded { token, blocked: None }), Some(Told::Downloaded(version)) if version == "2.0.0"));
    assert!(matches!(update.told(&UpdateEvent::NotDownloaded { token, why: "Offline.".into() }), Some(Told::DownloadFailed(_))));
}
