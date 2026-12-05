"""只读采样 Windows 进程的逻辑 I/O 和 CPU，不附加调试器或改变窗口。"""

import argparse
import ctypes
from ctypes import wintypes
from datetime import datetime, timezone
import json
import math
from pathlib import Path
import statistics
import sys
import time


class IoCounters(ctypes.Structure):
    """对应 Win32 IO_COUNTERS，所有计数器都是累计的 64 位无符号整数。"""

    _fields_ = [(name, ctypes.c_ulonglong) for name in (
        "read_operations", "write_operations", "other_operations",
        "read_bytes", "write_bytes", "other_bytes",
    )]


def positive_seconds(value):
    """拒绝无限或非正采样时间，保证采样有明确结束条件。"""
    number = float(value)
    if not math.isfinite(number) or number <= 0:
        raise argparse.ArgumentTypeError("采样时间必须为有限正数")
    return number


def percentile95(values):
    """使用实际样本的最近秩统计，单次采样也保留其真实值。"""
    return sorted(values)[math.ceil(len(values) * 0.95) - 1]


def measure(pid, seconds, interval):
    """只持有查询权限句柄，以单调时钟计算差值和整机归一化 CPU。"""
    if sys.platform != "win32":
        raise RuntimeError("本探针仅支持 Windows 原生进程计数器")
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.CloseHandle.restype = wintypes.BOOL
    kernel.GetProcessIoCounters.argtypes = [wintypes.HANDLE, ctypes.POINTER(IoCounters)]
    kernel.GetProcessIoCounters.restype = wintypes.BOOL
    kernel.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.POINTER(wintypes.FILETIME)] * 4
    kernel.GetProcessTimes.restype = wintypes.BOOL
    kernel.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
    kernel.GetExitCodeProcess.restype = wintypes.BOOL
    kernel.GetActiveProcessorCount.argtypes = [wintypes.WORD]
    kernel.GetActiveProcessorCount.restype = wintypes.DWORD
    logical_processors = kernel.GetActiveProcessorCount(0xFFFF)
    if logical_processors == 0:
        raise ctypes.WinError(ctypes.get_last_error())
    # PROCESS_QUERY_LIMITED_INFORMATION 足以读取计数器，不申请终止或写入权限。
    handle = kernel.OpenProcess(0x1000, False, pid)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())

    def read():
        """读取同一进程实例；进程退出或 API 失败时明确报错。"""
        counters = IoCounters()
        exit_code = wintypes.DWORD()
        if not kernel.GetExitCodeProcess(handle, ctypes.byref(exit_code)):
            raise ctypes.WinError(ctypes.get_last_error())
        if exit_code.value != 259:
            raise RuntimeError(f"采样进程已退出，退出码 {exit_code.value}")
        created, exited, system, user = (wintypes.FILETIME() for _ in range(4))
        if not kernel.GetProcessIoCounters(handle, ctypes.byref(counters)):
            raise ctypes.WinError(ctypes.get_last_error())
        if not kernel.GetProcessTimes(handle, *map(ctypes.byref, (created, exited, system, user))):
            raise ctypes.WinError(ctypes.get_last_error())
        cpu = ((system.dwHighDateTime << 32) | system.dwLowDateTime) + (
            (user.dwHighDateTime << 32) | user.dwLowDateTime
        )
        return time.perf_counter(), counters, cpu

    try:
        started_at = datetime.now(timezone.utc).isoformat()
        first = previous = read()
        samples = []
        deadline = first[0] + seconds
        while previous[0] < deadline:
            time.sleep(min(interval, max(0, deadline - previous[0])))
            current = read()
            elapsed = current[0] - previous[0]
            cpu_seconds = (current[2] - previous[2]) / 10_000_000
            sample = {
                "elapsed_seconds": elapsed,
                "read_bytes_per_second": (current[1].read_bytes - previous[1].read_bytes) / elapsed,
                "read_operations_per_second": (current[1].read_operations - previous[1].read_operations) / elapsed,
                "write_bytes_per_second": (current[1].write_bytes - previous[1].write_bytes) / elapsed,
                "cpu_percent_machine": cpu_seconds / elapsed / logical_processors * 100,
                "cpu_percent_one_core": cpu_seconds / elapsed * 100,
            }
            samples.append(sample)
            previous = current
        elapsed = previous[0] - first[0]
        return {
            "pid": pid,
            "started_at_utc": started_at,
            "duration_seconds": elapsed,
            "logical_processors": logical_processors,
            "sample_count": len(samples),
            "average": {
                "read_bytes_per_second": (previous[1].read_bytes - first[1].read_bytes) / elapsed,
                "read_operations_per_second": (previous[1].read_operations - first[1].read_operations) / elapsed,
                "write_bytes_per_second": (previous[1].write_bytes - first[1].write_bytes) / elapsed,
                "cpu_percent_machine": (previous[2] - first[2]) / 10_000_000 / elapsed / logical_processors * 100,
            },
            "median": {key: statistics.median(sample[key] for sample in samples)
                       for key in samples[0] if key != "elapsed_seconds"},
            "p95": {key: percentile95([sample[key] for sample in samples])
                    for key in samples[0] if key != "elapsed_seconds"},
            "samples": samples,
        }
    finally:
        kernel.CloseHandle(handle)


def main():
    """输出可复核的 JSON；需要保存时使用显式指定的本地结果文件。"""
    # Windows 管道默认可能使用本地代码页，统一为 UTF-8 以保留中文诊断。
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("--seconds", type=positive_seconds, default=30)
    parser.add_argument("--interval", type=positive_seconds, default=1)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.pid <= 0:
        parser.error("pid 必须为正数")
    result = measure(args.pid, args.seconds, args.interval)
    serialized = json.dumps(result, ensure_ascii=False, indent=2)
    if args.output:
        args.output.write_text(serialized + "\n", encoding="utf-8")
    print(json.dumps({key: value for key, value in result.items() if key != "samples"},
                     ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
