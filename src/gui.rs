use crate::config::{
    discover_browsers, join_args_string, load_config, save_config, split_args_string, AppConfig,
    BrowserConfig, RuleConfig,
};
use crate::icon::generate_rgba_icon;
use crate::registry;
use crate::router::resolve_route;
use crate::text_input::{self, TextInput, TextInputEvent};
use gpui::{
    div, prelude::*, px, rgb, size, App, AppContext, Bounds, Context, CursorStyle, ElementId,
    Entity, InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window, WindowBounds,
    WindowOptions,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const WINDOW_TITLE: &str = "URL Router";

// Цветовая палитра (тёмная, чистая)
const BG_MAIN: u32 = 0x161b22;
const BG_CARD: u32 = 0x1c2128;
const BG_HEADER: u32 = 0x0d1117;
const BORDER: u32 = 0x30363d;
const TEXT_PRIMARY: u32 = 0xe6edf3;
const TEXT_MUTED: u32 = 0x8b949e;
const ACCENT: u32 = 0x1f6feb;
const ACCENT_HOVER: u32 = 0x388bfd;
const SUCCESS: u32 = 0x238636;
const SUCCESS_TEXT: u32 = 0x3fb950;
const DANGER: u32 = 0xda3633;
const DANGER_HOVER: u32 = 0xf85149;
const BTN_SECONDARY: u32 = 0x21262d;
const BTN_SECONDARY_HOVER: u32 = 0x30363d;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Rules,
    Browsers,
}

#[derive(Debug, Clone, Copy)]
enum BtnStyle {
    Primary,
    Secondary,
    Danger,
    Ghost,
}

fn btn(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    style: BtnStyle,
    disabled: bool,
) -> gpui::Stateful<gpui::Div> {
    let (bg, hover_bg, text_col, border_col) = match style {
        BtnStyle::Primary => (ACCENT, ACCENT_HOVER, 0xffffff, ACCENT),
        BtnStyle::Secondary => (BTN_SECONDARY, BTN_SECONDARY_HOVER, TEXT_PRIMARY, BORDER),
        BtnStyle::Danger => (DANGER, DANGER_HOVER, 0xffffff, DANGER),
        BtnStyle::Ghost => (BG_MAIN, BTN_SECONDARY, TEXT_MUTED, BG_MAIN),
    };

    let mut el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(30.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .text_size(px(13.0))
        .text_color(rgb(text_col))
        .border_1()
        .border_color(rgb(border_col))
        .bg(rgb(bg))
        .child(label.into());

    if disabled {
        el = el.opacity(0.45);
    } else {
        el = el
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(rgb(hover_bg)));
    }
    el
}

struct BrowserRow {
    id: usize,
    name_input: Entity<TextInput>,
    path_input: Entity<TextInput>,
    args_input: Entity<TextInput>,
    _subs: Vec<Subscription>,
}

struct RuleRow {
    id: usize,
    pattern_input: Entity<TextInput>,
    browser: String,
    _subs: Vec<Subscription>,
}

#[derive(Debug)]
enum TrayAction {
    ShowWindow,
    ToggleEnabled,
    Quit,
}

pub fn run_gui(config_path: PathBuf, start_hidden: bool) -> Result<(), String> {
    let config = load_config(&config_path)?;

    gpui_platform::application().run(move |cx: &mut App| {
        text_input::bind_keys(cx);

        let bounds = Bounds::centered(None, size(px(820.0), px(580.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(WINDOW_TITLE.into()),
                ..Default::default()
            }),
            show: !start_hidden,
            ..Default::default()
        };

        let cfg_path = config_path.clone();
        let initial_cfg = config.clone();

        let open_task = cx.open_window(options, move |window, cx| {
            cx.new(|cx| UrlRouterView::new(cfg_path, initial_cfg, window, cx))
        });

        cx.spawn(async move |cx| {
            if let Err(err) = open_task.await {
                eprintln!("Не удалось открыть окно URL Router: {:?}", err);
                let _ = cx.update(|cx| cx.quit());
            }
        })
        .detach();

        if !start_hidden {
            cx.activate(true);
        }
    });

    Ok(())
}

struct UrlRouterView {
    config_path: PathBuf,
    enabled: bool,
    default_browser: String,
    log_file: String,
    browsers: Vec<BrowserRow>,
    rules: Vec<RuleRow>,
    next_id: usize,
    dirty: bool,
    active_tab: ActiveTab,
    test_url_input: Entity<TextInput>,
    _test_sub: Subscription,
    status_message: Option<(String, bool)>,
    is_registered: bool,
    allow_close: bool,
    _tray_icon: Option<TrayIcon>,
    tray_toggle_item: Option<CheckMenuItem>,
}

impl UrlRouterView {
    fn new(
        config_path: PathBuf,
        config: AppConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let test_url_input = cx.new(|cx| {
            TextInput::new("https://example.com", "https://github.com/user/repo", cx)
        });
        let test_sub = cx.subscribe(&test_url_input, |_, _, event: &TextInputEvent, cx| {
            if matches!(event, TextInputEvent::Change) {
                cx.notify();
            }
        });

        let (tray_tx, tray_rx) = mpsc::channel::<TrayAction>();
        let (tray_icon, tray_toggle_item) = init_tray(config.enabled, tray_tx);

        let mut view = Self {
            config_path,
            enabled: config.enabled,
            default_browser: config.default_browser.clone(),
            log_file: config.log_file.clone(),
            browsers: Vec::new(),
            rules: Vec::new(),
            next_id: 1,
            dirty: false,
            active_tab: ActiveTab::Rules,
            test_url_input,
            _test_sub: test_sub,
            status_message: None,
            is_registered: registry::is_registered(),
            allow_close: false,
            _tray_icon: tray_icon,
            tray_toggle_item,
        };

        view.populate_from_config(&config, cx);

        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            let should_close = weak
                .upgrade()
                .map(|e| e.read(cx).allow_close)
                .unwrap_or(true);
            if !should_close {
                hide_app_window();
            }
            should_close
        });

        view.start_tray_poller(tray_rx, window, cx);
        view
    }

    fn alloc_id(&mut self) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn make_browser_row(
        &mut self,
        name: String,
        path: String,
        args_text: String,
        cx: &mut Context<Self>,
    ) -> BrowserRow {
        let id = self.alloc_id();
        let name_input = cx.new(|cx| TextInput::new("chrome", name, cx));
        let path_input = cx.new(|cx| TextInput::new(r"C:\Program Files\...\browser.exe", path, cx));
        let args_input = cx.new(|cx| TextInput::new("{url}", args_text, cx));

        let s1 = cx.subscribe(&name_input, |this, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Change) {
                this.dirty = true;
                cx.notify();
            }
        });
        let s2 = cx.subscribe(&path_input, |this, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Change) {
                this.dirty = true;
                cx.notify();
            }
        });
        let s3 = cx.subscribe(&args_input, |this, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Change) {
                this.dirty = true;
                cx.notify();
            }
        });

        BrowserRow {
            id,
            name_input,
            path_input,
            args_input,
            _subs: vec![s1, s2, s3],
        }
    }

    fn make_rule_row(
        &mut self,
        pattern: String,
        browser: String,
        cx: &mut Context<Self>,
    ) -> RuleRow {
        let id = self.alloc_id();
        let pattern_input = cx.new(|cx| TextInput::new(".example.com", pattern, cx));
        let sub = cx.subscribe(&pattern_input, |this, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Change) {
                this.dirty = true;
                cx.notify();
            }
        });

        RuleRow {
            id,
            pattern_input,
            browser,
            _subs: vec![sub],
        }
    }

    fn populate_from_config(&mut self, config: &AppConfig, cx: &mut Context<Self>) {
        self.enabled = config.enabled;
        self.default_browser = config.default_browser.clone();
        self.log_file = config.log_file.clone();

        self.browsers.clear();
        for (name, bcfg) in &config.browsers {
            let args_text = if bcfg.args.is_empty() {
                "{url}".to_string()
            } else {
                join_args_string(&bcfg.args)
            };
            let row = self.make_browser_row(name.clone(), bcfg.path.clone(), args_text, cx);
            self.browsers.push(row);
        }

        self.rules.clear();
        for rule in &config.rules {
            let row = self.make_rule_row(rule.pattern.clone(), rule.browser.clone(), cx);
            self.rules.push(row);
        }
    }

    fn start_tray_poller(
        &self,
        tray_rx: Receiver<TrayAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;

                while let Ok(action) = tray_rx.try_recv() {
                    let res = this.update_in(cx, |view, window, cx| match action {
                        TrayAction::ShowWindow => {
                            show_app_window();
                            window.activate_window();
                            cx.activate(true);
                            cx.notify();
                        }
                        TrayAction::ToggleEnabled => {
                            view.set_enabled(!view.enabled, cx);
                        }
                        TrayAction::Quit => {
                            view.allow_close = true;
                            cx.quit();
                        }
                    });
                    if res.is_err() {
                        return;
                    }
                }
            }
        })
        .detach();
    }

    fn browser_names(&self, cx: &App) -> Vec<String> {
        self.browsers
            .iter()
            .map(|b| b.name_input.read(cx).value().trim().to_string())
            .filter(|n| !n.is_empty())
            .collect()
    }

    fn build_config(&self, cx: &App) -> Result<AppConfig, String> {
        let mut browsers_map = BTreeMap::new();
        for row in &self.browsers {
            let name = row.name_input.read(cx).value().trim().to_string();
            if name.is_empty() {
                return Err("У одного из браузеров не указано имя.".to_string());
            }
            if browsers_map.contains_key(&name) {
                return Err(format!("Дублирующееся имя браузера: '{}'.", name));
            }
            let path = row.path_input.read(cx).value().trim().to_string();
            let args_text = row.args_input.read(cx).value().to_string();
            browsers_map.insert(
                name,
                BrowserConfig {
                    path,
                    args: split_args_string(&args_text),
                },
            );
        }

        if browsers_map.is_empty() {
            return Err("Добавьте хотя бы один браузер.".to_string());
        }

        let default_browser = if browsers_map.contains_key(&self.default_browser) {
            self.default_browser.clone()
        } else {
            browsers_map.keys().next().cloned().unwrap_or_default()
        };

        let rules = self
            .rules
            .iter()
            .map(|r| RuleConfig {
                pattern: r.pattern_input.read(cx).value().trim().to_string(),
                browser: r.browser.clone(),
            })
            .collect();

        Ok(AppConfig {
            enabled: self.enabled,
            default_browser,
            log_file: self.log_file.trim().to_string(),
            browsers: browsers_map,
            rules,
        })
    }

    fn save_current(&mut self, cx: &mut Context<Self>) {
        match self.build_config(cx) {
            Ok(cfg) => {
                self.default_browser = cfg.default_browser.clone();
                match save_config(&self.config_path, &cfg) {
                    Ok(()) => {
                        self.dirty = false;
                        self.status_message = Some(("Настройки сохранены".to_string(), false));
                    }
                    Err(e) => self.status_message = Some((e, true)),
                }
            }
            Err(e) => self.status_message = Some((e, true)),
        }
        cx.notify();
    }

    fn reload_from_disk(&mut self, cx: &mut Context<Self>) {
        match load_config(&self.config_path) {
            Ok(cfg) => {
                self.populate_from_config(&cfg, cx);
                self.dirty = false;
                self.update_tray_state();
                self.status_message = Some(("Изменения отменены".to_string(), false));
            }
            Err(e) => self.status_message = Some((e, true)),
        }
        cx.notify();
    }

    fn set_enabled(&mut self, new_val: bool, cx: &mut Context<Self>) {
        self.enabled = new_val;
        self.update_tray_state();

        let mut opened_settings = false;
        if self.enabled {
            if !self.is_registered && registry::register_browser().is_ok() {
                self.is_registered = true;
            }
            if !registry::is_default_browser() {
                registry::open_default_apps_settings();
                opened_settings = true;
            }
        }

        if let Ok(cfg) = self.build_config(cx) {
            match save_config(&self.config_path, &cfg) {
                Ok(()) => {
                    let msg = if self.enabled && opened_settings {
                        "Открыта страница URL Router — нажмите «По умолчанию»"
                    } else if self.enabled {
                        "Маршрутизация включена"
                    } else {
                        "Маршрутизация выключена (все ссылки -> браузер по умолчанию)"
                    };
                    self.status_message = Some((msg.to_string(), false));
                }
                Err(e) => self.status_message = Some((e, true)),
            }
        } else {
            self.dirty = true;
        }
        cx.notify();
    }

    fn update_tray_state(&self) {
        if let Some(ref item) = self.tray_toggle_item {
            item.set_checked(self.enabled);
        }
        if let Some(ref tray) = self._tray_icon {
            let (rgba, w, h) = generate_rgba_icon(self.enabled);
            if let Ok(icon) = Icon::from_rgba(rgba, w, h) {
                let _ = tray.set_icon(Some(icon));
            }
            let tooltip = if self.enabled {
                "URL Router — Включено"
            } else {
                "URL Router — Выключено"
            };
            let _ = tray.set_tooltip(Some(tooltip));
        }
    }

    fn cycle_browser(current: &str, names: &[String]) -> String {
        if names.is_empty() {
            return String::new();
        }
        if let Some(pos) = names.iter().position(|n| n.eq_ignore_ascii_case(current)) {
            names[(pos + 1) % names.len()].clone()
        } else {
            names[0].clone()
        }
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let default_label = if self.default_browser.is_empty() {
            "(не выбран)".to_string()
        } else {
            self.default_browser.clone()
        };

        let (toggle_bg, toggle_text) = if self.enabled {
            (SUCCESS, "● Включено")
        } else {
            (BTN_SECONDARY, "○ Выключено")
        };

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .px(px(16.0))
            .py(px(12.0))
            .bg(rgb(BG_HEADER))
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .id("toggle-enabled")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(6.0))
                                    .bg(rgb(toggle_bg))
                                    .text_color(rgb(0xffffff))
                                    .text_size(px(13.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.set_enabled(!this.enabled, cx);
                                    }))
                                    .child(toggle_text),
                            )
                            .child(div().h(px(18.0)).w(px(1.0)).bg(rgb(BORDER)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(rgb(TEXT_MUTED))
                                            .child("По умолчанию:"),
                                    )
                                    .child(
                                        btn(
                                            "default-browser-cycle",
                                            default_label,
                                            BtnStyle::Secondary,
                                            false,
                                        )
                                        .on_click(cx.listener(
                                            |this, _, _window, cx| {
                                                let names = this.browser_names(cx);
                                                this.default_browser = Self::cycle_browser(
                                                    &this.default_browser,
                                                    &names,
                                                );
                                                this.dirty = true;
                                                cx.notify();
                                            },
                                        )),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(if self.is_registered {
                                btn("unregister-btn", "Удалить из Windows", BtnStyle::Ghost, false)
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        match registry::unregister_browser() {
                                            Ok(()) => {
                                                this.is_registered = false;
                                                this.status_message = Some((
                                                    "Регистрация удалена из Windows (HKCU)"
                                                        .to_string(),
                                                    false,
                                                ));
                                            }
                                            Err(e) => this.status_message = Some((e, true)),
                                        }
                                        cx.notify();
                                    }))
                            } else {
                                btn("register-btn", "Зарегистрировать", BtnStyle::Secondary, false)
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        match registry::register_browser() {
                                            Ok(()) => {
                                                this.is_registered = true;
                                                this.status_message = Some((
                                                    "Зарегистрировано! Выберите URL Router в «Приложения по умолчанию»."
                                                        .to_string(),
                                                    false,
                                                ));
                                            }
                                            Err(e) => this.status_message = Some((e, true)),
                                        }
                                        cx.notify();
                                    }))
                            })
                            .child(
                                btn(
                                    "win-settings-btn",
                                    "Приложения Windows",
                                    BtnStyle::Ghost,
                                    false,
                                )
                                .on_click(|_, _, _| {
                                    registry::open_default_apps_settings();
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        btn(
                            "tab-rules",
                            format!("Правила ({})", self.rules.len()),
                            if self.active_tab == ActiveTab::Rules {
                                BtnStyle::Primary
                            } else {
                                BtnStyle::Secondary
                            },
                            false,
                        )
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.active_tab = ActiveTab::Rules;
                            cx.notify();
                        })),
                    )
                    .child(
                        btn(
                            "tab-browsers",
                            format!("Браузеры ({})", self.browsers.len()),
                            if self.active_tab == ActiveTab::Browsers {
                                BtnStyle::Primary
                            } else {
                                BtnStyle::Secondary
                            },
                            false,
                        )
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.active_tab = ActiveTab::Browsers;
                            cx.notify();
                        })),
                    ),
            )
    }

    fn render_rules_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rules_len = self.rules.len();
        let test_url_val = self.test_url_input.read(cx).value().to_string();
        let test_result = match self.build_config(cx) {
            Ok(cfg) => match resolve_route(&cfg, test_url_val.trim()) {
                Ok(dec) => Ok(format!(
                    "→ {}  [правило: {}]",
                    dec.browser_display(),
                    dec.rule_display()
                )),
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(10.0))
            .p(px(16.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        btn("add-rule-btn", "+ Добавить правило", BtnStyle::Primary, false)
                            .on_click(cx.listener(|this, _, _window, cx| {
                                let default_b = if !this.default_browser.is_empty() {
                                    this.default_browser.clone()
                                } else {
                                    this.browser_names(cx)
                                        .into_iter()
                                        .next()
                                        .unwrap_or_default()
                                };
                                let row = this.make_rule_row(String::new(), default_b, cx);
                                this.rules.push(row);
                                this.dirty = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(TEXT_MUTED))
                            .child("Форматы: example.com | .example.com | *.example.com | site.com/path/* | re:regex"),
                    ),
            )
            .child(
                div()
                    .id("rules-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .when(self.rules.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(rgb(TEXT_MUTED))
                                        .py(px(16.0))
                                        .child("Список правил пуст. Все ссылки будут открываться в браузере по умолчанию."),
                                )
                            })
                            .children(self.rules.iter().enumerate().map(|(idx, rule)| {
                                let row_id = rule.id;
                                let browser_label = if rule.browser.is_empty() {
                                    "(выбрать)".to_string()
                                } else {
                                    rule.browser.clone()
                                };

                                div()
                                    .id(("rule-row", row_id))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .p(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(rgb(BG_CARD))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        div()
                                            .w(px(24.0))
                                            .text_size(px(13.0))
                                            .text_color(rgb(TEXT_MUTED))
                                            .child(format!("{}.", idx + 1)),
                                    )
                                    .child(div().flex_1().child(rule.pattern_input.clone()))
                                    .child(
                                        btn(
                                            ("rule-browser", row_id),
                                            browser_label,
                                            BtnStyle::Secondary,
                                            false,
                                        )
                                        .min_w(px(110.0))
                                        .on_click(cx.listener(
                                            move |this, _, _window, cx| {
                                                let names = this.browser_names(cx);
                                                if let Some(r) = this.rules.get_mut(idx) {
                                                    r.browser =
                                                        Self::cycle_browser(&r.browser, &names);
                                                    this.dirty = true;
                                                    cx.notify();
                                                }
                                            },
                                        )),
                                    )
                                    .child(
                                        btn(("rule-up", row_id), "↑", BtnStyle::Secondary, idx == 0)
                                            .on_click(cx.listener(
                                                move |this, _, _window, cx| {
                                                    if idx > 0 && idx < this.rules.len() {
                                                        this.rules.swap(idx, idx - 1);
                                                        this.dirty = true;
                                                        cx.notify();
                                                    }
                                                },
                                            )),
                                    )
                                    .child(
                                        btn(
                                            ("rule-down", row_id),
                                            "↓",
                                            BtnStyle::Secondary,
                                            idx + 1 >= rules_len,
                                        )
                                        .on_click(cx.listener(
                                            move |this, _, _window, cx| {
                                                if idx + 1 < this.rules.len() {
                                                    this.rules.swap(idx, idx + 1);
                                                    this.dirty = true;
                                                    cx.notify();
                                                }
                                            },
                                        )),
                                    )
                                    .child(
                                        btn(("rule-del", row_id), "Удалить", BtnStyle::Danger, false)
                                            .on_click(cx.listener(
                                                move |this, _, _window, cx| {
                                                    if idx < this.rules.len() {
                                                        this.rules.remove(idx);
                                                        this.dirty = true;
                                                        cx.notify();
                                                    }
                                                },
                                            )),
                                    )
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(rgb(TEXT_MUTED))
                            .child("Проверка URL:"),
                    )
                    .child(div().w(px(280.0)).child(self.test_url_input.clone()))
                    .child(match test_result {
                        Ok(msg) => div()
                            .text_size(px(13.0))
                            .text_color(rgb(SUCCESS_TEXT))
                            .child(SharedString::from(msg)),
                        Err(err) => div()
                            .text_size(px(13.0))
                            .text_color(rgb(DANGER_HOVER))
                            .child(SharedString::from(err)),
                    }),
            )
    }

    fn render_browsers_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(10.0))
            .p(px(16.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                btn("add-browser-btn", "Добавить", BtnStyle::Primary, false)
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        let existing = this.browser_names(cx);
                                        let mut n = this.browsers.len() + 1;
                                        let mut candidate = format!("browser-{}", n);
                                        while existing
                                            .iter()
                                            .any(|e| e.eq_ignore_ascii_case(&candidate))
                                        {
                                            n += 1;
                                            candidate = format!("browser-{}", n);
                                        }
                                        let row = this.make_browser_row(
                                            candidate,
                                            String::new(),
                                            "{url}".to_string(),
                                            cx,
                                        );
                                        this.browsers.push(row);
                                        this.dirty = true;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                btn(
                                    "discover-browsers-btn",
                                    "Найти браузеры",
                                    BtnStyle::Secondary,
                                    false,
                                )
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    let found = discover_browsers();
                                    let mut existing_paths: Vec<String> = this
                                        .browsers
                                        .iter()
                                        .map(|b| {
                                            b.path_input
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_ascii_lowercase()
                                        })
                                        .collect();
                                    let mut existing_names = this.browser_names(cx);
                                    let mut added = 0usize;

                                    for (name, cfg) in found {
                                        let norm_path = cfg.path.to_ascii_lowercase();
                                        if existing_paths.contains(&norm_path) {
                                            continue;
                                        }
                                        let mut key = name;
                                        if existing_names
                                            .iter()
                                            .any(|e| e.eq_ignore_ascii_case(&key))
                                        {
                                            let mut n = 2;
                                            while existing_names.iter().any(|e| {
                                                e.eq_ignore_ascii_case(&format!("{}-{}", key, n))
                                            }) {
                                                n += 1;
                                            }
                                            key = format!("{}-{}", key, n);
                                        }
                                        let args_text = join_args_string(&cfg.args);
                                        let row = this.make_browser_row(
                                            key.clone(),
                                            cfg.path,
                                            args_text,
                                            cx,
                                        );
                                        this.browsers.push(row);
                                        existing_paths.push(norm_path);
                                        existing_names.push(key);
                                        added += 1;
                                    }

                                    if added > 0 {
                                        this.dirty = true;
                                        this.status_message = Some((
                                            format!("Найдено новых браузеров: {}", added),
                                            false,
                                        ));
                                    } else {
                                        this.status_message = Some((
                                            "Новых браузеров не найдено".to_string(),
                                            false,
                                        ));
                                    }
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(TEXT_MUTED))
                            .child("Аргументы поддерживают {url}, например: --profile-directory=\"Profile 1\" {url}"),
                    ),
            )
            .child(
                div()
                    .id("browsers-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .children(self.browsers.iter().enumerate().map(|(idx, row)| {
                                let row_id = row.id;
                                let path_entity = row.path_input.clone();

                                div()
                                    .id(("browser-card", row_id))
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .p(px(12.0))
                                    .rounded(px(6.0))
                                    .bg(rgb(BG_CARD))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .w(px(46.0))
                                                    .text_size(px(13.0))
                                                    .text_color(rgb(TEXT_MUTED))
                                                    .child("Имя:"),
                                            )
                                            .child(div().w(px(150.0)).child(row.name_input.clone()))
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .text_color(rgb(TEXT_MUTED))
                                                    .child("Аргументы:"),
                                            )
                                            .child(div().flex_1().child(row.args_input.clone()))
                                            .child(
                                                btn(
                                                    ("browser-del", row_id),
                                                    "Удалить",
                                                    BtnStyle::Danger,
                                                    false,
                                                )
                                                .on_click(cx.listener(
                                                    move |this, _, _window, cx| {
                                                        if idx < this.browsers.len() {
                                                            let removed = this.browsers[idx]
                                                                .name_input
                                                                .read(cx)
                                                                .value()
                                                                .to_string();
                                                            this.browsers.remove(idx);
                                                            if this
                                                                .default_browser
                                                                .eq_ignore_ascii_case(&removed)
                                                            {
                                                                this.default_browser = this
                                                                    .browser_names(cx)
                                                                    .into_iter()
                                                                    .next()
                                                                    .unwrap_or_default();
                                                            }
                                                            this.dirty = true;
                                                            cx.notify();
                                                        }
                                                    },
                                                )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .w(px(46.0))
                                                    .text_size(px(13.0))
                                                    .text_color(rgb(TEXT_MUTED))
                                                    .child("Путь:"),
                                            )
                                            .child(div().flex_1().child(row.path_input.clone()))
                                            .child(
                                                btn(
                                                    ("browser-path", row_id),
                                                    "Путь",
                                                    BtnStyle::Secondary,
                                                    false,
                                                )
                                                .on_click(cx.listener(
                                                    move |_this, _, window, cx| {
                                                        let rx = cx.prompt_for_paths(
                                                            PathPromptOptions {
                                                                files: true,
                                                                directories: false,
                                                                multiple: false,
                                                                prompt: Some(
                                                                    "Выберите исполняемый файл браузера"
                                                                        .into(),
                                                                ),
                                                            },
                                                        );
                                                        let path_entity = path_entity.clone();
                                                        cx.spawn_in(
                                                            window,
                                                            async move |this, cx| {
                                                                if let Ok(Ok(Some(paths))) =
                                                                    rx.await
                                                                {
                                                                    if let Some(picked) =
                                                                        paths.into_iter().next()
                                                                    {
                                                                        let picked_str = picked
                                                                            .to_string_lossy()
                                                                            .to_string();
                                                                        let _ = this.update_in(
                                                                            cx,
                                                                            |view, window, cx| {
                                                                                path_entity.update(
                                                                                    cx,
                                                                                    |state, cx| {
                                                                                        state.set_value(
                                                                                            picked_str,
                                                                                            window,
                                                                                            cx,
                                                                                        );
                                                                                    },
                                                                                );
                                                                                view.dirty = true;
                                                                                cx.notify();
                                                                            },
                                                                        );
                                                                    }
                                                                }
                                                            },
                                                        )
                                                        .detach();
                                                    },
                                                )),
                                            ),
                                    )
                            })),
                    ),
            )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let save_label = if self.dirty {
            "Сохранить *"
        } else {
            "Сохранить"
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(16.0))
            .py(px(12.0))
            .bg(rgb(BG_HEADER))
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        btn(
                            "save-btn",
                            save_label,
                            if self.dirty {
                                BtnStyle::Primary
                            } else {
                                BtnStyle::Secondary
                            },
                            false,
                        )
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.save_current(cx);
                        })),
                    )
                    .child(
                        btn("cancel-btn", "Отменить", BtnStyle::Ghost, !self.dirty).on_click(
                            cx.listener(|this, _, _window, cx| {
                                if this.dirty {
                                    this.reload_from_disk(cx);
                                }
                            }),
                        ),
                    )
                    .when_some(self.status_message.clone(), |row, (msg, is_err)| {
                        row.child(
                            div()
                                .text_size(px(13.0))
                                .text_color(rgb(if is_err {
                                    DANGER_HOVER
                                } else {
                                    SUCCESS_TEXT
                                }))
                                .child(SharedString::from(msg)),
                        )
                    }),
            )
            .child(
                btn("minimize-tray-btn", "Свернуть в трей", BtnStyle::Ghost, false).on_click(
                    |_, _, _| {
                        hide_app_window();
                    },
                ),
            )
    }
}

impl Render for UrlRouterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG_MAIN))
            .text_color(rgb(TEXT_PRIMARY))
            .child(self.render_header(cx))
            .child(match self.active_tab {
                ActiveTab::Rules => self.render_rules_tab(cx).into_any_element(),
                ActiveTab::Browsers => self.render_browsers_tab(cx).into_any_element(),
            })
            .child(self.render_footer(cx))
    }
}

fn init_tray(
    enabled: bool,
    tx: Sender<TrayAction>,
) -> (Option<TrayIcon>, Option<CheckMenuItem>) {
    let menu = Menu::new();
    let open_item = MenuItem::new("Открыть настройки", true, None);
    let toggle_item = CheckMenuItem::new("Включено", true, enabled, None);
    let quit_item = MenuItem::new("Выход", true, None);

    let open_id: MenuId = open_item.id().clone();
    let toggle_id: MenuId = toggle_item.id().clone();
    let quit_id: MenuId = quit_item.id().clone();

    let _ = menu.append(&open_item);
    let _ = menu.append(&toggle_item);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&quit_item);

    let (rgba, w, h) = generate_rgba_icon(enabled);
    let icon = match Icon::from_rgba(rgba, w, h) {
        Ok(i) => i,
        Err(_) => return (None, None),
    };

    let tooltip = if enabled {
        "URL Router — Включено"
    } else {
        "URL Router — Выключено"
    };

    let tray = match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(tooltip)
        .with_icon(icon)
        .build()
    {
        Ok(t) => t,
        Err(_) => return (None, None),
    };

    let tx_menu = tx.clone();
    std::thread::spawn(move || {
        let rx = MenuEvent::receiver();
        while let Ok(event) = rx.recv() {
            if event.id == open_id {
                let _ = tx_menu.send(TrayAction::ShowWindow);
            } else if event.id == toggle_id {
                let _ = tx_menu.send(TrayAction::ToggleEnabled);
            } else if event.id == quit_id {
                let _ = tx_menu.send(TrayAction::Quit);
            }
        }
    });

    std::thread::spawn(move || {
        let rx = TrayIconEvent::receiver();
        while let Ok(event) = rx.recv() {
            let should_open = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );
            if should_open {
                let _ = tx.send(TrayAction::ShowWindow);
            }
        }
    });

    (Some(tray), Some(toggle_item))
}

#[cfg(windows)]
fn hide_app_window() {
    use std::ptr;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, ShowWindow, SW_HIDE};

    let title: Vec<u16> = format!("{}\0", WINDOW_TITLE).encode_utf16().collect();
    unsafe {
        let hwnd = FindWindowW(ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

#[cfg(not(windows))]
fn hide_app_window() {}

#[cfg(windows)]
fn show_app_window() {
    use std::ptr;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let title: Vec<u16> = format!("{}\0", WINDOW_TITLE).encode_utf16().collect();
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
fn show_app_window() {}
