use crate::boot::{rollback_boot, setup_one_time_boot, BootRollback};
use crate::checks::SystemCheckReport;
use crate::disks::DiskInfo;
use crate::partition::{
    create_staging_partition, rollback_staging, staging_size_mb, StagingPartition,
};
use crate::staging::{
    copy_iso_contents, dismount_iso, export_drivers_and_wifi, inspect_wim_images, mount_iso,
    patch_boot_wim, select_best_wim_index,
};
use anyhow::Result;
use federal_core::unattend::{generate_for_os, TargetDiskLayout};
use federal_core::{IsoInfo, OsKind, UserSettings};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct InstallProgress {
    pub percent: f32,
    pub step_title: String,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct InstallArtifacts {
    pub staging: StagingPartition,
    pub boot_rb: BootRollback,
}

pub fn rollback_install(artifacts: &InstallArtifacts) {
    tracing::info!("Rolling back installation artifacts");
    rollback_boot(&artifacts.boot_rb);
    rollback_staging(&artifacts.staging);
}

pub fn execute_install<F>(
    iso: &IsoInfo,
    target_disk: &DiskInfo,
    checks: &SystemCheckReport,
    settings: &UserSettings,
    mut on_progress: F,
) -> Result<InstallArtifacts>
where
    F: FnMut(InstallProgress),
{
    let staging_mb = staging_size_mb(iso.size_bytes);

    on_progress(InstallProgress {
        percent: 5.0,
        step_title: "Создание временного раздела FEDERAL...".to_string(),
        detail: format!("Выделение {} МБ", staging_mb),
    });

    let staging = create_staging_partition(target_disk, checks.firmware, staging_mb)?;
    let mut boot_rb = BootRollback::default();

    let res = (|| -> Result<()> {
        on_progress(InstallProgress {
            percent: 12.0,
            step_title: "Монтирование ISO-образа...".to_string(),
            detail: iso.path.display().to_string(),
        });

        let (iso_root, _) = mount_iso(&iso.path)?;
        let copy_res = copy_iso_contents(&iso_root, Path::new(&staging.root_path()), |p| {
            on_progress(InstallProgress {
                percent: 15.0 + (p * 0.55),
                step_title: "Копирование файлов установки...".to_string(),
                detail: format!("{:.0}% завершено", p),
            });
        });
        let _ = dismount_iso(&iso.path);
        copy_res?;

        let staging_root = Path::new(&staging.root_path()).to_path_buf();
        let mut effective_settings = settings.clone();

        if let OsKind::Windows { has_wim, has_esd } = iso.kind {
            let is_esd = !has_wim && has_esd;
            on_progress(InstallProgress {
                percent: 73.0,
                step_title: "Анализ редакций образа Windows...".to_string(),
                detail: "Чтение install.wim / install.esd".to_string(),
            });
            let images = inspect_wim_images(&staging_root, is_esd);
            let (idx, wim_lang) =
                select_best_wim_index(&images, &effective_settings.windows_edition);
            effective_settings.windows_image_index = idx;
            if let Some(lang) = wim_lang {
                effective_settings.setup_ui_locale = lang;
            }

            on_progress(InstallProgress {
                percent: 75.0,
                step_title: "Экспорт драйверов и Wi-Fi...".to_string(),
                detail: "Драйверы дисков и сети для новой системы".to_string(),
            });
            export_drivers_and_wifi(&staging_root, &effective_settings)?;

            on_progress(InstallProgress {
                percent: 80.0,
                step_title: "Интеграция автозапуска в boot.wim...".to_string(),
                detail: "Настройка среды WinPE через DISM".to_string(),
            });
            // Marks this partition, so WinPE won't pick up a FEDERAL
            // partition left over from an earlier attempt.
            let run_id = new_run_id();
            let marker = staging_root.join(format!("federal/run-{}.id", run_id));
            if let Some(parent) = marker.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&marker, &run_id)?;
            patch_boot_wim(&staging_root, &run_id)?;
        }

        on_progress(InstallProgress {
            percent: 84.0,
            step_title: "Создание конфигурации автоустановки...".to_string(),
            detail: format!("Пользователь: {}, без пароля", effective_settings.username),
        });

        let partitions_to_delete: Vec<u32> = if target_disk.is_system_disk {
            target_disk
                .partitions
                .iter()
                .filter(|p| p.belongs_to_windows())
                .map(|p| p.number)
                .collect()
        } else {
            // A secondary disk was wiped when FEDERAL was created.
            Vec::new()
        };

        if target_disk.partition_style == "MBR" && partitions_to_delete.iter().any(|&n| n > 4) {
            // Logical partitions are numbered differently by diskpart; better
            // to stop here than delete the wrong one in WinPE.
            anyhow::bail!(
                "Windows стоит в логическом разделе MBR-диска — такой диск Federal пока не поддерживает"
            );
        }
        tracing::info!("Partitions to replace in WinPE: {:?}", partitions_to_delete);

        // Keep the old boot partition when it is separate from C: (see
        // TargetDiskLayout::reuse_system_partition).
        let reuse_system_partition = if target_disk.is_system_disk {
            target_disk
                .partitions
                .iter()
                .find(|p| {
                    p.is_system
                        && !p.is_boot
                        && !p
                            .drive_letter
                            .as_deref()
                            .is_some_and(|l| l.eq_ignore_ascii_case("C"))
                        && p.size_bytes >= 90 * 1024 * 1024
                })
                .map(|p| p.number)
        } else {
            None
        };
        tracing::info!("Boot partition reused: {:?}", reuse_system_partition);

        let layout = TargetDiskLayout {
            disk_index: staging.disk_index,
            disk_serial: target_disk.serial.clone(),
            disk_id_hex: staging.disk_id_hex.clone(),
            firmware: checks.firmware,
            staging_on_target_disk: staging.on_target_disk,
            partitions_to_delete,
            reuse_system_partition,
        };

        let generated = generate_for_os(&iso.kind, &effective_settings, &layout)?;
        for (rel, content) in generated.files {
            let full = staging_root.join(&rel);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(full, content)?;
        }

        on_progress(InstallProgress {
            percent: 94.0,
            step_title: "Настройка однократной загрузки...".to_string(),
            detail: checks.firmware.display_name().to_string(),
        });

        tracing::info!("Setting up one-time boot for {:?}", checks.firmware);
        setup_one_time_boot(
            &iso.kind,
            checks.firmware,
            &staging,
            checks.bitlocker_active,
            &mut boot_rb,
        )?;

        on_progress(InstallProgress {
            percent: 100.0,
            step_title: "Готово к перезагрузке".to_string(),
            detail: "Система готова к автоматической установке".to_string(),
        });

        Ok(())
    })();

    if let Err(err) = res {
        tracing::error!("Installation failed, rolling back: {:#}", err);
        rollback_boot(&boot_rb);
        rollback_staging(&staging);
        return Err(err);
    }

    Ok(InstallArtifacts { staging, boot_rb })
}

fn new_run_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!("{:x}{:x}", nanos, std::process::id())
}
