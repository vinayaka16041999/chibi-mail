#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use chibi_mail::app;

enum LaunchMode {
    Demo,
    Live {
        config_path: PathBuf,
        db_path: PathBuf,
    },
}

fn default_profile_paths() -> Result<(PathBuf, PathBuf), String> {
    let project = directories::ProjectDirs::from("app", "chibi", "ChibiMail")
        .ok_or_else(|| "could not determine the Chibi Mail profile directory".to_string())?;
    let profile_dir = project.data_dir().to_path_buf();
    Ok((
        profile_dir.join("config.json"),
        profile_dir.join("chibi-mail.db"),
    ))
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
    let has_path_overrides = config_dir.is_some() || db_dir.is_some() || db_path.is_some();
    if demo {
        if has_path_overrides {
            return Err("config/database overrides cannot be used with --demo".to_string());
        }
        return Ok(LaunchMode::Demo);
    }
    if !live && has_path_overrides {
        return Err("config/database overrides require --live".to_string());
    }

    let env_config = std::env::var_os("CHIBI_MAIL_CONFIG_DIR").map(PathBuf::from);
    let env_db = std::env::var_os("CHIBI_MAIL_DB_DIR").map(PathBuf::from);
    let use_default_profile =
        env_config.is_none() && env_db.is_none() && (!live || !has_path_overrides);
    if use_default_profile {
        let (config_path, db_path) = default_profile_paths()?;
        return Ok(LaunchMode::Live {
            config_path,
            db_path,
        });
    }

    let config_dir = config_dir
        .or(env_config)
        .ok_or_else(|| "live mode requires --config-dir (or CHIBI_MAIL_CONFIG_DIR)".to_string())?;
    let db_path = match (db_path, db_dir.or(env_db)) {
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
    println!("Chibi Mail\n\nUsage:\n  chibi-mail [--demo]\n  chibi-mail [--live] [--config-dir <dir> --db-dir <dir>]\n  chibi-mail [--live] [--config-dir <dir> --db-path <file>]\n\nWith no flags, Chibi Mail opens the saved profile in the platform project data directory.\n--demo uses synthetic in-memory mail. --live selects live mail; path overrides require --live.\nSet CHIBI_MAIL_OFFLINE=1 for network-free access to an isolated live profile.");
}

fn is_default_profile(config_path: &Path) -> bool {
    default_profile_paths()
        .map(|(default_config, _)| default_config == config_path)
        .unwrap_or(false)
}

fn demo_persistence_path() -> PathBuf {
    std::env::temp_dir().join(format!("chibi-mail-demo-{}.ron", std::process::id()))
}

fn native_options(mode: &LaunchMode) -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Chibi Mail")
            .with_inner_size([1440.0, 960.0])
            .with_min_inner_size([720.0, 540.0])
            .with_resizable(true),
        ..Default::default()
    };

    match mode {
        LaunchMode::Demo => {
            // eframe initializes storage even when window persistence is off.
            // Keep that storage in a temporary file so demo mode cannot touch
            // the saved Chibi Mail profile.
            options.persist_window = false;
            options.persistence_path = Some(demo_persistence_path());
        }
        LaunchMode::Live { config_path, .. } if !is_default_profile(config_path) => {
            let config_dir = config_path.parent().unwrap_or_else(|| Path::new("."));
            options.persistence_path = Some(config_dir.join("app.ron"));
        }
        LaunchMode::Live { .. } => {
            // None preserves eframe's normal Chibi Mail profile and app.ron.
            options.persistence_path = None;
        }
    }
    options
}

fn clear_demo_persistence() {
    let _ = std::fs::remove_file(demo_persistence_path());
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

    let is_demo = matches!(&mode, LaunchMode::Demo);
    if is_demo {
        clear_demo_persistence();
    }
    let options = native_options(&mode);
    let result = match mode {
        LaunchMode::Demo => eframe::run_native(
            "Chibi Mail",
            options,
            Box::new(|cc| Ok(Box::new(app::ChibiApp::new(cc)))),
        ),
        LaunchMode::Live {
            config_path,
            db_path,
        } => eframe::run_native(
            "Chibi Mail",
            options,
            Box::new(move |cc| {
                Ok(Box::new(app::ChibiApp::new_live(
                    cc,
                    config_path.clone(),
                    db_path.clone(),
                )))
            }),
        ),
    };
    if is_demo {
        clear_demo_persistence();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{default_profile_paths, native_options, parse_args, LaunchMode};

    #[test]
    fn demo_mode_is_explicit() {
        assert!(matches!(
            parse_args(["--demo".to_string()]),
            Ok(LaunchMode::Demo)
        ));
    }

    #[test]
    fn no_flags_select_live_default_profile() {
        let mode = parse_args(Vec::<String>::new()).unwrap();
        match mode {
            LaunchMode::Live {
                config_path,
                db_path,
            } => {
                if std::env::var_os("CHIBI_MAIL_CONFIG_DIR").is_none()
                    && std::env::var_os("CHIBI_MAIL_DB_DIR").is_none()
                {
                    let (expected_config, expected_db) = default_profile_paths().unwrap();
                    assert_eq!(config_path, expected_config);
                    assert_eq!(db_path, expected_db);
                }
                assert!(config_path.ends_with("config.json"));
                assert!(db_path.ends_with("chibi-mail.db"));
            }
            LaunchMode::Demo => panic!("default launch selected demo mode"),
        }
    }

    #[test]
    fn explicit_live_mode_can_use_default_profile() {
        let mode = parse_args(["--live".to_string()]).unwrap();
        assert!(matches!(mode, LaunchMode::Live { .. }));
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

    #[test]
    fn path_overrides_still_require_live_mode() {
        let result = parse_args(
            ["--config-dir", "/tmp/chibi-config-test"]
                .into_iter()
                .map(str::to_string),
        );
        assert!(result.is_err());
    }

    #[test]
    fn demo_disables_window_persistence_and_uses_temporary_storage() {
        let options = native_options(&LaunchMode::Demo);
        assert!(!options.persist_window);
        let persistence = options.persistence_path.unwrap();
        let (default_config, _) = default_profile_paths().unwrap();
        let default_storage = default_config.parent().unwrap().join("app.ron");
        assert_ne!(persistence, default_storage);
        assert!(persistence.starts_with(std::env::temp_dir()));
    }

    #[test]
    fn isolated_live_mode_uses_app_ron_inside_config_dir() {
        let mode = LaunchMode::Live {
            config_path: "/tmp/chibi-isolated/config.json".into(),
            db_path: "/tmp/chibi-isolated/mail.db".into(),
        };
        let options = native_options(&mode);
        assert_eq!(
            options.persistence_path.as_deref(),
            Some(std::path::Path::new("/tmp/chibi-isolated/app.ron"))
        );
        assert!(options.persist_window);
    }

    #[test]
    fn default_live_mode_keeps_the_chibi_mail_app_id_storage() {
        let (config_path, db_path) = default_profile_paths().unwrap();
        let mode = LaunchMode::Live {
            config_path,
            db_path,
        };
        let options = native_options(&mode);
        assert!(options.persistence_path.is_none());
        assert!(options.persist_window);
    }
}
