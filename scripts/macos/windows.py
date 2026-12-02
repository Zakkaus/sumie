#!/usr/bin/env python3
"""Close and Quit checks with two windows in one terminal runner, run by check-gate.py.

usage: windows.py CASE BINARY [EVIDENCE_DIR]

Each case starts a fresh runner like lifetime.py, whose shell ignores SIGHUP and runs a long
sleep, and opens the second window with the runner's `new-window` (Cmd+N in the newest window).
Exit 0 on a pass, 1 on a violation, 2 if it cannot check.
  cycles-kept   The same with the first window open throughout: Cmd+N in it opens each cycle's
                window, and the cycle closes only that one.
  new-window    Cmd+N opens a second window in the same process, with no other sumie process.
  new-twice     Cmd+N twice in one batch opens two windows.
  new-close     Cmd+N and a close in one batch of the only window: the new window opens and
                the process does not drain.
  two-close     Closing the second window reaps only its child; the process and the first
                window's child stay.
  two-exit      `exit` in the second window closes it without draining the process.
  two-quit      One Quit intercept drains both windows: both children reaped, one grant, exit 0.
  two-quit-cancel  With confirm-close on, the first window at its prompt and a program in the
                second: Quit asks once, Enter cancels and closes neither window; Quit again
                and y drain both, exit 0.
  two-system    A system quit drains both windows and replies within 4 s, exit 0.
  two-fatal     An injected error drains both windows: both children reaped, exit 1.
"""
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
from lifetime import (HARD, MARKS, CannotCheck, case_cycles, drained, group_alive, main,  # noqa: E402
                      reap_errors, start_child, system_errors, trigger, wait_quit_prompt)


def sumie_children(pid, binary):
    """Windows `pid` started as their own sumie processes; its helper children do not count."""
    out = subprocess.run(["ps", "-A", "-o", "ppid=,pid=,args="], capture_output=True, text=True).stdout
    return [int(f[1]) for line in out.splitlines()
            if len(f := line.split(None, 2)) == 3 and int(f[0]) == pid and f[2].startswith(binary)
            and "--working-directory" in f[2]]


def case_cycles_kept(runner, tool, result):
    errors = case_cycles(runner, tool, result, kept=True)
    if runner.first("err", MARKS["draining"]) is not None:
        errors.append("cycles-kept: the process drained while the first window stayed open")
    if not answers(runner):
        errors.append("cycles-kept: the first window stopped answering")
    return errors


def open_second(runner):
    """Cmd+N in the first window; returns whether a second window opened in this process and
    presented."""
    asked = time.monotonic()
    runner.send("new-window")
    return (runner.wait_for("out", "runner window", 10, asked) is not None
            and runner.wait_for("out", "runner first", 15, asked) is not None)


def two_children(runner):
    """A HUP-ignoring child in each window; returns their process groups."""
    first = start_child(runner, "first")
    if not open_second(runner):
        raise CannotCheck("Cmd+N did not open a second window")
    return first, start_child(runner, "second")


def answers(runner):
    asked = time.monotonic()
    runner.send("report")
    return runner.wait_for("out", "runner report", 5, asked) is not None


def case_new_window(runner, _tool, result):
    opened = open_second(runner)
    # A window started as its own process outlives the runner; end it here.
    spawned = sumie_children(runner.process.pid, runner.binary)
    for pid in spawned:
        os.kill(pid, signal.SIGKILL)
    result["spawned"] = spawned
    if not opened:
        return [f"new-window: Cmd+N did not open a window in this process (other sumie processes: {spawned})"]
    errors = []
    if spawned:
        errors.append(f"new-window: Cmd+N also started sumie processes {spawned}")
    windows = len(runner.lines("out", "runner window"))
    if windows != 2:
        errors.append(f"new-window: {windows} windows reported, expected 2")
    if not errors:
        print(f"new-window: two windows in pid {runner.process.pid}")
    return errors


def windows_after(runner, since, count, timeout=15):
    """Wait until `count` windows opened since `since`; returns how many did."""
    end = time.monotonic() + timeout
    while (opened := len(runner.lines("out", "runner window", since))) < count and time.monotonic() < end:
        if runner.process.poll() is not None:
            break
        time.sleep(0.05)
    return opened


def case_new_twice(runner, _tool, result):
    sent = time.monotonic()
    runner.send("new-window-twice")
    opened = windows_after(runner, sent, 2)
    time.sleep(0.5)
    opened = len(runner.lines("out", "runner window", sent))
    result["opened"] = opened
    if opened != 2:
        return [f"new-twice: two Cmd+N in one batch opened {opened} windows"]
    print(f"new-twice: two Cmd+N in one batch opened two windows in pid {runner.process.pid}")
    return []


def case_new_close(runner, _tool, result):
    sent = time.monotonic()
    runner.send("new-window-close")
    errors = []
    if windows_after(runner, sent, 1) < 1:
        errors.append("new-close: the closing window's Cmd+N opened no window")
    if runner.wait_for("out", "runner gone", 10, sent) is None:
        errors.append("new-close: the first window did not close")
    time.sleep(1.0)
    if runner.process.poll() is not None:
        errors.append(f"new-close: the process exited {runner.process.returncode}")
    elif not answers(runner):
        errors.append("new-close: the new window does not answer")
    if runner.first("err", MARKS["draining"], sent) is not None:
        errors.append("new-close: the process drained while the new window opened")
    if not errors:
        print(f"new-close: the first window closed and its new window runs in pid {runner.process.pid}")
    return errors


def case_two_close(runner, _tool, result):
    first, second = two_children(runner)
    sent = time.monotonic()
    runner.send("close")
    if runner.wait_for("err", MARKS["reaped"], HARD["ordinary"], sent) is None:
        return ["two-close: the second window's child was not reaped"]
    time.sleep(1.0)
    marks = {name: runner.first("err", needle, sent) for name, needle in MARKS.items()}
    result.update(marks={k: None if v is None else round(v - sent, 3) for k, v in marks.items()})
    errors = reap_errors("two-close", marks)
    if group_alive(second):
        errors.append("two-close: the second window's child is still running")
    if not group_alive(first):
        errors.append("two-close: closing the second window ended the first window's child")
    if runner.process.poll() is not None:
        errors.append(f"two-close: the process exited {runner.process.returncode}")
    elif not answers(runner):
        errors.append("two-close: the first window stopped answering")
    if marks["draining"] is not None:
        errors.append("two-close: the process drained while a window stayed open")
    if not errors:
        print(f"two-close: second child reaped {marks['reaped'] - sent:.3f} s after the close; "
              f"first child and pid {runner.process.pid} still running")
    return errors


def case_two_exit(runner, _tool, result):
    if not open_second(runner):
        raise CannotCheck("Cmd+N did not open a second window")
    time.sleep(0.5)
    sent = time.monotonic()
    runner.send("type exit")
    errors = []
    if runner.wait_for("out", "runner gone", 5, sent) is None:
        errors.append("two-exit: `exit` did not close the second window")
    time.sleep(1.0)
    if runner.process.poll() is not None:
        errors.append(f"two-exit: the process exited {runner.process.returncode}")
    elif not answers(runner):
        errors.append("two-exit: the first window stopped answering")
    if runner.first("err", MARKS["draining"], sent) is not None:
        errors.append("two-exit: the process drained while a window stayed open")
    if not errors:
        print(f"two-exit: the second window closed; pid {runner.process.pid} and the first window stayed")
    return errors


def both_reaped(name, runner, children, since):
    errors = []
    reaped = len(runner.lines("err", MARKS["reaped"], since))
    if reaped < len(children):
        errors.append(f"{name}: {reaped} of {len(children)} closing children reaped")
    for child in children:
        if group_alive(child):
            errors.append(f"{name}: child {child} is still running")
    return errors


def case_two_quit(runner, tool, result):
    children = two_children(runner)
    sent = trigger(runner, tool, "quit")
    code, marks = drained(runner, result, sent, HARD["ordinary"])
    phases = result["phases"]
    errors = both_reaped("two-quit", runner, children, sent)
    if (phases.count("intercept"), phases.count("grant")) != (1, 1):
        errors.append(f"two-quit: phases {phases}, expected one intercept and one grant")
    if code != 0:
        errors.append(f"two-quit: exited {code}")
    if not errors:
        print(f"two-quit: phases {phases}; both children reaped, exit {runner.exited - sent:.3f} s after Quit")
    return errors


def case_two_quit_cancel(runner, tool, result):
    if not open_second(runner):
        raise CannotCheck("Cmd+N did not open a second window")
    second = start_child(runner, "second")
    sent = trigger(runner, tool, "quit")
    if not wait_quit_prompt(runner, True):
        return ["two-quit-cancel: Quit did not ask in the second window"]
    runner.send("close-cancel")
    if not wait_quit_prompt(runner, False):
        return ["two-quit-cancel: Enter did not cancel Quit"]
    time.sleep(1.0)
    errors = []
    if runner.first("out", "runner gone", sent) is not None:
        errors.append("two-quit-cancel: a window closed although Quit was cancelled")
    if runner.first("err", MARKS["draining"], sent) is not None:
        errors.append("two-quit-cancel: the process drained although Quit was cancelled")
    if errors:
        return errors
    trigger(runner, tool, "quit")
    if not wait_quit_prompt(runner, True):
        return ["two-quit-cancel: Quit was not offered again after cancellation"]
    accepted = time.monotonic()
    runner.send("close-yes")
    code, marks = drained(runner, result, accepted, HARD["ordinary"])
    errors = both_reaped("two-quit-cancel", runner, [second], accepted)
    if len(runner.lines("out", "runner gone", sent)) != 2:
        errors.append("two-quit-cancel: y did not close both windows")
    if code != 0:
        errors.append(f"two-quit-cancel: exited {code}")
    if not errors:
        print(f"two-quit-cancel: cancel kept both windows; y drained both, exit "
              f"{runner.exited - accepted:.3f} s after confirmation")
    return errors


def case_two_system(runner, _tool, result):
    children = two_children(runner)
    sent = time.monotonic()
    runner.send("system-quit")
    code, marks = drained(runner, result, sent, HARD["system"])
    errors = system_errors("two-system", runner, code, marks, sent, result)
    errors += both_reaped("two-system", runner, children, sent)
    if not errors:
        print(f"two-system: reply {result['reply']:.3f} s, exit {runner.exited - sent:.3f} s after the request")
    return errors


def case_two_fatal(runner, _tool, result):
    children = two_children(runner)
    sent = time.monotonic()
    runner.send("fail")
    code, marks = drained(runner, result, sent, HARD["ordinary"])
    errors = both_reaped("two-fatal", runner, children, sent)
    if code != 1:
        errors.append(f"two-fatal: exited {code}, expected 1")
    if not runner.lines("err", "sumie: injected fault"):
        errors.append("two-fatal: the original diagnostic was not printed")
    if not errors:
        print(f"two-fatal: both children reaped, exit 1 {result['exited']:.3f} s after the error")
    return errors


CASES = {"cycles-kept": case_cycles_kept, "new-window": case_new_window, "new-twice": case_new_twice,
         "new-close": case_new_close, "two-close": case_two_close, "two-exit": case_two_exit,
         "two-quit": case_two_quit, "two-quit-cancel": case_two_quit_cancel, "two-system": case_two_system,
         "two-fatal": case_two_fatal}


if __name__ == "__main__":
    sys.exit(main(CASES, __doc__))
