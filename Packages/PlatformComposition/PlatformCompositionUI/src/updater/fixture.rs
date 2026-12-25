use super::{Updates, check, download, now};
use gpui::App;
use platform_composition_core::updater::{Asset, Effect, Headers, Release, Response};

pub(super) fn start(cx: &mut App) -> bool {
    if !cx.global::<Updates>().fixture {
        return false;
    }
    let scenario = std::env::var("GHO_FRONTEND_UPDATE_FIXTURE").unwrap_or_default();
    if matches!(scenario.as_str(), "available" | "ready" | "error") {
        check(cx);
    }
    if scenario == "ready" {
        download(cx);
    }
    true
}

pub(super) fn apply(effect: Effect, cx: &mut App) {
    let state = &mut cx.global_mut::<Updates>().state;
    match effect {
        Effect::Check { id, .. } => {
            let result = if std::env::var("GHO_FRONTEND_UPDATE_FIXTURE").as_deref() == Ok("error") {
                Err("GitHub could not be reached. Try again.".to_owned())
            } else {
                Ok(release())
            };
            state.checked(id, result, now());
        }
        Effect::Download { id, .. } => state.downloaded(id, Ok(())),
        Effect::Install { id } => {
            state.install_failed(id, "The fixture uses a simulated installer.".into())
        }
        Effect::Discard { .. } => (),
    }
}

fn release() -> Response {
    let root = "https://github.com/ipavlidakis/gh-orchestrator/releases";
    let asset = |name: &str| Asset {
        name: name.into(),
        url: format!("{root}/download/v2.0.0/{name}"),
        size: 1024,
    };
    Response {
        status: 200,
        headers: Headers::default(),
        release: Some(Release {
            tag: "v2.0.0".into(),
            name: Some("GHOrchestrator 2.0.0".into()),
            notes: Some(
                "Improves dashboard refresh and adds detail to pull request checks.".into(),
            ),
            url: format!("{root}/tag/v2.0.0"),
            draft: false,
            prerelease: false,
            assets: vec![
                asset("GHOrchestrator.dmg"),
                asset("GHOrchestrator.dmg.sha256.txt"),
            ],
        }),
        message: String::new(),
    }
}
