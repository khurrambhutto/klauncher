use crate::{
    Launcher, Runtime,
    theme::{Theme, radius, size, space, text},
    ui,
    update::{self, Restart, Update},
};
use futures_util::FutureExt as _;
use gpui::{Context, IntoElement, Role, div, prelude::*};
use std::time::{Duration, SystemTime};

#[derive(Default)]
pub struct Updates {
    pub available: Option<Update>,
    pub open: bool,
    installing: bool,
    error: Option<String>,
    /// Wakes the check loop when the window opens.
    opened: Option<async_channel::Sender<()>>,
}

impl Launcher {
    /// Asks for a check when the window opens. The check loop skips it if
    /// the last one was recent.
    pub fn check_updates_on_open(&self) {
        if let Some(opened) = &self.updates.opened {
            let _ = opened.try_send(());
        }
    }

    pub fn watch_updates(&mut self, cx: &mut Context<Self>) {
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let Some(install) = executor
                .spawn(async { update::Installation::current() })
                .await
            else {
                return;
            };
            let install = std::sync::Arc::new(install);
            loop {
                let watcher = install.clone();
                let path = executor
                    .spawn(async move { watcher.wait_for_replacement().await })
                    .await;
                let deferred = view.update(cx, |this, cx| {
                    let runtime = cx.global::<Runtime>();
                    if this.updates.installing || runtime.window.is_some() {
                        return true;
                    }
                    let _ = runtime.restart.send(Restart::Background(path));
                    cx.quit();
                    false
                });
                if !matches!(deferred, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        let (sender, opened) = async_channel::bounded(1);
        self.updates.opened = Some(sender);
        cx.spawn(async move |view, cx| {
            loop {
                let checked = SystemTime::now();
                let result = cx
                    .background_executor()
                    .spawn(async { update::check() })
                    .await;
                let delay = if result.is_err() { 900 } else { 4 * 3600 };
                if view
                    .update(cx, |this, cx| match result {
                        Ok(update) if !this.updates.installing && !this.updates.open => {
                            this.updates.available = update;
                            this.updates.error = None;
                            cx.notify();
                        }
                        Err(err) => log::warn!("Update check: {err:#}"),
                        _ => {}
                    })
                    .is_err()
                {
                    break;
                }
                let mut timer = cx
                    .background_executor()
                    .timer(Duration::from_secs(delay))
                    .fuse();
                loop {
                    futures_util::select_biased! {
                        _ = timer => break,
                        _ = opened.recv().fuse() => {
                            if update::due_on_open(checked, SystemTime::now()) {
                                break;
                            }
                        }
                    }
                }
            }
        })
        .detach();
    }

    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        let Some(update) = self.updates.available.clone() else {
            return;
        };
        if self.updates.installing {
            return;
        }
        if !update.automatic() {
            cx.open_url(&update.url());
            return;
        }
        self.updates.installing = true;
        self.updates.error = None;
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { update.install() });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| match result {
                Ok(path) => {
                    let _ = cx.global::<Runtime>().restart.send(Restart::Show(path));
                    cx.quit();
                }
                Err(err) => {
                    log::warn!("Update failed: {err:#}");
                    this.updates.installing = false;
                    this.updates.error = Some(err.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn update_controls(
        &self,
        update: &Update,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let busy = self.updates.installing;
        let url = update.url();
        let automatic = update.automatic();
        let label = if !automatic {
            "View Release"
        } else if self.updates.error.is_some() {
            "Retry"
        } else {
            "Update & Restart"
        };
        div()
            .absolute()
            .inset_0()
            .when(self.updates.open, |root| {
                root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .id("dismiss-update")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.updates.open = false;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(size::PILL_HEIGHT + space::XL)
                        .left(space::M)
                        .occlude()
                        .w(size::UPDATE_WIDTH)
                        .rounded(radius::ROW)
                        .shadow_lg()
                        .border(size::BORDER)
                        .border_color(theme.border())
                        .bg(theme.surface_raised)
                        .p(space::XL)
                        .flex()
                        .flex_col()
                        .gap(space::M)
                        .child(div().text_size(text::TITLE).child(if busy {
                            "Updating klauncher…"
                        } else {
                            "Update Available"
                        }))
                        .child(div().text_color(theme.text_secondary()).child(format!(
                            "klauncher {} → {}",
                            env!("CARGO_PKG_VERSION"),
                            update.version
                        )))
                        .when(!automatic, |el| {
                            el.child("Update this installation manually.")
                        })
                        .when(busy, |el| el.child("klauncher will restart when ready."))
                        .when_some(self.updates.error.clone(), |el, err| {
                            el.child(
                                div()
                                    .text_color(theme.red)
                                    .text_size(text::SMALL)
                                    .child(err),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .id("release-notes")
                                        .text_size(text::SMALL)
                                        .cursor_pointer()
                                        .text_color(theme.text_secondary())
                                        .hover(|s| s.text_color(theme.text()))
                                        .child(if automatic { "What’s New" } else { "Later" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if automatic {
                                                cx.open_url(&url);
                                            } else {
                                                this.updates.open = false;
                                                cx.notify();
                                            }
                                        })),
                                )
                                .when(!busy, |el| {
                                    el.child(
                                        ui::action_button(label, &["↵"], &theme)
                                            .id("install-update")
                                            .cursor_pointer()
                                            .bg(theme.selection())
                                            .hover(|s| s.bg(theme.border_strong()))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.install_update(cx)
                                            })),
                                    )
                                }),
                        ),
                )
            })
            .child(
                ui::pill(&theme)
                    .absolute()
                    .bottom(space::M)
                    .left(space::M)
                    .w(size::PILL_HEIGHT)
                    .justify_center()
                    .id("update-available")
                    .role(Role::Button)
                    .aria_label("Update available (Ctrl+U)")
                    .occlude()
                    .cursor_pointer()
                    .hover(|s| s.border_color(theme.border_strong()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.updates.open = !this.updates.open;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .size(size::KEYCAP)
                            .rounded_full()
                            .border(size::BORDER)
                            .border_color(theme.text())
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(text::BODY)
                            .child(if busy {
                                "…"
                            } else if self.updates.error.is_some() {
                                "!"
                            } else {
                                "↑"
                            }),
                    ),
            )
    }
}
