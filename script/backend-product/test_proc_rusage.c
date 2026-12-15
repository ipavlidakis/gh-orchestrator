// Compare the native collector with independent, same-process CPU accounting.
#include "proc_rusage.c"

#include <assert.h>
#include <inttypes.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>

static uint64_t timeval_ns(struct timeval time) {
    return (uint64_t)time.tv_sec * 1000000000 + (uint64_t)time.tv_usec * 1000;
}

static struct measurement sample(const char *path, uint64_t expected_start, struct rusage_info_v0 *after) {
    struct rusage_info_v0 before;
    struct measurement result;
    int pid = getpid();
    assert(proc_pid_rusage(pid, RUSAGE_INFO_V0, (rusage_info_t *)&before) == 0);
    assert(measure_process_ns(pid, path, expected_start, &result) == 0);
    assert(proc_pid_rusage(pid, RUSAGE_INFO_V0, (rusage_info_t *)after) == 0);

    assert(result.start_ticks == before.ri_proc_start_abstime);
    assert(result.start_ticks == after->ri_proc_start_abstime);
    assert(result.start_ns <= result.begin_ns && result.begin_ns <= result.end_ns);
    assert(result.footprint_bytes > 0);
    assert(result.footprint_bytes == before.ri_phys_footprint || result.footprint_bytes == after->ri_phys_footprint);
    assert(before.ri_pkg_idle_wkups <= result.package_idle_wakeups
           && result.package_idle_wakeups <= after->ri_pkg_idle_wkups);
    assert(before.ri_interrupt_wkups <= result.interrupt_wakeups
           && result.interrupt_wakeups <= after->ri_interrupt_wkups);
    return result;
}

static void check_delta(const char *name, uint64_t reference, uint64_t measured, uint64_t raw) {
    printf("%s CPU delta: getrusage=%" PRIu64 " ns, collector=%" PRIu64 " ns, kernel=%" PRIu64 " ticks\n",
           name, reference, measured, raw);
    uint64_t difference = reference > measured ? reference - measured : measured - reference;
    assert(reference >= 20000000);
    assert(difference <= 2000000);
}

int main(void) {
    assert(ticks_to_ns(11, (mach_timebase_info_data_t){1, 1}) == 11);
    assert(ticks_to_ns(4, (mach_timebase_info_data_t){125, 3}) == 166);
    assert(ticks_to_ns(UINT64_MAX, (mach_timebase_info_data_t){125, 125}) == UINT64_MAX);

    char path[PROC_PIDPATHINFO_MAXSIZE];
    assert(proc_pidpath(getpid(), path, sizeof(path)) > 0);
    mach_timebase_info_data_t timebase;
    assert(mach_timebase_info(&timebase) == KERN_SUCCESS);
    printf("Mach timebase: %u/%u ns per tick\n", timebase.numer, timebase.denom);

    int pipe_fds[2];
    assert(pipe(pipe_fds) == 0);
    struct stat status;
    assert(fstat(pipe_fds[0], &status) == 0);
    struct rusage before, after;
    struct rusage_info_v0 raw_before, raw_after;
    assert(getrusage(RUSAGE_SELF, &before) == 0);
    struct measurement first = sample(path, 0, &raw_before);

    uint64_t deadline = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) + 250000000;
    volatile uint64_t value = 1;
    do {
        for (int i = 0; i < 1024; ++i) value = value * 3 + 1;
    } while (clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) < deadline);

    deadline = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) + 250000000;
    do {
        for (int i = 0; i < 1024; ++i) assert(fstat(pipe_fds[0], &status) == 0);
    } while (clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) < deadline);

    struct measurement last = sample(path, first.start_ticks, &raw_after);
    assert(getrusage(RUSAGE_SELF, &after) == 0);
    assert(last.start_ns == first.start_ns);
    assert(measure_process_ns(getpid(), path, first.start_ticks + 1, &last) == ESTALE);
    assert(measure_process_ns(getpid(), "/bin/echo", first.start_ticks, &last) == EXDEV);

    check_delta("user", timeval_ns(after.ru_utime) - timeval_ns(before.ru_utime),
                last.user_cpu_ns - first.user_cpu_ns, raw_after.ri_user_time - raw_before.ri_user_time);
    check_delta("system", timeval_ns(after.ru_stime) - timeval_ns(before.ru_stime),
                last.system_cpu_ns - first.system_cpu_ns, raw_after.ri_system_time - raw_before.ri_system_time);
    close(pipe_fds[0]);
    close(pipe_fds[1]);
}
