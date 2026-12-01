//! FlyStation CLI (каркас). Команды реализуются по фазам.

use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "flystation", version, about = "FlyStation CLI (каркас)")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Показать подключённые устройства Flydigi
    Info,
    /// Дамп HID-репортов (sniffer, Фаза 0)
    Dump {
        #[arg(short, long)]
        raw: bool,
    },
    /// Применить профиль
    Apply { profile: PathBuf },
    /// Тест вибрации
    Rumble {
        #[arg(default_value_t = 128)]
        left: u8,
        #[arg(default_value_t = 128)]
        right: u8,
    },
    /// Управление подсветкой
    Led { mode: String },
    /// Показать логи
    Logs,
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    match cli.command {
        Command::Info => {
            let devices = flydigi_proto::discovery::list()?;
            if devices.is_empty() {
                println!("Устройства Flydigi не найдены.");
            }
            for d in devices {
                println!(
                    "{:04x}:{:04x} iface={} {} [{}]",
                    d.vid,
                    d.pid,
                    d.interface,
                    d.product.unwrap_or_default(),
                    d.path
                );
            }
        }
        cmd => tracing::info!(?cmd, "команда ещё не реализована (каркас)"),
    }
    Ok(())
}
