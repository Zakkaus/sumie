"""Mutate production session behavior, not the fixture or its verdict."""
from negative.probe import probe, replace_once


def cli_controls():
    for name, path, anchor, replacement in (
        ('requester-env', 'src/resident.rs', 'env.insert("SUMIE_PANE".into(), id.into());',
         'env.extend(std::env::vars_os());\n    env.insert("SUMIE_PANE".into(), id.into());'),
        ('peer-not-released', 'src/resident/peer.rs', 'let now = Instant::now();',
         'std::mem::forget(socket.try_clone().unwrap());\n        let now = Instant::now();'),
        ('access-revoked', 'src/resident/owner.rs', 'self.config.cli_access()', 'Access::Full'),
        ('payload-in-log', 'src/resident/owner.rs', 'pane.pty.enqueue_owned(bytes)',
         'tracing::trace!("{}", String::from_utf8_lossy(&bytes));\n                pane.pty.enqueue_owned(bytes)'),
        ('resend-after-unknown', 'src/resident.rs', '_ => Err("unknown-result".into()),',
         '''_ => {
            let mut retry = Client::new(endpoint::connect(&path)?, deadline);
            retry.send(Kind::Send, &target)?;
            for chunk in data.chunks(BULK) { retry.send(Kind::Data, chunk)?; }
            retry.send(Kind::End, &[])?;
            Err("unknown-result".into())
        }'''),
    ):
        probe(name, 'cli-smoke', path, replace_once(anchor, replacement), f'FAIL: {name}')
    probe('peer-uid', 'test', 'src/resident/endpoint.rs',
          replace_once('        if !socket_peercred(&fd).is_ok_and(|cred| check_peer(cred.uid, owner).is_ok()) {\n'
                       '            return Ok(None);\n        }\n', ''),
          'foreign peer accepted')
