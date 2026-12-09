use crate::ps::{run_cmd, run_powershell};
use federal_core::settings::{sanitize_linux_username, win_locale_to_linux, windows_tz_to_iana};
use federal_core::{OsKind, UserSettings, WifiProfile};

pub fn collect_user_settings(os_kind: &OsKind) -> UserSettings {
    let mut settings = UserSettings::default();

    let raw_user = std::env::var("USERNAME").unwrap_or_else(|_| "User".to_string());
    settings.full_name = get_full_name(&raw_user).unwrap_or_else(|| raw_user.clone());
    settings.username = if os_kind.is_linux() {
        sanitize_linux_username(&raw_user)
    } else {
        raw_user
    };

    if let Ok(host) = std::env::var("COMPUTERNAME") {
        if !host.trim().is_empty() {
            settings.hostname = host.trim().to_string();
        }
    }

    if let Some(win_loc) = get_windows_locale() {
        settings.windows_locale = win_loc.clone();
        settings.linux_locale = win_locale_to_linux(&win_loc);
    }

    if let Ok(tz) = run_cmd("tzutil", &["/g"]) {
        let tz = tz.trim();
        if !tz.is_empty() {
            settings.timezone_windows = tz.to_string();
            settings.timezone_iana = windows_tz_to_iana(tz).to_string();
        }
    }

    if let Some((win_kbs, xkb_kbs)) = get_keyboard_layouts() {
        if !win_kbs.is_empty() {
            settings.keyboards_win = win_kbs;
        }
        if !xkb_kbs.is_empty() {
            settings.keyboards_xkb = xkb_kbs;
        }
    }

    if let Some(edition) = get_windows_edition() {
        settings.windows_edition = edition;
    }

    if os_kind.is_windows() {
        settings.wifi_profiles = export_wifi_profiles();
    }

    settings
}

fn get_full_name(username: &str) -> Option<String> {
    #[cfg(windows)]
    {
        let script = format!(
            "(Get-LocalUser -Name '{}' -ErrorAction SilentlyContinue).FullName",
            username.replace('\'', "''")
        );
        run_powershell(&script)
            .ok()
            .filter(|s| !s.trim().is_empty())
    }
    #[cfg(not(windows))]
    {
        let _ = username;
        None
    }
}

fn get_windows_locale() -> Option<String> {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::GetUserDefaultLocaleName;
        let mut buf = [0u16; 85];
        let len = unsafe { GetUserDefaultLocaleName(&mut buf) };
        if len > 1 {
            return Some(String::from_utf16_lossy(&buf[..(len as usize - 1)]));
        }
        None
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn get_keyboard_layouts() -> Option<(Vec<String>, Vec<String>)> {
    #[cfg(windows)]
    {
        let out =
            run_powershell("Get-WinUserLanguageList | ForEach-Object { $_.LanguageTag }").ok()?;
        let mut win_kbs = Vec::new();
        let mut xkb_kbs = Vec::new();
        for line in out.lines() {
            let tag = line.trim().to_lowercase();
            if tag.starts_with("en") {
                win_kbs.push("0409:00000409".to_string());
                xkb_kbs.push("us".to_string());
            } else if tag.starts_with("ru") {
                win_kbs.push("0419:00000419".to_string());
                xkb_kbs.push("ru".to_string());
            } else if tag.starts_with("uz-cyrl") {
                win_kbs.push("0843:00000843".to_string());
                xkb_kbs.push("uz".to_string());
            } else if tag.starts_with("uz") {
                // Uzbek (Latin) has no layout of its own and types on the US one.
                win_kbs.push("0443:00000409".to_string());
                xkb_kbs.push("us".to_string());
            }
        }
        dedup_keep_order(&mut win_kbs);
        dedup_keep_order(&mut xkb_kbs);
        if win_kbs.is_empty() {
            None
        } else {
            Some((win_kbs, xkb_kbs))
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn get_windows_edition() -> Option<String> {
    #[cfg(windows)]
    {
        let out = run_powershell(
            "(Get-ItemProperty 'HKLM:\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion').ProductName",
        )
        .ok()?;
        let s = out.trim();
        if s.is_empty() {
            None
        } else {
            Some(s.to_string())
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn export_wifi_profiles() -> Vec<WifiProfile> {
    #[cfg(windows)]
    {
        let tmp = std::env::temp_dir().join("federal_wifi_export");
        let _ = std::fs::remove_dir_all(&tmp);
        if std::fs::create_dir_all(&tmp).is_err() {
            return Vec::new();
        }
        let folder_arg = format!("folder={}", tmp.display());
        let _ = run_cmd(
            "netsh",
            &["wlan", "export", "profile", "key=clear", &folder_arg],
        );
        let mut profiles = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&tmp) {
            for entry in entries.flatten() {
                if entry.path().extension().is_some_and(|e| e == "xml") {
                    if let Ok(xml) = std::fs::read_to_string(entry.path()) {
                        let ssid = entry
                            .path()
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string();
                        profiles.push(WifiProfile {
                            ssid,
                            xml_content: xml,
                        });
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&tmp);
        profiles
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
fn dedup_keep_order(items: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    items.retain(|s| seen.insert(s.clone()));
}
