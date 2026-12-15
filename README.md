# URL Router

Открывает ссылки в нужном браузере по правилам домена.

## Возможности

- **Редактор правил**:
  - Добавление, удаление, выбор браузера.
  - Форматы `match`: `example.com`, `.example.com` (домен + поддомены), `*.example.com` (только поддомены), `site.com/path/*`, `re:regex`.
- **Редактор браузеров**:
  - Добавление, удаление выбираемого браузера.
  - Поддержка произвольных аргументов (например, профилей Chrome: `--profile-directory="Profile 1" {url}`).
- **Мгновенная маршрутизация**: ссылка сразу передаётся нужному браузеру.

## Сборка для Windows (`x86_64-pc-windows-msvc`)

GPUI на Windows использует DirectX 11 / DirectWrite и требует таргет `x86_64-pc-windows-msvc`.

### Из WSL (кросс-компиляция через `cargo-xwin`)

```bash
rustup target add x86_64-pc-windows-msvc
cargo install --locked cargo-xwin
cargo xwin build --release --target x86_64-pc-windows-msvc
```

### Нативно на Windows (Visual Studio Build Tools + Rust MSVC)

```powershell
cargo build --release
```

## Команды

```powershell
# Открыть окно настроек + иконку в трее
.\url-router.exe

# Запустить сразу свёрнутым в трей
.\url-router.exe --tray

# Проверить маршрутизацию без запуска браузера
.\url-router.exe --dry-run https://gist.github.com/test

# Зарегистрировать / удалить регистрацию в Windows (HKCU, без админа)
.\url-router.exe --register
.\url-router.exe --unregister
```
