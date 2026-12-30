use super::*;

fn release(tag: &str) -> Release {
    let root = "https://github.com/ipavlidakis/gh-orchestrator/releases";
    let asset = |name: &str| Asset {
        name: name.into(),
        url: format!("{root}/download/{tag}/{name}"),
        size: 1024,
    };
    Release {
        tag: tag.into(),
        name: Some(" Synthetic release ".into()),
        notes: Some(" Changes for the fixture. ".into()),
        url: format!("{root}/tag/{tag}"),
        draft: false,
        prerelease: false,
        assets: vec![
            asset("alternate.sha256.txt"),
            asset("App.DMG.SHA256.TXT"),
            asset("App.dmg"),
        ],
    }
}

fn check_id(effect: Option<Effect>) -> u64 {
    match effect {
        Some(Effect::Check { id, .. }) => id,
        _ => panic!("expected an anonymous metadata check"),
    }
}

fn response(status: u16) -> Response {
    Response {
        status,
        headers: Headers::default(),
        release: None,
        message: String::new(),
    }
}

fn latest(tag: &str) -> Response {
    Response {
        release: Some(release(tag)),
        ..response(200)
    }
}

#[test]
fn cadence_respects_stock_preference_freshness_and_one_transient_retry() {
    let mut updater = Updater::new("0.7.0".into(), false);
    updater.start(1_000);
    assert_eq!(updater.next_deadline(), Some(1_005));
    assert_eq!(updater.tick(1_004), None);
    assert_eq!(updater.tick(1_005), None);
    assert_eq!(updater.wake(1_010), None);

    let manual = check_id(updater.check_now(1_010));
    updater.checked(manual, Ok(latest("0.7.0")), 1_011);
    assert_eq!(updater.last_checked(), Some(1_011));
    updater.set_automatic(true);
    assert_eq!(updater.wake(1_310), None);

    let wake = check_id(updater.wake(1_311));
    updater.checked(wake, Ok(response(503)), 1_312);
    assert_eq!(updater.next_deadline(), Some(1_372));
    assert_eq!(updater.tick(1_371), None);
    let retry = check_id(updater.tick(1_372));
    updater.checked(retry, Err("offline".into()), 1_373);
    assert_eq!(updater.next_deadline(), Some(1_005 + DAILY_INTERVAL));
    assert_eq!(updater.last_checked(), Some(1_011));
    assert!(matches!(
        updater.status(),
        Status::CheckFailed(CheckError::Transport(_))
    ));
}

#[test]
fn manual_check_joins_automatic_and_disables_background_retry() {
    let mut updater = Updater::new("0.7.0".into(), true);
    updater.start(100);
    let id = check_id(updater.tick(105));
    assert_eq!(updater.check_now(106), None);
    updater.checked(id, Err("offline".into()), 107);
    assert_eq!(updater.next_deadline(), Some(105 + DAILY_INTERVAL));
    assert!(matches!(
        updater.status(),
        Status::CheckFailed(CheckError::Transport(_))
    ));
}

#[test]
fn only_a_newer_stable_marketing_version_can_offer_an_explicit_download() {
    let mut updater = Updater::new("0.7.0".into(), false);
    for (time, tag) in [(1, "v0.7"), (2, "0.6.99"), (3, "0.7.0+build.58")] {
        let id = check_id(updater.check_now(time));
        updater.checked(id, Ok(latest(tag)), time);
        assert_eq!(updater.status(), &Status::Current);
        assert_eq!(updater.download(), None);
    }
    let id = check_id(updater.check_now(4));
    let mut prerelease = latest("0.8.0-rc.1");
    prerelease.release.as_mut().unwrap().prerelease = true;
    updater.checked(id, Ok(prerelease), 4);
    assert_eq!(updater.status(), &Status::Current);

    let id = check_id(updater.check_now(5));
    updater.checked(id, Ok(latest("V0.10.0")), 5);
    let offer = updater.offer().unwrap();
    assert_eq!(offer.version, "0.10.0");
    assert_eq!(offer.name, "Synthetic release");
    assert_eq!(offer.checksum.name, "App.DMG.SHA256.TXT");
    assert_eq!(updater.install(), None);
}

#[test]
fn invalid_assets_and_metadata_do_not_become_offers_or_cache_entries() {
    let mut updater = Updater::new("0.7.0".into(), false);
    let mut next = latest("v0.8.0");
    next.headers.etag = Some("invalid".into());
    next.release.as_mut().unwrap().assets[2].url = "https://github.com.example.invalid/file".into();
    let id = check_id(updater.check_now(1));
    updater.checked(id, Ok(next), 2);
    assert!(matches!(
        updater.status(),
        Status::CheckFailed(CheckError::Invalid(_))
    ));
    assert_eq!(updater.offer(), None);
    assert_eq!(
        updater.check_now(3),
        Some(Effect::Check {
            id: 2,
            validator: None
        })
    );
    updater.checked(2, Ok(response(304)), 4);
    assert!(matches!(
        updater.status(),
        Status::CheckFailed(CheckError::Invalid(_))
    ));
}

#[test]
fn conditional_read_revalidates_the_offer_and_honors_no_store() {
    let mut updater = Updater::new("0.7.0".into(), false);
    let mut first = latest("v0.8.0");
    first.headers.etag = Some("\"initial\"".into());
    first.headers.last_modified = Some("yesterday".into());
    let id = check_id(updater.check_now(1_000));
    updater.checked(id, Ok(first), 1_001);
    assert_eq!(
        updater.check_now(1_300),
        Some(Effect::Check {
            id: 2,
            validator: Some(Validator::Etag("\"initial\"".into())),
        })
    );
    let mut renewal = response(304);
    renewal.headers.etag = Some("\"updated\"".into());
    updater.checked(2, Ok(renewal), 1_301);
    assert_eq!(updater.offer().unwrap().version, "0.8.0");
    assert_eq!(
        updater.check_now(1_900),
        Some(Effect::Check {
            id: 3,
            validator: Some(Validator::Etag("\"updated\"".into())),
        })
    );
    let mut uncached = response(304);
    uncached.headers.cache_control = Some("private, NO-STORE".into());
    updater.checked(3, Ok(uncached), 1_901);
    assert_eq!(updater.last_checked(), Some(1_901));
    assert_eq!(
        updater.check_now(1_902),
        Some(Effect::Check {
            id: 4,
            validator: None
        })
    );
}

#[test]
fn anonymous_throttle_has_its_own_deadline_and_one_short_wire_retry() {
    let mut updater = Updater::new("0.7.0".into(), false);
    let id = check_id(updater.check_now(100));
    let mut limit = response(403);
    limit.headers.remaining = Some(0);
    limit.headers.reset_at = Some(102);
    updater.checked(id, Ok(limit), 100);
    assert_eq!(updater.tick(101), None);
    let retry = check_id(updater.tick(102));
    assert_ne!(id, retry);
    updater.checked(id, Ok(latest("v9.0.0")), 102);
    assert_eq!(updater.status(), &Status::Checking);
    let mut limit = response(429);
    limit.headers.retry_after = Some(200);
    limit.headers.remaining = Some(0);
    limit.headers.reset_at = Some(300);
    updater.checked(retry, Ok(limit), 103);
    assert_eq!(
        updater.status(),
        &Status::CheckFailed(CheckError::Throttled { retry_at: 300 })
    );
    assert_eq!(updater.check_retry_at(299), Some(300));
    assert_eq!(updater.next_deadline(), Some(300));
    assert_eq!(updater.check_now(299), None);
    assert_eq!(updater.tick(300), None);
    assert_eq!(updater.next_deadline(), None);
    assert_eq!(updater.check_retry_at(300), None);
    let id = check_id(updater.check_now(300));
    updater.checked(id, Ok(latest("v0.8.0")), 301);
    assert_eq!(updater.status(), &Status::Available);
}

#[test]
fn cooldown_clock_changes_do_not_trigger_a_check() {
    for automatic in [false, true] {
        let mut updater = Updater::new("0.7.0".into(), false);
        updater.start(0);
        updater.tick(100);
        updater.set_automatic(automatic);
        let id = check_id(updater.check_now(100));
        let mut limit = response(429);
        limit.headers.retry_after = Some(3_000);
        updater.checked(id, Ok(limit), 101);

        for now in [200, 150, 2_999] {
            assert_eq!(updater.check_retry_at(now), Some(3_000));
            assert_eq!(updater.next_deadline(), Some(3_000));
            assert_eq!(updater.tick(now), None);
        }

        assert_eq!(updater.check_retry_at(3_001), None);
        assert_eq!(updater.tick(3_001), None);
        assert!(updater.next_deadline().is_some_and(|time| time > 3_001));
        check_id(updater.check_now(3_001));
    }
}

#[test]
fn download_failure_and_stale_preparations_never_authorize_install() {
    let mut updater = Updater::new("0.7.0".into(), false);
    let id = check_id(updater.check_now(100));
    updater.checked(id, Ok(latest("v0.8.0")), 101);
    let Some(Effect::Download { id: first, .. }) = updater.download() else {
        panic!("no download")
    };
    assert_eq!(updater.download(), None);
    assert_eq!(updater.install(), None);
    updater.downloaded(first, Err("checksum mismatch".into()));
    assert_eq!(updater.install(), None);
    let Some(Effect::Download { id: second, .. }) = updater.download() else {
        panic!("no retry")
    };
    updater.downloaded(first, Ok(()));
    assert_eq!(updater.install(), None);
    updater.downloaded(second, Ok(()));
    assert_eq!(updater.discard(), Some(Effect::Discard { id: second }));
    assert_eq!(updater.install(), None);
    let Some(Effect::Download { id: third, .. }) = updater.download() else {
        panic!("no new download")
    };
    updater.downloaded(third, Ok(()));
    assert_eq!(updater.install(), Some(Effect::Install { id: third }));
    assert_eq!(updater.install(), None);
    updater.install_failed(third, "Try again or use the signed release.".into());
    assert!(matches!(updater.status(), Status::InstallFailed(_)));
    assert_eq!(updater.install(), None);
}

#[test]
fn a_notice_offers_only_a_newer_published_release_and_downloads_nothing() {
    let checked = |response: Response| {
        let mut updater = Updater::notice("0.7.0".into(), true, &["App.dmg"]);
        let id = check_id(updater.check_now(100));
        updater.checked(id, Ok(response), 101);
        updater
    };
    let mut newer = checked(Response {
        release: Some(release("0.8.0")),
        ..response(200)
    });
    assert_eq!(*newer.status(), Status::Available);
    assert_eq!(newer.offer().unwrap().version, "0.8.0");
    assert_eq!(newer.download(), None);

    for tag in ["0.7.0", "0.6.9"] {
        assert_eq!(*checked(latest(tag)).status(), Status::Current);
    }
    for (draft, prerelease) in [(true, false), (false, true)] {
        let release = Release {
            draft,
            prerelease,
            ..release("0.8.0")
        };
        let response = Response {
            release: Some(release),
            ..response(200)
        };
        assert_eq!(*checked(response).status(), Status::Current);
    }
    let elsewhere = Release {
        url: "https://example.com/releases/tag/0.8.0".into(),
        ..release("0.8.0")
    };
    let response_elsewhere = Response {
        release: Some(elsewhere),
        ..response(200)
    };
    assert!(matches!(
        checked(response_elsewhere).status(),
        Status::CheckFailed(CheckError::Invalid(_))
    ));
}

#[test]
fn a_notice_keeps_its_offer_on_not_modified_and_waits_when_throttled() {
    let mut updater = Updater::notice("0.7.0".into(), true, &["App.dmg"]);
    let id = check_id(updater.check_now(100));
    let mut first = latest("0.8.0");
    first.headers.etag = Some("a".into());
    updater.checked(id, Ok(first), 101);
    let id = check_id(updater.check_now(102));
    updater.checked(id, Ok(response(304)), 103);
    assert_eq!(updater.offer().unwrap().version, "0.8.0");

    let id = check_id(updater.check_now(104));
    let mut limited = response(429);
    limited.headers.retry_after = Some(1_000);
    updater.checked(id, Ok(limited), 105);
    assert_eq!(updater.check_retry_at(106), Some(1_000));
    assert_eq!(updater.check_now(106), None);
}

#[test]
fn a_notice_waits_for_the_files_of_its_system() {
    let publish = |names: &[&str]| {
        let mut next = latest("0.8.0");
        next.headers.etag = Some("a".into());
        let release = next.release.as_mut().unwrap();
        let asset = release.assets[0].clone();
        release.assets = names
            .iter()
            .map(|name| Asset {
                name: (*name).into(),
                ..asset.clone()
            })
            .collect();
        next
    };
    let mac = "GHOrchestrator-0.8.0.dmg";
    let linux = "GHOrchestrator-0.8.0-linux-x86_64.tar.gz";
    let deb = "gh-orchestrator_0.8.0_amd64.deb";
    let windows = "GHOrchestrator-0.8.0-windows-x86_64.zip";
    let mut updater = Updater::notice("0.7.0".into(), true, &["-linux-x86_64", "_amd64.deb"]);
    for (step, names) in [&[mac][..], &[mac, windows]].into_iter().enumerate() {
        let time = 100 + step as u64;
        let id = check_id(updater.check_now(time));
        updater.checked(id, Ok(publish(names)), time);
        assert_eq!(*updater.status(), Status::Current);
    }
    // The next check asks for the whole release, so it sees the files that joined it.
    for file in [linux, deb] {
        let Some(Effect::Check { id, validator }) = updater.check_now(200) else {
            panic!("expected a check");
        };
        assert_eq!(validator.is_none(), file == linux);
        updater.checked(id, Ok(publish(&[mac, file])), 201);
        assert_eq!(*updater.status(), Status::Available);
    }
}

/// The macOS app that is already installed reads each asset of the latest
/// release. The Linux and Windows files must not change its choice.
#[test]
fn the_macos_updater_keeps_its_files_beside_the_other_systems() {
    let names = [
        "GHOrchestrator-0.8.0-checksums.txt",
        "GHOrchestrator-0.8.0-linux-x86_64.tar.gz",
        "GHOrchestrator-0.8.0.dmg.sha256.txt",
        "GHOrchestrator-0.8.0-windows-x86_64.zip",
        "gh-orchestrator_0.8.0_amd64.deb",
        "GHOrchestrator-0.8.0.dmg",
    ];
    for start in 0..names.len() {
        for reversed in [false, true] {
            let mut order = names.to_vec();
            order.rotate_left(start);
            if reversed {
                order.reverse();
            }
            let mut release = release("0.8.0");
            release.assets = order
                .iter()
                .map(|name| Asset {
                    name: (*name).into(),
                    url: format!(
                        "https://github.com/ipavlidakis/gh-orchestrator/releases/download/0.8.0/{name}"
                    ),
                    size: 1024,
                })
                .collect();
            let mut updater = Updater::new("0.7.0".into(), true);
            let id = check_id(updater.check_now(100));
            let response = Response {
                release: Some(release),
                ..response(200)
            };
            updater.checked(id, Ok(response), 101);
            let offer = updater.offer().expect("an offer");
            assert_eq!(offer.dmg.name, "GHOrchestrator-0.8.0.dmg");
            assert_eq!(offer.checksum.name, "GHOrchestrator-0.8.0.dmg.sha256.txt");
        }
    }
}
