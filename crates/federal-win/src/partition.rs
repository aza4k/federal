use crate::disks::DiskInfo;
use crate::ps::run_powershell;
use anyhow::{Context, Result};
use federal_core::FirmwareKind;

#[derive(Debug, Clone)]
pub struct StagingPartition {
    pub disk_index: u32,
    pub disk_id_hex: String,
    pub partition_number: u32,
    pub drive_letter: char,
    pub was_c_shrunk: bool,
    pub original_c_size: u64,
    pub on_target_disk: bool,
}

impl StagingPartition {
    pub fn root_path(&self) -> String {
        format!("{}:\\", self.drive_letter)
    }
}

/// Space for the ISO contents plus room for drivers and the patched boot.wim.
pub fn staging_size_mb(iso_size_bytes: u64) -> u64 {
    iso_size_bytes / (1024 * 1024) + 1536
}

/// Creates the NTFS partition labelled FEDERAL that holds the installer files.
/// System disk: FEDERAL goes into existing unallocated space when there is
/// enough, otherwise C: is shrunk to make room.
/// Any other disk: the disk is wiped and FEDERAL is placed at its very end,
/// leaving the front free for the new OS. C: is not touched in that case.
pub fn create_staging_partition(
    target_disk: &DiskInfo,
    firmware: FirmwareKind,
    size_mb: u64,
) -> Result<StagingPartition> {
    let size_bytes = size_mb * 1024 * 1024;

    if target_disk.is_system_disk {
        let script = format!(
            r#"
$ErrorActionPreference = 'Stop'
$need = [uint64]{size_bytes}
$cPart = Get-Partition -DriveLetter C
$origSize = [uint64]$cPart.Size
$shrunk = $false
if ([uint64](Get-Disk -Number $cPart.DiskNumber).LargestFreeExtent -lt ($need + 16MB)) {{
    Resize-Partition -DriveLetter C -Size ($origSize - $need)
    $shrunk = $true
}}
$newPart = New-Partition -DiskNumber $cPart.DiskNumber -Size $need
$null = Format-Volume -Partition $newPart -FileSystem NTFS -NewFileSystemLabel 'FEDERAL' -Confirm:$false
$newPart | Add-PartitionAccessPath -AssignDriveLetter
$newPart = Get-Partition -DiskNumber $newPart.DiskNumber -PartitionNumber $newPart.PartitionNumber
$d = Get-Disk -Number $cPart.DiskNumber
$diskId = if ($d.PartitionStyle -eq 'GPT' -and $d.Guid) {{ [string]$d.Guid }} elseif ($d.Signature) {{ "{{0:X8}}" -f [uint32]$d.Signature }} else {{ "" }}
[PSCustomObject]@{{
    disk_index = [uint32]$newPart.DiskNumber
    disk_id_hex = $diskId
    partition_number = [uint32]$newPart.PartitionNumber
    drive_letter = [string]$newPart.DriveLetter
    original_c_size = $origSize
    shrunk = $shrunk
}} | ConvertTo-Json -Compress
"#
        );

        let json =
            run_powershell(&script).context("Не удалось создать временный раздел FEDERAL")?;
        let val: serde_json::Value = serde_json::from_str(&json)?;
        let disk_index = val["disk_index"].as_u64().unwrap_or(0) as u32;
        let disk_id_hex = val["disk_id_hex"]
            .as_str()
            .unwrap_or(&target_disk.disk_id_hex)
            .to_string();
        let partition_number = val["partition_number"].as_u64().unwrap_or(0) as u32;
        let letter = val["drive_letter"]
            .as_str()
            .and_then(|s| s.chars().next())
            .context("Раздел создан без буквы диска")?;
        let original_c_size = val["original_c_size"].as_u64().unwrap_or(0);
        let was_c_shrunk = val["shrunk"].as_bool().unwrap_or(true);

        Ok(StagingPartition {
            disk_index,
            disk_id_hex,
            partition_number,
            drive_letter: letter,
            was_c_shrunk,
            original_c_size,
            on_target_disk: true,
        })
    } else {
        let style = match firmware {
            FirmwareKind::Uefi => "GPT",
            FirmwareKind::Bios => "MBR",
        };
        let disk_num = target_disk.index;
        let script = format!(
            r#"
$ErrorActionPreference = 'Stop'
$need = [uint64]{size_bytes}
$diskNum = {disk_num}
Set-Disk -Number $diskNum -IsOffline $false -ErrorAction SilentlyContinue
Set-Disk -Number $diskNum -IsReadOnly $false -ErrorAction SilentlyContinue
Clear-Disk -Number $diskNum -RemoveData -RemoveOEM -Confirm:$false -ErrorAction SilentlyContinue
Initialize-Disk -Number $diskNum -PartitionStyle {style} -ErrorAction SilentlyContinue
$d = Get-Disk -Number $diskNum
$frontSize = [uint64]($d.LargestFreeExtent - $need - 4194304)
if ($frontSize -lt 1073741824) {{
    throw "Недостаточно места на выбранном диске"
}}
$tmpPart = New-Partition -DiskNumber $diskNum -Size $frontSize
$fedPart = New-Partition -DiskNumber $diskNum -Size $need
Remove-Partition -DiskNumber $diskNum -PartitionNumber $tmpPart.PartitionNumber -Confirm:$false
$null = Format-Volume -Partition $fedPart -FileSystem NTFS -NewFileSystemLabel 'FEDERAL' -Confirm:$false
$fedPart | Add-PartitionAccessPath -AssignDriveLetter
$fedPart = Get-Partition -DiskNumber $fedPart.DiskNumber -PartitionNumber $fedPart.PartitionNumber
$d = Get-Disk -Number $diskNum
$diskId = if ($d.PartitionStyle -eq 'GPT' -and $d.Guid) {{ [string]$d.Guid }} elseif ($d.Signature) {{ "{{0:X8}}" -f [uint32]$d.Signature }} else {{ "" }}
[PSCustomObject]@{{
    disk_index = [uint32]$fedPart.DiskNumber
    disk_id_hex = $diskId
    partition_number = [uint32]$fedPart.PartitionNumber
    drive_letter = [string]$fedPart.DriveLetter
}} | ConvertTo-Json -Compress
"#
        );

        let json = run_powershell(&script)
            .context("Не удалось подготовить выбранный диск для установки")?;
        let val: serde_json::Value = serde_json::from_str(&json)?;
        let disk_index = val["disk_index"].as_u64().unwrap_or(disk_num as u64) as u32;
        let disk_id_hex = val["disk_id_hex"]
            .as_str()
            .unwrap_or(&target_disk.disk_id_hex)
            .to_string();
        let partition_number = val["partition_number"].as_u64().unwrap_or(1) as u32;
        let letter = val["drive_letter"]
            .as_str()
            .and_then(|s| s.chars().next())
            .context("Раздел FEDERAL создан без буквы диска")?;

        Ok(StagingPartition {
            disk_index,
            disk_id_hex,
            partition_number,
            drive_letter: letter,
            was_c_shrunk: false,
            original_c_size: 0,
            on_target_disk: true,
        })
    }
}

/// Removes FEDERAL and gives C: its space back. Used on failure and on cancel.
pub fn rollback_staging(staging: &StagingPartition) {
    let script = if staging.was_c_shrunk && staging.original_c_size > 0 {
        format!(
            r#"
$ErrorActionPreference = 'SilentlyContinue'
Remove-Partition -DiskNumber {disk} -PartitionNumber {part} -Confirm:$false
Resize-Partition -DriveLetter C -Size {orig}
"#,
            disk = staging.disk_index,
            part = staging.partition_number,
            orig = staging.original_c_size
        )
    } else {
        format!(
            r#"
$ErrorActionPreference = 'SilentlyContinue'
Remove-Partition -DiskNumber {disk} -PartitionNumber {part} -Confirm:$false
"#,
            disk = staging.disk_index,
            part = staging.partition_number
        )
    };
    let _ = run_powershell(&script);
}
