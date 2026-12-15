#[cfg(windows)]
mod imp {
    use std::path::Path;
    use std::ptr;
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    const APP_ID: &str = "URLRouter";
    const PROG_ID: &str = "URLRouterHTML";
    const APP_DISPLAY_NAME: &str = "URL Router";
    const APP_DESCRIPTION: &str = "Opens links in a browser chosen by domain rules";

    pub fn is_registered() -> bool {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(reg_apps) = hkcu.open_subkey(r"Software\RegisteredApplications") {
            let val: Result<String, _> = reg_apps.get_value(APP_ID);
            return val.is_ok();
        }
        false
    }

    pub fn is_default_browser() -> bool {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let check = |proto: &str| -> bool {
            let path = format!(
                r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\{}\UserChoice",
                proto
            );
            hkcu.open_subkey(&path)
                .ok()
                .and_then(|k| k.get_value::<String, _>("ProgId").ok())
                .map(|v| v.eq_ignore_ascii_case(PROG_ID))
                .unwrap_or(false)
        };
        check("http") && check("https")
    }

    pub fn detect_system_default_browser_prog_id() -> Option<String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        hkcu.open_subkey(
            r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice",
        )
        .ok()
        .and_then(|k| k.get_value::<String, _>("ProgId").ok())
        .filter(|v| !v.eq_ignore_ascii_case(PROG_ID))
    }

    /// Сканирует реестр StartMenuInternet (HKLM и HKCU) и возвращает найденные (имя, путь к exe).
    pub fn discover_registry_browsers() -> Vec<(String, String)> {
        let mut found = Vec::new();
        let roots = [
            RegKey::predef(HKEY_LOCAL_MACHINE),
            RegKey::predef(HKEY_CURRENT_USER),
        ];

        for root in &roots {
            let Ok(clients) = root.open_subkey(r"SOFTWARE\Clients\StartMenuInternet") else {
                continue;
            };
            for sub_name in clients.enum_keys().flatten() {
                let lower = sub_name.to_ascii_lowercase();
                if lower.contains("iexplore") || lower == "urlrouter" {
                    continue;
                }
                let cmd_path = format!(r"{}\shell\open\command", sub_name);
                let Ok(cmd_key) = clients.open_subkey(&cmd_path) else {
                    continue;
                };
                let Ok(raw_cmd) = cmd_key.get_value::<String, _>("") else {
                    continue;
                };
                if let Some(exe) = extract_exe_path(&raw_cmd) {
                    if Path::new(&exe).exists() {
                        let friendly = normalize_browser_name(&sub_name, &exe);
                        found.push((friendly, exe));
                    }
                }
            }
        }

        found
    }

    fn extract_exe_path(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(rest) = trimmed.strip_prefix('"') {
            if let Some(end) = rest.find('"') {
                return Some(rest[..end].to_string());
            }
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(pos) = lower.find(".exe") {
            return Some(trimmed[..pos + 4].trim_matches('"').to_string());
        }
        trimmed.split_whitespace().next().map(|s| s.to_string())
    }

    fn normalize_browser_name(reg_key: &str, exe_path: &str) -> String {
        let combined = format!(
            "{} {}",
            reg_key.to_ascii_lowercase(),
            exe_path.to_ascii_lowercase()
        );
        if combined.contains("brave") {
            return "brave".to_string();
        }
        if combined.contains("firefox") {
            return "firefox".to_string();
        }
        if combined.contains("chrome") && !combined.contains("chromium") {
            return "chrome".to_string();
        }
        if combined.contains("msedge") || combined.contains("edge") {
            return "edge".to_string();
        }
        if combined.contains("vivaldi") {
            return "vivaldi".to_string();
        }
        if combined.contains("opera gx") {
            return "opera-gx".to_string();
        }
        if combined.contains("opera") {
            return "opera".to_string();
        }
        if combined.contains("yandex") {
            return "yandex".to_string();
        }
        if combined.contains("zen") {
            return "zen".to_string();
        }
        if combined.contains("arc") {
            return "arc".to_string();
        }
        if combined.contains("librewolf") {
            return "librewolf".to_string();
        }
        if combined.contains("floorp") {
            return "floorp".to_string();
        }
        if combined.contains("chromium") {
            return "chromium".to_string();
        }

        Path::new(exe_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(reg_key)
            .to_ascii_lowercase()
    }

    pub fn register_browser() -> Result<(), String> {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("Не удалось определить путь к exe: {}", e))?;
        let exe_str = exe_path.to_string_lossy().to_string();
        let command = format!("\"{}\" \"%1\"", exe_str);
        let icon = format!("{},0", exe_str);

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);

        // 1. ProgID
        let (prog_key, _) = hkcu
            .create_subkey(format!(r"Software\Classes\{}", PROG_ID))
            .map_err(|e| format!("Ошибка реестра (ProgID): {}", e))?;
        prog_key
            .set_value("", &format!("{} URL", APP_DISPLAY_NAME))
            .map_err(|e| e.to_string())?;
        prog_key
            .set_value("URL Protocol", &"")
            .map_err(|e| e.to_string())?;

        let (icon_key, _) = hkcu
            .create_subkey(format!(r"Software\Classes\{}\DefaultIcon", PROG_ID))
            .map_err(|e| e.to_string())?;
        icon_key.set_value("", &icon).map_err(|e| e.to_string())?;

        let (cmd_key, _) = hkcu
            .create_subkey(format!(r"Software\Classes\{}\shell\open\command", PROG_ID))
            .map_err(|e| e.to_string())?;
        cmd_key.set_value("", &command).map_err(|e| e.to_string())?;

        // 2. StartMenuInternet
        let client_base = format!(r"Software\Clients\StartMenuInternet\{}", APP_ID);
        let (client_key, _) = hkcu.create_subkey(&client_base).map_err(|e| e.to_string())?;
        client_key
            .set_value("", &APP_DISPLAY_NAME)
            .map_err(|e| e.to_string())?;

        let (cap_key, _) = hkcu
            .create_subkey(format!(r"{}\Capabilities", client_base))
            .map_err(|e| e.to_string())?;
        cap_key
            .set_value("ApplicationName", &APP_DISPLAY_NAME)
            .map_err(|e| e.to_string())?;
        cap_key
            .set_value("ApplicationDescription", &APP_DESCRIPTION)
            .map_err(|e| e.to_string())?;

        let (url_assoc_key, _) = hkcu
            .create_subkey(format!(r"{}\Capabilities\URLAssociations", client_base))
            .map_err(|e| e.to_string())?;
        url_assoc_key
            .set_value("http", &PROG_ID)
            .map_err(|e| e.to_string())?;
        url_assoc_key
            .set_value("https", &PROG_ID)
            .map_err(|e| e.to_string())?;

        let (client_icon_key, _) = hkcu
            .create_subkey(format!(r"{}\DefaultIcon", client_base))
            .map_err(|e| e.to_string())?;
        client_icon_key
            .set_value("", &icon)
            .map_err(|e| e.to_string())?;

        let (client_cmd_key, _) = hkcu
            .create_subkey(format!(r"{}\shell\open\command", client_base))
            .map_err(|e| e.to_string())?;
        client_cmd_key
            .set_value("", &format!("\"{}\"", exe_str))
            .map_err(|e| e.to_string())?;

        // 3. RegisteredApplications
        let (reg_apps_key, _) = hkcu
            .create_subkey(r"Software\RegisteredApplications")
            .map_err(|e| e.to_string())?;
        reg_apps_key
            .set_value(APP_ID, &format!(r"{}\Capabilities", client_base))
            .map_err(|e| e.to_string())?;

        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST,
                ptr::null(),
                ptr::null(),
            );
        }

        Ok(())
    }

    pub fn unregister_browser() -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);

        if let Ok(reg_apps) = hkcu.open_subkey_with_flags(
            r"Software\RegisteredApplications",
            winreg::enums::KEY_SET_VALUE,
        ) {
            let _ = reg_apps.delete_value(APP_ID);
        }

        let _ = hkcu.delete_subkey_all(format!(r"Software\Clients\StartMenuInternet\{}", APP_ID));
        let _ = hkcu.delete_subkey_all(format!(r"Software\Classes\{}", PROG_ID));

        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST,
                ptr::null(),
                ptr::null(),
            );
        }

        Ok(())
    }

    pub fn open_default_apps_settings() {
        // В Windows 11 открывает сразу страницу URL Router с кнопкой «По умолчанию»
        let uri = format!("ms-settings:defaultapps?registeredAppUser={}", APP_ID);
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", &uri])
            .spawn();
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_registered() -> bool {
        false
    }
    pub fn is_default_browser() -> bool {
        false
    }
    pub fn detect_system_default_browser_prog_id() -> Option<String> {
        None
    }
    pub fn discover_registry_browsers() -> Vec<(String, String)> {
        Vec::new()
    }
    pub fn register_browser() -> Result<(), String> {
        Err("Регистрация в реестре поддерживается только на Windows.".to_string())
    }
    pub fn unregister_browser() -> Result<(), String> {
        Err("Удаление регистрации поддерживается только на Windows.".to_string())
    }
    pub fn open_default_apps_settings() {}
}

pub use imp::*;
