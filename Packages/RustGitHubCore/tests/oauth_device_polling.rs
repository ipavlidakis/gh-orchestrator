use gh_rust_github_core::oauth::{
    AttemptStatus, NextPoll, OAuthError, PollFailure, PollOutcome, PollReply, PollSchedule,
};
use std::time::Duration;

use AttemptStatus::{Cancelled, Current, Superseded};

fn seconds(value: u64) -> Duration {
    Duration::from_secs(value)
}

fn error(code: &str, interval_seconds: Option<i64>) -> PollReply<'_> {
    PollReply::Error {
        error: OAuthError {
            code,
            description: None,
            documentation_url: None,
        },
        interval_seconds,
    }
}

fn pending(schedule: PollSchedule, now: Duration, reply: PollReply<'_>) -> PollSchedule {
    let PollOutcome::Pending(schedule) = schedule.complete(now, Current, reply).unwrap() else {
        panic!("expected another poll");
    };
    schedule
}

#[test]
fn swift_pending_and_slow_down_sequence_waits_five_five_and_ten_seconds() {
    // GitHubAuthControllerTests uses these three token replies in order.
    let schedule = PollSchedule::new(seconds(0), 900, 5);
    assert_eq!(
        schedule.next(seconds(0), Current),
        Ok(NextPoll::WaitUntil(seconds(5)))
    );
    assert_eq!(schedule.next(seconds(5), Current), Ok(NextPoll::SendPoll));

    let schedule = pending(schedule, seconds(5), error("authorization_pending", None));
    assert_eq!(
        schedule.next(seconds(5), Current),
        Ok(NextPoll::WaitUntil(seconds(10)))
    );
    assert_eq!(schedule.next(seconds(10), Current), Ok(NextPoll::SendPoll));

    let schedule = pending(schedule, seconds(10), error("slow_down", None));
    assert_eq!(
        schedule.next(seconds(10), Current),
        Ok(NextPoll::WaitUntil(seconds(20)))
    );
    assert_eq!(schedule.next(seconds(20), Current), Ok(NextPoll::SendPoll));
    assert_eq!(
        schedule.complete(seconds(20), Current, PollReply::TokenReady),
        Ok(PollOutcome::ValidateAccount)
    );
}

#[test]
fn slow_down_uses_the_larger_interval_and_carries_it_forward() {
    // GitHubDeviceFlowTests gives 9 and 20 independently at a fallback of 5.
    for (server_interval, expected_interval) in [(9, 10), (20, 20)] {
        let schedule = PollSchedule::new(seconds(0), 900, 5);
        assert_eq!(schedule.next(seconds(5), Current), Ok(NextPoll::SendPoll));
        let received_at = Duration::from_millis(5_250);
        let schedule = pending(
            schedule,
            received_at,
            error(" \nslow_down\t", Some(server_interval)),
        );
        let next_poll_at = received_at + seconds(expected_interval);
        assert_eq!(
            schedule.next(received_at, Current),
            Ok(NextPoll::WaitUntil(next_poll_at))
        );
        assert_eq!(schedule.next(next_poll_at, Current), Ok(NextPoll::SendPoll));

        let schedule = pending(
            schedule,
            next_poll_at,
            error("authorization_pending", Some(100)),
        );
        let pending_poll_at = next_poll_at + seconds(expected_interval);
        assert_eq!(
            schedule.next(next_poll_at, Current),
            Ok(NextPoll::WaitUntil(pending_poll_at))
        );
        assert_eq!(
            schedule.next(pending_poll_at, Current),
            Ok(NextPoll::SendPoll)
        );
        let schedule = pending(schedule, pending_poll_at, error("slow_down", Some(1)));
        assert_eq!(
            schedule.next(pending_poll_at, Current),
            Ok(NextPoll::WaitUntil(
                pending_poll_at + seconds(expected_interval + 5)
            ))
        );
    }
}

#[test]
fn local_expiry_caps_the_wait_and_prevents_a_poll_at_the_deadline() {
    // The Swift app fixture gets a two-second device code with a five-second interval.
    for interval in [2, 5] {
        let schedule = PollSchedule::new(seconds(3), 2, interval);
        assert_eq!(
            schedule.next(seconds(3), Current),
            Ok(NextPoll::WaitUntil(seconds(5)))
        );
        assert_eq!(
            schedule.next(Duration::from_millis(4_999), Current),
            Ok(NextPoll::WaitUntil(seconds(5)))
        );
        assert_eq!(
            schedule.next(seconds(5), Current),
            Err(PollFailure::ExpiredToken)
        );
        assert_eq!(
            schedule.next(seconds(6), Current),
            Err(PollFailure::ExpiredToken)
        );
    }
}

#[test]
fn pending_reply_cannot_extend_the_original_expiration() {
    let schedule = PollSchedule::new(seconds(0), 7, 5);
    assert_eq!(schedule.next(seconds(5), Current), Ok(NextPoll::SendPoll));
    let schedule = pending(schedule, seconds(6), error("slow_down", Some(20)));
    assert_eq!(
        schedule.next(seconds(6), Current),
        Ok(NextPoll::WaitUntil(seconds(7)))
    );
    assert_eq!(
        schedule.next(seconds(7), Current),
        Err(PollFailure::ExpiredToken)
    );
}

#[test]
fn in_flight_replies_preserve_swift_deadline_ordering() {
    for (reply, expected) in [
        (
            error("authorization_pending", None),
            Err(PollFailure::ExpiredToken),
        ),
        (PollReply::TokenReady, Ok(PollOutcome::ValidateAccount)),
        (
            error("access_denied", None),
            Err(PollFailure::AccessDenied {
                description: None,
                documentation_url: None,
            }),
        ),
    ] {
        let schedule = PollSchedule::new(seconds(0), 7, 5);
        assert_eq!(schedule.next(seconds(5), Current), Ok(NextPoll::SendPoll));
        assert_eq!(schedule.complete(seconds(8), Current, reply), expected);
    }
}

#[test]
fn denial_and_both_server_expiry_spellings_stop_immediately() {
    let schedule = PollSchedule::new(seconds(0), 900, 5);
    let denied = OAuthError {
        code: "access_denied",
        description: Some("Request declined"),
        documentation_url: Some("https://login.enterprise.example/help"),
    };
    assert_eq!(schedule.next(seconds(5), Current), Ok(NextPoll::SendPoll));
    assert_eq!(
        schedule.complete(
            seconds(5),
            Current,
            PollReply::Error {
                error: denied,
                interval_seconds: None
            },
        ),
        Err(PollFailure::AccessDenied {
            description: denied.description,
            documentation_url: denied.documentation_url,
        })
    );
    for code in ["expired_token", "token_expired"] {
        let schedule = PollSchedule::new(seconds(0), 900, 5);
        assert_eq!(schedule.next(seconds(5), Current), Ok(NextPoll::SendPoll));
        assert_eq!(
            schedule.complete(seconds(5), Current, error(code, None)),
            Err(PollFailure::ExpiredToken)
        );
    }
}

#[test]
fn other_server_errors_keep_their_typed_disposition() {
    let unknown = OAuthError {
        code: "new_error",
        description: Some("OAuth response"),
        documentation_url: Some("https://login.enterprise.example/help"),
    };
    let blank = OAuthError {
        code: " \n",
        ..unknown
    };
    for (input, expected) in [
        ("device_flow_disabled", PollFailure::DeviceFlowDisabled),
        (
            "incorrect_client_credentials",
            PollFailure::IncorrectClientCredentials,
        ),
        ("incorrect_device_code", PollFailure::IncorrectDeviceCode),
        ("unsupported_grant_type", PollFailure::UnsupportedGrantType),
        (" new_error ", PollFailure::AuthorizationFailed(unknown)),
        (blank.code, PollFailure::TokenExchangeFailed(blank)),
    ] {
        let schedule = PollSchedule::new(seconds(0), 900, 5);
        assert_eq!(schedule.next(seconds(5), Current), Ok(NextPoll::SendPoll));
        assert_eq!(
            schedule.complete(
                seconds(5),
                Current,
                PollReply::Error {
                    error: OAuthError {
                        code: input,
                        ..unknown
                    },
                    interval_seconds: None
                },
            ),
            Err(expected)
        );
    }
}

#[test]
fn cancellation_preempts_wait_dispatch_and_in_flight_reply() {
    let schedule = PollSchedule::new(seconds(0), 7, 5);
    for now in [seconds(1), seconds(5), seconds(7)] {
        assert_eq!(schedule.next(now, Cancelled), Err(PollFailure::Cancelled));
    }
    assert_eq!(schedule.next(seconds(5), Current), Ok(NextPoll::SendPoll));
    assert_eq!(
        schedule.complete(seconds(8), Cancelled, PollReply::TokenReady),
        Err(PollFailure::Cancelled)
    );
    assert_eq!(Cancelled.check_current(), Err(PollFailure::Cancelled));
}

#[test]
fn superseded_poll_and_validation_cannot_publish_or_replace_the_new_attempt() {
    let replacement = PollSchedule::new(seconds(6), 900, 5);
    for reply in [error("authorization_pending", None), PollReply::TokenReady] {
        let old = PollSchedule::new(seconds(0), 900, 5);
        assert_eq!(old.next(seconds(5), Current), Ok(NextPoll::SendPoll));
        assert_eq!(
            old.next(seconds(6), Superseded),
            Err(PollFailure::Superseded)
        );
        assert_eq!(
            old.complete(seconds(7), Superseded, reply),
            Err(PollFailure::Superseded)
        );
    }
    assert_eq!(
        replacement.next(seconds(7), Current),
        Ok(NextPoll::WaitUntil(seconds(11)))
    );
    assert_eq!(
        replacement.next(seconds(11), Current),
        Ok(NextPoll::SendPoll)
    );
    assert_eq!(
        replacement.complete(seconds(11), Current, PollReply::TokenReady),
        Ok(PollOutcome::ValidateAccount)
    );
    // The attempt can lose ownership during account validation too.
    assert_eq!(Superseded.check_current(), Err(PollFailure::Superseded));
    assert_eq!(Current.check_current(), Ok(()));
}

#[test]
fn nonpositive_lifetime_expires_and_pending_floors_the_next_interval() {
    for lifetime in [0, -1] {
        let schedule = PollSchedule::new(seconds(0), lifetime, 5);
        assert_eq!(
            schedule.next(seconds(0), Current),
            Err(PollFailure::ExpiredToken)
        );
    }
    for interval in [0, -1] {
        let schedule = PollSchedule::new(seconds(0), 900, interval);
        assert_eq!(schedule.next(seconds(0), Current), Ok(NextPoll::SendPoll));
        let schedule = pending(schedule, seconds(0), error("authorization_pending", None));
        assert_eq!(
            schedule.next(seconds(0), Current),
            Ok(NextPoll::WaitUntil(seconds(1)))
        );
    }
}
