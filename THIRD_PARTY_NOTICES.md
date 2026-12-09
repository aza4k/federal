# Boshqa loyihalardan olingan qismlar

Federal MIT litsenziyasi ostida tarqatiladi ([LICENSE](LICENSE)). Repozitoriyda va yig'ilgan `Federal.exe` ichida boshqa loyihalarning fayllari ham bor, ularning har biri o'z litsenziyasiga ega.

## GRUB 2

`assets/grubx64.efi`, `assets/grub_core.img` va `assets/grub_boot.img` fayllari GNU GRUB 2.14 dan olingan (Kali Linux'dagi `grub` paketi, versiya `2.14-4+kali1`). Ular dastur ichiga joylanadi va Linux o'rnatuvchisini ishga tushirish uchun kerak.

GRUB GNU GPL 3 yoki undan keyingi versiyasi ostida tarqatiladi. Manba kodi:
https://www.gnu.org/software/grub/ va https://git.savannah.gnu.org/cgit/grub.git

Federal GRUB kodini o'zgartirmaydi, faqat shu fayllarni diskka yozib, yuklagichga qo'shib qo'yadi.

## Shriftlar

| Fayl | Shrift | Muallif | Litsenziya |
|---|---|---|---|
| `assets/fonts/Pangolin-Regular.ttf` | Pangolin | The Pangolin Project Authors | SIL OFL 1.1, [matni](assets/fonts/OFL-Pangolin.txt) |
| `assets/fonts/Neucha.ttf` | Neucha | Jovanny Lemonad | SIL OFL 1.1, [matni](assets/fonts/OFL-Neucha.txt) |
| `assets/fonts/NotoSans-*.ttf` | Noto Sans | Google | SIL OFL 1.1, [matni](https://openfontlicense.org/open-font-license-official-text/) |

## Rust kutubxonalari

To'liq ro'yxat va versiyalar `Cargo.lock` da. Asosiylari: [Slint](https://slint.dev) (GPLv3 / Royalty-free 2.0 / tijoriy), [minijinja](https://github.com/mitsuhiko/minijinja) (Apache-2.0), [rfd](https://github.com/PolyMeilex/rfd) (MIT), [windows-rs](https://github.com/microsoft/windows-rs) (MIT / Apache-2.0), [serde](https://serde.rs) (MIT / Apache-2.0).

Federal Slint'dan Royalty-free 2.0 litsenziyasi bilan foydalanadi. Bu litsenziya dastur yoki uning sahifasida "Slint bilan yaratilgan" degan belgi bo'lishini talab qiladi, README'dagi belgi shu shartni bajaradi.
