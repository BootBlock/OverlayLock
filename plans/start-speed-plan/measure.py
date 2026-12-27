"""Times real starts of probe builds on a private desktop, so no overlay reaches the user's screen.

Build first:  cargo build --release --features startup-probes
Then:         python measure.py ROUNDS LABEL=EXE LABEL=EXE [-- lock options]

Each round starts every build once, in random order. The first label is the baseline: the script
prints the median of each mark, and the median paired difference with a 95 % bootstrap interval.
Give the baseline twice (a=X b=X c=Y) to see the noise. Stage 01 replaces this script with
`cargo xtask start-time`.

    python measure.py --run COMMAND...   runs one command on the private desktop and prints its output
"""
import ctypes as C, ctypes.wintypes as W, os, random, statistics, subprocess, sys, tempfile, time

k = C.WinDLL("kernel32", use_last_error=True)
u = C.WinDLL("user32", use_last_error=True)


class StartupInfo(C.Structure):
    _fields_ = [("cb", W.DWORD), ("r", W.LPWSTR), ("desktop", W.LPWSTR), ("title", W.LPWSTR)]
    _fields_ += [(n, W.DWORD) for n in "x y xs ys xc yc fill flags".split()]
    _fields_ += [("show", W.WORD), ("cb2", W.WORD), ("r2", C.c_void_p)]
    _fields_ += [("stdin", W.HANDLE), ("stdout", W.HANDLE), ("stderr", W.HANDLE)]


class ProcessInfo(C.Structure):
    _fields_ = [("process", W.HANDLE), ("thread", W.HANDLE), ("pid", W.DWORD), ("tid", W.DWORD)]


class Security(C.Structure):
    _fields_ = [("size", W.DWORD), ("descriptor", C.c_void_p), ("inherit", W.BOOL)]


u.CreateDesktopW.restype = k.CreateFileW.restype = W.HANDLE
u.CreateDesktopW.argtypes = [W.LPCWSTR, C.c_void_p, C.c_void_p, W.DWORD, W.DWORD, C.c_void_p]
k.CreateFileW.argtypes = [W.LPCWSTR, W.DWORD, W.DWORD, C.c_void_p, W.DWORD, W.DWORD, W.HANDLE]
k.WaitForSingleObject.argtypes = [W.HANDLE, W.DWORD]
k.TerminateProcess.argtypes = [W.HANDLE, W.UINT]
k.GetExitCodeProcess.argtypes = [W.HANDLE, C.POINTER(W.DWORD)]
k.CloseHandle.argtypes = [W.HANDLE]

DESKTOP = f"OverlayLockTiming{os.getpid()}"
if not u.CreateDesktopW(DESKTOP, None, None, 0, 0x10000000, None):  # GENERIC_ALL
    raise C.WinError(C.get_last_error())
OUTPUT = os.path.join(tempfile.gettempdir(), f"{DESKTOP}.txt")


def spawn(command):
    security = Security(C.sizeof(Security), None, True)
    out = k.CreateFileW(OUTPUT, 0x40000000, 3, C.byref(security), 2, 0, None)
    info, process = StartupInfo(), ProcessInfo()
    info.cb, info.desktop, info.flags = C.sizeof(info), DESKTOP, 0x100  # STARTF_USESTDHANDLES
    info.stdout = info.stderr = out
    line = C.create_unicode_buffer(subprocess.list2cmdline(command))
    ok = k.CreateProcessW(None, line, None, None, True, 0, None, None, C.byref(info), C.byref(process))
    error = C.get_last_error()
    k.CloseHandle(out)
    if not ok:
        raise C.WinError(error)
    k.CloseHandle(process.thread)
    return process.process


def output():
    with open(OUTPUT, encoding="utf-8", errors="replace") as file:
        return file.read()


def start(exe, options):
    """Starts one lock, waits for its `startup` line, ends it, and returns its marks."""
    process = spawn([exe, "-p", "go", "--timeout", "20s", *options])
    try:
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            ended = k.WaitForSingleObject(process, 2) == 0
            text = output()
            if text.startswith("startup ") and text.endswith("\n"):
                pairs = (pair.split("=") for pair in text.split()[1:])
                return [(name, float(value)) for name, value in pairs]
            if ended:
                break
        raise SystemExit(f"{exe}: no `startup` line (is it a probe build?): {output()!r}")
    finally:
        k.TerminateProcess(process, 9)
        k.WaitForSingleObject(process, 5000)
        k.CloseHandle(process)


def last(marks, name):
    return next((at for mark, at in reversed(marks) if mark == name), None)


def main(arguments):
    if arguments[:1] == ["--run"]:
        process = spawn(arguments[1:])
        k.WaitForSingleObject(process, 0xFFFFFFFF)
        code = W.DWORD()
        k.GetExitCodeProcess(process, C.byref(code))
        k.CloseHandle(process)
        print(output())
        return code.value
    options = []
    if "--" in arguments:
        at = arguments.index("--")
        arguments, options = arguments[:at], arguments[at + 1:]
    rounds = int(arguments[0])
    builds = [argument.split("=", 1) for argument in arguments[1:]]
    results = {label: [] for label, _ in builds}
    for number in range(rounds + 2):  # the first two rounds only warm the caches
        for label, exe in random.sample(builds, len(builds)):
            marks = start(os.path.abspath(exe), options)
            if number >= 2:
                results[label].append(marks)
    base = builds[0][0]
    for label, runs in results.items():
        print(f"{label} ({rounds} starts), median ms since the process was created, last of each mark")
        for name in dict.fromkeys(mark for mark, _ in runs[0]):
            pairs = [(last(a, name), last(b, name)) for a, b in zip(runs, results[base])]
            values = sorted(a for a, _ in pairs if a is not None)
            text = f"  {name:11}{statistics.median(values):8.2f}  p90 {values[int(0.9 * len(values))]:8.2f}"
            deltas = [a - b for a, b in pairs if a is not None and b is not None]
            if label != base and deltas:
                medians = sorted(
                    statistics.median(random.choices(deltas, k=len(deltas))) for _ in range(4000)
                )
                text += f"  {statistics.median(deltas):+8.2f} [{medians[100]:+.2f}, {medians[3899]:+.2f}]"
            print(text)
    return 0


try:
    code = main(sys.argv[1:])
finally:
    if os.path.exists(OUTPUT):
        os.remove(OUTPUT)
sys.exit(code)
