# Сторонние лицензии и уведомления (`THIRD_PARTY_LICENSES`)

Код `champy_pc` распространяется под лицензией **MIT** (см. [LICENSE](LICENSE), `Copyright (c) 2026 dizofdx`).

В бинарные дистрибутивы (`setup.exe` и `portable.zip`) включаются следующие сторонние компоненты и ресурсы (полные тексты лицензий копируются в подпапку `licenses/` при сборке через `scripts/fetch-assets.ps1`):

| Компонент | Версия / источник | Лицензия |
| --- | --- | --- |
| **XTLS/Xray-core** | `v26.12.22` — https://github.com/XTLS/Xray-core | **MPL-2.0** (`licenses/Xray-core_LICENSE`) |
| **Wintun** | `0.14.1` — https://www.wintun.net/ | **Wintun Prebuilt Binaries License** (`licenses/Wintun_LICENSE.txt`) |
| **champy** (Android-референс / UX-вдохновение) | https://github.com/dizofdx | **MIT** (`licenses/CHAMPY_MIT.txt`) |
| **Google Sans** (шрифт интерфейса) | `crates/champy-app/assets/fonts/GoogleSans.ttf` | **SIL Open Font License 1.1** (`crates/champy-app/assets/fonts/GoogleSans-OFL.txt`) |
| **Inter Variable** (шрифт интерфейса) | `crates/champy-app/assets/fonts/InterVariable.ttf` — https://rsms.me/inter/ | **SIL Open Font License 1.1** |
| **Lora** (акцентный шрифт заголовков) | `crates/champy-app/assets/fonts/Lora.ttf` | **SIL Open Font License 1.1** (`crates/champy-app/assets/fonts/Lora-OFL.txt`) |
| **Twemoji** (растровые флаги и эмодзи) | `crates/champy-app/assets/flags/`, `assets/emoji/` — https://github.com/jdecked/twemoji | **CC-BY 4.0** (https://creativecommons.org/licenses/by/4.0/) |

## Rust-зависимости
Проект использует open-source крейты из `crates.io` (`eframe`, `egui`, `glow`, `tokio`, `rusqlite`, `reqwest`, `serde`, `windows`, `windows-sys`, `windows-service`, `image`, `tray-icon`, `rfd`, `arboard` и др.), распространяемые преимущественно под `MIT` / `Apache-2.0`. Полный перечень зафиксирован в `Cargo.lock`.

## Безопасность сторонних бинарников
`xray.exe`, `wintun.dll`, `geoip.dat` и `geosite.dat` **не хранятся в Git**: скрипт `scripts/fetch-assets.ps1` скачивает официальные архивы и проверяет закреплённые контрольные суммы `SHA-256`, записывая манифест `asset-hashes.json` (UTF-8 без BOM). При запуске Native TUN служба/helper `champy-service.exe` повторно проверяет SHA-256 `xray.exe` и `wintun.dll`.
