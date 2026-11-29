import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import select
import socket
import subprocess
import sys
import time

from record import ROUNDS, sample_record, table, write_record
from session import artifact_dir, stop, sumie_binary


GHOSTTY = Path(os.environ.get('GHOSTTY_BIN', '/scratch/ssd/sumie-p0/run-ghostty.sh'))
CPU_FREQ = Path('/sys/devices/system/cpu/cpu0/cpufreq')
SETTLE = 5
IDLE = 60
DAY_US = 86_400_000_000
STAMP = re.compile(r'\[(\d\d):(\d\d):(\d\d)\.(\d{6})\] (.*)')
GET_SURFACE = re.compile(r' -> xdg_wm_base#\d+\.get_xdg_surface\(new id (xdg_surface#\d+), (wl_surface#\d+)\)')
GET_TOPLEVEL = re.compile(r' -> (xdg_surface#\d+)\.get_toplevel\(')
FEEDBACK = re.compile(r' -> wp_presentation#\d+\.feedback\((wl_surface#\d+), new id (wp_presentation_feedback#\d+)\)')
FEEDBACK_DONE = re.compile(r'(wp_presentation_feedback#\d+)\.(presented|discarded)\(')

# The shell of both terminals. It reports the PTY grid when asked and then exits,
# so the terminal closes by itself; supervisor EOF also ends it.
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
        self.pending = b''
        self.eof = False

    def line(self, line):
        if line.startswith('exec_us '):
            self.exec_us = int(line.split()[1]) % DAY_US
            return
        stamp = STAMP.match(line)
        if not stamp:
            return
        message = stamp[5]
        if match := GET_SURFACE.search(message):
            self.surfaces[match[1]] = match[2]
        elif (match := GET_TOPLEVEL.search(message)) and self.xdg_surface is None:
            self.xdg_surface = match[1]
            self.surface = self.surfaces[match[1]]
        elif f' -> {self.xdg_surface}.ack_configure(' in message:
            self.configured = True
        elif re.search(r'wp_fractional_scale_v1#\d+\.preferred_scale\(150\)', message):
            self.scaled = True
        elif f' -> {self.surface}.attach(' in message:
            self.attached = f'{self.surface}.attach(wl_buffer#' in message
        elif f' -> {self.surface}.commit()' in message:
            if self.first_buffer is not None:
                self.commits.append(self.elapsed(stamp))
            elif self.configured and self.attached:
                self.first_buffer = self.elapsed(stamp)
            self.attached = False
        elif (match := FEEDBACK.search(message)) and match[1] == self.surface:
            self.feedback.add(match[2])
        elif (match := FEEDBACK_DONE.search(message)) and match[1] in self.feedback:
            self.feedback.remove(match[1])
            if match[2] == 'presented':
                self.presents.append(self.elapsed(stamp))

    def elapsed(self, stamp):
        h, m, s, us = map(int, stamp.groups()[:4])
        return (((h * 60 + m) * 60 + s) * 1_000_000 + us - self.exec_us) % DAY_US

    def drain(self, data):
        """Parse the complete lines; empty data is EOF."""
        lines = (self.pending + data).split(b'\n')
        self.pending = lines.pop()
        if not data and self.pending:
            raise ValueError('incomplete trace line')
        self.eof = not data
        for line in lines:
            self.line(line.decode(errors='replace'))


def mark_exec():
    os.write(2, f'exec_us {time.time_ns() // 1000}\n'.encode())


def memory(rollup):
    fields = dict(re.findall(r'^(Pss|Rss):\s+(\d+) kB$', rollup, re.M))
    return {key.lower(): int(fields[key]) for key in ('Pss', 'Rss')}


def follow(client, trace, done, seconds):
    deadline = time.monotonic() + seconds
    while not done():
        if trace.eof or time.monotonic() > deadline:
            raise RuntimeError(f'client {client.pid} exited or stalled')
        if select.select([client.stderr], [], [], 0.05)[0]:
            trace.drain(os.read(client.stderr.fileno(), 65536))


def measure(command, env, method, startup_only):
    trace, result = Trace(), {}
    path = Path(env['BASELINE_SOCKET'])
    with socket.socket(socket.AF_UNIX, socket.SOCK_SEQPACKET) as server:
        path.unlink(missing_ok=True)
        server.bind(str(path))
        server.listen(1)
        server.settimeout(3)
        client = subprocess.Popen(command, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                                  preexec_fn=mark_exec)
        try:
            follow(client, trace, lambda: trace.scaled and (
                trace.presents if method == 'presented' else trace.first_buffer is not None), 20)
            startup = trace.presents[0] if method == 'presented' else trace.first_buffer
            idle_start = startup + SETTLE * 1_000_000
            idle_end = idle_start + IDLE * 1_000_000
            now = lambda: (time.time_ns() // 1000 - trace.exec_us) % DAY_US
            full = method is not None and not startup_only
            if full or method != 'presented':
                follow(client, trace, lambda: now() >= idle_start, SETTLE + 1)
            if full:
                result.update(memory(Path(f'/proc/{client.pid}/smaps_rollup').read_text()))
                follow(client, trace, lambda: now() >= idle_end, IDLE + 1)
            with Path(f'/proc/{client.pid}/exe').open('rb') as binary:
                result.update(startup=startup / 1000, sha256=hashlib.file_digest(binary, 'sha256').hexdigest(),
                              load1=os.getloadavg()[0], cpu_khz=int((CPU_FREQ / 'scaling_cur_freq').read_text()))
            with server.accept()[0] as peer:
                peer.settimeout(3)
                peer.send(b'?')
                result['grid'] = peer.recv(64).decode()
            if not re.fullmatch(r'[1-9]\d*x[1-9]\d*', result['grid']):
                raise ValueError('invalid fixture grid')
            follow(client, trace, lambda: trace.eof, 5)
            if (status := client.wait(timeout=3)) != 0:
                raise RuntimeError(f'terminal exited {status}')
            if full:
                events = trace.presents if method == 'presented' else trace.commits
                result['idle'] = sum(idle_start <= event < idle_end for event in events)
            result['first_present_ms'] = trace.presents[0] / 1000 if trace.presents else None
            return result
        finally:
            stop(client)


def make_record(results, method, context):
    record = dict(version=1, status='complete')
    specs = {'startup': ('ms', 0.001, 'Wayland trace microseconds'), 'idle': ('count', 0, 'exact event count'),
             'pss': ('KiB', 1, 'smaps_rollup KiB'), 'rss': ('KiB', os.sysconf('SC_PAGE_SIZE') / 1024, 'page size')}
    for name, rounds in results.items():
        first = rounds[0]
        if any((r['grid'], r['sha256']) != (first['grid'], first['sha256']) for r in rounds):
            raise ValueError('grid or binary changed between rounds')
        ctx = dict(context, grid=first['grid'], sha256=first['sha256'],
                   cpu_khz=[r['cpu_khz'] for r in rounds], load1=[r['load1'] for r in rounds])
        record[name] = {key: sample_record(key, unit, 'lower', [r[key] for r in rounds], resolution, dict(
            ctx, endpoint=method if key in ('startup', 'idle') else 'smaps_rollup', resolution_source=source))
            for key, (unit, resolution, source) in specs.items() if key in first}
    if method == 'buffered commit':
        record['first_present_ms'] = {name: [r['first_present_ms'] for r in rounds] for name, rounds in results.items()}
    return record


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('artifact_dir')
    parser.add_argument('--startup-only', action='store_true')
    options = parser.parse_args()
    artifacts = artifact_dir(options.artifact_dir, 'baseline.')
    # Written first, so a failed run, even on a full disk, leaves only this summary.
    aborted = artifacts / 'aborted.json'
    write_record(aborted, dict(version=1, status='aborted'))
    sumie = sumie_binary('release')
    for executable in (GHOSTTY, sumie):
        if not os.access(executable, os.X_OK):
            raise RuntimeError(f'executable not found: {executable}')

    print(f'Artifacts: {artifacts}', file=sys.stderr, flush=True)
    runtime = Path(os.environ['XDG_RUNTIME_DIR'])
    workload = runtime / 'idle-shell'
    workload.write_text(FIXTURE)
    workload.chmod(0o700)
    config = Path(os.environ['XDG_CONFIG_HOME']) / 'sumie'
    config.mkdir()
    (config / 'sumie.toml').write_text('[window]\nconfirm-close = false\n[font]\nfamily = "monospace"\nsize = 15\n')
    env = dict(os.environ, WAYLAND_DEBUG='1', GDK_BACKEND='wayland', SHELL=str(workload),
               BASELINE_SOCKET=str(runtime / 'fixture.sock'))
    env.pop('SUMIE_PRESENT_LOG', None)
    outputs = json.loads(subprocess.check_output(['kscreen-doctor', '-j'], timeout=10,
                         env=dict(os.environ, QT_QPA_PLATFORM='wayland')))['outputs']
    output, = [o for o in outputs if o['enabled']]
    mode, = [m for m in output['modes'] if m['id'] == output['currentModeId']]
    gpus = []
    for driver in sorted(Path('/sys/class/drm').glob('card*/device/driver')):
        device, module = driver.parent, driver.resolve()
        version = module / 'module/version'
        gpus.append(':'.join([*((device / key).read_text().strip() for key in ('vendor', 'device')), module.name,
                              version.read_text().strip() if version.exists() else os.uname().release]))
    context = dict(host=os.uname().nodename, os=os.uname().release,
                   cpu=re.search(r'^model name\s*: (.+)$', Path('/proc/cpuinfo').read_text(), re.M)[1],
                   gpu_driver=','.join(gpus), clock='CLOCK_REALTIME', date=datetime.now(timezone.utc).isoformat(),
                   font=subprocess.check_output(['fc-match', '-f', '%{family} 15pt', 'monospace'], text=True),
                   workload=hashlib.sha256(FIXTURE.encode()).hexdigest(), statistic='mean', capture='none',
                   capture_hz=None, power=(CPU_FREQ / 'scaling_governor').read_text().strip(),
                   output=f"{mode['size']['width']}x{mode['size']['height']}@{mode['refreshRate']}/{output['scale']}")
    print(f'Load before warm-up: {os.getloadavg()}', file=sys.stderr, flush=True)
    warm = measure([sumie], env, None, True)
    cols, rows = warm['grid'].split('x')
    commands = {
        'Ghostty': [GHOSTTY, '--gtk-single-instance=false', '--font-family=monospace', '--font-size=15',
                    f'--window-width={cols}', f'--window-height={rows}', '--cursor-style-blink=false',
                    '--shell-integration=none', '-e', workload],
        'sumie': [sumie],
    }
    feedback = (warm['first_present_ms'], measure(commands['Ghostty'], env, None, True)['first_present_ms'])
    method = 'presented' if None not in feedback else 'buffered commit'
    print(f'Comparison uses {method}', file=sys.stderr, flush=True)
    results = {name: [] for name in commands}
    for run in range(1, ROUNDS + 1):
        for name, command in commands.items():
            values = measure(command, env, method, options.startup_only)
            results[name].append(values)
            print(f'{name} #{run}: {values}', file=sys.stderr, flush=True)
    record = make_record(results, method, context)
    text, status = table(record, record)
    write_record(artifacts / 'record.json', record)
    aborted.unlink()
    print(text)
    return status


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f'baseline aborted: {type(error).__name__}: {error}')
