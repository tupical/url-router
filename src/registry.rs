#[cfg(windows)]
mod imp {
    use std::ptr;
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    use winreg::enums::HKEY_CURRENT_USER;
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
            SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, ptr::null(), ptr::null());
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
            SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, ptr::null(), ptr::null());
        }

        Ok(())
    }

    pub fn open_default_apps_settings() {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", "ms-settings:defaultapps"])
            .spawn();
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_registered() -> bool {
        false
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
