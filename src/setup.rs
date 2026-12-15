//! Starting an app at login: systemd user units, written and enabled.
//!
//! Each app's `setup` describes its units as [`Unit`]s and hands them to
//! [`install`]; `setup --uninstall` calls [`remove`]. [`render`] is the file
//! itself, so the units every app writes read the same way.
//!
//! ```no_run
//! use bar_anchor::setup::{self, KillMode, Start, Unit};
//!
//! let exe = std::env::current_exe()?;
//! let daemon = Unit {
//!     documentation: Some("https://github.com/Lamproom/tannoy".into()),
//!     kill_mode: Some(KillMode::Process),
//!     exit_75: true,
//!     ..Unit::new(
//!         "tannoy.service",
//!         "Tannoy: now playing for waybar",
//!         setup::command(&exe, &["daemon"]),
//!     )
//! };
//! if setup::user_manager() {
//!     setup::install(&[daemon], Start::Restart)?;
//! }
//! # Ok::<(), std::io::Error>(())
//! ```

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The target a drawer app lives and dies with.
pub const SESSION: &str = "graphical-session.target";

/// The exit status that says another daemon already holds the lock: one is
/// running, so systemd should stop trying and not call it a failure. See
/// [`Unit::exit_75`].
pub const ALREADY_RUNNING: u8 = 75;

/// `Restart=`: when systemd starts the service again after it stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Restart {
    /// Never; no `Restart=` line.
    No,
    /// After a crash or a failing exit status.
    #[default]
    OnFailure,
    /// After any exit, so an upgrade that retires the old daemon (exit 0)
    /// brings the new one up.
    Always,
}

/// `KillMode=`: what systemd stops along with the main process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillMode {
    /// Every process in the unit (systemd's default).
    ControlGroup,
    /// The main process gets SIGTERM first; the rest only SIGKILL at the end.
    Mixed,
    /// Only the main process; its children outlive it.
    Process,
}

impl KillMode {
    fn as_str(self) -> &'static str {
        match self {
            KillMode::ControlGroup => "control-group",
            KillMode::Mixed => "mixed",
            KillMode::Process => "process",
        }
    }
}

/// One systemd user unit, as [`render`] writes it. Start from [`Unit::new`]
/// and change what differs:
/// `Unit { wants: vec!["app.service".into()], ..Unit::new(..) }`.
///
/// A `*_note` is a comment, one `# ` line per line of it, written above the
/// lines it explains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// The file name, `app.service`.
    pub name: String,
    pub description: String,
    /// A URL for `Documentation=`.
    pub documentation: Option<String>,
    /// `PartOf=`: stopped and restarted with it. [`SESSION`] by default.
    pub part_of: Option<String>,
    /// `After=`, in order. `[SESSION]` by default.
    pub after: Vec<String>,
    /// `Wants=`: units started along with this one.
    pub wants: Vec<String>,
    /// `Requisite=graphical-session.target`: start only inside a running
    /// graphical session, never pull one up (a drawer outside one fails).
    pub requisite_session: bool,
    /// `ExecStart=`. [`command`] quotes a path for it.
    pub exec_start: String,
    pub kill_note: Option<String>,
    pub kill_mode: Option<KillMode>,
    /// `TimeoutStopSec=`, in seconds.
    pub timeout_stop_sec: Option<u32>,
    pub restart_note: Option<String>,
    pub restart: Restart,
    /// `RestartSec=`, in seconds: 2 by default.
    pub restart_sec: u32,
    pub exit_75_note: Option<String>,
    /// Exit status [`ALREADY_RUNNING`] (75) stops the restarts and counts as
    /// success: `RestartPreventExitStatus=75` and `SuccessExitStatus=75`.
    pub exit_75: bool,
    /// `WantedBy=`: [`SESSION`] by default.
    pub wanted_by: String,
}

impl Unit {
    /// A service that runs `exec_start` with the graphical session and is
    /// back 2 s after a crash.
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        exec_start: impl Into<String>,
    ) -> Unit {
        Unit {
            name: name.into(),
            description: description.into(),
            documentation: None,
            part_of: Some(SESSION.into()),
            after: vec![SESSION.into()],
            wants: Vec::new(),
            requisite_session: false,
            exec_start: exec_start.into(),
            kill_note: None,
            kill_mode: None,
            timeout_stop_sec: None,
            restart_note: None,
            restart: Restart::OnFailure,
            restart_sec: 2,
            exit_75_note: None,
            exit_75: false,
            wanted_by: SESSION.into(),
        }
    }
}

/// The unit file for `unit`.
pub fn render(unit: &Unit) -> String {
    let mut s = String::from("[Unit]\n");
    line(&mut s, "Description", &unit.description);
    if let Some(d) = &unit.documentation {
        line(&mut s, "Documentation", d);
    }
    if let Some(p) = &unit.part_of {
        line(&mut s, "PartOf", p);
    }
    if !unit.after.is_empty() {
        line(&mut s, "After", &unit.after.join(" "));
    }
    if !unit.wants.is_empty() {
        line(&mut s, "Wants", &unit.wants.join(" "));
    }
    if unit.requisite_session {
        line(&mut s, "Requisite", SESSION);
    }
    s.push_str("\n[Service]\n");
    line(&mut s, "ExecStart", &unit.exec_start);
    note(&mut s, unit.kill_note.as_deref());
    if let Some(k) = unit.kill_mode {
        line(&mut s, "KillMode", k.as_str());
    }
    if let Some(t) = unit.timeout_stop_sec {
        line(&mut s, "TimeoutStopSec", &t.to_string());
    }
    note(&mut s, unit.restart_note.as_deref());
    let restart = match unit.restart {
        Restart::No => None,
        Restart::OnFailure => Some("on-failure"),
        Restart::Always => Some("always"),
    };
    if let Some(r) = restart {
        line(&mut s, "Restart", r);
        line(&mut s, "RestartSec", &unit.restart_sec.to_string());
    }
    note(&mut s, unit.exit_75_note.as_deref());
    if unit.exit_75 {
        line(
            &mut s,
            "RestartPreventExitStatus",
            &ALREADY_RUNNING.to_string(),
        );
        line(&mut s, "SuccessExitStatus", &ALREADY_RUNNING.to_string());
    }
    s.push_str("\n[Install]\n");
    line(&mut s, "WantedBy", &unit.wanted_by);
    s
}

fn line(s: &mut String, key: &str, value: &str) {
    // Writing to a String does not fail.
    let _ = writeln!(s, "{key}={value}");
}

fn note(s: &mut String, text: Option<&str>) {
    for l in text.into_iter().flat_map(str::lines) {
        let _ = writeln!(s, "{}", format!("# {l}").trim_end());
    }
}

/// `program` and `args` as an `ExecStart=` line: `%` and `\` escaped, and a
/// word with a space or a quote in it quoted. A plain path comes back as it
/// is.
pub fn command(program: &Path, args: &[&str]) -> String {
    let program = program.to_string_lossy();
    std::iter::once(program.as_ref())
        .chain(args.iter().copied())
        .map(|w| {
            let w = w.replace('\\', "\\\\").replace('%', "%%");
            if w.is_empty() || w.contains(|c: char| c.is_whitespace() || c == '"' || c == '\'') {
                format!("\"{}\"", w.replace('"', "\\\""))
            } else {
                w
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Where user units go: `$XDG_CONFIG_HOME/systemd/user`, or
/// `~/.config/systemd/user`.
pub fn unit_dir() -> PathBuf {
    unit_dir_from(std::env::var_os("XDG_CONFIG_HOME"), std::env::home_dir())
}

fn unit_dir_from(xdg: Option<OsString>, home: Option<PathBuf>) -> PathBuf {
    // The XDG spec: a relative path is invalid, and ignored.
    xdg.map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.unwrap_or_default().join(".config"))
        .join("systemd/user")
}

/// Whether a systemd user manager runs for this user. Without one, an app
/// starts its daemon from the session's autostart instead.
pub fn user_manager() -> bool {
    Systemd::real().user_manager()
}

/// What [`install`] does with the units once they are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// Write the files and reload systemd; enable nothing.
    No,
    /// Enable them, so they start at the next login.
    Enable,
    /// Enable them and start the ones not running (`enable --now`).
    Now,
    /// Enable them and restart them, so running ones pick up a new binary.
    Restart,
}

/// Writes `units` to [`unit_dir`], reloads the user manager and enables or
/// starts them as `start` says. Returns the files written.
///
/// A failed `daemon-reload` or `enable` is an error. A unit that fails to
/// start is not (outside a graphical session, a drawer with
/// [`Unit::requisite_session`] can't): systemctl says why on stderr.
/// Check [`user_manager`] first.
pub fn install(units: &[Unit], start: Start) -> io::Result<Vec<PathBuf>> {
    Systemd::real().install(units, start)
}

/// Stops and disables the units named, deletes their files from
/// [`unit_dir`] and reloads. Returns the files deleted; a unit that was not
/// there is skipped.
pub fn remove(names: &[&str]) -> io::Result<Vec<PathBuf>> {
    Systemd::real().remove(names)
}

/// The unit file for `name` if it is installed.
pub fn installed(name: &str) -> Option<PathBuf> {
    Some(unit_dir().join(name)).filter(|p| p.is_file())
}

/// `systemctl --user <args>`, with systemctl's output on this process's.
/// True when it exits 0.
pub fn systemctl(args: &[&str]) -> io::Result<bool> {
    Systemd::real().run(args)
}

/// The unit folder and the systemctl to use: the real ones, or a scratch
/// folder and a stand-in in the tests.
struct Systemd {
    dir: PathBuf,
    /// The program and the arguments before `--user`.
    systemctl: Vec<OsString>,
}

impl Systemd {
    fn real() -> Systemd {
        Systemd {
            dir: unit_dir(),
            systemctl: vec!["systemctl".into()],
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.systemctl[0]);
        c.args(&self.systemctl[1..])
            .arg("--user")
            .args(args)
            .stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> io::Result<bool> {
        Ok(self.command(args).status()?.success())
    }

    fn must(&self, args: &[&str]) -> io::Result<()> {
        if self.run(args)? {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "systemctl --user {} failed",
                args.join(" ")
            )))
        }
    }

    fn user_manager(&self) -> bool {
        self.command(&["show-environment"])
            .stderr(Stdio::null())
            .output()
            .is_ok_and(|o| o.status.success() && !o.stdout.trim_ascii().is_empty())
    }

    fn install(&self, units: &[Unit], start: Start) -> io::Result<Vec<PathBuf>> {
        for u in units {
            check_name(&u.name)?;
        }
        std::fs::create_dir_all(&self.dir)?;
        let mut written = Vec::new();
        for u in units {
            let path = self.dir.join(&u.name);
            std::fs::write(&path, render(u))?;
            written.push(path);
        }
        self.must(&["daemon-reload"])?;
        let names: Vec<&str> = units.iter().map(|u| u.name.as_str()).collect();
        if start == Start::No || names.is_empty() {
            return Ok(written);
        }
        let mut enable = vec!["enable"];
        enable.extend(&names);
        self.must(&enable)?;
        let verb = match start {
            Start::Now => "start",
            Start::Restart => "restart",
            Start::No | Start::Enable => return Ok(written),
        };
        for n in names {
            let _ = self.run(&[verb, n]);
        }
        Ok(written)
    }

    fn remove(&self, names: &[&str]) -> io::Result<Vec<PathBuf>> {
        for n in names {
            check_name(n)?;
        }
        if names.is_empty() {
            return Ok(Vec::new());
        }
        // Whatever systemd says, the files go.
        let mut disable = vec!["disable", "--now"];
        disable.extend(names);
        let _ = self.run(&disable);
        let mut removed = Vec::new();
        for n in names {
            let path = self.dir.join(n);
            match std::fs::remove_file(&path) {
                Ok(()) => removed.push(path),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        let _ = self.run(&["daemon-reload"]);
        Ok(removed)
    }
}

/// A unit name is a file name in the unit folder, nothing more.
fn check_name(name: &str) -> io::Result<()> {
    let plain = Path::new(name).file_name().is_some_and(|f| f == name);
    if plain && name.contains('.') {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{name:?} is not a unit file name"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Scratch;

    const DOCS: &str = "https://github.com/Lamproom/switchyard";

    /// Switchyard's daemon unit, as `yard setup` writes it.
    fn switchyard_daemon() -> Unit {
        Unit {
            documentation: Some(DOCS.into()),
            kill_note: Some("Tasks run in their own units; only the daemon stops here.".into()),
            kill_mode: Some(KillMode::Process),
            ..Unit::new(
                "switchyard.service",
                "Switchyard daemon: runs and watches your tasks",
                "/home/u/.local/bin/yard daemon",
            )
        }
    }

    fn switchyard_board() -> Unit {
        Unit {
            documentation: Some(DOCS.into()),
            after: vec![SESSION.into(), "switchyard.service".into()],
            wants: vec!["switchyard.service".into()],
            requisite_session: true,
            ..Unit::new(
                "switchyard-board.service",
                "Switchyard board: the panel your bar opens",
                "/home/u/.local/bin/yard-board",
            )
        }
    }

    #[test]
    fn writes_switchyards_board() {
        let want = "\
[Unit]
Description=Switchyard board: the panel your bar opens
Documentation=https://github.com/Lamproom/switchyard
PartOf=graphical-session.target
After=graphical-session.target switchyard.service
Wants=switchyard.service
Requisite=graphical-session.target

[Service]
ExecStart=/home/u/.local/bin/yard-board
Restart=on-failure
RestartSec=2

[Install]
WantedBy=graphical-session.target
";
        assert_eq!(render(&switchyard_board()), want);
    }

    /// The same lines `yard setup` writes; KillMode and its comment come
    /// before Restart here, as in every other app's unit.
    #[test]
    fn writes_switchyards_daemon() {
        let want = "\
[Unit]
Description=Switchyard daemon: runs and watches your tasks
Documentation=https://github.com/Lamproom/switchyard
PartOf=graphical-session.target
After=graphical-session.target

[Service]
ExecStart=/home/u/.local/bin/yard daemon
# Tasks run in their own units; only the daemon stops here.
KillMode=process
Restart=on-failure
RestartSec=2

[Install]
WantedBy=graphical-session.target
";
        assert_eq!(render(&switchyard_daemon()), want);
    }

    #[test]
    fn writes_logbooks_daemon() {
        let unit = Unit {
            after: vec![SESSION.into(), "pipewire.service".into()],
            kill_note: Some(
                "The daemon stops its recorders on SIGTERM and gives back do not disturb;\n\
                 only after that may systemd kill what is left."
                    .into(),
            ),
            kill_mode: Some(KillMode::Mixed),
            timeout_stop_sec: Some(20),
            ..Unit::new(
                "logbook.service",
                "Logbook: the On Air lamp's daemon (recorders, mic watch, transcripts)",
                "/usr/bin/logbook daemon",
            )
        };
        // crates/logbook/src/cli.rs, UNIT, with {exe} filled in.
        let want = "\
[Unit]
Description=Logbook: the On Air lamp's daemon (recorders, mic watch, transcripts)
PartOf=graphical-session.target
After=graphical-session.target pipewire.service

[Service]
ExecStart=/usr/bin/logbook daemon
# The daemon stops its recorders on SIGTERM and gives back do not disturb;
# only after that may systemd kill what is left.
KillMode=mixed
TimeoutStopSec=20
Restart=on-failure
RestartSec=2

[Install]
WantedBy=graphical-session.target
";
        assert_eq!(render(&unit), want);
    }

    /// The [Unit] and [Service] of packaging/systemd/roundhouse.service.
    #[test]
    fn writes_a_daemon_that_one_lock_holds() {
        let unit = Unit {
            documentation: Some("https://github.com/Lamproom/roundhouse".into()),
            restart_note: Some(
                "Back after a crash, and after an upgrade or `rh restart` retires the old\n\
                 daemon (exit 0)."
                    .into(),
            ),
            restart: Restart::Always,
            exit_75_note: Some(
                "75: another daemon (one the bar, a click or `rh restart` started) holds the\n\
                 lock. One daemon is running, so stop trying, and do not call it a failure."
                    .into(),
            ),
            exit_75: true,
            ..Unit::new(
                "roundhouse.service",
                "Roundhouse daemon: the machine behind the lamp in your bar",
                "%h/.local/bin/rh daemon",
            )
        };
        let want = "\
[Unit]
Description=Roundhouse daemon: the machine behind the lamp in your bar
Documentation=https://github.com/Lamproom/roundhouse
PartOf=graphical-session.target
After=graphical-session.target

[Service]
ExecStart=%h/.local/bin/rh daemon
# Back after a crash, and after an upgrade or `rh restart` retires the old
# daemon (exit 0).
Restart=always
RestartSec=2
# 75: another daemon (one the bar, a click or `rh restart` started) holds the
# lock. One daemon is running, so stop trying, and do not call it a failure.
RestartPreventExitStatus=75
SuccessExitStatus=75

[Install]
WantedBy=graphical-session.target
";
        assert_eq!(render(&unit), want);
    }

    #[test]
    fn writes_a_plain_service() {
        let unit = Unit {
            part_of: None,
            after: vec!["network-online.target".into()],
            restart: Restart::No,
            wanted_by: "default.target".into(),
            ..Unit::new("a.service", "A", "/bin/a")
        };
        let want = "\
[Unit]
Description=A
After=network-online.target

[Service]
ExecStart=/bin/a

[Install]
WantedBy=default.target
";
        assert_eq!(render(&unit), want);
    }

    #[test]
    fn quotes_what_exec_start_would_split() {
        assert_eq!(
            command(Path::new("/home/u/.local/bin/yard"), &["daemon"]),
            "/home/u/.local/bin/yard daemon"
        );
        assert_eq!(
            command(Path::new("/opt/My Apps/x"), &["--name", "50%", ""]),
            r#""/opt/My Apps/x" --name 50%% """#
        );
        assert_eq!(command(Path::new(r"C:\x"), &[]), r"C:\\x");
        assert_eq!(command(Path::new("/x"), &[r#"a"b"#]), r#"/x "a\"b""#);
    }

    #[test]
    fn finds_the_unit_folder() {
        let home = Some(PathBuf::from("/home/u"));
        assert_eq!(
            unit_dir_from(None, home.clone()),
            Path::new("/home/u/.config/systemd/user")
        );
        assert_eq!(
            unit_dir_from(Some("/cfg".into()), home.clone()),
            Path::new("/cfg/systemd/user")
        );
        // Relative or empty: not a valid XDG path.
        for bad in ["", "cfg"] {
            assert_eq!(
                unit_dir_from(Some(bad.into()), home.clone()),
                Path::new("/home/u/.config/systemd/user")
            );
        }
    }

    /// A unit folder in scratch and a systemctl that only writes down how it
    /// was called, one call per line, and fails the verbs in `fail`.
    fn fake(scratch: &Path, fail: &str) -> (Systemd, PathBuf) {
        let log = scratch.join("calls");
        let script =
            format!(r#"echo "$*" >> "$0"; case " $* " in *" {fail} "*) exit 1;; esac; exit 0"#);
        let systemd = Systemd {
            dir: scratch.join("config/systemd/user"),
            systemctl: vec!["sh".into(), "-c".into(), script.into(), log.clone().into()],
        };
        (systemd, log)
    }

    fn calls(log: &Path) -> Vec<String> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn installs_and_restarts() {
        let scratch = Scratch::new("setup-install");
        let (systemd, log) = fake(&scratch, "never");
        let units = [switchyard_daemon(), switchyard_board()];
        let written = systemd.install(&units, Start::Restart).unwrap();
        assert_eq!(
            written,
            [
                systemd.dir.join("switchyard.service"),
                systemd.dir.join("switchyard-board.service")
            ]
        );
        assert_eq!(
            std::fs::read_to_string(&written[1]).unwrap(),
            render(&units[1])
        );
        assert_eq!(
            calls(&log),
            [
                "--user daemon-reload",
                "--user enable switchyard.service switchyard-board.service",
                "--user restart switchyard.service",
                "--user restart switchyard-board.service",
            ]
        );
    }

    #[test]
    fn each_start_runs_its_verbs() {
        for (start, want) in [
            (Start::No, &["--user daemon-reload"][..]),
            (
                Start::Enable,
                &["--user daemon-reload", "--user enable a.service"],
            ),
            (
                Start::Now,
                &[
                    "--user daemon-reload",
                    "--user enable a.service",
                    "--user start a.service",
                ],
            ),
        ] {
            let scratch = Scratch::new("setup-start");
            let (systemd, log) = fake(&scratch, "never");
            systemd
                .install(&[Unit::new("a.service", "A", "/bin/a")], start)
                .unwrap();
            assert_eq!(calls(&log), want, "{start:?}");
        }
    }

    #[test]
    fn a_unit_that_wont_start_is_not_an_error() {
        let scratch = Scratch::new("setup-nostart");
        let (systemd, _) = fake(&scratch, "restart");
        let unit = Unit::new("a.service", "A", "/bin/a");
        assert!(systemd.install(&[unit], Start::Restart).is_ok());
    }

    #[test]
    fn a_failed_reload_or_enable_is() {
        for verb in ["daemon-reload", "enable"] {
            let scratch = Scratch::new("setup-fail");
            let (systemd, log) = fake(&scratch, verb);
            let unit = Unit::new("a.service", "A", "/bin/a");
            let err = systemd.install(&[unit], Start::Restart).unwrap_err();
            assert!(err.to_string().contains(verb), "{err}");
            assert_eq!(calls(&log).last().unwrap().split(' ').nth(1), Some(verb));
        }
    }

    #[test]
    fn refuses_a_name_that_is_a_path() {
        let scratch = Scratch::new("setup-name");
        let (systemd, log) = fake(&scratch, "never");
        for bad in ["../a.service", "a/b.service", "", "noext", ".."] {
            let unit = Unit::new(bad, "A", "/bin/a");
            let err = systemd.install(&[unit], Start::No).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{bad:?}");
            assert_eq!(systemd.remove(&[bad]).unwrap_err().kind(), err.kind());
        }
        assert!(calls(&log).is_empty());
        assert!(!systemd.dir.exists());
    }

    #[test]
    fn removes_what_is_there() {
        let scratch = Scratch::new("setup-remove");
        let (systemd, log) = fake(&scratch, "disable");
        systemd
            .install(&[Unit::new("a.service", "A", "/bin/a")], Start::No)
            .unwrap();
        let removed = systemd.remove(&["a.service", "b.service"]).unwrap();
        assert_eq!(removed, [systemd.dir.join("a.service")]);
        assert!(!removed[0].exists());
        assert_eq!(
            calls(&log),
            [
                "--user daemon-reload",
                "--user disable --now a.service b.service",
                "--user daemon-reload",
            ]
        );
    }

    #[test]
    fn asks_for_the_user_manager() {
        let here = Systemd {
            dir: PathBuf::new(),
            systemctl: vec!["sh".into(), "-c".into(), "echo PATH=/usr/bin".into()],
        };
        assert!(here.user_manager());
        let silent = Systemd {
            systemctl: vec!["true".into()],
            ..here
        };
        assert!(!silent.user_manager());
        let gone = Systemd {
            systemctl: vec!["false".into()],
            ..silent
        };
        assert!(!gone.user_manager());
        let missing = Systemd {
            systemctl: vec!["/nonexistent/systemctl".into()],
            ..gone
        };
        assert!(!missing.user_manager());
    }
}
