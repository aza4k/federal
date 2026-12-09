use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use thiserror::Error;

const SECTOR_SIZE: u64 = 2048;

#[derive(Debug, Error)]
pub enum IsoError {
    #[error("Не удалось открыть ISO-файл: {0}")]
    Io(#[from] std::io::Error),
    #[error("Файл не является корректным образом ISO 9660 / UDF")]
    InvalidFormat,
    #[error("Неподдерживаемый образ ОС. Поддерживаются только Windows 10/11, Ubuntu и Kali Linux (Installer).")]
    UnsupportedOs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OsKind {
    Windows { has_wim: bool, has_esd: bool },
    Ubuntu { version: String },
    KaliInstaller { version: String },
}

impl OsKind {
    pub fn display_name(&self) -> String {
        match self {
            OsKind::Windows { .. } => "Windows 10 / 11 (x64)".to_string(),
            OsKind::Ubuntu { version } => {
                if version.is_empty() {
                    "Ubuntu Desktop (x64)".to_string()
                } else {
                    format!("Ubuntu {}", version)
                }
            }
            OsKind::KaliInstaller { version } => {
                if version.is_empty() {
                    "Kali Linux Installer (x64)".to_string()
                } else {
                    format!("Kali Linux {}", version)
                }
            }
        }
    }

    pub fn min_disk_gb(&self) -> u64 {
        match self {
            OsKind::Windows { .. } => 32,
            OsKind::Ubuntu { .. } => 25,
            OsKind::KaliInstaller { .. } => 20,
        }
    }

    pub fn is_windows(&self) -> bool {
        matches!(self, OsKind::Windows { .. })
    }

    pub fn is_linux(&self) -> bool {
        !self.is_windows()
    }
}

#[derive(Debug, Clone)]
pub struct IsoInfo {
    pub path: PathBuf,
    pub kind: OsKind,
    pub label: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
struct DirEntry {
    name: String,
    lba: u32,
    size: u32,
    is_dir: bool,
}

struct IsoReader {
    file: File,
    root_lba: u32,
    root_size: u32,
    is_joliet: bool,
    volume_label: String,
}

impl IsoReader {
    fn open(path: &Path) -> Result<Self, IsoError> {
        let mut file = File::open(path)?;
        let mut buf = [0u8; 2048];
        let mut pvd: Option<(u32, u32, String)> = None;
        let mut joliet: Option<(u32, u32, String)> = None;

        for sector in 16u64..64 {
            file.seek(SeekFrom::Start(sector * SECTOR_SIZE))?;
            if file.read_exact(&mut buf).is_err() {
                break;
            }
            if &buf[1..6] != b"CD001" {
                if sector == 16 {
                    return Err(IsoError::InvalidFormat);
                }
                break;
            }
            let desc_type = buf[0];
            if desc_type == 255 {
                break;
            }
            if desc_type == 1 {
                let label = String::from_utf8_lossy(&buf[40..72]).trim().to_string();
                let lba = u32::from_le_bytes(buf[158..162].try_into().unwrap());
                let size = u32::from_le_bytes(buf[166..170].try_into().unwrap());
                pvd = Some((lba, size, label));
            } else if desc_type == 2 {
                // Check Joliet UCS-2 escape sequence in bytes 88..91
                let esc = &buf[88..91];
                if esc == b"%/@" || esc == b"%/C" || esc == b"%/E" {
                    let label = decode_utf16be(&buf[40..72]).trim().to_string();
                    let lba = u32::from_le_bytes(buf[158..162].try_into().unwrap());
                    let size = u32::from_le_bytes(buf[166..170].try_into().unwrap());
                    joliet = Some((lba, size, label));
                }
            }
        }

        if let Some((root_lba, root_size, volume_label)) = joliet {
            Ok(Self {
                file,
                root_lba,
                root_size,
                is_joliet: true,
                volume_label,
            })
        } else if let Some((root_lba, root_size, volume_label)) = pvd {
            Ok(Self {
                file,
                root_lba,
                root_size,
                is_joliet: false,
                volume_label,
            })
        } else {
            Err(IsoError::InvalidFormat)
        }
    }

    fn read_dir(&mut self, lba: u32, size: u32) -> Result<Vec<DirEntry>, IsoError> {
        let mut data = vec![0u8; size as usize];
        self.file.seek(SeekFrom::Start(lba as u64 * SECTOR_SIZE))?;
        self.file.read_exact(&mut data)?;

        let mut entries = Vec::new();
        let mut pos = 0usize;
        while pos < data.len() {
            let len = data[pos] as usize;
            if len == 0 {
                // Advance to next 2048-byte sector boundary
                let next_sector = ((pos / 2048) + 1) * 2048;
                if next_sector >= data.len() {
                    break;
                }
                pos = next_sector;
                continue;
            }
            if pos + len > data.len() || len < 34 {
                break;
            }
            let rec = &data[pos..pos + len];
            let entry_lba = u32::from_le_bytes(rec[2..6].try_into().unwrap());
            let entry_size = u32::from_le_bytes(rec[10..14].try_into().unwrap());
            let flags = rec[25];
            let name_len = rec[32] as usize;
            if 33 + name_len <= len {
                let raw_name = &rec[33..33 + name_len];
                if raw_name != [0] && raw_name != [1] {
                    let mut name = if self.is_joliet {
                        decode_utf16be(raw_name)
                    } else {
                        String::from_utf8_lossy(raw_name).to_string()
                    };
                    if let Some(semi) = name.rfind(';') {
                        name.truncate(semi);
                    }
                    entries.push(DirEntry {
                        name,
                        lba: entry_lba,
                        size: entry_size,
                        is_dir: (flags & 0x02) != 0,
                    });
                }
            }
            pos += len;
        }
        Ok(entries)
    }

    fn find_path(&mut self, path: &str) -> Result<Option<DirEntry>, IsoError> {
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let mut cur_lba = self.root_lba;
        let mut cur_size = self.root_size;
        let mut last: Option<DirEntry> = None;

        for (idx, part) in parts.iter().enumerate() {
            let entries = self.read_dir(cur_lba, cur_size)?;
            let found = entries
                .into_iter()
                .find(|e| e.name.eq_ignore_ascii_case(part));
            match found {
                Some(entry) => {
                    if idx + 1 == parts.len() {
                        last = Some(entry);
                    } else if entry.is_dir {
                        cur_lba = entry.lba;
                        cur_size = entry.size;
                    } else {
                        return Ok(None);
                    }
                }
                None => return Ok(None),
            }
        }
        Ok(last)
    }

    fn exists(&mut self, path: &str) -> bool {
        matches!(self.find_path(path), Ok(Some(_)))
    }

    fn read_small_text(&mut self, path: &str) -> Option<String> {
        let entry = self.find_path(path).ok()??;
        if entry.is_dir || entry.size > 1024 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; entry.size as usize];
        self.file
            .seek(SeekFrom::Start(entry.lba as u64 * SECTOR_SIZE))
            .ok()?;
        self.file.read_exact(&mut buf).ok()?;
        Some(String::from_utf8_lossy(&buf).to_string())
    }
}

fn decode_utf16be(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Detect ISO OS kind directly from the ISO file without mounting it.
pub fn detect_iso(path: &Path) -> Result<IsoInfo, IsoError> {
    let size_bytes = std::fs::metadata(path)?.len();
    let mut reader = IsoReader::open(path)?;
    let label = reader.volume_label.clone();

    let has_wim = reader.exists("sources/install.wim");
    let has_esd = reader.exists("sources/install.esd");
    if (has_wim || has_esd) && reader.exists("sources/boot.wim") {
        return Ok(IsoInfo {
            path: path.to_path_buf(),
            kind: OsKind::Windows { has_wim, has_esd },
            label,
            size_bytes,
        });
    }

    let disk_info = reader.read_small_text(".disk/info").unwrap_or_default();
    let lower_info = disk_info.to_lowercase();

    if reader.exists("casper/vmlinuz") && lower_info.contains("ubuntu") {
        let version = extract_version(&disk_info, "Ubuntu");
        return Ok(IsoInfo {
            path: path.to_path_buf(),
            kind: OsKind::Ubuntu { version },
            label,
            size_bytes,
        });
    }

    if reader.exists("install.amd/vmlinuz") && lower_info.contains("kali") {
        let version = extract_version(&disk_info, "Kali");
        return Ok(IsoInfo {
            path: path.to_path_buf(),
            kind: OsKind::KaliInstaller { version },
            label,
            size_bytes,
        });
    }

    Err(IsoError::UnsupportedOs)
}

/// Fallback detection from an already-mounted ISO directory (handles pure-UDF ISOs).
pub fn detect_mounted_dir(iso_path: &Path, root: &Path, label: &str) -> Result<IsoInfo, IsoError> {
    let size_bytes = std::fs::metadata(iso_path)?.len();
    let has_wim = root.join("sources/install.wim").exists();
    let has_esd = root.join("sources/install.esd").exists();
    if (has_wim || has_esd) && root.join("sources/boot.wim").exists() {
        return Ok(IsoInfo {
            path: iso_path.to_path_buf(),
            kind: OsKind::Windows { has_wim, has_esd },
            label: label.to_string(),
            size_bytes,
        });
    }

    let disk_info = std::fs::read_to_string(root.join(".disk/info")).unwrap_or_default();
    let lower_info = disk_info.to_lowercase();

    if root.join("casper/vmlinuz").exists() && lower_info.contains("ubuntu") {
        return Ok(IsoInfo {
            path: iso_path.to_path_buf(),
            kind: OsKind::Ubuntu {
                version: extract_version(&disk_info, "Ubuntu"),
            },
            label: label.to_string(),
            size_bytes,
        });
    }

    if root.join("install.amd/vmlinuz").exists() && lower_info.contains("kali") {
        return Ok(IsoInfo {
            path: iso_path.to_path_buf(),
            kind: OsKind::KaliInstaller {
                version: extract_version(&disk_info, "Kali"),
            },
            label: label.to_string(),
            size_bytes,
        });
    }

    Err(IsoError::UnsupportedOs)
}

fn extract_version(disk_info: &str, _prefix: &str) -> String {
    for t in disk_info.split_whitespace() {
        let clean = t.trim_matches('"');
        if clean.chars().next().is_some_and(|c| c.is_ascii_digit()) && clean.contains('.') {
            return clean.to_string();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn build_minimal_iso(entries: &[(&str, bool, &[u8])]) -> Vec<u8> {
        // Sectors: 0..15 empty, 16 PVD, 17 terminator, 18 root dir, 19+ subdirs/files
        let mut img = vec![0u8; 25 * 2048];
        // PVD at sector 16
        let pvd = &mut img[16 * 2048..17 * 2048];
        pvd[0] = 1;
        pvd[1..6].copy_from_slice(b"CD001");
        pvd[6] = 1;
        let label = b"TEST_ISO                        ";
        pvd[40..72].copy_from_slice(label);
        // Root dir at sector 18, size 2048
        pvd[158..162].copy_from_slice(&18u32.to_le_bytes());
        pvd[166..170].copy_from_slice(&2048u32.to_le_bytes());

        // Terminator at sector 17
        let term = &mut img[17 * 2048..18 * 2048];
        term[0] = 255;
        term[1..6].copy_from_slice(b"CD001");
        term[6] = 1;

        let mut next_sector = 19u32;
        let mut root_pos = 0usize;
        for (name, is_dir, content) in entries {
            let lba = next_sector;
            let size = if *is_dir { 2048 } else { content.len() as u32 };
            let sectors_used = size.div_ceil(2048).max(1);
            next_sector += sectors_used;
            if !*is_dir && !content.is_empty() {
                let start = lba as usize * 2048;
                img[start..start + content.len()].copy_from_slice(content);
            }
            let rec_len = 33 + name.len() + if name.len() % 2 == 0 { 1 } else { 0 };
            let rec = &mut img[18 * 2048 + root_pos..18 * 2048 + root_pos + rec_len];
            rec[0] = rec_len as u8;
            rec[2..6].copy_from_slice(&lba.to_le_bytes());
            rec[10..14].copy_from_slice(&size.to_le_bytes());
            rec[25] = if *is_dir { 0x02 } else { 0x00 };
            rec[32] = name.len() as u8;
            rec[33..33 + name.len()].copy_from_slice(name.as_bytes());
            root_pos += rec_len;
        }
        img
    }

    #[test]
    fn test_invalid_iso() {
        let dir = std::env::temp_dir();
        let path = dir.join("federal_test_invalid.iso");
        let mut f = File::create(&path).unwrap();
        f.write_all(&[0u8; 40000]).unwrap();
        assert!(matches!(detect_iso(&path), Err(IsoError::InvalidFormat)));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_extract_version() {
        assert_eq!(
            extract_version(
                "Ubuntu 24.04.1 LTS \"Noble Numbat\" - Release amd64",
                "Ubuntu"
            ),
            "24.04.1"
        );
        assert_eq!(
            extract_version(
                "Kali GNU/Linux 2025.1 \"Kali-rolling\" - Official amd64",
                "Kali"
            ),
            "2025.1"
        );
    }

    #[test]
    fn test_minimal_iso_unsupported() {
        let dir = std::env::temp_dir();
        let path = dir.join("federal_test_empty.iso");
        let data = build_minimal_iso(&[("README.TXT;1", false, b"hello")]);
        std::fs::write(&path, data).unwrap();
        assert!(matches!(detect_iso(&path), Err(IsoError::UnsupportedOs)));
        let _ = std::fs::remove_file(&path);
    }
}
