use anyhow::{Context, Result};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn new_hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Scripts go through -EncodedCommand, so quotes and braces inside them
/// never have to survive Windows command-line parsing.
pub fn run_powershell(script: &str) -> Result<String> {
    let full = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $OutputEncoding = [System.Text.Encoding]::UTF8;\n{}",
        script
    );
    let encoded = encode_command(&full);
    let out = new_hidden_command("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-EncodedCommand",
            &encoded,
        ])
        .output()
        .context("Не удалось запустить PowerShell")?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        anyhow::bail!(
            "Ошибка PowerShell ({}): {}",
            out.status,
            if stderr.is_empty() { stdout } else { stderr }
        );
    }

    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn run_cmd(program: &str, args: &[&str]) -> Result<String> {
    let out = new_hidden_command(program)
        .args(args)
        .output()
        .with_context(|| format!("Не удалось запустить {}", program))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        anyhow::bail!(
            "{} завершился с ошибкой ({}): {}",
            program,
            out.status,
            if stderr.is_empty() { stdout } else { stderr }
        );
    }

    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Base64 of the UTF-16LE script text, the format -EncodedCommand expects.
fn encode_command(script: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::encode_command;

    #[test]
    fn encodes_utf16le_base64() {
        // Reference: [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes('dir'))
        assert_eq!(encode_command("dir"), "ZABpAHIA");
        assert_eq!(encode_command("Ж"), "FgQ=");
    }
}
