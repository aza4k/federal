use crate::ps::run_powershell;
#[cfg(windows)]
use anyhow::Context;
use anyhow::Result;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct PartitionInfo {
    pub number: u32,
    pub drive_letter: Option<String>,
    pub size_bytes: u64,
    pub label: String,
    /// Get-Partition .Type: System, Reserved, Basic, Recovery, IFS, ...
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub is_system: bool,
    #[serde(default)]
    pub is_boot: bool,
    #[serde(default)]
    pub is_active: bool,
}

impl PartitionInfo {
    /// Partitions that belong to the installed Windows: the boot loader
    /// partition, MSR, C: and the recovery partition. Anything else (a data
    /// partition on the same disk) is left alone on reinstall.
    pub fn belongs_to_windows(&self) -> bool {
        self.is_system
            || self.is_boot
            || self.is_active
            || matches!(self.kind.as_str(), "System" | "Reserved" | "Recovery")
            || self
                .drive_letter
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case("C"))
    }
}

#[derive(Debug, Clone)]
pub struct DiskInfo {
    pub index: u32,
    pub model: String,
    pub serial: String,
    pub disk_id_hex: String,
    pub size_bytes: u64,
    pub bus_type: String,
    pub partition_style: String,
    pub is_system_disk: bool,
    pub is_removable: bool,
    pub partitions: Vec<PartitionInfo>,
}

impl DiskInfo {
    pub fn size_gb(&self) -> f64 {
        self.size_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn kind_label(&self) -> &'static str {
        if self.is_system_disk {
            "Системный"
        } else if self.is_removable {
            "Съёмный USB"
        } else {
            "Дополнительный"
        }
    }

    pub fn has_drive_letter(&self, letter: char) -> bool {
        self.partitions.iter().any(|p| {
            p.drive_letter
                .as_deref()
                .and_then(|s| s.chars().next())
                .is_some_and(|c| c.eq_ignore_ascii_case(&letter))
        })
    }
}

pub fn list_disks() -> Result<Vec<DiskInfo>> {
    #[cfg(not(windows))]
    {
        Ok(vec![DiskInfo {
            index: 0,
            model: "NVMe Demo SSD".to_string(),
            serial: "DEMO001".to_string(),
            disk_id_hex: "{11111111-2222-3333-4444-555555555555}".to_string(),
            size_bytes: 256 * 1024 * 1024 * 1024,
            bus_type: "NVMe".to_string(),
            partition_style: "GPT".to_string(),
            is_system_disk: true,
            is_removable: false,
            partitions: vec![],
        }])
    }

    #[cfg(windows)]
    {
        let script = r#"
$ErrorActionPreference = 'Stop'
$disks = Get-Disk | Where-Object { $_.Size -gt 0 } | Sort-Object Number
$result = @()
foreach ($d in $disks) {
    $parts = Get-Partition -DiskNumber $d.Number -ErrorAction SilentlyContinue | ForEach-Object {
        $vol = $_ | Get-Volume -ErrorAction SilentlyContinue
        [PSCustomObject]@{
            number = [uint32]$_.PartitionNumber
            drive_letter = if ($_.DriveLetter -and $_.DriveLetter -ne [char]0) { [string]$_.DriveLetter } else { $null }
            size_bytes = [uint64]$_.Size
            label = if ($vol -and $vol.FileSystemLabel) { [string]$vol.FileSystemLabel } else { "" }
            kind = [string]$_.Type
            is_system = [bool]$_.IsSystem
            is_boot = [bool]$_.IsBoot
            is_active = [bool]$_.IsActive
        }
    }
    $diskId = ""
    if ($d.PartitionStyle -eq 'GPT' -and $d.Guid) {
        $diskId = [string]$d.Guid
    } elseif ($d.PartitionStyle -eq 'MBR' -and $d.Signature) {
        $diskId = "{0:X8}" -f [uint32]$d.Signature
    }
    $result += [PSCustomObject]@{
        index = [uint32]$d.Number
        model = [string]$d.FriendlyName
        serial = if ($d.SerialNumber) { [string]$d.SerialNumber.Trim() } else { "" }
        disk_id_hex = $diskId
        size_bytes = [uint64]$d.Size
        bus_type = [string]$d.BusType
        partition_style = [string]$d.PartitionStyle
        is_system_disk = [bool]($d.IsSystem -or $d.IsBoot)
        is_removable = [bool]($d.BusType -eq 'USB')
        partitions = @($parts)
    }
}
$result | ConvertTo-Json -Depth 4 -Compress
"#;
        let json = run_powershell(script)?;
        if json.is_empty() {
            return Ok(Vec::new());
        }
        let val: serde_json::Value = serde_json::from_str(&json)?;
        let arr = match val {
            serde_json::Value::Array(a) => a,
            obj @ serde_json::Value::Object(_) => vec![obj],
            _ => Vec::new(),
        };

        let mut disks = Vec::new();
        for item in arr {
            let partitions: Vec<PartitionInfo> = item
                .get("partitions")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            disks.push(DiskInfo {
                index: item["index"].as_u64().unwrap_or(0) as u32,
                model: item["model"].as_str().unwrap_or("Disk").to_string(),
                serial: item["serial"].as_str().unwrap_or("").to_string(),
                disk_id_hex: item["disk_id_hex"].as_str().unwrap_or("").to_string(),
                size_bytes: item["size_bytes"].as_u64().unwrap_or(0),
                bus_type: item["bus_type"].as_str().unwrap_or("Unknown").to_string(),
                partition_style: item["partition_style"]
                    .as_str()
                    .unwrap_or("RAW")
                    .to_string(),
                is_system_disk: item["is_system_disk"].as_bool().unwrap_or(false),
                is_removable: item["is_removable"].as_bool().unwrap_or(false),
                partitions,
            });
        }
        Ok(disks)
    }
}

/// Room for the FEDERAL partition on the system disk.
#[derive(Debug, Clone, Default)]
pub struct SystemDiskSpace {
    /// How far C: can shrink, as Windows reports it.
    pub c_shrink_mb: u64,
    /// Largest unallocated area already on the disk.
    pub free_extent_mb: u64,
    /// Set when Windows refused to report the shrink size.
    pub shrink_error: Option<String>,
}

pub fn system_disk_space() -> Result<SystemDiskSpace> {
    #[cfg(not(windows))]
    {
        Ok(SystemDiskSpace {
            c_shrink_mb: 50_000,
            free_extent_mb: 0,
            shrink_error: None,
        })
    }

    #[cfg(windows)]
    {
        // Get-PartitionSupportedSize fails on some machines (for example
        // with the defrag service disabled), so its error is reported
        // separately instead of failing the whole query.
        let script = r#"
$ErrorActionPreference = 'Stop'
$p = Get-Partition -DriveLetter C
$d = Get-Disk -Number $p.DiskNumber
$shrink = 0
$err = ''
try {
    $s = Get-PartitionSupportedSize -DiskNumber $p.DiskNumber -PartitionNumber $p.PartitionNumber
    $shrink = [math]::Floor(([double]$p.Size - [double]$s.SizeMin) / 1MB)
    if ($shrink -lt 0) { $shrink = 0 }
} catch {
    $err = [string]$_.Exception.Message
}
[PSCustomObject]@{
    shrink_mb = [uint64]$shrink
    free_mb = [uint64][math]::Floor([double]$d.LargestFreeExtent / 1MB)
    error = $err
} | ConvertTo-Json -Compress
"#;
        let json = run_powershell(script)?;
        let val: serde_json::Value = serde_json::from_str(&json)
            .with_context(|| format!("Неожиданный ответ PowerShell: {}", json))?;
        let shrink_error = val["error"]
            .as_str()
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .map(str::to_string);
        Ok(SystemDiskSpace {
            c_shrink_mb: val["shrink_mb"].as_u64().unwrap_or(0),
            free_extent_mb: val["free_mb"].as_u64().unwrap_or(0),
            shrink_error,
        })
    }
}
