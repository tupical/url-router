#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod gui;
mod icon;
mod registry;
mod router;
mod text_input;

use config::{default_config_path, load_config};
use router::{launch_url, resolve_route};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    let mut config_path: Option<PathBuf> = None;
    let mut dry_run = false;
    let mut register = false;
    let mut unregister = false;
    let mut show_help = false;
    let mut start_hidden = false;
    let mut target_url: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" | "/?" => show_help = true,
            "--register" => register = true,
            "--unregister" => unregister = true,
            "--dry-run" | "-n" => dry_run = true,
            "--tray" | "--minimized" => start_hidden = true,
            "--config" | "-c" if i + 1 < args.len() => {
                i += 1;
                config_path = Some(PathBuf::from(&args[i]));
            }
            arg if !arg.starts_with('-') && target_url.is_none() => {
                target_url = Some(arg.to_string());
            }
            _ => {}
        }
        i += 1;
    }

    let cfg_path = config_path.unwrap_or_else(default_config_path);

    if show_help {
        attach_parent_console();
        print_help();
        return ExitCode::SUCCESS;
    }

    if register {
        attach_parent_console();
        return match registry::register_browser() {
            Ok(()) => {
                println!("URL Router зарегистрирован в Windows (HKCU).");
                println!("Выберите его в: Параметры -> Приложения -> Приложения по умолчанию -> URL Router (HTTP / HTTPS).");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("Ошибка регистрации: {}", e);
                ExitCode::FAILURE
            }
        };
    }

    if unregister {
        attach_parent_console();
        return match registry::unregister_browser() {
            Ok(()) => {
                println!("Регистрация URL Router удалена из Windows (HKCU).");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("Ошибка удаления регистрации: {}", e);
                ExitCode::FAILURE
            }
        };
    }

    // Быстрый путь маршрутизации URL (без инициализации GUI и трея)
    if let Some(url) = target_url {
        let cfg = match load_config(&cfg_path) {
            Ok(c) => c,
            Err(e) => {
                attach_parent_console();
                eprintln!("Ошибка загрузки конфига: {}", e);
                return ExitCode::FAILURE;
            }
        };

        if dry_run {
            attach_parent_console();
            return match resolve_route(&cfg, &url) {
                Ok(decision) => {
                    println!("{}", decision.format_dry_run());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Ошибка: {}", e);
                    ExitCode::FAILURE
                }
            };
        }

        return match launch_url(&cfg, &cfg_path, &url) {
            Ok(_) => ExitCode::SUCCESS,
            Err(e) => {
                attach_parent_console();
                eprintln!("Ошибка запуска браузера: {}", e);
                ExitCode::FAILURE
            }
        };
    }

    // Режим GUI + иконка в трее (защита от дубликата экземпляра)
    let _single_instance_guard = match acquire_single_instance() {
        SingleInstance::Acquired(guard) => guard,
        SingleInstance::AlreadyRunning => {
            focus_existing_window();
            return ExitCode::SUCCESS;
        }
    };

    if let Err(e) = gui::run_gui(cfg_path, start_hidden) {
        attach_parent_console();
        eprintln!("{}", e);
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

fn print_help() {
    println!(
        "URL Router — открывает ссылки в браузере по правилам домена.\n\n\
        Использование:\n\
          url-router.exe                      Открыть окно настроек и иконку в трее\n\
          url-router.exe --tray               Запустить сразу свёрнутым в трей\n\
          url-router.exe <url>                Открыть URL по правилам из config.json\n\
          url-router.exe --dry-run <url>      Показать выбранный браузер без запуска\n\
          url-router.exe --config <path>      Использовать другой config.json\n\
          url-router.exe --register           Зарегистрировать как браузер в Windows (HKCU)\n\
          url-router.exe --unregister         Удалить регистрацию из Windows (HKCU)\n\
          url-router.exe --help               Показать эту справку"
    );
}

#[cfg(windows)]
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

#[cfg(windows)]
enum SingleInstance {
    Acquired(MutexGuard),
    AlreadyRunning,
}

#[cfg(windows)]
struct MutexGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for MutexGuard {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(windows)]
fn acquire_single_instance() -> SingleInstance {
    use std::ptr;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = "Local\\UrlRouterTrayAppMutex\0".encode_utf16().collect();
    unsafe {
        let handle = CreateMutexW(ptr::null(), 0, name.as_ptr());
        if handle.is_null() {
            return SingleInstance::Acquired(MutexGuard(ptr::null_mut()));
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            windows_sys::Win32::Foundation::CloseHandle(handle);
            return SingleInstance::AlreadyRunning;
        }
        SingleInstance::Acquired(MutexGuard(handle))
    }
}

#[cfg(windows)]
fn focus_existing_window() {
    use std::ptr;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let title: Vec<u16> = "URL Router\0".encode_utf16().collect();
    unsafe {
        let hwnd = FindWindowW(ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_SHOW);
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(windows))]
enum SingleInstance {
    Acquired(()),
    #[allow(dead_code)]
    AlreadyRunning,
}

#[cfg(not(windows))]
fn acquire_single_instance() -> SingleInstance {
    SingleInstance::Acquired(())
}

#[cfg(not(windows))]
fn focus_existing_window() {}
