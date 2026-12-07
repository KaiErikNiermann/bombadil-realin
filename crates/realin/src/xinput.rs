//! Pointer and keyboard input through the X server's XTest extension.
//!
//! Events injected here enter the X server where a physical mouse's events would, so the
//! browser receives them through its platform input path and decides click counts, hover
//! transitions and timing itself.

use std::fmt;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use anyhow::{Context, Result, bail};
use x11rb::connection::{Connection as _, RequestConnection};
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, KEY_PRESS_EVENT,
    KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT, Window,
};
use x11rb::protocol::xtest::{self, ConnectionExt as _};
use x11rb::reexports::x11rb_protocol::parse_display::parse_display;
use x11rb::rust_connection::{DefaultStream, RustConnection};

use crate::keys::Keymap;
use crate::translate::{Bounds, ScreenPoint, Step};

/// Something that carries out pointer and key steps.
pub trait Pointer: Send {
    /// Carry out one step: XTest returns once the X server has processed it, EIS once the
    /// request is sent. The proxy then waits until the page has seen the event either way.
    ///
    /// # Errors
    ///
    /// The connection to the window system failed.
    fn apply(&mut self, step: Step) -> Result<()>;

    /// Where the pointer is and the keymap its key steps use.
    fn state(&self) -> &PointerState;

    /// Where the pointer is, if a step has put it anywhere yet.
    fn position(&self) -> Option<ScreenPoint> {
        self.state().position
    }

    /// The keyboard map key steps are looked up in.
    fn keymap(&self) -> &Keymap {
        &self.state().keymap
    }

    /// The screen area the pointer can reach, if the window system said.
    fn bounds(&self) -> Option<Bounds> {
        self.state().bounds
    }
}

/// What every [`Pointer`] keeps besides its connection.
#[derive(Debug, Clone, Default)]
pub struct PointerState {
    /// Set by each move step.
    pub position: Option<ScreenPoint>,
    pub keymap: Keymap,
    /// The screen area the pointer can reach: the X screen, or the EIS device's regions.
    pub bounds: Option<Bounds>,
}

const MIT_MAGIC_COOKIE: &[u8] = b"MIT-MAGIC-COOKIE-1";
/// `FamilyWild` in an Xauthority record: the entry applies to every address.
const FAMILY_WILD: u16 = 0xffff;

/// A random `MIT-MAGIC-COOKIE-1`: a private X server started with it accepts only clients
/// that present it, instead of every local user.
#[derive(Clone)]
pub struct XCookie([u8; 16]);

impl XCookie {
    /// A new cookie from the kernel's random source.
    ///
    /// # Errors
    ///
    /// `/dev/urandom` cannot be read.
    pub fn generate() -> Result<Self> {
        let mut bytes = [0; 16];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .context("cannot read /dev/urandom")?;
        Ok(Self(bytes))
    }

    /// Write a new Xauthority file at `path`, readable only by its owner, holding this
    /// cookie for every address and display number (family wild, empty number).
    ///
    /// # Errors
    ///
    /// The file exists already or cannot be written.
    pub fn write_authority(&self, path: &Path) -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        file.write_all(&self.authority_record())?;
        Ok(())
    }

    /// One Xauthority record: a big-endian family, then address, display number, auth
    /// name and auth data, each as a big-endian `u16` length and its bytes.
    fn authority_record(&self) -> Vec<u8> {
        let mut record = FAMILY_WILD.to_be_bytes().to_vec();
        for field in [&[][..], &[], MIT_MAGIC_COOKIE, &self.0] {
            // Every field here is at most 18 bytes long.
            #[allow(clippy::cast_possible_truncation)]
            record.extend((field.len() as u16).to_be_bytes());
            record.extend(field);
        }
        record
    }
}

impl fmt::Debug for XCookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("XCookie(..)")
    }
}

/// A [`Pointer`] on one X display, through XTest.
pub struct XTestPointer {
    conn: RustConnection,
    root: Window,
    state: PointerState,
}

impl XTestPointer {
    /// Connect to `display` (such as `:3`) and check that it has XTest. With a cookie the
    /// connection presents it; without one, the usual `XAUTHORITY` lookup applies.
    ///
    /// # Errors
    ///
    /// The display cannot be opened or has no XTest extension.
    pub fn connect(display: &str, cookie: Option<&XCookie>) -> Result<Self> {
        let (conn, screen) = match cookie {
            None => RustConnection::connect(Some(display))
                .with_context(|| format!("cannot open X display {display}"))?,
            Some(cookie) => connect_with_cookie(display, cookie)
                .with_context(|| format!("cannot open X display {display}"))?,
        };
        if conn
            .extension_information(xtest::X11_EXTENSION_NAME)?
            .is_none()
        {
            bail!("X display {display} has no XTEST extension");
        }
        let root_screen = &conn.setup().roots[screen];
        let root = root_screen.root;
        let bounds = Bounds {
            x: 0,
            y: 0,
            width: i32::from(root_screen.width_in_pixels),
            height: i32::from(root_screen.height_in_pixels),
        };
        let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
        let mapping = conn
            .get_keyboard_mapping(min, max.saturating_sub(min).saturating_add(1))?
            .reply()?;
        let keymap = Keymap::from_mapping(min, mapping.keysyms_per_keycode, &mapping.keysyms);
        Ok(Self {
            conn,
            root,
            state: PointerState {
                position: None,
                keymap,
                bounds: Some(bounds),
            },
        })
    }

    fn fake(&self, kind: u8, detail: u8, (x, y): ScreenPoint) -> Result<()> {
        // Screen points come from `translate`, which keeps them within i16.
        let x = i16::try_from(x).context("x out of range")?;
        let y = i16::try_from(y).context("y out of range")?;
        // `check` waits for the server's reply, so the event has been processed on return.
        self.conn
            .xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, self.root, x, y, 0)?
            .check()?;
        Ok(())
    }
}

fn connect_with_cookie(display: &str, cookie: &XCookie) -> Result<(RustConnection, usize)> {
    let parsed = parse_display(Some(display))?;
    let screen = usize::from(parsed.screen);
    let stream = parsed
        .connect_instruction()
        .find_map(|addr| DefaultStream::connect(&addr).ok())
        .map(|(stream, _)| stream)
        .context("no address of the display accepted a connection")?;
    let conn = RustConnection::connect_to_stream_with_auth_info(
        stream,
        screen,
        MIT_MAGIC_COOKIE.to_vec(),
        cookie.0.to_vec(),
    )?;
    Ok((conn, screen))
}

impl Pointer for XTestPointer {
    fn apply(&mut self, step: Step) -> Result<()> {
        match step {
            Step::Move(point) => {
                self.fake(MOTION_NOTIFY_EVENT, 0, point)?;
                self.state.position = Some(point);
            }
            Step::Press(button) => self.fake(BUTTON_PRESS_EVENT, button, (0, 0))?,
            Step::Release(button) => self.fake(BUTTON_RELEASE_EVENT, button, (0, 0))?,
            Step::KeyPress(keycode) => self.fake(KEY_PRESS_EVENT, keycode, (0, 0))?,
            Step::KeyRelease(keycode) => self.fake(KEY_RELEASE_EVENT, keycode, (0, 0))?,
        }
        Ok(())
    }

    fn state(&self) -> &PointerState {
        &self.state
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn authority_record_is_one_wild_cookie_entry() {
        let record = XCookie([7; 16]).authority_record();
        let mut expected = vec![0xff, 0xff, 0, 0, 0, 0, 0, 18];
        expected.extend(MIT_MAGIC_COOKIE);
        expected.extend([0, 16]);
        expected.extend([7; 16]);
        assert_eq!(record, expected);
    }

    #[test]
    fn authority_file_is_private_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("xauthority");
        let cookie = XCookie::generate().unwrap();
        cookie.write_authority(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(cookie.write_authority(&path).is_err());
    }
}
