//! rterm: tabs in the style of classic Windows NT around xterm, for Raspberry Pi 1.
//!
//! Every tab is a container window with one xterm in it (`xterm -into`). xterm does all of the
//! terminal work; this program only draws the tab bar and acts as a tiny window manager.

mod bar;
mod dialog;
mod draw;
mod proc;
mod x;
mod xterm;

use bar::{Hit, BAR_H};
use dialog::{Ask, Dialog};
use draw::*;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Child;
use std::time::{Duration, Instant};
use x::{Res, X};
use x11rb::connection::Connection;
use x11rb::properties::{WmHints, WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::resource_manager::Database;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::CURRENT_TIME;

/// A Raspberry Pi 1 may need several seconds to start xterm.
const SETTLE_MAX: Duration = Duration::from_secs(15);

const HELP: &str = "\
rterm - terminal bertab di atas xterm / tabbed terminal built on xterm

Usage: rterm [-T TITLE] [-d DIR] [-e COMMAND [ARG...]]

  -T, -title TITLE   title of the first tab
  -d DIR             start in this directory
  -e COMMAND ...     run a command instead of the shell (must come last)
  --help, --version

Keys:
  Ctrl+Shift+T / W            new tab / close tab
  Ctrl+PageUp / PageDown      previous / next tab (also Ctrl+Shift+Tab / Ctrl+Tab)
  Ctrl+Shift+PageUp / PageDown  move the tab
  Alt+1 ... Alt+9             go to a tab
  Ctrl+Shift+C / V            copy / paste
  Ctrl+plus / minus / 0       font size of this tab

Fonts and colors come from xterm's X resources (XTerm*... in ~/.Xresources).";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Cmd {
    New,
    Close,
    /// Select the tab this many places further, wrapping around.
    Step(i32),
    /// Move the active tab this many places.
    Shift(i32),
    Go(usize),
}

const K_TAB: Keysym = 0xff09;
const K_ENTER: Keysym = 0xff0d;
const K_KP_ENTER: Keysym = 0xff8d;
const K_ESC: Keysym = 0xff1b;
const K_PGUP: Keysym = 0xff55;
const K_PGDN: Keysym = 0xff56;
const SHIFT: u16 = 1;
const LOCK: u16 = 2;
const CTRL: u16 = 4;
const ALT: u16 = 8;
const NUM: u16 = 16;

fn shortcuts() -> Vec<(u16, Keysym, Cmd)> {
    let mut v = vec![
        (CTRL | SHIFT, b't' as Keysym, Cmd::New),
        (CTRL | SHIFT, b'w' as Keysym, Cmd::Close),
        (CTRL, K_PGUP, Cmd::Step(-1)),
        (CTRL, K_PGDN, Cmd::Step(1)),
        (CTRL | SHIFT, K_TAB, Cmd::Step(-1)),
        (CTRL, K_TAB, Cmd::Step(1)),
        (CTRL | SHIFT, K_PGUP, Cmd::Shift(-1)),
        (CTRL | SHIFT, K_PGDN, Cmd::Shift(1)),
    ];
    v.extend((0..9).map(|i| (ALT, b'1' as Keysym + i, Cmd::Go(i as usize))));
    v
}

#[derive(Default)]
struct Options {
    title: Option<String>,
    dir: Option<PathBuf>,
    run: Vec<String>,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut o = Options::default();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "-T" | "-title" => o.title = Some(value()?),
            "-d" => {
                let d = PathBuf::from(value()?);
                if !d.is_dir() {
                    return Err(format!("not a directory: {}", d.display()));
                }
                o.dir = Some(d);
            }
            "-e" => {
                o.run = args.by_ref().collect();
                if o.run.is_empty() {
                    return Err("-e needs a command".into());
                }
            }
            _ => return Err(format!("unknown option: {a}")),
        }
    }
    Ok(o)
}

struct Tab {
    /// Our window that holds the xterm.
    frame: Window,
    /// xterm's own window, once it has arrived.
    term: Option<Window>,
    child: Child,
    title: String,
    /// Size last given to the xterm. Hidden tabs are resized only when they are shown.
    fitted: (i32, i32),
    /// Size of the container when the xterm was started, until `settle` is done with it.
    born: Option<((i32, i32), Instant)>,
    /// The user already asked this tab to close.
    closing: bool,
}

struct Term {
    x: X,
    f: Fonts,
    db: Database,
    en: bool,
    win: Window,
    size: (i32, i32),
    mapped: bool,
    focused: bool,
    canvas: Canvas,
    /// What the X server currently shows, so that only changes are sent.
    shown: Canvas,
    tabs: Vec<Tab>,
    active: usize,
    /// The tab being dragged is the active one.
    drag: bool,
    dialog: Option<Dialog>,
    /// Closed xterms that have not been reaped yet.
    dead: Vec<Child>,
    keys: Vec<(Keycode, Keysym)>,
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--help" | "-h" | "-help") => return println!("{HELP}"),
        Some("--version" | "-V" | "-version") => return println!("rterm {}", env!("CARGO_PKG_VERSION")),
        _ => {}
    }
    let o = parse_args(std::env::args().skip(1)).unwrap_or_else(|e| {
        eprintln!("rterm: {e}\n\n{HELP}");
        std::process::exit(2);
    });
    if let Err(e) = Term::new().and_then(|mut t| t.run(&o)) {
        eprintln!("rterm: {e}");
        std::process::exit(1);
    }
}

impl Term {
    fn new() -> Res<Self> {
        let f = Fonts::load()?;
        let x = X::open()?;
        let db = x11rb::resource_manager::new_from_default(&x.conn)?;
        let lang = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            .unwrap_or_default();
        // Replaced by the size of the first xterm. The odd numbers are unlike any real xterm, which
        // lets `settle` recognize them.
        let size = (641, 401);
        let mask = EventMask::EXPOSURE
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::FOCUS_CHANGE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::BUTTON1_MOTION;
        let win = x.window(x.root, Rect::new(0, 0, size.0, size.1), mask, FACE)?;
        let a = &x.a;
        x.set_title(win, "Terminal")?;
        x.set_atoms(win, a.WM_PROTOCOLS, &[a.WM_DELETE_WINDOW])?;
        x.set_cards(win, a._NET_WM_PID, &[std::process::id()])?;
        x.set_cards(win, a._NET_WM_ICON, &icon())?;
        WmHints { input: Some(true), ..Default::default() }.set(&x.conn, win)?;
        let mut t = Term {
            f,
            db,
            en: lang.starts_with("en"),
            win,
            size,
            mapped: false,
            focused: false,
            canvas: Canvas::new(size.0, BAR_H),
            shown: Canvas::new(1, 1),
            tabs: Vec::new(),
            active: 0,
            drag: false,
            dialog: None,
            dead: Vec::new(),
            keys: Vec::new(),
            x,
        };
        t.load_keys()?;
        Ok(t)
    }

    fn tr(&self, id: &'static str, en: &'static str) -> &'static str {
        if self.en { en } else { id }
    }

    /// Read the keyboard map and claim our shortcuts before xterm sees them.
    fn load_keys(&mut self) -> Res<()> {
        let c = &self.x.conn;
        let (min, max) = (c.setup().min_keycode, c.setup().max_keycode);
        let m = c.get_keyboard_mapping(min, max - min + 1)?.reply()?;
        let per = m.keysyms_per_keycode.max(1) as usize;
        self.keys = m.keysyms.chunks(per).zip(min..=max).map(|(s, k)| (k, s[0])).collect();
        c.ungrab_key(0u8, self.win, ModMask::ANY)?;
        for (mods, sym, _) in shortcuts() {
            for &(code, _) in self.keys.iter().filter(|k| k.1 == sym) {
                // Caps Lock and Num Lock must not matter.
                for lock in [0, LOCK, NUM, LOCK | NUM] {
                    let m = ModMask::from(mods | lock);
                    c.grab_key(false, self.win, m, code, GrabMode::ASYNC, GrabMode::ASYNC)?;
                }
            }
        }
        Ok(())
    }

    fn sym(&self, code: Keycode) -> Keysym {
        self.keys.iter().find(|k| k.0 == code).map_or(0, |k| k.1)
    }

    fn run(&mut self, o: &Options) -> Res<()> {
        self.open(o.title.as_deref(), o.dir.clone(), &o.run)?;
        let mut next = None;
        while !self.tabs.is_empty() {
            // Drain everything first so that a burst of resizes costs one redraw.
            while let Some(ev) = match next.take() {
                Some(ev) => Some(ev),
                None => self.x.conn.poll_for_event()?,
            } {
                self.event(ev)?;
            }
            self.reap()?;
            self.settle();
            self.fit(false)?;
            self.draw()?;
            self.x.conn.flush()?;
            // Waiting for replies above may have queued events that poll() cannot see.
            next = self.x.conn.poll_for_event()?;
            if next.is_none() && !self.tabs.is_empty() {
                self.wait()?;
            }
        }
        Ok(())
    }

    fn wait(&self) -> Res<()> {
        // Only an xterm without a window, or one already gone, can change without an X event.
        let ms = if self.tabs.iter().any(|t| t.term.is_some() && t.born.is_some()) {
            50
        } else if !self.dead.is_empty() || self.tabs.iter().any(|t| t.term.is_none()) {
            200
        } else {
            -1
        };
        let mut p = libc::pollfd { fd: self.x.conn.stream().as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd is passed.
        if unsafe { libc::poll(&mut p, 1, ms) } < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() != std::io::ErrorKind::Interrupted {
                return Err(e.into());
            }
        }
        Ok(())
    }

    fn reap(&mut self) -> Res<()> {
        self.dead.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        while let Some(i) =
            self.tabs.iter_mut().position(|t| t.term.is_none() && !matches!(t.child.try_wait(), Ok(None)))
        {
            if !self.mapped {
                return Err("xterm ended before its window appeared".into());
            }
            self.remove(i)?;
        }
        Ok(())
    }

    /// Shortly after it starts, xterm assumes the size that its container had before, even if both
    /// have been resized since. Wait until that has happened and then repeat the right size.
    fn settle(&mut self) {
        for t in self.tabs.iter_mut().filter(|t| t.term.is_some()) {
            let Some((size, start)) = t.born else { continue };
            if proc::pixels(t.child.id()) == Some(size) || start.elapsed() > SETTLE_MAX {
                t.born = None;
                if t.fitted != size {
                    t.fitted = (0, 0);
                }
            }
        }
    }

    /// Open a tab at the end and select it.
    fn open(&mut self, title: Option<&str>, dir: Option<PathBuf>, run: &[String]) -> Res<()> {
        let size = (self.size.0, self.term_h());
        let r = Rect::new(0, BAR_H, size.0, size.1);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        let frame = self.x.window(self.win, r, mask, xterm::background(&self.db))?;
        // xterm looks the window up through its own connection.
        self.x.conn.sync()?;
        let named = title.is_some() || run.is_empty();
        let title = match title {
            Some(t) => t.to_string(),
            // Without -T, xterm names the window after the command.
            None if !run.is_empty() => run[0].clone(),
            None => "Terminal".into(),
        };
        let cells = self.cells();
        let start = xterm::Start { title: named.then_some(&title), dir: dir.as_deref(), run, cells };
        let mut c = xterm::command(&self.db, frame, &start);
        // SAFETY: prctl is async-signal-safe and touches no memory of ours.
        unsafe {
            c.pre_exec(|| {
                // Without this, xterm could outlive a crashed rterm as an invisible process.
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong);
                Ok(())
            });
        }
        let child = match c.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.x.conn.destroy_window(frame)?;
                let e = format!("cannot start xterm: {e} (Alpine: apk add xterm)");
                if self.tabs.is_empty() {
                    return Err(e.into());
                }
                eprintln!("rterm: {e}");
                return Ok(());
            }
        };
        self.tabs.push(Tab { frame, term: None, child, title, fitted: (0, 0), born: Some((size, Instant::now())), closing: false });
        self.select(self.tabs.len() - 1)
    }

    fn new_tab(&mut self) -> Res<()> {
        let dir = self.tabs.get(self.active).and_then(|t| proc::cwd(t.child.id()));
        self.open(None, dir, &[])
    }

    fn term_h(&self) -> i32 {
        (self.size.1 - BAR_H).max(1)
    }

    fn hints(&self) -> Option<WmSizeHints> {
        let win = self.tabs.get(self.active)?.term?;
        WmSizeHints::get_normal_hints(&self.x.conn, win).ok()?.reply().ok()?
    }

    /// Columns and rows that fit in the window now, taken from the active xterm.
    fn cells(&self) -> Option<(i32, i32)> {
        let h = self.hints()?;
        let ((bw, bh), (iw, ih)) = (h.base_size?, h.size_increment?);
        (iw > 0 && ih > 0).then(|| (((self.size.0 - bw) / iw).max(1), ((self.term_h() - bh) / ih).max(1)))
    }

    /// Let the window manager resize in whole characters, like it does for xterm itself.
    /// This is done once: IceWM shrinks a window whose character size changes, so following
    /// the font size of each tab would make the window smaller step by step.
    fn publish_hints(&self) -> Res<()> {
        let Some(h) = self.hints() else { return Ok(()) };
        let up = |s: Option<(i32, i32)>| s.map(|(w, h)| (w, h + BAR_H));
        WmSizeHints {
            size: Some((WmSizeHintsSpecification::ProgramSpecified, self.size.0, self.size.1)),
            min_size: up(h.min_size),
            base_size: up(h.base_size),
            size_increment: h.size_increment,
            ..Default::default()
        }
        .set_normal_hints(&self.x.conn, self.win)?;
        Ok(())
    }

    /// Give the active xterm the whole area below the bar.
    fn fit(&mut self, force: bool) -> Res<()> {
        let size = (self.size.0, self.term_h());
        let Some(t) = self.tabs.get_mut(self.active) else { return Ok(()) };
        if t.fitted == size && !force {
            return Ok(());
        }
        let full = |y| ConfigureWindowAux::new().x(0).y(y).width(size.0 as u32).height(size.1 as u32);
        self.x.conn.configure_window(t.frame, &full(BAR_H))?;
        let Some(w) = t.term else { return Ok(()) };
        if t.fitted == (0, 0) {
            // xterm ignores a size that it already has, so make sure that there is a change.
            let nudge = ConfigureWindowAux::new().height(size.1 as u32 + 1);
            self.x.conn.configure_window(w, &nudge)?;
        }
        t.fitted = size;
        self.x.conn.configure_window(w, &full(0).border_width(0))?;
        // If nothing changed the server stays silent, but xterm waits for an answer.
        let ev = ConfigureNotifyEvent {
            response_type: CONFIGURE_NOTIFY_EVENT,
            sequence: 0,
            event: w,
            window: w,
            above_sibling: x11rb::NONE,
            x: 0,
            y: 0,
            width: size.0 as u16,
            height: size.1 as u16,
            border_width: 0,
            override_redirect: false,
        };
        self.x.conn.send_event(false, w, EventMask::STRUCTURE_NOTIFY, ev)?;
        Ok(())
    }

    fn select(&mut self, i: usize) -> Res<()> {
        let old = self.tabs.get(self.active).map(|t| t.frame);
        self.active = i;
        // Resize before showing, so that the old size never flashes up.
        self.fit(false)?;
        let new = self.tabs[i].frame;
        self.x.conn.map_window(new)?;
        self.focus()?;
        // Hidden xterms are unmapped: the server then drops their drawing at no cost.
        if let Some(o) = old.filter(|&o| o != new) {
            self.x.conn.unmap_window(o)?;
        }
        Ok(())
    }

    /// Hand the keyboard to the active xterm while our window has the focus.
    fn focus(&self) -> Res<()> {
        if self.focused {
            let to = self.tabs.get(self.active).and_then(|t| t.term).unwrap_or(self.win);
            self.x.conn.set_input_focus(InputFocus::PARENT, to, CURRENT_TIME)?;
        }
        Ok(())
    }

    fn remove(&mut self, i: usize) -> Res<()> {
        let t = self.tabs.remove(i);
        self.x.conn.destroy_window(t.frame)?;
        if self.dialog.as_ref().is_some_and(|d| d.ask == Ask::Tab(t.frame)) {
            self.close_dialog()?;
        }
        self.dead.push(t.child);
        self.drag = false;
        if i < self.active {
            self.active -= 1;
        } else if i == self.active && !self.tabs.is_empty() {
            self.select(i.min(self.tabs.len() - 1))?;
        }
        Ok(())
    }

    fn ask(&mut self, ask: Ask, text: &str) -> Res<()> {
        self.close_dialog()?;
        let p = self.x.conn.translate_coordinates(self.win, self.x.root, 0, 0)?.reply()?;
        let at = Rect::new(p.dst_x as i32, p.dst_y as i32, self.size.0, self.size.1);
        let labels = [self.tr("Tutup", "Close"), self.tr("Batal", "Cancel")];
        self.dialog = Some(Dialog::open(&self.x, &mut self.f, self.win, at, ask, text, labels)?);
        Ok(())
    }

    fn close_dialog(&mut self) -> Res<()> {
        if let Some(d) = self.dialog.take() {
            self.x.conn.destroy_window(d.win)?;
        }
        Ok(())
    }

    /// Close a tab, asking first if a program is running in it.
    fn close(&mut self, i: usize) -> Res<()> {
        let Some(t) = self.tabs.get(i) else { return Ok(()) };
        if !t.closing {
            if let Some(p) = proc::busy(t.child.id()) {
                let frame = t.frame;
                let text = format!("{p} {}", self.tr("masih berjalan. Tutup tab ini?", "is still running. Close this tab?"));
                return self.ask(Ask::Tab(frame), &text);
            }
        }
        self.kill(i)
    }

    fn kill(&mut self, i: usize) -> Res<()> {
        let t = &mut self.tabs[i];
        match t.term {
            Some(w) if !t.closing => self.x.delete(w)?,
            // It did not react the first time, or it has no window yet.
            _ => t.child.kill()?,
        }
        t.closing = true;
        Ok(())
    }

    fn close_all(&mut self) -> Res<()> {
        let n = self.tabs.len();
        let busy = self.tabs.iter().any(|t| !t.closing && proc::busy(t.child.id()).is_some());
        if n > 1 || busy {
            let text = match n {
                1 => self.tr("Program masih berjalan. Tutup terminal?", "A program is still running. Close the terminal?").into(),
                _ => format!("{} {n} {}", self.tr("Tutup", "Close"), self.tr("tab sekaligus?", "tabs at once?")),
            };
            return self.ask(Ask::All, &text);
        }
        self.kill_all()
    }

    fn kill_all(&mut self) -> Res<()> {
        (0..self.tabs.len()).try_for_each(|i| self.kill(i))
    }

    fn answer(&mut self, yes: bool) -> Res<()> {
        let Some(ask) = self.dialog.as_ref().map(|d| d.ask) else { return Ok(()) };
        self.close_dialog()?;
        match ask {
            _ if !yes => Ok(()),
            Ask::All => self.kill_all(),
            Ask::Tab(f) => match self.tabs.iter().position(|t| t.frame == f) {
                Some(i) => self.kill(i),
                None => Ok(()),
            },
        }
    }

    fn command(&mut self, c: Cmd) -> Res<()> {
        let n = self.tabs.len() as i32;
        let at = |d: i32| (self.active as i32 + d).rem_euclid(n) as usize;
        match c {
            Cmd::New => self.new_tab(),
            Cmd::Close => self.close(self.active),
            Cmd::Step(d) => self.select(at(d)),
            Cmd::Shift(d) => {
                let to = (self.active as i32 + d).clamp(0, n - 1) as usize;
                self.move_to(to);
                Ok(())
            }
            Cmd::Go(i) if i < self.tabs.len() => self.select(i),
            Cmd::Go(_) => Ok(()),
        }
    }

    /// Move the active tab to another place in the bar.
    fn move_to(&mut self, to: usize) {
        let t = self.tabs.remove(self.active);
        self.tabs.insert(to, t);
        self.active = to;
    }

    fn tab_of(&mut self, frame: Window) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.frame == frame)
    }

    /// An xterm has put its window into one of our containers.
    fn embed(&mut self, frame: Window, term: Window) -> Res<()> {
        let Some(t) = self.tab_of(frame).filter(|t| t.term.is_none()) else { return Ok(()) };
        t.term = Some(term);
        let mask = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        self.x.conn.change_window_attributes(term, &mask)?;
        self.retitle(term);
        if !self.mapped {
            // The first xterm decides how big the window is: 80x24, or what the user configured.
            let g = self.x.conn.get_geometry(term)?.reply()?;
            let s = self.x.conn.get_geometry(self.x.root)?.reply()?;
            self.size = (g.width.min(s.width) as i32, (g.height as i32 + BAR_H).min(s.height as i32));
            let size = ConfigureWindowAux::new().width(self.size.0 as u32).height(self.size.1 as u32);
            self.x.conn.configure_window(self.win, &size)?;
            self.publish_hints()?;
            self.x.conn.map_window(self.win)?;
            self.mapped = true;
        }
        Ok(())
    }

    fn retitle(&mut self, term: Window) {
        if let Some(s) = self.x.title(term) {
            if let Some(t) = self.tabs.iter_mut().find(|t| t.term == Some(term)) {
                t.title = s;
            }
        }
    }

    fn event(&mut self, ev: Event) -> Res<()> {
        match ev {
            Event::Expose(e) if e.count == 0 => {
                if e.window == self.win {
                    self.shown = Canvas::new(1, 1);
                } else if let Some(d) = self.dialog.as_ref().filter(|d| d.win == e.window) {
                    d.expose(&self.x)?;
                }
            }
            Event::ConfigureNotify(e) if e.window == self.win => {
                self.size = (e.width as i32, e.height as i32);
            }
            Event::ReparentNotify(e) if e.event == e.parent => self.embed(e.event, e.window)?,
            Event::MapRequest(e) => {
                self.x.conn.map_window(e.window)?;
                if self.tabs.get(self.active).is_some_and(|t| t.frame == e.parent) {
                    self.fit(true)?;
                    self.focus()?;
                }
            }
            // A new font size makes xterm ask for another size; the window stays as it is.
            Event::ConfigureRequest(e) => {
                if self.tabs.get(self.active).is_some_and(|t| t.frame == e.parent) {
                    self.fit(true)?;
                }
            }
            Event::DestroyNotify(e) => {
                if let Some(i) = self.tabs.iter().position(|t| t.frame == e.event && t.term == Some(e.window)) {
                    self.remove(i)?;
                }
            }
            Event::PropertyNotify(e) => {
                if e.atom == self.x.a._NET_WM_NAME || e.atom == u32::from(AtomEnum::WM_NAME) {
                    self.retitle(e.window);
                }
            }
            Event::FocusIn(e) if e.event == self.win => self.focus_in(e)?,
            Event::FocusOut(e) if e.event == self.win => {
                let left = !matches!(e.detail, NotifyDetail::INFERIOR | NotifyDetail::POINTER);
                if left && !matches!(e.mode, NotifyMode::GRAB | NotifyMode::UNGRAB) {
                    self.focused = false;
                }
            }
            Event::MappingNotify(e) if e.request != Mapping::POINTER => self.load_keys()?,
            Event::KeyPress(e) => self.key(e)?,
            Event::ButtonPress(e) => self.press(e)?,
            Event::ButtonRelease(e) if e.detail == 1 => self.drag = false,
            Event::MotionNotify(e) if self.drag => {
                if let Hit::Tab(i) | Hit::Close(i) =
                    bar::hit(self.size.0, self.tabs.len(), e.event_x as i32, e.event_y as i32)
                {
                    self.move_to(i);
                }
            }
            Event::ClientMessage(e) if e.data.as_data32()[0] == self.x.a.WM_DELETE_WINDOW => {
                if e.window == self.win {
                    self.close_all()?;
                } else {
                    self.close_dialog()?;
                }
            }
            // Windows can vanish between an event and our request about them.
            _ => {}
        }
        Ok(())
    }

    fn focus_in(&mut self, e: FocusInEvent) -> Res<()> {
        if matches!(e.mode, NotifyMode::GRAB | NotifyMode::UNGRAB) || e.detail == NotifyDetail::POINTER {
            return Ok(());
        }
        self.focused = true;
        // The "virtual" kinds mean that the focus is already on a window inside ours.
        if matches!(e.detail, NotifyDetail::ANCESTOR | NotifyDetail::NONLINEAR | NotifyDetail::INFERIOR)
            && self.tabs.get(self.active).is_some_and(|t| t.term.is_some())
        {
            self.focus()?;
        }
        Ok(())
    }

    fn key(&mut self, e: KeyPressEvent) -> Res<()> {
        let sym = self.sym(e.detail);
        if self.dialog.is_some() {
            return match sym {
                K_ENTER | K_KP_ENTER => self.answer(true),
                K_ESC => self.answer(false),
                _ => Ok(()),
            };
        }
        let mods = u16::from(e.state) & (SHIFT | CTRL | ALT);
        match shortcuts().into_iter().find(|s| s.0 == mods && s.1 == sym) {
            Some(s) => self.command(s.2),
            None => Ok(()),
        }
    }

    fn press(&mut self, e: ButtonPressEvent) -> Res<()> {
        let (x, y) = (e.event_x as i32, e.event_y as i32);
        if let Some(d) = &self.dialog {
            let hit = if e.event == d.win && e.detail == 1 { d.click(x, y) } else { None };
            return hit.map_or(Ok(()), |yes| self.answer(yes));
        }
        match (e.detail, bar::hit(self.size.0, self.tabs.len(), x, y)) {
            (1, Hit::Tab(i)) => {
                self.drag = true;
                self.select(i)
            }
            (1, Hit::Plus) => self.new_tab(),
            (1, Hit::Close(i)) | (2, Hit::Tab(i) | Hit::Close(i)) => self.close(i),
            (4, _) => self.command(Cmd::Step(-1)),
            (5, _) => self.command(Cmd::Step(1)),
            _ => Ok(()),
        }
    }

    fn draw(&mut self) -> Res<()> {
        if !self.mapped || self.tabs.is_empty() {
            return Ok(());
        }
        if self.canvas.w != self.size.0 {
            self.canvas = Canvas::new(self.size.0, BAR_H);
        }
        let titles: Vec<&str> = self.tabs.iter().map(|t| t.title.as_str()).collect();
        bar::draw(&mut self.canvas, &mut self.f, &titles, self.active);
        if self.canvas.w == self.shown.w && self.canvas.px == self.shown.px {
            return Ok(());
        }
        self.x.put(self.win, &self.canvas, Rect::new(0, 0, self.canvas.w, BAR_H))?;
        self.shown = self.canvas.clone();
        // The bar changes whenever the title does.
        let title = titles[self.active];
        let full = if title.starts_with("Terminal") { title.into() } else { format!("{title} - Terminal") };
        self.x.set_title(self.win, &full)
    }
}

/// The terminal picture that rdesk also uses, as _NET_WM_ICON data.
fn icon() -> Vec<u32> {
    const ART: [&str; 16] = [
        "                ", "gggggggggggggggg", "gwwwwwwwwwwwwwc#", "gwbbbbbbbbbcbcc#",
        "gw############c#", "gw#w##########c#", "gw##w#########c#", "gw###w########c#",
        "gw##w#########c#", "gw#w##wwww####c#", "gw############c#", "gw############c#",
        "gcccccccccccccc#", "################", "                ", "                ",
    ];
    let color = |b| match b {
        b'g' => 0xff000000 | SHADOW,
        b'w' => 0xff000000 | LIGHT,
        b'c' => 0xff000000 | FACE,
        b'b' => 0xff000080,
        b'#' => 0xff000000,
        _ => 0,
    };
    [16, 16].into_iter().chain(ART.iter().flat_map(|r| r.bytes()).map(color)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Result<Options, String> {
        parse_args(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn options_after_e_belong_to_the_command() {
        let o = args(&["-T", "x", "-d", "/", "-e", "ls", "-T"]).unwrap();
        assert_eq!((o.title.as_deref(), o.run.len()), (Some("x"), 2));
        assert!(args(&["-e"]).is_err());
        assert!(args(&["-T"]).is_err());
        assert!(args(&["-d", "/nope"]).is_err());
        assert!(args(&["--nope"]).is_err());
    }

    #[test]
    fn icon_has_the_promised_size() {
        assert_eq!(icon().len(), 2 + 16 * 16);
    }
}
