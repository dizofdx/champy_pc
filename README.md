# champy_pc

Нативный Windows VPN-клиент на чистом **Rust** (`eframe 0.38` / `egui 0.38` / `glow`, без WebView2) на базе **XTLS/Xray-core** (`v26.12.22`) и **Wintun** (`0.14.1`), вдохновлённый Material 3 Expressive и проектом `champy`.

## Возможности
- **Режимы туннеля**:
  - **System Proxy** (`http` + `socks` с автоматическим снимком и откатом WinINet);
  - **Native TUN** (`wintun.dll 0.14.1`, защита от утечек DNS через WFP, маршрутизация IPv6 с проверкой реестра Windows, split-tunneling по процессам Windows, graceful `CTRL_BREAK_EVENT` + откат `WeakHostSend`).
- **Материалы и кастомизация**:
  - бесшовный frameless titlebar с поддержкой **Windows 11 Snap Layouts** (`SetWindowSubclass`);
  - **Liquid Glass** (2-проходный GPU Kawase Blur + мягкий верхний световой блик), экспериментальные **Windows 11 Mica / Acrylic**, **Solid M3** и **AMOLED**;
  - переключаемая навигация: **Сайдбар** / **Узкий Rail** / **Плавающая нижняя pill-панель**;
  - авто-палитра из 4 доминантных цветов обоев (OKLab k-means), акцент Windows, HEX и слайдер насыщенности;
  - живые обои (`PNG/JPG/JPEG/WebP`, анимированные `GIF/WebP` и `MP4`-луп через Windows Media Foundation) с автопаузой в трее и при сворачивании;
  - пресеты тем (*Chumpy Olive*, *Cyber Glass*, *Mica Clean*, *AMOLED Mono*) и безопасный whitelist-экспорт/импорт тем (`champy-theme:v1:...` / `.json`, без локальных путей и подписок).
- **Удобство и протоколы**:
  - `VLESS/Reality`, `VMess`, `Trojan`, `Shadowsocks`, `Hysteria2`, `WireGuard`, `SOCKS/HTTP`, raw Xray JSON, Clash YAML;
  - конструктор Bento на Главной: карточка подписки (`subscription-userinfo`), 60-секундный спарклайн скорости, быстрые тумблеры (`Обход РФ` / `LAN` / `Спуффер`) и опциональная карточка выходного IP (строго через активный SOCKS5h);
  - спуффер **Happ / INCY / Off**, режим **`#DIR`** (плоский список всех подписок), автопереключение **`#expiemember`** (Wi-Fi ↔ Ethernet / SSID), **Single Instance**, живые графики и логи ядра.

## Установка: Setup `.exe` vs Portable `.zip`
На странице [Releases](https://github.com/dizofdx/champy_pc/releases) доступны два варианта для Windows 10/11 (x64):

| Вариант | Где хранятся данные | Служба `ChampyVpnService` | Когда выбирать |
| --- | --- | --- | --- |
| **`champy_pc-<ver>-windows-x64-setup.exe`** | `%LOCALAPPDATA%\dizofdx\champy_pc\data` | Опциональная установка галочкой (Native TUN без повторных UAC) | Основной ПК, обычная установка в `Program Files\champy_pc` |
| **`champy_pc-<ver>-windows-x64-portable.zip`** | Подпапка `data\` рядом с `champy.exe` (включён маркер `portable`) | Не устанавливается (портативный UAC-helper `champy-service.exe --helper`) | Флешка, переносная папка, запуск без установки |

> **Про Windows SmartScreen.** Релизные сборки являются open-source и не подписаны платным EV-сертификатом, поэтому Windows SmartScreen может показать предупреждение *«Неизвестный издатель»*. Перед запуском сверьте хэш файла с `SHA256SUMS.txt` из того же релиза:
> ```powershell
> Get-FileHash .\champy_pc-0.1.0-windows-x64-setup.exe -Algorithm SHA256
> ```
> При необходимости нажмите *«Подробнее» → «Выполнить в любом случае»*.

## Архитектура workspace
- `crates/champy-core` — парсеры протоколов, `XrayConfigBuilder`, `#DIR`, `#expiemember`, `ThemePresetV1`, SQLite (WAL), gRPC `StatsService`.
- `crates/champy-win` — WinINet, Job Object + `CTRL_BREAK_EVENT`, `WeakHostSend`, WLAN/IP Helper, SDDL Named Pipe, DWM Mica/Acrylic + Snap Layouts, Media Foundation MP4 decoder, SHA-256 проверка ассетов.
- `crates/champy-service` — привилегированный процесс `champy-service.exe` (`--service` / `--install` / `--uninstall` / `--helper`).
- `crates/champy-app` — нативный GUI (`champy.exe`), трей, живые обои, GPU Kawase Blur, контроллер ядра.

## Сборка из исходников
Требуется Windows x64, Rust (`stable`, MSVC) и (опционально для `.exe`-установщика) [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
# 1. Скачать официальные Xray-core v26.12.22 и Wintun 0.14.1 с проверкой SHA-256
./scripts/fetch-assets.ps1 -OutDir runtime

# 2. Запустить тесты и собрать release
cargo test --workspace
cargo build --release --workspace

# 3. Упаковать portable.zip, setup.exe (если установлен ISCC) и SHA256SUMS.txt
./scripts/package-release.ps1 -Version 0.1.0
```

## Безопасность
Репозиторий не содержит реальных URL подписок, токенов, HWID, локальных БД SQLite, `settings.json`, `xray.exe` и `wintun.dll`. Внешние бинарники всегда подтягиваются из официальных релизов с проверкой закреплённых SHA-256.

## Лицензии
- Код `champy_pc`: **MIT** ([LICENSE](LICENSE)).
- Сторонние компоненты и шрифты: [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
