mod catalog;
mod input;
mod ipc;
mod portal;
mod setup;
mod theme;
mod ui;
mod update;
mod update_ui;

use anyhow::{Context as _, Result, bail};
use catalog::Application;
use gpui::{
    AccessibleAction, AnyElement, App, Bounds, Context, Entity, Focusable, Global, KeyBinding,
    Pixels, Render, Role, ScrollStrategy, Subscription, UniformListScrollHandle, Window,
    WindowBounds, WindowDecorations, WindowHandle, WindowOptions, actions, div, img, point,
    prelude::*, size, uniform_list,
};
use input::TextInput;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use theme::{Theme, font, radius, space, text};

actions!(
    launcher,
    [Next, Previous, Launch, Dismiss, ToggleUpdate, Quit]
);

struct Runtime {
    restart: std::sync::mpsc::Sender<PathBuf>,
    view: Entity<Launcher>,
    window: Option<WindowHandle<Launcher>>,
    events: async_channel::Sender<portal::Event>,
    setup: Option<setup::State>,
}
impl Global for Runtime {}

struct Launcher {
    input: Entity<TextInput>,
    apps: Vec<Application>,
    icons: Vec<Option<PathBuf>>,
    results: Vec<usize>,
    query: String,
    selected: usize,
    scroll: UniformListScrollHandle,
    error: Option<String>,
    updates: update_ui::Updates,
    render_count: u64,
    /// One-time message about desktop setup, such as the shortcut to use.
    notice: Option<ui::Toast>,
    _input_subscription: Subscription,
    window_subscriptions: Vec<Subscription>,
}

impl Launcher {
    fn new(apps: Vec<Application>, icons: Vec<Option<PathBuf>>, cx: &mut Context<Self>) -> Self {
        let input = cx.new(TextInput::new);
        let subscription = cx.observe(&input, |this, input, cx| {
            let query = input.read(cx).text().to_owned();
            if this.query != query {
                this.update_results(query, cx);
            }
        });
        Self {
            input,
            results: (0..apps.len()).collect(),
            apps,
            icons,
            query: String::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            error: None,
            updates: Default::default(),
            render_count: 0,
            notice: None,
            _input_subscription: subscription,
            window_subscriptions: Vec::new(),
        }
    }

    fn update_results(&mut self, query: String, cx: &mut Context<Self>) {
        self.updates.open = false;
        self.query = query;
        self.results = catalog::search(&self.apps, &self.query);
        self.selected = 0;
        self.error = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn refresh(&mut self, snapshot: catalog::Snapshot, cx: &mut Context<Self>) {
        let selected = self.results.get(self.selected).map(|&i| &self.apps[i].id);
        let results = catalog::search(&snapshot.apps, &self.query);
        let position =
            selected.and_then(|id| results.iter().position(|&i| snapshot.apps[i].id == *id));
        self.apps = snapshot.apps;
        self.icons = snapshot.icons;
        self.results = results;
        self.selected = position.unwrap_or(0);
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Top);
        cx.notify();
    }

    fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.set_window_title("klauncher");
        // Every show starts from an empty search, whichever way the last window closed.
        self.input
            .update(cx, |input, cx| input.set_text("", window, cx));
        self.update_results(String::new(), cx);
        window.focus(&self.input.focus_handle(cx), cx);
        Theme::apply(window.appearance(), cx);
        self.window_subscriptions = vec![
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    window.focus(&this.input.focus_handle(cx), cx);
                } else {
                    hide_after_focus_loss(window, cx);
                }
            }),
            // Follow the desktop's light or dark style while the window is open.
            cx.observe_window_appearance(window, |this, window, cx| {
                if Theme::apply(window.appearance(), cx) {
                    this.input.update(cx, |_, cx| cx.notify());
                    cx.notify();
                }
            }),
        ];
        window.on_window_should_close(cx, |_, cx| {
            cx.update_global::<Runtime, _>(|runtime, _| runtime.window = None);
            true
        });
    }

    fn next(&mut self, _: &Next, _: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            cx.propagate();
            return;
        }
        self.updates.open = false;
        self.selected = (self.selected + 1).min(self.results.len().saturating_sub(1));
        // Keep one row below the selection visible so the selection stays clear
        // of the floating action button.
        self.scroll
            .scroll_to_item(self.selected + 1, ScrollStrategy::Bottom);
        cx.notify();
    }

    fn previous(&mut self, _: &Previous, _: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            cx.propagate();
            return;
        }
        self.updates.open = false;
        self.selected = self.selected.saturating_sub(1);
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Top);
        cx.notify();
    }

    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            cx.propagate();
            return;
        }
        if self.updates.open {
            self.updates.open = false;
            cx.notify();
            return;
        }
        // Like Raycast, the first Escape clears the search and the next one hides.
        if !self.query.is_empty() {
            self.input
                .update(cx, |input, cx| input.set_text("", window, cx));
            self.update_results(String::new(), cx);
            return;
        }
        self.close(window, cx);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.updates.open = false;
        self.notice = None;
        window.remove_window();
        cx.update_global::<Runtime, _>(|runtime, _| runtime.window = None);
    }

    /// Hides the window at once and starts the application in the background.
    /// A failed launch reopens the window with the error.
    fn launch(&mut self, _: &Launch, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            cx.propagate();
            return;
        }
        if self.updates.open {
            self.install_update(cx);
            return;
        }
        let Some(index) = self.results.get(self.selected) else {
            return;
        };
        let app = self.apps[*index].clone();
        self.error = None;
        self.close(window, cx);
        let task = cx
            .background_executor()
            .spawn(async move { catalog::launch(&app) });
        cx.spawn(async move |view, cx| {
            let Err(error) = task.await else {
                return;
            };
            log::warn!("Launch failed: {error:#}");
            cx.update(|cx| {
                if show_window(cx).is_ok() {
                    let _ = view.update(cx, |this, cx| {
                        this.error = Some(error.to_string());
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// The bottom-left message. A launch failure takes priority over the
    /// first-run setup message.
    fn toast(&self) -> Option<ui::Toast> {
        self.error
            .clone()
            .map(ui::Toast::failure)
            .or_else(|| self.notice.clone())
    }

    /// Names the list as Raycast does: every application before a search,
    /// matches during one.
    fn section_label(&self) -> &'static str {
        if self.query.trim().is_empty() {
            "Applications"
        } else {
            "Results"
        }
    }

    fn row(&self, position: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = *Theme::global(cx);
        let index = self.results[position];
        let app = &self.apps[index];
        let selected = position == self.selected;
        let icon = if let Some(path) = &self.icons[index] {
            img(path.clone()).size(theme::size::ICON).into_any_element()
        } else {
            div()
                .size(theme::size::ICON)
                .rounded(radius::ICON_FALLBACK)
                .bg(theme.selection())
                .flex()
                .items_center()
                .justify_center()
                .text_size(text::CAPTION)
                .text_color(theme.text_secondary())
                .child(app.name.chars().next().unwrap_or('?').to_string())
                .into_any_element()
        };
        let weak = cx.weak_entity();
        div()
            .id(gpui::SharedString::from(app.id.clone()))
            .role(Role::ListBoxOption)
            .accessibility_id(format!("app-{}", app.id))
            .aria_label(app.name.clone())
            .aria_selected(selected)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = position;
                this.launch(&Launch, window, cx);
            }))
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.selected = position;
                    this.launch(&Launch, window, cx);
                });
            })
            .h(theme::size::ROW_HEIGHT)
            .w_full()
            .px(space::M)
            .rounded(radius::ROW)
            .flex()
            .items_center()
            .gap(space::L)
            .cursor_pointer()
            .when(selected, |row| row.bg(theme.selection()))
            .when(!selected, |row| row.hover(|style| style.bg(theme.hover())))
            .child(icon)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(text::BODY)
                    .truncate()
                    .child(app.name.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(text::BODY)
                    .text_color(theme.text_secondary())
                    .child("Application"),
            )
            .into_any_element()
    }
}

impl Render for Launcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_count += 1;
        let theme = *Theme::global(cx);
        div()
            .id("launcher")
            .key_context("Launcher")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(theme.surface)
            .text_color(theme.text())
            .font_family(font::FAMILY)
            .text_size(text::BODY)
            .border(theme::size::BORDER)
            .border_color(theme.border())
            .rounded(radius::WINDOW)
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::previous))
            .on_action(cx.listener(Self::launch))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(|this, _: &ToggleUpdate, _, cx| {
                if this.input.read(cx).is_composing() || this.updates.available.is_none() {
                    cx.propagate();
                } else {
                    this.updates.open = !this.updates.open;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .h(theme::size::HEADER_HEIGHT)
                    .flex_shrink_0()
                    .px(space::XL)
                    .flex()
                    .items_center()
                    .child(self.input.clone()),
            )
            .child(if self.results.is_empty() {
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(space::M)
                    .child(
                        div()
                            .id("empty-results")
                            .role(Role::Label)
                            .aria_value("No applications found")
                            .text_size(text::TITLE)
                            .child("No applications found"),
                    )
                    .child(
                        div()
                            .text_color(theme.text_secondary())
                            .child("Try a different name or keyword"),
                    )
                    .into_any_element()
            } else {
                // One empty trailing row lets the last result scroll above the
                // floating pills while the list still reaches the bottom edge.
                let list = uniform_list(
                    "applications",
                    self.results.len() + 1,
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|position| {
                                if position < this.results.len() {
                                    this.row(position, cx)
                                } else {
                                    div().h(theme::size::ROW_HEIGHT).into_any_element()
                                }
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .px(space::M)
                .flex_1();
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("section-label")
                            .role(Role::Label)
                            .aria_value(self.section_label())
                            .h(theme::size::SECTION_HEIGHT)
                            .flex_shrink_0()
                            .px(space::XL)
                            .flex()
                            .items_center()
                            .text_size(text::CAPTION)
                            .text_color(theme.text_secondary())
                            .child(self.section_label()),
                    )
                    .child(list)
                    .into_any_element()
            })
            .when_some(self.toast(), |root, toast| {
                root.child(
                    div()
                        .absolute()
                        .bottom(space::M)
                        .left(if self.updates.available.is_some() {
                            theme::size::PILL_HEIGHT + space::XL
                        } else {
                            space::M
                        })
                        .child(toast.render(&theme)),
                )
            })
            .when(!self.updates.open, |root| {
                root.child(div().absolute().bottom(space::M).right(space::M).child(
                    ui::pill(&theme).child(ui::action_button("Open Application", &["↵"], &theme)),
                ))
            })
            .when_some(self.updates.available.as_ref(), |root, update| {
                root.child(self.update_controls(update, theme, cx))
            })
    }
}

fn hide_window(cx: &mut App) {
    let window = cx.update_global::<Runtime, _>(|runtime, _| runtime.window.take());
    if let Some(window) = window {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
}

/// How long the window may stay inactive before it hides. On X11 a desktop key
/// grab, such as the Alt+Space shortcut itself, briefly takes focus. The delay
/// lets that shortcut toggle the window instead of hiding and reopening it.
const FOCUS_LOSS_GRACE: std::time::Duration = std::time::Duration::from_millis(150);

/// Hides the window, as Raycast does, when the user clicks or switches away.
fn hide_after_focus_loss(window: &mut Window, cx: &mut App) {
    let Some(handle) = window.window_handle().downcast::<Launcher>() else {
        return;
    };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(FOCUS_LOSS_GRACE).await;
        cx.update(|cx| {
            let still_inactive = handle
                .update(cx, |_, window, _| !window.is_window_active())
                .unwrap_or(false);
            if still_inactive && cx.global::<Runtime>().window == Some(handle) {
                hide_window(cx);
            }
        });
    })
    .detach();
}

fn unix_micros() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_micros())
}

/// Logs, at debug level, when the first frame of a new window was drawn and
/// when the compositor asked for the frame after it.
fn trace_first_frame(window: WindowHandle<Launcher>, started: Instant, cx: &mut App) {
    if !log::log_enabled!(log::Level::Debug) {
        return;
    }
    let _ = window.update(cx, |_, window, _| {
        window.on_next_frame(move |window, _| {
            let first_frame = started.elapsed();
            window.on_next_frame(move |_, _| {
                log::debug!(
                    "show timing: first frame {first_frame:?}, next frame {:?}, unix_us={}",
                    started.elapsed(),
                    unix_micros()
                );
            });
        });
    });
}

/// Places the window in the upper third of the primary display. X11 window
/// managers honor the position; Wayland compositors choose their own.
fn launcher_bounds(cx: &App) -> Bounds<Pixels> {
    let window = size(theme::size::WINDOW_WIDTH, theme::size::WINDOW_HEIGHT);
    let Some(display) = cx.primary_display() else {
        return Bounds::centered(None, window, cx);
    };
    let area = display.visible_bounds();
    let window = window.min(&area.size);
    let origin = point(
        area.origin.x + (area.size.width - window.width) / 2.,
        area.origin.y + (area.size.height - window.height) * theme::size::WINDOW_TOP_FRACTION,
    );
    Bounds::new(origin, window)
}

fn show_window(cx: &mut App) -> Result<()> {
    let started = Instant::now();
    if let Some(window) = cx.global::<Runtime>().window
        && window
            .update(cx, |view, window, cx| {
                window.activate_window();
                window.focus(&view.input.focus_handle(cx), cx);
            })
            .is_ok()
    {
        return Ok(());
    }
    let view = cx.global::<Runtime>().view.clone();
    let bounds = launcher_bounds(cx);
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some(setup::APP_ID.into()),
            is_resizable: false,
            ..Default::default()
        },
        |window, cx| {
            log::debug!("show timing: native window {:?}", started.elapsed());
            view.update(cx, |view, cx| view.attach(window, cx));
            view
        },
    )?;
    log::debug!("show timing: open_window {:?}", started.elapsed());
    trace_first_frame(window, started, cx);
    cx.update_global::<Runtime, _>(|runtime, _| runtime.window = Some(window));
    Ok(())
}

fn status(cx: &mut App) -> Value {
    let window = cx.global::<Runtime>().window;
    let (visible, active, focused) = window
        .and_then(|window| {
            window
                .update(cx, |view, window, cx| {
                    (
                        true,
                        window.is_window_active(),
                        view.input.focus_handle(cx).is_focused(window),
                    )
                })
                .ok()
        })
        .unwrap_or((false, false, false));
    let view = cx.global::<Runtime>().view.read(cx);
    json!({"pid":std::process::id(), "backend":cx.compositor_name(), "visible":visible,
        "active":active,"input_focused":focused,"query":view.query,
        "applications":view.apps.len(),"matches":view.results.len(),
        "selected":view.results.get(view.selected).map(|index| &view.apps[*index].id),
        "launch_error":view.error,"render_count":view.render_count,
        "setup":cx.global::<Runtime>().setup})
}

/// Runs first-run setup off the UI thread and starts the portal listener
/// when setup chose it. Results arrive as [`portal::Event`]s.
fn start_integration(cx: &mut App, first_run: bool) {
    let events = cx.global::<Runtime>().events.clone();
    cx.background_executor()
        .spawn(async move {
            if first_run && let Some(result) = setup::ensure() {
                let notice = match result {
                    Ok(state) => {
                        log::info!("Desktop setup: {}", state.summary());
                        state.toast()
                    }
                    Err(error) => ui::Toast::failure(format!("Shortcut setup failed: {error:#}")),
                };
                let _ = events.send(portal::Event::Notice(notice)).await;
            }
            let state = setup::load();
            if matches!(&state, Some(state) if state.shortcut == setup::Shortcut::Portal) {
                portal::listen(events.clone());
            }
            let _ = events.send(portal::Event::Setup(state)).await;
        })
        .detach();
}

fn handle_event(event: portal::Event, cx: &mut App) {
    match event {
        portal::Event::Toggle => {
            handle_command(ipc::Command::Toggle, cx);
        }
        portal::Event::Setup(state) => {
            cx.update_global::<Runtime, _>(|runtime, _| runtime.setup = state);
        }
        portal::Event::Notice(notice) => {
            let view = cx.global::<Runtime>().view.clone();
            view.update(cx, |view, cx| {
                view.notice = Some(notice);
                cx.notify();
            });
        }
    }
}

fn handle_command(command: ipc::Command, cx: &mut App) -> Value {
    log::debug!("command received, unix_us={}", unix_micros());
    match command {
        ipc::Command::Show {
            query,
            activation_token,
        } => {
            if activation_token.is_some() {
                log::debug!(
                    "External activation token forwarding is not available through this GPUI API"
                );
            }
            if let Err(error) = show_window(cx) {
                return json!({"error":error.to_string()});
            }
            if let (Some(query), Some(window)) = (query, cx.global::<Runtime>().window) {
                let _ = window.update(cx, |view, window, cx| {
                    view.input
                        .update(cx, |input, cx| input.set_text(&query, window, cx));
                    view.update_results(query, cx);
                });
            }
        }
        ipc::Command::Toggle => {
            if cx.global::<Runtime>().window.is_some() {
                hide_window(cx);
            } else if let Err(error) = show_window(cx) {
                return json!({"error":error.to_string()});
            }
        }
        ipc::Command::Hide => hide_window(cx),
        ipc::Command::Background | ipc::Command::Status => {}
        ipc::Command::Reload => start_integration(cx, false),
        ipc::Command::Quit => {
            cx.quit();
            return json!({"quitting":true});
        }
    }
    status(cx)
}

fn parse_args() -> Result<Option<ipc::Command>> {
    let mut args = std::env::args().skip(1);
    let mut command = ipc::Command::Show {
        query: None,
        activation_token: std::env::var("XDG_ACTIVATION_TOKEN").ok(),
    };
    while let Some(arg) = args.next() {
        command = match arg.as_str() {
            "--help" | "-h" => {
                println!(
                    "klauncher — native application launcher\n\nUsage: klauncher [--show | --toggle | --hide | --background | --status | --quit]\n       klauncher --query TEXT\n       klauncher --list [QUERY]\n       klauncher --setup | --remove-setup\n\nKeyboard: type to search, ↑/↓ to select, Enter to open, Esc to clear or hide, Ctrl+Q to quit.\nClicking outside the window hides it.\n\nThe first run sets up Alt+Space and starts klauncher at login. --setup repeats\nthat, and --remove-setup reverts it. --background starts without a window."
                );
                return Ok(None);
            }
            "--list" => {
                let apps = catalog::discover();
                let query = args.collect::<Vec<_>>().join(" ");
                let matches: Vec<_> = catalog::search(&apps, &query)
                    .into_iter()
                    .map(|i| &apps[i])
                    .collect();
                println!("{}", serde_json::to_string_pretty(&matches)?);
                return Ok(None);
            }
            "--show" => ipc::Command::Show {
                query: None,
                activation_token: std::env::var("XDG_ACTIVATION_TOKEN").ok(),
            },
            "--toggle" => ipc::Command::Toggle,
            "--background" => ipc::Command::Background,
            "--setup" => {
                let state = setup::run()?;
                println!("{}", state.summary());
                // A running process rereads the setup; otherwise start one so
                // the shortcut works now rather than after the next login.
                if ipc::start(&ipc::Command::Reload).is_err() {
                    use std::os::unix::process::CommandExt;
                    std::process::Command::new(setup::executable()?)
                        .arg("--background")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .process_group(0)
                        .spawn()
                        .context("Could not start klauncher in the background")?;
                }
                return Ok(None);
            }
            "--remove-setup" => {
                for line in setup::remove()? {
                    println!("{line}");
                }
                return Ok(None);
            }
            "--hide" => ipc::Command::Hide,
            "--status" => ipc::Command::Status,
            "--quit" => ipc::Command::Quit,
            "--query" => ipc::Command::Show {
                query: Some(args.next().context("--query needs text")?),
                activation_token: std::env::var("XDG_ACTIVATION_TOKEN").ok(),
            },
            _ => bail!("Unknown argument: {arg}"),
        };
    }
    Ok(Some(command))
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,klauncher=info"),
    )
    .init();
    let Some(command) = parse_args()? else {
        return Ok(());
    };
    let server = match ipc::start(&command)? {
        ipc::Instance::Forwarded(response) => {
            println!("{}", serde_json::to_string_pretty(&response)?);
            if let Some(error) = response.get("error").and_then(Value::as_str) {
                bail!("{error}");
            }
            return Ok(());
        }
        ipc::Instance::Primary(server) => server,
    };
    let requests = server.requests.clone();
    let catalogs = catalog::watch();
    let catalog::Snapshot { apps, icons } = catalogs.recv_blocking()?;
    log::info!("Discovered {} applications", apps.len());
    let (restart, restarting) = std::sync::mpsc::channel();
    gpui_platform::application().run(move |cx| {
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_app_identity(setup::APP_ID, "klauncher");
        font::load(cx);
        Theme::apply(cx.window_appearance(), cx);
        input::bind_keys(cx);
        cx.bind_keys([
            KeyBinding::new("down", Next, Some("Launcher")),
            KeyBinding::new("up", Previous, Some("Launcher")),
            KeyBinding::new("enter", Launch, Some("Launcher")),
            KeyBinding::new("escape", Dismiss, Some("Launcher")),
            KeyBinding::new("ctrl-u", ToggleUpdate, Some("Launcher")),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        let view = cx.new(|cx| Launcher::new(apps, icons, cx));
        view.update(cx, Launcher::watch_updates);
        let launcher = view.clone();
        cx.spawn(async move |cx| {
            while let Ok(snapshot) = catalogs.recv().await {
                launcher.update(cx, |view, cx| view.refresh(snapshot, cx));
            }
        })
        .detach();
        let (events, event_receiver) = async_channel::bounded(8);
        cx.set_global(Runtime {
            restart,
            view,
            window: None,
            events,
            setup: None,
        });
        start_integration(cx, true);
        cx.spawn(async move |cx| {
            while let Ok(event) = event_receiver.recv().await {
                cx.update(|cx| handle_event(event, cx));
            }
        })
        .detach();
        let response = handle_command(command, cx);
        if let Some(error) = response.get("error").and_then(Value::as_str) {
            log::error!("{error}");
            cx.quit();
        }
        cx.spawn(async move |cx| {
            while let Ok(request) = requests.recv().await {
                let response = cx.update(|cx| handle_command(request.command, cx));
                let _ = request.reply.send(response);
            }
        })
        .detach();
    });
    drop(server);
    if let Ok(path) = restarting.try_recv() {
        std::process::Command::new(path)
            .spawn()
            .context("Restart klauncher")?;
    }
    Ok(())
}
