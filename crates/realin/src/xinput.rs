//! Pointer input through the X server's XTest extension.
//!
//! Events injected here enter the X server where a physical mouse's events would, so the
//! browser receives them through its platform input path and decides click counts, hover
//! transitions and timing itself.

use anyhow::{Context, Result, bail};
use x11rb::connection::{Connection as _, RequestConnection};
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, MOTION_NOTIFY_EVENT, Window,
};
use x11rb::protocol::xtest::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

use crate::translate::{ScreenPoint, Step};

/// Something that carries out pointer steps.
pub trait Pointer: Send {
    /// Carry out one step and return once the X server has processed it.
    ///
    /// # Errors
    ///
    /// The connection to the window system failed.
    fn apply(&mut self, step: Step) -> Result<()>;

    /// Where the pointer is, if a step has put it anywhere yet.
    fn position(&self) -> Option<ScreenPoint>;
}

/// A [`Pointer`] on one X display, through XTest.
pub struct XTestPointer {
    conn: RustConnection,
    root: Window,
    position: Option<ScreenPoint>,
}

impl XTestPointer {
    /// Connect to `display` (such as `:3`) and check that it has XTest.
    ///
    /// # Errors
    ///
    /// The display cannot be opened or has no XTest extension.
    pub fn connect(display: &str) -> Result<Self> {
        let (conn, screen) = RustConnection::connect(Some(display))
            .with_context(|| format!("cannot open X display {display}"))?;
        if conn
            .extension_information(xtest::X11_EXTENSION_NAME)?
            .is_none()
        {
            bail!("X display {display} has no XTEST extension");
        }
        let root = conn.setup().roots[screen].root;
        Ok(Self {
            conn,
            root,
            position: None,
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

impl Pointer for XTestPointer {
    fn apply(&mut self, step: Step) -> Result<()> {
        match step {
            Step::Move(point) => {
                self.fake(MOTION_NOTIFY_EVENT, 0, point)?;
                self.position = Some(point);
            }
            Step::Press(button) => self.fake(BUTTON_PRESS_EVENT, button, (0, 0))?,
            Step::Release(button) => self.fake(BUTTON_RELEASE_EVENT, button, (0, 0))?,
        }
        Ok(())
    }

    fn position(&self) -> Option<ScreenPoint> {
        self.position
    }
}
