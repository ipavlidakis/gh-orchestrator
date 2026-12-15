use gh_rust_github_core::dashboard::Review;
use gh_rust_github_core::notifications::{
    Baseline, Comment, Event, EventKind, Generation, Job, PullRequest, Scope, Snapshot,
    Subscription, Subscriptions, Trigger, Workflow, WorkflowEvent,
};
use gh_rust_github_core::reads::{CredentialScope, LeaseId, SessionIdentity};
use gh_rust_github_core::scheduling::{Configuration, Effect, Scheduler, Timeline};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const REPO: &str = "Owner/Repo";
const OTHER: &str = "Owner/Other";
const GENERATION: Generation = Generation {
    account: SessionIdentity(1),
    epoch: 1,
};
const ALL: [Trigger; 6] = [
    Trigger::PullRequestCreated,
    Trigger::Approval,
    Trigger::ChangesRequested,
    Trigger::NewUnresolvedReviewComment,
    Trigger::WorkflowRunCompleted,
    Trigger::WorkflowJobCompleted,
];

fn enabled(repository: &str, triggers: impl IntoIterator<Item = Trigger>) -> Subscription {
    Subscription {
        repository: repository.into(),
        triggers: triggers.into_iter().collect(),
        ..Subscription::default()
    }
}

fn snapshot(
    repository: &str,
    pull_requests: Vec<PullRequest>,
    triggers: impl IntoIterator<Item = Trigger>,
) -> Snapshot {
    Snapshot {
        repository: repository.into(),
        pull_requests,
        complete_triggers: triggers.into_iter().collect(),
    }
}

fn pr(number: i64, review: Review) -> PullRequest {
    PullRequest {
        number,
        title: format!("Pull request {number}"),
        url: format!("https://example.test/Owner/Repo/pull/{number}"),
        author_login: Some("contributor".into()),
        review,
        ..PullRequest::default()
    }
}

fn comment(id: i64) -> Comment {
    Comment {
        url: format!("https://example.test/comment/{id}"),
        author_login: "reviewer".into(),
        body: format!("Comment {id}"),
        file: "src/lib.rs".into(),
    }
}

fn run(id: i64, attempt: i64, name: &str, completed: bool, jobs: Vec<Job>) -> Workflow {
    Workflow {
        id,
        attempt,
        name: name.into(),
        completed,
        conclusion: completed.then(|| "success".into()),
        details_url: Some(format!("https://example.test/run/{id}/attempt/{attempt}")),
        jobs,
    }
}

fn job(id: i64, name: &str, completed: bool) -> Job {
    Job {
        id,
        name: name.into(),
        completed,
        conclusion: completed.then(|| "failure".into()),
        details_url: Some(format!("https://example.test/job/{id}")),
    }
}

fn baseline(subscriptions: impl IntoIterator<Item = Subscription>) -> Baseline {
    let mut baseline = Baseline::default();
    assert!(baseline.configure(
        GENERATION,
        Subscriptions::new(subscriptions),
        &BTreeSet::new()
    ));
    baseline
}

fn poll(baseline: &mut Baseline, snapshots: &[Snapshot]) -> Vec<Event> {
    baseline.evaluate(GENERATION, snapshots).unwrap()
}

fn ids(events: &[Event]) -> Vec<String> {
    events.iter().map(Event::id).collect()
}

#[test]
fn initial_complete_signals_and_newly_observed_prs_seed_quietly() {
    let mut baseline = baseline([enabled(" owner/repo ", ALL)]);
    let historic = |number| PullRequest {
        comments: vec![comment(number)],
        workflows: vec![run(10, 1, "CI", true, vec![job(101, "Build", true)])],
        ..pr(number, Review::Approved)
    };
    assert!(poll(&mut baseline, &[snapshot(REPO, vec![historic(1)], ALL)]).is_empty());
    let rows = || vec![historic(1), historic(2)];
    let events = poll(&mut baseline, &[snapshot(REPO, rows(), ALL)]);
    assert_eq!(ids(&events), ["owner/repo#2:created"]);
    assert_eq!(events[0].repository, REPO);
    assert_eq!(events[0].author_login.as_deref(), Some("contributor"));
    assert_eq!(events[0].pull_request_title, "Pull request 2");
    assert_eq!(events[0].target_url, events[0].pull_request_url);
    assert!(poll(&mut baseline, &[snapshot(REPO, rows(), ALL)]).is_empty());
}

#[test]
fn comparable_review_comment_and_actions_changes_emit_in_swift_order() {
    let mut baseline = baseline([enabled(REPO, ALL)]);
    let initial = || vec![pr(2, Review::Required), pr(1, Review::Required)];
    let changed = || {
        vec![
            PullRequest {
                comments: vec![comment(11), comment(11)],
                workflows: vec![run(10, 1, "CI", true, vec![job(101, "Build", true)])],
                ..pr(2, Review::Approved)
            },
            pr(1, Review::ChangesRequested),
        ]
    };
    assert!(poll(&mut baseline, &[snapshot(REPO, initial(), ALL)]).is_empty());
    let events = poll(&mut baseline, &[snapshot(REPO, changed(), ALL)]);
    assert_eq!(
        ids(&events),
        [
            "owner/repo#2:approval",
            "owner/repo#2:comment:https://example.test/comment/11",
            "owner/repo#2:workflow:10:attempt:1:completed:success",
            "owner/repo#2:workflow:10:attempt:1:job:101:completed:failure",
            "owner/repo#1:changes-requested",
        ]
    );
    assert_eq!(
        events[1].kind,
        EventKind::NewUnresolvedReviewComment {
            author_login: "reviewer".into(),
            body: "Comment 11".into(),
            file: "src/lib.rs".into(),
        }
    );
    assert_eq!(
        events[2].target_url,
        "https://example.test/run/10/attempt/1"
    );
    assert_eq!(
        events[3].kind,
        EventKind::WorkflowJobCompleted {
            workflow: WorkflowEvent {
                id: 10,
                attempt: 1,
                name: "CI".into(),
                conclusion: Some("success".into())
            },
            id: 101,
            name: "Build".into(),
            conclusion: Some("failure".into()),
        }
    );
    assert_eq!(events[3].target_url, "https://example.test/job/101");
    assert!(poll(&mut baseline, &[snapshot(REPO, changed(), ALL)]).is_empty());
    assert!(poll(&mut baseline, &[snapshot(REPO, initial(), ALL)]).is_empty());
    assert_eq!(
        ids(&poll(&mut baseline, &[snapshot(REPO, changed(), ALL)])),
        ["owner/repo#2:approval", "owner/repo#1:changes-requested",]
    );
}

#[test]
fn incomplete_and_missing_scopes_keep_the_last_comparable_signal_until_recovery() {
    let mut baseline = baseline([enabled(REPO, ALL), enabled(OTHER, ALL)]);
    let changed = || PullRequest {
        comments: vec![comment(1)],
        ..pr(1, Review::Approved)
    };
    let initial = [
        snapshot(REPO, vec![pr(1, Review::Required)], ALL),
        snapshot(OTHER, vec![pr(1, Review::Required)], ALL),
    ];
    assert!(poll(&mut baseline, &initial).is_empty());
    let partial = [snapshot(
        REPO,
        vec![changed()],
        [Trigger::Approval, Trigger::ChangesRequested],
    )];
    assert_eq!(
        ids(&poll(&mut baseline, &partial)),
        ["owner/repo#1:approval"]
    );
    assert!(poll(&mut baseline, &[snapshot(OTHER, vec![], [])]).is_empty());

    let recovered = [
        snapshot(REPO, vec![changed()], ALL),
        snapshot(OTHER, vec![pr(1, Review::Approved)], ALL),
    ];
    assert_eq!(
        ids(&poll(&mut baseline, &recovered)),
        [
            "owner/repo#1:comment:https://example.test/comment/1",
            "owner/other#1:approval",
        ]
    );
    assert!(poll(&mut baseline, &recovered).is_empty());
    assert!(poll(&mut baseline, &[snapshot(OTHER, vec![], ALL)]).is_empty());
    assert_eq!(
        ids(&poll(
            &mut baseline,
            &[snapshot(OTHER, vec![pr(1, Review::Approved)], ALL)]
        )),
        ["owner/other#1:created",]
    );
}

#[test]
fn creation_recovery_seeds_other_matching_signals_quietly() {
    let mut baseline = baseline([enabled(REPO, ALL)]);
    assert!(poll(&mut baseline, &[snapshot(REPO, vec![], ALL)]).is_empty());
    assert!(
        poll(
            &mut baseline,
            &[snapshot(
                REPO,
                vec![pr(7, Review::Required)],
                [Trigger::Approval]
            )]
        )
        .is_empty()
    );
    let recovered = [snapshot(REPO, vec![pr(7, Review::Approved)], ALL)];
    assert_eq!(
        ids(&poll(&mut baseline, &recovered)),
        ["owner/repo#7:created"]
    );
    assert!(poll(&mut baseline, &recovered).is_empty());
}

#[test]
fn coalesced_remove_and_readd_reseeds_only_the_removed_repository() {
    let subscriptions = || Subscriptions::new([enabled(REPO, ALL), enabled(OTHER, ALL)]);
    let mut baseline = baseline([enabled(REPO, ALL), enabled(OTHER, ALL)]);
    let rows = |review| {
        [
            snapshot(REPO, vec![pr(1, review)], ALL),
            snapshot(OTHER, vec![pr(1, review)], ALL),
        ]
    };
    assert!(poll(&mut baseline, &rows(Review::Required)).is_empty());
    let removed = Subscriptions::new([enabled(OTHER, ALL)]);
    let retired = subscriptions().retired_scopes(&removed);
    assert_eq!(
        retired,
        ALL.map(|trigger| Scope::new(REPO, trigger))
            .into_iter()
            .collect()
    );
    let generation = Generation {
        epoch: 2,
        ..GENERATION
    };
    assert!(baseline.configure(generation, subscriptions(), &retired));
    assert_eq!(baseline.evaluate(GENERATION, &rows(Review::Approved)), None);
    assert_eq!(
        ids(&baseline
            .evaluate(generation, &rows(Review::Approved))
            .unwrap()),
        ["owner/other#1:approval"]
    );
    assert_eq!(
        ids(&baseline
            .evaluate(generation, &rows(Review::ChangesRequested))
            .unwrap()),
        [
            "owner/repo#1:changes-requested",
            "owner/other#1:changes-requested",
        ]
    );
}

#[test]
fn reenabled_trigger_seeds_while_review_and_comment_baselines_continue_independently() {
    let mut baseline = baseline([enabled(REPO, ALL)]);
    assert!(
        poll(
            &mut baseline,
            &[snapshot(REPO, vec![pr(1, Review::Required)], ALL)]
        )
        .is_empty()
    );
    let without_approval = ALL
        .into_iter()
        .filter(|trigger| *trigger != Trigger::Approval);
    let disabled = Generation {
        epoch: 2,
        ..GENERATION
    };
    assert!(baseline.configure(
        disabled,
        Subscriptions::new([enabled(REPO, without_approval)]),
        &BTreeSet::new()
    ));
    let approved = || PullRequest {
        comments: vec![comment(1)],
        ..pr(1, Review::Approved)
    };
    let events = baseline
        .evaluate(disabled, &[snapshot(REPO, vec![approved()], ALL)])
        .unwrap();
    assert_eq!(
        ids(&events),
        ["owner/repo#1:comment:https://example.test/comment/1"]
    );
    let restored = Generation {
        epoch: 3,
        ..GENERATION
    };
    assert!(baseline.configure(
        restored,
        Subscriptions::new([enabled(REPO, ALL)]),
        &BTreeSet::new()
    ));
    assert!(
        baseline
            .evaluate(restored, &[snapshot(REPO, vec![approved()], ALL)])
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        ids(&baseline
            .evaluate(
                restored,
                &[snapshot(REPO, vec![pr(1, Review::ChangesRequested)], ALL)]
            )
            .unwrap()),
        ["owner/repo#1:changes-requested",]
    );
}

fn filtered(workflow: &str, job: &str) -> Subscription {
    Subscription {
        workflow_names: BTreeSet::from([workflow.into(), "".into()]),
        job_names_by_workflow: BTreeMap::from([(workflow.into(), BTreeSet::from([job.into()]))]),
        ..enabled(REPO, ALL)
    }
}

#[test]
fn workflow_and_job_filters_retire_only_their_own_comparison_scopes() {
    let mut baseline = baseline([filtered(" CI ", " BUILD ")]);
    let ci = |completed| {
        run(
            10,
            1,
            "Ci",
            completed,
            vec![job(101, "Build", completed), job(102, "Test", completed)],
        )
    };
    let release = || run(30, 1, "Release", true, vec![job(301, "Publish", true)]);
    let row = |review, workflows| {
        vec![PullRequest {
            workflows,
            ..pr(1, review)
        }]
    };
    let initial = [snapshot(REPO, row(Review::Required, vec![ci(false)]), ALL)];
    assert!(poll(&mut baseline, &initial).is_empty());

    let equivalent = Generation {
        epoch: 2,
        ..GENERATION
    };
    assert!(baseline.configure(
        equivalent,
        Subscriptions::new([filtered("ci", "build")]),
        &BTreeSet::new()
    ));
    let complete = [snapshot(
        REPO,
        row(Review::Approved, vec![ci(true), release()]),
        ALL,
    )];
    let events = baseline.evaluate(equivalent, &complete).unwrap();
    assert_eq!(
        ids(&events),
        [
            "owner/repo#1:approval",
            "owner/repo#1:workflow:10:attempt:1:completed:success",
            "owner/repo#1:workflow:10:attempt:1:job:101:completed:failure",
        ]
    );

    let before = Subscriptions::new([filtered("ci", "build")]);
    let changed_job = Subscriptions::new([filtered("ci", "test")]);
    assert_eq!(
        before.retired_scopes(&changed_job),
        BTreeSet::from([Scope::new(REPO, Trigger::WorkflowJobCompleted)])
    );
    let job_generation = Generation {
        epoch: 3,
        ..GENERATION
    };
    assert!(baseline.configure(job_generation, changed_job, &BTreeSet::new()));
    let rerun = run(10, 2, "CI", true, vec![job(102, "Test", true)]);
    let next = [snapshot(REPO, row(Review::Approved, vec![rerun]), ALL)];
    assert_eq!(
        ids(&baseline.evaluate(job_generation, &next).unwrap()),
        ["owner/repo#1:workflow:10:attempt:2:completed:success"]
    );

    let before = Subscriptions::new([filtered("ci", "test")]);
    let changed_workflow = Subscriptions::new([filtered("release", "publish")]);
    assert_eq!(
        before.retired_scopes(&changed_workflow),
        BTreeSet::from([
            Scope::new(REPO, Trigger::WorkflowRunCompleted),
            Scope::new(REPO, Trigger::WorkflowJobCompleted),
        ])
    );
    let workflow_generation = Generation {
        epoch: 4,
        ..GENERATION
    };
    assert!(baseline.configure(workflow_generation, changed_workflow, &BTreeSet::new()));
    let events = baseline
        .evaluate(
            workflow_generation,
            &[snapshot(
                REPO,
                row(Review::ChangesRequested, vec![release()]),
                ALL,
            )],
        )
        .unwrap();
    assert_eq!(ids(&events), ["owner/repo#1:changes-requested"]);
}

#[test]
fn actions_attempts_ignore_older_results_and_keep_run_and_job_completion_distinct() {
    let mut baseline = baseline([enabled(REPO, ALL)]);
    let snapshots = |attempt, completed, job_completed, links: bool| {
        let mut job = job(101, "Build", job_completed);
        job.details_url = None;
        let mut run = run(10, attempt, "CI", completed, vec![job]);
        if !links {
            run.details_url = None;
        }
        let row = PullRequest {
            workflows: vec![run],
            ..pr(1, Review::Approved)
        };
        [snapshot(REPO, vec![row], ALL)]
    };
    assert!(poll(&mut baseline, &snapshots(0, true, true, true)).is_empty());
    let job_finished = poll(&mut baseline, &snapshots(1, false, true, true));
    assert_eq!(
        ids(&job_finished),
        ["owner/repo#1:workflow:10:attempt:1:job:101:completed:failure"]
    );
    assert_eq!(
        job_finished[0].target_url,
        "https://example.test/run/10/attempt/1"
    );
    assert!(poll(&mut baseline, &snapshots(0, true, true, true)).is_empty());
    let run_finished = poll(&mut baseline, &snapshots(1, true, true, false));
    assert_eq!(
        ids(&run_finished),
        ["owner/repo#1:workflow:10:attempt:1:completed:success"]
    );
    assert_eq!(run_finished[0].target_url, run_finished[0].pull_request_url);
    let both = poll(&mut baseline, &snapshots(2, true, true, false));
    assert_eq!(
        ids(&both),
        [
            "owner/repo#1:workflow:10:attempt:2:completed:success",
            "owner/repo#1:workflow:10:attempt:2:job:101:completed:failure",
        ]
    );
    assert_eq!(both[1].target_url, both[1].pull_request_url);
    assert!(poll(&mut baseline, &snapshots(2, true, true, false)).is_empty());
}

#[test]
fn stale_settings_and_account_generations_cannot_advance_or_reinstate_a_baseline() {
    let settings = || Subscriptions::new([enabled(REPO, ALL)]);
    let mut baseline = baseline([enabled(REPO, ALL)]);
    let rows = |review| [snapshot(REPO, vec![pr(1, review)], ALL)];
    assert!(poll(&mut baseline, &rows(Review::Required)).is_empty());
    let settings_change = Generation {
        epoch: 2,
        ..GENERATION
    };
    assert!(baseline.configure(settings_change, settings(), &BTreeSet::new()));
    assert!(!baseline.configure(settings_change, Subscriptions::default(), &BTreeSet::new()));
    assert!(!baseline.is_current(GENERATION));
    assert_eq!(baseline.evaluate(GENERATION, &rows(Review::Approved)), None);
    assert_eq!(
        ids(&baseline
            .evaluate(settings_change, &rows(Review::Approved))
            .unwrap()),
        ["owner/repo#1:approval"]
    );

    let replaced = Generation {
        account: SessionIdentity(2),
        epoch: 3,
    };
    assert!(baseline.configure(replaced, settings(), &BTreeSet::new()));
    baseline.retire(GENERATION.account);
    assert!(baseline.is_current(replaced));
    assert_eq!(
        baseline.evaluate(settings_change, &rows(Review::ChangesRequested)),
        None
    );
    assert!(
        baseline
            .evaluate(replaced, &rows(Review::ChangesRequested))
            .unwrap()
            .is_empty()
    );
    baseline.retire(replaced.account);
    assert!(!baseline.is_current(replaced));
    assert!(!baseline.configure(replaced, settings(), &BTreeSet::new()));
    assert_eq!(baseline.evaluate(replaced, &rows(Review::Approved)), None);
}

#[test]
fn reconnect_retains_the_baseline_and_scheduler_rejects_the_held_old_lease() {
    let mut baseline = baseline([enabled(REPO, ALL)]);
    let mut scheduler = Scheduler::default();
    let peer = CredentialScope {
        session: GENERATION.account,
        lease: LeaseId(1),
    };
    let reconnected = CredentialScope {
        lease: LeaseId(2),
        ..peer
    };
    let config = Configuration {
        dashboard_scope: 1,
        notification_scope: Some(2),
        interval_seconds: 60,
    };
    let rows = |review| [snapshot(REPO, vec![pr(1, review)], ALL)];
    assert!(scheduler.install(peer).is_empty());
    let effects = scheduler.configure(peer, config, Duration::ZERO);
    let Effect::Start(seed) = effects[1] else {
        panic!("expected a poll")
    };
    assert!(scheduler.finish(seed));
    assert!(poll(&mut baseline, &rows(Review::Required)).is_empty());

    let Some(Effect::Start(held)) =
        scheduler.wake(Timeline::Notifications, Duration::from_secs(60))
    else {
        panic!("expected a scheduled poll")
    };
    assert!(scheduler.detach(peer).contains(&Effect::Cancel(held)));
    assert!(scheduler.install(reconnected).is_empty());
    assert!(
        scheduler
            .configure(reconnected, config, Duration::from_secs(61))
            .is_empty()
    );
    assert!(!scheduler.finish(held));
    assert!(baseline.is_current(GENERATION));
    let Some(Effect::Start(current)) =
        scheduler.wake(Timeline::Notifications, Duration::from_secs(120))
    else {
        panic!("expected a poll after reconnect")
    };
    assert_eq!(current.credential(), reconnected);
    assert!(scheduler.finish(current));
    assert_eq!(
        ids(&poll(&mut baseline, &rows(Review::Approved))),
        ["owner/repo#1:approval"]
    );
    assert!(poll(&mut baseline, &rows(Review::Approved)).is_empty());
}
