use crate::ps::run_cmd;
use anyhow::Result;

pub fn reboot_system() -> Result<()> {
    #[cfg(windows)]
    {
        run_cmd(
            "shutdown",
            &["/r", "/t", "0", "/f", "/c", "Federal: запуск установки ОС"],
        )?;
    }
    Ok(())
}
