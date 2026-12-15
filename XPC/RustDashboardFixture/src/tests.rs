use super::*;

#[derive(Default)]
struct Fixture {
    text: Vec<u8>,
    rows: Vec<InputRow>,
    cursor: Text,
    has_next: u8,
    issue_count: i64,
    out_of_bounds_denial: u8,
}

impl Fixture {
    fn append(&mut self, value: &str) -> Text {
        let span = Text {
            offset: self.text.len() as u32,
            length: value.len() as u32,
        };
        self.text.extend_from_slice(value.as_bytes());
        span
    }

    fn row(&mut self, number: i64, oid: &str, rollup: &str) {
        let repository_key = self.append("fixture/project");
        let head = self.append(&"a".repeat(40));
        let commit_oid = self.append(oid);
        let rollup_state = self.append(rollup);
        let review_decision = self.append("APPROVED");
        let mergeable = self.append("CONFLICTING");
        self.rows.push(InputRow {
            number,
            repository_key,
            head,
            commit_oid,
            rollup_state,
            review_decision,
            mergeable,
            is_pull_request: 1,
            has_required_fields: 1,
            ..InputRow::default()
        });
    }

    fn step(&self, state: *mut ListingState) -> (Status, Vec<Selection>) {
        let page = Page {
            issue_count: self.issue_count,
            rows: self.rows.as_ptr(),
            count: self.rows.len(),
            text: self.text.as_ptr(),
            text_count: self.text.len(),
            cursor: self.cursor,
            has_next_page: self.has_next,
            has_out_of_bounds_denial: self.out_of_bounds_denial,
        };
        let mut output = vec![Selection::default(); self.rows.len()];
        // SAFETY: The fixture owns all the input and output buffers for this call.
        let status = unsafe { gh_rust_dashboard_listing_page(state, &page, output.as_mut_ptr()) };
        (status, output)
    }
}

#[test]
fn projects_verdicts_against_the_current_head() {
    let mut fixture = Fixture::default();
    let oid = "A".repeat(40);
    for (index, rollup) in ["SUCCESS", "EXPECTED", "FAILURE", "", "", "QUEUED"].iter().enumerate() {
        fixture.row(index as i64 + 1, &oid, rollup);
    }
    fixture.rows[3].rollup_is_absent = 1;
    fixture.row(7, &"b".repeat(40), "SUCCESS");
    fixture.row(8, &oid, "SUCCESS");
    fixture.rows[7].are_checks_withheld = 1;
    fixture.row(9, &oid, "SUCCESS");
    fixture.rows[8].is_head_withheld = 1;

    let state = gh_rust_dashboard_listing_create();
    let (status, rows) = fixture.step(state);
    // SAFETY: The state is returned exactly once, after all calls have finished.
    unsafe { gh_rust_dashboard_listing_destroy(state) };
    assert_eq!(status, Status::Done);
    assert_eq!(
        rows.iter().map(|row| row.checks).collect::<Vec<_>>(),
        [
            Check::Passing, Check::Pending, Check::Failing, Check::None,
            Check::Unavailable, Check::Unavailable, Check::Unavailable,
            Check::Unavailable, Check::Unavailable,
        ]
    );
    assert_eq!(rows[0].review, Review::Approved);
    assert_eq!(rows[0].mergeable, Mergeable::Conflicting);
    assert_eq!(rows[7].retain_head, 1);
    assert_eq!(rows[8].retain_head, 0);
}

#[test]
fn keeps_first_row_and_rejects_repeated_cursor() {
    let mut fixture = Fixture::default();
    fixture.row(1, "", "");
    fixture.row(1, "", "");
    fixture.has_next = 1;
    fixture.cursor = fixture.append("second-page");
    let state = gh_rust_dashboard_listing_create();
    let (status, rows) = fixture.step(state);
    assert_eq!(status, Status::Next);
    assert_eq!([rows[0].include, rows[1].include], [1, 0]);
    assert_eq!(fixture.step(state).0, Status::Cursor);
    // SAFETY: The state is returned exactly once, after all calls have finished.
    unsafe { gh_rust_dashboard_listing_destroy(state) };
}

#[test]
fn validates_denials_and_bounds_at_the_abi() {
    for expected in [Status::Done, Status::DeniedRow, Status::NullRow, Status::SearchCap, Status::Bounds] {
        let mut fixture = Fixture::default();
        fixture.rows.push(InputRow { is_null: 1, ..InputRow::default() });
        match expected {
            Status::Done => fixture.rows[0].is_forbidden = 1,
            Status::DeniedRow => fixture.out_of_bounds_denial = 1,
            Status::NullRow => {}
            Status::SearchCap => fixture.issue_count = 1_001,
            Status::Bounds => fixture.rows.resize_with(101, InputRow::default),
            _ => unreachable!(),
        }
        let state = gh_rust_dashboard_listing_create();
        assert_eq!(fixture.step(state).0, expected);
        // SAFETY: The state is returned exactly once, after all calls have finished.
        unsafe { gh_rust_dashboard_listing_destroy(state) };
    }
}

#[test]
fn rejects_invalid_views_and_contains_an_unwind() {
    let span = Text { offset: 1, length: u32::MAX };
    assert_eq!(span.read(b"external"), Err(Status::Bounds));
    assert_eq!(Text { offset: 0, length: 1 }.read(&[0xFF]), Err(Status::Bounds));
    assert_eq!(contain(|| panic!("fixture unwind")), Status::Panicked);
}
