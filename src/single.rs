//! Satu jendela per pengguna: berkas dari peluncuran berikutnya dibuka sebagai tab baru.
//!
//! Instance pertama memegang selection X11 `_RPAD_INSTANCE_<uid>`. Instance berikutnya menambahkan
//! jalur berkas (dipisah NUL) ke properti `_RPAD_OPEN` di jendela pemegang, menunggu properti itu
//! diambil, lalu keluar. Nama selection memuat uid, jadi `sudo rpad` tidak menitipkan berkas ke
//! jendela milik pengguna lain.
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

pub struct Instance {
    selection: Atom,
    pub prop: Atom,
}

type Res<T> = Result<T, Box<dyn std::error::Error>>;

impl Instance {
    pub fn new(conn: &impl Connection) -> Res<Instance> {
        let uid = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0);
        let name = format!("_RPAD_INSTANCE_{uid}");
        Ok(Instance {
            selection: conn.intern_atom(false, name.as_bytes())?.reply()?.atom,
            prop: conn.intern_atom(false, b"_RPAD_OPEN")?.reply()?.atom,
        })
    }

    /// Serahkan `files` ke jendela yang sudah ada. `true` bila sudah diambil (proses ini boleh keluar).
    /// Bila belum ada pemegang, `win` menjadi pemegang.
    pub fn hand_off(&self, conn: &impl Connection, win: Window, files: &[PathBuf]) -> Res<bool> {
        // Server dikunci agar dua peluncuran serentak tidak sama-sama menjadi pemegang.
        conn.grab_server()?;
        let owner = conn.get_selection_owner(self.selection)?.reply().map(|r| r.owner);
        if matches!(owner, Ok(NONE)) {
            conn.set_selection_owner(win, self.selection, CURRENT_TIME)?;
        }
        conn.ungrab_server()?;
        conn.flush()?;
        let owner = owner?;
        if owner == NONE || files.is_empty() {
            return Ok(false);
        }
        let cwd = std::env::current_dir().unwrap_or_default();
        let mut data = Vec::new();
        for f in files {
            data.extend_from_slice(cwd.join(f).as_os_str().as_bytes());
            data.push(0);
        }
        // check(): galat bila jendela pemegang baru saja ditutup.
        if conn.change_property8(PropMode::APPEND, owner, self.prop, AtomEnum::STRING, &data)?.check().is_err() {
            return Ok(false);
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            match conn.get_property(false, owner, self.prop, AtomEnum::ANY, 0, 0)?.reply() {
                Ok(r) if r.type_ == NONE => return Ok(true),
                Ok(_) => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => return Ok(false),
            }
        }
        // Pemegang macet: tarik kembali titipan lalu buka jendela sendiri.
        conn.delete_property(owner, self.prop)?;
        conn.flush()?;
        Ok(false)
    }

    /// Jendela yang terakhir difokus menerima berkas berikutnya.
    pub fn claim(&self, conn: &impl Connection, win: Window) -> Res<()> {
        conn.set_selection_owner(win, self.selection, CURRENT_TIME)?;
        Ok(())
    }

    /// Ambil (dan hapus) jalur yang dititipkan ke `win`.
    pub fn take(&self, conn: &impl Connection, win: Window) -> Res<Vec<PathBuf>> {
        let r = conn.get_property(true, win, self.prop, AtomEnum::ANY, 0, u32::MAX / 4)?.reply()?;
        Ok(r.value.split(|&b| b == 0).filter(|s| !s.is_empty()).map(|s| PathBuf::from(OsString::from_vec(s.to_vec()))).collect())
    }
}

/// Angkat jendela ke depan dan minta fokus dari window manager.
pub fn raise(conn: &impl Connection, root: Window, win: Window) -> Res<()> {
    let active = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW")?.reply()?.atom;
    conn.map_window(win)?;
    conn.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
    // Sumber 2 (pager): permintaan datang atas tindakan pengguna di aplikasi lain.
    let ev = ClientMessageEvent::new(32, win, active, [2, CURRENT_TIME, 0, 0, 0]);
    conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, ev)?;
    conn.flush()?;
    Ok(())
}
