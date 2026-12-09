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
    /// GPT disk GUID (with braces) or MBR signature in hex.
    pub disk_id_hex: String,
    pub firmware: FirmwareKind,
    pub staging_on_target_disk: bool,
    /// Partitions removed in WinPE: the old Windows partitions on the target
    /// disk. Data partitions and FEDERAL itself are never listed here.
    pub partitions_to_delete: Vec<u32>,
    /// The old boot partition (EFI, or MBR "System Reserved"), reformatted
    /// in place instead of recreated. Its partition GUID stays the same, so
    /// firmware boot entries that point at it keep working; old AMI boards
    /// fall back to legacy devices when that entry goes stale.
    pub reuse_system_partition: Option<u32>,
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
        OsKind::Windows { has_wim, has_esd } => {
            env.add_template(
                "autounattend",
                include_str!("../templates/autounattend.xml.j2"),
            )?;
            let input_locales = if settings.keyboards_win.is_empty() {
                "0409:00000409".to_string()
            } else {
                settings.keyboards_win.join("; ")
            };
            let xml = env.get_template("autounattend")?.render(context! {
                setup_ui_locale => xml_escape(&settings.setup_ui_locale),
                windows_locale => xml_escape(&settings.windows_locale),
                input_locales => xml_escape(&input_locales),
                full_name => xml_escape(&settings.full_name),
                username => xml_escape(&sanitize_windows_username(&settings.username)),
                hostname => xml_escape(&sanitize_hostname(&settings.hostname, 15)),
                timezone_windows => xml_escape(&settings.timezone_windows),
            })?;
            files.push(("autounattend.xml".to_string(), xml));
            let install_rel = if *has_wim || !*has_esd {
                r"sources\install.wim"
            } else {
                r"sources\install.esd"
            };
            files.push((
                "federal/winpe_install.cmd".to_string(),
                build_win_install_cmd(layout, install_rel, settings.windows_image_index.max(1)),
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

/// The script WinPE runs from the FEDERAL partition. It deliberately does
/// not use setup.exe: the image is applied with DISM and made bootable with
/// bcdboot, which behaves the same on every Windows 10/11 ISO, needs no
/// partition numbers in the answer file and skips the TPM/CPU checks.
///
/// The target disk is never looked up by number or ID: `select volume` on the
/// FEDERAL letter puts diskpart's focus on the disk that holds FEDERAL, which
/// is always the target disk.
///
/// The script is kept flat (labels and goto only, no CALL, pipes or
/// parenthesised blocks): cmd in WinPE was seen dropping out of the whole
/// script on a CALL made inside a FOR block.
fn build_win_install_cmd(layout: &TargetDiskLayout, install_rel: &str, image_index: u32) -> String {
    let mut dp = Vec::new();
    let mut parts = layout.partitions_to_delete.clone();
    // Highest first, so deleting one never renumbers the next.
    parts.sort_unstable_by(|a, b| b.cmp(a));
    parts.dedup();
    for p in parts {
        if Some(p) == layout.reuse_system_partition {
            continue;
        }
        dp.push(format!("select partition {}", p));
        dp.push("delete partition override".to_string());
    }
    let sys_fs = match layout.firmware {
        FirmwareKind::Uefi => "fat32",
        FirmwareKind::Bios => "ntfs",
    };
    if let Some(n) = layout.reuse_system_partition {
        dp.push(format!("select partition {}", n));
        dp.push(format!("format quick fs={} label=\"System\"", sys_fs));
        dp.push("assign letter=%SYS_L%".to_string());
        if layout.firmware == FirmwareKind::Bios {
            dp.push("active".to_string());
        }
    }
    let new_sys = layout.reuse_system_partition.is_none();
    match layout.firmware {
        FirmwareKind::Uefi => {
            if new_sys {
                dp.push("create partition efi size=260".to_string());
                dp.push("format quick fs=fat32 label=\"System\"".to_string());
                dp.push("assign letter=%SYS_L%".to_string());
            }
            dp.push("create partition msr size=16".to_string());
            dp.push("create partition primary".to_string());
            dp.push("format quick fs=ntfs label=\"Windows\"".to_string());
            dp.push("assign letter=%WIN_L%".to_string());
        }
        FirmwareKind::Bios => {
            if new_sys {
                dp.push("create partition primary size=500".to_string());
                dp.push("format quick fs=ntfs label=\"System\"".to_string());
                dp.push("assign letter=%SYS_L%".to_string());
                dp.push("active".to_string());
            }
            dp.push("create partition primary".to_string());
            dp.push("format quick fs=ntfs label=\"Windows\"".to_string());
            dp.push("assign letter=%WIN_L%".to_string());
        }
    }
    dp.push("exit".to_string());
    let dp_lines: String = dp
        .iter()
        .map(|l| format!(">> \"%DP%\" echo {}\n", l))
        .collect();

    let boot_lines = match layout.firmware {
        FirmwareKind::Uefi => {
            concat!(
                "\"%BCDBOOT%\" %WIN_L%:\\Windows /s %SYS_L%: /f UEFI >> \"%LOG%\" 2>&1\n",
                "if errorlevel 1 goto boot_failed\n",
                "rem Firmware that lost its boot entry still finds this path.\n",
                "if not exist %SYS_L%:\\EFI\\Boot mkdir %SYS_L%:\\EFI\\Boot\n",
                "copy /y %SYS_L%:\\EFI\\Microsoft\\Boot\\bootmgfw.efi %SYS_L%:\\EFI\\Boot\\bootx64.efi >> \"%LOG%\" 2>&1\n",
            )
            .to_string()
        }
        FirmwareKind::Bios => {
            "\"%BCDBOOT%\" %WIN_L%:\\Windows /s %SYS_L%: /f BIOS >> \"%LOG%\" 2>&1\nif errorlevel 1 goto boot_failed\nif exist \"%FED_DRV%\\boot\\bootsect.exe\" \"%FED_DRV%\\boot\\bootsect.exe\" /nt60 %SYS_L%: /mbr >> \"%LOG%\" 2>&1\n".to_string()
        }
    };

    let script = r#"@echo off
setlocal
set "FED_DRV=%~1"
if "%FED_DRV%"=="" goto no_drive
set "FED_LETTER=%FED_DRV:~0,1%"
set "LOG=%FED_DRV%\federal\winpe.log"
set "DP=%TEMP%\federal_diskpart.txt"

set "SYS_L="
set "WIN_L="
for %%L in (S T U V) do if not defined SYS_L if not exist %%L:\ set "SYS_L=%%L"
for %%L in (W R Q P O) do if not defined WIN_L if not exist %%L:\ set "WIN_L=%%L"
if not defined SYS_L goto no_letters
if not defined WIN_L goto no_letters

echo [Federal] Step 1/4: partitioning the disk that holds %FED_DRV%
>> "%LOG%" echo [Federal] Step 1/4: partitioning, system=%SYS_L%: windows=%WIN_L%:
> "%DP%" echo select volume %FED_LETTER%
@@DISKPART@@type "%DP%" >> "%LOG%"
diskpart /s "%DP%" >> "%LOG%" 2>&1
if errorlevel 1 goto diskpart_failed
if not exist %WIN_L%:\ goto diskpart_failed
if not exist %SYS_L%:\ goto diskpart_failed

echo [Federal] Step 2/4: copying Windows, this takes 10-30 minutes...
>> "%LOG%" echo [Federal] Step 2/4: dism /Apply-Image index @@INDEX@@
dism /Apply-Image /ImageFile:"%FED_DRV%\@@INSTALL@@" /Index:@@INDEX@@ /ApplyDir:%WIN_L%:\ /ScratchDir:"%FED_DRV%\federal" /LogPath:"%FED_DRV%\federal\dism_apply.log"
if errorlevel 1 goto dism_failed

echo [Federal] Step 3/4: answer file and drivers
>> "%LOG%" echo [Federal] Step 3/4: answer file and drivers
if not exist "%WIN_L%:\Windows\Panther" mkdir "%WIN_L%:\Windows\Panther"
copy /y "%FED_DRV%\autounattend.xml" "%WIN_L%:\Windows\Panther\unattend.xml" >> "%LOG%" 2>&1
if errorlevel 1 goto unattend_failed
if not exist "%FED_DRV%\federal\drivers" goto drivers_done
dism /Image:%WIN_L%:\ /Add-Driver /Driver:"%FED_DRV%\federal\drivers" /Recurse /ScratchDir:"%FED_DRV%\federal" /LogPath:"%FED_DRV%\federal\dism_drivers.log" >> "%LOG%" 2>&1
>> "%LOG%" echo [Federal] driver injection finished with %ERRORLEVEL% (not fatal)
:drivers_done

echo [Federal] Step 4/4: boot loader
>> "%LOG%" echo [Federal] Step 4/4: boot loader
set "BCDBOOT=%WIN_L%:\Windows\System32\bcdboot.exe"
if not exist "%BCDBOOT%" set "BCDBOOT=bcdboot.exe"
@@BOOT@@
echo [Federal] Done, restarting into the new Windows
>> "%LOG%" echo [Federal] Done
exit /b 0

:no_drive
echo [Federal] ERROR: FEDERAL drive was not passed to the script
exit /b 1

:no_letters
echo [Federal] ERROR: no free drive letters for the new partitions
>> "%LOG%" echo [Federal] ERROR: no free drive letters
exit /b 1

:diskpart_failed
echo [Federal] ERROR: partitioning failed, details in %LOG%
>> "%LOG%" echo [Federal] ERROR: diskpart failed
exit /b 1

:dism_failed
echo [Federal] ERROR: applying the image failed, details in %FED_DRV%\federal\dism_apply.log
>> "%LOG%" echo [Federal] ERROR: dism /Apply-Image failed
exit /b 1

:unattend_failed
echo [Federal] ERROR: could not copy the answer file
>> "%LOG%" echo [Federal] ERROR: answer file copy failed
exit /b 1

:boot_failed
echo [Federal] ERROR: bcdboot failed, details in %LOG%
>> "%LOG%" echo [Federal] ERROR: bcdboot failed
exit /b 1
"#;
    script
        .replace("@@DISKPART@@", &dp_lines)
        .replace("@@BOOT@@", &boot_lines)
        .replace("@@INSTALL@@", install_rel)
        .replace("@@INDEX@@", &image_index.to_string())
        .replace('\n', "\r\n")
}

/// Runs once at the first logon of the new Windows (copied to %TEMP%
/// first, because it deletes the partition it came from). Flat for the same
/// reason as the WinPE script.
fn build_win_post_install_cmd() -> String {
    r#"@echo off
setlocal
set "FED_DRV=%~1"
if "%FED_DRV%"=="" exit /b 0
if not exist "%FED_DRV%\federal\post_install.cmd" exit /b 0
set "FED_LETTER=%FED_DRV:~0,1%"
set "LOG=%WINDIR%\Temp\federal_post.log"
> "%LOG%" echo [Federal] post-install from %FED_DRV%

if not exist "%FED_DRV%\federal\drivers" goto drivers_done
pnputil /add-driver "%FED_DRV%\federal\drivers\*.inf" /subdirs /install >> "%LOG%" 2>&1
:drivers_done

if not exist "%FED_DRV%\federal\wifi" goto wifi_done
for %%f in ("%FED_DRV%\federal\wifi\*.xml") do netsh wlan add profile filename="%%f" user=all >> "%LOG%" 2>&1
:wifi_done

set "DP=%TEMP%\federal_cleanup.txt"
> "%DP%" echo select volume %FED_LETTER%
>> "%DP%" echo delete partition override
>> "%DP%" echo select volume C
>> "%DP%" echo extend
>> "%DP%" echo exit
diskpart /s "%DP%" >> "%LOG%" 2>&1
del /f /q "%DP%" > nul 2>&1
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
            reuse_system_partition: Some(1),
        };
        let out = generate_for_os(&os, &settings, &layout).unwrap();
        let xml = &out
            .files
            .iter()
            .find(|(p, _)| p == "autounattend.xml")
            .unwrap()
            .1;
        assert!(!xml.contains("windowsPE"));
        assert!(xml.contains("<AutoLogon>"));
        assert!(xml.contains("<HideOnlineAccountScreens>true</HideOnlineAccountScreens>"));

        let cmd = &out
            .files
            .iter()
            .find(|(p, _)| p == "federal/winpe_install.cmd")
            .unwrap()
            .1;
        // Partitions go highest first, and the disk is picked by volume.
        // EFI partition 1 is kept and reformatted, never deleted.
        let sel = cmd.find("echo select volume %FED_LETTER%").unwrap();
        let p3 = cmd.find("echo select partition 3").unwrap();
        let p1 = cmd.find("echo select partition 1").unwrap();
        assert!(sel < p3 && p3 < p1);
        assert_eq!(cmd.matches("delete partition override").count(), 2);
        assert!(!cmd.contains("create partition efi"));
        assert!(cmd.contains("bootx64.efi"));
        assert!(cmd.contains(r#"/ImageFile:"%FED_DRV%\sources\install.wim" /Index:1 "#));
        assert!(cmd.contains("/f UEFI"));
        assert!(!cmd.contains("call "));
        assert!(!cmd.contains(" | "));
        assert!(!cmd.replace("\r\n", "").contains('\n'));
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
            reuse_system_partition: None,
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
