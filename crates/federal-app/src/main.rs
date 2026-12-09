#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use federal_core::{IsoInfo, UserSettings};
use federal_win::{
    collect_user_settings, detect_iso_with_fallback, execute_install, find_leftovers, list_disks,
    reboot::reboot_system, remove_leftovers, rollback_install, run_checks, CheckStatus, DiskInfo,
    InstallArtifacts, Leftover, SystemCheckReport,
};
use slint::{ModelRc, VecModel};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

slint::include_modules!();

#[derive(Default)]
struct AppState {
    iso: Option<IsoInfo>,
    disks: Vec<DiskInfo>,
    selected_disk_index: Option<u32>,
    checks: Option<SystemCheckReport>,
    settings: UserSettings,
    /// ISO the form fields were filled for. Re-entering the checks step with
    /// the same ISO keeps whatever the user typed.
    settings_for: Option<PathBuf>,
    artifacts: Option<InstallArtifacts>,
    leftovers: Vec<Leftover>,
    /// Bumped on every new ISO pick / checks run, so a slow background job
    /// that finishes late can't overwrite newer results.
    iso_gen: u64,
    checks_gen: u64,
}

type Shared = Arc<Mutex<AppState>>;

fn lock(state: &Shared) -> std::sync::MutexGuard<'_, AppState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn update_disks_model(ui: &MainWindow, state: &AppState) {
    let items: Vec<DiskItem> = state
        .disks
        .iter()
        .map(|d| DiskItem {
            index: d.index as i32,
            model: d.model.clone().into(),
            details: format!(
                "{:.1} ГБ · {} · {}",
                d.size_gb(),
                d.bus_type,
                d.partition_style
            )
            .into(),
            tag: d.kind_label().into(),
            is_system: d.is_system_disk,
            is_removable: d.is_removable,
            selected: state.selected_disk_index == Some(d.index),
        })
        .collect();
    ui.set_disks(ModelRc::from(Rc::new(VecModel::from(items))));

    let label = state
        .selected_disk_index
        .and_then(|i| state.disks.iter().find(|d| d.index == i))
        .map(|d| format!("Диск {} — {} ({:.0} ГБ)", d.index, d.model, d.size_gb()))
        .unwrap_or_default();
    ui.set_selected_disk_label(label.into());
    ui.set_selected_disk_index(state.selected_disk_index.map(|i| i as i32).unwrap_or(-1));
}

fn show_checks(ui: &MainWindow, report: &SystemCheckReport) {
    let rows: Vec<CheckRow> = report
        .items
        .iter()
        .map(|item| CheckRow {
            kind: match item.status {
                CheckStatus::Ok => 0,
                CheckStatus::Warning => 1,
                CheckStatus::Error => 2,
            },
            message: item.message.clone().into(),
        })
        .collect();
    ui.set_check_items(ModelRc::from(Rc::new(VecModel::from(rows))));
    ui.set_has_blocking_errors(report.has_blocking_errors());
}

fn fill_settings_form(ui: &MainWindow, settings: &UserSettings, is_windows: bool) {
    ui.set_user_username(settings.username.clone().into());
    ui.set_user_fullname(settings.full_name.clone().into());
    ui.set_user_hostname(settings.hostname.clone().into());
    if is_windows {
        ui.set_user_locale(settings.windows_locale.clone().into());
        ui.set_user_timezone(settings.timezone_windows.clone().into());
    } else {
        ui.set_user_locale(settings.linux_locale.clone().into());
        ui.set_user_timezone(settings.timezone_iana.clone().into());
    }
}

/// Copies the form back into `settings`. Returns a message for the user when
/// a field can't be used as is.
fn read_settings_form(
    ui: &MainWindow,
    settings: &mut UserSettings,
    is_windows: bool,
) -> Result<(), &'static str> {
    let field = |s: slint::SharedString| s.trim().to_string();
    let username = field(ui.get_user_username());
    let full_name = field(ui.get_user_fullname());
    let hostname = field(ui.get_user_hostname());
    let locale = field(ui.get_user_locale());
    let timezone = field(ui.get_user_timezone());

    if username.is_empty() {
        return Err("Укажите имя пользователя");
    }
    if hostname.is_empty() {
        return Err("Укажите имя компьютера");
    }
    if locale.is_empty() || timezone.is_empty() {
        return Err("Язык и часовой пояс не должны быть пустыми");
    }
    let all = [&username, &full_name, &hostname, &locale, &timezone];
    if all
        .iter()
        .any(|s| s.chars().any(|c| c.is_control() || c == '"'))
    {
        return Err("Поля не должны содержать кавычки и служебные символы");
    }
    if !is_windows && (locale.contains(' ') || timezone.contains(' ')) {
        return Err(
            "Для Linux язык и пояс пишутся без пробелов, например ru_RU.UTF-8 и Asia/Tashkent",
        );
    }

    settings.full_name = if full_name.is_empty() {
        username.clone()
    } else {
        full_name
    };
    settings.username = username;
    settings.hostname = hostname;
    if is_windows {
        settings.windows_locale = locale;
        settings.timezone_windows = timezone;
    } else {
        settings.linux_locale = locale;
        settings.timezone_iana = timezone;
    }
    Ok(())
}

fn show_leftovers(ui: &MainWindow, items: &[Leftover]) {
    if items.is_empty() {
        ui.set_leftover_text("".into());
        return;
    }
    let total: u64 = items.iter().map(|l| l.size_mb).sum();
    let letters: Vec<String> = items
        .iter()
        .filter_map(|l| l.drive_letter.map(|c| format!("{}:", c)))
        .collect();
    let place = if letters.is_empty() {
        String::new()
    } else {
        format!(" ({})", letters.join(", "))
    };
    ui.set_leftover_text(
        format!(
            "Найден раздел FEDERAL от прошлой попытки{}, {} МБ. Логи лежат в папке federal на нём. Уберите его перед новой установкой",
            place, total
        )
        .into(),
    );
}

fn scan_leftovers(ui_weak: slint::Weak<MainWindow>, state: Shared) {
    std::thread::spawn(move || {
        let res = find_leftovers();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(u) = ui_weak.upgrade() else { return };
            match res {
                Ok(items) => {
                    show_leftovers(&u, &items);
                    lock(&state).leftovers = items;
                }
                Err(e) => tracing::warn!("Leftover scan failed: {:#}", e),
            }
        });
    });
}

fn init_logging() {
    let log_path = std::env::temp_dir().join("federal.log");
    if let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        let _ = tracing_subscriber::fmt()
            .with_env_filter("info")
            .with_ansi(false)
            .with_writer(Mutex::new(file))
            .try_init();
    }
}

fn main() -> anyhow::Result<()> {
    init_logging();
    tracing::info!("Federal started");

    let ui = MainWindow::new()?;
    let state: Shared = Arc::new(Mutex::new(AppState::default()));

    {
        let ui_weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_iso(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let Some(path) = rfd::FileDialog::new()
                .add_filter("ISO-образы", &["iso", "ISO"])
                .set_title("Выберите ISO-образ ОС")
                .pick_file()
            else {
                return;
            };

            ui.set_error_message("".into());
            ui.set_iso_path(path.display().to_string().into());
            ui.set_iso_valid(false);
            ui.set_iso_detecting(true);
            let generation = {
                let mut st = lock(&state);
                st.iso = None;
                st.iso_gen += 1;
                st.iso_gen
            };

            let ui_bg = ui_weak.clone();
            let st_bg = Arc::clone(&state);
            std::thread::spawn(move || {
                let res = detect_iso_with_fallback(&path);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(u) = ui_bg.upgrade() else { return };
                    let mut st = lock(&st_bg);
                    if st.iso_gen != generation {
                        return;
                    }
                    u.set_iso_detecting(false);
                    match res {
                        Ok(info) => {
                            let gb = info.size_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                            u.set_iso_os_name(info.kind.display_name().into());
                            u.set_iso_size_text(format!("{:.2} ГБ", gb).into());
                            u.set_iso_valid(true);
                            st.iso = Some(info);
                        }
                        Err(e) => u.set_error_message(e.to_string().into()),
                    }
                });
            });
        });
    }

    {
        let ui_weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_refresh_disks(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_error_message("".into());
            ui.set_disks_loading(true);
            let ui_bg = ui_weak.clone();
            let st_bg = Arc::clone(&state);
            std::thread::spawn(move || {
                let res = list_disks();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(u) = ui_bg.upgrade() else { return };
                    u.set_disks_loading(false);
                    match res {
                        Ok(disks) => {
                            let mut st = lock(&st_bg);
                            // Never pick a disk for the user: it gets wiped.
                            // Drop the old choice too if that disk is gone.
                            if let Some(sel) = st.selected_disk_index {
                                if !disks.iter().any(|d| d.index == sel) {
                                    st.selected_disk_index = None;
                                }
                            }
                            st.disks = disks;
                            update_disks_model(&u, &st);
                        }
                        Err(e) => u.set_error_message(format!("{:#}", e).into()),
                    }
                });
            });
        });
    }

    {
        let ui_weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_select_disk(move |idx| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let mut st = lock(&state);
            st.selected_disk_index = Some(idx as u32);
            update_disks_model(&ui, &st);
        });
    }

    {
        let ui_weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_go_to_step(move |next_step| {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_error_message("".into());
            ui.set_status_message("".into());

            if next_step == 1 {
                ui.invoke_refresh_disks();
            } else if next_step == 2 {
                let (iso, disk, need_settings, generation) = {
                    let mut st = lock(&state);
                    let disk = st
                        .selected_disk_index
                        .and_then(|idx| st.disks.iter().find(|d| d.index == idx).cloned());
                    let (Some(iso), Some(disk)) = (st.iso.clone(), disk) else {
                        ui.set_error_message("Сначала выберите образ и диск".into());
                        return;
                    };
                    st.checks = None;
                    st.checks_gen += 1;
                    let need_settings = st.settings_for.as_ref() != Some(&iso.path);
                    (iso, disk, need_settings, st.checks_gen)
                };

                ui.set_check_items(ModelRc::from(Rc::new(VecModel::<CheckRow>::default())));
                ui.set_has_blocking_errors(false);
                ui.set_checks_loading(true);

                let ui_bg = ui_weak.clone();
                let st_bg = Arc::clone(&state);
                std::thread::spawn(move || {
                    let report = run_checks(&iso, &disk);
                    let settings = need_settings.then(|| collect_user_settings(&iso.kind));
                    let is_windows = iso.kind.is_windows();
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(u) = ui_bg.upgrade() else { return };
                        let mut st = lock(&st_bg);
                        if st.checks_gen != generation {
                            return;
                        }
                        show_checks(&u, &report);
                        st.checks = Some(report);
                        if let Some(settings) = settings {
                            fill_settings_form(&u, &settings, is_windows);
                            st.settings = settings;
                            st.settings_for = Some(iso.path.clone());
                        }
                        u.set_checks_loading(false);
                    });
                });
            }
            ui.set_step(next_step);
        });
    }

    {
        let ui_weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_start_install(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            ui.set_error_message("".into());
            ui.set_status_message("".into());

            let prepared = {
                let st = lock(&state);
                let disk = st
                    .selected_disk_index
                    .and_then(|idx| st.disks.iter().find(|d| d.index == idx).cloned());
                match (st.iso.clone(), disk, st.checks.clone()) {
                    (Some(iso), Some(disk), Some(checks)) => {
                        Some((iso, disk, checks, st.settings.clone()))
                    }
                    _ => None,
                }
            };
            let Some((iso, disk, checks, mut settings)) = prepared else {
                ui.set_error_message(
                    "Проверка системы ещё не завершена. Вернитесь на шаг назад".into(),
                );
                return;
            };
            if checks.has_blocking_errors() {
                ui.set_error_message("Есть ошибки проверки — установка невозможна".into());
                return;
            }
            if let Err(msg) = read_settings_form(&ui, &mut settings, iso.kind.is_windows()) {
                ui.set_error_message(msg.into());
                return;
            }
            lock(&state).settings = settings.clone();

            ui.set_is_installing(true);
            ui.set_progress_percent(0.0);
            ui.set_progress_title("Запуск установки...".into());
            ui.set_progress_detail("".into());

            let ui_bg = ui_weak.clone();
            let st_bg = Arc::clone(&state);
            std::thread::spawn(move || {
                let ui_prog = ui_bg.clone();
                let res = execute_install(&iso, &disk, &checks, &settings, |p| {
                    let ui_p = ui_prog.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = ui_p.upgrade() {
                            u.set_progress_percent(p.percent);
                            u.set_progress_title(p.step_title.into());
                            u.set_progress_detail(p.detail.into());
                        }
                    });
                });

                let _ = slint::invoke_from_event_loop(move || {
                    let Some(u) = ui_bg.upgrade() else { return };
                    u.set_is_installing(false);
                    match res {
                        Ok(artifacts) => {
                            lock(&st_bg).artifacts = Some(artifacts);
                            u.set_reboot_countdown(10);
                            u.set_install_done(true);
                        }
                        Err(e) => {
                            tracing::error!("Install failed: {:#}", e);
                            u.set_wipe_confirmed(false);
                            u.set_error_message(format!("{:#}", e).into());
                        }
                    }
                });
            });
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_reboot_now(move || {
            if let Err(e) = reboot_system() {
                tracing::error!("Reboot failed: {:#}", e);
                if let Some(u) = ui_weak.upgrade() {
                    u.set_error_message(
                        format!(
                            "Не удалось перезагрузить компьютер, сделайте это вручную: {:#}",
                            e
                        )
                        .into(),
                    );
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_clean_leftovers(move || {
            let Some(u) = ui_weak.upgrade() else { return };
            let items = lock(&state).leftovers.clone();
            if items.is_empty() {
                return;
            }
            u.set_cleaning(true);
            u.set_error_message("".into());
            let ui_bg = ui_weak.clone();
            let st_bg = Arc::clone(&state);
            std::thread::spawn(move || {
                let res = remove_leftovers(&items);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(u) = ui_bg.upgrade() else { return };
                    u.set_cleaning(false);
                    match res {
                        Ok(()) => {
                            u.set_status_message(
                                "Раздел FEDERAL убран, место возвращено диску C:".into(),
                            );
                            // Disk layout changed: drop cached disks and checks.
                            let mut st = lock(&st_bg);
                            st.checks = None;
                            st.disks.clear();
                            st.selected_disk_index = None;
                            update_disks_model(&u, &st);
                            drop(st);
                            if u.get_step() > 0 {
                                u.invoke_go_to_step(1);
                            }
                        }
                        Err(e) => {
                            u.set_error_message(format!("Не удалось убрать раздел: {:#}", e).into())
                        }
                    }
                    scan_leftovers(u.as_weak(), Arc::clone(&st_bg));
                });
            });
        });
    }

    scan_leftovers(ui.as_weak(), Arc::clone(&state));

    // Cancel after preparation: remove the boot entry and the FEDERAL partition.
    {
        let ui_weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_cancel_reboot(move || {
            let Some(u) = ui_weak.upgrade() else { return };
            let artifacts = lock(&state).artifacts.take();
            u.set_install_done(false);
            u.set_wipe_confirmed(false);
            u.set_error_message("".into());
            let Some(art) = artifacts else { return };

            u.set_rolling_back(true);
            u.set_status_message(
                "Отмена: возвращаю диск и загрузчик в исходное состояние...".into(),
            );
            let ui_bg = ui_weak.clone();
            std::thread::spawn(move || {
                rollback_install(&art);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = ui_bg.upgrade() {
                        u.set_rolling_back(false);
                        u.set_status_message(
                            "Изменения отменены, компьютер в прежнем состоянии".into(),
                        );
                    }
                });
            });
        });
    }

    ui.run()?;
    Ok(())
}
