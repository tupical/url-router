use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BrowserConfig {
    pub path: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleConfig {
    #[serde(rename = "match")]
    pub pattern: String,
    pub browser: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(rename = "defaultBrowser", default)]
    pub default_browser: String,
    #[serde(rename = "logFile", default)]
    pub log_file: String,
    #[serde(default)]
    pub browsers: BTreeMap<String, BrowserConfig>,
    #[serde(default)]
    pub rules: Vec<RuleConfig>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut browsers = BTreeMap::new();
        let mut candidates: Vec<(&str, String)> = vec![
            (
                "chrome",
                r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
            ),
            (
                "brave",
                r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe".to_string(),
            ),
            (
                "edge",
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".to_string(),
            ),
            (
                "firefox",
                r"C:\Program Files\Mozilla Firefox\firefox.exe".to_string(),
            ),
        ];

        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let store_ff = PathBuf::from(local_app_data)
                .join("Microsoft")
                .join("WindowsApps")
                .join("firefox.exe");
            candidates.push(("firefox", store_ff.to_string_lossy().to_string()));
        }

        for (name, path) in candidates {
            if !browsers.contains_key(name) && Path::new(&path).exists() {
                browsers.insert(
                    name.to_string(),
                    BrowserConfig {
                        path,
                        args: vec!["{url}".to_string()],
                    },
                );
            }
        }

        let default_browser = browsers
            .keys()
            .next()
            .cloned()
            .unwrap_or_else(|| "chrome".to_string());

        if browsers.is_empty() {
            browsers.insert(
                "chrome".to_string(),
                BrowserConfig {
                    path: r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
                    args: vec!["{url}".to_string()],
                },
            );
        }

        Self {
            enabled: true,
            default_browser: default_browser.clone(),
            log_file: String::new(),
            browsers,
            rules: vec![RuleConfig {
                pattern: ".github.com".to_string(),
                browser: default_browser,
            }],
        }
    }
}

pub fn default_config_path() -> PathBuf {
    if let Some(app_data) = std::env::var_os("APPDATA") {
        if !app_data.is_empty() {
            return PathBuf::from(app_data).join("url-router").join("config.json");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("url-router")
                .join("config.json");
        }
    }
    PathBuf::from("config.json")
}

pub fn load_config(path: &Path) -> Result<AppConfig, String> {
    if !path.exists() {
        // Если рядом с exe остался старый config.json — мигрируем его в единый путь
        if let Some(legacy) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("config.json")))
        {
            if legacy != path && legacy.exists() {
                if let Ok(raw) = fs::read_to_string(&legacy) {
                    if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
                        let _ = save_config(path, &cfg);
                        return Ok(cfg);
                    }
                }
            }
        }

        let cfg = AppConfig::default();
        let _ = save_config(path, &cfg);
        return Ok(cfg);
    }

    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Не удалось прочитать {}: {}", path.display(), e))?;
    serde_json::from_str(&raw)
        .map_err(|e| format!("Ошибка разбора {}: {}", path.display(), e))
}

pub fn save_config(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Не удалось создать папку {}: {}", parent.display(), e))?;
        }
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Ошибка сериализации конфига: {}", e))?;
    fs::write(path, json)
        .map_err(|e| format!("Не удалось сохранить {}: {}", path.display(), e))
}

pub fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(end_rel) = chars[i + 1..].iter().position(|&c| c == '%') {
                let end = i + 1 + end_rel;
                let var_name: String = chars[i + 1..end].iter().collect();
                if !var_name.is_empty() {
                    if let Ok(val) = std::env::var(&var_name) {
                        out.push_str(&val);
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub fn split_args_string(input: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    result.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        result.push(current);
    }
    result
}

pub fn join_args_string(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.is_empty() || arg.chars().any(|c| c.is_whitespace()) {
                format!("\"{}\"", arg)
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
