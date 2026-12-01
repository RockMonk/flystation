//! FlyStation daemon (каркас). Основной цикл — Фаза 2.

mod logging;

fn main() -> anyhow::Result<()> {
    let _guard = logging::init()?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "flystationd starting");

    match flydigi_proto::discovery::list() {
        Ok(devices) if !devices.is_empty() => {
            for d in &devices {
                tracing::info!(
                    vid = %format!("{:04x}", d.vid),
                    pid = %format!("{:04x}", d.pid),
                    iface = d.interface,
                    "found Flydigi device"
                );
            }
        }
        Ok(_) => tracing::warn!("no Flydigi devices found (подключите Vader 4 Pro)"),
        Err(e) => tracing::error!(error = %e, "device discovery failed"),
    }

    tracing::info!("daemon loop not implemented yet — каркас (Фаза 2)");
    Ok(())
}
