#ifndef GH_RUST_DASHBOARD_FIXTURE_H
#define GH_RUST_DASHBOARD_FIXTURE_H

#include <stddef.h>
#include <stdint.h>

typedef enum : uint32_t {
    GH_RUST_DASHBOARD_AUTHORED = 0,
    GH_RUST_DASHBOARD_REVIEW_REQUESTED = 1,
    GH_RUST_DASHBOARD_OBSERVED = 2,
} GHRustDashboardCategory;

typedef enum : uint32_t {
    GH_RUST_DASHBOARD_OK = 0,
    GH_RUST_DASHBOARD_REJECTED = 1,
    GH_RUST_DASHBOARD_PANICKED = 2,
} GHRustDashboardStatus;

typedef struct {
    const uint8_t *bytes;
    size_t count;
} GHRustDashboardText;

typedef struct {
    uint32_t number;
    uint8_t draft;
    GHRustDashboardText title;
    GHRustDashboardText head;
} GHRustDashboardRow;

// Swift supplies writable storage for one row, borrowed for this call only.
// On success the text views point to immutable library bytes. Swift copies them
// to owned values before suspension. No allocator or pointer ownership transfers.
GHRustDashboardStatus gh_rust_dashboard_fixture_read(
    GHRustDashboardCategory category, GHRustDashboardRow *row
);

#endif
