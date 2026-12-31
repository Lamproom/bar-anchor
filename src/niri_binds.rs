//! niri's keybinds, read from its `config.kdl`: its IPC has no request for
//! them. A bind counts as described when it has a `hotkey-overlay-title`,
//! the name niri's own hotkey overlay shows.

use crate::wm::Bind;
use std::path::{Path, PathBuf};

/// How deep `include` lines are followed.
const MAX_INCLUDES: usize = 8;

/// The config read by `kind` (Niri or Roadbed).
///
/// Roadbed checks `$ROADBED_CONFIG`, `$NIRI_CONFIG`, `~/.config/roadbed/config.kdl`,
/// `~/.config/niri/config.kdl`, `/etc/roadbed/config.kdl`, then `/etc/niri/config.kdl`.
/// Niri checks `$NIRI_CONFIG`, `~/.config/niri/config.kdl`, then `/etc/niri/config.kdl`.
pub(crate) fn config_file_for(kind: crate::wm::Compositor) -> Option<PathBuf> {
    let var = |v: &str| {
        std::env::var_os(v)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    config_file_from(
        kind,
        var("ROADBED_CONFIG"),
        var("NIRI_CONFIG"),
        var("XDG_CONFIG_HOME"),
        var("HOME"),
        Path::new("/etc"),
    )
}

fn config_file_from(
    kind: crate::wm::Compositor,
    roadbed_cfg: Option<PathBuf>,
    niri_cfg: Option<PathBuf>,
    xdg_cfg: Option<PathBuf>,
    home: Option<PathBuf>,
    etc_root: &Path,
) -> Option<PathBuf> {
    let is_roadbed = kind == crate::wm::Compositor::Roadbed;
    if is_roadbed && let Some(p) = roadbed_cfg {
        return p.is_file().then_some(p);
    }
    if let Some(p) = niri_cfg {
        return p.is_file().then_some(p);
    }
    let cfg_home = xdg_cfg.or_else(|| home.map(|h| h.join(".config")));
    let mut candidates = Vec::new();
    if is_roadbed && let Some(ref d) = cfg_home {
        candidates.push(d.join("roadbed/config.kdl"));
    }
    if let Some(ref d) = cfg_home {
        candidates.push(d.join("niri/config.kdl"));
    }
    if is_roadbed {
        candidates.push(etc_root.join("roadbed/config.kdl"));
    }
    candidates.push(etc_root.join("niri/config.kdl"));
    candidates.into_iter().find(|p| p.is_file())
}

/// Every bind in `path` and the files it includes. A later bind replaces an
/// earlier one on the same keys, as in niri.
pub(crate) fn read(path: &Path) -> std::io::Result<Vec<Bind>> {
    let mut out = vec![];
    collect(path, 0, &mut out)?;
    Ok(out)
}

fn collect(path: &Path, depth: usize, out: &mut Vec<Bind>) -> std::io::Result<()> {
    let nodes = parse(&std::fs::read_to_string(path)?);
    for n in &nodes {
        match n.name.as_str() {
            "binds" => {
                for b in n.children.iter().filter_map(bind) {
                    out.retain(|o| (o.modmask, &o.key) != (b.modmask, &b.key));
                    out.push(b);
                }
            }
            "include" if depth < MAX_INCLUDES => {
                if let Some(inner) = n.args.first() {
                    // Missing optional files are normal.
                    let _ = collect(&included(path, inner), depth + 1, out);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn included(from: &Path, name: &str) -> PathBuf {
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from);
    included_with_home(from, name, home.as_deref())
}

fn included_with_home(from: &Path, name: &str, home: Option<&Path>) -> PathBuf {
    if let Some(rest) = name.strip_prefix("~/")
        && let Some(home) = home
    {
        return home.join(rest);
    }
    from.parent().unwrap_or(Path::new("")).join(name)
}

/// The modifier bits Hyprland uses, so callers read one format.
fn modifier(name: &str) -> Option<u32> {
    Some(match name.to_ascii_lowercase().as_str() {
        "shift" => 1,
        "ctrl" | "control" => 4,
        "alt" => 8,
        "mod" | "super" | "win" => 64,
        "mod5" | "iso_level3_shift" => 128,
        "mod3" | "iso_level5_shift" => 32,
        _ => return None,
    })
}

fn bind(n: &Node) -> Option<Bind> {
    let mut modmask = 0;
    let mut key = String::new();
    for part in n.name.split('+') {
        match modifier(part) {
            Some(bit) => modmask |= bit,
            None => key = part.to_string(),
        }
    }
    let action = n.children.first()?;
    let title = match n.prop("hotkey-overlay-title") {
        Some(Value::Text(t)) => plain(t),
        _ => String::new(),
    };
    let flag = |name, default| match n.prop(name) {
        Some(Value::Text(v)) => v == "true",
        _ => default,
    };
    Some(Bind {
        modmask,
        mouse: key.starts_with("Mouse") || key.starts_with("Wheel") || key.starts_with("Touchpad"),
        key,
        has_description: !title.is_empty(),
        description: title,
        repeat: flag("repeat", true),
        locked: flag("allow-when-locked", false),
        dispatcher: action.name.clone(),
        arg: action.args.join(" "),
        argv: argv(action),
        ..Bind::default()
    })
}

/// The command that does what `action` does: the program a spawn starts, or
/// `niri msg action` for niri's own.
fn argv(action: &Node) -> Option<Vec<String>> {
    match action.name.as_str() {
        "spawn" => (!action.args.is_empty()).then(|| action.args.clone()),
        "spawn-sh" => {
            let line = action.args.first()?;
            Some(vec!["sh".into(), "-c".into(), line.clone()])
        }
        name => {
            let mut v: Vec<String> = ["niri", "msg", "action", name].map(Into::into).into();
            for (k, val) in &action.props {
                match val {
                    Value::Text(t) if t == "true" => v.push(format!("--{k}")),
                    Value::Text(t) => v.push(format!("--{k}={t}")),
                    Value::Null => {}
                }
            }
            if action.args.iter().any(|a| a.starts_with('-')) {
                // "-10%" is a size, not a flag.
                v.push("--".into());
            }
            v.extend(action.args.iter().cloned());
            Some(v)
        }
    }
}

/// A title without its Pango markup.
fn plain(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut tag = false;
    for c in title.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

#[derive(Debug, Clone, PartialEq)]
enum Value {
    Text(String),
    Null,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Node {
    name: String,
    args: Vec<String>,
    props: Vec<(String, Value)>,
    children: Vec<Node>,
}

impl Node {
    fn prop(&self, name: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == name).map(|(_, v)| v)
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    /// A word or string, and whether it was quoted.
    Text(String, bool),
    Eq,
    Open,
    Close,
    /// A line's end, or `;`.
    End,
    /// `/-`: what follows is commented out.
    Dash,
}

/// As much of KDL as niri configs use. What it cannot read it skips.
fn parse(src: &str) -> Vec<Node> {
    let toks = lex(src);
    let mut i = 0;
    nodes(&toks, &mut i, 0)
}

fn nodes(t: &[Tok], i: &mut usize, depth: usize) -> Vec<Node> {
    let mut out = vec![];
    let mut skip = false;
    while let Some(tok) = t.get(*i) {
        *i += 1;
        match tok {
            Tok::Close if depth > 0 => break,
            Tok::Dash => skip = true,
            Tok::Text(name, _) => {
                let n = node(name.clone(), t, i, depth);
                if !std::mem::take(&mut skip) {
                    out.push(n);
                }
            }
            _ => {}
        }
    }
    out
}

fn node(name: String, t: &[Tok], i: &mut usize, depth: usize) -> Node {
    let mut n = Node {
        name,
        ..Node::default()
    };
    let mut skip = false;
    while let Some(tok) = t.get(*i) {
        match tok {
            // The parent reads its own closing brace.
            Tok::Close => break,
            Tok::End => {
                *i += 1;
                break;
            }
            Tok::Open => {
                *i += 1;
                let kids = nodes(t, i, depth + 1);
                if !std::mem::take(&mut skip) {
                    n.children = kids;
                }
            }
            Tok::Dash => {
                *i += 1;
                skip = true;
            }
            Tok::Eq => *i += 1,
            Tok::Text(a, _) => {
                *i += 1;
                if t.get(*i) == Some(&Tok::Eq)
                    && let Some(Tok::Text(v, quoted)) = t.get(*i + 1)
                {
                    *i += 2;
                    if !std::mem::take(&mut skip) {
                        let null = !quoted && matches!(v.as_str(), "null" | "#null");
                        let v = if null {
                            Value::Null
                        } else {
                            Value::Text(if *quoted {
                                v.clone()
                            } else {
                                v.trim_start_matches('#').to_string()
                            })
                        };
                        n.props.push((a.clone(), v));
                    }
                } else if !std::mem::take(&mut skip) {
                    n.args.push(a.clone());
                }
            }
        }
    }
    n
}

fn lex(src: &str) -> Vec<Tok> {
    let mut out = vec![];
    let mut rest = src;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("//") {
            rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
        } else if rest.starts_with("/*") {
            rest = &rest[block_comment(rest)..];
        } else if let Some(r) = rest.strip_prefix("/-") {
            out.push(Tok::Dash);
            rest = r;
        } else if c == '\\' {
            // The line goes on: skip to after its end.
            rest = rest.find('\n').map_or("", |n| &rest[n + 1..]);
        } else if c == '\n' || c == ';' {
            out.push(Tok::End);
            rest = &rest[1..];
        } else if c.is_whitespace() {
            rest = &rest[c.len_utf8()..];
        } else if let Some((s, used)) = raw_string(rest) {
            out.push(Tok::Text(s, true));
            rest = &rest[used..];
        } else if c == '"' {
            let (s, used) = string(rest);
            out.push(Tok::Text(s, true));
            rest = &rest[used..];
        } else if let Some(t) = match c {
            '{' => Some(Tok::Open),
            '}' => Some(Tok::Close),
            '=' => Some(Tok::Eq),
            _ => None,
        } {
            out.push(t);
            rest = &rest[1..];
        } else {
            let end = rest
                .find(|c: char| c.is_whitespace() || "{}=;\"".contains(c))
                .unwrap_or(rest.len());
            out.push(Tok::Text(rest[..end].to_string(), false));
            rest = &rest[end..];
        }
    }
    out
}

/// How long the (nesting) block comment at the start of `s` is.
fn block_comment(s: &str) -> usize {
    let mut depth = 0;
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        match (b[i], b.get(i + 1)) {
            (b'/', Some(b'*')) => {
                depth += 1;
                i += 2;
            }
            (b'*', Some(b'/')) => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    return i;
                }
            }
            _ => i += 1,
        }
    }
    s.len()
}

/// `r"..."`, `r#"..."#` or `#"..."#` at the start of `s`, and its length.
fn raw_string(s: &str) -> Option<(String, usize)> {
    let body = s.strip_prefix('r').unwrap_or(s);
    let hashes = body.len() - body.trim_start_matches('#').len();
    if body.len() == s.len() && hashes == 0 {
        return None;
    }
    let inner = body[hashes..].strip_prefix('"')?;
    let close = format!("\"{}", "#".repeat(hashes));
    let end = inner.find(&close)?;
    let used = s.len() - inner.len() + end + close.len();
    Some((inner[..end].to_string(), used))
}

/// The quoted string at the start of `s`, and its length.
fn string(s: &str) -> (String, usize) {
    let mut out = String::new();
    let mut chars = s.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return (out, i + 1),
            '\\' => match chars.next().map(|(_, c)| c) {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('u') => {
                    let hex: String = chars
                        .by_ref()
                        .map(|(_, c)| c)
                        .skip_while(|c| *c == '{')
                        .take_while(|c| *c != '}')
                        .collect();
                    out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
                }
                Some(c) => out.push(c),
                None => break,
            },
            c => out.push(c),
        }
    }
    (out, s.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binds(src: &str) -> Vec<Bind> {
        parse(src)
            .iter()
            .filter(|n| n.name == "binds")
            .flat_map(|n| n.children.iter().filter_map(bind))
            .collect()
    }

    #[test]
    fn reads_what_a_bind_says_and_runs() {
        let b = binds(
            r##"
input { keyboard { xkb { layout "us" } } }
binds {
    // Mod+Q hotkey-overlay-title="Commented" { close-window; }
    Mod+D hotkey-overlay-title="Launcher: concourse" { spawn "concourse"; }
    Mod+Shift+S repeat=false hotkey-overlay-title="Say <b>hi</b> &amp; go" {
        spawn-sh "echo \"hi\" | cat"
    }
    Mod+Minus { set-column-width "-10%"; }
    Mod+Shift+E hotkey-overlay-title=null { quit skip-confirmation=true; }
    /-Mod+X hotkey-overlay-title="Off" { spawn "x"; }
    Mod+R hotkey-overlay-title=r#"A "raw" one"# { spawn "a" "b c"; }
    Mod+WheelScrollDown cooldown-ms=150 { focus-workspace-down; }
}
"##,
        );
        let got: Vec<_> = b
            .iter()
            .map(|b| (b.modmask, b.key.as_str(), b.description.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (64, "D", "Launcher: concourse"),
                (65, "S", "Say hi & go"),
                (64, "Minus", ""),
                (65, "E", ""),
                (64, "R", "A \"raw\" one"),
                (64, "WheelScrollDown", ""),
            ]
        );
        let argv = |i: usize| b[i].argv.clone().unwrap().join("|");
        assert_eq!(argv(0), "concourse");
        assert_eq!(argv(1), "sh|-c|echo \"hi\" | cat");
        assert_eq!(argv(2), "niri|msg|action|set-column-width|--|-10%");
        assert_eq!(argv(3), "niri|msg|action|quit|--skip-confirmation");
        assert_eq!(argv(4), "a|b c");
        assert!(b[0].has_description && !b[2].has_description);
        assert!(b[0].repeat && !b[1].repeat);
        assert!(b[5].mouse && !b[0].mouse);
    }

    #[test]
    fn follows_includes_and_the_last_bind_on_a_key_wins() {
        let d = crate::testing::Scratch::new("niri-binds");
        std::fs::write(
            d.join("config.kdl"),
            "binds { Mod+A hotkey-overlay-title=\"One\" { spawn \"one\"; }\n Mod+B hotkey-overlay-title=\"Two\" { spawn \"two\"; } }\ninclude \"more.kdl\"\ninclude optional=true \"missing.kdl\"\n",
        )
        .unwrap();
        std::fs::write(
            d.join("more.kdl"),
            "binds { Mod+A hotkey-overlay-title=\"Three\" { spawn \"three\"; } }\ninclude \"config.kdl\"\n",
        )
        .unwrap();
        let mut titles: Vec<String> = read(&d.join("config.kdl"))
            .unwrap()
            .into_iter()
            .map(|b| b.description)
            .collect();
        titles.sort();
        assert_eq!(titles.len(), 2, "{titles:?}");
        assert!(titles.contains(&"Two".to_string()));
    }

    #[test]
    fn broken_input_ends() {
        for s in [
            "binds {",
            "binds { Mod+A {",
            "\"",
            "r#\"",
            "/*",
            "binds { Mod+A x= }",
        ] {
            let _ = binds(s);
        }
    }

    #[test]
    fn roadbed_is_niri_like_and_prefers_roadbed_config() {
        assert!(crate::wm::Compositor::Niri.is_niri_like());
        assert!(crate::wm::Compositor::Roadbed.is_niri_like());
        assert!(!crate::wm::Compositor::Sway.is_niri_like());
        assert!(!crate::wm::Compositor::Hyprland.is_niri_like());

        let d = crate::testing::Scratch::new("roadbed-config");
        let etc = d.join("etc");
        let rb = d.join("roadbed/config.kdl");
        let nr = d.join("niri/config.kdl");
        std::fs::create_dir_all(rb.parent().unwrap()).unwrap();
        std::fs::create_dir_all(nr.parent().unwrap()).unwrap();
        std::fs::write(&nr, "").unwrap();
        assert_eq!(
            config_file_from(
                crate::wm::Compositor::Roadbed,
                None,
                None,
                Some(d.to_path_buf()),
                None,
                &etc,
            ),
            Some(nr.clone())
        );
        std::fs::write(&rb, "").unwrap();
        assert_eq!(
            config_file_from(
                crate::wm::Compositor::Roadbed,
                None,
                None,
                Some(d.to_path_buf()),
                None,
                &etc,
            ),
            Some(rb)
        );
        assert_eq!(
            config_file_from(
                crate::wm::Compositor::Niri,
                None,
                None,
                Some(d.to_path_buf()),
                None,
                &etc,
            ),
            Some(nr)
        );
    }

    #[test]
    fn included_expands_tilde_and_resolves_parent_relative_paths() {
        let from = Path::new("/home/nate/.config/roadbed/config.kdl");
        let home = Path::new("/home/nate");
        assert_eq!(
            included_with_home(from, "~/binds/extra.kdl", Some(home)),
            PathBuf::from("/home/nate/binds/extra.kdl")
        );
        assert_eq!(
            included_with_home(from, "../niri/config.kdl", Some(home)),
            PathBuf::from("/home/nate/.config/roadbed/../niri/config.kdl")
        );
        assert_eq!(
            included_with_home(from, "~/binds/extra.kdl", None),
            PathBuf::from("/home/nate/.config/roadbed/~/binds/extra.kdl")
        );

        let d = crate::testing::Scratch::new("roadbed-include-rel");
        let rb = d.join("roadbed/config.kdl");
        let nr = d.join("niri/config.kdl");
        std::fs::create_dir_all(rb.parent().unwrap()).unwrap();
        std::fs::create_dir_all(nr.parent().unwrap()).unwrap();
        std::fs::write(&rb, "include \"../niri/config.kdl\"\n").unwrap();
        std::fs::write(
            &nr,
            "binds { Mod+K hotkey-overlay-title=\"From Niri\" { spawn \"kitty\"; } }\n",
        )
        .unwrap();
        let loaded = read(&rb).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].description, "From Niri");
    }
}
