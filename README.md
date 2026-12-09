<div align="center">

# Federal

**Windows yoki Linux'ni bir necha bosishda qayta o'rnatish. Fleshka shart emas.**

[![CI](https://github.com/aza4k/federal/actions/workflows/ci.yml/badge.svg)](https://github.com/aza4k/federal/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-yellow.svg)](LICENSE)
[![Made with Slint](https://img.shields.io/badge/made%20with-Slint-2379F4.svg)](https://slint.dev)

<img src="docs/screenshots/disk.png" alt="Disk tanlash oynasi" width="720">

</div>

## Bu nima?

Kompyuterga yangi tizim qo'yish odatda bir soatlik ish: fleshka tayyorlash, BIOS'ga kirish, yuklash tartibini o'zgartirish, o'rnatuvchidagi o'nlab savollarga javob berish, drayverlarni qidirish. Federal shularning hammasini o'zi qiladi.

ISO faylni tanlaysiz, diskni ko'rsatasiz, "Начать установку" tugmasini bosasiz. Dastur kerakli fayllarni diskdagi vaqtinchalik bo'limga ko'chiradi, bir martalik yuklashni sozlaydi va kompyuterni qayta yuklaydi. Undan keyin o'rnatish o'zi davom etadi, siz faqat tayyor ish stolini ko'rasiz.

## Nimalarni qo'llab-quvvatlaydi

| Tizim | Qanday o'rnatiladi |
|---|---|
| Windows 10 / 11 | `autounattend.xml` orqali, TPM va Secure Boot tekshiruvlarisiz |
| Ubuntu Desktop | `autoinstall` (cloud-init) orqali |
| Kali Linux (Installer) | `preseed` orqali |

UEFI va eski BIOS (MBR) rejimlari ikkalasi ham ishlaydi.

## Ichkarida nima bo'ladi

Federal joriy tizimdan foydalanuvchi nomi, kompyuter nomi, til, vaqt mintaqasi va klaviatura tartiblarini oladi, shuning uchun yangi tizim siz o'rgangan holatda ochiladi. Windows o'rnatilayotgan bo'lsa, hozirgi drayverlar va saqlangan Wi-Fi tarmoqlari ham ko'chiriladi, yangi Windows birinchi kirishdayoq internetga ulanadi.

Tizim diski tanlansa, C: biroz qisqartirilib, uning yonida `FEDERAL` nomli bo'lim ochiladi. Boshqa disk tanlansa, o'sha disk tozalanadi va C: ga umuman tegilmaydi. Qayta yuklashdan oldin "Отменить всё" bosilsa, bo'lim o'chiriladi, C: asl hajmiga qaytadi, yuklagich yozuvlari olib tashlanadi va BitLocker himoyasi qayta yoqiladi.

Windows o'rnatilganda, birinchi kirishdan keyin `FEDERAL` bo'limi o'zini o'chiradi va bo'shagan joy C: ga qo'shiladi.

## Ko'rinishi

Interfeys qog'oz daftar uslubida: qalam bilan chizilgan ramkalar, skotch, stikerlar va qo'lda yozilgan shriftlar.

| | |
|---|---|
| <img src="docs/screenshots/iso.png" alt="ISO tanlash"> | <img src="docs/screenshots/checks.png" alt="Tekshiruv va sozlamalar"> |
| <img src="docs/screenshots/confirm.png" alt="Tasdiqlash"> | <img src="docs/screenshots/progress.png" alt="O'rnatish jarayoni"> |

## Ishlatish

Eng so'nggi `Federal.exe` ni [Releases](https://github.com/aza4k/federal/releases) bo'limidan yuklab oling va administrator sifatida ishga tushiring (dastur buni o'zi so'raydi). Keyin to'rt qadam: ISO, disk, tekshiruv, o'rnatish.

> [!WARNING]
> Tanlangan diskdagi barcha ma'lumotlar o'chiriladi. Muhim fayllaringizni oldindan boshqa joyga ko'chirib qo'ying. Noutbuk bo'lsa, zaryadlovchini ulab qo'ying.

> [!NOTE]
> Yangi tizimga parolsiz avtomatik kirish yoqiladi. Kompyuterni boshqalar ham ishlatsa, o'rnatishdan keyin parol qo'yib oling.

Linux o'rnatilayotgan bo'lsa va Secure Boot yoqilgan bo'lsa, dastur ogohlantiradi, chunki ba'zi kompyuterlarda uni BIOS'da o'chirishga to'g'ri keladi.

## O'zingiz yig'moqchi bo'lsangiz

Rust 1.88 yoki undan yangisi kerak.

Windows'da:

```powershell
cargo build --release -p federal-app
```

Linux'dan Windows uchun (MinGW orqali):

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt install mingw-w64
cargo build --release --target x86_64-pc-windows-gnu -p federal-app
```

Tayyor fayl `target/.../release/federal-app.exe` da paydo bo'ladi.

Testlar:

```bash
cargo test -p federal-core -p federal-win
```

## Loyiha tuzilishi

| Papka | Vazifasi |
|---|---|
| `crates/federal-core` | ISO faylni o'qish, sozlamalar, avtoo'rnatish fayllarini yaratish. Platformaga bog'liq emas |
| `crates/federal-win` | Windows bilan ishlash: disklar, bo'limlar, BCD yuklagichi, DISM, tekshiruvlar |
| `crates/federal-app` | Slint'dagi interfeys va hammasini bog'lovchi `main.rs` |
| `crates/federal-core/templates` | `autounattend.xml`, `user-data`, `preseed.cfg` va `grub.cfg` shablonlari |
| `assets` | GRUB fayllari va shriftlar |

## Litsenziya

Federal kodi [MIT](LICENSE) litsenziyasi ostida. GRUB fayllari, shriftlar va kutubxonalarning o'z litsenziyalari bor, ular [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) da yozilgan.
