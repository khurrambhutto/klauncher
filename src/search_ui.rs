//! Search actions share the launcher's keyboard focus and virtualized list.
use crate::{
    Dismiss, Launch, Launcher,
    catalog::{Application, Hit},
    profiles::{self, Profile},
    search_state::Sensitivity,
    theme::{Theme, radius, size, space, text},
    ui,
};
use gpui::{
    Action, App, ClipboardItem, Context, Div, FontWeight, HighlightStyle, KeyBinding, Role,
    ScrollStrategy, StyledText, UniformListScrollHandle, Window, div, prelude::*, uniform_list,
};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = launcher, no_json)]
pub enum SearchAction {
    Actions,
    Profiles,
    OpenProfile(String, String),
    PreferProfile,
    ClearProfile(String),
    Clipboard,
    Clip(crate::clipboard_ui::Action),
    Favorite,
    EditAlias,
    SaveAlias,
    Exclude,
    Exclusions,
    Restore(String),
    History,
    Recall(String),
    Sensitivity,
    SetSensitivity(Sensitivity),
    ConfirmClear,
    Clear,
    CopyQuery,
    Cancel,
}

pub fn bind_keys(cx: &mut App) {
    use SearchAction::*;
    cx.bind_keys(
        [
            ("ctrl-k", Actions),
            ("ctrl-enter", Profiles),
            ("ctrl-p", PreferProfile),
            ("ctrl-shift-v", Clipboard),
            ("ctrl-f", Favorite),
            ("ctrl-e", EditAlias),
            ("ctrl-d", Exclude),
            ("ctrl-i", Exclusions),
            ("ctrl-h", History),
            ("ctrl-s", Sensitivity),
            ("ctrl-shift-c", CopyQuery),
        ]
        .map(|(key, action)| KeyBinding::new(key, action, Some("Launcher"))),
    );
}

pub(crate) struct Choice {
    label: String,
    hint: String,
    keys: &'static [&'static str],
    action: SearchAction,
}

impl Choice {
    pub(crate) fn new(label: impl Into<String>, action: SearchAction) -> Self {
        use SearchAction::*;
        let keys: &[_] = match action {
            Profiles => &["Ctrl", "↵"],
            Clipboard => &["Ctrl", "Shift", "V"],
            Clip(a) => a.keys(),
            Favorite => &["Ctrl", "F"],
            EditAlias => &["Ctrl", "E"],
            Exclude => &["Ctrl", "D"],
            Exclusions => &["Ctrl", "I"],
            History => &["Ctrl", "H"],
            Sensitivity => &["Ctrl", "S"],
            CopyQuery => &["Ctrl", "Shift", "C"],
            Cancel => &["Esc"],
            _ => &[],
        };
        Self {
            label: label.into(),
            hint: String::new(),
            keys,
            action,
        }
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
}

struct Picker {
    app_id: String,
    profiles: Option<Vec<Profile>>,
    filter: String,
}

pub struct Menu {
    picker: Option<Picker>,
    pub title: String,
    choices: Vec<Choice>,
    selected: usize,
    scroll: UniformListScrollHandle,
}

impl Menu {
    pub(crate) fn new(title: impl Into<String>, choices: Vec<Choice>) -> Self {
        Self {
            picker: None,
            title: title.into(),
            choices,
            selected: 0,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn current(&self) -> Option<SearchAction> {
        self.choices
            .get(self.selected)
            .map(|item| item.action.clone())
    }

    pub fn navigate(&mut self, down: bool) {
        if down {
            self.selected = (self.selected + 1).min(self.choices.len().saturating_sub(1));
            self.scroll
                .scroll_to_item(self.selected + 1, ScrollStrategy::Bottom);
        } else {
            self.selected = self.selected.saturating_sub(1);
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Top);
        }
    }

    pub fn render(&self, theme: Theme, cx: &mut Context<Launcher>) -> Div {
        let list = uniform_list(
            "search-actions",
            self.choices.len() + 1,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                let Some(menu) = &this.menu else {
                    return vec![];
                };
                range
                    .map(|i| {
                        let Some(item) = menu.choices.get(i) else {
                            return div().h(size::ROW_HEIGHT).into_any_element();
                        };
                        let selected = i == menu.selected;
                        let action = item.action.clone();
                        div()
                            .id(("choice", i))
                            .role(Role::ListBoxOption)
                            .aria_label(if menu.picker.is_some() && !item.hint.is_empty() {
                                format!("{}, preferred", item.label)
                            } else {
                                item.label.clone()
                            })
                            .aria_selected(selected)
                            .h(size::ROW_HEIGHT)
                            .w_full()
                            .px(space::M)
                            .rounded(radius::ROW)
                            .flex()
                            .items_center()
                            .gap(space::L)
                            .when(selected, |row| row.bg(theme.selection()))
                            .when(!selected, |row| row.hover(|s| s.bg(theme.hover())))
                            .cursor_pointer()
                            .when(menu.picker.is_some(), |row| {
                                row.child(
                                    div()
                                        .size(size::ICON)
                                        .rounded_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(text::CAPTION)
                                        .font_weight(FontWeight::MEDIUM)
                                        .bg(Theme::profile_color(item.label.as_str()))
                                        .text_color(Theme::dark().surface)
                                        .child(
                                            item.label
                                                .chars()
                                                .next()
                                                .unwrap_or_default()
                                                .to_uppercase()
                                                .to_string(),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(item.label.clone()),
                            )
                            .when(!item.hint.is_empty(), |row| {
                                row.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(theme.text_secondary())
                                        .child(item.hint.clone()),
                                )
                            })
                            .child(ui::shortcut(item.keys, &theme))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if matches!(action, SearchAction::OpenProfile(..)) {
                                    let Some(menu) = &mut this.menu else { return };
                                    if menu.choices.get(i).is_none_or(|c| c.action != action) {
                                        return;
                                    }
                                    if menu.selected != i {
                                        menu.selected = i;
                                        cx.notify();
                                        return;
                                    }
                                }
                                this.search_action(&action, window, cx)
                            }))
                            .into_any_element()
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
                    .h(size::SECTION_HEIGHT)
                    .px(space::XL)
                    .truncate()
                    .text_size(text::CAPTION)
                    .text_color(theme.text_secondary())
                    .child(self.title.clone()),
            )
            .child(list)
    }
}

impl Sensitivity {
    fn label(self) -> &'static str {
        match self {
            Self::Strict => "Strict",
            Self::Balanced => "Balanced",
            Self::Broad => "Broad",
        }
    }
}

impl Launcher {
    pub fn persist(&mut self) {
        if let Some(saves) = &self.saves
            && saves.force_send(self.state.clone()).is_err()
        {
            self.storage_error = Some("Search data could not be saved".into());
        }
    }

    pub fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = self.picking_profile();
        self.menu = None;
        if self.editing_alias.take().is_some() || picker {
            self.feedback = None;
            self.input.update(cx, |input, cx| {
                input.search_prompt = None;
                input.set_alias_mode(false);
                input.set_text(&self.query, window, cx);
            });
        }
        cx.notify();
    }

    fn actions_menu(&self) -> Menu {
        use SearchAction::*;
        let mut choices = Vec::new();
        let mut title = "Search actions".to_string();
        if let Some(app) = self.selected_app() {
            title = format!("Actions for {}", app.name);
            if profiles::supported(&app.id) {
                choices.push(Choice::new("Choose Profile…", Profiles));
                if let Some(pref) = self.state.preferred_profiles.get(&app.id) {
                    choices.push(
                        Choice::new("Clear Preferred Profile", ClearProfile(app.id.clone()))
                            .hint(&pref.name),
                    );
                }
            }
            let favorite = self.state.favorites.contains(&app.id);
            choices.push(Choice::new(
                if favorite {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                },
                Favorite,
            ));
            let alias = self.state.aliases.get(&app.id);
            choices.push(
                Choice::new(
                    if alias.is_some() {
                        "Edit Alias"
                    } else {
                        "Set Alias"
                    },
                    EditAlias,
                )
                .hint(alias.cloned().unwrap_or_default()),
            );
            choices.push(Choice::new("Hide Application", Exclude));
        } else if !self.query.is_empty() {
            choices.push(Choice::new("Copy Query", CopyQuery));
        }
        choices.push(Choice::new("Clipboard History", Clipboard));
        choices.push(Choice::new("Search History", History));
        choices.push(
            Choice::new("Hidden Applications", Exclusions)
                .hint(self.state.excluded.len().to_string()),
        );
        choices.push(
            Choice::new("Search Sensitivity", Sensitivity).hint(self.state.sensitivity.label()),
        );
        if !self.state.usage.is_empty() || !self.state.history.is_empty() {
            choices.push(Choice::new(
                "Clear Search and Launch History…",
                ConfirmClear,
            ));
        }
        Menu::new(title, choices)
    }

    fn name_for_id(&self, id: &str) -> String {
        self.catalog
            .apps
            .iter()
            .find(|app| app.id == id)
            .map_or_else(|| id.to_owned(), |app| app.name.clone())
    }

    pub fn search_action(
        &mut self,
        action: &SearchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use SearchAction::*;
        if self.input.read(cx).is_composing() {
            cx.propagate();
            return;
        }
        if self.clip.open {
            if let Clip(a) = action {
                self.clip_action(a, window, cx);
            }
            return;
        }
        if self.editing_alias.is_some() && !matches!(action, SaveAlias | Cancel) {
            return;
        }
        if self.picking_profile()
            && !matches!(action, OpenProfile(..) | PreferProfile | Cancel | Actions)
        {
            return;
        }
        if matches!(action, Favorite | EditAlias | Exclude | Profiles)
            && let Some(menu) = &self.menu
            && !menu.choices.iter().any(|choice| choice.action == *action)
        {
            // A shortcut in history or settings must not change an app behind it.
            return;
        }
        self.updates.open = false;
        self.feedback = None;
        let selected = self.selected_app().map(|app| app.id.clone());
        match action {
            Profiles => self.show_profiles(window, cx),
            PreferProfile => self.toggle_preferred(cx),
            ClearProfile(id) => {
                if selected.as_ref() == Some(id) {
                    self.state.preferred_profiles.remove(id);
                    self.persist();
                    self.close_menu(window, cx);
                }
            }
            OpenProfile(id, key) => {
                if self.menu.as_ref().and_then(Menu::current).as_ref() != Some(action) {
                    return;
                }
                let Some(app) = self.catalog.apps.iter().find(|a| &a.id == id).cloned() else {
                    self.feedback = Some(ui::Toast::failure("Browser no longer available"));
                    cx.notify();
                    return;
                };
                self.close_menu(window, cx);
                self.launch_app(app, Some(key.clone()), window, cx);
            }
            Clipboard => self.open_clipboard(window, cx),
            Clip(_) => return,
            Cancel => self.close_menu(window, cx),
            Actions if self.menu.is_some() => self.close_menu(window, cx),
            Actions => self.menu = Some(self.actions_menu()),
            History => {
                let choices = self
                    .state
                    .history
                    .iter()
                    .filter(|item| !self.state.excluded.contains(&item.id))
                    .map(|item| {
                        Choice::new(&item.query, Recall(item.query.clone()))
                            .hint(self.name_for_id(&item.id))
                    })
                    .collect::<Vec<_>>();
                self.menu = Some(Menu::new(
                    if choices.is_empty() {
                        "No recent searches for visible applications"
                    } else {
                        "Search history"
                    },
                    choices,
                ));
            }
            Recall(query) => self.set_query(query.clone(), window, cx),
            Exclusions => {
                let choices = self
                    .state
                    .excluded
                    .iter()
                    .map(|id| {
                        Choice::new(self.name_for_id(id), Restore(id.clone())).hint("Restore")
                    })
                    .collect::<Vec<_>>();
                self.menu = Some(Menu::new(
                    if choices.is_empty() {
                        "No hidden applications"
                    } else {
                        "Hidden applications"
                    },
                    choices,
                ));
            }
            Sensitivity => {
                use crate::search_state::Sensitivity::*;
                let choices = [
                    (Strict, "Contiguous text and initials"),
                    (Balanced, "Fuzzy names and common typos"),
                    (Broad, "Fuzzy metadata and shorter typos"),
                ]
                .into_iter()
                .map(|(level, hint)| Choice::new(level.label(), SetSensitivity(level)).hint(hint))
                .collect();
                let mut menu = Menu::new("Search sensitivity", choices);
                menu.selected = menu
                    .choices
                    .iter()
                    .position(|c| c.action == SetSensitivity(self.state.sensitivity))
                    .unwrap_or(0);
                self.menu = Some(menu);
            }
            ConfirmClear => {
                self.menu = Some(Menu::new(
                    "Forget searches, launch counts and recent selections?",
                    vec![
                        Choice::new("Cancel", Cancel),
                        Choice::new("Clear History", Clear),
                    ],
                ))
            }
            EditAlias => {
                let Some(id) = selected else { return };
                let name = self.name_for_id(&id);
                let alias = self
                    .state
                    .aliases
                    .get(&id)
                    .map(String::as_str)
                    .unwrap_or_default();
                self.editing_alias = Some(id);
                self.menu = Some(Menu::new(
                    format!("Alias for {name}"),
                    vec![
                        Choice::new("Save Alias", SaveAlias).hint("Leave blank to remove"),
                        Choice::new("Cancel", Cancel),
                    ],
                ));
                self.input.update(cx, |input, cx| {
                    input.set_alias_mode(true);
                    input.set_text(alias, window, cx);
                });
            }
            CopyQuery => {
                if !self.query.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.query.clone()));
                    self.close_menu(window, cx);
                    self.feedback = Some(ui::Toast::success("Query copied"));
                }
            }
            Favorite => {
                let Some(id) = selected else { return };
                if !self.state.favorites.remove(&id) {
                    self.state.favorites.insert(id.clone());
                }
                self.save_preferences(Some(id), window, cx);
            }
            Exclude => {
                let Some(id) = selected else { return };
                self.state.excluded.insert(id);
                self.feedback = Some(ui::Toast::info("Hidden. Restore with Ctrl+I"));
                self.save_preferences(None, window, cx);
            }
            Restore(id) => {
                self.state.excluded.remove(id);
                self.save_preferences(Some(id.clone()), window, cx);
            }
            SetSensitivity(level) => {
                self.state.sensitivity = *level;
                self.save_preferences(None, window, cx);
            }
            SaveAlias => {
                let Some(id) = &self.editing_alias else {
                    return;
                };
                match self.state.set_alias(id, self.input.read(cx).text()) {
                    Err(message) => self.feedback = Some(ui::Toast::failure(message)),
                    Ok(()) => {
                        self.catalog.apply_aliases(&self.state);
                        self.save_preferences(selected, window, cx);
                    }
                }
            }
            Clear => {
                self.state.clear_history();
                self.feedback = Some(ui::Toast::success("Search and launch history cleared"));
                self.save_preferences(None, window, cx);
            }
        }
        cx.notify();
    }

    fn save_preferences(
        &mut self,
        selected: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(window, cx);
        self.persist();
        self.rerank(selected, cx);
    }

    pub fn result_label(&self, app: &Application, hit: &Hit, theme: Theme) -> Div {
        let alias = self.state.aliases.get(&app.id);
        let title = div()
            .min_w_0()
            .truncate()
            .child(highlight(&app.name, &hit.highlights, theme));
        let label = div().flex_1().min_w_0().flex();
        if let Some(detail) = &hit.detail {
            label
                .flex_col()
                .justify_center()
                .child(title.line_height(size::RESULT_TITLE_LINE))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(text::CAPTION)
                        .line_height(size::RESULT_DETAIL_LINE)
                        .text_color(theme.text_secondary())
                        .child(highlight(&detail.label, &detail.highlights, theme)),
                )
        } else {
            label
                .items_center()
                .gap(space::L)
                .child(title)
                .when_some(alias, |row, label| {
                    row.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.text_secondary())
                            .child(label.clone()),
                    )
                })
        }
    }

    pub fn accessory(&self, app: &Application, hit: &Hit, theme: Theme) -> Div {
        if profiles::supported(&app.id) {
            let name = self
                .state
                .preferred_profiles
                .get(&app.id)
                .map_or("Browser default", |p| p.name.as_str());
            return div()
                .flex()
                .min_w_0()
                .items_center()
                .gap(space::M)
                .text_color(theme.text_secondary())
                .when(self.state.favorites.contains(&app.id), |row| row.child("★"))
                .child(div().truncate().child(name.to_owned()))
                .child(ui::shortcut(&["Ctrl", "↵"], &theme));
        }
        let label = if app.id == crate::catalog::CLIPBOARD_ID {
            "Command"
        } else if self.state.favorites.contains(&app.id) {
            "★  Favorite"
        } else if hit.suggested {
            "Suggested"
        } else {
            "Application"
        };
        div()
            .flex_shrink_0()
            .text_size(text::BODY)
            .text_color(theme.text_secondary())
            .child(label)
    }

    pub fn empty_results(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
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
                    .child("Try another name, alias or keyword"),
            )
            .child(
                div()
                    .flex()
                    .gap(space::M)
                    .mt(space::M)
                    .when(!self.query.is_empty(), |row| {
                        row.child(
                            ui::action_button("Copy Query", &["Ctrl", "Shift", "C"], &theme)
                                .id("copy-query")
                                .role(Role::Button)
                                .aria_label("Copy Query")
                                .cursor_pointer()
                                .bg(theme.selection())
                                .hover(|s| s.bg(theme.border_strong()))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.search_action(&SearchAction::CopyQuery, window, cx)
                                })),
                        )
                    })
                    .child(
                        ui::action_button("Search Sensitivity", &["Ctrl", "S"], &theme)
                            .id("sensitivity")
                            .role(Role::Button)
                            .aria_label("Search Sensitivity")
                            .cursor_pointer()
                            .bg(theme.selection())
                            .hover(|s| s.bg(theme.border_strong()))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.search_action(&SearchAction::Sensitivity, window, cx)
                            })),
                    ),
            )
    }

    pub fn action_bar(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let primary = if let Some(menu) = &self.menu {
            menu.current().map(|action| match action {
                SearchAction::OpenProfile(..) => "Open Profile",
                SearchAction::Recall(_) => "Use Query",
                SearchAction::Restore(_) => "Restore",
                SearchAction::SaveAlias => "Save Alias",
                SearchAction::Clear => "Clear History",
                SearchAction::Cancel => "Cancel",
                _ => "Select",
            })
        } else if self.results.is_empty() {
            (!self.query.is_empty()).then_some("Show All")
        } else {
            Some("Open")
        };
        let menu = self.menu.is_some();
        let extra = if let Some(SearchAction::OpenProfile(id, key)) =
            self.menu.as_ref().and_then(Menu::current)
        {
            let preferred = self
                .state
                .preferred_profiles
                .get(&id)
                .is_some_and(|p| p.id == key);
            Some((
                if preferred {
                    "Clear Preference"
                } else {
                    "Set as Preferred"
                },
                &["Ctrl", "P"][..],
                SearchAction::PreferProfile,
            ))
        } else if !menu
            && self
                .selected_app()
                .is_some_and(|app| profiles::supported(&app.id))
        {
            Some(("Profiles", &["Ctrl", "↵"][..], SearchAction::Profiles))
        } else {
            None
        };
        ui::pill(&theme)
            .absolute()
            .bottom(space::M)
            .right(space::M)
            .when_some(primary, |bar, label| {
                bar.child(
                    ui::action_button(label, &["↵"], &theme)
                        .id("primary-action")
                        .role(Role::Button)
                        .aria_label(label)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover()))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.launch(&Launch, window, cx)),
                        ),
                )
            })
            .when_some(extra, |bar, (label, keys, action)| {
                bar.child(
                    ui::action_button(label, keys, &theme)
                        .id("profile-action")
                        .role(Role::Button)
                        .aria_label(label)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.hover()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.search_action(&action, window, cx)
                        })),
                )
            })
            .child(
                if menu {
                    ui::action_button("Back", &["Esc"], &theme)
                } else {
                    ui::action_button("Actions", &["Ctrl", "K"], &theme)
                }
                .id("search-actions-button")
                .role(Role::Button)
                .aria_label(if menu { "Back" } else { "Actions" })
                .cursor_pointer()
                .hover(|s| s.bg(theme.hover()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if menu {
                        this.dismiss(&Dismiss, window, cx)
                    } else {
                        this.search_action(&SearchAction::Actions, window, cx)
                    }
                })),
            )
    }
}

fn highlight(label: &str, ranges: &[Range<usize>], theme: Theme) -> StyledText {
    let style = HighlightStyle {
        color: Some(theme.accent),
        font_weight: Some(FontWeight::MEDIUM),
        ..Default::default()
    };
    StyledText::new(label.to_owned())
        .with_highlights(ranges.iter().cloned().map(|range| (range, style)))
}

impl Launcher {
    pub fn picking_profile(&self) -> bool {
        self.menu.as_ref().is_some_and(|m| m.picker.is_some())
    }

    fn show_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(app) = self
            .selected_app()
            .filter(|app| profiles::supported(&app.id))
            .cloned()
        else {
            return;
        };
        let mut menu = Menu::new(format!("{} · Loading profiles…", app.name), vec![]);
        menu.picker = Some(Picker {
            app_id: app.id.clone(),
            profiles: None,
            filter: String::new(),
        });
        self.menu = Some(menu);
        self.error = None;
        self.input.update(cx, |input, cx| {
            input.search_prompt = Some("Search profiles…");
            input.set_text("", window, cx);
        });
        let id = app.id.clone();
        let task = cx
            .background_executor()
            .spawn(async move { profiles::discover(&app.id, &app.desktop_file) });
        cx.spawn(async move |view, cx| {
            let profiles = task.await;
            let _ = view.update(cx, |this, cx| {
                let Some(picker) = this.menu.as_mut().and_then(|m| m.picker.as_mut()) else {
                    return;
                };
                if picker.app_id != id || picker.profiles.is_some() {
                    return;
                }
                picker.profiles = Some(profiles);
                if let Some(pref) = this.state.preferred_profiles.get_mut(&id)
                    && let Some(current) =
                        picker.profiles.iter().flatten().find(|p| p.id == pref.id)
                    && pref.name != current.name
                {
                    pref.name.clone_from(&current.name);
                    this.persist();
                }
                this.rebuild_profiles(cx);
            });
        })
        .detach();
    }

    pub fn filter_profiles(&mut self, query: &str, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.menu else { return };
        let Some(picker) = &mut menu.picker else {
            return;
        };
        let filter = crate::catalog::query_key(query);
        if picker.filter != filter {
            picker.filter = filter;
            menu.selected = 0;
            menu.scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.rebuild_profiles(cx);
        }
    }

    fn rebuild_profiles(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.menu else { return };
        let Some(picker) = &menu.picker else { return };
        let Some(profiles) = &picker.profiles else {
            return;
        };
        let id = &picker.app_id;
        let preferred = self.state.preferred_profiles.get(id);
        menu.choices = profiles
            .iter()
            .filter(|p| crate::catalog::query_key(&p.name).contains(&picker.filter))
            .map(|p| {
                let choice =
                    Choice::new(&p.name, SearchAction::OpenProfile(id.clone(), p.id.clone()));
                if preferred.is_some_and(|pref| pref.id == p.id) {
                    choice.hint("✓ Preferred")
                } else {
                    choice
                }
            })
            .collect();
        let name = self
            .catalog
            .apps
            .iter()
            .find(|a| a.id == *id)
            .map_or(id, |app| &app.name);
        let status = if profiles.is_empty() {
            "No profiles found"
        } else if menu.choices.is_empty() {
            "No matching profiles"
        } else {
            "Choose a profile"
        };
        menu.title = format!("{name} · {status}");
        cx.notify();
    }

    fn toggle_preferred(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = &self.menu else { return };
        let Some(picker) = &menu.picker else { return };
        let Some(profiles) = &picker.profiles else {
            return;
        };
        let id = &picker.app_id;
        let Some(SearchAction::OpenProfile(_, key)) = menu.current() else {
            return;
        };
        if !self
            .state
            .preferred_profiles
            .get(id)
            .is_some_and(|p| p.id == key)
            && let Some(profile) = profiles.iter().find(|p| p.id == key)
        {
            self.state
                .preferred_profiles
                .insert(id.clone(), profile.clone());
        } else {
            self.state.preferred_profiles.remove(id);
        }
        self.persist();
        self.rebuild_profiles(cx);
    }
}
