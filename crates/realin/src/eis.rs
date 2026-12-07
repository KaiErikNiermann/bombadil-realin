//! Pointer and keyboard input through a Wayland compositor's EIS server (libei).
//!
//! Events sent here enter the compositor as the events of an emulated input device, so the
//! compositor routes them to the focused surface and the browser receives them as `wl_pointer`
//! and `wl_keyboard` events from its platform input path, as it would a physical device's.
//! The connection comes from KWin's `org.kde.KWin.EIS.RemoteDesktop.connectToEIS` on the
//! compositor's own session bus, which needs no portal and no user prompt.

use std::fs::File;
use std::io::Read as _;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use reis::ei;
use reis::enumflags2::BitFlags;
use reis::event::{DeviceCapability, EiEvent, EiEventConverter};
use reis::handshake::EiHandshaker;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use tracing::debug;
use xkbcommon::xkb;

use crate::keys::{Keymap, Keysym};
use crate::translate::{Bounds, Step};
use crate::xinput::{Pointer, PointerState};

/// `connectToEIS` capability bits (KWin `src/plugins/eis/eisbackend.cpp`).
const KWIN_KEYBOARD: i32 = 1;
const KWIN_POINTER: i32 = 2;
/// How long the handshake and the first devices may take.
const SETUP_LIMIT: Duration = Duration::from_secs(10);
/// X button numbers as [`Step`] uses them, to Linux input event codes.
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
/// xkb keycodes are Linux input event codes plus this, as X keycodes are.
const XKB_EVDEV_OFFSET: u8 = 8;

/// The Linux input event code for an X button number.
fn evdev_button(button: u8) -> Result<u32> {
    Ok(match button {
        1 => BTN_LEFT,
        2 => BTN_MIDDLE,
        3 => BTN_RIGHT,
        other => bail!("button {other} has no EIS equivalent"),
    })
}

/// A device KWin has resumed, and the interfaces this crate sends through.
struct Ready {
    device: ei::Device,
    absolute: Option<ei::PointerAbsolute>,
    button: Option<ei::Button>,
    keyboard: Option<ei::Keyboard>,
}

impl Ready {
    fn of(device: &reis::event::Device) -> Self {
        Self {
            device: device.device().clone(),
            absolute: device.interface(),
            button: device.interface(),
            keyboard: device.interface(),
        }
    }
}

/// Input through EIS on a compositor reached over D-Bus.
pub struct EisPointer {
    /// KWin drops the EIS context when the D-Bus name that asked for it goes away.
    _bus: zbus::Connection,
    context: ei::Context,
    /// The last serial the compositor sent, which requests carry back.
    serial: u32,
    absolute: Ready,
    keyboard: Option<Ready>,
    state: PointerState,
    started: Instant,
}

impl EisPointer {
    /// Ask the compositor on the session bus at `bus_address` for an EIS connection, and wait
    /// until it has resumed an absolute pointer with buttons and a keyboard.
    ///
    /// # Errors
    ///
    /// The bus or the compositor's EIS interface cannot be reached, or the compositor offers
    /// no absolute pointer within [`SETUP_LIMIT`].
    pub async fn connect(bus_address: &str) -> Result<Self> {
        let bus = zbus::connection::Builder::address(bus_address)
            .build()
            .await
            .with_context(|| format!("cannot connect to the compositor's bus {bus_address}"))?;
        let reply = bus
            .call_method(
                Some("org.kde.KWin"),
                "/org/kde/KWin/EIS/RemoteDesktop",
                Some("org.kde.KWin.EIS.RemoteDesktop"),
                "connectToEIS",
                &(KWIN_KEYBOARD | KWIN_POINTER),
            )
            .await
            .context("the compositor offers no EIS connection (KWin 6.1 or later is needed)")?;
        let (fd, _cookie): (zbus::OwnedFd, i32) = reply.body().deserialize()?;
        let fd: OwnedFd = fd.into();
        let context = ei::Context::new(UnixStream::from(fd))?;
        // The handshake and device setup block on the socket; keep them off the runtime.
        let setup = tokio::task::spawn_blocking(move || setup(context)).await??;
        Ok(Self {
            _bus: bus,
            context: setup.context,
            serial: setup.serial,
            absolute: setup.absolute,
            keyboard: setup.keyboard,
            state: PointerState {
                position: None,
                keymap: setup.keymap,
                bounds: setup.bounds,
            },
            started: Instant::now(),
        })
    }

    /// Microseconds on this pointer's own clock, for frame timestamps.
    fn now_us(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_micros()).unwrap_or(u64::MAX)
    }

    /// Answer what the compositor sent since the last step: pings, new serials, and a pause
    /// or a disconnect, which end the route.
    fn drain(&mut self) -> Result<()> {
        // reis reads until the socket would block and returns 0 when nothing was waiting; a
        // closed socket is an `UnexpectedEof` error.
        self.context
            .read()
            .context("the compositor closed the EIS connection")?;
        while let Some(event) = self.context.pending_event() {
            match request(event)? {
                ei::Event::Connection(_, ei::connection::Event::Ping { ping }) => ping.done(0),
                ei::Event::Connection(
                    _,
                    ei::connection::Event::Disconnected {
                        reason,
                        explanation,
                        ..
                    },
                ) => {
                    bail!("the compositor disconnected EIS: {reason:?} {explanation:?}")
                }
                ei::Event::Device(_, ei::device::Event::Paused { .. }) => {
                    bail!("the compositor paused the EIS device")
                }
                ei::Event::Device(_, ei::device::Event::Resumed { serial }) => self.serial = serial,
                _ => {}
            }
        }
        self.context.flush().map_err(std::io::Error::from)?;
        Ok(())
    }

    fn frame(&self, device: &ei::Device) -> Result<()> {
        device.frame(self.serial, self.now_us());
        self.context.flush().map_err(std::io::Error::from)?;
        Ok(())
    }
}

/// Read one protocol event or fail on a malformed one.
fn request(result: reis::PendingRequestResult<ei::Event>) -> Result<ei::Event> {
    match result {
        reis::PendingRequestResult::Request(event) => Ok(event),
        reis::PendingRequestResult::ParseError(err) => bail!("EIS protocol error: {err}"),
        reis::PendingRequestResult::InvalidObject(id) => bail!("EIS event for unknown object {id}"),
    }
}

/// Wait until the socket is readable or `deadline` passes.
fn wait_readable(context: &ei::Context, deadline: Instant) -> Result<()> {
    let left = deadline
        .checked_duration_since(Instant::now())
        .context("the compositor did not finish EIS setup in time")?;
    let timeout = Timespec::try_from(left)?;
    let mut fds = [PollFd::new(context, PollFlags::IN)];
    if poll(&mut fds, Some(&timeout))? == 0 {
        bail!("the compositor did not finish EIS setup in time");
    }
    Ok(())
}

/// What [`setup`] hands back to the pointer.
struct Setup {
    context: ei::Context,
    serial: u32,
    absolute: Ready,
    keyboard: Option<Ready>,
    keymap: Keymap,
    /// What the absolute pointer's regions cover; EIS drops motion outside every region.
    bounds: Option<Bounds>,
}

/// Handshake, bind the seat, and wait for the absolute pointer (and the keyboard) to resume.
fn setup(context: ei::Context) -> Result<Setup> {
    let deadline = Instant::now() + SETUP_LIMIT;
    let mut handshaker = EiHandshaker::new("realin", ei::handshake::ContextType::Sender);
    let resp = 'handshake: loop {
        wait_readable(&context, deadline)?;
        context.read()?;
        while let Some(event) = context.pending_event() {
            if let Some(resp) = handshaker
                .handle_event(request(event)?)
                .map_err(|e| anyhow!("EIS handshake: {e}"))?
            {
                break 'handshake resp;
            }
        }
    };
    let mut converter = EiEventConverter::new(&context, resp);
    let (mut absolute, mut keyboard) = (None, None);
    let mut sequence = 0;
    loop {
        // Events read together with the handshake's last one are already buffered: hand them
        // to the converter before waiting on the socket, which may stay quiet after them.
        while let Some(event) = context.pending_event() {
            converter
                .handle_event(request(event)?)
                .map_err(|e| anyhow!("{e}"))?;
        }
        while let Some(event) = converter.next_event() {
            debug!(?event, "EIS setup event");
            match event {
                EiEvent::SeatAdded(added) => {
                    let wanted: BitFlags<DeviceCapability> = DeviceCapability::PointerAbsolute
                        | DeviceCapability::Button
                        | DeviceCapability::Keyboard;
                    added.seat.bind_capabilities(wanted);
                    context.flush().map_err(std::io::Error::from)?;
                }
                EiEvent::DeviceResumed(resumed) => {
                    let device = resumed.device;
                    sequence += 1;
                    device.device().start_emulating(resumed.serial, sequence);
                    context.flush().map_err(std::io::Error::from)?;
                    if device.has_capability(DeviceCapability::PointerAbsolute)
                        && device.has_capability(DeviceCapability::Button)
                    {
                        absolute = Some(device);
                    } else if device.has_capability(DeviceCapability::Keyboard) {
                        keyboard = Some(device);
                    }
                }
                EiEvent::Disconnected(d) => bail!("the compositor refused EIS: {d:?}"),
                _ => {}
            }
        }
        if absolute.is_some() && keyboard.is_some() {
            break;
        }
        wait_readable(&context, deadline).with_context(|| {
            format!(
                "waiting for an absolute pointer ({}) and a keyboard ({})",
                if absolute.is_some() {
                    "resumed"
                } else {
                    "missing"
                },
                if keyboard.is_some() {
                    "resumed"
                } else {
                    "missing"
                },
            )
        })?;
        context.read()?;
    }
    let absolute: reis::event::Device = absolute.context("no absolute pointer")?;
    let bounds = region_bounds(absolute.regions());
    let keymap = match &keyboard {
        Some(device) => read_keymap(device)?,
        None => Keymap::default(),
    };
    Ok(Setup {
        serial: converter.connection().serial(),
        absolute: Ready::of(&absolute),
        keyboard: keyboard.as_ref().map(Ready::of),
        keymap,
        bounds,
        context,
    })
}

/// The smallest rectangle holding every region, or `None` without regions. With more than one
/// region (several outputs) it can hold gaps that no region covers.
fn region_bounds(regions: &[reis::event::Region]) -> Option<Bounds> {
    let to_i32 = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    let (x0, y0, x1, y1) = regions
        .iter()
        .fold(None::<(i32, i32, i32, i32)>, |acc, r| {
            let (x, y) = (to_i32(r.x), to_i32(r.y));
            let (xe, ye) = (
                x.saturating_add(to_i32(r.width)),
                y.saturating_add(to_i32(r.height)),
            );
            Some(match acc {
                None => (x, y, xe, ye),
                Some((ax, ay, axe, aye)) => (ax.min(x), ay.min(y), axe.max(xe), aye.max(ye)),
            })
        })?;
    Some(Bounds {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// The keyboard device's xkb keymap, as keycode places for [`crate::keys`].
fn read_keymap(device: &reis::event::Device) -> Result<Keymap> {
    let Some(sent) = device.keymap() else {
        return Ok(Keymap::default());
    };
    let mut text = String::new();
    File::from(sent.fd.try_clone()?).read_to_string(&mut text)?;
    let text = text.trim_end_matches('\0').to_owned();
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_string(
        &context,
        text,
        xkb::KEYMAP_FORMAT_TEXT_V1,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .context("the compositor's keymap does not compile")?;
    Ok(keymap_places(&keymap))
}

/// Levels 0 and 1 of the first layout for every keycode up to 255, as
/// [`Keymap::from_mapping`] reads an X keyboard mapping.
fn keymap_places(keymap: &xkb::Keymap) -> Keymap {
    let first = u8::try_from(keymap.min_keycode().raw())
        .unwrap_or(XKB_EVDEV_OFFSET)
        .max(XKB_EVDEV_OFFSET);
    let last = keymap.max_keycode().raw().min(255);
    let mut keysyms: Vec<Keysym> = Vec::new();
    for code in u32::from(first)..=last {
        for level in 0..2 {
            let syms = keymap.key_get_syms_by_level(xkb::Keycode::new(code), 0, level);
            keysyms.push(syms.first().map_or(0, |s| s.raw()));
        }
    }
    Keymap::from_mapping(first, 2, &keysyms)
}

impl Pointer for EisPointer {
    fn apply(&mut self, step: Step) -> Result<()> {
        self.drain()?;
        match step {
            Step::Move(point) => {
                let absolute = self
                    .absolute
                    .absolute
                    .as_ref()
                    .context("no absolute pointer interface")?;
                // Screen coordinates are far below 2^24, so f32 holds them exactly.
                #[allow(clippy::cast_precision_loss)]
                absolute.motion_absolute(point.0 as f32, point.1 as f32);
                self.frame(&self.absolute.device)?;
                self.state.position = Some(point);
            }
            Step::Press(button) | Step::Release(button) => {
                let buttons = self
                    .absolute
                    .button
                    .as_ref()
                    .context("no button interface")?;
                let state = if matches!(step, Step::Press(_)) {
                    ei::button::ButtonState::Press
                } else {
                    ei::button::ButtonState::Released
                };
                buttons.button(evdev_button(button)?, state);
                self.frame(&self.absolute.device)?;
            }
            Step::KeyPress(keycode) | Step::KeyRelease(keycode) => {
                let ready = self.keyboard.as_ref().context("no EIS keyboard")?;
                let keyboard = ready.keyboard.as_ref().context("no keyboard interface")?;
                let state = if matches!(step, Step::KeyPress(_)) {
                    ei::keyboard::KeyState::Press
                } else {
                    ei::keyboard::KeyState::Released
                };
                let code = keycode
                    .checked_sub(XKB_EVDEV_OFFSET)
                    .context("keycode below the evdev range")?;
                keyboard.key(u32::from(code), state);
                self.frame(&ready.device)?;
            }
        }
        Ok(())
    }

    fn state(&self) -> &PointerState {
        &self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x_buttons_map_to_linux_button_codes() {
        assert_eq!(evdev_button(1).unwrap(), BTN_LEFT);
        assert_eq!(evdev_button(2).unwrap(), BTN_MIDDLE);
        assert_eq!(evdev_button(3).unwrap(), BTN_RIGHT);
        assert!(evdev_button(4).is_err());
    }

    #[test]
    fn an_xkb_keymap_gives_the_same_places_as_an_x_mapping() {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "evdev",
            "pc105",
            "us",
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("the us layout compiles");
        let places = keymap_places(&keymap);
        // KEY_A is evdev 30, so keycode 38; KEY_1 is 2, so 10; Shift_L is 42, so 50.
        let a = places.place(0x61).unwrap();
        assert_eq!((a.keycode, a.shift), (38, false));
        let capital = places.place(0x41).unwrap();
        assert_eq!((capital.keycode, capital.shift), (38, true));
        assert_eq!(places.place(0x21).unwrap().keycode, 10);
        assert_eq!(places.place(0xffe1).unwrap().keycode, 50);
    }
}
