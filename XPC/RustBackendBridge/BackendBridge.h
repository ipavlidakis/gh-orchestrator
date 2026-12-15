#ifndef GH_RUST_BACKEND_BRIDGE_H
#define GH_RUST_BACKEND_BRIDGE_H

#include <stdint.h>

enum {
    GH_BRIDGE_VERSION = 1,
    GH_BRIDGE_MAX_BODY = 256 * 1024,
    GH_BRIDGE_MAX_HEADERS = 32 * 1024,
    GH_BRIDGE_MAX_PENDING = 16,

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

    GH_BRIDGE_START = 1,
    GH_BRIDGE_ABORT = 2,
    GH_BRIDGE_TERMINAL = 3,

    GH_BRIDGE_SUCCESS = 0,
    GH_BRIDGE_CANCELLED = 1,
    GH_BRIDGE_UNAVAILABLE = 2,
    GH_BRIDGE_SIGNED_OUT = 3,
    GH_BRIDGE_TOO_LARGE = 4,
    GH_BRIDGE_PRIMARY = 5,
    GH_BRIDGE_SECONDARY = 6,
    GH_BRIDGE_DENIED = 7,

    GH_BRIDGE_HTTP_FAILURE = 0,
    GH_BRIDGE_HTTP_OVERFLOW = 1,
    GH_BRIDGE_ETAG = 1,
    GH_BRIDGE_MODIFIED = 2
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
// Rust-planned target followed by the validator value. 'value' is target length.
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

#endif
