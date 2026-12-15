// Use the SDK's rusage structure layout. Keep the ctypes interface fixed-width.
#include <errno.h>
#include <libproc.h>
#include <mach/mach_time.h>
#include <stdint.h>
#include <string.h>
#include <sys/resource.h>
#include <time.h>

struct measurement {
    uint64_t start_ticks;
    uint64_t start_ns;
    uint64_t begin_ns;
    uint64_t end_ns;
    uint64_t footprint_bytes;
    uint64_t user_cpu_ns;
    uint64_t system_cpu_ns;
    uint64_t package_idle_wakeups;
    uint64_t interrupt_wakeups;
};

static uint64_t ticks_to_ns(uint64_t ticks, mach_timebase_info_data_t timebase) {
    return (uint64_t)((__uint128_t)ticks * timebase.numer / timebase.denom);
}

// A path check bracketed by kernel start identities detects PID reuse during lookup.
// A nonzero expected_start further checks the same incarnation across calls.
// The symbol distinguishes collectors that return CPU nanoseconds from legacy builds.
int measure_process_ns(int pid, const char *path, uint64_t expected_start, struct measurement *out) {
    struct rusage_info_v0 before, after;
    char observed_path[PROC_PIDPATHINFO_MAXSIZE];
    mach_timebase_info_data_t timebase;

    if (proc_pid_rusage(pid, RUSAGE_INFO_V0, (rusage_info_t *)&before) != 0) return errno;
    if (!before.ri_proc_start_abstime || before.ri_proc_exit_abstime) return ESRCH;
    if (expected_start && expected_start != before.ri_proc_start_abstime) return ESTALE;
    if (proc_pidpath(pid, observed_path, sizeof(observed_path)) <= 0) return errno;
    if (strcmp(path, observed_path) != 0) return EXDEV;

    uint64_t begin = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    if (proc_pid_rusage(pid, RUSAGE_INFO_V0, (rusage_info_t *)&after) != 0) return errno;
    uint64_t end = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    if (before.ri_proc_start_abstime != after.ri_proc_start_abstime) return ESTALE;
    if (after.ri_proc_exit_abstime) return ESRCH;
    if (mach_timebase_info(&timebase) != KERN_SUCCESS || !timebase.denom) return EIO;

    *out = (struct measurement){
        .start_ticks = after.ri_proc_start_abstime,
        .start_ns = ticks_to_ns(after.ri_proc_start_abstime, timebase),
        .begin_ns = begin,
        .end_ns = end,
        .footprint_bytes = after.ri_phys_footprint,
        .user_cpu_ns = ticks_to_ns(after.ri_user_time, timebase),
        .system_cpu_ns = ticks_to_ns(after.ri_system_time, timebase),
        .package_idle_wakeups = after.ri_pkg_idle_wkups,
        .interrupt_wakeups = after.ri_interrupt_wkups,
    };
    return 0;
}
