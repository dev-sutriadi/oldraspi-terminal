//! The command line for one embedded xterm.

use std::path::Path;
use std::process::Command;
use x11rb::protocol::xproto::Window;
use x11rb::resource_manager::Database;

/// Used only for settings that the user's X resources (~/.Xresources) leave open.
const DEFAULTS: [(&str, &str, &str); 4] = [
    ("xterm.vt100.faceName", "XTerm.VT100.FaceName", "DejaVu Sans Mono"),
    ("xterm.vt100.faceSize", "XTerm.VT100.FaceSize", "10"),
    ("xterm.vt100.saveLines", "XTerm.VT100.SaveLines", "1000"),
    ("xterm.termName", "XTerm.TermName", "xterm-256color"),
];
/// The classic NT console. Set together or not at all, so that a user's color stays readable.
const COLORS: [(&str, &str, &str); 2] = [
    ("xterm.vt100.background", "XTerm.VT100.Background", "#000000"),
    ("xterm.vt100.foreground", "XTerm.VT100.Foreground", "#c0c0c0"),
];
const TRANSLATIONS: (&str, &str) = ("xterm.vt100.translations", "XTerm.VT100.Translations");
const KEYS: &str = "\
Ctrl Shift <Key>C: copy-selection(CLIPBOARD)
Ctrl Shift <Key>V: insert-selection(CLIPBOARD)
Ctrl <Key>equal: larger-vt-font()
Ctrl Shift <Key>plus: larger-vt-font()
Ctrl <Key>minus: smaller-vt-font()
Ctrl <Key>0: set-vt-font(d)";

/// What a new xterm should run and where.
#[derive(Default)]
pub struct Start<'a> {
    pub title: Option<&'a str>,
    pub dir: Option<&'a Path>,
    /// Program and arguments; empty for the user's shell.
    pub run: &'a [String],
    /// Columns and rows.
    pub cells: Option<(i32, i32)>,
}

fn get<'a>(db: &'a Database, r: (&str, &str)) -> Option<&'a str> {
    db.get_string(r.0, r.1).filter(|v| !v.is_empty())
}

/// Resource settings for the embedded xterm, in the form that -xrm takes.
fn resources(db: &Database) -> Vec<String> {
    let mut out: Vec<String> = DEFAULTS
        .iter()
        .filter(|d| get(db, (d.0, d.1)).is_none())
        .map(|d| format!("{}: {}", d.0, d.2))
        .collect();
    if COLORS.iter().all(|d| get(db, (d.0, d.1)).is_none()) {
        out.extend(COLORS.iter().map(|d| format!("{}: {}", d.0, d.2)));
    }
    // Keep the user's own key bindings; ours come first and so win over catch-all entries.
    let user = get(db, TRANSLATIONS).unwrap_or("#override").trim();
    let (mode, rest) = match user.split_once('\n') {
        _ if !user.starts_with('#') => ("#override", user),
        Some((mode, rest)) => (mode, rest),
        None => (user, ""),
    };
    let all = format!("{mode}\n{KEYS}\n{rest}");
    let escaped = all.trim_end().replace('\\', "\\\\").replace('\n', "\\n");
    out.push(format!("{}: {escaped}", TRANSLATIONS.0));
    out
}

/// Background color of the terminal, to paint the area before xterm does.
pub fn background(db: &Database) -> u32 {
    let hex = |s: &str| (s.len() == 7).then(|| u32::from_str_radix(s.strip_prefix('#')?, 16).ok())?;
    match get(db, (COLORS[0].0, COLORS[0].1)) {
        Some(c) => hex(c).unwrap_or(0),
        // A foreground of the user's own goes with xterm's own background, which is white.
        None if get(db, (COLORS[1].0, COLORS[1].1)).is_some() => 0xffffff,
        None => 0,
    }
}

pub fn command(db: &Database, into: Window, s: &Start) -> Command {
    let mut c = Command::new("xterm");
    c.args(["-name", "xterm", "-into", &into.to_string(), "-u8"]);
    for r in resources(db) {
        c.args(["-xrm", &r]);
    }
    if let Some((w, h)) = s.cells {
        c.args(["-geometry", &format!("{w}x{h}")]);
    }
    if let Some(t) = s.title {
        c.args(["-T", t]);
    }
    if let Some(d) = s.dir {
        c.current_dir(d);
    }
    if !s.run.is_empty() {
        c.arg("-e").args(s.run);
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_resources_win_over_defaults() {
        let r = resources(&Database::new_from_data(b""));
        assert!(r.contains(&"xterm.vt100.faceName: DejaVu Sans Mono".to_string()));
        assert!(r.contains(&"xterm.vt100.background: #000000".to_string()));

        let db = Database::new_from_data(b"XTerm*faceSize: 14\nXTerm*background: #1d1f21\n");
        let r = resources(&db);
        assert!(!r.iter().any(|s| s.contains("faceSize") || s.contains("ground")));
        assert!(r.iter().any(|s| s.contains("faceName")));
        assert_eq!(background(&db), 0x1d1f21);
    }

    #[test]
    fn user_key_bindings_are_kept() {
        let db = Database::new_from_data(b"XTerm*translations: #override \\n <Key>F5: string(\"a\")\n");
        let r = resources(&db);
        let t = r.last().unwrap();
        assert!(t.starts_with("xterm.vt100.translations: #override"), "{t}");
        assert!(t.contains("\\nCtrl Shift <Key>C: copy-selection(CLIPBOARD)\\n"), "{t}");
        assert!(t.ends_with("<Key>F5: string(\"a\")"), "{t}");
        assert!(!t.contains('\n'));
    }

    #[test]
    fn command_line_ends_with_the_program() {
        let run = ["ls".to_string(), "-l".to_string()];
        let c = command(&Database::new_from_data(b""), 77, &Start { run: &run, ..Default::default() });
        let a: Vec<_> = c.get_args().map(|a| a.to_str().unwrap()).collect();
        assert!(a.windows(2).any(|w| w == ["-into", "77"]));
        assert_eq!(a[a.len() - 3..], ["-e", "ls", "-l"]);
    }
}
