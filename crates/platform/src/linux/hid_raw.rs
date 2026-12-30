//! Direct hidraw backend with exclusive grab.

use std::io::Read;
use std::os::fd::AsRawFd;

/// Direct hidraw backend with exclusive grab — hides the physical device from SDL/Steam
/// while the daemon runs. On Drop the grab is released (the pad is visible to the system again).
pub struct HidRaw {
    file: std::fs::File,
    grabbed: bool,
    /// HIDIOCGRAB is unavailable on this kernel (7.x removed the ioctl):
    /// set_grabbed is called from the hot session loop on every frame,
    /// and without the latch each call kept hitting the ioctl and logging
    /// a warn — the log grew by ~500 lines/s with a live daemon.
    grab_unsupported: bool,
}

const HIDIOCGRAB: libc::c_ulong = 0x4004_4801;

impl HidRaw {
    pub fn open(path: &str) -> std::io::Result<Self> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        // Grab is best-effort: on newer kernels (7.x) HIDIOCGRAB was removed,
        // hiding the physical device from SDL/Steam then goes through environment.d.
        // The ioctl argument is an int VALUE (not a pointer): the kernel treats arg
        // as 0/1, a variable's address is always != 0 and ungrab would not work.
        // SAFETY: `file` is a live hidraw `File`; HIDIOCGRAB takes an int
        // value argument (0/1), not a pointer.
        let rc = unsafe { libc::ioctl(file.as_raw_fd(), HIDIOCGRAB, 1 as libc::c_int) };
        let grabbed = rc >= 0;
        if grabbed {
            tracing::info!(path, "hidraw захвачен (exclusive grab)");
        } else {
            tracing::warn!(
                path,
                "HIDIOCGRAB недоступен — работаем без grab; скрытие через environment.d"
            );
        }
        Ok(Self {
            file,
            grabbed,
            grab_unsupported: !grabbed,
        })
    }

    /// Enable/disable the exclusive grab: in native output mode the
    /// physical gamepad must remain visible to games. On 7.x kernels
    /// HIDIOCGRAB is unavailable, so grabbed stays false and the call is a no-op.
    pub fn set_grabbed(&mut self, grab: bool) {
        if grab == self.grabbed || self.grab_unsupported {
            return;
        }
        // SAFETY: `self.file` is a live hidraw `File`; HIDIOCGRAB takes an
        // int value argument (0/1), not a pointer.
        let rc = unsafe {
            libc::ioctl(
                self.file.as_raw_fd(),
                HIDIOCGRAB,
                i32::from(grab) as libc::c_int,
            )
        };
        if rc >= 0 {
            self.grabbed = grab;
            tracing::info!(grabbed = grab, "hidraw grab переключён");
        } else {
            // Latch the unsupported state: without this, grabbed stays
            // false and every session frame repeated the ioctl + warn
            // (509 MB of log per day with a live daemon).
            self.grab_unsupported = true;
            if grab {
                tracing::warn!("HIDIOCGRAB недоступен — физический геймпад останется виден играм");
            }
        }
    }

    /// Read with a timeout via poll. 0 = no data within the timeout.
    pub fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: u16) -> std::io::Result<usize> {
        use nix::poll::{poll, PollFd, PollFlags};
        use std::os::fd::AsFd;
        let mut fds = [PollFd::new(self.file.as_fd(), PollFlags::POLLIN)];
        let n = poll(&mut fds, timeout_ms).map_err(|e| std::io::Error::other(e.to_string()))?;
        if n == 0 {
            return Ok(0);
        }
        // Device disconnect: POLLHUP used to be indistinguishable from
        // "no data", and the loop could spin on a dead fd forever.
        if let Some(re) = fds[0].revents() {
            if re.contains(PollFlags::POLLHUP) || re.contains(PollFlags::POLLERR) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "hidraw отключён (POLLHUP/POLLERR)",
                ));
            }
        }
        self.file.read(buf)
    }

    pub fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        use std::io::Write;
        // Audit 2026-12-10: a short write (EINTR/partial hidraw write)
        // used to be lost silently; write_all guarantees the whole report.
        self.file.write_all(data)?;
        Ok(data.len())
    }
}

impl Drop for HidRaw {
    fn drop(&mut self) {
        if self.grabbed {
            // SAFETY: `self.file` is a live hidraw `File`; HIDIOCGRAB takes
            // an int value argument (0/1), not a pointer.
            unsafe {
                libc::ioctl(self.file.as_raw_fd(), HIDIOCGRAB, 0 as libc::c_int);
            }
            tracing::info!("hidraw освобождён (ungrab)");
        }
    }
}
