#ifndef GH_RUST_BACKEND_BRIDGE_H
#define GH_RUST_BACKEND_BRIDGE_H

#include <stdint.h>

enum {
    GH_BRIDGE_VERSION = 2,
    GH_BRIDGE_MAX_BODY = 256 * 1024,
    GH_BRIDGE_MAX_HEADERS = 32 * 1024,
    GH_BRIDGE_MAX_PENDING = 16,
    GH_BRIDGE_MAX_DASHBOARD_INPUT = 4096,
    GH_BRIDGE_MAX_SCHEDULER_INPUT = 64 * 1024,
    GH_BRIDGE_MAX_SETTINGS_INPUT = 4096,
    GH_BRIDGE_MAX_SETTINGS_ATTEMPTS = 32,

    GH_BRIDGE_OK = 0,
    GH_BRIDGE_EMPTY = 1,
    GH_BRIDGE_INVALID = 2,
    GH_BRIDGE_FULL = 3,
    GH_BRIDGE_SMALL = 4,
    GH_BRIDGE_STALE = 5,
    GH_BRIDGE_FATAL = 6,

    GH_BRIDGE_INSTALL = 1,
    GH_BRIDGE_DETACH = 2,
    GH_BRIDGE_REJECT = 3,
    GH_BRIDGE_RETIRE = 4,
    GH_BRIDGE_SUBMIT = 5,
    GH_BRIDGE_CANCEL = 6,
    GH_BRIDGE_HTTP = 7,
    GH_BRIDGE_WAKE = 8,
    GH_BRIDGE_CLOSE = 9,
    GH_BRIDGE_FAULT = 10,
    GH_BRIDGE_DASHBOARD_LIST = 11,
    GH_BRIDGE_DASHBOARD_RESOLVE = 12,
    GH_BRIDGE_SETTINGS_READ = 13,
    GH_BRIDGE_VIEWER_FILES = 14,
    GH_BRIDGE_ACTIONS_DETAILS = 15,
    GH_BRIDGE_ACTIONS_LOG = 16,
    GH_BRIDGE_ACTIONS_LOG_HTTP = 17,
    GH_BRIDGE_DASHBOARD_DETAILS = 18,
    GH_BRIDGE_SCHEDULER = 19,
    GH_BRIDGE_ACTIONS_WRITE = 32,
    GH_BRIDGE_ACTIONS_POST_STARTED = 33,
    GH_BRIDGE_ACTIONS_WRITE_HTTP = 34,
    GH_BRIDGE_VIEWER_WRITE = 35,
    GH_BRIDGE_VIEWER_POST_STARTED = 36,
    GH_BRIDGE_VIEWER_WRITE_HTTP = 37,
    GH_BRIDGE_VIEWER_WRITE_FILE = 0,
    GH_BRIDGE_VIEWER_WRITE_EDIT = 1,
    GH_BRIDGE_VIEWER_WRITE_LIFECYCLE = 2,
    GH_BRIDGE_VIEWER_WRITE_MERGE = 3,
    GH_BRIDGE_VIEWER_WRITE_TEXT = 4,
    GH_BRIDGE_VIEWER_WRITE_TASK = 5,
    GH_BRIDGE_VIEWER_WRITE_REVIEWERS = 6,
    GH_BRIDGE_VIEWER_WRITE_DELETE = 7,
    GH_BRIDGE_VIEWER_WRITE_RESOLVE = 8,
    GH_BRIDGE_VIEWER_WRITE_REACT = 9,
    GH_BRIDGE_VIEWER_WRITE_ADD_COMMENT = 10,
    GH_BRIDGE_VIEWER_WRITE_REPLY = 11,
    GH_BRIDGE_VIEWER_WRITE_LINE_COMMENT = 12,
    GH_BRIDGE_VIEWER_WRITE_REVIEW = 13,
    GH_BRIDGE_VIEWER_CONFIRM_COMMENT = 14,
    GH_BRIDGE_VIEWER_CONFIRM_LINE = 15,
    GH_BRIDGE_VIEWER_CONFIRM_REVIEW = 16,
    GH_BRIDGE_VIEWER_WRITE_FILE_COMMENT = 17,
    GH_BRIDGE_VIEWER_CONFIRM_FILE_COMMENT = 18,
    GH_BRIDGE_SCHEDULER_CONFIGURE = 0,
    GH_BRIDGE_SCHEDULER_REFRESH = 1,
    GH_BRIDGE_SCHEDULER_DASHBOARD = 2,
    GH_BRIDGE_SCHEDULER_NOTIFICATIONS = 3,
    GH_BRIDGE_SCHEDULER_CLOCK = 4,

    GH_BRIDGE_DASHBOARD_DETAILS_CHECKS = 0,
    GH_BRIDGE_DASHBOARD_DETAILS_COMMENTS = 1,

    GH_BRIDGE_ACTIONS_RUN = 0,
    GH_BRIDGE_ACTIONS_JOB = 1,
    GH_BRIDGE_ACTIONS_JOB_WITH_RUN = 2,

    GH_BRIDGE_VIEWER_BIND = 0,
    GH_BRIDGE_VIEWER_CATALOG = 1,
    GH_BRIDGE_VIEWER_PATCH = 2,
    GH_BRIDGE_VIEWER_CLEAR = 3,
    GH_BRIDGE_VIEWER_CHECKS = 4,
    GH_BRIDGE_VIEWER_SUMMARY = 5,
    GH_BRIDGE_VIEWER_ACTIVITY = 6,
    GH_BRIDGE_VIEWER_THREADS = 7,
    GH_BRIDGE_VIEWER_REPLIES = 8,
    GH_BRIDGE_VIEWER_REVIEWERS = 9,
    GH_BRIDGE_VIEWER_LIFECYCLE_STATUS = 10,
    GH_BRIDGE_VIEWER_FILE_VIEWED = 11,
    GH_BRIDGE_VIEWER_COMMENT = 12,
    GH_BRIDGE_VIEWER_BIND_ADDRESS = 13,

    GH_BRIDGE_MODE_USER = 0,
    GH_BRIDGE_MODE_DASHBOARD = 1,
    GH_BRIDGE_MODE_SETTINGS = 2,
    GH_BRIDGE_MODE_DASHBOARD_ACTIONS = 3,
    GH_BRIDGE_MODE_VIEWER_ACTIONS = 4,
    GH_BRIDGE_MODE_VIEWER_CONVERSATION = 5,
    GH_BRIDGE_MODE_SCHEDULER = 6,
    GH_BRIDGE_MODE_INTEGRATED_FIXTURE = 7,
    GH_BRIDGE_ACTIONS_LOG_FIXTURE_FLAG = 256,
    GH_BRIDGE_DASHBOARD_DETAILS_FIXTURE_FLAG = 512,
    GH_BRIDGE_VIEWER_FRESH_READS_FIXTURE_FLAG = 1024,
    GH_BRIDGE_ACTIONS_WRITES_FIXTURE_FLAG = 16384,
    GH_BRIDGE_VIEWER_WRITES_FIXTURE_FLAG = 32768,
    GH_BRIDGE_GITHUB_API_FLAG = 65536,
    GH_BRIDGE_MAX_DASHBOARD_DETAILS_ATTEMPTS = 16,

    GH_BRIDGE_START = 1,
    GH_BRIDGE_ABORT = 2,
    GH_BRIDGE_TERMINAL = 3,
    GH_BRIDGE_ACTIONS_LOG_START = 4,
    GH_BRIDGE_ACTIONS_WRITE_START = 9,
    GH_BRIDGE_VIEWER_WRITE_START = 10,
    GH_BRIDGE_ACTIONS_LOG_OPEN = 0,
    GH_BRIDGE_ACTIONS_LOG_CLEAR = 1,
    GH_BRIDGE_ACTIONS_LOG_API = 0,
    GH_BRIDGE_ACTIONS_LOG_STORAGE = 1,
    GH_BRIDGE_ACTIONS_LOG_HTTP_FAILURE = 0,
    GH_BRIDGE_ACTIONS_LOG_HTTP_CANCELLED = 1,
    GH_BRIDGE_ACTIONS_LOG_HTTP_REJECTED_ROUTE = 2,

    GH_BRIDGE_SUCCESS = 0,
    GH_BRIDGE_CANCELLED = 1,
    GH_BRIDGE_UNAVAILABLE = 2,
    GH_BRIDGE_SIGNED_OUT = 3,
    GH_BRIDGE_TOO_LARGE = 4,
    GH_BRIDGE_PRIMARY = 5,
    GH_BRIDGE_SECONDARY = 6,
    GH_BRIDGE_DENIED = 7,
    GH_BRIDGE_INVALID_RESPONSE = 8,
    GH_BRIDGE_STALE_REFERENCE = 9,
    GH_BRIDGE_EXPIRED_REFERENCE = 10,
    GH_BRIDGE_GRAPHQL_PRIMARY = 11,
    GH_BRIDGE_SETTINGS_INVALID_REPOSITORY = 12,
    GH_BRIDGE_SETTINGS_HTTP_STATUS = 13,
    GH_BRIDGE_VIEWER_REVISION_CHANGED = 14,
    GH_BRIDGE_VIEWER_GRAPHQL_REJECTED = 15,
    GH_BRIDGE_VIEWER_HTTP_STATUS = 16,
    GH_BRIDGE_VIEWER_TRANSPORT = 17,
    GH_BRIDGE_ACTIONS_UNSUPPORTED = 18,
    GH_BRIDGE_ACTIONS_HTTP_STATUS = 19,
    GH_BRIDGE_ACTIONS_CHANGED_HEAD = 20,
    GH_BRIDGE_VIEWER_CHECKS_CHANGED_HEAD = 21,
    GH_BRIDGE_ACTIONS_LOG_ERROR = 22,
    GH_BRIDGE_DASHBOARD_DETAILS_ERROR = 23,
    GH_BRIDGE_ACTIONS_WRITE_OUTCOME = 40,
    GH_BRIDGE_VIEWER_WRITE_UNCERTAIN = 41,
    GH_BRIDGE_VIEWER_WRITE_ALREADY_SUBMITTED = 42,
    GH_BRIDGE_VIEWER_WRITE_CAPACITY = 43,
    GH_BRIDGE_VIEWER_WRITE_UNAVAILABLE_COMMENT = 44,
    GH_BRIDGE_VIEWER_WRITE_STALE_COMMENT = 45,
    GH_BRIDGE_VIEWER_WRITE_EMPTY_COMMENT = 46,
    GH_BRIDGE_VIEWER_WRITE_STALE_LIFECYCLE = 47,
    GH_BRIDGE_VIEWER_WRITE_UNAVAILABLE_LIFECYCLE = 48,
    GH_BRIDGE_VIEWER_REVIEW_REJECTED = 49,

    GH_BRIDGE_HTTP_FAILURE = 0,
    GH_BRIDGE_HTTP_OVERFLOW = 1,
    GH_BRIDGE_NO_VALIDATOR = 0,
    GH_BRIDGE_ETAG = 1,
    GH_BRIDGE_MODIFIED = 2,
    GH_BRIDGE_GRAPHQL_POST = 3,
    GH_BRIDGE_VIEWER_FILE_COMMENT_POST = 4
};

typedef struct { uint64_t high, low; } GHBridgeID;
typedef struct { GHBridgeID runtime, account, lease; } GHBridgeScope;
typedef struct {
    const uint8_t *bytes;
    uint32_t count;
} GHBridgeBytes;

typedef struct {
    GHBridgeScope scope;
    uint64_t token;
    uint64_t instant_ms;
    uint64_t unix_ms;
    uint32_t tag;
    uint32_t code;
    GHBridgeBytes headers;
    GHBridgeBytes body;
} GHBridgeCommand;

typedef struct {
    GHBridgeScope scope;
    uint64_t token;
    uint64_t value;
    uint32_t tag;
    uint32_t code;
    uint32_t count;
} GHBridgeEvent;

typedef struct {
    uint64_t entered;
    uint64_t attempts;
    uint64_t terminal;
    uint64_t wake_ms;
} GHBridgeState;

typedef struct GHBridge GHBridge;

// Exclusive calls on one serial owner. Input and output pointers must be valid
// for their declared lengths for the call. Rust retains no caller memory.
// Command and event tokens are separate namespaces. START payload is the
// Rust-planned target followed by the validator value (GET) or the exact
// request body (GraphQL POST). 'value' is target length. INSTALL's token is
// the launch mode and flags. INSTALL's code is the loopback port, or zero
// with GH_BRIDGE_GITHUB_API_FLAG and the full integrated capability set.
// Dashboard command and snapshot framing is in README.md.
// TERMINAL 'value' is the Unix-millisecond throttle deadline when applicable.
// A SMALL read leaves the head event available and reports the required count.
// OK from SUBMIT reserves exactly one terminal event. Fatal status poisons the
// runtime. The host then settles its accepted callbacks and destroys the handle.
// The host destroys each successful creation once, never with a call in flight.
GHBridge *gh_bridge_create(uint32_t version, uint32_t command_size, uint32_t event_size, GHBridgeID runtime);
uint32_t gh_bridge_apply(GHBridge *, const GHBridgeCommand *);
uint32_t gh_bridge_next(GHBridge *, GHBridgeEvent *, uint8_t *, uint32_t);
uint32_t gh_bridge_state(GHBridge *, GHBridgeState *);
void gh_bridge_destroy(GHBridge *);

enum {
    GH_SETTINGS_DATE = 1,
    GH_SETTINGS_URL = 2,
    GH_SETTINGS_REPOSITORY_ORDER = 3,
    GH_SETTINGS_DISPLAY_ORDER = 4,
    GH_SETTINGS_NAME_KEY = 5,
    GH_SETTINGS_JOB_EQUALITY = 6,
    GH_SETTINGS_DAY_START = 7,
    GH_DASHBOARD_URL_PARTS = 8,
    GH_SCHEDULER_CANONICAL_NAME = 9
};

typedef struct {
    int64_t value;
    uint32_t nanos;
    uint32_t count;
} GHSettingsPlatformResult;

// Settings callbacks run synchronously inside apply, on the same serial owner.
// They must not call the bridge again. Rust retains no context or function.
// Return 0 for a result, 1 for an invalid date or URL, 2 for a callback error.
// Strings are borrowed UTF-8. DAY_START takes a 12-byte big-endian timestamp.
// Time results use epoch seconds and nanoseconds. Comparisons use -1/0/1.
// Text results copy count bytes into the provided output capacity.
typedef uint32_t (*GHSettingsConversion)(
    void *context, uint64_t operation, uint32_t tag, GHBridgeBytes first, GHBridgeBytes second,
    uint8_t *output, uint32_t capacity, GHSettingsPlatformResult *);

uint32_t gh_bridge_apply_with_settings(GHBridge *, const GHBridgeCommand *, GHSettingsConversion, void *context);

enum {
    GH_OAUTH_FIXTURE_VERSION = 1,
    GH_OAUTH_BUFFER_SIZE = 32 * 1024,
    GH_OAUTH_ADVANCE = 1,
    GH_OAUTH_COMPLETE = 2,
    GH_OAUTH_TAKE_SESSION = 3,
    GH_OAUTH_HTTP = 1,
    GH_OAUTH_WAIT = 2,
    GH_OAUTH_PROMPT = 3,
    GH_OAUTH_PROGRESS = 4,
    GH_OAUTH_READY = 5,
    GH_OAUTH_SESSION = 6,
    GH_OAUTH_FAILURE = 7,
    GH_OAUTH_INACTIVE = 8,
    GH_OAUTH_EXPIRED = 1,
    GH_OAUTH_ACCESS_DENIED = 2,
    GH_OAUTH_INVALID_RESPONSE = 3,
    GH_OAUTH_REJECTED = 4,
    GH_OAUTH_TRANSPORT_FAILURE = 5
};

typedef struct GHOAuthFixture GHOAuthFixture;
typedef struct {
    uint64_t ticket;
    uint64_t milliseconds;
    uint64_t refresh_expiry;
    uint32_t tag;
    uint32_t code;
    uint32_t first, second, third, fourth, fifth;
} GHOAuthEvent;

// Serial, process-local fixture ABI. Reserve a GH_OAUTH_BUFFER_SIZE private
// buffer before advancing. Strings are concatenated UTF-8 of the reported
// lengths. HTTP fields are method, target, form, authorization. PROMPT fields
// are user code and URL. SESSION fields are access token, type, scopes joined
// by spaces, login and refresh token. Milliseconds are monotonic: for WAIT
// they are a wake time; for SESSION they are the access expiration (refresh
// uses refresh_expiry). UINT64_MAX denotes no expiration. Destroy the
// handle on retirement and discard any completion carrying an old handle ID.
GHOAuthFixture *gh_oauth_fixture_create(uint32_t version, uint32_t event_size);
// Copies a public GitHub client identifier and space-separated scope names.
GHOAuthFixture *gh_oauth_create_configured(uint32_t version, uint32_t event_size,
                                         GHBridgeBytes client_id, GHBridgeBytes scopes);
uint32_t gh_oauth_fixture_step(
    GHOAuthFixture *, uint32_t command, uint64_t ticket, uint64_t now_ms, uint32_t status,
    GHBridgeBytes body, GHOAuthEvent *, uint8_t *, uint32_t capacity
);
void gh_oauth_fixture_destroy(GHOAuthFixture *);

#endif
