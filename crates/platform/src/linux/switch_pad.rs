//! Virtual Switch Pro controller via /dev/uhid.

use crate::{PlatformError, RumbleCommand, VirtualPad};
use flydigi_proto::switch;
use flydigi_proto::DeviceState;
use evdev::{AbsoluteAxisCode, KeyCode};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

/// HID descriptor of the virtual Switch Pro: input reports 0x30/0x21/0x81
/// and output reports 0x01/0x10/0x80 are declared as fixed-length vendor
/// data; parsing is handled by hid-nintendo/SDL via VID/PID 057e:2009.
const SWITCH_REPORT_DESCRIPTOR: &[u8] = &[
    0x05, 0x01, 0x09, 0x05, 0xa1, 0x01, // Generic Desktop, Game Pad, Application
    0x85, 0x30, 0x75, 0x08, 0x95, 0x30, 0x06, 0x00, 0xff, 0x09, 0x01, 0x81, 0x02, 0x85, 0x21, 0x95,
    0x30, 0x09, 0x02, 0x81, 0x02, // subcommand reply
    0x85, 0x81, 0x95, 0x01, 0x09, 0x03, 0x81, 0x02, // USB command reply
    0x85, 0x01, 0x95, 0x30, 0x09, 0x04, 0x91, 0x02, // subcommand + rumble
    0x85, 0x10, 0x95, 0x09, 0x09, 0x05, 0x91, 0x02, // rumble only
    0x85, 0x80, 0x95, 0x01, 0x09, 0x06, 0x91, 0x02, // USB command
    0xc0,
];

const UHID_DESTROY: u32 = 1;
const UHID_OUTPUT: u32 = 6;
const UHID_GET_REPORT: u32 = 9;
const UHID_GET_REPORT_REPLY: u32 = 10;
const UHID_CREATE2: u32 = 11;
const UHID_INPUT2: u32 = 12;
const UHID_SET_REPORT: u32 = 13;
const UHID_SET_REPORT_REPLY: u32 = 14;
const UHID_DATA_MAX: usize = 4096;

/// Virtual Switch Pro Controller via /dev/uhid. The host (hid-nintendo,
/// Steam, SDL hidapi) sends subcommand reports 0x01 and rumble 0x10; replies
/// 0x21 and rumble come back through poll_ff, input is report 0x30.
pub struct LinuxSwitchPad {
    file: std::fs::File,
    timer: u8,
    last_state: DeviceState,
    last_body: [u8; 47],
    last_sent: Option<Instant>,
    pending_rumble: Option<RumbleCommand>,
    last_rumble: Option<(u16, u16)>,
    /// Persistent uhid read buffer (audit 2026-12-10: vec![4116] on every
    /// drain_events — and drain is called from send and poll_ff at up to 1000 Hz).
    read_buf: Vec<u8>,
}

impl LinuxSwitchPad {
    pub fn new() -> std::io::Result<Self> {
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/uhid")
            .map_err(|e| {
                std::io::Error::new(
                    e.kind(),
                    format!("открыть /dev/uhid для виртуального Switch Pro: {e}; установите contrib/udev/70-flystation.rules и переподключите сессию"),
                )
            })?;
        // struct uhid_event { u32 type; union { uhid_create2_req } } packed:
        // name[128], phys[64], uniq[64], rd_size u16, bus u16,
        // vendor/product/version/country u32, rd_data[]
        let rd = SWITCH_REPORT_DESCRIPTOR;
        let mut ev = vec![0u8; 4 + 128 + 64 + 64 + 2 + 2 + 16 + rd.len()];
        ev[0..4].copy_from_slice(&UHID_CREATE2.to_le_bytes());
        let name = b"Nintendo Switch Pro Controller";
        ev[4..4 + name.len()].copy_from_slice(name);
        let phys = b"flystation/uhid";
        ev[132..132 + phys.len()].copy_from_slice(phys);
        let uniq = b"flystation-switch-pro";
        ev[196..196 + uniq.len()].copy_from_slice(uniq);
        ev[260..262].copy_from_slice(&(rd.len() as u16).to_le_bytes());
        ev[262..264].copy_from_slice(&3u16.to_le_bytes()); // BUS_USB
        ev[264..268].copy_from_slice(&u32::from(switch::SWITCH_PRO_VID).to_le_bytes());
        ev[268..272].copy_from_slice(&u32::from(switch::SWITCH_PRO_PID).to_le_bytes());
        ev[272..276].copy_from_slice(&0x0100u32.to_le_bytes());
        ev[280..280 + rd.len()].copy_from_slice(rd);
        file.write_all(&ev)?;
        nix::fcntl::fcntl(
            file.as_raw_fd(),
            nix::fcntl::FcntlArg::F_SETFL(nix::fcntl::OFlag::O_NONBLOCK),
        )
        .map_err(|e| std::io::Error::other(e.to_string()))?;
        let mut pad = Self {
            file,
            timer: 0,
            last_state: DeviceState::default(),
            last_body: [0; 47],
            last_sent: None,
            pending_rumble: None,
            last_rumble: None,
            read_buf: vec![0u8; 4 + UHID_DATA_MAX + 16],
        };
        // Let the kernel create the HID device and send START/OPEN.
        for _ in 0..20 {
            pad.drain_events()?;
            std::thread::sleep(Duration::from_millis(5));
        }
        tracing::info!("виртуальный Switch Pro создан (uhid, 057e:2009)");
        Ok(pad)
    }

    fn write_event(&mut self, ev: &[u8]) -> std::io::Result<()> {
        self.file.write_all(ev)
    }

    fn send_input(&mut self, report: &[u8]) -> std::io::Result<()> {
        // uhid_input2_req: size u16, data[4096]. Stack backing instead of a
        // vec per report (Switch hot path up to 1000 Hz during movement).
        debug_assert!(report.len() <= UHID_DATA_MAX);
        let mut ev = [0u8; 4 + 2 + UHID_DATA_MAX];
        ev[0..4].copy_from_slice(&UHID_INPUT2.to_le_bytes());
        ev[4..6].copy_from_slice(&(report.len() as u16).to_le_bytes());
        ev[6..6 + report.len()].copy_from_slice(report);
        // Audit 2026-12-10 (P1): the error is propagated to the caller — otherwise
        // a dead uhid fd silently froze the virtual pad without a reconnect.
        self.write_event(&ev[..6 + report.len()])
    }

    fn note_rumble(&mut self, report: &[u8]) {
        if let Some((left, right)) = switch::parse_output_rumble(report) {
            if self.last_rumble != Some((left, right)) {
                self.last_rumble = Some((left, right));
                self.pending_rumble = Some(RumbleCommand {
                    left,
                    right,
                    left_trigger: 0,
                    right_trigger: 0,
                });
            }
        }
    }

    fn handle_output_report(&mut self, report: &[u8]) -> std::io::Result<()> {
        self.note_rumble(report);
        match report.first() {
            Some(&switch::REPORT_USB_COMMAND) => {
                // Reply to the host's USB initialization: 0x81 + command echo.
                let cmd = report.get(1).copied().unwrap_or(0);
                self.send_input(&[switch::REPORT_USB_REPLY, cmd])?;
            }
            Some(&switch::REPORT_OUTPUT_SUBCOMMAND) if report.len() >= 11 => {
                let sub = report[10];
                let args = &report[11..];
                let (ack, data) = subcommand_reply_data(sub, args);
                self.timer = self.timer.wrapping_add(1);
                let reply =
                    switch::build_subcommand_reply(&self.last_state, self.timer, ack, sub, &data);
                self.send_input(&reply)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn drain_events(&mut self) -> std::io::Result<()> {
        // Take the buffer out of the field for the duration of processing
        // (no per-call allocation), put it back on any exit path.
        let mut buf = std::mem::take(&mut self.read_buf);
        let result = self.drain_events_with_buf(&mut buf);
        self.read_buf = buf;
        result
    }

    fn drain_events_with_buf(&mut self, buf: &mut [u8]) -> std::io::Result<()> {
        // The whole struct uhid_event: type + the largest union member.
        loop {
            let n = match self.file.read(&mut buf[..]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                // Audit 2026-12-10 (P1): a broken fd is an error to the caller,
                // not an endless warn every frame with a frozen pad.
                Err(e) => return Err(e),
            };
            if n < 4 {
                continue;
            }
            let Ok(kind_bytes) = buf[0..4].try_into() else {
                continue;
            };
            let kind = u32::from_le_bytes(kind_bytes);
            match kind {
                UHID_OUTPUT => {
                    // uhid_output_req: data[4096], size u16, rtype u8
                    let size_off = 4 + UHID_DATA_MAX;
                    if n >= size_off + 2 {
                        let Ok(size_bytes) = buf[size_off..size_off + 2].try_into() else {
                            continue;
                        };
                        let size = usize::from(u16::from_le_bytes(size_bytes)).min(UHID_DATA_MAX);
                        let report = buf[4..4 + size].to_vec();
                        self.handle_output_report(&report)?;
                    }
                }
                UHID_GET_REPORT if n >= 10 => {
                    // get_report_req: id u32, rnum u8, rtype u8;
                    // reply: id u32, err u16, size u16, data[]
                    let id = buf[4..8].to_vec();
                    let rnum = buf[8];
                    let mut ev = vec![0u8; 4 + 4 + 2 + 2 + 1];
                    ev[0..4].copy_from_slice(&UHID_GET_REPORT_REPLY.to_le_bytes());
                    ev[4..8].copy_from_slice(&id);
                    ev[10..12].copy_from_slice(&1u16.to_le_bytes());
                    ev[12] = rnum;
                    self.write_event(&ev)?;
                }
                UHID_SET_REPORT if n >= 12 => {
                    // set_report_req: id u32, rnum u8, rtype u8, size u16, data[]
                    let id = buf[4..8].to_vec();
                    let Ok(size_bytes) = buf[10..12].try_into() else {
                        continue;
                    };
                    let size = usize::from(u16::from_le_bytes(size_bytes)).min(UHID_DATA_MAX);
                    if n >= 12 + size {
                        let report = buf[12..12 + size].to_vec();
                        self.handle_output_report(&report)?;
                    }
                    let mut ev = vec![0u8; 4 + 4 + 2];
                    ev[0..4].copy_from_slice(&UHID_SET_REPORT_REPLY.to_le_bytes());
                    ev[4..8].copy_from_slice(&id);
                    self.write_event(&ev)?;
                }
                _ => {} // START/STOP/OPEN/CLOSE — host state, no action required
            }
        }
        Ok(())
    }
}

fn encode_12bit(values: [u16; 6]) -> [u8; 9] {
    let mut out = [0u8; 9];
    for i in 0..3 {
        let (a, b) = (values[i * 2], values[i * 2 + 1]);
        out[i * 3] = (a & 0xff) as u8;
        out[i * 3 + 1] = ((a >> 8) & 0x0f) as u8 | (((b & 0x0f) as u8) << 4);
        out[i * 3 + 2] = (b >> 4) as u8;
    }
    out
}

/// Reply data of the virtual pad to a host subcommand. Stick calibrations
/// use the same center 2048 / travel 1400 hardcoded in pack_stick,
/// otherwise the host would rescale the sticks with a foreign calibration.
fn subcommand_reply_data(sub: u8, args: &[u8]) -> (u8, Vec<u8>) {
    use switch::subcommand;
    match sub {
        subcommand::DEVICE_INFO => (
            0x82,
            vec![0x03, 0x48, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x02],
        ),
        subcommand::SPI_READ if args.len() >= 5 => {
            let Ok(address_bytes) = args[0..4].try_into() else {
                return (0x80, Vec::new());
            };
            let address = u32::from_le_bytes(address_bytes);
            let len = usize::from(args[4]).min(0x1d);
            let mut data = Vec::with_capacity(5 + len);
            data.extend_from_slice(&address.to_le_bytes());
            data.push(len as u8);
            let payload: Vec<u8> = match address {
                switch::SPI_LEFT_STICK_FACTORY_CAL | switch::SPI_LEFT_STICK_USER_CAL => {
                    encode_12bit([1400, 1400, 2048, 2048, 1400, 1400]).to_vec()
                }
                switch::SPI_RIGHT_STICK_FACTORY_CAL | switch::SPI_RIGHT_STICK_USER_CAL => {
                    encode_12bit([2048, 2048, 1400, 1400, 1400, 1400]).to_vec()
                }
                _ => vec![0; len],
            };
            data.extend(payload.iter().take(len));
            data.resize(5 + len, 0);
            (0x90, data)
        }
        subcommand::GET_VOLTAGE => (0xd0, vec![0x70, 0x17]), // ~6000 mV
        _ => (0x80, Vec::new()),
    }
}

impl VirtualPad for LinuxSwitchPad {
    fn send(&mut self, state: &DeviceState) -> Result<(), PlatformError> {
        self.last_state = *state;
        self.drain_events().map_err(PlatformError::Io)?;
        self.timer = self.timer.wrapping_add(1);
        let report = switch::build_standard_report(state, self.timer);
        let Ok(body) = report[2..49].try_into() else {
            return Err(PlatformError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "switch report too short",
            )));
        };
        let body: [u8; 47] = body;
        // Switch Pro sends at ~60-120 Hz; the daemon may call send at 1000 Hz.
        // Unchanged state is repeated no more than once per 16 ms (heartbeat
        // for the host), changes go out immediately.
        let heartbeat = self
            .last_sent
            .map(|t| t.elapsed() >= Duration::from_millis(16))
            .unwrap_or(true);
        if body == self.last_body && !heartbeat {
            return Ok(());
        }
        // Audit 2026-12-10 (P1): on a write error we do not update
        // `last_body`/`last_sent` and return the error — the session reconnects
        // instead of leaving the host with a frozen pad.
        self.send_input(&report).map_err(PlatformError::Io)?;
        self.last_body = body;
        self.last_sent = Some(Instant::now());
        Ok(())
    }

    fn poll_ff(&mut self) -> Result<Option<RumbleCommand>, PlatformError> {
        self.drain_events().map_err(PlatformError::Io)?;
        Ok(self.pending_rumble.take())
    }
}

impl Drop for LinuxSwitchPad {
    fn drop(&mut self) {
        let _ = self.file.write_all(&UHID_DESTROY.to_le_bytes());
    }
}

/// Find the Nintendo Switch Pro Controller evdev device (057e:2009)
/// that hid-nintendo creates alongside hidraw. Our virtual pad has
/// the Xbox 360 VID/PID and does not match here.
pub fn find_switch_evdev_path() -> Option<std::path::PathBuf> {
    evdev::enumerate().find_map(|(path, dev)| {
        let id = dev.input_id();
        if id.vendor() != 0x057e || id.product() != 0x2009 {
            return None;
        }
        let has_buttons = dev
            .supported_keys()
            .map(|keys| keys.contains(KeyCode::BTN_SOUTH) && keys.contains(KeyCode::BTN_MODE))
            .unwrap_or(false);
        let has_axes = dev
            .supported_absolute_axes()
            .map(|axes| {
                axes.contains(AbsoluteAxisCode::ABS_X) && axes.contains(AbsoluteAxisCode::ABS_HAT0X)
            })
            .unwrap_or(false);
        (has_buttons && has_axes).then_some(path)
    })
}

/// Grab of the physical evdev Switch Pro for the duration of the daemon session.
/// hidraw grab (HIDIOCGRAB) is unavailable on 7.x kernels and does not hide evdev,
/// so without this grab games would receive input twice: directly from
/// hid-nintendo and through the daemon's virtual pad. Events of the grabbed device
/// are not read — input comes only from hidraw; the holder simply lives
/// until the end of the session, Drop releases the grab.
pub struct SwitchEvdevGrab {
    dev: evdev::Device,
    grabbed: bool,
    /// Grab is unavailable (the ioctl returned an error): it must not be
    /// retried every frame — set_grabbed is called from the hot session loop,
    /// and an unsupported operation would otherwise spam the log every frame.
    grab_unsupported: bool,
}

impl SwitchEvdevGrab {
    pub fn open(path: &std::path::Path) -> std::io::Result<Self> {
        let mut dev = evdev::Device::open(path)?;
        dev.set_nonblocking(true)?;
        let mut grab_unsupported = false;
        let grabbed = match dev.grab() {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "evdev grab Switch Pro не удался; физический пад останется виден играм");
                grab_unsupported = true;
                false
            }
        };
        tracing::info!(path = %path.display(), grabbed, "физический evdev Switch Pro открыт для grab");
        Ok(Self {
            dev,
            grabbed,
            grab_unsupported,
        })
    }

    /// Enable/disable the grab: in native output mode the physical pad
    /// must remain visible to games, so the grab is released.
    pub fn set_grabbed(&mut self, grab: bool) {
        if grab == self.grabbed || self.grab_unsupported {
            return;
        }
        let result = if grab {
            self.dev.grab()
        } else {
            self.dev.ungrab()
        };
        match result {
            Ok(()) => {
                self.grabbed = grab;
                tracing::info!(grabbed = grab, "evdev grab Switch Pro переключён");
            }
            Err(e) => {
                // Latch the unsupported state: otherwise a call on every
                // session frame keeps hitting the ioctl and logging a warn.
                self.grab_unsupported = true;
                tracing::warn!(error = %e, grab, "не удалось переключить evdev grab Switch Pro");
            }
        }
    }
}

impl Drop for SwitchEvdevGrab {
    fn drop(&mut self) {
        if self.grabbed {
            let _ = self.dev.ungrab();
        }
    }
}

/// Find and grab the physical evdev Switch Pro if present.
/// None — not found or failed to open: the hidraw session still works,
/// hiding then relies solely on the SDL ignore in environment.d.
pub fn grab_switch_evdev() -> Option<SwitchEvdevGrab> {
    let path = find_switch_evdev_path()?;
    match SwitchEvdevGrab::open(&path) {
        Ok(g) => Some(g),
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "не удалось открыть evdev Switch Pro для grab");
            None
        }
    }
}
