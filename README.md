# champy_pc

Нативный Rust Windows VPN-клиент на базе **XTLS/Xray-core** (`v26.12.22`) и **Wintun** (`0.14.1`) без WebView2 (`egui`/`eframe`), вдохновлённый Android-форком `champy`.

## Архитектура workspace
- `crates/champy-core` — парсеры протоколов (`VLESS/Reality`, `VMess`, `Trojan`, `Shadowsocks`, `Hysteria2`, `WireGuard`, `SOCKS/HTTP`, raw Xray JSON, Clash YAML, sing-box outbounds), `SubscriptionHeaders`, `GeodataSources`, `XrayConfigBuilder`, `#DIR` (`unmergeConfigs`), `#expiemember` (debounce `3 s`), SQLite (WAL), gRPC HTTP/2 `StatsService` без `protoc`, IPC-валидация.
- `crates/champy-win` — WinINet System Proxy (со снимком и откатом), `xray.exe` (`CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP` + graceful `CTRL_BREAK_EVENT` + Job Object `KILL_ON_JOB_CLOSE`), восстановление `WeakHostSend` (IPv4/IPv6), IP Helper API + WLAN SSID, SDDL Named Pipe DACL, Windows accent/theme, DPAPI, SHA-256 верификация бинарников.
- `crates/champy-service` — привилегированный helper/служба (`--service` для C2 без постоянных UAC и `--helper` для C3 portable mode через `runas`), строгий whitelist RPC, проверка SHA-256 `xray.exe` и `wintun.dll`, `HandlerService` hot-probe для пинга при активном TUN.
- `crates/champy-app` — нативный Rust UI (`Material 3 Expressive` / Bento / `AMOLED` / Windows Accent / `InterVariable`), системный трей, frameless/topmost мини-виджет (уничтожается при выключении), `#DIR` плоский список с виртуализацией и `Semaphore(6)`, `#expiemember` Wi-Fi ↔ Ethernet / SSID.

## Загрузка бинарных зависимостей (без коммита в Git)
```powershell
./scripts/fetch-assets.ps1 -OutDir runtime
```
Скрипт загружает официальные `Xray-windows-64.zip` (`v26.12.22`, `MPL-2.0`) и `wintun-0.14.1.zip` (`prebuilt-binaries-license.txt`), проверяет SHA-256, формирует `asset-hashes.json` и копирует уведомления лицензий.

## Локальная сборка и тесты
```powershell
cargo test --workspace --exclude champy-app
cargo build --release --workspace
```

## Лицензии
Код `champy_pc` распространяется под лицензией MIT ([LICENSE](LICENSE)). Дистрибутивы включают тексты лицензий `XTLS/Xray-core` (`MPL-2.0`), `Wintun` (`prebuilt-binaries-license.txt`) и `champy` (`MIT`).
