<p align="center">
  <img src="assets/icon.svg" alt="URL Router" width="96" height="96" />
</p>

<h1 align="center">URL Router</h1>

<p align="center">
  Открывает ссылки в нужном браузере по правилам домена.
</p>

<p align="center">
  <a href="https://github.com/tupical/url-router/releases/latest">
    <img src="https://img.shields.io/github/v/release/tupical/url-router?style=flat-square&color=38bdf8" alt="Release" />
  </a>
  <img src="https://img.shields.io/badge/platform-Windows-0f172a?style=flat-square" alt="Windows" />
  <img src="https://img.shields.io/badge/UI-GPUI-3b82f6?style=flat-square" alt="GPUI" />
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/tupical/url-router?style=flat-square" alt="License" />
  </a>
</p>

---

## Быстрый старт

1. Скачайте `url-router.exe` из [последнего релиза](https://github.com/tupical/url-router/releases/latest).
2. Запустите — при первом старте автоматически найдутся установленные браузеры.
3. Нажмите **Включено** (если URL Router ещё не выбран браузером по умолчанию, откроется страница **Приложения по умолчанию → URL Router**).

Конфигурация хранится в `%APPDATA%\url-router\config.json`.

## Правила

Правила проверяются сверху вниз, срабатывает первое совпадение. Если ничего не подошло (или маршрутизация выключена), ссылка открывается в браузере по умолчанию.

| Формат | Пример | Что матчит |
| --- | --- | --- |
| Точный домен | `github.com` | только `github.com` |
| Домен и поддомены | `.github.com` | `github.com`, `gist.github.com`, `a.b.github.com` |
| Только поддомены | `*.github.com` | `gist.github.com`, но не `github.com` |
| Домен и путь | `github.com/org/*` | любые ссылки внутри `github.com/org/` |
| Регулярное выражение | `re:^https://.*\.local/` | проверка по полному URL |

Для одного браузера можно добавить несколько записей с разными аргументами (например, профили Chrome: `--profile-directory="Profile 1" {url}`).

## CLI

```powershell
.\url-router.exe                         # окно настроек + трей
.\url-router.exe --tray                  # запуск свёрнутым в трей
.\url-router.exe --dry-run https://...   # проверить выбор браузера без запуска
.\url-router.exe --config path.json ...  # использовать другой конфиг
.\url-router.exe --register              # зарегистрировать в HKCU
.\url-router.exe --unregister            # удалить регистрацию из HKCU
```

## Сборка

```powershell
# Нативно на Windows (Rust MSVC)
cargo build --release --target x86_64-pc-windows-msvc
```
