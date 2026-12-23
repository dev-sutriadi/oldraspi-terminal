//! What runs inside an xterm, read from /proc only when it is needed.

use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

#[derive(Debug, PartialEq)]
struct Stat {
    ppid: u32,
    pgrp: i32,
    /// Device number of the controlling terminal.
    tty: u32,
    /// Foreground process group of the controlling terminal.
    tpgid: i32,
}

fn parse(stat: &str) -> Option<Stat> {
    // The command name may itself contain spaces and parentheses.
    let f: Vec<&str> = stat[stat.rfind(')')? + 1..].split_whitespace().collect();
    Some(Stat {
        ppid: f.get(1)?.parse().ok()?,
        pgrp: f.get(2)?.parse().ok()?,
        tty: f.get(4)?.parse().ok()?,
        tpgid: f.get(5)?.parse().ok()?,
    })
}

/// The process that `xterm` started: a shell, or the command given with -e.
fn child(xterm: u32) -> Option<(u32, Stat)> {
    fs::read_dir("/proc").ok()?.flatten().find_map(|e| {
        let pid: u32 = e.file_name().to_str()?.parse().ok()?;
        let s = parse(&String::from_utf8_lossy(&fs::read(e.path().join("stat")).ok()?))?;
        (s.ppid == xterm).then_some((pid, s))
    })
}

/// Current directory of the shell in `xterm`.
pub fn cwd(xterm: u32) -> Option<PathBuf> {
    let dir = fs::read_link(format!("/proc/{}/cwd", child(xterm)?.0)).ok()?;
    dir.is_dir().then_some(dir)
}

/// Name of the program running in the foreground of the shell in `xterm`, if any.
pub fn busy(xterm: u32) -> Option<String> {
    let (_, s) = child(xterm)?;
    if s.tpgid <= 0 || s.tpgid == s.pgrp {
        return None;
    }
    let comm = fs::read(format!("/proc/{}/comm", s.tpgid)).unwrap_or_default();
    let name = String::from_utf8_lossy(&comm).trim().to_string();
    Some(if name.is_empty() { "?".into() } else { name })
}

/// Size in pixels that `xterm` has reported to its terminal device.
pub fn pixels(xterm: u32) -> Option<(i32, i32)> {
    let (_, s) = child(xterm)?;
    let minor = s.tty & 0xff | s.tty >> 12 & 0xfff00;
    let pts = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
        .open(format!("/dev/pts/{minor}"))
        .ok()?;
    let mut w = libc::winsize { ws_row: 0, ws_col: 0, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: TIOCGWINSZ fills in the winsize it is given.
    let r = unsafe { libc::ioctl(pts.as_raw_fd(), libc::TIOCGWINSZ, &mut w) };
    (r == 0).then_some((w.ws_xpixel as i32, w.ws_ypixel as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_with_odd_command_name() {
        let s = parse("42 (a b) c) S 7 42 42 34816 99 4194304 0").unwrap();
        assert_eq!(s, Stat { ppid: 7, pgrp: 42, tty: 34816, tpgid: 99 });
        assert_eq!(parse("42 (x"), None);
        assert_eq!(parse("42 (x) S 1"), None);
    }

    #[test]
    fn finds_a_real_child() {
        let mut c = std::process::Command::new("sleep").arg("5").current_dir("/").spawn().unwrap();
        assert!(child(std::process::id()).is_some());
        c.kill().unwrap();
        c.wait().unwrap();
    }
}
