#ifndef GH_FRONTEND_BACKEND_V1_H
#define GH_FRONTEND_BACKEND_V1_H

#include <stddef.h>
#include <stdint.h>

typedef uint64_t gh_frontend_backend_host;
typedef uint64_t gh_frontend_backend_scope;
typedef uint64_t gh_frontend_backend_request;

enum gh_frontend_backend_status {
    GH_FRONTEND_BACKEND_ACCEPTED = 0,
    GH_FRONTEND_BACKEND_INVALID_ARGUMENT = 1,
    GH_FRONTEND_BACKEND_UNAVAILABLE = 2,
    GH_FRONTEND_BACKEND_WRONG_THREAD = 3
};

enum gh_frontend_backend_event {
    GH_FRONTEND_BACKEND_DEVICE_PROMPT = 1,
    GH_FRONTEND_BACKEND_SUCCESS = 2,
    GH_FRONTEND_BACKEND_FAILURE = 3
};

typedef void (*gh_frontend_backend_callback)(
    void *context, gh_frontend_backend_request request, uint32_t event,
    const uint8_t *bytes, size_t count
);

/* All calls and callbacks run on the macOS main thread. The app supplies the
 * host handle. Pass input buffers valid for the duration of a call and copy
 * output bytes during the callback. Scope 0 represents the host itself.
 * Request IDs are strictly increasing per host. On ACCEPTED, there is one
 * deferred terminal callback, even after shutdown. Keep context valid until
 * that callback returns. Rejected calls do not transfer callback ownership.
 * The callback must return normally. Unwinding across the ABI is unsupported.
 */
int32_t gh_frontend_backend_v1_open(
    gh_frontend_backend_host host, const uint8_t *bytes, size_t count, gh_frontend_backend_scope *scope
);
int32_t gh_frontend_backend_v1_submit(
    gh_frontend_backend_host host, gh_frontend_backend_scope scope, gh_frontend_backend_request request,
    const uint8_t *bytes, size_t count, void *context, gh_frontend_backend_callback callback
);
int32_t gh_frontend_backend_v1_cancel(gh_frontend_backend_host host, gh_frontend_backend_request request);
int32_t gh_frontend_backend_v1_close(gh_frontend_backend_host host, gh_frontend_backend_scope scope);
int32_t gh_frontend_backend_v1_shutdown(gh_frontend_backend_host host);

#endif
