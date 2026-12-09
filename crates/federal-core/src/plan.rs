use crate::iso::IsoInfo;
use crate::settings::{FirmwareKind, UserSettings};

#[derive(Debug, Clone)]
pub struct PlanStep {
    pub id: &'static str,
    pub title_ru: String,
    pub detail_ru: String,
}

#[derive(Debug, Clone)]
pub struct InstallPlan {
    pub iso: IsoInfo,
    pub target_disk_index: u32,
    pub target_disk_name: String,
    pub firmware: FirmwareKind,
    pub settings: UserSettings,
    pub steps: Vec<PlanStep>,
}

impl InstallPlan {
    pub fn build(
        iso: IsoInfo,
        target_disk_index: u32,
        target_disk_name: String,
        firmware: FirmwareKind,
        settings: UserSettings,
        staging_size_mb: u64,
    ) -> Self {
        let mut steps = vec![
            PlanStep {
                id: "collect",
                title_ru: "Сбор настроек и драйверов".to_string(),
                detail_ru: format!(
                    "Пользователь: {}, часовой пояс: {}",
                    settings.username, settings.timezone_windows
                ),
            },
            PlanStep {
                id: "staging_part",
                title_ru: "Создание временного раздела FEDERAL".to_string(),
                detail_ru: format!("Выделение {} МБ для файлов установки", staging_size_mb),
            },
            PlanStep {
                id: "copy_iso",
                title_ru: "Копирование файлов образа ОС".to_string(),
                detail_ru: format!("Образ: {}", iso.kind.display_name()),
            },
            PlanStep {
                id: "unattend",
                title_ru: "Генерация файла автоматической установки".to_string(),
                detail_ru: "Настройка автовхода без пароля и авторазметки диска".to_string(),
            },
        ];

        if iso.kind.is_windows() {
            steps.push(PlanStep {
                id: "drivers",
                title_ru: "Экспорт текущих драйверов и Wi-Fi профилей".to_string(),
                detail_ru: "Сохранение сетевых и системных драйверов".to_string(),
            });
        }

        steps.push(PlanStep {
            id: "boot",
            title_ru: format!(
                "Настройка однократной загрузки ({})",
                firmware.display_name()
            ),
            detail_ru: "Добавление временной записи загрузки без изменения основной ОС".to_string(),
        });

        steps.push(PlanStep {
            id: "reboot",
            title_ru: "Перезагрузка и запуск автоматической установки".to_string(),
            detail_ru: format!("Целевой диск #{}: {}", target_disk_index, target_disk_name),
        });

        Self {
            iso,
            target_disk_index,
            target_disk_name,
            firmware,
            settings,
            steps,
        }
    }
}
