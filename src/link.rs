//! A drawer's line to its daemon: a subscription that reconnects forever,
//! one JSON event per line, read on its own thread.
//!
//! A line that does not parse is skipped, and said once per connection: a
//! newer daemon may send events an older drawer does not know, and that is
//! never a reason to drop the link.
//!
//! ```ignore
//! let sock = paths::socket();
//! link::follow(
//!     "tannoy-board",
//!     move || link::connect_unix(&sock, r#"{"cmd":"subscribe","kind":"board"}"#),
//!     |line| serde_json::from_str::<Event>(line).ok(),
//!     move |l| tx.send_blocking(Msg::Link(l)).is_ok(),
//! );
//! ```

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::thread::JoinHandle;
use std::time::Duration;

/// What the link reports.
#[derive(Debug, Clone, PartialEq)]
pub enum Link<E> {
    /// Connected (again). Re-send anything the daemon must know, such as
    /// whether the drawer is open (`Drawer::reconnected`).
    Up,
    Event(E),
    /// The connection ended; it is being retried.
    Down,
}

/// How long to wait before the first retry.
pub const RETRY: Duration = Duration::from_millis(800);

/// Maximum delay between retry attempts.
const MAX_RETRY: Duration = Duration::from_secs(10);

fn next_retry(current: Duration) -> Duration {
    current.saturating_mul(2).min(MAX_RETRY)
}

/// Connects to a Unix socket and writes `hello` (one line, the
/// subscription request) to it within the IPC timeout.
pub fn connect_unix(sock: &Path, hello: &str) -> std::io::Result<Box<dyn BufRead + Send>> {
    let mut s = crate::ipc::Timed::connect(sock, crate::ipc::TIMEOUT)?;
    s.write_all(hello.as_bytes())?;
    if !hello.ends_with('\n') {
        s.write_all(b"\n")?;
    }
    Ok(Box::new(BufReader::new(s.into_stream()?)))
}

/// Follows the daemon on a thread: `connect` opens a subscription, `parse`
/// reads each line, `send` hands what happened to the UI. Stops when `send`
/// returns false (the UI is gone).
pub fn follow<E: Send + 'static>(
    name: &'static str,
    mut connect: impl FnMut() -> std::io::Result<Box<dyn BufRead + Send>> + Send + 'static,
    parse: impl Fn(&str) -> Option<E> + Send + 'static,
    send: impl Fn(Link<E>) -> bool + Send + 'static,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut delay = RETRY;
        loop {
            if let Ok(reader) = connect() {
                delay = RETRY;
                if !send(Link::Up) {
                    return;
                }
                let mut said = false;
                for line in reader.lines() {
                    let Ok(line) = line else { break };
                    if line.trim().is_empty() {
                        continue;
                    }
                    match parse(&line) {
                        Some(e) => {
                            if !send(Link::Event(e)) {
                                return;
                            }
                        }
                        None if !said => {
                            said = true;
                            let head: String = line.chars().take(120).collect();
                            eprintln!(
                                "{name}: skipped a line from the daemon it cannot read: {head}"
                            );
                        }
                        None => {}
                    }
                }
                if !send(Link::Down) {
                    return;
                }
                std::thread::sleep(delay);
                continue;
            }
            std::thread::sleep(delay);
            delay = next_retry(delay);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;

    #[test]
    fn follows_skips_and_reconnects() {
        let dir = std::env::temp_dir().join(format!("ba-link-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let sock = dir.join("d.sock");
        let _ = std::fs::remove_file(&sock);
        let l = UnixListener::bind(&sock).unwrap();
        std::thread::spawn(move || {
            for round in 0..2 {
                let (mut s, _) = l.accept().unwrap();
                let mut hello = String::new();
                BufReader::new(s.try_clone().unwrap())
                    .read_line(&mut hello)
                    .unwrap();
                assert_eq!(hello, "hi\n");
                writeln!(s, "{round}\nnot a number\n\n{}", round + 10).unwrap();
            }
        });
        let (tx, rx) = mpsc::channel();
        let s2 = sock.clone();
        follow(
            "test",
            move || connect_unix(&s2, "hi"),
            |l| l.parse::<u32>().ok(),
            move |e| tx.send(e).is_ok(),
        );
        let got: Vec<Link<u32>> = (0..8)
            .map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        use Link::*;
        assert_eq!(
            got,
            vec![Up, Event(0), Event(10), Down, Up, Event(1), Event(11), Down]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retry_backoff_doubles_and_caps_at_10s() {
        let mut d = RETRY;
        let mut seen = vec![d];
        for _ in 0..6 {
            d = next_retry(d);
            seen.push(d);
        }
        assert_eq!(
            seen,
            vec![
                Duration::from_millis(800),
                Duration::from_millis(1600),
                Duration::from_millis(3200),
                Duration::from_millis(6400),
                Duration::from_secs(10),
                Duration::from_secs(10),
                Duration::from_secs(10),
            ]
        );
    }
}
