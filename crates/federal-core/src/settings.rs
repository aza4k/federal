use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FirmwareKind {
    Uefi,
    Bios,
}

impl FirmwareKind {
    pub fn display_name(&self) -> &'static str {
        match self {
            FirmwareKind::Uefi => "UEFI (GPT)",
            FirmwareKind::Bios => "BIOS / Legacy (MBR)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WifiProfile {
    pub ssid: String,
    pub xml_content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserSettings {
    pub full_name: String,
    pub username: String,
    pub hostname: String,
    pub linux_locale: String,
    pub windows_locale: String,
    pub setup_ui_locale: String,
    pub timezone_iana: String,
    pub timezone_windows: String,
    pub keyboards_xkb: Vec<String>,
    pub keyboards_win: Vec<String>,
    pub windows_edition: String,
    pub windows_image_index: u32,
    pub wifi_profiles: Vec<WifiProfile>,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            full_name: "User".to_string(),
            username: "user".to_string(),
            hostname: "FEDERAL-PC".to_string(),
            linux_locale: "ru_RU.UTF-8".to_string(),
            windows_locale: "ru-RU".to_string(),
            setup_ui_locale: "ru-RU".to_string(),
            timezone_iana: "Europe/Moscow".to_string(),
            timezone_windows: "Russian Standard Time".to_string(),
            keyboards_xkb: vec!["us".to_string(), "ru".to_string()],
            keyboards_win: vec!["0409:00000409".to_string(), "0419:00000419".to_string()],
            windows_edition: "Windows 10 Pro".to_string(),
            windows_image_index: 1,
            wifi_profiles: Vec::new(),
        }
    }
}

/// Linux login from an arbitrary (often Cyrillic) Windows user name.
pub fn sanitize_linux_username(input: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        let lower = ch.to_lowercase().next().unwrap_or(ch);
        let mapped = match lower {
            'а' => "a",
            'б' => "b",
            'в' => "v",
            'г' => "g",
            'д' => "d",
            'е' | 'ё' => "e",
            'ж' => "zh",
            'з' => "z",
            'и' | 'й' => "i",
            'к' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'о' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' => "u",
            'ф' => "f",
            'х' => "kh",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "shch",
            'ъ' | 'ь' => "",
            'ы' => "y",
            'э' => "e",
            'ю' => "yu",
            'я' => "ya",
            'ў' => "o",
            'қ' => "q",
            'ғ' => "g",
            'ҳ' => "h",
            c if c.is_ascii_alphanumeric() || c == '_' || c == '-' => {
                out.push(c);
                continue;
            }
            ' ' | '.' => "-",
            _ => "",
        };
        out.push_str(mapped);
    }

    let trimmed = out.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let mut result = if trimmed.is_empty() {
        "user".to_string()
    } else if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("u{}", trimmed)
    } else {
        trimmed.to_string()
    };

    if result.len() > 24 {
        result.truncate(24);
    }
    if result == "root" || result == "admin" {
        result.push_str("_user");
    }
    result
}

/// Windows local account name: at most 20 chars, none of `"/\[]:;|=,+*?<>@`,
/// and not one of the built-in accounts Setup would collide with.
pub fn sanitize_windows_username(input: &str) -> String {
    const BAD: &[char] = &[
        '"', '/', '\\', '[', ']', ':', ';', '|', '=', ',', '+', '*', '?', '<', '>', '@',
    ];
    let cleaned: String = input
        .chars()
        .filter(|c| !BAD.contains(c) && !c.is_control())
        .take(20)
        .collect();
    let cleaned = cleaned.trim().trim_end_matches('.').trim().to_string();
    let reserved = [
        "administrator",
        "guest",
        "defaultaccount",
        "wdagutilityaccount",
        "администратор",
        "гость",
    ];
    if cleaned.is_empty() || reserved.contains(&cleaned.to_lowercase().as_str()) {
        "User".to_string()
    } else {
        cleaned
    }
}

/// Computer name that both Windows (NetBIOS, 15 chars) and Linux accept:
/// ASCII letters, digits and hyphens, not starting or ending with a hyphen,
/// and not purely numeric.
pub fn sanitize_hostname(input: &str, max_len: usize) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if matches!(ch, '-' | '_' | ' ' | '.') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(max_len);
    let out = out.trim_matches('-').to_string();
    if out.is_empty() || out.chars().all(|c| c.is_ascii_digit()) {
        "FEDERAL-PC".to_string()
    } else {
        out
    }
}

/// Map Windows timezone standard name to IANA timezone name.
pub fn windows_tz_to_iana(win_tz: &str) -> &'static str {
    match win_tz.trim() {
        "Russian Standard Time" => "Europe/Moscow",
        "Kaliningrad Standard Time" => "Europe/Kaliningrad",
        "Samara Standard Time" => "Europe/Samara",
        "Ekaterinburg Standard Time" => "Asia/Yekaterinburg",
        "N. Central Asia Standard Time" => "Asia/Novosibirsk",
        "Tomsk Standard Time" => "Asia/Tomsk",
        "North Asia Standard Time" => "Asia/Krasnoyarsk",
        "North Asia East Standard Time" => "Asia/Irkutsk",
        "Yakutsk Standard Time" => "Asia/Yakutsk",
        "Vladivostok Standard Time" => "Asia/Vladivostok",
        "Magadan Standard Time" => "Asia/Magadan",
        "Sakhalin Standard Time" => "Asia/Sakhalin",
        "Kamchatka Standard Time" => "Asia/Kamchatka",
        "West Asia Standard Time" => "Asia/Tashkent",
        "Qyzylorda Standard Time" => "Asia/Qyzylorda",
        "Central Asia Standard Time" => "Asia/Almaty",
        "Caucasus Standard Time" => "Asia/Yerevan",
        "Georgian Standard Time" => "Asia/Tbilisi",
        "Azerbaijan Standard Time" => "Asia/Baku",
        "FLE Standard Time" => "Europe/Kyiv",
        "Belarus Standard Time" => "Europe/Minsk",
        "Turkey Standard Time" => "Europe/Istanbul",
        "W. Europe Standard Time" => "Europe/Berlin",
        "Central Europe Standard Time" => "Europe/Budapest",
        "Romance Standard Time" => "Europe/Paris",
        "GMT Standard Time" => "Europe/London",
        "UTC" => "UTC",
        "Eastern Standard Time" => "America/New_York",
        "Central Standard Time" => "America/Chicago",
        "Mountain Standard Time" => "America/Denver",
        "Pacific Standard Time" => "America/Los_Angeles",
        "China Standard Time" => "Asia/Shanghai",
        "Tokyo Standard Time" => "Asia/Tokyo",
        "Korea Standard Time" => "Asia/Seoul",
        "India Standard Time" => "Asia/Kolkata",
        "Arabian Standard Time" => "Asia/Dubai",
        _ => "UTC",
    }
}

/// Map Windows locale tag (e.g. "ru-RU") to Linux UTF-8 locale.
pub fn win_locale_to_linux(win_locale: &str) -> String {
    let lower = win_locale.to_lowercase();
    if lower.starts_with("ru") {
        "ru_RU.UTF-8".to_string()
    } else if lower.starts_with("uz") {
        "uz_UZ.UTF-8".to_string()
    } else if lower.starts_with("kk") {
        "kk_KZ.UTF-8".to_string()
    } else if lower.starts_with("uk") {
        "uk_UA.UTF-8".to_string()
    } else if lower.starts_with("be") {
        "be_BY.UTF-8".to_string()
    } else if lower.starts_with("tr") {
        "tr_TR.UTF-8".to_string()
    } else if lower.starts_with("de") {
        "de_DE.UTF-8".to_string()
    } else if lower.starts_with("fr") {
        "fr_FR.UTF-8".to_string()
    } else {
        "en_US.UTF-8".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_username_translit() {
        assert_eq!(sanitize_linux_username("Александр"), "aleksandr");
        assert_eq!(sanitize_linux_username("Ali Valiyev"), "ali-valiyev");
        assert_eq!(sanitize_linux_username("123user"), "u123user");
        assert_eq!(sanitize_linux_username("root"), "root_user");
        assert_eq!(sanitize_linux_username("   "), "user");
    }

    #[test]
    fn test_windows_username() {
        assert_eq!(sanitize_windows_username("Иван Петров"), "Иван Петров");
        assert_eq!(sanitize_windows_username("a/b:c"), "abc");
        assert_eq!(sanitize_windows_username("Administrator"), "User");
        assert_eq!(sanitize_windows_username("  ...  "), "User");
        assert_eq!(
            sanitize_windows_username("abcdefghijklmnopqrstuvwxyz")
                .chars()
                .count(),
            20
        );
    }

    #[test]
    fn test_hostname() {
        assert_eq!(sanitize_hostname("DESKTOP-ABC123", 15), "DESKTOP-ABC123");
        assert_eq!(
            sanitize_hostname("my very long computer name", 15),
            "my-very-long-co"
        );
        assert_eq!(sanitize_hostname("Мой ПК", 15), "FEDERAL-PC");
        assert_eq!(sanitize_hostname("12345", 15), "FEDERAL-PC");
        assert_eq!(sanitize_hostname("-pc-", 63), "pc");
    }

    #[test]
    fn test_timezone_mapping() {
        assert_eq!(
            windows_tz_to_iana("West Asia Standard Time"),
            "Asia/Tashkent"
        );
        assert_eq!(windows_tz_to_iana("Russian Standard Time"), "Europe/Moscow");
        assert_eq!(windows_tz_to_iana("Unknown TZ"), "UTC");
    }
}
