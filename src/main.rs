#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod error;
mod mail;
mod mail_backend;
mod state;
mod types;
mod ui;
mod workspace;

use std::path::PathBuf;

enum LaunchMode {
    Demo,
    Live {
        config_path: PathBuf,
        db_path: PathBuf,
    },
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<LaunchMode, String> {
    let mut args = args.into_iter();
    let mut demo = false;
    let mut live = false;
    let mut config_dir = None;
    let mut db_dir = None;
    let mut db_path = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => demo = true,
            "--live" => live = true,
            "--config-dir" => {
                config_dir =
                    Some(PathBuf::from(args.next().ok_or_else(|| {
                        "--config-dir requires a directory".to_string()
                    })?));
            }
            "--db-dir" => {
                db_dir =
                    Some(PathBuf::from(args.next().ok_or_else(|| {
                        "--db-dir requires a directory".to_string()
                    })?));
            }
            "--db-path" => {
                db_path = Some(PathBuf::from(
                    args.next()
                        .ok_or_else(|| "--db-path requires a file".to_string())?,
                ));
            }
            "--help" | "-h" => return Err("help".to_string()),
            _ => return Err(format!("unsupported option: {arg}")),
        }
    }

    if demo && live {
        return Err("choose either --demo or --live".to_string());
    }
    if !live {
        if config_dir.is_some() || db_dir.is_some() || db_path.is_some() {
            return Err("config/database overrides require --live".to_string());
        }
        return Ok(LaunchMode::Demo);
    }

    let config_dir = config_dir
        .or_else(|| std::env::var_os("CHIBI_MAIL_CONFIG_DIR").map(PathBuf::from))
        .ok_or_else(|| "live mode requires --config-dir (or CHIBI_MAIL_CONFIG_DIR)".to_string())?;
    let db_path = match (
        db_path,
        db_dir.or_else(|| std::env::var_os("CHIBI_MAIL_DB_DIR").map(PathBuf::from)),
    ) {
        (Some(path), _) => path,
        (None, Some(dir)) => dir.join("chibi-mail.db"),
        (None, None) => {
            return Err(
                "live mode requires --db-dir or --db-path (or CHIBI_MAIL_DB_DIR)".to_string(),
            )
        }
    };
    Ok(LaunchMode::Live {
        config_path: config_dir.join("config.json"),
        db_path,
    })
}

fn print_help() {
    println!("Chibi Mail\n\nUsage:\n  chibi-mail [--demo]\n  chibi-mail --live --config-dir <dir> --db-dir <dir>\n  chibi-mail --live --config-dir <dir> --db-path <file>\n\nDemo mode uses synthetic in-memory mail. Live mode requires explicit isolated config and database paths and never selects a default profile.");
}

fn main() -> eframe::Result<()> {
    let mode = match parse_args(std::env::args().skip(1)) {
        Ok(mode) => mode,
        Err(error) if error == "help" => {
            print_help();
            return Ok(());
        }
        Err(error) => {
            eprintln!(
                "{error}\n\nUsage: chibi-mail [--demo] | --live --config-dir <dir> --db-dir <dir>"
            );
            std::process::exit(2);
        }
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Chibi — mail workspace")
            .with_inner_size([1440.0, 960.0])
            .with_min_inner_size([1024.0, 700.0])
            .with_resizable(true),
        ..Default::default()
    };

    match mode {
        LaunchMode::Demo => eframe::run_native(
            "Chibi — mail workspace",
            options,
            Box::new(|cc| Ok(Box::new(app::ChibiApp::new(cc)))),
        ),
        LaunchMode::Live {
            config_path,
            db_path,
        } => eframe::run_native(
            "Chibi — live mail workspace",
            options,
            Box::new(move |cc| {
                Ok(Box::new(app::ChibiApp::new_live(
                    cc,
                    config_path.clone(),
                    db_path.clone(),
                )))
            }),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_args, LaunchMode};

    #[test]
    fn demo_is_the_default_mode() {
        assert!(matches!(
            parse_args(Vec::<String>::new()),
            Ok(LaunchMode::Demo)
        ));
    }

    #[test]
    fn live_mode_uses_explicit_isolated_paths() {
        let mode = parse_args(
            [
                "--live",
                "--config-dir",
                "/tmp/chibi-config-test",
                "--db-path",
                "/tmp/chibi-db-test/mail.db",
            ]
            .into_iter()
            .map(str::to_string),
        )
        .unwrap();
        match mode {
            LaunchMode::Live {
                config_path,
                db_path,
            } => {
                assert_eq!(
                    config_path,
                    std::path::PathBuf::from("/tmp/chibi-config-test/config.json")
                );
                assert_eq!(
                    db_path,
                    std::path::PathBuf::from("/tmp/chibi-db-test/mail.db")
                );
            }
            LaunchMode::Demo => panic!("live mode was not selected"),
        }
    }
}
