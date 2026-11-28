// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod colors;
mod config;
mod fonts;
mod input;
mod render;
mod settings;
mod terminal;

use config::Config;

const HELP: &str = "\
wellterm - a self-contained terminal emulator

Usage: wellterm [options]

Options:
  --config <path>   Use this config file instead of the default location
  --print-config    Print the default config (JSON) and exit
  -V, --version     Print the version and exit
  -h, --help        Print this help and exit
";

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("wellterm {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        if let Some(path) = config::config_path() {
            println!("\nConfig file: {}", path.display());
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--print-config") {
        println!("{}", Config::default().to_pretty_json());
        return Ok(());
    }

    let config_path = config::config_path();
    let (config, config_error) = match config_path.as_deref().map(Config::load) {
        Some(Ok(config)) => (config, None),
        Some(Err(err)) => (Config::default(), Some(err)),
        None => (Config::default(), None),
    };
    if let Some(err) = &config_error {
        eprintln!("wellterm: config error: {err}");
    }

    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon/png/wellterm-256.png"))
            .expect("embedded icon is a valid PNG");

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("wellterm")
            .with_icon(icon)
            .with_app_id("wellterm")
            .with_inner_size([960.0, 600.0])
            .with_min_inner_size([320.0, 200.0]),
        // We need Ctrl+C / Ctrl+V / Ctrl+X to reach the shell.
        clipboard_shortcuts: false,
        ..Default::default()
    };

    eframe::run_native(
        "wellterm",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::WellTerm::new(
                cc,
                config,
                config_path,
                config_error,
            )))
        }),
    )
}
