#ifndef GH_RUST_DASHBOARD_FIXTURE_H
#define GH_RUST_DASHBOARD_FIXTURE_H

#include <stddef.h>
#include <stdint.h>

typedef enum : uint32_t {
    GH_DASHBOARD_DONE = 0,
    GH_DASHBOARD_NEXT = 1,
    GH_DASHBOARD_PANICKED = 2,
    GH_DASHBOARD_BOUNDS = 3,
    GH_DASHBOARD_SEARCH_CAP = 4,
    GH_DASHBOARD_DENIED_ROW = 5,
    GH_DASHBOARD_NULL_ROW = 6,
    GH_DASHBOARD_REPOSITORY = 7,
    GH_DASHBOARD_REQUIRED_FIELDS = 8,
    GH_DASHBOARD_NUMBER = 9,
    GH_DASHBOARD_CURSOR = 10,
} GHDashboardStatus;

typedef enum : uint8_t {
    GH_DASHBOARD_REVIEW_NONE = 0,
    GH_DASHBOARD_REVIEW_REQUIRED = 1,
    GH_DASHBOARD_APPROVED = 2,
    GH_DASHBOARD_CHANGES_REQUESTED = 3,
} GHDashboardReview;

typedef enum : uint8_t {
    GH_DASHBOARD_MERGE_UNKNOWN = 0,
    GH_DASHBOARD_MERGEABLE = 1,
    GH_DASHBOARD_CONFLICTING = 2,
} GHDashboardMergeable;

typedef enum : uint8_t {
    GH_DASHBOARD_CHECK_NONE = 0,
    GH_DASHBOARD_CHECK_UNAVAILABLE = 1,
    GH_DASHBOARD_CHECK_PENDING = 2,
    GH_DASHBOARD_CHECK_PASSING = 3,
    GH_DASHBOARD_CHECK_FAILING = 4,
} GHDashboardCheck;

typedef struct {
    uint32_t offset;
    uint32_t length;
} GHDashboardText;

typedef struct {
    int64_t number;
    GHDashboardText repository_key;
    GHDashboardText head;
    GHDashboardText commit_oid;
    GHDashboardText rollup_state;
    GHDashboardText review_decision;
    GHDashboardText mergeable;
    uint8_t is_null;
    uint8_t is_pull_request;
    uint8_t is_forbidden;
    uint8_t is_head_withheld;
    uint8_t are_checks_withheld;
    uint8_t has_required_fields;
    uint8_t rollup_is_absent;
} GHDashboardInputRow;

typedef struct {
    int64_t issue_count;
    const GHDashboardInputRow *rows;
    size_t count;
    const uint8_t *text;
    size_t text_count;
    GHDashboardText cursor;
    uint8_t has_next_page;
    uint8_t has_out_of_bounds_denial;
} GHDashboardPage;

typedef struct {
    uint8_t include;
    uint8_t retain_head;
    GHDashboardReview review;
    GHDashboardMergeable mergeable;
    GHDashboardCheck checks;
} GHDashboardSelection;

typedef struct GHDashboardListingState GHDashboardListingState;

// One state per listing. The host must dispose it exactly once, including on failure.
// Calls on a state must be exclusive. Inputs and 'page.count' output slots are borrowed
// for the call. Output is valid only on DONE and NEXT. Dispose the state after a failure.
GHDashboardListingState *gh_rust_dashboard_listing_create(void);
GHDashboardStatus gh_rust_dashboard_listing_page(
    GHDashboardListingState *state, const GHDashboardPage *page, GHDashboardSelection *output
);
void gh_rust_dashboard_listing_destroy(GHDashboardListingState *state);

#endif
