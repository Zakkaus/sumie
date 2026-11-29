import argparse
from contextlib import ExitStack
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import select
import signal
import socket
import struct
import subprocess
import sys
import time

from record import ROUNDS, sample_record, table, write_record
from session import artifact_dir, stop, sumie_binary


CPU_FREQ = Path('/sys/devices/system/cpu/cpu0/cpufreq')
CLOCK_ERROR_MS = 0.05
SETTLE = 5
IDLE = 60
DAY_US = 86_400_000_000
STAMP = re.compile(r'\[(\d\d):(\d\d):(\d\d)\.(\d{6})\] (.*)')
GET_SURFACE = re.compile(r' -> xdg_wm_base#\d+\.get_xdg_surface\(new id (xdg_surface#\d+), (wl_surface#\d+)\)')
GET_TOPLEVEL = re.compile(r' -> (xdg_surface#\d+)\.get_toplevel\(')
FEEDBACK = re.compile(r' -> wp_presentation#\d+\.feedback\((wl_surface#\d+), new id (wp_presentation_feedback#\d+)\)')
FEEDBACK_DONE = re.compile(r'(wp_presentation_feedback#\d+)\.(presented|discarded)\(')

# The fixture exits on supervisor EOF, including a crash before PID registration.
FIXTURE = '''#!/usr/bin/python3
import os, socket
with socket.socket(socket.AF_UNIX, socket.SOCK_SEQPACKET) as channel:
    channel.connect(os.environ['BASELINE_SOCKET'])
    os.write(1, b'\\x1b[2 qsumie baseline\\n')
    if channel.recv(1):
        channel.send(('%dx%d' % os.get_terminal_size()).encode())
'''


class Trace:
    def __init__(self):
        self.exec_us = None
        self.surfaces = {}
        self.xdg_surface = self.surface = None
        self.configured = self.attached = self.scaled = False
        self.first_buffer = None
        self.commits = []
        self.feedback = set()
        self.presents = []

    def line(self, line):
        if line.startswith('exec_us '):
            self.exec_us = int(line.split()[1]) % DAY_US
            return
        stamp = STAMP.match(line)
        if not stamp:
            return
        message = ' ' + re.sub(r'^\s*(?:\{[^}]+\}\s*)?', '', stamp[5])
        if match := GET_SURFACE.match(message):
            self.surfaces[match[1]] = match[2]
        elif (match := GET_TOPLEVEL.match(message)) and self.xdg_surface is None:
            self.xdg_surface = match[1]
            self.surface = self.surfaces[match[1]]
        elif message.startswith(f' -> {self.xdg_surface}.ack_configure('):
            self.configured = True
        elif re.match(r' wp_fractional_scale_v1#\d+\.preferred_scale\(150\)', message):
            self.scaled = True
        elif message.startswith(f' -> {self.surface}.attach('):
            self.attached = f'{self.surface}.attach(wl_buffer#' in message
        elif message.startswith(f' -> {self.surface}.commit()'):
            if self.first_buffer is not None:
                self.commits.append(self.elapsed(stamp))
            elif self.configured and self.attached:
                self.first_buffer = self.elapsed(stamp)
            self.attached = False
        elif (match := FEEDBACK.match(message)) and match[1] == self.surface:
            self.feedback.add(match[2])
        elif (match := FEEDBACK_DONE.match(message.lstrip())) and match[1] in self.feedback:
            self.feedback.remove(match[1])
            if match[2] == 'presented':
                self.presents.append(self.elapsed(stamp))

    def elapsed(self, stamp):
        h, m, s, us = map(int, stamp.groups()[:4])
        return (((h * 60 + m) * 60 + s) * 1_000_000 + us - self.exec_us) % DAY_US

    def drain(self, data):
        lines = (getattr(self, 'pending', b'') + data).split(b'\n')
        self.pending = lines.pop()
        if len(self.pending) > 65536 or (not data and self.pending):
            raise ValueError('incomplete trace line')
        for line in lines:
            self.line(line.decode(errors='replace'))


def mark_exec():
    os.write(2, f'exec_us {time.time_ns() // 1000}\n'.encode())


def memory(rollup):
    fields = dict(re.findall(r'^(Pss|Rss):\s+(\d+) kB$', rollup, re.M))
    return {key.lower(): int(fields[key]) for key in ('Pss', 'Rss')}


def clock_offset():
    before = time.monotonic_ns()
    wall = time.time_ns()
    after = time.monotonic_ns()
    return wall - after, wall - before


def release_fixture(peer, pidfd):
    peer.close()  # EOF also releases a fixture whose terminal crashed.
    if not select.select([pidfd], [], [], 1)[0]:
        signal.pidfd_send_signal(pidfd, signal.SIGKILL)
        if not select.select([pidfd], [], [], 2)[0]:
            raise RuntimeError('fixture did not exit')


def measure(command, env, method, startup_only):
    trace = Trace()
    path = Path(env['BASELINE_SOCKET'])
    with ExitStack() as cleanup:
        server = cleanup.enter_context(socket.socket(socket.AF_UNIX, socket.SOCK_SEQPACKET))
        server.bind(str(path))
        cleanup.callback(path.unlink)
        server.listen(1)
        initial = clock_offset()
        client = subprocess.Popen(command, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                                  preexec_fn=mark_exec)
        cleanup.callback(client.stderr.close)
        cleanup.callback(stop, client)
        peer = None
        watched = [client.stderr, server]
        start = time.monotonic()
        result = {}
        finished = False
        while True:
            ready, _, _ = select.select(watched, [], [], 0.05)
            if client.stderr in ready:
                data = os.read(client.stderr.fileno(), 65536)
                trace.drain(data)
                if not data:
                    status = client.wait(timeout=3)
                    if not finished or status != 0:
                        raise RuntimeError(f'terminal exited {status}; fixture finished={finished}')
                    break
            if server in ready:
                peer = cleanup.enter_context(server.accept()[0])
                watched.remove(server)
                pid, _, _ = struct.unpack('3i', peer.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
                fixture_fd = os.pidfd_open(pid)
                cleanup.callback(os.close, fixture_fd)
                cleanup.callback(release_fixture, peer, fixture_fd)
            low, high = clock_offset()
            if max(low - initial[1], initial[0] - high, high - low, initial[1] - initial[0]) > CLOCK_ERROR_MS * 1e6:
                raise ValueError('wall clock discontinuity or uncertain clock reading')
            if finished:
                if time.monotonic() > close_deadline:
                    raise RuntimeError('terminal did not close')
                continue
            startup = (trace.presents[0] if trace.presents else None) if method == 'presented' else trace.first_buffer
            if startup is None or peer is None or not trace.scaled:
                if time.monotonic() - start > 20:
                    raise RuntimeError('missing startup, scale or fixture event')
                continue
            now = (time.time_ns() // 1000 - trace.exec_us) % DAY_US
            if startup > now or now > (time.monotonic() - start + 1) * 1e6:
                raise ValueError('trace timestamp outside launch interval')
            idle_start = startup + SETTLE * 1_000_000
            idle_end = idle_start + IDLE * 1_000_000
            if (method is None or not startup_only or method == 'buffered commit') and now < idle_start:
                continue
            if method and not startup_only and 'rss' not in result:
                result.update(memory(Path(f'/proc/{client.pid}/smaps_rollup').read_text()))
            if method and not startup_only and now < idle_end:
                continue
            result.update(startup=startup / 1000, load1=os.getloadavg()[0],
                          cpu_khz=int((CPU_FREQ / 'scaling_cur_freq').read_text()))
            with Path(f'/proc/{client.pid}/exe').open('rb') as binary:
                result['sha256'] = hashlib.file_digest(binary, 'sha256').hexdigest()
            peer.settimeout(3)
            peer.sendall(b'?')
            grid = peer.recv(64)
            if not re.fullmatch(rb'[1-9]\d*x[1-9]\d*', grid):
                raise ValueError('invalid fixture grid')
            result['grid'] = grid.decode()
            finished = True
            close_deadline = time.monotonic() + 5
        if not select.select([fixture_fd], [], [], 1)[0]:
            raise RuntimeError('fixture survived normal terminal exit')
        if method and not startup_only:
            events = trace.presents if method == 'presented' else trace.commits
            result['idle'] = sum(idle_start <= event < idle_end for event in events)
        result['first_present_ms'] = next((t / 1000 for t in trace.presents if t <= now), None)
        return result


def make_record(results, method, context):
    record = dict(version=1, status='complete')
    specs = {'startup': ('ms', 0.001, 'Wayland trace microseconds'), 'idle': ('count', 0, 'exact event count'),
             'pss': ('KiB', 1, 'smaps_rollup KiB'), 'rss': ('KiB', os.sysconf('SC_PAGE_SIZE') / 1024, 'page size')}
    for name, rounds in results.items():
        side = record[name] = {}
        if any((r['grid'], r['sha256']) != (rounds[0]['grid'], rounds[0]['sha256']) for r in rounds):
            raise ValueError('grid or binary changed between rounds')
        for key, (unit, resolution, source) in specs.items():
            if key not in rounds[0]:
                continue
            ctx = dict(context, grid=rounds[0]['grid'], sha256=rounds[0]['sha256'],
                       cpu_khz=[r['cpu_khz'] for r in rounds], load1=[r['load1'] for r in rounds],
                       endpoint=method if key in ('startup', 'idle') else 'smaps_rollup',
                       clock_error=CLOCK_ERROR_MS if key == 'startup' else 0, resolution_source=source)
            side[key] = sample_record(key, unit, 'lower', [r[key] for r in rounds], resolution, ctx)
    if method == 'buffered commit':
        record['first_present_ms'] = {name: [r['first_present_ms'] for r in rounds] for name, rounds in results.items()}
    return record


def run(artifacts, startup_only):
    runtime = Path(os.environ['XDG_RUNTIME_DIR'])
    workload = runtime / 'idle-shell'
    workload.write_text(FIXTURE)
    workload.chmod(0o700)
    config = Path(os.environ['XDG_CONFIG_HOME']) / 'sumie'
    config.mkdir()
    (config / 'sumie.toml').write_text('[window]\nconfirm-close = false\n[font]\nfamily = "monospace"\nsize = 15\n')
    env = dict(os.environ, WAYLAND_DEBUG='1', GDK_BACKEND='wayland', SHELL=str(workload),
               BASELINE_SOCKET=str(runtime / 'fixture.sock'))
    outputs = json.loads(subprocess.check_output(['kscreen-doctor', '-j'], timeout=10,
                         env=dict(os.environ, QT_QPA_PLATFORM='wayland')))['outputs']
    output, = [o for o in outputs if o['enabled']]
    mode, = [m for m in output['modes'] if m['id'] == output['currentModeId']]
    gpus = []
    for card in sorted(Path('/sys/class/drm').glob('card*')):
        if not re.fullmatch(r'card\d+', card.name):
            continue
        p = card / 'device'
        driver = (p / 'driver').resolve()
        version = driver / 'module/version'
        gpus.append(':'.join(((p / 'vendor').read_text().strip(), (p / 'device').read_text().strip(),
                              driver.name, version.read_text().strip() if version.exists() else os.uname().release)))
    context = dict(host=os.uname().nodename, os=os.uname().release,
                   cpu=re.search(r'^model name\s*: (.+)$', Path('/proc/cpuinfo').read_text(), re.M)[1],
                   gpu_driver=','.join(gpus), clock='CLOCK_REALTIME checked against CLOCK_MONOTONIC',
                   date=datetime.now(timezone.utc).isoformat(), font=subprocess.check_output(
                       ['fc-match', '-f', '%{family} 15pt', 'monospace'], text=True),
                   workload=hashlib.sha256(FIXTURE.encode()).hexdigest(), statistic='mean',
                   capture='none', capture_hz=None, power=(CPU_FREQ / 'scaling_governor').read_text().strip(),
                   output=f"{mode['size']['width']}x{mode['size']['height']}@{mode['refreshRate']}/{output['scale']}")
    sumie = [sumie_binary('release')]
    warm = measure(sumie, env, None, True)
    cols, rows = warm['grid'].split('x')
    ghostty = [os.environ['GHOSTTY_BIN'], '--gtk-single-instance=false', '--font-family=monospace',
               '--font-size=15', f'--window-width={cols}', f'--window-height={rows}',
               '--cursor-style-blink=false', '--shell-integration=none', '-e', workload]
    feedback = measure(ghostty, env, None, True)['first_present_ms']
    method = 'presented' if None not in (warm['first_present_ms'], feedback) else 'buffered commit'
    results = {'Ghostty': [], 'sumie': []}
    for _ in range(ROUNDS):
        for name, command in (('Ghostty', ghostty), ('sumie', sumie)):
            results[name].append(measure(command, env, method, startup_only))
    record = make_record(results, method, context)
    text, status = table(record, record)
    write_record(artifacts / 'record.json', record)
    print(text)
    return status


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('artifact_dir')
    parser.add_argument('--startup-only', action='store_true')
    options = parser.parse_args()
    artifacts = artifact_dir(options.artifact_dir, 'baseline.')
    aborted = artifacts / 'aborted.json'
    write_record(aborted, dict(version=1, status='aborted'))  # Reserve the summary before an ENOSPC.
    print(f'Artifacts: {artifacts}', file=sys.stderr, flush=True)
    try:
        status = run(artifacts, options.startup_only)
        aborted.unlink()
        return status
    except BaseException:
        (artifacts / 'record.json').unlink(missing_ok=True)
        raise


if __name__ == '__main__':
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    try:
        sys.exit(main())
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError, KeyboardInterrupt) as error:
        sys.exit(f'baseline aborted: {type(error).__name__}: {error}')
