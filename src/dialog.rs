//! Confirmation before programs that are still running get closed.

use crate::draw::*;
use crate::x::{Res, X};
use x11rb::properties::{WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::xproto::*;

const H: i32 = 96;

/// What the user is asked to confirm.
#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    /// Close the tab with this container window.
    Tab(Window),
    All,
}

pub struct Dialog {
    pub win: Window,
    pub ask: Ask,
    canvas: Canvas,
}

fn button(w: i32, i: i32) -> Rect {
    Rect::new(w / 2 - 82 + 88 * i, H - 34, 76, 24)
}

impl Dialog {
    /// `owner` is the terminal window at `at` (root position and size).
    pub fn open(x: &X, f: &mut Fonts, owner: Window, at: Rect, ask: Ask, text: &str, labels: [&str; 2]) -> Res<Self> {
        let w = (f.width(text, false) + 68).max(240);
        let r = Rect::new((at.x + (at.w - w) / 2).max(0), (at.y + (at.h - H) / 3).max(0), w, H);
        let win = x.window(x.root, r, EventMask::BUTTON_PRESS | EventMask::KEY_PRESS | EventMask::EXPOSURE, FACE)?;
        x.set_title(win, "Ruztpi Terminal")?;
        x.set_atoms(win, x.a._NET_WM_WINDOW_TYPE, &[x.a._NET_WM_WINDOW_TYPE_DIALOG])?;
        x.set_atoms(win, x.a._NET_WM_STATE, &[x.a._NET_WM_STATE_MODAL])?;
        x.set_atoms(win, x.a.WM_PROTOCOLS, &[x.a.WM_DELETE_WINDOW])?;
        x.set_transient(win, owner)?;
        let size = Some((w, H));
        let pos = Some((WmSizeHintsSpecification::ProgramSpecified, r.x, r.y));
        WmSizeHints { min_size: size, max_size: size, position: pos, ..Default::default() }
            .set_normal_hints(&x.conn, win)?;

        let mut c = Canvas::new(w, H);
        const WARN: [&str; 15] = [
            "       ##       ", "      #yy#      ", "      #yy#      ", "     #yyyy#     ", "     #y##y#     ",
            "    #yy##yy#    ", "    #yy##yy#    ", "   #yyy##yyy#   ", "   #yyy##yyy#   ", "  #yyyyyyyyyy#  ",
            "  #yyyy##yyyy#  ", " #yyyyy##yyyyy# ", " #yyyyyyyyyyyy# ", "#yyyyyyyyyyyyyy#", "################",
        ];
        c.art(20, 19, &WARN, &[(b'#', DARK), (b'y', 0xffff00)]);
        f.text(&mut c, 48, 20, text, false, DARK);
        for (i, l) in labels.iter().enumerate() {
            let b = button(w, i as i32);
            if i == 0 {
                // The default button has an extra black frame.
                c.fill(Rect::new(b.x - 1, b.y - 1, b.w + 2, b.h + 2), DARK);
                c.fill(b, FACE);
            }
            c.raised(b);
            let tw = f.width(l, false);
            f.text(&mut c, b.x + (b.w - tw) / 2, b.y + 5, l, false, DARK);
        }
        x.conn.map_window(win)?;
        Ok(Dialog { win, ask, canvas: c })
    }

    pub fn expose(&self, x: &X) -> Res<()> {
        x.put(self.win, &self.canvas, Rect::new(0, 0, self.canvas.w, H))
    }

    /// Some(true) for the OK button, Some(false) for Cancel.
    pub fn click(&self, px: i32, py: i32) -> Option<bool> {
        (0..2).find(|&i| button(self.canvas.w, i).contains(px, py)).map(|i| i == 0)
    }
}
