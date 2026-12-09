use crate::iso::OsKind;
use crate::settings::{
    sanitize_hostname, sanitize_linux_username, sanitize_windows_username, FirmwareKind,
    UserSettings,
};
use minijinja::{context, Environment};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum UnattendError {
    #[error("Ошибка шаблона конфигурации: {0}")]
    Template(#[from] minijinja::Error),
}

#[derive(Debug, Clone)]
pub struct TargetDiskLayout {
    pub disk_index: u32,
    pub disk_serial: String,
    /// GPT disk GUID (with braces) or MBR signature in hex. WinPE renumbers
    /// disks, so prep_disk.cmd finds the target by this ID, not by index.
    pub disk_id_hex: String,
    pub firmware: FirmwareKind,
    pub staging_on_target_disk: bool,
    /// Partitions removed in WinPE when FEDERAL shares the disk with the old system.
    pub partitions_to_delete: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct GeneratedFiles {
    /// (path relative to the FEDERAL root, file contents)
    pub files: Vec<(String, String)>,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn generate_for_os(
    os: &OsKind,
    settings: &UserSettings,
    layout: &TargetDiskLayout,
) -> Result<GeneratedFiles, UnattendError> {
    let mut env = Environment::new();
    let mut files = Vec::new();

    match os {
        OsKind::Windows { .. } => {
            env.add_template(
                "autounattend",
                include_str!("../templates/autounattend.xml.j2"),
            )?;
            let windows_partition_id = match layout.firmware {
                FirmwareKind::Uefi => 3,
                FirmwareKind::Bios => 2,
            };
            let input_locales = if settings.keyboards_win.is_empty() {
                "0409:00000409".to_string()
            } else {
                settings.keyboards_win.join("; ")
            };
            let xml = env.get_template("autounattend")?.render(context! {
                setup_ui_locale => xml_escape(&settings.setup_ui_locale),
                windows_locale => xml_escape(&settings.windows_locale),
                input_locales => xml_escape(&input_locales),
                windows_image_index => settings.windows_image_index.max(1),
                target_disk_index => "__TARGET_DISK_ID__",
                windows_partition_id => windows_partition_id,
                full_name => xml_escape(&settings.full_name),
                username => xml_escape(&sanitize_windows_username(&settings.username)),
                hostname => xml_escape(&sanitize_hostname(&settings.hostname, 15)),
                timezone_windows => xml_escape(&settings.timezone_windows),
            })?;
            files.push(("autounattend.xml".to_string(), xml));
            files.push((
                "federal/prep_disk.cmd".to_string(),
                build_win_prep_disk_cmd(layout),
            ));
            files.push((
                "federal/prep_disk_body.txt".to_string(),
                build_win_prep_disk_body(layout),
            ));
            files.push((
                "federal/post_install.cmd".to_string(),
                build_win_post_install_cmd(),
            ));
        }
        OsKind::Ubuntu { .. } => {
            env.add_template("user-data", include_str!("../templates/user-data.j2"))?;
            env.add_template("grub", include_str!("../templates/grub.cfg.j2"))?;
            let xkb_layouts = if settings.keyboards_xkb.is_empty() {
                "us".to_string()
            } else {
                settings.keyboards_xkb.join(",")
            };
            let safe_user = sanitize_linux_username(&settings.username);
            let user_data = env.get_template("user-data")?.render(context! {
                linux_locale => &settings.linux_locale,
                xkb_layouts => xkb_layouts,
                timezone_iana => &settings.timezone_iana,
                hostname => sanitize_hostname(&settings.hostname, 63),
                username => safe_user,
                disk_serial => &layout.disk_serial,
            })?;
            let grub_cfg = env.get_template("grub")?.render(context! {
                os_kind => "ubuntu",
            })?;
            files.push(("federal/user-data".to_string(), user_data));
            files.push((
                "federal/meta-data".to_string(),
                "instance-id: federal-ubuntu\n".to_string(),
            ));
            files.push(("federal/grub.cfg".to_string(), grub_cfg));
        }
        OsKind::KaliInstaller { .. } => {
            env.add_template("preseed", include_str!("../templates/preseed.cfg.j2"))?;
            env.add_template("grub", include_str!("../templates/grub.cfg.j2"))?;
            let primary_xkb = settings
                .keyboards_xkb
                .first()
                .map(|s| s.as_str())
                .unwrap_or("us");
            let safe_user = sanitize_linux_username(&settings.username);
            let preseed = env.get_template("preseed")?.render(context! {
                linux_locale => &settings.linux_locale,
                primary_xkb => primary_xkb,
                hostname => sanitize_hostname(&settings.hostname, 63),
                timezone_iana => &settings.timezone_iana,
                full_name => &settings.full_name,
                username => safe_user,
                disk_serial => &layout.disk_serial,
            })?;
            let grub_cfg = env.get_template("grub")?.render(context! {
                os_kind => "kali",
            })?;
            files.push(("federal/preseed.cfg".to_string(), preseed));
            files.push(("federal/grub.cfg".to_string(), grub_cfg));
        }
    }

    Ok(GeneratedFiles { files })
}

fn build_win_prep_disk_cmd(layout: &TargetDiskLayout) -> String {
    let expected_id = &layout.disk_id_hex;
    let fallback_idx = layout.disk_index;
    format!(
        r#"@echo off
setlocal enabledelayedexpansion
set FED_DRV=
for %%d in (C D E F G H I J K L M N O P Q R S T U V W X Y Z) do (
    if exist "%%d:\federal\prep_disk_body.txt" set "FED_DRV=%%d:"
)
if "%FED_DRV%"=="" (
    echo [Federal] Staging partition not found!
    exit /b 1
)

set "EXPECTED_ID={expected_id}"
set "TARGET_DISK="

if not "%EXPECTED_ID%"=="" (
    for /L %%i in (0,1,15) do (
        if "!TARGET_DISK!"=="" (
            (
                echo select disk %%i
                echo detail disk
                echo exit
            ) > "%TEMP%\chk_%%i.txt"
            diskpart /s "%TEMP%\chk_%%i.txt" | findstr /i /c:"%EXPECTED_ID%" >nul 2>&1
            if not errorlevel 1 set "TARGET_DISK=%%i"
            del /f /q "%TEMP%\chk_%%i.txt" >nul 2>&1
        )
    )
)

if "%TARGET_DISK%"=="" (
    if not "%EXPECTED_ID%"=="" (
        echo [Federal] ERROR: Target disk with ID %EXPECTED_ID% not found in WinPE! Aborting to protect data.
        exit /b 1
    )
    set "TARGET_DISK={fallback_idx}"
)

echo [Federal] Verified target disk index: %TARGET_DISK%

(
    echo select disk %TARGET_DISK%
    type "%FED_DRV%\federal\prep_disk_body.txt"
) > "%TEMP%\prep_disk_resolved.txt"

diskpart /s "%TEMP%\prep_disk_resolved.txt"
if errorlevel 1 (
    echo [Federal] Disk partitioning failed!
    exit /b 1
)

(for /f "usebackq delims=" %%L in ("%FED_DRV%\autounattend.xml") do (
    set "line=%%L"
    set "line=!line:__TARGET_DISK_ID__=%TARGET_DISK%!"
    echo(!line!
)) > X:\autounattend_run.xml

exit /b 0
"#
    )
    .replace('\n', "\r\n")
}

fn build_win_prep_disk_body(layout: &TargetDiskLayout) -> String {
    let mut lines = Vec::new();

    if layout.staging_on_target_disk {
        let mut parts = layout.partitions_to_delete.clone();
        parts.sort_unstable_by(|a, b| b.cmp(a));
        for p in parts {
            lines.push(format!("select partition {}", p));
            lines.push("delete partition override".to_string());
        }
    } else {
        lines.push("clean".to_string());
        match layout.firmware {
            FirmwareKind::Uefi => lines.push("convert gpt".to_string()),
            FirmwareKind::Bios => lines.push("convert mbr".to_string()),
        }
    }

    match layout.firmware {
        FirmwareKind::Uefi => {
            lines.push("create partition efi size=100".to_string());
            lines.push("format quick fs=fat32 label=\"System\"".to_string());
            lines.push("create partition msr size=16".to_string());
            lines.push("create partition primary".to_string());
            lines.push("format quick fs=ntfs label=\"Windows\"".to_string());
            lines.push("assign letter=W".to_string());
        }
        FirmwareKind::Bios => {
            lines.push("create partition primary size=500".to_string());
            lines.push("format quick fs=ntfs label=\"System\"".to_string());
            lines.push("active".to_string());
            lines.push("create partition primary".to_string());
            lines.push("format quick fs=ntfs label=\"Windows\"".to_string());
            lines.push("assign letter=W".to_string());
        }
    }

    lines.push("exit".to_string());
    lines.join("\r\n") + "\r\n"
}

fn build_win_post_install_cmd() -> String {
    r#"@echo off
setlocal enabledelayedexpansion
set "FED_DRV=%~1"
if "%FED_DRV%"=="" (
    for %%d in (D E F G H I J K L M N O P Q R S T U V W X Y Z) do (
        if exist "%%d:\federal\post_install.cmd" set "FED_DRV=%%d:"
    )
)
if "%FED_DRV%"=="" exit /b 0

if exist "%FED_DRV%\federal\drivers" (
    pnputil /add-driver "%FED_DRV%\federal\drivers\*.inf" /subdirs /install >nul 2>&1
)

if exist "%FED_DRV%\federal\wifi" (
    for %%f in ("%FED_DRV%\federal\wifi\*.xml") do (
        netsh wlan add profile filename="%%f" user=all >nul 2>&1
    )
)

if exist "%FED_DRV%\federal\bcd_id.txt" (
    for /f "usebackq delims=" %%i in ("%FED_DRV%\federal\bcd_id.txt") do (
        bcdedit /delete %%i /f >nul 2>&1
    )
)

set "FED_LETTER=%FED_DRV:~0,1%"
(
    echo select volume %FED_LETTER%
    echo delete partition override
    echo select volume C
    echo extend
    echo exit
) > "%TEMP%\federal_cleanup.txt"
diskpart /s "%TEMP%\federal_cleanup.txt" >nul 2>&1
del /f /q "%TEMP%\federal_cleanup.txt" >nul 2>&1
exit /b 0
"#
    .replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_windows_uefi() {
        let os = OsKind::Windows {
            has_wim: true,
            has_esd: false,
        };
        let settings = UserSettings::default();
        let layout = TargetDiskLayout {
            disk_index: 0,
            disk_serial: "ABC123".to_string(),
            disk_id_hex: "{11111111-2222-3333-4444-555555555555}".to_string(),
            firmware: FirmwareKind::Uefi,
            staging_on_target_disk: true,
            partitions_to_delete: vec![1, 2, 3],
        };
        let out = generate_for_os(&os, &settings, &layout).unwrap();
        let xml = &out
            .files
            .iter()
            .find(|(p, _)| p == "autounattend.xml")
            .unwrap()
            .1;
        assert!(xml.contains("<PartitionID>3</PartitionID>"));
        assert!(xml.contains("<DiskID>__TARGET_DISK_ID__</DiskID>"));
        assert!(xml.contains("<Key>/IMAGE/INDEX</Key>"));
        assert!(xml.contains("<AutoLogon>"));
        assert!(xml.contains("<HideOnlineAccountScreens>true</HideOnlineAccountScreens>"));
    }

    #[test]
    fn test_generate_ubuntu_and_kali() {
        let settings = UserSettings {
            username: "Алексей".to_string(),
            ..UserSettings::default()
        };
        let layout = TargetDiskLayout {
            disk_index: 1,
            disk_serial: "SN999".to_string(),
            disk_id_hex: String::new(),
            firmware: FirmwareKind::Uefi,
            staging_on_target_disk: false,
            partitions_to_delete: vec![],
        };
        let ub = generate_for_os(
            &OsKind::Ubuntu {
                version: "24.04".into(),
            },
            &settings,
            &layout,
        )
        .unwrap();
        let ud = &ub
            .files
            .iter()
            .find(|(p, _)| p == "federal/user-data")
            .unwrap()
            .1;
        assert!(ud.contains("username: aleksei"));
        assert!(ud.contains("serial: \"SN999*\""));

        let kali = generate_for_os(
            &OsKind::KaliInstaller {
                version: "2025.1".into(),
            },
            &settings,
            &layout,
        )
        .unwrap();
        let ps = &kali
            .files
            .iter()
            .find(|(p, _)| p == "federal/preseed.cfg")
            .unwrap()
            .1;
        assert!(ps.contains("passwd/username string aleksei"));
    }
}
