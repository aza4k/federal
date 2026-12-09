use crate::disks::{system_disk_space, DiskInfo};
use crate::partition::staging_size_mb;
use crate::ps::run_powershell;
use federal_core::{FirmwareKind, IsoInfo, OsKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Ok,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct CheckItem {
    pub status: CheckStatus,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct SystemCheckReport {
    pub is_admin: bool,
    pub firmware: FirmwareKind,
    pub secure_boot: bool,
    pub bitlocker_active: bool,
    pub items: Vec<CheckItem>,
}

impl SystemCheckReport {
    pub fn has_blocking_errors(&self) -> bool {
        self.items.iter().any(|i| i.status == CheckStatus::Error)
    }
}

pub fn detect_firmware() -> FirmwareKind {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{
            FirmwareTypeUefi, GetFirmwareType, FIRMWARE_TYPE,
        };
        let mut fw = FIRMWARE_TYPE::default();
        if unsafe { GetFirmwareType(&mut fw) }.is_ok() && fw == FirmwareTypeUefi {
            return FirmwareKind::Uefi;
        }
        FirmwareKind::Bios
    }
    #[cfg(not(windows))]
    {
        FirmwareKind::Uefi
    }
}

/// Free space left on C: after it is shrunk, so Windows keeps working until
/// the restart.
const C_RESERVE_MB: u64 = 2048;

pub fn run_checks(iso: &IsoInfo, target_disk: &DiskInfo) -> SystemCheckReport {
    let mut items = Vec::new();
    let firmware = detect_firmware();

    let is_admin = check_is_admin();
    if is_admin {
        items.push(CheckItem {
            status: CheckStatus::Ok,
            message: "Права администратора подтверждены".to_string(),
        });
    } else {
        items.push(CheckItem {
            status: CheckStatus::Error,
            message: "Требуется запуск от имени администратора".to_string(),
        });
    }

    items.push(CheckItem {
        status: CheckStatus::Ok,
        message: format!("Режим загрузки: {}", firmware.display_name()),
    });

    let min_gb = iso.kind.min_disk_gb();
    if target_disk.size_gb() < min_gb as f64 {
        items.push(CheckItem {
            status: CheckStatus::Error,
            message: format!(
                "Выбранный диск слишком мал ({:.1} ГБ). Требуется минимум {} ГБ",
                target_disk.size_gb(),
                min_gb
            ),
        });
    } else {
        items.push(CheckItem {
            status: CheckStatus::Ok,
            message: format!(
                "Размер целевого диска достаточен ({:.1} ГБ)",
                target_disk.size_gb()
            ),
        });
    }

    // On the system disk FEDERAL goes into unallocated space if there is
    // enough of it, otherwise it is cut out of C:.
    let needed_mb = staging_size_mb(iso.size_bytes);
    if target_disk.is_system_disk {
        if target_disk.partition_style == "MBR" && target_disk.partitions.len() >= 4 {
            items.push(CheckItem {
                status: CheckStatus::Error,
                message: "На MBR-диске уже 4 основных раздела — невозможно создать временный раздел FEDERAL".to_string(),
            });
        }
        match system_disk_space() {
            Ok(space) => {
                tracing::info!(
                    "System disk space: shrink {} MB, unallocated {} MB, need {} MB, error: {:?}",
                    space.c_shrink_mb,
                    space.free_extent_mb,
                    needed_mb,
                    space.shrink_error
                );
                if space.free_extent_mb >= needed_mb + 16 {
                    items.push(CheckItem {
                        status: CheckStatus::Ok,
                        message: format!(
                            "На диске есть свободная неразмеченная область ({} МБ) — диск C: сжимать не придётся",
                            space.free_extent_mb
                        ),
                    });
                } else if space.c_shrink_mb >= needed_mb + C_RESERVE_MB {
                    items.push(CheckItem {
                        status: CheckStatus::Ok,
                        message: format!(
                            "Диск C: можно сжать на {} МБ (нужно {} МБ)",
                            space.c_shrink_mb, needed_mb
                        ),
                    });
                } else if let Some(err) = space.shrink_error {
                    items.push(CheckItem {
                        status: CheckStatus::Error,
                        message: format!(
                            "Windows не сообщает, насколько можно сжать диск C: ({}). Проверьте, что служба «Оптимизация дисков» не отключена, или выберите другой диск",
                            err
                        ),
                    });
                } else {
                    items.push(CheckItem {
                        status: CheckStatus::Error,
                        message: format!(
                            "Диск C: нельзя сжать на {} МБ: Windows разрешает только {} МБ. Обычно мешают файлы в конце диска. Выполните от администратора «powercfg /h off», временно отключите файл подкачки и точки восстановления, перезагрузитесь и нажмите «Проверить снова». Или выберите другой диск",
                            needed_mb + C_RESERVE_MB,
                            space.c_shrink_mb
                        ),
                    });
                }
            }
            Err(e) => {
                tracing::error!("System disk space query failed: {:#}", e);
                items.push(CheckItem {
                    status: CheckStatus::Error,
                    message: format!(
                        "Не удалось узнать свободное место на системном диске: {:#}",
                        e
                    ),
                });
            }
        }
    } else {
        let iso_path = iso.path.to_string_lossy();
        let mut chars = iso_path.chars();
        let iso_letter = match (chars.next(), chars.next()) {
            (Some(c), Some(':')) if c.is_ascii_alphabetic() => Some(c),
            _ => None,
        };
        if iso_letter.is_some_and(|l| target_disk.has_drive_letter(l)) {
            items.push(CheckItem {
                status: CheckStatus::Error,
                message: "ISO-файл лежит на выбранном диске. Диск будет очищен до копирования образа — перенесите ISO на другой диск".to_string(),
            });
        } else {
            items.push(CheckItem {
                status: CheckStatus::Ok,
                message: "Будет использован отдельный целевой диск (системный и остальные диски не затронуты)".to_string(),
            });
        }
    }

    match crate::leftovers::find_leftovers() {
        Ok(left) if !left.is_empty() => items.push(CheckItem {
            status: CheckStatus::Error,
            message: "Остался раздел FEDERAL от прошлой попытки. Уберите его кнопкой «Убрать» внизу окна и проверьте снова".to_string(),
        }),
        Ok(_) => {}
        Err(e) => tracing::warn!("Leftover check failed: {:#}", e),
    }

    let secure_boot = if firmware == FirmwareKind::Uefi {
        check_secure_boot()
    } else {
        false
    };
    if secure_boot
        && matches!(
            iso.kind,
            OsKind::KaliInstaller { .. } | OsKind::Ubuntu { .. }
        )
    {
        items.push(CheckItem {
            status: CheckStatus::Warning,
            message: "Включён Secure Boot. Для запуска Linux-установщика может потребоваться отключить Secure Boot в BIOS/UEFI".to_string(),
        });
    }

    let bitlocker_active = check_bitlocker();
    if bitlocker_active {
        items.push(CheckItem {
            status: CheckStatus::Warning,
            message: "Обнаружен BitLocker на диске C: — защита будет временно приостановлена на 1 перезагрузку".to_string(),
        });
    }

    if let Some(low_batt) = check_low_battery() {
        if low_batt {
            items.push(CheckItem {
                status: CheckStatus::Warning,
                message: "Низкий заряд батареи без зарядного устройства. Подключите питание перед установкой".to_string(),
            });
        }
    }

    SystemCheckReport {
        is_admin,
        firmware,
        secure_boot,
        bitlocker_active,
        items,
    }
}

fn check_is_admin() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::IsUserAnAdmin;
        unsafe { IsUserAnAdmin().as_bool() }
    }
    #[cfg(not(windows))]
    {
        true
    }
}

fn check_secure_boot() -> bool {
    #[cfg(windows)]
    {
        run_powershell("Confirm-SecureBootUEFI")
            .map(|s| s.trim().eq_ignore_ascii_case("True"))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn check_bitlocker() -> bool {
    #[cfg(windows)]
    {
        run_powershell("(Get-BitLockerVolume -MountPoint C -ErrorAction SilentlyContinue).ProtectionStatus -eq 'On'")
            .map(|s| s.trim().eq_ignore_ascii_case("True"))
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn check_low_battery() -> Option<bool> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut sps = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut sps) }.is_ok() {
            // ACLineStatus 0 = on battery, BatteryFlag 128 = no battery at all.
            if sps.ACLineStatus == 0 && sps.BatteryFlag != 128 && sps.BatteryLifePercent < 30 {
                return Some(true);
            }
            return Some(false);
        }
        None
    }
    #[cfg(not(windows))]
    {
        None
    }
}
