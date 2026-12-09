//! A FEDERAL partition that is still around when the app starts belongs to
//! an earlier attempt that never finished (failed in WinPE, or the computer
//! was not restarted). It eats disk space and keeps a boot entry around.

use crate::ps::{run_cmd, run_powershell};
use anyhow::Result;

#[derive(Debug, Clone)]
pub struct Leftover {
    pub drive_letter: Option<char>,
    pub disk_number: u32,
    pub partition_number: u32,
    pub size_mb: u64,
    /// Boot entry from federal\bcd_id.txt, if it was written.
    pub bcd_guid: Option<String>,
}

pub fn find_leftovers() -> Result<Vec<Leftover>> {
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }

    #[cfg(windows)]
    {
        let script = r#"
$ErrorActionPreference = 'Stop'
$items = @(Get-Volume -ErrorAction SilentlyContinue | Where-Object { $_.FileSystemLabel -eq 'FEDERAL' } | ForEach-Object {
    $p = $_ | Get-Partition -ErrorAction SilentlyContinue
    if ($p) {
        [PSCustomObject]@{
            letter = if ($_.DriveLetter -and $_.DriveLetter -ne [char]0) { [string]$_.DriveLetter } else { '' }
            disk = [uint32]$p.DiskNumber
            part = [uint32]$p.PartitionNumber
            size_mb = [uint64][math]::Floor([double]$p.Size / 1MB)
        }
    }
})
ConvertTo-Json -InputObject $items -Compress
"#;
        let json = run_powershell(script)?;
        let val: serde_json::Value = serde_json::from_str(&json)?;
        let arr = match val {
            serde_json::Value::Array(a) => a,
            obj @ serde_json::Value::Object(_) => vec![obj],
            _ => Vec::new(),
        };
        Ok(arr
            .into_iter()
            .map(|v| {
                let drive_letter = v["letter"].as_str().and_then(|s| s.chars().next());
                let bcd_guid = drive_letter.and_then(|l| {
                    std::fs::read_to_string(format!("{}:\\federal\\bcd_id.txt", l))
                        .ok()
                        .map(|s| s.trim().to_string())
                        .filter(|s| s.starts_with('{') && s.ends_with('}'))
                });
                Leftover {
                    drive_letter,
                    disk_number: v["disk"].as_u64().unwrap_or(0) as u32,
                    partition_number: v["part"].as_u64().unwrap_or(0) as u32,
                    size_mb: v["size_mb"].as_u64().unwrap_or(0),
                    bcd_guid,
                }
            })
            .collect())
    }
}

/// Deletes the boot entries and the partitions, then lets C: grow back
/// into the freed space when it sits on the same disk.
pub fn remove_leftovers(items: &[Leftover]) -> Result<()> {
    for item in items {
        if let Some(guid) = &item.bcd_guid {
            if let Err(e) = run_cmd("bcdedit", &["/delete", guid, "/f"]) {
                tracing::warn!("Could not delete boot entry {}: {:#}", guid, e);
            }
        }
        run_powershell(&format!(
            "$ErrorActionPreference = 'Stop'\nRemove-Partition -DiskNumber {} -PartitionNumber {} -Confirm:$false",
            item.disk_number, item.partition_number
        ))?;
    }

    let grow = r#"
$c = Get-Partition -DriveLetter C
$max = (Get-PartitionSupportedSize -DriveLetter C).SizeMax
if ($max -gt $c.Size + 16MB) { Resize-Partition -DriveLetter C -Size $max }
"#;
    if let Err(e) = run_powershell(grow) {
        tracing::warn!("Could not extend C: after cleanup: {:#}", e);
    }
    Ok(())
}
