use crate::ps::{run_cmd, run_powershell};
use anyhow::{Context, Result};
use federal_core::{detect_iso, detect_mounted_dir, IsoError, IsoInfo, UserSettings};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct WimImageInfo {
    pub index: u32,
    pub name: String,
    pub default_language: Option<String>,
}

/// Pure-UDF images (most Windows ISOs) have no ISO 9660 tree we can read,
/// so for those we mount the image and look at the files instead.
pub fn detect_iso_with_fallback(path: &Path) -> Result<IsoInfo, IsoError> {
    match detect_iso(path) {
        Ok(info) => Ok(info),
        Err(IsoError::InvalidFormat) | Err(IsoError::UnsupportedOs) => {
            #[cfg(windows)]
            {
                if let Ok((drive_root, label)) = mount_iso(path) {
                    let res = detect_mounted_dir(path, &drive_root, &label);
                    let _ = dismount_iso(path);
                    if let Ok(info) = res {
                        return Ok(info);
                    }
                }
            }
            Err(IsoError::UnsupportedOs)
        }
        Err(e) => Err(e),
    }
}

pub fn mount_iso(iso_path: &Path) -> Result<(PathBuf, String)> {
    let escaped = iso_path.to_string_lossy().replace('\'', "''");
    let script = format!(
        r#"
$ErrorActionPreference = 'Stop'
$img = Get-DiskImage -ImagePath '{escaped}'
if (-not $img.Attached) {{ $img = Mount-DiskImage -ImagePath '{escaped}' -PassThru }}
$vol = $null
for ($i = 0; $i -lt 20; $i++) {{
    $vol = $img | Get-Volume -ErrorAction SilentlyContinue
    if ($vol -and $vol.DriveLetter) {{ break }}
    Start-Sleep -Milliseconds 250
}}
if (-not $vol -or -not $vol.DriveLetter) {{ throw 'ISO mounted without a drive letter' }}
[PSCustomObject]@{{
    letter = [string]$vol.DriveLetter
    label = if ($vol.FileSystemLabel) {{ [string]$vol.FileSystemLabel }} else {{ "" }}
}} | ConvertTo-Json -Compress
"#
    );
    let json = run_powershell(&script).context("Не удалось смонтировать ISO-образ")?;
    let val: serde_json::Value = serde_json::from_str(&json)?;
    let letter = val["letter"]
        .as_str()
        .context("Смонтированный образ не получил букву диска")?;
    let label = val["label"].as_str().unwrap_or("").to_string();
    Ok((PathBuf::from(format!("{}:\\", letter)), label))
}

pub fn dismount_iso(iso_path: &Path) -> Result<()> {
    let escaped = iso_path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "Dismount-DiskImage -ImagePath '{}' -ErrorAction SilentlyContinue",
        escaped
    );
    let _ = run_powershell(&script);
    Ok(())
}

/// Image indexes, names and default language from install.wim / install.esd.
pub fn inspect_wim_images(staging_root: &Path, is_esd: bool) -> Vec<WimImageInfo> {
    let wim_name = if is_esd {
        "sources\\install.esd"
    } else {
        "sources\\install.wim"
    };
    let wim_path = staging_root.join(wim_name);
    if !wim_path.exists() {
        return Vec::new();
    }

    let script = format!(
        r#"
$ErrorActionPreference = 'Stop'
Get-WindowsImage -ImagePath '{}' | ForEach-Object {{
    $detail = Get-WindowsImage -ImagePath '{}' -Index $_.ImageIndex -ErrorAction SilentlyContinue
    [PSCustomObject]@{{
        index = [uint32]$_.ImageIndex
        name = [string]$_.ImageName
        lang = if ($detail -and $detail.Languages -and $detail.Languages.Count -gt 0) {{ [string]$detail.Languages[0] }} else {{ "" }}
    }}
}} | ConvertTo-Json -Compress
"#,
        wim_path.to_string_lossy().replace('\'', "''"),
        wim_path.to_string_lossy().replace('\'', "''")
    );

    let Ok(json) = run_powershell(&script) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&json) else {
        return Vec::new();
    };
    let arr = match val {
        serde_json::Value::Array(a) => a,
        obj @ serde_json::Value::Object(_) => vec![obj],
        _ => Vec::new(),
    };

    arr.into_iter()
        .map(|v| WimImageInfo {
            index: v["index"].as_u64().unwrap_or(1) as u32,
            name: v["name"].as_str().unwrap_or("").to_string(),
            default_language: v["lang"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string()),
        })
        .collect()
}

/// Pick the image whose name matches the current edition (Pro, Home, ...).
pub fn select_best_wim_index(images: &[WimImageInfo], host_edition: &str) -> (u32, Option<String>) {
    if images.is_empty() {
        return (1, None);
    }
    let host_lower = host_edition.to_lowercase();
    let keyword = if host_lower.contains("pro") {
        "pro"
    } else if host_lower.contains("home") || host_lower.contains("домашняя") {
        "home"
    } else if host_lower.contains("enterprise") || host_lower.contains("корпоративная")
    {
        "enterprise"
    } else if host_lower.contains("education") {
        "education"
    } else {
        ""
    };

    if !keyword.is_empty() {
        if let Some(found) = images
            .iter()
            .find(|img| img.name.to_lowercase().contains(keyword))
        {
            return (found.index, found.default_language.clone());
        }
    }
    (images[0].index, images[0].default_language.clone())
}

/// Make WinPE (boot.wim, index 2) run prep_disk.cmd and then setup.exe
/// with our answer file instead of showing the normal setup UI.
pub fn patch_boot_wim(staging_root: &Path, run_id: &str) -> Result<()> {
    let boot_wim = staging_root.join("sources\\boot.wim");
    let mount_dir = std::env::temp_dir().join("federal_wim_mount");
    let _ = std::fs::remove_dir_all(&mount_dir);
    std::fs::create_dir_all(&mount_dir)?;

    let winpeshl_ini = "[LaunchApps]\r\n%SYSTEMDRIVE%\\Windows\\System32\\cmd.exe, /c X:\\Windows\\System32\\federal_boot.cmd\r\n";
    // Messages stay in English: the WinPE console can't show Cyrillic.
    // The real work is in federal\winpe_install.cmd on the FEDERAL
    // partition; it runs in its own cmd, so even a crash there lands here
    // and leaves the window open instead of rebooting silently.
    let boot_cmd = format!(
        r#"@echo off
setlocal
echo [Federal] Starting WinPE...
wpeinit
set FED_DRV=
for %%d in (C D E F G H I J K L M N O P Q R S T U V W X Y Z) do if exist "%%d:\federal\run-{run_id}.id" set "FED_DRV=%%d:"
if "%FED_DRV%"=="" goto no_staging
set "LOG=%FED_DRV%\federal\winpe.log"
> "%LOG%" echo [Federal] WinPE started, staging %FED_DRV%

cmd /c ""%FED_DRV%\federal\winpe_install.cmd" %FED_DRV%"
set "RC=%ERRORLEVEL%"
>> "%LOG%" echo [Federal] winpe_install.cmd exited with %RC%
if not "%RC%"=="0" goto fail
wpeutil reboot
exit /b 0

:no_staging
echo [Federal] ERROR: partition FEDERAL for this run was not found.
echo The disk controller may need a driver that WinPE does not have.
goto hold

:fail
echo.
echo [Federal] Installation stopped. Logs are in %FED_DRV%\federal
:hold
echo Type "exit" to restart the computer.
cmd /k
"#
    )
    .replace('\n', "\r\n");

    let boot_wim_str = boot_wim.to_string_lossy().to_string();
    let mount_str = mount_dir.to_string_lossy().to_string();

    run_cmd(
        "dism",
        &[
            "/Mount-Image",
            &format!("/ImageFile:{}", boot_wim_str),
            "/Index:2",
            &format!("/MountDir:{}", mount_str),
        ],
    )
    .context("Не удалось смонтировать boot.wim через DISM")?;

    let patch_res = (|| -> Result<()> {
        let sys32 = mount_dir.join("Windows\\System32");
        std::fs::write(sys32.join("winpeshl.ini"), winpeshl_ini)?;
        std::fs::write(sys32.join("federal_boot.cmd"), boot_cmd)?;
        // Disk controller drivers (Intel RST/VMD, vendor NVMe, RAID) of
        // this machine, so WinPE sees the disk FEDERAL lives on.
        let storage = staging_root.join("federal\\drivers\\storage");
        if storage.is_dir() {
            if let Err(e) = run_cmd(
                "dism",
                &[
                    &format!("/Image:{}", mount_str),
                    "/Add-Driver",
                    &format!("/Driver:{}", storage.to_string_lossy()),
                    "/Recurse",
                ],
            ) {
                tracing::warn!("Storage drivers were not added to boot.wim: {:#}", e);
            }
        }
        Ok(())
    })();

    let unmount_arg = if patch_res.is_ok() {
        "/Commit"
    } else {
        "/Discard"
    };
    let unmount_res = run_cmd(
        "dism",
        &[
            "/Unmount-Image",
            &format!("/MountDir:{}", mount_str),
            unmount_arg,
        ],
    );
    let _ = std::fs::remove_dir_all(&mount_dir);

    patch_res?;
    unmount_res.context("Не удалось сохранить изменения в boot.wim")?;
    Ok(())
}

/// Copy the mounted ISO to the staging partition. Progress is reported as 0..100.
pub fn copy_iso_contents<F>(src_root: &Path, dst_root: &Path, mut on_progress: F) -> Result<()>
where
    F: FnMut(f32),
{
    let mut files = Vec::new();
    let mut total_bytes: u64 = 0;
    collect_files(src_root, src_root, &mut files, &mut total_bytes)?;
    let total_bytes = total_bytes.max(1);
    let mut copied_bytes: u64 = 0;

    for (rel, size) in files {
        let src = src_root.join(&rel);
        let dst = dst_root.join(&rel);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&src, &dst)
            .with_context(|| format!("Ошибка копирования файла {}", rel.display()))?;
        // Files on a mounted ISO are read-only and copy() keeps that flag.
        // DISM refuses to mount a read-only boot.wim, so drop it here.
        let mut perms = std::fs::metadata(&dst)?.permissions();
        if perms.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            std::fs::set_permissions(&dst, perms)?;
        }
        copied_bytes += size;
        on_progress((copied_bytes as f32 / total_bytes as f32) * 100.0);
    }

    Ok(())
}

fn collect_files(
    base: &Path,
    cur: &Path,
    out: &mut Vec<(PathBuf, u64)>,
    total: &mut u64,
) -> Result<()> {
    for entry in std::fs::read_dir(cur)? {
        let entry = entry?;
        let path = entry.path();
        let meta = entry.metadata()?;
        if meta.is_dir() {
            collect_files(base, &path, out, total)?;
        } else if meta.is_file() {
            let rel = path.strip_prefix(base)?.to_path_buf();
            let sz = meta.len();
            *total += sz;
            out.push((rel, sz));
        }
    }
    Ok(())
}

/// Save current drivers and Wi-Fi profiles so the new Windows gets them on first logon.
/// Exports this machine's third-party drivers to federal\drivers:
/// storage controllers go to `storage` (also injected into boot.wim),
/// network adapters to `net`, everything else to `other` but only when it
/// fits on FEDERAL, since GPU packages alone can take gigabytes.
pub fn export_drivers_and_wifi(staging_root: &Path, settings: &UserSettings) -> Result<()> {
    let drv_dir = staging_root.join("federal\\drivers");
    std::fs::create_dir_all(&drv_dir)?;
    let script = format!(
        r#"
$ErrorActionPreference = 'Continue'
$dest = '{dest}'
$letter = '{letter}'
$drivers = @(Get-WindowsDriver -Online -ErrorAction SilentlyContinue)
function Export-Group($list, $sub) {{
    foreach ($d in $list) {{
        $dir = Join-Path (Join-Path $dest $sub) ([IO.Path]::GetFileNameWithoutExtension($d.Driver))
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        $null = & pnputil.exe /export-driver $d.Driver $dir 2>&1
    }}
}}
$storage = @($drivers | Where-Object {{ $_.ClassName -in 'SCSIAdapter','HDC' }})
$net = @($drivers | Where-Object {{ $_.ClassName -eq 'Net' }})
$rest = @($drivers | Where-Object {{ $_.ClassName -notin 'SCSIAdapter','HDC','Net' }})
Export-Group $storage 'storage'
Export-Group $net 'net'
$restBytes = 0
foreach ($d in $rest) {{
    $folder = Split-Path -Parent $d.OriginalFileName
    if ($folder -and (Test-Path $folder)) {{
        $restBytes += (Get-ChildItem -Recurse -File $folder -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
    }}
}}
$free = (Get-Volume -DriveLetter $letter).SizeRemaining
$other = $false
if ($rest.Count -gt 0 -and ($restBytes + 300MB) -lt $free) {{
    Export-Group $rest 'other'
    $other = $true
}}
"storage=$($storage.Count) net=$($net.Count) other=$($rest.Count) copied_other=$other size_other_mb=$([math]::Round($restBytes / 1MB))"
"#,
        dest = drv_dir.to_string_lossy().replace('\'', "''"),
        letter = staging_root.to_string_lossy().chars().next().unwrap_or('C'),
    );
    match crate::ps::run_powershell(&script) {
        Ok(out) => tracing::info!("Driver export: {}", out.trim()),
        Err(e) => tracing::warn!("Driver export failed, continuing without drivers: {:#}", e),
    }

    if !settings.wifi_profiles.is_empty() {
        let wifi_dir = staging_root.join("federal/wifi");
        std::fs::create_dir_all(&wifi_dir)?;
        for (i, prof) in settings.wifi_profiles.iter().enumerate() {
            let p = wifi_dir.join(format!("wifi_{}.xml", i));
            let _ = std::fs::write(p, &prof.xml_content);
        }
    }
    Ok(())
}
