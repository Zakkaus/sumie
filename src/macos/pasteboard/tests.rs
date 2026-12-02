use std::{
    cell::RefCell,
    env,
    fs::File,
    process,
    rc::Rc,
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
};

use sumie_macos::{
    pasteboard::{self, Board},
    readiness::Bridge,
};

use super::{
    child::{select_board, serve_child},
    *,
};

const WAIT: Duration = Duration::from_secs(5);
/// The main-thread budget for one request's calls.
const BUDGET: Duration = Duration::from_millis(100);
const CHILD_ENV: &str = "SUMIE_TEST_PASTEBOARD_CHILD";
const SCARCE_ENV: &str = "SUMIE_TEST_PASTEBOARD_SCARCE";

/// Serves one request when another test starts this binary as its child.
#[test]
#[ignore = "the pasteboard child of the other tests"]
fn pasteboard_child() {
    if let Some(board) = env::var_os(CHILD_ENV) {
        serve_child(&Board::named(board.to_str().unwrap()).unwrap()).unwrap();
    }
}

/// A fresh named board that nothing else writes.
fn unique() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("org.sumie.test.{}.{next}", process::id())
}

fn child(board: &str) -> Launch {
    let board = board.to_owned();
    Box::new(move || {
        let mut command = Command::new(env::current_exe()?);
        command
            .args([
                "--exact",
                "macos::pasteboard::tests::pasteboard_child",
                "--ignored",
            ])
            .env(CHILD_ENV, &board);
        Ok(command)
    })
}

/// Plays the event loop, like the configuration child's fixture: a bridge wake is
/// `Event::Ready`, and `main` sums the time spent in main-thread calls.
struct Fixture {
    pasteboard: Pasteboard,
    watches: Watches,
    wakes: mpsc::Receiver<()>,
    pasted: Vec<(String, u64)>,
    main: Duration,
    _bridge: Bridge,
}

impl Fixture {
    fn new(launch: Launch, timeout: Duration) -> Self {
        Self::with_queue(launch, timeout, Queue::default())
    }

    /// A window's helpers whose requests wait with the other windows' in `queue`.
    fn with_queue(launch: Launch, timeout: Duration, queue: Queue) -> Self {
        let (sender, wakes) = mpsc::channel();
        let bridge = Bridge::spawn(move || {
            let _ = sender.send(());
        })
        .unwrap();
        let watches = Watches::new(bridge.readiness().clone());
        Self {
            pasteboard: Pasteboard::with_launch(launch, timeout, &watches, queue),
            watches,
            wakes,
            pasted: Vec::new(),
            main: Duration::ZERO,
            _bridge: bridge,
        }
    }

    /// A request from a new input, then the end of the turn.
    fn request(&mut self, request: Request) {
        let started = Instant::now();
        self.pasteboard.request(request, None);
        self.pasteboard.start_next(&mut self.watches);
        self.main += started.elapsed();
    }

    fn waiting(&self) -> bool {
        let fifo = self.pasteboard.queue.0.borrow();
        let mut waiting = fifo.waiting.iter();
        waiting.any(|waiting| waiting.window == self.pasteboard.window)
    }

    /// Service wakes, one turn each, until nothing is queued, in flight or unreaped.
    fn settle(&mut self) {
        let deadline = Instant::now() + 3 * WAIT;
        while self.pasteboard.children() > 0 || self.waiting() {
            assert!(Instant::now() < deadline, "the helpers did not finish");
            let _ = self.wakes.recv_timeout(Duration::from_millis(50));
            let started = Instant::now();
            self.watches.dispatch().unwrap();
            let pasted = self.pasteboard.service(&mut self.watches).unwrap();
            self.pasteboard.start_next(&mut self.watches);
            self.main += started.elapsed();
            self.pasted.extend(
                pasted
                    .into_iter()
                    .map(|paste| (paste.text, paste.recipient)),
            );
        }
    }
}

#[test]
fn a_reply_written_during_reap_is_delivered() {
    let mut fixture = Fixture::new(Box::new(|| Ok(Command::new("/bin/cat"))), WAIT);
    fixture.request(Request::Read { recipient: 42 });
    let running = fixture.pasteboard.running.as_mut().unwrap();
    let (socket, mut peer) = sumie_pty::socket_pair().unwrap();
    socket.set_nonblocking(true).unwrap();
    let _original = running.helper.socket.replace(socket);
    let bytes = frame::encode(Kind::Text, b"late reply");
    let (first, rest) = bytes.split_at(bytes.len() - 1);
    peer.write_all(first).unwrap();

    let outcome = running
        .progress(&mut fixture.watches, |_, child| {
            peer.write_all(rest)?;
            child.kill()?;
            child.wait().map(Some)
        })
        .unwrap();
    let pasted = finish(running.recipient, outcome).unwrap();
    assert_eq!((pasted.text.as_str(), pasted.recipient), ("late reply", 42));
}

/// A copy in one window waits behind that window's earlier request; a paste in another window
/// then waits for the copy instead of reading the board before it.
#[test]
fn a_paste_in_another_window_reads_an_earlier_copy() {
    let board = unique();
    let queue = Queue::default();
    let mut first = Fixture::with_queue(child(&board), TIMEOUT, queue.clone());
    let mut second = Fixture::with_queue(child(&board), TIMEOUT, queue);
    first.request(Request::Write(Some("before".to_owned())));
    first.request(Request::Write(Some("copied".to_owned())));
    second.request(Request::Read { recipient: 5 });
    assert!(
        second.pasteboard.running.is_none(),
        "the paste started before the other window's copy"
    );
    first.settle();
    second.settle();
    assert_eq!(second.pasted, [("copied".to_owned(), 5)]);
}

/// A copy in the newer window, then a paste in the older one, in one turn: the older window's
/// batch runs first, but the paste waits for the earlier copy.
#[test]
fn requests_across_windows_start_in_input_order() {
    let board = unique();
    let queue = Queue::default();
    let mut older = Fixture::with_queue(child(&board), TIMEOUT, queue.clone());
    let mut newer = Fixture::with_queue(child(&board), TIMEOUT, queue.clone());
    let (copy, paste) = (queue.stamp(), queue.stamp());
    older
        .pasteboard
        .request(Request::Read { recipient: 3 }, Some(paste));
    newer
        .pasteboard
        .request(Request::Write(Some("copied".to_owned())), Some(copy));
    older.pasteboard.start_next(&mut older.watches);
    assert!(
        older.pasteboard.running.is_none(),
        "the paste started first"
    );
    newer.pasteboard.start_next(&mut newer.watches);
    newer.settle();
    older.settle();
    assert_eq!(older.pasted, [("copied".to_owned(), 3)]);
}

/// Output with an OSC 52 copy is read in the turn a Cmd+V arrived: the PTY runs before the
/// batch, so the paste reads the copy.
#[test]
fn a_terminal_copy_read_before_a_queued_paste_is_pasted() {
    let board = unique();
    let queue = Queue::default();
    let mut window = Fixture::with_queue(child(&board), TIMEOUT, queue.clone());
    window.request(Request::Write(Some("old".to_owned())));
    window.settle();
    let batch = VecDeque::from([(queue.stamp(), ())]);
    let copy = request_stamp(None, &batch);
    window
        .pasteboard
        .request(Request::Write(Some("new".to_owned())), copy);
    let paste = request_stamp(Some(batch[0].0), &batch);
    window
        .pasteboard
        .request(Request::Read { recipient: 4 }, paste);
    window.pasteboard.start_next(&mut window.watches);
    window.settle();
    assert_eq!(window.pasted, [("new".to_owned(), 4)]);
}

/// A window's request times out, and its helper ignores the cancel until SIGKILL: another
/// window's request starts only once that helper is reaped, so it never meets the board
/// half-written.
#[test]
fn a_cancelled_helper_holds_the_board_until_it_exits() {
    let stalled: Launch = Box::new(|| {
        let mut command = Command::new("/bin/sleep");
        command.arg("60");
        Ok(command)
    });
    let queue = Queue::default();
    let mut first = Fixture::with_queue(stalled, Duration::from_millis(200), queue.clone());
    let mut second = Fixture::with_queue(child(&unique()), TIMEOUT, queue);
    first.request(Request::Write(Some("lost".to_owned())));
    second.request(Request::Read { recipient: 2 });
    let deadline = Instant::now() + WAIT;
    while first.pasteboard.running.is_some() {
        assert!(Instant::now() < deadline, "the request did not time out");
        let _ = first.wakes.recv_timeout(Duration::from_millis(50));
        first.watches.dispatch().unwrap();
        first.pasteboard.service(&mut first.watches).unwrap();
    }
    assert_eq!(
        first.pasteboard.children(),
        1,
        "the helper is not yet reaped"
    );
    second.pasteboard.start_next(&mut second.watches);
    assert!(
        second.pasteboard.running.is_none(),
        "the next request started before the cancelled helper exited"
    );
    first.settle();
    second.settle();
    assert_eq!(
        second.pasteboard.next_id, 1,
        "the paste ran after the helper exited"
    );
}

#[test]
fn requests_run_in_order_and_reads_keep_their_recipient() {
    let board = unique();
    let mut fixture = Fixture::new(child(&board), TIMEOUT);
    for request in [
        Request::Write(Some("one 墨".to_owned())),
        Request::Read { recipient: 7 },
        Request::Write(Some("two".to_owned())),
        Request::Read { recipient: 9 },
        Request::Write(None),
        Request::Read { recipient: 11 },
    ] {
        fixture.request(request);
    }
    fixture.settle();
    assert_eq!(
        fixture.pasted,
        [("one 墨".to_owned(), 7), ("two".to_owned(), 9)]
    );
    assert!(
        fixture.main <= 6 * BUDGET,
        "{:?} on the main thread",
        fixture.main
    );
}

#[test]
fn a_ci_build_serves_only_a_named_board() {
    for env in [None, Some(""), Some("Apple CFPasteboard general")] {
        assert!(select_board(env).is_err(), "{env:?} selected a board");
    }
    assert_eq!(
        select_board(Some("org.sumie.test")).unwrap(),
        Board::named("org.sumie.test").unwrap()
    );
}

#[test]
fn a_second_paste_for_the_same_recipient_joins_the_pending_one() {
    let board = unique();
    let mut fixture = Fixture::new(child(&board), TIMEOUT);
    fixture.request(Request::Write(Some("once".to_owned())));
    for recipient in [4, 4, 5, 4] {
        fixture.request(Request::Read { recipient });
    }
    fixture.settle();
    assert_eq!(
        fixture.pasted,
        [("once".to_owned(), 4), ("once".to_owned(), 5)]
    );
    assert_eq!(
        fixture.pasteboard.next_id, 3,
        "one helper per distinct request"
    );
    // Once the reply is in, the recipient's next paste reads again.
    fixture.request(Request::Read { recipient: 4 });
    fixture.settle();
    assert_eq!(fixture.pasted.len(), 3);
}

#[test]
fn an_empty_or_oversized_board_pastes_nothing() {
    let name = unique();
    let board = Board::named(&name).unwrap();
    let mut fixture = Fixture::new(child(&name), TIMEOUT);
    assert!(pasteboard::write(&board, Some("")));
    fixture.request(Request::Read { recipient: 1 });
    fixture.settle();
    assert!(pasteboard::write(&board, Some(&"x".repeat(LIMIT + 1))));
    fixture.request(Request::Read { recipient: 2 });
    fixture.settle();
    assert!(pasteboard::write(&board, Some(&"x".repeat(LIMIT))));
    fixture.request(Request::Read { recipient: 3 });
    fixture.settle();
    let lengths: Vec<_> = fixture
        .pasted
        .iter()
        .map(|(text, recipient)| (text.len(), *recipient))
        .collect();
    assert_eq!(lengths, [(LIMIT, 3)]);
}

#[test]
fn a_stalled_helper_times_out_without_blocking_and_is_reaped() {
    // It never reads its socket, so the cancel's EOF does not end it: SIGKILL does.
    let stalled: Launch = Box::new(|| {
        let mut command = Command::new("/bin/sleep");
        command.arg("60");
        Ok(command)
    });
    let timeout = Duration::from_millis(300);
    let mut fixture = Fixture::new(stalled, timeout);
    let started = Instant::now();
    fixture.request(Request::Read { recipient: 1 });
    fixture.request(Request::Write(Some("queued".to_owned())));
    fixture.settle();
    let elapsed = started.elapsed();
    assert_eq!(fixture.pasted, []);
    // Each request waits its own timeout, then the kill deadline ends its child.
    assert!(
        elapsed >= 2 * timeout && elapsed < 2 * (timeout + KILL_AFTER) + WAIT,
        "{elapsed:?}"
    );
    assert!(
        fixture.main <= 2 * BUDGET,
        "{:?} on the main thread",
        fixture.main
    );
}

#[test]
fn closing_drops_waiting_requests_and_reaps_the_running_one() {
    let stalled: Launch = Box::new(|| {
        let mut command = Command::new("/bin/sleep");
        command.arg("60");
        Ok(command)
    });
    let mut fixture = Fixture::new(stalled, TIMEOUT);
    fixture.request(Request::Read { recipient: 1 });
    fixture.request(Request::Read { recipient: 2 });
    fixture.pasteboard.close(&mut fixture.watches).unwrap();
    fixture.request(Request::Read { recipient: 3 });
    let started = Instant::now();
    fixture.settle();
    assert!(started.elapsed() < WAIT, "{:?}", started.elapsed());
    assert_eq!(fixture.pasted, []);
}

#[test]
fn a_helper_whose_watches_fail_is_still_reaped() {
    // Few descriptors, in a process of its own so no other test runs out of them.
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", r#"ulimit -S -n 64 && exec "$0" "$@""#])
        .arg(env::current_exe().unwrap())
        .args([
            "--exact",
            "macos::pasteboard::tests::scarce_descriptors",
            "--ignored",
        ])
        .env(SCARCE_ENV, "1");
    let status = sumie_pty::spawn(&mut command).unwrap().wait().unwrap();
    assert!(status.success(), "{status}");
}

/// Its launch takes every free descriptor but the one the spawn opens for the helper's
/// stdout, so the helper starts and its watches fail with `EMFILE`.
#[test]
#[ignore = "run by a_helper_whose_watches_fail_is_still_reaped"]
fn scarce_descriptors() {
    if env::var_os(SCARCE_ENV).is_none() {
        return;
    }
    let held = Rc::new(RefCell::new(Vec::new()));
    let launch: Launch = {
        let held = Rc::clone(&held);
        Box::new(move || {
            let null = File::open("/dev/null")?;
            let mut held = held.borrow_mut();
            while let Ok(fd) = null.as_fd().try_clone_to_owned() {
                held.push(fd);
            }
            let mut command = Command::new("/bin/sleep");
            command.arg("60");
            Ok(command)
        })
    };
    let mut fixture = Fixture::new(launch, TIMEOUT);
    fixture.request(Request::Read { recipient: 1 });
    held.borrow_mut().clear();
    assert!(
        fixture.pasteboard.running.is_none(),
        "its watches registered"
    );
    assert_eq!(
        fixture.pasteboard.children(),
        1,
        "the started helper is kept until it is reaped"
    );
    fixture.settle();
    let ps = Command::new("/bin/ps")
        .args(["-A", "-o", "ppid=,stat="])
        .output()
        .unwrap();
    let parent = process::id().to_string();
    let zombies = String::from_utf8(ps.stdout)
        .unwrap()
        .lines()
        .filter(|line| {
            let mut fields = line.split_whitespace();
            fields.next() == Some(parent.as_str())
                && fields.next().is_some_and(|stat| stat.starts_with('Z'))
        })
        .count();
    assert_eq!(zombies, 0, "a helper was left unreaped");
}
