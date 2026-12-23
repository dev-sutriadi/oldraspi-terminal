//! Thin helpers over the X11 connection.

use crate::draw::{Canvas, Rect};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        UTF8_STRING,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        _NET_WM_ICON,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_MODAL,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DIALOG,
    }
}

pub struct X {
    pub conn: RustConnection,
    pub root: Window,
    pub a: Atoms,
    gc: Gcontext,
    depth: u8,
    bytes: usize,
    masks: [u32; 3],
}

impl X {
    pub fn open() -> Res<Self> {
        let (conn, n) = RustConnection::connect(None)?;
        let s = &conn.setup().roots[n];
        let (root, depth, visual) = (s.root, s.root_depth, s.root_visual);
        let masks = s
            .allowed_depths
            .iter()
            .flat_map(|d| &d.visuals)
            .find(|v| v.visual_id == visual && v.class == VisualClass::TRUE_COLOR)
            .map(|v| [v.red_mask, v.green_mask, v.blue_mask])
            .ok_or("a TrueColor display is required")?;
        let bytes = conn
            .setup()
            .pixmap_formats
            .iter()
            .find(|f| f.depth == depth)
            .map_or(4, |f| f.bits_per_pixel as usize / 8);
        if bytes != 2 && bytes != 4 {
            return Err(format!("unsupported display depth: {depth}").into());
        }
        let a = Atoms::new(&conn)?.reply()?;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, root, &CreateGCAux::new().graphics_exposures(0))?;
        Ok(X { conn, root, a, gc, depth, bytes, masks })
    }

    pub fn window(&self, parent: Window, r: Rect, mask: EventMask, bg: u32) -> Res<Window> {
        let win = self.conn.generate_id()?;
        self.conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            win,
            parent,
            r.x as i16,
            r.y as i16,
            r.w as u16,
            r.h as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().background_pixel(self.pixel(bg)).event_mask(mask),
        )?;
        if parent == self.root {
            self.conn.change_property8(
                PropMode::REPLACE,
                win,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                b"rterm\0Rterm\0",
            )?;
        }
        Ok(win)
    }

    pub fn set_transient(&self, win: Window, owner: Window) -> Res<()> {
        self.conn.change_property32(PropMode::REPLACE, win, AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW, &[owner])?;
        Ok(())
    }

    pub fn set_atoms(&self, win: Window, prop: Atom, v: &[Atom]) -> Res<()> {
        self.conn.change_property32(PropMode::REPLACE, win, prop, AtomEnum::ATOM, v)?;
        Ok(())
    }

    pub fn set_cards(&self, win: Window, prop: Atom, v: &[u32]) -> Res<()> {
        self.conn.change_property32(PropMode::REPLACE, win, prop, AtomEnum::CARDINAL, v)?;
        Ok(())
    }

    pub fn set_title(&self, win: Window, s: &str) -> Res<()> {
        let c = &self.conn;
        c.change_property8(PropMode::REPLACE, win, self.a._NET_WM_NAME, self.a.UTF8_STRING, s.as_bytes())?;
        c.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, s.as_bytes())?;
        Ok(())
    }

    /// Send part of a canvas to a window.
    pub fn put(&self, win: Window, c: &Canvas, r: Rect) -> Res<()> {
        let stride = (r.w as usize * self.bytes).div_ceil(4) * 4;
        // Stay below the 256 KiB core request limit.
        let max_rows = (65536 / stride).max(1) as i32;
        let mut y = r.y;
        while y < r.y + r.h {
            let rows = max_rows.min(r.y + r.h - y);
            let mut buf = Vec::with_capacity(stride * rows as usize);
            for j in y..y + rows {
                let i = (j * c.w + r.x) as usize;
                for &p in &c.px[i..i + r.w as usize] {
                    let v = self.pixel(p).to_le_bytes();
                    buf.extend_from_slice(&v[..self.bytes]);
                }
                buf.resize(buf.len().div_ceil(4) * 4, 0);
            }
            self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                win,
                self.gc,
                r.w as u16,
                rows as u16,
                r.x as i16,
                y as i16,
                0,
                self.depth,
                &buf,
            )?;
            y += rows;
        }
        Ok(())
    }

    fn pixel(&self, p: u32) -> u32 {
        if self.masks == [0xff0000, 0xff00, 0xff] {
            return p;
        }
        let ch = |v: u32, m: u32| (v >> (8 - m.count_ones().min(8))) << m.trailing_zeros();
        ch(p >> 16 & 255, self.masks[0]) | ch(p >> 8 & 255, self.masks[1]) | ch(p & 255, self.masks[2])
    }

    /// Ask a client window to close itself.
    pub fn delete(&self, win: Window) -> Res<()> {
        let data = [self.a.WM_DELETE_WINDOW, x11rb::CURRENT_TIME, 0, 0, 0];
        let ev = ClientMessageEvent::new(32, win, self.a.WM_PROTOCOLS, data);
        self.conn.send_event(false, win, EventMask::NO_EVENT, ev)?;
        Ok(())
    }

    fn prop(&self, win: Window, p: impl Into<Atom>, off: u32, len: u32) -> Option<GetPropertyReply> {
        self.conn.get_property(false, win, p, AtomEnum::ANY, off, len).ok()?.reply().ok()
    }

    pub fn title(&self, win: Window) -> Option<String> {
        let get = |p: Atom| {
            let r = self.prop(win, p, 0, 256)?;
            let s = if r.type_ == u32::from(AtomEnum::STRING) {
                // STRING is Latin-1.
                r.value.iter().map(|&b| b as char).collect()
            } else {
                String::from_utf8_lossy(&r.value).into_owned()
            };
            let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
            (!s.trim().is_empty()).then_some(s)
        };
        get(self.a._NET_WM_NAME)
            .or_else(|| get(AtomEnum::WM_NAME.into()))
    }
}
