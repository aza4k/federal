# Federal 0.1.0

The first public release. Pick an ISO, pick a disk, press one button, and the computer comes back with a fresh Windows, Ubuntu or Kali Linux. No USB stick, no BIOS menus, no installer questions.

## What it does

Federal copies the installer to a temporary `FEDERAL` partition, adds a one-time boot entry and restarts. The install then runs unattended and lands on a ready desktop with your user name, computer name, language, time zone and keyboard layouts already set. For Windows it also brings over your current drivers and saved Wi-Fi networks, so the new system is online from the first login.

| System | Method |
|---|---|
| Windows 10 / 11 | `autounattend.xml`, TPM and Secure Boot checks skipped |
| Ubuntu Desktop | `autoinstall` (cloud-init) |
| Kali Linux (Installer) | `preseed` |

UEFI and legacy BIOS (MBR) are both supported.

## In this release

A new interface drawn like a paper notebook: pencil frames, masking tape, stickers and handwritten fonts.

Fixes from a full code review. Language and time zone edits are no longer ignored. "Дальше" stays disabled until the system checks finish. Going back no longer wipes what you typed. No disk is preselected anymore. You get an error if the ISO sits on the disk that is about to be wiped. Read-only flags from the ISO no longer make DISM fail. An ISO that is already mounted in Explorer works. Cancelling re-enables BitLocker. Computer and user names are adjusted to Windows rules. The Uzbek (Latin) keyboard ID is fixed.

## Download

`Federal.exe` below. Windows 10 or 11, x64. Run it as administrator (it asks for that itself).

> [!WARNING]
> Everything on the selected disk will be erased. Back up first, and plug in the charger on a laptop.

> [!NOTE]
> The new system logs in automatically without a password. Set one afterwards if other people use the computer.

This is an early release. The disk and boot steps have not been tested on every kind of hardware, so try it on a machine you can afford to reinstall. Bug reports are welcome in [Issues](https://github.com/aza4k/federal/issues).
