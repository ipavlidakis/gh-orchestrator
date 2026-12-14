# Signed native backend probe

The probe exercises the app's window and model entry points in both modes. Use it with the loopback fixture in [the native benchmark workflow](../../script/benchmark-native.md). The normal installer uses the same production source base and its normal build flags.

Generate the workspace and insert `BackendNativeProbe` as a Boolean true in the generated app Info.plist before building. Build the app and bundled helper together with `SWIFT_ACTIVE_COMPILATION_CONDITIONS='$(inherited) BACKEND_NATIVE_PROBE'`. Use hardened Developer ID signing for both. The launcher checks the signed marker before starting the executable and creates a fresh private `CFFIXED_USER_HOME` and event file for each arm.

The probe requires an explicit `GH_ORCHESTRATOR_BACKEND` (`in-process` or `xpc`), a loopback `GH_BACKEND_FIXTURE_URL` and the launcher's absolute `GH_BACKEND_FIXTURE_EVENTS`. GitHub requests require the synthetic credential and are forwarded only to the fixture with redirects disabled. The helper obtains the loopback endpoint from the sealed private session on the verified Mach connection. The app builds the fixture settings and credentials before constructing the controller. Notification requests use the production 15-second minimum interval and update checks are disabled.

The app automatically starts `startup` and emits `useful` when the visible dashboard can lay out its 100 rows. Then send one line at a time through the launcher and wait for the corresponding `complete`:

- `dashboard`, `refresh`, `actionsExpanded`, `actionsReexpanded`, and `dashboardCommentsExpanded` exercise the visible dashboard.
- `conversation`, `checks`, `firstPatch`, and `conversationRefresh` exercise the viewer in order. The first useful Conversation and patch markers require visible DOM content. The patch workload completes after all 101 files and patches load.
- `disconnect` checks that the helper PID, incarnation and applied revisions survive a physical reconnect. For `recover`, the harness first verifies and terminates the task-owned helper. The app waits for the dashboard to apply from a new verified incarnation. Use `status` to capture a peer identity before the external lifecycle event.
- `windowBegin <name>` and `windowEnd <name>` mark passive measurement boundaries. They neither issue GitHub requests themselves nor drive a poll. A synthetic notification delivered by the app produces a `notification` event.
- `quit` closes the probe's viewers and disconnects its helper channel before application termination.

Each JSON line carries the backend mode, app PID and Darwin uptime nanoseconds. The `peer` event identifies the signing-verified service PID, incarnation and physical connection ID. IPC counts the serialized Foundation `Data` arguments, including the sealed envelope, plus private UTF-8 argument bytes and the one-byte install acknowledgement. Selector metadata, NSCoding and Mach framing are outside that count. Record HTTP and quota from the loopback server and treat fresh-process startup separately from a warm refresh in the same process.
