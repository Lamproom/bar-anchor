//! Unix sockets with one deadline over the whole exchange: connecting,
//! writing and every read. A per-read timeout alone lets a reply that
//! trickles in, or a peer that never accepts, hold a panel open for good.

use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long a compositor gets to answer.
pub(crate) const TIMEOUT: Duration = Duration::from_millis(800);

/// The most a reply may hold. A layers reply is a few kilobytes.
pub(crate) const MAX_REPLY: u64 = 16 << 20;

/// A connection that fails with `TimedOut` once its deadline passes.
#[derive(Debug)]
pub(crate) struct Timed {
    stream: UnixStream,
    until: Instant,
}

impl Timed {
    pub(crate) fn connect(path: &Path, timeout: Duration) -> Result<Timed> {
        let until = Instant::now() + timeout;
        Ok(Timed {
            stream: connect(path, until)?,
            until,
        })
    }

    pub(crate) fn new(stream: UnixStream, timeout: Duration) -> Timed {
        Timed {
            stream,
            until: Instant::now() + timeout,
        }
    }

    /// Moves the deadline closer; never further away.
    pub(crate) fn at_most(&mut self, timeout: Duration) {
        self.until = self.until.min(Instant::now() + timeout);
    }

    pub(crate) fn into_stream(self) -> Result<UnixStream> {
        self.stream.set_read_timeout(None)?;
        self.stream.set_write_timeout(None)?;
        Ok(self.stream)
    }
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.stream.set_read_timeout(Some(left(self.until)?))?;
        self.stream.read(buf)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        self.stream.set_write_timeout(Some(left(self.until)?))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Whether something accepts connections at `path`.
pub(crate) fn answers(path: &Path) -> bool {
    Timed::connect(path, TIMEOUT).is_ok()
}

/// Sends a request that may end the peer, as a compositor told to exit, and
/// has `read` take the reply. `None` when the peer went away instead of
/// replying; not being able to connect or to send all of it is an error,
/// since the peer was then never asked.
pub(crate) fn last_request<T>(
    path: &Path,
    request: &[u8],
    read: impl FnOnce(Timed) -> anyhow::Result<T>,
) -> anyhow::Result<Option<T>> {
    last_request_on(Timed::connect(path, TIMEOUT)?, request, read)
}

fn last_request_on<T>(
    mut s: Timed,
    request: &[u8],
    read: impl FnOnce(Timed) -> anyhow::Result<T>,
) -> anyhow::Result<Option<T>> {
    s.write_all(request)?;
    s.flush()?;
    match read(s) {
        Ok(reply) => Ok(Some(reply)),
        Err(e) if hung_up(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether reading a reply failed because the peer went away.
fn hung_up(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Error>().is_some_and(|e| {
        matches!(
            e.kind(),
            ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof
        )
    })
}

fn left(until: Instant) -> Result<Duration> {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(Error::from(ErrorKind::TimedOut));
    }
    Ok(left)
}

/// Linux applies the send timeout to `connect`, which otherwise waits for as
/// long as the peer's backlog stays full.
fn connect(path: &Path, until: Instant) -> Result<UnixStream> {
    use socket2::{Domain, SockAddr, Socket, Type};
    let addr = SockAddr::unix(path)?;
    let s = Socket::new(Domain::UNIX, Type::STREAM, None)?;
    loop {
        s.set_write_timeout(Some(left(until)?))?;
        match s.connect(&addr) {
            Ok(()) => return Ok(std::os::fd::OwnedFd::from(s).into()),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;
    use std::os::unix::net::UnixListener;

    #[test]
    fn a_reply_that_trickles_in_runs_out_of_time() {
        let dir = Scratch::new("trickle");
        let path = dir.join("s.sock");
        let l = UnixListener::bind(&path).unwrap();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            for _ in 0..40 {
                if s.write_all(b"x").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let start = Instant::now();
        let mut s = Timed::connect(&path, Duration::from_millis(200)).unwrap();
        let mut out = String::new();
        assert!(s.read_to_string(&mut out).is_err());
        assert!(start.elapsed() < Duration::from_millis(1200));
        assert!(!out.is_empty() || start.elapsed() >= Duration::from_millis(150));
        drop(s);
        t.join().unwrap();
    }

    // macOS refuses a connection to a full backlog at once.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_backlog_runs_out_of_time() {
        let dir = Scratch::new("backlog");
        let path = dir.join("s.sock");
        let s = socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None).unwrap();
        s.bind(&socket2::SockAddr::unix(&path).unwrap()).unwrap();
        s.listen(0).unwrap();
        let mut held = vec![];
        let start = Instant::now();
        let err = loop {
            match Timed::connect(&path, Duration::from_millis(200)) {
                Ok(c) => held.push(c),
                Err(e) => break e,
            }
            assert!(held.len() < 50, "the backlog never filled");
        };
        assert!(matches!(
            err.kind(),
            ErrorKind::WouldBlock | ErrorKind::TimedOut
        ));
        assert!(start.elapsed() < Duration::from_millis(1500));
    }

    fn read_four(mut s: Timed) -> anyhow::Result<[u8; 4]> {
        let mut buf = [0; 4];
        s.read_exact(&mut buf)?;
        Ok(buf)
    }

    #[test]
    fn a_last_request_that_was_not_sent_is_an_error() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        drop(theirs);
        let e = last_request_on(Timed::new(ours, TIMEOUT), b"exit", read_four).unwrap_err();
        // The kind of error that means success once the request is out.
        assert!(hung_up(&e), "{e:#}");
    }

    #[test]
    fn a_last_request_may_go_unanswered() {
        // What the peer sends before it goes away.
        for (reply, want) in [
            (&b"done"[..], Some(*b"done")),
            (&b"do"[..], None),
            (&b""[..], None),
        ] {
            let (ours, mut theirs) = UnixStream::pair().unwrap();
            let t = std::thread::spawn(move || {
                let mut asked = [0; 4];
                theirs.read_exact(&mut asked).unwrap();
                theirs.write_all(reply).unwrap();
                asked
            });
            let got = last_request_on(Timed::new(ours, TIMEOUT), b"exit", read_four).unwrap();
            assert_eq!(got, want);
            assert_eq!(&t.join().unwrap(), b"exit");
        }
        // A peer that hears the request and says nothing has not gone away.
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let quiet = Timed::new(ours, Duration::from_millis(50));
        assert!(last_request_on(quiet, b"exit", read_four).is_err());
    }

    #[test]
    fn the_deadline_only_moves_closer() {
        let (a, _b) = UnixStream::pair().unwrap();
        let mut t = Timed::new(a, Duration::from_millis(50));
        t.at_most(Duration::from_secs(60));
        let start = Instant::now();
        assert!(t.read(&mut [0; 1]).is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
