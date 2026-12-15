use crate::config::{expand_env_vars, AppConfig, BrowserConfig};
use regex::Regex;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use url::Url;

#[derive(Debug, Clone)]
pub struct RouteDecision {
    pub url: String,
    pub host: String,
    pub matched_rule: Option<String>,
    pub requested_browser: String,
    pub resolved_browser: String,
    pub browser_path: PathBuf,
    pub args: Vec<String>,
    pub routing_enabled: bool,
}

impl RouteDecision {
    pub fn browser_display(&self) -> String {
        if self
            .requested_browser
            .eq_ignore_ascii_case(&self.resolved_browser)
            || self.requested_browser.is_empty()
        {
            self.resolved_browser.clone()
        } else {
            format!(
                "{} (fallback from {})",
                self.resolved_browser, self.requested_browser
            )
        }
    }

    pub fn rule_display(&self) -> String {
        if !self.routing_enabled {
            "(отключено -> по умолчанию)".to_string()
        } else {
            self.matched_rule
                .clone()
                .unwrap_or_else(|| "(по умолчанию)".to_string())
        }
    }

    pub fn format_dry_run(&self) -> String {
        format!(
            "URL:     {}\nHost:    {}\nEnabled: {}\nRule:    {}\nBrowser: {}\nExec:    \"{}\" {}",
            self.url,
            if self.host.is_empty() {
                "(unknown)"
            } else {
                &self.host
            },
            if self.routing_enabled { "yes" } else { "no" },
            self.rule_display(),
            self.browser_display(),
            self.browser_path.display(),
            self.args.join(" ")
        )
    }
}

pub fn parse_url(raw: &str) -> Option<Url> {
    if let Ok(u) = Url::parse(raw) {
        return Some(u);
    }
    Url::parse(&format!("https://{}", raw)).ok()
}

pub fn resolve_route(config: &AppConfig, raw_url: &str) -> Result<RouteDecision, String> {
    let parsed = parse_url(raw_url);
    let host = parsed
        .as_ref()
        .and_then(|u| u.host_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut matched_rule: Option<String> = None;
    let mut requested_browser = config.default_browser.clone();

    if config.enabled {
        if let Some(ref uri) = parsed {
            if !host.is_empty() {
                let host_and_path = format!("{}{}", host, uri.path());
                let full_url = uri.as_str();

                for rule in &config.rules {
                    let pattern = rule.pattern.trim();
                    let browser = rule.browser.trim();
                    if pattern.is_empty() || browser.is_empty() {
                        continue;
                    }
                    if is_rule_match(pattern, &host, &host_and_path, full_url) {
                        matched_rule = Some(pattern.to_string());
                        requested_browser = browser.to_string();
                        break;
                    }
                }
            }
        }
    }

    let (resolved_browser, browser_cfg) = resolve_browser_config(config, &requested_browser)
        .ok_or_else(|| {
            "Не удалось определить браузер. Проверьте список браузеров и браузер по умолчанию."
                .to_string()
        })?;

    let browser_path = PathBuf::from(expand_env_vars(&browser_cfg.path));
    if browser_path.as_os_str().is_empty() {
        return Err(format!(
            "Для браузера '{}' не задан путь к exe.",
            resolved_browser
        ));
    }

    if let Ok(current_exe) = std::env::current_exe() {
        if paths_equal(&current_exe, &browser_path) {
            return Err(
                "Путь браузера указывает на сам url-router.exe (защита от бесконечного цикла)."
                    .to_string(),
            );
        }
    }

    let args = build_args(&browser_cfg.args, raw_url);

    Ok(RouteDecision {
        url: raw_url.to_string(),
        host,
        matched_rule,
        requested_browser,
        resolved_browser,
        browser_path,
        args,
        routing_enabled: config.enabled,
    })
}

pub fn launch_url(config: &AppConfig, config_path: &Path, raw_url: &str) -> Result<RouteDecision, String> {
    let decision = resolve_route(config, raw_url)?;

    if !decision.browser_path.exists() {
        return Err(format!(
            "Исполняемый файл браузера не найден: {}",
            decision.browser_path.display()
        ));
    }

    write_log(config, config_path, &decision);

    Command::new(&decision.browser_path)
        .args(&decision.args)
        .spawn()
        .map_err(|e| {
            format!(
                "Не удалось запустить {}: {}",
                decision.browser_path.display(),
                e
            )
        })?;

    Ok(decision)
}

fn resolve_browser_config<'a>(
    config: &'a AppConfig,
    requested_key: &str,
) -> Option<(String, &'a BrowserConfig)> {
    if !requested_key.is_empty() {
        if let Some((k, cfg)) = find_browser_ci(config, requested_key) {
            let expanded = expand_env_vars(&cfg.path);
            if !expanded.is_empty() && Path::new(&expanded).exists() {
                return Some((k.clone(), cfg));
            }
        }
    }

    if !config.default_browser.is_empty() {
        if let Some((k, cfg)) = find_browser_ci(config, &config.default_browser) {
            return Some((k.clone(), cfg));
        }
    }

    config
        .browsers
        .iter()
        .find(|(_, cfg)| !cfg.path.trim().is_empty())
        .map(|(k, cfg)| (k.clone(), cfg))
}

fn find_browser_ci<'a>(
    config: &'a AppConfig,
    key: &str,
) -> Option<(&'a String, &'a BrowserConfig)> {
    config
        .browsers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
}

fn build_args(template: &[String], url: &str) -> Vec<String> {
    if template.is_empty() {
        return vec![url.to_string()];
    }

    let mut inserted = false;
    let mut out = Vec::with_capacity(template.len() + 1);
    for raw in template {
        if contains_url_placeholder(raw) {
            out.push(replace_url_placeholder(raw, url));
            inserted = true;
        } else {
            out.push(raw.clone());
        }
    }
    if !inserted {
        out.push(url.to_string());
    }
    out
}

fn contains_url_placeholder(s: &str) -> bool {
    s.to_ascii_lowercase().contains("{url}")
}

fn replace_url_placeholder(s: &str, url: &str) -> String {
    if let Ok(re) = Regex::new("(?i)\\{url\\}") {
        re.replace_all(s, |_caps: &regex::Captures| url).into_owned()
    } else {
        s.replace("{url}", url)
    }
}

pub fn is_rule_match(pattern: &str, host: &str, host_and_path: &str, full_url: &str) -> bool {
    if let Some(re_pat) = pattern
        .strip_prefix("re:")
        .or_else(|| pattern.strip_prefix("RE:"))
    {
        return Regex::new(&format!("(?i){}", re_pat))
            .map(|re| re.is_match(full_url))
            .unwrap_or(false);
    }

    let lower = pattern.to_ascii_lowercase();

    if lower.contains('/') {
        return wildcard_match(&host_and_path.to_ascii_lowercase(), &lower);
    }

    if let Some(suffix) = lower.strip_prefix("*.") {
        let dot_suffix = format!(".{}", suffix);
        return host.ends_with(&dot_suffix);
    }

    if let Some(bare) = lower.strip_prefix('.') {
        return host == bare || host.ends_with(&lower);
    }

    if lower.contains('*') || lower.contains('?') {
        return wildcard_match(host, &lower);
    }

    host == lower
}

fn wildcard_match(input: &str, pattern: &str) -> bool {
    let mut re_str = String::from("(?i)^");
    for ch in pattern.chars() {
        match ch {
            '*' => re_str.push_str(".*"),
            '?' => re_str.push('.'),
            other => re_str.push_str(&regex::escape(&other.to_string())),
        }
    }
    re_str.push('$');
    Regex::new(&re_str)
        .map(|re| re.is_match(input))
        .unwrap_or(false)
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    let a_str = a.to_string_lossy().to_ascii_lowercase();
    let b_str = b.to_string_lossy().to_ascii_lowercase();
    a_str == b_str
}

fn write_log(config: &AppConfig, config_path: &Path, decision: &RouteDecision) {
    if config.log_file.trim().is_empty() {
        return;
    }
    let log_path = {
        let p = PathBuf::from(config.log_file.trim());
        if p.is_absolute() {
            p
        } else {
            config_path
                .parent()
                .map(|d| d.join(&p))
                .unwrap_or(p)
        }
    };
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(
            file,
            "enabled={} | rule={} | browser={} | url={}",
            decision.routing_enabled,
            decision.rule_display(),
            decision.browser_display(),
            decision.url
        );
    }
}
