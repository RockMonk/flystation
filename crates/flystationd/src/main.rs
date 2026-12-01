//! FlyStation daemon: passthrough с exclusive grab, hotplug, FF-passthrough.
//!
//! Захватывает физический hidraw (SDL/Steam его не видят), создаёт виртуальный пад,
//! пересылает ввод и вибрацию. При переподключении устройства — автоматически
//! переоткрывает. Остановка — Ctrl-C / SIGTERM (systemd).

mod logging;

use platform::OutputBackend;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let _guard = logging::init()?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "flystationd starting");

    let shutdown = Arc::new(AtomicBool::new(false));
    {
        let s = shutdown.clone();
        ctrlc::set_handler(move || {
            s.store(true, Ordering::SeqCst);
        })?;
    }

    while !shutdown.load(Ordering::SeqCst) {
        let path = match find_vendor_path() {
            Some(p) => p,
            None => {
                tracing::debug!("устройство не найдено, ожидание...");
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        if let Err(e) = run_session(&path, &shutdown) {
            tracing::warn!(error = %e, "сессия завершена, переподключение...");
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    tracing::info!("flystationd остановлен");
    Ok(())
}

/// Путь к vendor-интерфейсу (iface 2) первого Flydigi V1.
fn find_vendor_path() -> Option<String> {
    let api = hidapi::HidApi::new().ok()?;
    let found = api
        .device_list()
        .find(|d| {
            flydigi_proto::discovery::is_flydigi_v1(d.vendor_id(), d.product_id())
                && d.interface_number() == 2
        })
        .map(|d| d.path().to_string_lossy().into_owned());
    found
}

#[cfg(target_os = "linux")]
fn run_session(path: &str, shutdown: &AtomicBool) -> anyhow::Result<()> {
    let mut hid = platform::linux::HidRaw::open(path)
        .map_err(|e| anyhow::anyhow!("open/grab {path}: {e}"))?;
    let backend = platform::linux::LinuxOutput;
    let mut pad = backend
        .create_pad(vdev::PadModel::Xbox360)
        .map_err(|e| anyhow::anyhow!("create_pad: {e}"))?;
    tracing::info!("passthrough активен (grab + виртуальный пад)");

    let mut buf = [0u8; 64];
    while !shutdown.load(Ordering::SeqCst) {
        let n = hid.read_timeout(&mut buf, 5)?;
        if n > 0 {
            if let Some(s) = flydigi_proto::v1::parse_input(&buf[..n]) {
                pad.send(&s)?;
            }
        }
        if let Some((strong, weak)) = pad.poll_ff()? {
            let l = (strong >> 8) as u8;
            let r = (weak >> 8) as u8;
            hid.write(&flydigi_proto::v1::rumble_packet(l, r, l, r))?;
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn run_session(_path: &str, _shutdown: &AtomicBool) -> anyhow::Result<()> {
    anyhow::bail!("демон пока реализован только для Linux")
}
