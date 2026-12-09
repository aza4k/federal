# Third-party components

Federal is released under the MIT license ([LICENSE](LICENSE)). The repository and the built `Federal.exe` also contain files from other projects, each under its own license.

## GRUB 2

`assets/grubx64.efi`, `assets/grub_core.img` and `assets/grub_boot.img` come from GNU GRUB 2.14 (the `grub` package from Kali Linux, version `2.14-4+kali1`). They are embedded in the program and used to start the Linux installers.

GRUB is licensed under the GNU GPL, version 3 or later. Source code:
https://www.gnu.org/software/grub/ and https://git.savannah.gnu.org/cgit/grub.git

Federal does not modify GRUB. It only writes these files to disk and registers them with the boot loader.

## Fonts

| File | Font | Author | License |
|---|---|---|---|
| `assets/fonts/Pangolin-Regular.ttf` | Pangolin | The Pangolin Project Authors | SIL OFL 1.1, [text](assets/fonts/OFL-Pangolin.txt) |
| `assets/fonts/Neucha.ttf` | Neucha | Jovanny Lemonad | SIL OFL 1.1, [text](assets/fonts/OFL-Neucha.txt) |
| `assets/fonts/NotoSans-Regular.ttf` | Noto Sans | Google | SIL OFL 1.1, [text](https://openfontlicense.org/open-font-license-official-text/) |

## Rust libraries

The full list with versions is in `Cargo.lock`. The main ones: [Slint](https://slint.dev) (GPLv3 / Royalty-free 2.0 / commercial), [minijinja](https://github.com/mitsuhiko/minijinja) (Apache-2.0), [rfd](https://github.com/PolyMeilex/rfd) (MIT), [windows-rs](https://github.com/microsoft/windows-rs) (MIT / Apache-2.0), [serde](https://serde.rs) (MIT / Apache-2.0).

Federal uses Slint under the Royalty-free 2.0 license, which asks for a "Made with Slint" attribution in the program or on its page. The badge in the README covers that.
