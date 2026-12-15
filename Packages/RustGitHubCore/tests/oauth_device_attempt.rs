use gh_rust_github_core::oauth::device::{Action, Attempt, Failure, Progress, Request, RequestKind};
use std::time::Duration;

const CODE: &[u8] = br#"{"device_code":"test+device","user_code":"ABCD-TEST","verification_uri":"https://example.test/activate","expires_in":900,"interval":5}"#;

fn seconds(value: u64) -> Duration {
    Duration::from_secs(value)
}

fn send(driver: &mut Attempt, now: u64, expected: RequestKind) -> Request {
    let Action::Send(request) = driver.advance(seconds(now)).unwrap() else {
        panic!("expected an HTTP effect");
    };
    assert_eq!(request.kind, expected);
    request
}

fn start(driver: &mut Attempt) -> Request {
    let request = send(driver, 0, RequestKind::DeviceCode);
    assert_eq!(request.kind.path(), "/login/device/code");
    assert_eq!(request.kind.method(), "POST");
    assert!(request.authorization.is_none());
    assert!(matches!(
        driver.complete(request.ticket, seconds(1), 200, CODE).unwrap(),
        Progress::ShowPrompt(_)
    ));
    request
}

#[test]
fn plans_anonymous_forms_and_requires_provisional_account_validation() {
    let mut driver = Attempt::new(" client+id ", &[" repo ", "workflow", "repo", ""]).unwrap();
    let start = start(&mut driver);
    assert_eq!(start.form.as_deref(), Some("client_id=client%2Bid&scope=repo%20workflow"));
    assert!(matches!(driver.advance(seconds(5)), Ok(Action::WaitUntil(wake)) if wake == seconds(6)));

    let poll = send(&mut driver, 6, RequestKind::Token);
    assert_eq!(poll.kind.path(), "/login/oauth/access_token");
    assert!(poll.authorization.is_none());
    assert_eq!(poll.form.as_deref(), Some(
        "client_id=client%2Bid&device_code=test%2Bdevice&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"
    ));
    assert_eq!(
        driver.complete(poll.ticket, seconds(7), 200, br#"{"error":"authorization_pending","unused":-0.1e+99}"#),
        Ok(Progress::Pending)
    );
    assert!(matches!(driver.advance(seconds(11)), Ok(Action::WaitUntil(wake)) if wake == seconds(12)));

    let poll = send(&mut driver, 12, RequestKind::Token);
    assert!(matches!(driver.advance(seconds(12)), Ok(Action::InFlight)));
    let synthetic_token = format!("synthetic-{}", poll.ticket);
    let response = format!(r#"{{"access_token":"{synthetic_token}","token_type":"bearer","scope":"repo, workflow","expires_in":42}}"#);
    assert_eq!(driver.complete(poll.ticket, seconds(13), 200, response.as_bytes()), Ok(Progress::ValidateAccount));
    assert!(driver.take_session().is_none());
    let validate = send(&mut driver, 13, RequestKind::Account);
    assert_eq!(validate.kind.method(), "GET");
    assert_eq!(validate.kind.path(), "/user");
    assert!(validate.form.is_none());
    assert!(validate.authorization == Some(format!("Bearer {synthetic_token}")));
    assert_eq!(driver.complete(poll.ticket, seconds(13), 200, response.as_bytes()), Ok(Progress::Ignored));
    assert_eq!(
        driver.complete(validate.ticket, seconds(14), 200, br#"{"login":" octocat "}"#),
        Ok(Progress::Ready)
    );
    let session = driver.take_session().unwrap();
    assert_eq!(session.login, "octocat");
    assert!(session.credential.access_token == synthetic_token);
    assert_eq!(session.credential.scopes, ["repo", "workflow"]);
    assert_eq!(session.credential.access_expires_at, Some(seconds(55)));
    assert!(driver.take_session().is_none());
}

#[test]
fn retired_attempt_and_mismatched_ticket_discard_completions() {
    let mut driver = Attempt::new("fixture", &[]).unwrap();
    let first = start(&mut driver);
    let poll = send(&mut driver, 6, RequestKind::Token);
    assert_eq!(driver.complete(first.ticket, seconds(6), 200, CODE), Ok(Progress::Ignored));
    driver.retire();
    assert_eq!(driver.complete(poll.ticket, seconds(6), 401, b""), Ok(Progress::Ignored));
    assert!(matches!(driver.advance(seconds(6)), Ok(Action::Finished)));
    assert!(driver.take_session().is_none());
}

#[test]
fn denial_malformed_token_and_transport_failure_are_terminal() {
    for (status, body, expected) in [
        (200, br#"{"error":"access_denied"}"#.as_slice(), Failure::AccessDenied),
        (200, br#"{"error":"token_expired"}"#.as_slice(), Failure::Expired),
        (200, br#"{"access_token":"missing scheme"}"#.as_slice(), Failure::InvalidToken),
        (200, br#"{"error":"slow_down","interval":1.5}"#.as_slice(), Failure::InvalidResponse),
        (401, b"".as_slice(), Failure::HttpStatus(401)),
    ] {
        let mut driver = Attempt::new("fixture", &[]).unwrap();
        start(&mut driver);
        let poll = send(&mut driver, 6, RequestKind::Token);
        assert_eq!(driver.complete(poll.ticket, seconds(6), status, body), Err(expected));
        assert!(matches!(driver.advance(seconds(7)), Ok(Action::Finished)));
        assert!(driver.take_session().is_none());
    }
}
