# Federal 0.2.0

The first release that does the whole job. Federal 0.2.0 took a Windows 10 ISO and turned a running PC into a clean Windows 10 desktop on real hardware, with no USB stick, no BIOS menus and no installer questions. Version 0.1.0 never got past the first restart; this one was rebuilt around what failed there.

## What changed

**A new install engine for Windows.** Federal no longer runs `setup.exe`. In WinPE it partitions the disk, applies the image with DISM, adds drivers and the answer file, and makes the disk bootable with `bcdboot`. That is how deployment tools do it, and it behaves the same with every Windows 10 and 11 ISO, without partition numbers in the answer file and without TPM or CPU checks.

**It finds the right disk on any machine.** The target disk is taken from the `FEDERAL` partition itself, not from a disk number or ID that WinPE may see differently.

**Safer partitioning.** Only the old Windows partitions are replaced. A data partition on the same disk stays where it is. The boot partition is reformatted in place, so older firmware that remembers boot entries by partition still finds Windows, and a fallback `bootx64.efi` is written for firmware that forgot.

**It tells you what went wrong.** Every WinPE step is logged to `federal\winpe.log` on the `FEDERAL` partition, and on any error the window stays open instead of restarting.

**More hardware.** Disk controller drivers from the current system (Intel RST and VMD, vendor NVMe, RAID) are added to WinPE. Storage and network drivers always go to the new Windows, the rest when there is room.

**In the app.** A leftover `FEDERAL` partition from an earlier attempt is detected and removed with one click. When C: can't be shrunk, Federal says why and how to fix it. Existing unallocated space is used before touching C:. Checks can be rerun without losing what you typed.

## Systems

| System | Status |
|---|---|
| Windows 10 / 11 | Tested end to end (Windows 10, UEFI) |
| Ubuntu Desktop | Not yet tested on hardware, see [#2](https://github.com/aza4k/federal/issues/2) |
| Kali Linux (Installer) | Not yet tested on hardware, see [#2](https://github.com/aza4k/federal/issues/2) |

## Download

`Federal.exe` below. Windows 10 or 11, x64. Run it as administrator (it asks for that itself).

> [!WARNING]
> The old Windows on the selected disk is erased, including everything on C:. Back up first, and plug in the charger on a laptop.

> [!NOTE]
> If the computer doesn't start Windows after the install, open the boot menu (F8, F11 or F12) and pick "Windows Boot Manager". Some older boards keep a USB stick ahead of the disk.

Bug reports with a photo of the screen and `federal\winpe.log` are welcome in [Issues](https://github.com/aza4k/federal/issues).
