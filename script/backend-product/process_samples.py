"""Sample only the launched app PID and probe-reported bundled service PIDs."""

import ctypes
from dataclasses import dataclass
import errno
import os
import time


CPU_COUNTERS = ("userCpuTimeNs", "systemCpuTimeNs")
WAKEUP_COUNTERS = ("packageIdleWakeups", "interruptWakeups")
COUNTERS = (*CPU_COUNTERS, *WAKEUP_COUNTERS)
CPU_TIME_UNIT = "nanoseconds"
FIELDS = ("startTicks", "startUptimeNs", "sampleBeginNs", "sampleEndNs", "physicalFootprintBytes", *COUNTERS)
CLOCK = "CLOCK_UPTIME_RAW"


def uptime_ns():
    return time.clock_gettime_ns(time.CLOCK_UPTIME_RAW)


class Measurement(ctypes.Structure):
    _fields_ = [(name, ctypes.c_uint64) for name in FIELDS]


class Collector:
    def __init__(self, library):
        self.library = ctypes.CDLL(str(library.resolve(strict=True)))
        try:
            self.measure = self.library.measure_process_ns
        except AttributeError as error:
            raise ValueError(f"collector lacks measure_process_ns: rebuild {library} from proc_rusage.c") from error
        self.measure.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_uint64, ctypes.POINTER(Measurement)]
        self.measure.restype = ctypes.c_int

    def read(self, pid, path, start_ticks=0):
        if type(pid) is not int or not 1 <= pid <= 2**31 - 1:
            raise ValueError(f"invalid process PID {pid!r}")
        value = Measurement()
        error = self.measure(pid, os.fsencode(path), start_ticks, ctypes.byref(value))
        row = {"pid": pid, "executable": str(path)}
        if error:
            return dict(row, status={errno.ESRCH: "missing", errno.ENOENT: "missing", errno.ESTALE: "pid-reused",
                                     errno.EXDEV: "executable-mismatch"}.get(error, "read-error"), errno=error)
        return dict(row, status="ok", **{name: getattr(value, name) for name in FIELDS})


@dataclass
class Target:
    pid: int
    path: object
    launch_ns: int
    incarnation: str = ""
    start_ticks: int = 0

    def sample(self, collector):
        row = collector.read(self.pid, self.path, self.start_ticks)
        row["incarnation"] = self.incarnation
        if row["status"] == "ok":
            if row["startUptimeNs"] < self.launch_ns:
                row["status"] = "predates-launch"
            elif row["startUptimeNs"] > row["sampleBeginNs"]:
                row["status"] = "invalid-clock"
            else:
                self.start_ticks = row["startTicks"]
        return row
