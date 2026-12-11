<div align="center">

# Federal

**Reinstall Windows or Linux in a few clicks. No USB stick required.**

[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![Made with Slint](https://img.shields.io/badge/made%20with-Slint-2379F4.svg)](https://slint.dev)

<img src="docs/screenshots/disk.png" alt="Disk selection screen" width="720">

</div>

## What is it?

Putting a fresh OS on a computer usually eats an hour: flash a USB stick, get into the BIOS, change the boot order, click through dozens of installer questions, then hunt for drivers. Federal does all of that for you.

Pick an ISO, point at a disk, press "Начать установку". The app copies what it needs to a temporary partition, sets up a one-time boot entry and restarts the machine. From there the installation runs on its own, and the next thing you see is a ready desktop.

## What it can install

| System | How | Status |
|---|---|---|
| Windows 10 / 11 | WinPE applies the image with DISM and `bcdboot`, an answer file sets up the first boot | Tested on real hardware |
| Ubuntu Desktop | `autoinstall` (cloud-init) | Not tested yet, see [#2](https://github.com/aza4k/federal/issues/2) |
| Kali Linux (Installer) | `preseed` | Not tested yet, see [#2](https://github.com/aza4k/federal/issues/2) |

Both UEFI and legacy BIOS (MBR) machines are supported by the code. So far Windows has been tested on UEFI.

## What happens under the hood

Federal reads your user name, computer name, language, time zone and keyboard layouts from the running system, so the new one opens up the way you're used to. When installing Windows it also carries over the storage and network drivers (and the rest when there is room) and saved Wi-Fi networks, so the new Windows is online from the first login.

If you pick the system disk, a partition called `FEDERAL` is created in free space, or C: is shrunk a little to make room. After the restart only the old Windows partitions are replaced; a data partition on the same disk is left alone. If you pick another disk, that disk is wiped and C: is left alone. Press "Отменить всё" before the restart and everything is undone: the partition is removed, C: gets its space back, the boot entries are deleted and BitLocker protection is switched back on.

After a Windows install, the `FEDERAL` partition removes itself on first login and its space is added back to C:. If something goes wrong in between, the screen stops with the error and the log is in `federal\winpe.log` on that partition.

## Looks

The interface is drawn like a paper notebook: pencil frames, masking tape, stickers and handwritten fonts.

| | |
|---|---|
| <img src="docs/screenshots/iso.png" alt="Choosing an ISO"> | <img src="docs/screenshots/checks.png" alt="Checks and settings"> |
| <img src="docs/screenshots/confirm.png" alt="Confirmation"> | <img src="docs/screenshots/progress.png" alt="Installation progress"> |

## Usage

Download the latest `Federal.exe` from [Releases](https://github.com/aza4k/federal/releases) and run it as administrator (it asks for that itself). Then it's four steps: ISO, disk, checks, install.

> [!WARNING]
> Everything on the selected disk will be erased. Copy anything important somewhere else first. On a laptop, plug in the charger.

> [!NOTE]
> The new system logs in automatically without a password. If other people use the computer, set a password after the install.

When installing Linux with Secure Boot turned on, Federal warns you, since some machines need it disabled in the BIOS.

## What's next

Windows works end to end. Next up is testing Ubuntu and Kali on real UEFI and BIOS machines, tracked in [#2](https://github.com/aza4k/federal/issues/2).

## Building it yourself

You need Rust 1.88 or newer.

On Windows:

```powershell
cargo build --release -p federal-app
```

From Linux, cross-compiling for Windows with MinGW:

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt install mingw-w64
cargo build --release --target x86_64-pc-windows-gnu -p federal-app
```

The binary ends up in `target/.../release/federal-app.exe`.

Tests:

```bash
cargo test -p federal-core -p federal-win
```

## Project layout

| Folder | What's inside |
|---|---|
| `crates/federal-core` | ISO reading, settings, generation of the unattended install files. Platform independent |
| `crates/federal-win` | Everything Windows: disks, partitions, the BCD boot loader, DISM, system checks |
| `crates/federal-app` | The Slint interface and `main.rs` that ties it all together |
| `crates/federal-core/templates` | Templates for `autounattend.xml`, `user-data`, `preseed.cfg` and `grub.cfg` |
| `assets` | GRUB files and fonts |

## License

Federal's code is released under the [MIT](LICENSE) license. The GRUB files, fonts and libraries have licenses of their own, listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
