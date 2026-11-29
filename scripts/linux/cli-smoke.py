"""Linux headless local-session acceptance. Never connect to a desktop or an existing owner."""
import contextlib
import os
from pathlib import Path
import secrets
import select
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time
import tty

HELLO, POLICY, CREATE, CREATED, SEND, DATA, END, ERROR, READY = range(1, 10)
MIB = 1 << 20


def require(ok, marker):
    if not ok:
        raise AssertionError(marker)


def until(check, marker, seconds=5):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if value := check():
            return value
        time.sleep(.01)
    raise AssertionError(marker)


def frame(kind, body=b''):
    return struct.pack('!IBB', len(body), 1, kind) + body


def exact(sock, n):
    body = bytearray()
    while len(body) < n:
        data = sock.recv(n - len(body))
        require(data, 'short frame')
        body.extend(data)
    return body


def receive(sock):
    length, version, kind = struct.unpack('!IBB', exact(sock, 6))
    require(version == 1 and length <= 2*MIB, 'invalid frame')
    return kind, exact(sock, length)


def connect(path):
    conn = socket.socket(socket.AF_UNIX)
    conn.settimeout(5)
    conn.connect(str(path))
    return conn


def child(root):
    tty.setraw(0)
    env = os.environb
    name = os.environ['FIXTURE']
    expected = (Path.cwd() == root/'cwd' and env.get(b'RAW') == b'\xff' and
                env.get(b'SSH_AUTH_SOCK') == b'/requester-agent' and b'OWNER_ONLY' not in env and
                env.get(b'DBUS_SESSION_BUS_ADDRESS') == b'unix:path=/requester-bus' and
                env.get(b'TERM') == b'xterm-sumie' and env.get(b'TERM_PROGRAM') == b'sumie' and
                env.get(b'SUMIE_SOCKET') == os.fsencode(root/'r/sumie/sumie.sock') and
                env.get(b'SUMIE_RUNTIME') not in (None, b'stale') and
                env.get(b'CANARY') == (root/'env-canary').read_bytes())
    os.write(1, (root/'out-canary').read_bytes())
    (root/name).write_bytes(env[b'SUMIE_PANE'] if expected else b'bad')
    (root/(name+'.pid')).write_text(str(os.getpid()))
    if name == 'sibling':
        with (root/'ask').open('rb', buffering=0) as trigger:
            trigger.read(1)
        os.write(1, b'\x1b[6n')
        answer = bytearray()
        while not answer.endswith(b'R'):
            answer.extend(os.read(0, 64))
        (root/'dsr').write_bytes(answer)
    with (root/(name+'.input')).open('ab', buffering=0) as out:
        while data := os.read(0, 8192):
            out.write(data)


class Case:
    def __init__(self, binary, root, stack):
        self.root, self.binary, self.stack = root, binary, stack
        self.public = root/'r/sumie/sumie.sock'
        self.private = root/'p/gui.sock'
        for d in ('h', 'r', 'cwd', 'c/sumie'):
            (root/d).mkdir(mode=0o700, parents=True)
        self.config = root/'c/sumie/sumie.toml'
        self.config.write_text('[cli]\naccess="full"\n')
        self.input = secrets.token_hex(16).encode()
        self.output = secrets.token_hex(16).encode()
        self.env_canary = secrets.token_hex(16).encode()
        (root/'env-canary').write_bytes(self.env_canary)
        (root/'out-canary').write_bytes(self.output)
        os.mkfifo(root/'ask', 0o600)
        shell = root/'shell'
        shell.write_text(f'#!{sys.executable}\nimport runpy\nfrom pathlib import Path\n'
                         f'runpy.run_path({str(Path(__file__).resolve())!r})["child"](Path({str(root)!r}))\n')
        shell.chmod(0o700)
        self.env = {k:v for k,v in os.environ.items() if not k.startswith(('SUMIE_', 'XDG_'))}
        self.env.update(HOME=str(root/'h'), XDG_CONFIG_HOME=str(root/'c'), XDG_RUNTIME_DIR=str(root/'r'),
                        XDG_DATA_HOME=str(root/'data'), XDG_STATE_HOME=str(root/'state'), RUST_LOG='trace',
                        WAYLAND_DISPLAY='unused', DISPLAY='', SHELL=str(shell),
                        DBUS_SESSION_BUS_ADDRESS='unix:path=/owner-bus', SSH_AUTH_SOCK='/owner-agent')
        self.log = stack.enter_context((root/'diagnostics').open('ab', buffering=0))
        with contextlib.ExitStack() as startup:
            a, b = socket.socketpair()
            startup.enter_context(a)
            startup.enter_context(b)
            a.settimeout(5)
            self.owner = subprocess.Popen([binary, '--internal-session-owner', root/'p'], stdin=b,
                                          stdout=self.log, stderr=self.log, env={**self.env, 'OWNER_ONLY':'yes'})
            stack.callback(self.cleanup_owner)
            b.close()
            require(receive(a) == (READY, b'') and a.recv(1) == b'', 'owner not ready')
        self.pids = []
        stack.callback(self.cleanup_children)
        self.pane = self.create('target')
        self.create('sibling')
        self.expected = b''

    def cleanup_owner(self):
        if self.owner.poll() is None:
            self.owner.kill()
        self.owner.wait(timeout=5)

    def cleanup_children(self):
        for fd in self.pids:
            try:
                signal.pidfd_send_signal(fd, signal.SIGTERM)
            except ProcessLookupError:
                pass
            os.close(fd)
        self.pids.clear()

    def create(self, name, pass_fds=(), stderr=None):
        env = dict(self.env, FIXTURE=name, DBUS_SESSION_BUS_ADDRESS='unix:path=/requester-bus',
                   SSH_AUTH_SOCK='/requester-agent', RAW=os.fsdecode(b'\xff'), CANARY=self.env_canary.decode(),
                   SUMIE_PANE='old', SUMIE_RUNTIME='stale', SUMIE_SOCKET='/old', TERM='wrong')
        p = subprocess.run([self.binary, '--internal-session-create', self.root/'p'], cwd=self.root/'cwd',
                           env=env, pass_fds=pass_fds, stdout=subprocess.PIPE, stderr=stderr or self.log, timeout=6)
        require(not p.returncode, 'private create failed')
        pane = p.stdout.strip()
        until(lambda: (self.root/(name+'.pid')).exists(), 'requester-env')
        self.pids.append(os.pidfd_open(int((self.root/(name+'.pid')).read_text())))
        require((self.root/name).read_bytes() == pane and b':' in pane, 'requester-env')
        return pane

    def cli(self, data, target=None, path=None):
        cmd = [self.binary, 'cli'] + (['--socket', path] if path else [])
        p = subprocess.run(cmd + ['send-text', '--pane', target or self.pane], input=data,
                           env=self.env, capture_output=True, timeout=5)
        self.log.write(p.stdout + p.stderr)
        return p

    def observed(self, data):
        self.expected += data
        until(lambda: (self.root/'target.input').read_bytes() == self.expected, 'wrong PTY bytes')

    def begin(self, sock, length):
        sock.sendall(frame(SEND, struct.pack('!I', length) + self.pane + b'\0'))

    def baseline(self):
        return len(list(Path(f'/proc/{self.owner.pid}/fd').iterdir()))

    def logs(self):
        diag = (self.root/'diagnostics').read_bytes()
        log = self.public.with_name('owner.log')
        if log.exists():
            diag += log.read_bytes()
        for file in (self.root/'state').rglob('*'):
            if file.is_file():
                diag += file.read_bytes()
        require(not any(secret in diag for secret in (self.input, self.output, self.env_canary)), 'payload-in-log')

    def delivery(self):
        require(not self.cli(self.input).returncode, 'warm CLI failed')
        self.observed(self.input)
        self.logs()
        baseline = self.baseline()
        start = time.monotonic()
        for i in range(8):
            time.sleep(max(0, start + i - time.monotonic()))
            data = f'{i}:λ\n'.encode()
            require(not self.cli(data).returncode, 'CLI failed')
            self.observed(data)
        until(lambda: self.baseline() == baseline, 'peer-not-released')
        require(self.cli(b'', b'1').returncode and self.cli(b'', b'old:1').returncode, 'unqualified or stale ID')
        require(self.cli(b'\xff').returncode and self.cli(b'x'*(MIB+1)).returncode, 'invalid stdin')
        large = b'a'*65535 + '界'.encode() + self.input
        with connect(self.public) as partial:
            self.begin(partial, len(large))
            partial.sendall(frame(DATA, large[:65536]))
            with (self.root/'ask').open('wb', buffering=0) as trigger:
                trigger.write(b'?')
            answer = until(lambda: (self.root/'dsr').exists() and (self.root/'dsr').read_bytes(), 'sibling DSR starved')
            require(answer.startswith(b'\x1b[') and answer.endswith(b'R'), 'sibling DSR invalid')
            partial.sendall(frame(DATA, large[65536:])[:-1])
        signal.pidfd_send_signal(self.pids[0], signal.SIGSTOP)
        try:
            require(not self.cli(large).returncode and not self.cli(b'z').returncode, 'queued send failed')
        finally:
            signal.pidfd_send_signal(self.pids[0], signal.SIGCONT)
        self.observed(large + b'z')
        with connect(self.public) as s:
            s.sendall(frame(SEND)[:2])
        with connect(self.public) as s:
            self.begin(s, MIB); s.sendall(struct.pack('!IBB', 65537, 1, DATA))
            require(not s.recv(1), 'oversized frame accepted')
        with connect(self.private) as s:
            s.sendall(frame(HELLO)); receive(s); s.sendall(struct.pack('!IBB', 2*MIB+1, 1, CREATE))
            require(not s.recv(1), 'oversized frame accepted')
        self.partial_deadline()
        self.staging()
        self.orderings()
        until(lambda: self.baseline() == baseline, 'peer-not-released')

    def partial_deadline(self):
        with connect(self.private) as s:
            s.sendall(frame(HELLO)); receive(s)
            start = time.monotonic()
            s.sendall(b'\0'); time.sleep(3); s.sendall(b'\0')
            s.settimeout(3.5)
            require(not s.recv(1) and time.monotonic()-start >= 4.5, 'partial frame deadline')

    def empty_send(self):
        with connect(self.public) as s:
            self.begin(s, MIB); s.sendall(frame(END))
            return receive(s)

    def staging(self):
        # Exhaust the reservation, drop every holder, then reserve the same bytes again.
        for _ in range(2):
            with contextlib.ExitStack() as holders:
                for _ in range(16):
                    s = holders.enter_context(connect(self.public))
                    self.begin(s, MIB-1024); s.sendall(frame(DATA, b'x'*65536))
                until(lambda: self.empty_send() == (ERROR, b'\x03'), 'staging limit')
            until(lambda: self.empty_send() == (ERROR, b'\x04'), 'peer-not-released')

    def orderings(self):
        with connect(self.public) as s:
            self.owner.send_signal(signal.SIGSTOP)
            try:
                os.waitid(os.P_PID, self.owner.pid, os.WSTOPPED)
                self.begin(s, 1)
                s.sendall(frame(DATA, b'?') + frame(END))
                s.close()
            finally:
                self.owner.send_signal(signal.SIGCONT)
        proxy = self.root/'p/proxy'
        with socket.socket(socket.AF_UNIX) as server:
            server.bind(str(proxy)); proxy.chmod(0o600); server.listen(); server.settimeout(5)
            with subprocess.Popen([self.binary, 'cli', '--socket', proxy, 'send-text', '--pane', self.pane],
                                  stdin=subprocess.PIPE, stdout=self.log, stderr=subprocess.PIPE, env=self.env) as cli:
                cli.stdin.write(self.input); cli.stdin.close()
                incoming, _ = server.accept()
                with incoming, connect(self.public) as backend:
                    while True:
                        kind, data = receive(incoming)
                        backend.sendall(frame(kind, data))
                        if kind == END: break
                    require(receive(backend) == (END, b''), 'mutation did not commit')
                    incoming.sendall(frame(END)[:3])
                # A retransmission may be waiting for a reply on a second connection.
                until(lambda: cli.poll() is not None or select.select([server], [], [], 0)[0], 'CLI did not finish')
                require(not select.select([server], [], [], 0)[0], 'resend-after-unknown')
                require(cli.wait(timeout=5) != 0, 'ambiguous success')
                message = cli.stderr.read(); self.log.write(message)
                require(b'unknown-result' in message, 'unknown-result missing')
        self.observed(self.input)

    def access(self):
        with connect(self.public) as pending:
            self.begin(pending, len(self.input)); pending.sendall(frame(DATA, self.input))
            self.config.write_text('[cli]\naccess="read-only"\n[shell]\nintegration=false\n')
            def applied():
                with connect(self.private) as s:
                    s.sendall(frame(HELLO)); return receive(s) == (POLICY, b'\0')
            until(applied, 'owner did not reload')
            try:
                pending.sendall(frame(END))
                require(not pending.recv(1, socket.MSG_PEEK) or receive(pending)[0] == ERROR, 'access-revoked')
            except (BrokenPipeError, ConnectionResetError):
                pass
        require(self.cli(self.input).returncode, 'access-revoked')
        self.config.write_text('[cli]\naccess="off"\n')
        until(lambda: not self.public.exists(), 'access-revoked')
        require(self.cli(self.input).returncode, 'access-revoked')
        self.logs()
        require((self.root/'target.input').read_bytes() == self.expected, 'access-revoked')
        require(all(not select.select([fd], [], [], 0)[0] for fd in self.pids), 'original shell lost')
        self.public.write_text('occupied')
        self.config.write_text('[cli]\naccess="full"\n')
        until(lambda: b'could not publish resident socket' in (self.root/'diagnostics').read_bytes(), 'rebind')
        require(self.public.read_text() == 'occupied', 'rebind replaced foreign file')
        with connect(self.private) as s:
            s.sendall(frame(HELLO)); require(receive(s)[0] == POLICY, 'private listener lost')
        self.public.unlink()
        self.config.write_text('[cli]\naccess="full"\n')
        until(self.public.is_socket, 'rebind not retried')
        require(not self.cli(b'back').returncode, 'pane lost across rebind')
        self.observed(b'back')


def cold_start(case):
    reader, writer = os.pipe()
    with os.fdopen(reader, 'rb', buffering=0) as eof:
        with os.fdopen(writer, 'wb'):
            case.create('cold', (writer,), stderr=writer)
        closed = select.poll()
        closed.register(eof, select.POLLHUP)
        require(closed.poll(1000), 'inherited requester fd or stderr')
        case.log.write(eof.read())
    with connect(case.private) as s:
        pid, _, _ = struct.unpack('3i', s.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
        env = Path(f'/proc/{pid}/environ').read_bytes()
        require(case.env_canary not in env and b'SSH_AUTH_SOCK=' not in env, 'inherited requester env')
        require(all(os.readlink(f'/proc/{pid}/fd/{fd}') == '/dev/null' for fd in (0, 1)), 'cold owner stdio')
        flags = dict(line.split(':', 1) for line in Path(f'/proc/{pid}/fdinfo/2').read_text().splitlines())
        require(int(flags['flags'], 8) & os.O_APPEND, 'owner log not opened for append')
    case.config.write_text('[cli]\naccess = "invalid"\n')
    log = case.public.with_name('owner.log')
    require(log.stat().st_mode & 0o7777 == 0o600, 'owner log permissions')
    until(lambda: b'invalid resident settings' in log.read_bytes(), 'cold owner log')
    case.logs()
    case.cleanup_children()
    until(lambda: not case.private.exists(), 'cold owner not reaped', 7)


def scenario(binary, root, stack):
    case = Case(binary, root, stack)
    # Both channels must release a handshaken, idle requester at the total deadline.
    with connect(case.public) as slow, connect(case.private) as idle:
        case.begin(slow, 100)
        idle.sendall(frame(HELLO)); receive(idle)
        start = time.monotonic()
        case.delivery()
        while not select.select([slow], [], [], 1)[0]:
            require(time.monotonic() - start < 34, 'public total deadline')
            slow.sendall(frame(DATA, b'.'))
        for sock in (slow, idle):
            sock.settimeout(max(1, start + 34 - time.monotonic()))
            require(not sock.recv(1) and 28 <= time.monotonic()-start <= 34, 'request deadline')
    case.access()
    start = time.monotonic()
    case.cleanup_children()
    require(case.owner.wait(timeout=6) == 0 and not case.private.exists(), 'owner not reaped')
    require(time.monotonic() - start >= 4.5, 'empty owner skipped grace period')
    cold_start(case)


if __name__ == '__main__':
    def deadline(_signum, _frame):
        raise AssertionError('scenario deadline')
    signal.signal(signal.SIGALRM, deadline)
    signal.alarm(65)
    try:
        with tempfile.TemporaryDirectory(prefix='s') as temp, contextlib.ExitStack() as stack:
            scenario(sys.argv[1], Path(temp), stack)
    except (AssertionError, OSError, subprocess.SubprocessError) as err:
        print(f'FAIL: {err}', file=sys.stderr)
        sys.exit(1)
    print('cli-smoke: eight fresh clients; both PTYs, deadlines, revocation and diagnostics checked')
