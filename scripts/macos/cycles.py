"""The window-cycle sampler for lifetime.py's cycles case: descriptor, thread and child counts
of the runner after each close, until they settle or the cleanup bound ends, and one sample of
its GPU region counts."""
import re
import subprocess
import time

# The design book's cleanup bound: a closed window's resources are back within 6 s.
CLEANUP = 6.0
COUNTS = ("fds", "threads", "children", "zombies")
REGIONS = {"iosurface_regions": "IOSurface", "ioaccelerator_regions": "IOAccelerator (graphics)"}
# macOS frees and caches small IOSurfaces lazily, so after a close the region counts wander a
# few above the warm-up peak and come back on their own. A leak grows with every close
# instead: the lowest of the last WINDOW samples stays above the peak by more than REGION_SLACK.
WINDOW, REGION_SLACK = 10, 3


def probe(deadline, *command):
    """The command's output lines, or None if it fails or outlives the deadline."""
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        return None
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=remaining)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return result.stdout.splitlines() if result.returncode == 0 else None


def resources(pid, pending, deadline):
    """Sample only the counts that have not settled; a failed probe yields None."""
    if "fds" in pending:
        rows = probe(deadline, "lsof", "-n", "-P", "-p", str(pid), "-Ff")
        yield "fds", None if rows is None else {int(row[1:]) for row in rows if re.fullmatch(r"f[0-9]+", row)}
    if "threads" in pending:
        rows = probe(deadline, "ps", "-M", "-p", str(pid))
        yield "threads", len(rows) - 1 if rows and len(rows) > 1 else None
    if pending & {"children", "zombies"}:
        rows = probe(deadline, "ps", "-A", "-o", "ppid=,stat=")
        children = None if not rows else [stat for ppid, stat in map(str.split, rows) if int(ppid) == pid]
        if "children" in pending:
            yield "children", None if children is None else len(children)
        if "zombies" in pending:
            yield "zombies", None if children is None else sum(stat.startswith("Z") for stat in children)


def regions(pid, deadline):
    """The GPU region counts from one `vmmap -summary`, or None if it fails."""
    rows = probe(deadline, "vmmap", "-summary", str(pid))
    if not rows:
        return None
    # A type with no regions has no row.
    return {key: next((int(row.split()[-1]) for row in rows if re.match(rf"{re.escape(name)}\s+\d", row)), 0)
            for key, name in REGIONS.items()}


def grown(peak, history):
    """The lowest of each region's last WINDOW samples, where it exceeds the peak by more than REGION_SLACK."""
    lows = {key: min(values[-WINDOW:]) for key, values in history.items() if len(values) >= WINDOW}
    return {key: low for key, low in lows.items() if low > peak[key] + REGION_SLACK}


def settled(pid, baseline, closed):
    """Freeze each count after two valid samples agree, or both meet its baseline."""
    deadline = closed + CLEANUP
    pending = set(COUNTS)
    previous, sample, fds = {}, {}, None
    while pending and time.monotonic() < deadline:
        for key, value in resources(pid, pending, deadline):
            if value is None or time.monotonic() > deadline:
                previous.pop(key, None)
                continue
            if key == "fds":
                fds, value = value, len(value)
            sample[key] = value
            prior = previous.get(key)
            if prior is not None and (value == prior if baseline is None else max(prior, value) <= baseline[key]):
                pending.remove(key)
            previous[key] = value
        if pending:
            time.sleep(max(0, min(0.25, deadline - time.monotonic())))
    return sample, pending, fds
