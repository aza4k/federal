# Changelog

## 0.2.0

The first version that reinstalls Windows end to end on real hardware. Tested with a Windows 10 ISO on a UEFI desktop (AMI H61 board, GPT disk): from the running Windows to a clean, logged-in desktop with no USB stick and no questions.

Windows is now installed from WinPE with DISM and bcdboot instead of `setup.exe`. The target disk is picked through the `FEDERAL` volume rather than a disk ID lookup. Only the old Windows partitions (EFI, MSR, C:, Recovery) are replaced, so data partitions on the same disk survive. The EFI or System Reserved partition is reformatted in place, so firmware boot entries keep pointing at it, and `EFI\Boot\bootx64.efi` is written as a fallback.

WinPE scripts were rewritten flat (a CALL inside a FOR block made cmd quit the whole script and reboot), every step is logged to `federal\winpe.log`, and the console stays open on failure. Storage controller drivers are added to `boot.wim`, so WinPE sees RST, VMD and RAID disks. Storage and network drivers always go to the new system, the rest only when they fit.

In the app: a `FEDERAL` partition left from an earlier attempt is found and removed with one button, the free space check explains why C: can't shrink instead of showing 0 MB, unallocated space is used before shrinking C:, and checks can be rerun.

Linux installs are unchanged and still untested on hardware, see [#2](https://github.com/aza4k/federal/issues/2).

## 0.1.0

First public release.

The interface was redrawn as a paper notebook: pencil frames, masking tape, stickers, and the Neucha and Pangolin fonts.

Fixed: language and time zone edits in the form are no longer ignored; "Дальше" stays disabled until the system checks finish; going back no longer wipes what you typed; no disk is preselected anymore; you get an error when the ISO sits on the disk that is about to be wiped; the read-only flag is cleared from files copied off the ISO (it made DISM fail); an ISO already mounted in Explorer now works; BitLocker is re-enabled when you cancel; PowerShell scripts are passed via `-EncodedCommand`; computer and user names are adjusted to Windows rules; the Uzbek (Latin) keyboard ID was corrected.
