//! For a drawer that is its own server (no daemon): one copy per runtime
//! directory, holding a lock and a control socket that takes one JSON
//! command per connection, such as `{"cmd":"toggle","anchor":...}`.
//!
//! A second copy that starts finds the lock held and hands its request to
//! the running one instead ([`hand_over`]).
//!
//! ```ignore
//! match control::claim(&paths::board_socket(), &paths::board_lock())? {
//!     Claim::Taken => std::process::exit(control::hand_over(&sock, &json!({"cmd": "show"}))),
//!     Claim::Ours(server) => server.serve(move |cmd: Command| tx.send_blocking(Msg::Control(cmd)).is_ok()),
//! }
//! ```

use serde::de::DeserializeOwned;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

/// The socket and the lock that make this copy the one that serves.
pub struct Server {
    listener: UnixListener,
    _lock: File,
}

/// Whether this copy serves, or another already does.
pub enum Claim {
    Ours(Server),
    Taken,
}

/// Takes the lock at `lock` and binds `sock`. Only the lock's holder binds,
/// so a socket file already there is stale and is replaced.
pub fn claim(sock: &Path, lock: &Path) -> std::io::Result<Claim> {
    for p in [sock, lock] {
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(Claim::Taken),
        Err(std::fs::TryLockError::Error(e)) => return Err(e),
    }
    let _ = std::fs::remove_file(sock);
    let listener = UnixListener::bind(sock)?;
    Ok(Claim::Ours(Server {
        listener,
        _lock: file,
    }))
}

impl Server {
    /// Serves on a thread for the life of the process: each connection
    /// sends one line, `on` gets it parsed, and the sender gets
    /// `{"ok":true}` or an error. Stops when `on` returns false.
    pub fn serve<C: DeserializeOwned + Send + 'static>(
        self,
        on: impl Fn(C) -> bool + Send + 'static,
    ) {
        std::thread::spawn(move || {
            let _lock = self._lock;
            for stream in self.listener.incoming() {
                let Ok(mut stream) = stream else {
                    std::thread::sleep(Duration::from_millis(30));
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).unwrap_or(0) == 0 {
                    continue;
                }
                match serde_json::from_str::<C>(line.trim()) {
                    Ok(c) => {
                        let _ = writeln!(stream, "{{\"ok\":true}}");
                        if !on(c) {
                            return;
                        }
                    }
                    Err(e) => {
                        let reply = serde_json::json!({ "ok": false, "error": e.to_string() });
                        let _ = writeln!(stream, "{reply}");
                    }
                }
            }
        });
    }
}

/// Sends `command` to the copy that serves `sock`, waiting up to two
/// seconds for it to start listening. Returns the exit code for the
/// handing-over process: 0 when delivered.
pub fn hand_over(sock: &Path, command: &serde_json::Value) -> i32 {
    for _ in 0..40 {
        if let Ok(mut s) = UnixStream::connect(sock) {
            return i32::from(writeln!(s, "{command}").is_err());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    eprintln!("another copy holds {} but does not answer", sock.display());
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn one_serves_and_the_next_hands_over() {
        let dir = std::env::temp_dir().join(format!("ba-control-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (sock, lock) = (dir.join("board.sock"), dir.join("board.lock"));
        let Claim::Ours(server) = claim(&sock, &lock).unwrap() else {
            panic!("the first claim must serve");
        };
        assert!(matches!(claim(&sock, &lock).unwrap(), Claim::Taken));
        let (tx, rx) = mpsc::channel::<serde_json::Value>();
        server.serve(move |c: serde_json::Value| tx.send(c).is_ok());
        let cmd = serde_json::json!({ "cmd": "toggle", "anchor": null });
        assert_eq!(hand_over(&sock, &cmd), 0);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), cmd);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
