# GNEVIFY · Windows

Требуются Rust с поддержкой edition 2024, инструменты MSVC и Windows SDK (`rc.exe`).

```powershell
cargo test --locked --release
cargo build --locked --release
```

Результат: `target/release/gnevify.exe`. Чтобы указать свой идентификатор клиента каталога, задай `GNEVIFY_SC_CLIENT_ID` перед сборкой или введи его в настройках запущенного приложения. Не добавляй локальные значения в Git.
