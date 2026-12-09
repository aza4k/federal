use crate::partition::StagingPartition;
use crate::ps::{run_cmd, run_powershell};
use anyhow::{Context, Result};
use federal_core::{FirmwareKind, OsKind};
use std::path::Path;

static GRUB_EFI: &[u8] = include_bytes!("../../../assets/grubx64.efi");
static GRUB_BIOS_BOOT: &[u8] = include_bytes!("../../../assets/grub_boot.img");
static GRUB_BIOS_CORE: &[u8] = include_bytes!("../../../assets/grub_core.img");

#[derive(Debug, Clone, Default)]
pub struct BootRollback {
    pub bcd_guid: Option<String>,
    pub fw_guid: Option<String>,
    pub esp_letter: Option<char>,
    pub bitlocker_suspended: bool,
}

pub fn setup_one_time_boot(
    os_kind: &OsKind,
    firmware: FirmwareKind,
    staging: &StagingPartition,
    bitlocker_active: bool,
    rb: &mut BootRollback,
) -> Result<()> {
    if bitlocker_active {
        match run_cmd(
            "manage-bde",
            &["-protectors", "-disable", "C:", "-RebootCount", "1"],
        ) {
            Ok(_) => rb.bitlocker_suspended = true,
            Err(e) => tracing::warn!("BitLocker suspend failed: {:#}", e),
        }
    }

    match os_kind {
        OsKind::Windows { .. } => {
            setup_windows_boot(firmware, staging, rb)?;
        }
        OsKind::Ubuntu { .. } | OsKind::KaliInstaller { .. } => match firmware {
            FirmwareKind::Uefi => setup_linux_uefi_boot(staging, rb)?,
            FirmwareKind::Bios => setup_linux_bios_boot(staging, rb)?,
        },
    }

    Ok(())
}

fn setup_windows_boot(
    firmware: FirmwareKind,
    staging: &StagingPartition,
    rb: &mut BootRollback,
) -> Result<()> {
    let part_arg = format!("partition={}:", staging.drive_letter);
    // Fails harmlessly when {ramdiskoptions} already exists.
    let _ = run_cmd("bcdedit", &["/create", "{ramdiskoptions}"]);
    run_cmd(
        "bcdedit",
        &["/set", "{ramdiskoptions}", "ramdisksdidevice", &part_arg],
    )?;
    run_cmd(
        "bcdedit",
        &[
            "/set",
            "{ramdiskoptions}",
            "ramdisksdipath",
            r"\boot\boot.sdi",
        ],
    )?;

    let out = run_cmd(
        "bcdedit",
        &[
            "/create",
            "/d",
            "Federal Installer",
            "/application",
            "osloader",
        ],
    )?;
    let guid = extract_guid(&out).context("Не удалось получить GUID записи BCD")?;
    rb.bcd_guid = Some(guid.clone());

    let wim_dev = format!(
        r"ramdisk=[{}:]\sources\boot.wim,{{ramdiskoptions}}",
        staging.drive_letter
    );
    let winload = match firmware {
        FirmwareKind::Uefi => r"\windows\system32\boot\winload.efi",
        FirmwareKind::Bios => r"\windows\system32\boot\winload.exe",
    };

    run_cmd("bcdedit", &["/set", &guid, "device", &wim_dev])?;
    run_cmd("bcdedit", &["/set", &guid, "osdevice", &wim_dev])?;
    run_cmd("bcdedit", &["/set", &guid, "path", winload])?;
    run_cmd("bcdedit", &["/set", &guid, "systemroot", r"\windows"])?;
    run_cmd("bcdedit", &["/set", &guid, "detecthal", "yes"])?;
    run_cmd("bcdedit", &["/set", &guid, "winpe", "yes"])?;
    run_cmd("bcdedit", &["/bootsequence", &guid])?;

    let bcd_id_path = Path::new(&staging.root_path()).join("federal/bcd_id.txt");
    std::fs::write(bcd_id_path, &guid)?;
    Ok(())
}

fn setup_linux_uefi_boot(staging: &StagingPartition, rb: &mut BootRollback) -> Result<()> {
    let esp_letter = find_free_drive_letter().unwrap_or('S');
    run_cmd("mountvol", &[&format!("{}:", esp_letter), "/S"])
        .context("Не удалось смонтировать системный раздел EFI (ESP)")?;
    rb.esp_letter = Some(esp_letter);

    let efi_dir = Path::new(&format!("{}:\\EFI\\federal", esp_letter)).to_path_buf();
    std::fs::create_dir_all(&efi_dir)?;
    std::fs::write(efi_dir.join("grubx64.efi"), GRUB_EFI)?;

    let src_cfg = Path::new(&staging.root_path()).join("federal/grub.cfg");
    if src_cfg.exists() {
        std::fs::copy(&src_cfg, efi_dir.join("grub.cfg"))?;
    }

    let out = run_cmd("bcdedit", &["/copy", "{bootmgr}", "/d", "Federal Linux"])?;
    let fw_guid = extract_guid(&out).context("Не удалось создать загрузочную запись UEFI")?;
    rb.fw_guid = Some(fw_guid.clone());

    run_cmd(
        "bcdedit",
        &["/set", &fw_guid, "path", r"\EFI\federal\grubx64.efi"],
    )?;
    run_cmd(
        "bcdedit",
        &["/set", "{fwbootmgr}", "bootsequence", &fw_guid],
    )?;

    Ok(())
}

fn setup_linux_bios_boot(staging: &StagingPartition, rb: &mut BootRollback) -> Result<()> {
    let fed_dir = Path::new(&staging.root_path()).join("federal");
    std::fs::create_dir_all(&fed_dir)?;

    let core_path = fed_dir.join("core.img");
    let mut core_bytes = GRUB_BIOS_CORE.to_vec();
    let boot_path = fed_dir.join("boot.bin");
    let mut boot_bytes = GRUB_BIOS_BOOT.to_vec();

    std::fs::write(&core_path, &core_bytes)?;

    #[cfg(windows)]
    {
        let (start_lba, sectors) = get_contiguous_lba(&core_path, staging.drive_letter)?;
        // boot.img keeps the LBA of core.img's first sector at 0x5C.
        boot_bytes[0x5C..0x64].copy_from_slice(&start_lba.to_le_bytes());
        // diskboot.img (first sector of core.img) ends with a blocklist at 0x1F4:
        // u64 start, u16 sector count, u16 load segment.
        if core_bytes.len() > 0x200 && sectors > 1 {
            let rem_sectors = (sectors - 1) as u16;
            core_bytes[0x1F4..0x1FC].copy_from_slice(&(start_lba + 1).to_le_bytes());
            core_bytes[0x1FC..0x1FE].copy_from_slice(&rem_sectors.to_le_bytes());
            core_bytes[0x1FE..0x200].copy_from_slice(&0x0820u16.to_le_bytes());
            std::fs::write(&core_path, &core_bytes)?;
        }
    }

    std::fs::write(&boot_path, &boot_bytes)?;

    let out = run_cmd(
        "bcdedit",
        &[
            "/create",
            "/d",
            "Federal Linux",
            "/application",
            "bootsector",
        ],
    )?;
    let guid = extract_guid(&out).context("Не удалось создать запись BCD bootsector")?;
    rb.bcd_guid = Some(guid.clone());

    let part_arg = format!("partition={}:", staging.drive_letter);
    run_cmd("bcdedit", &["/set", &guid, "device", &part_arg])?;
    run_cmd("bcdedit", &["/set", &guid, "path", r"\federal\boot.bin"])?;
    run_cmd("bcdedit", &["/bootsequence", &guid])?;

    Ok(())
}

pub fn rollback_boot(rb: &BootRollback) {
    if rb.bitlocker_suspended {
        let _ = run_cmd("manage-bde", &["-protectors", "-enable", "C:"]);
    }
    if let Some(ref guid) = rb.bcd_guid {
        let _ = run_cmd("bcdedit", &["/delete", guid, "/f"]);
    }
    if let Some(ref guid) = rb.fw_guid {
        let _ = run_cmd("bcdedit", &["/delete", guid, "/f"]);
    }
    if let Some(esp) = rb.esp_letter {
        let efi_dir = Path::new(&format!("{}:\\EFI\\federal", esp)).to_path_buf();
        let _ = std::fs::remove_dir_all(efi_dir);
        let _ = run_cmd("mountvol", &[&format!("{}:", esp), "/D"]);
    }
}

fn extract_guid(text: &str) -> Option<String> {
    let start = text.find('{')?;
    let end = text[start..].find('}')?;
    Some(text[start..=start + end].to_string())
}

fn find_free_drive_letter() -> Option<char> {
    let used = run_powershell("(Get-PSDrive -PSProvider FileSystem).Name -join ''").ok()?;
    ('S'..='Z').chain('K'..='R').find(|&c| !used.contains(c))
}

#[cfg(windows)]
fn get_contiguous_lba(file_path: &Path, drive_letter: char) -> Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Ioctl::FSCTL_GET_RETRIEVAL_POINTERS;
    use windows::Win32::System::IO::DeviceIoControl;

    #[repr(C)]
    struct StartingVcn {
        starting_vcn: i64,
    }
    #[repr(C)]
    struct RetrievalPointersBuffer {
        extent_count: u32,
        _pad: u32,
        starting_vcn: i64,
        next_vcn: i64,
        lcn: i64,
    }

    let vol_info = run_powershell(&format!(
        "$v = Get-CimInstance Win32_Volume -Filter \"DriveLetter='{}:'\"; $p = Get-Partition -DriveLetter '{}'; \"$($p.Offset),$($v.BlockSize)\"",
        drive_letter, drive_letter
    ))?;
    let mut parts = vol_info.trim().split(',');
    let part_offset: u64 = parts.next().unwrap_or("0").parse().unwrap_or(0);
    let cluster_size: u64 = parts.next().unwrap_or("4096").parse().unwrap_or(4096);

    let file = std::fs::OpenOptions::new().read(true).open(file_path)?;
    let handle = HANDLE(file.as_raw_handle());
    let input = StartingVcn { starting_vcn: 0 };
    let mut output = RetrievalPointersBuffer {
        extent_count: 0,
        _pad: 0,
        starting_vcn: 0,
        next_vcn: 0,
        lcn: 0,
    };
    let mut bytes_returned = 0u32;

    unsafe {
        DeviceIoControl(
            handle,
            FSCTL_GET_RETRIEVAL_POINTERS,
            Some(&input as *const _ as *const _),
            std::mem::size_of::<StartingVcn>() as u32,
            Some(&mut output as *mut _ as *mut _),
            std::mem::size_of::<RetrievalPointersBuffer>() as u32,
            Some(&mut bytes_returned),
            None,
        )?;
    }

    // DeviceIoControl fails with ERROR_MORE_DATA when the file is fragmented,
    // but check anyway: the BIOS loader can only follow one contiguous run.
    if output.extent_count != 1 || output.lcn < 0 {
        anyhow::bail!("core.img на разделе FEDERAL фрагментирован");
    }
    let lcn = output.lcn as u64;
    let clusters = (output.next_vcn - output.starting_vcn) as u64;
    let start_lba = (part_offset + lcn * cluster_size) / 512;
    let sectors = (clusters * cluster_size) / 512;
    Ok((start_lba, sectors))
}
