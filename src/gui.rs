use crate::config::{
    join_args_string, load_config, save_config, split_args_string, AppConfig, BrowserConfig,
    RuleConfig,
};
use crate::icon::generate_rgba_icon;
use crate::registry;
use crate::router::resolve_route;
use gpui::{
    div, prelude::*, px, size, App, AppContext, Bounds, Context, Entity, InteractiveElement,
    IntoElement, ParentElement, PathPromptOptions, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, WindowBounds, WindowOptions,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::switch::Switch;
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Root, Sizable as _};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const WINDOW_TITLE: &str = "URL Router";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Rules,
    Browsers,
}

struct BrowserRow {
    id: usize,
    name_input: Entity<InputState>,
    path_input: Entity<InputState>,
    args_input: Entity<InputState>,
    _subs: Vec<Subscription>,
}

struct RuleRow {
    id: usize,
    pattern_input: Entity<InputState>,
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
        gpui_component::init(cx);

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
            let view = cx.new(|cx| UrlRouterView::new(cfg_path, initial_cfg, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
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
    test_url_input: Entity<InputState>,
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
            InputState::new(window, cx)
                .placeholder("https://example.com")
                .default_value("https://github.com/user/repo")
        });
        let test_sub = cx.subscribe(&test_url_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
            let _ = this;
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

        view.populate_from_config(&config, window, cx);

        // При закрытии окна крестиком сворачиваем его в трей вместо выхода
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

        // Фоновый опрос событий трея (каждые 60 мс — практически нулевая нагрузка)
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> BrowserRow {
        let id = self.alloc_id();
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("chrome")
                .default_value(name)
        });
        let path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(r"C:\Program Files\...\browser.exe")
                .default_value(path)
        });
        let args_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("{url}")
                .default_value(args_text)
        });

        let s1 = cx.subscribe(&name_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.dirty = true;
                cx.notify();
            }
        });
        let s2 = cx.subscribe(&path_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.dirty = true;
                cx.notify();
            }
        });
        let s3 = cx.subscribe(&args_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RuleRow {
        let id = self.alloc_id();
        let pattern_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(".example.com")
                .default_value(pattern)
        });
        let sub = cx.subscribe(&pattern_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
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

    fn populate_from_config(
        &mut self,
        config: &AppConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            let row = self.make_browser_row(name.clone(), bcfg.path.clone(), args_text, window, cx);
            self.browsers.push(row);
        }

        self.rules.clear();
        for rule in &config.rules {
            let row = self.make_rule_row(rule.pattern.clone(), rule.browser.clone(), window, cx);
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

    fn reload_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match load_config(&self.config_path) {
            Ok(cfg) => {
                self.populate_from_config(&cfg, window, cx);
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
        if let Ok(cfg) = self.build_config(cx) {
            match save_config(&self.config_path, &cfg) {
                Ok(()) => {
                    let msg = if self.enabled {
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
        let theme = cx.theme();
        let names = self.browser_names(cx);
        let default_label = if self.default_browser.is_empty() {
            "(не выбран)".to_string()
        } else {
            self.default_browser.clone()
        };

        let enabled_label = if self.enabled {
            "Включено"
        } else {
            "Выключено"
        };

        v_flex()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap_3()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_3()
                            .child(
                                Switch::new("toggle-enabled")
                                    .checked(self.enabled)
                                    .label(enabled_label)
                                    .on_click(cx.listener(|this, checked: &bool, _window, cx| {
                                        this.set_enabled(*checked, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .h(px(18.0))
                                    .w(px(1.0))
                                    .bg(theme.border),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(theme.muted_foreground)
                                            .child("По умолчанию:"),
                                    )
                                    .child(
                                        Button::new("default-browser-cycle")
                                            .small()
                                            .label(default_label)
                                            .on_click(cx.listener(move |this, _, _window, cx| {
                                                let names = this.browser_names(cx);
                                                this.default_browser = Self::cycle_browser(
                                                    &this.default_browser,
                                                    &names,
                                                );
                                                this.dirty = true;
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(if self.is_registered {
                                Button::new("unregister-btn")
                                    .small()
                                    .ghost()
                                    .label("Удалить из Windows")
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
                                Button::new("register-btn")
                                    .small()
                                    .secondary()
                                    .label("Зарегистрировать")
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
                                Button::new("win-settings-btn")
                                    .small()
                                    .ghost()
                                    .label("Приложения Windows")
                                    .on_click(|_, _, _| {
                                        registry::open_default_apps_settings();
                                    }),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child({
                        let btn = Button::new("tab-rules")
                            .small()
                            .label(format!("Правила ({})", self.rules.len()));
                        let btn = if self.active_tab == ActiveTab::Rules {
                            btn.primary()
                        } else {
                            btn.ghost()
                        };
                        btn.on_click(cx.listener(|this, _, _window, cx| {
                            this.active_tab = ActiveTab::Rules;
                            cx.notify();
                        }))
                    })
                    .child({
                        let btn = Button::new("tab-browsers")
                            .small()
                            .label(format!("Браузеры ({})", self.browsers.len()));
                        let btn = if self.active_tab == ActiveTab::Browsers {
                            btn.primary()
                        } else {
                            btn.ghost()
                        };
                        btn.on_click(cx.listener(|this, _, _window, cx| {
                            this.active_tab = ActiveTab::Browsers;
                            cx.notify();
                        }))
                    })
                    .when(!names.is_empty(), |row| row),
            )
    }

    fn render_rules_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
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

        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .p_4()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        Button::new("add-rule-btn")
                            .small()
                            .primary()
                            .label("+ Добавить правило")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let default_b = if !this.default_browser.is_empty() {
                                    this.default_browser.clone()
                                } else {
                                    this.browser_names(cx)
                                        .into_iter()
                                        .next()
                                        .unwrap_or_default()
                                };
                                let row = this.make_rule_row(String::new(), default_b, window, cx);
                                this.rules.push(row);
                                this.dirty = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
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
                        v_flex()
                            .gap_2()
                            .when(self.rules.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .py_4()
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

                                h_flex()
                                    .id(("rule-row", row_id))
                                    .items_center()
                                    .gap_2()
                                    .p_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(
                                        div()
                                            .w(px(26.0))
                                            .text_sm()
                                            .text_color(theme.muted_foreground)
                                            .child(format!("{}.", idx + 1)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .child(Input::new(&rule.pattern_input).small()),
                                    )
                                    .child(
                                        Button::new(("rule-browser", row_id))
                                            .small()
                                            .secondary()
                                            .min_w(px(120.0))
                                            .label(browser_label)
                                            .on_click(cx.listener(move |this, _, _window, cx| {
                                                let names = this.browser_names(cx);
                                                if let Some(r) = this.rules.get_mut(idx) {
                                                    r.browser =
                                                        Self::cycle_browser(&r.browser, &names);
                                                    this.dirty = true;
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                    .child(
                                        Button::new(("rule-up", row_id))
                                            .small()
                                            .ghost()
                                            .label("↑")
                                            .disabled(idx == 0)
                                            .on_click(cx.listener(move |this, _, _window, cx| {
                                                if idx > 0 && idx < this.rules.len() {
                                                    this.rules.swap(idx, idx - 1);
                                                    this.dirty = true;
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                    .child(
                                        Button::new(("rule-down", row_id))
                                            .small()
                                            .ghost()
                                            .label("↓")
                                            .disabled(idx + 1 >= rules_len)
                                            .on_click(cx.listener(move |this, _, _window, cx| {
                                                if idx + 1 < this.rules.len() {
                                                    this.rules.swap(idx, idx + 1);
                                                    this.dirty = true;
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                    .child(
                                        Button::new(("rule-del", row_id))
                                            .small()
                                            .danger()
                                            .label("Удалить")
                                            .on_click(cx.listener(move |this, _, _window, cx| {
                                                if idx < this.rules.len() {
                                                    this.rules.remove(idx);
                                                    this.dirty = true;
                                                    cx.notify();
                                                }
                                            })),
                                    )
                            })),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("Проверка URL:"),
                    )
                    .child(
                        div()
                            .w(px(280.0))
                            .child(Input::new(&self.test_url_input).small()),
                    )
                    .child(match test_result {
                        Ok(msg) => div()
                            .text_sm()
                            .text_color(theme.success)
                            .child(SharedString::from(msg)),
                        Err(err) => div()
                            .text_sm()
                            .text_color(theme.danger)
                            .child(SharedString::from(err)),
                    }),
            )
    }

    fn render_browsers_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();

        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .p_4()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        Button::new("add-browser-btn")
                            .small()
                            .primary()
                            .label("Добавить")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let existing = this.browser_names(cx);
                                let mut n = this.browsers.len() + 1;
                                let mut candidate = format!("browser-{}", n);
                                while existing.iter().any(|e| e.eq_ignore_ascii_case(&candidate)) {
                                    n += 1;
                                    candidate = format!("browser-{}", n);
                                }
                                let row = this.make_browser_row(
                                    candidate,
                                    String::new(),
                                    "{url}".to_string(),
                                    window,
                                    cx,
                                );
                                this.browsers.push(row);
                                this.dirty = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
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
                        v_flex()
                            .gap_3()
                            .children(self.browsers.iter().enumerate().map(|(idx, row)| {
                                let row_id = row.id;
                                let path_entity = row.path_input.clone();

                                v_flex()
                                    .id(("browser-card", row_id))
                                    .gap_2()
                                    .p_3()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .w(px(44.0))
                                                    .text_sm()
                                                    .text_color(theme.muted_foreground)
                                                    .child("Имя:"),
                                            )
                                            .child(
                                                div()
                                                    .w(px(150.0))
                                                    .child(Input::new(&row.name_input).small()),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(theme.muted_foreground)
                                                    .child("Аргументы:"),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .child(Input::new(&row.args_input).small()),
                                            )
                                            .child(
                                                Button::new(("browser-del", row_id))
                                                    .small()
                                                    .danger()
                                                    .label("Удалить")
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
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .w(px(44.0))
                                                    .text_sm()
                                                    .text_color(theme.muted_foreground)
                                                    .child("Путь:"),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .child(Input::new(&row.path_input).small()),
                                            )
                                            .child(
                                                Button::new(("browser-path", row_id))
                                                    .small()
                                                    .secondary()
                                                    .label("Путь")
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
        let theme = cx.theme();
        let save_label = if self.dirty {
            "Сохранить *"
        } else {
            "Сохранить"
        };

        h_flex()
            .justify_between()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child({
                        let btn = Button::new("save-btn").small().label(save_label);
                        let btn = if self.dirty {
                            btn.primary()
                        } else {
                            btn.secondary()
                        };
                        btn.on_click(cx.listener(|this, _, _window, cx| {
                            this.save_current(cx);
                        }))
                    })
                    .child(
                        Button::new("cancel-btn")
                            .small()
                            .ghost()
                            .label("Отменить")
                            .disabled(!self.dirty)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload_from_disk(window, cx);
                            })),
                    )
                    .when_some(self.status_message.clone(), |row, (msg, is_err)| {
                        row.child(
                            div()
                                .text_sm()
                                .text_color(if is_err { theme.danger } else { theme.success })
                                .child(SharedString::from(msg)),
                        )
                    }),
            )
            .child(
                Button::new("minimize-tray-btn")
                    .small()
                    .ghost()
                    .label("Свернуть в трей")
                    .on_click(|_, _, _| {
                        hide_app_window();
                    }),
            )
    }
}

impl Render for UrlRouterView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();

        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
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
