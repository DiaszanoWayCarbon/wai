//! The Extensions page: the list on the left, the selected extension's page on the right.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wai_ext::index::Listing;
use wai_ext::panel::{Tone, clamp};
use wai_ext::{ExtId, Installed, Manifest};

use super::{
    Available, DESCRIPTION_CHARS, DetailTab, ExtensionsView, InstallPlugin, LIMITATION, ListTab,
    NAME_CHARS, PLUGINS_SHOWN, ToggleRail, permission_icon, permission_text, permissions_text,
    plugin_install,
};
use crate::appearance::colors::Palette;
use crate::appearance::fonts;
use crate::aurora;
use crate::campo::{self, Tile};
use crate::claude_plugins;
use crate::ext_host::ExtStatus;
use crate::marketplace::Entry;

/// What a row says under an installed extension's name.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum RowStatus {
    Running,
    Starting,
    Enabled,
    Crashed(String),
    Failed(String),
    Disabled,
}

impl RowStatus {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Starting => "Starting",
            Self::Enabled => "Enabled",
            Self::Crashed(_) => "Crashed",
            Self::Failed(_) => "Failed",
            Self::Disabled => "Disabled",
        }
    }
}

pub(super) fn row_status(enabled: bool, status: Option<&ExtStatus>) -> RowStatus {
    match status {
        _ if !enabled => RowStatus::Disabled,
        None => RowStatus::Enabled,
        Some(ExtStatus::Ready) => RowStatus::Running,
        Some(ExtStatus::Starting) => RowStatus::Starting,
        Some(ExtStatus::Crashed(tail)) => RowStatus::Crashed(tail.clone()),
        Some(ExtStatus::Failed(error)) => RowStatus::Failed(error.clone()),
    }
}

pub(super) fn listing_for<'a>(id: &ExtId, entries: &'a [Entry]) -> Option<&'a Entry> {
    entries.iter().find(|e| e.listing.id == *id)
}

/// The listing to update `ext` to: same id, a package for this platform, another version.
pub(super) fn listed_update<'a>(ext: &Installed, entries: &'a [Entry]) -> Option<&'a Listing> {
    let listing = &listing_for(&ext.manifest.id, entries)?.listing;
    (listing.package().is_some() && listing.version != ext.manifest.version).then_some(listing)
}

/// The manifest's contributions by kind, only the kinds it has.
pub(super) fn features(m: &Manifest) -> Vec<(&'static str, Vec<String>)> {
    fn names<T>(list: &[T], name: impl Fn(&T) -> &str) -> Vec<String> {
        list.iter().map(|t| clamp(name(t), NAME_CHARS)).collect()
    }
    let c = &m.contributes;
    [
        ("Panels", names(&c.panels, |p| &p.title)),
        ("Bar items", names(&c.items, |i| &i.title)),
        ("Commands", names(&c.commands, |c| &c.title)),
        ("Agents", names(&c.agents, |a| &a.name)),
        ("MCP servers", names(&c.mcp_servers, |s| &s.name)),
        ("Templates", names(&c.templates, |t| &t.name)),
        ("Themes", names(&c.themes, |t| t)),
    ]
    .into_iter()
    .filter(|(_, names)| !names.is_empty())
    .collect()
}

/// A GitHub repository's releases page.
pub(super) fn releases_url(repository: &str) -> Option<String> {
    let repo = repository.trim_end_matches('/');
    let path = repo.strip_prefix("https://github.com/")?;
    let (owner, name) = path.split_once('/')?;
    (!owner.is_empty() && !name.is_empty() && !name.contains('/'))
        .then(|| format!("{repo}/releases"))
}

/// The monogram's color, picked from the id: one of six.
pub(super) fn tint(id: &str) -> usize {
    id.bytes().map(usize::from).sum::<usize>() % 6
}

/// The search: any field contains the query, ignoring case.
pub(super) fn matches(query: &str, fields: &[&str]) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || fields.iter().any(|f| f.to_lowercase().contains(&query))
}

pub(super) fn platform_label(key: &str) -> String {
    let (os, arch) = key.split_once('-').unwrap_or((key, ""));
    let os = match os {
        "darwin" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        "any" => "Any",
        other => other,
    };
    format!("{os} {arch}").trim_end().to_string()
}

/// The detail's subject: an installed extension, with its store index, or a listing.
enum Subject<'a> {
    Installed(usize, &'a Installed),
    Listed(&'a Entry),
}

/// The tile colours a monogram picks from, by `tint`. Orange is not among them: it is for what
/// needs the user.
/// A found requirement's path, as much as shows.
const PATH_CHARS: usize = 80;

const TILES: [Tile; 6] = [
    Tile::Purple,
    Tile::Teal,
    Tile::Indigo,
    Tile::Blue,
    Tile::Pink,
    Tile::Grey,
];

/// A rounded square in the extension's tile colour with its panel's icon, else its initial.
fn monogram(id: &ExtId, name: &str, icon: Option<Lucide>, size: f32, cx: &App) -> Div {
    let ink = Palette::global(cx).noite;
    let tile = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(if size > 40. { 14. } else { 8. }))
        .bg(TILES[tint(id.as_str())].color(cx))
        .text_color(ink);
    match icon {
        Some(icon) => tile.child(Icon::new(icon).with_size(px(size * 0.55)).text_color(ink)),
        None => {
            let letter = (name.chars().find(|c| c.is_alphanumeric()))
                .map_or("?".into(), |c| c.to_uppercase().to_string());
            tile.text_size(fonts::ui(cx, size * 0.45))
                .font_weight(FontWeight::SEMIBOLD)
                .child(letter)
        }
    }
}

/// The icon of the extension's first panel, when it is a bundled Lucide one.
fn panel_icon(m: &Manifest) -> Option<Lucide> {
    (m.contributes.panels.iter())
        .find_map(|p| p.icon.as_deref())
        .and_then(crate::ext_panel::lucide)
}

/// Its state in a word and a glyph: green check, red cross, a pause, a dashed circle.
fn status_line(status: &RowStatus, cx: &App) -> Div {
    let p = Palette::global(cx);
    let mark = match status {
        RowStatus::Starting => Spinner::new().xsmall().color(p.nevoa).into_any_element(),
        status => {
            let (icon, color) = match status {
                RowStatus::Running => (Lucide::CircleCheck, p.ok),
                RowStatus::Crashed(_) | RowStatus::Failed(_) => (Lucide::CircleX, p.erro),
                RowStatus::Disabled => (Lucide::CirclePause, p.nevoa),
                _ => (Lucide::CircleDashed, p.nevoa),
            };
            Icon::new(icon)
                .with_size(px(12.))
                .text_color(color)
                .into_any_element()
        }
    };
    h_flex()
        .flex_none()
        .gap(px(4.))
        .items_center()
        .text_size(fonts::ui(cx, 12.))
        .text_color(p.tinta_2)
        .child(mark)
        .child(status.label())
}

/// A small label over a group: Panels, About.
fn heading(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(fonts::ui(cx, 12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// A group of rows on a `noite_2` card with a hairline between them; each row is named
/// `<prefix>: <text>` for tests, and may lead with a tile icon.
fn card(prefix: &'static str, lines: Vec<(Option<Lucide>, String)>, cx: &App) -> Div {
    let p = Palette::global(cx);
    let (border, blue, ink) = (p.borda, p.boreal, p.noite);
    v_flex()
        .rounded(px(10.))
        .border_1()
        .border_color(border)
        .bg(p.noite_2)
        .overflow_hidden()
        .text_sm()
        .children(lines.into_iter().enumerate().map(|(n, (icon, line))| {
            let selector = format!("{prefix}: {line}");
            h_flex()
                .gap_3()
                .items_center()
                .px_3()
                .py_2()
                .when(n > 0, |el| el.border_t_1().border_color(border))
                .debug_selector(move || selector)
                .children(icon.map(|icon| {
                    h_flex()
                        .flex_none()
                        .size(px(24.))
                        .justify_center()
                        .rounded(px(6.))
                        .bg(blue)
                        .child(Icon::new(icon).with_size(px(14.)).text_color(ink))
                }))
                .child(div().flex_1().min_w_0().child(line))
        }))
}

fn features_tab(ext: &Installed, cx: &App) -> Div {
    let kinds = features(&ext.manifest);
    if kinds.is_empty() {
        return (div().text_sm().text_color(cx.theme().muted_foreground))
            .child("This extension adds no panels, commands, agents, MCP servers or themes.");
    }
    v_flex()
        .gap_4()
        .children(kinds.into_iter().map(|(kind, names)| {
            (v_flex().gap_2()).child(heading(kind, cx)).child(card(
                "ext-feature",
                names.into_iter().map(|n| (None, n)).collect(),
                cx,
            ))
        }))
}

fn permissions_tab(ext: &Installed, cx: &App) -> Div {
    let selector = format!("ext-permission: {LIMITATION}");
    let lines = match ext.granted.is_empty() {
        true => permissions_text(&ext.granted)
            .into_iter()
            .map(|t| (None, t))
            .collect(),
        false => (ext.granted.iter())
            .map(|p| (Some(permission_icon(p)), permission_text(p)))
            .collect(),
    };
    let p = Palette::global(cx);
    v_flex()
        .gap_2()
        .child(card("ext-permission", lines, cx))
        .child(
            h_flex()
                .gap_2()
                .items_start()
                .text_size(fonts::ui(cx, 12.))
                .text_color(p.tinta_2)
                .debug_selector(move || selector)
                .child(
                    div().flex_none().pt(px(1.)).child(
                        Icon::new(Lucide::TriangleAlert)
                            .with_size(px(13.))
                            .text_color(p.ambar),
                    ),
                )
                .child(div().flex_1().child(LIMITATION)),
        )
}

/// A key and its value, in one cell of the details grid.
fn pair(label: &'static str, value: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .flex_1()
        .min_w_0()
        .gap_3()
        .items_center()
        .text_sm()
        .child(
            div()
                .w(px(88.))
                .flex_none()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().flex_1().min_w_0().truncate().child(value))
}

fn mono(text: String, cx: &App) -> Div {
    (div().min_w_0().truncate().text_xs())
        .font_family(fonts::editor_family(cx))
        .child(text)
}

fn link(id: &'static str, label: &'static str, url: String, cx: &App) -> Stateful<Div> {
    (h_flex()
        .id(id)
        .gap_1()
        .items_center()
        .cursor_pointer()
        .text_sm())
    .text_color(aurora::boreal(cx))
    .child(label)
    .child(Icon::new(Lucide::ExternalLink).with_size(px(11.)))
    .on_click(move |_, _, cx| crate::links::open(url.clone(), None, cx))
}

fn muted(text: &'static str, cx: &App) -> Div {
    (div().px_3().py_2().text_sm())
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

/// Where a listing came from: the user's index, or the official one.
fn index_label(entry: &Entry) -> String {
    (entry.from.as_deref()).map_or("Official index".into(), |from| clamp(from, NAME_CHARS))
}

impl ExtensionsView {
    pub(super) fn page(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let installed = self.store.list();
        let current = self.current(&installed, self.entries());
        // The stage holds it in a plain div: `flex_1` would not stretch it there.
        h_flex()
            .id("extensions")
            .size_full()
            .items_stretch()
            .debug_selector(|| "extensions-page".into())
            .child(self.list_pane(&installed, current.as_ref(), cx))
            .child(self.detail(&installed, current.as_ref(), cx))
    }

    fn select(&mut self, id: ExtId, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.tab = DetailTab::Details;
        cx.notify();
    }

    fn list_pane(
        &self,
        installed: &[Installed],
        current: Option<&ExtId>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let entries = self.entries();
        let query = self.search.read(cx).value();
        let found = |m: &Manifest| {
            let description = m.description.as_deref().unwrap_or_default();
            matches(&query, &[&m.name, m.id.as_str(), description])
        };
        let rows: Vec<_> = (installed.iter().enumerate())
            .filter(|(_, ext)| found(&ext.manifest))
            .collect();
        let is_installed = |id: &ExtId| installed.iter().any(|i| i.manifest.id == *id);
        let listed: Vec<_> = (entries.iter().enumerate())
            .filter(|(_, e)| !is_installed(&e.listing.id))
            .filter(|(_, e)| {
                let l = &e.listing;
                let description = l.description.as_deref().unwrap_or_default();
                matches(&query, &[&l.name, l.id.as_str(), description])
            })
            .collect();
        let listings = match &self.available {
            Available::Loaded(listings) => Some(listings),
            _ => None,
        };
        let searching = !query.trim().is_empty();
        let no_match = |section: &'static str| {
            muted("No extensions match", cx)
                .debug_selector(move || format!("ext-no-match: {section}"))
        };
        let this = cx.weak_entity();
        let more = Button::new("ext-more")
            .ghost()
            .xsmall()
            .icon(Lucide::Ellipsis)
            .tooltip("More actions")
            .dropdown_menu(move |menu, _, _| {
                let (folder, git, index) = (this.clone(), this.clone(), this.clone());
                menu.item(PopupMenuItem::new("Install from folder…").on_click(
                    move |_, window, cx| {
                        folder
                            .update(cx, |this, cx| this.pick_folder(window, cx))
                            .ok();
                    },
                ))
                .item(
                    PopupMenuItem::new("Install from git URL…").on_click(move |_, window, cx| {
                        git.update(cx, |this, cx| this.install_url_dialog(window, cx))
                            .ok();
                    }),
                )
                .item(
                    PopupMenuItem::new("Add index…").on_click(move |_, window, cx| {
                        index
                            .update(cx, |this, cx| this.add_index_dialog(window, cx))
                            .ok();
                    }),
                )
            });
        let on = self.list;
        let counts = [Some(rows.len()), listings.map(|_| listed.len())];
        let label = |name: &str, n: Option<usize>| match n {
            Some(n) => format!("{name} {n}"),
            None => name.to_string(),
        };
        let picker = {
            let this = cx.weak_entity();
            campo::segmented_fill(
                [
                    (
                        "ext-list-installed",
                        label("Installed", counts[0]),
                        on == ListTab::Installed,
                    ),
                    (
                        "ext-list-available",
                        label("Available", counts[1]),
                        on == ListTab::Available,
                    ),
                ],
                move |ix, _, cx| {
                    let tab = [ListTab::Installed, ListTab::Available][ix];
                    this.update(cx, |this, cx| {
                        this.list = tab;
                        cx.notify();
                    })
                    .ok();
                },
                cx,
            )
        };
        let body =
            match on {
                ListTab::Installed => v_flex()
                    .when(self.staging.is_some(), |el| {
                        el.child(muted("Preparing…", cx))
                    })
                    .when(installed.is_empty(), |el| {
                        el.child(muted("No extensions installed", cx))
                    })
                    .when(
                        searching && !installed.is_empty() && rows.is_empty(),
                        |el| el.child(no_match("installed")),
                    )
                    .children(rows.iter().map(|(ix, ext)| {
                        let selected = current == Some(&ext.manifest.id);
                        self.installed_row(*ix, ext, selected, cx)
                    })),
                ListTab::Available => {
                    let errors = listings.map_or(&[][..], |l| &l.errors[..]);
                    let warn = Palette::global(cx).ambar;
                    v_flex()
                        .when(!errors.is_empty(), |el| {
                            el.child(
                                v_flex()
                                    .mx_1()
                                    .mb_1()
                                    .px_3()
                                    .py_2()
                                    .gap_1()
                                    .rounded(px(8.))
                                    .bg(warn.opacity(0.14))
                                    .text_xs()
                                    .text_color(Palette::global(cx).tinta_2)
                                    .children(errors.iter().map(|e| {
                                        div().truncate().child(clamp(e, DESCRIPTION_CHARS))
                                    })),
                            )
                        })
                        .when(listings.is_none(), |el| {
                            el.child(muted("Loading extensions…", cx))
                        })
                        .when(listings.is_some_and(|l| l.entries.is_empty()), |el| {
                            el.child(muted("No extensions listed", cx))
                        })
                        .when(listings.is_some_and(|l| !l.entries.is_empty()), |el| {
                            el.when(searching && listed.is_empty(), |el| {
                                el.child(no_match("available"))
                            })
                        })
                        .children(listed.iter().map(|(ix, entry)| {
                            let selected = current == Some(&entry.listing.id);
                            self.listing_row(*ix, entry, selected, cx)
                        }))
                }
            };
        v_flex()
            .w(px(340.))
            .flex_none()
            .min_h_0()
            .border_r_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .px_4()
                    .pt_4()
                    .pb_2()
                    .gap_1()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(fonts::ui(cx, 17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Extensions"),
                    )
                    .child(more)
                    .child(
                        Button::new("ext-refresh")
                            .ghost()
                            .xsmall()
                            .icon(Lucide::RefreshCw)
                            .tooltip("Refresh")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh(cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .px_4()
                    .pb_2()
                    .gap_2()
                    .child(campo::field(
                        Input::new(&self.search).small().prefix(
                            Icon::new(Lucide::Search)
                                .with_size(px(14.))
                                .text_color(theme.muted_foreground),
                        ),
                        false,
                        cx,
                    ))
                    .child(picker),
            )
            .child(
                div()
                    .id("ext-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_3()
                    .child(body),
            )
    }

    /// Tile, name and one line of description, then its state and actions at the right.
    fn row(
        &self,
        id: ElementId,
        selected: bool,
        (ext, name, description, icon): (&ExtId, &str, Option<&str>, Option<Lucide>),
        trail: Div,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let select = ext.clone();
        aurora::tab(selected, cx)
            .id(id)
            .w_full()
            .min_h(px(52.))
            .gap_3()
            .px_2()
            .py_1()
            .rounded(px(8.))
            .items_center()
            .child(monogram(ext, name, icon, 32., cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(clamp(name, NAME_CHARS)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(clamp(description.unwrap_or_default(), DESCRIPTION_CHARS)),
                    ),
            )
            .child(trail)
            .on_click(cx.listener(move |this, _, _, cx| this.select(select.clone(), cx)))
            .test_support()
    }

    /// Its state, an Update when an index lists another version, and the Manage menu.
    fn installed_row(
        &self,
        ix: usize,
        ext: &Installed,
        selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let m = &ext.manifest;
        let status = row_status(ext.enabled, self.host.read(cx).status(&m.id));
        let update = listed_update(ext, self.entries()).map(|listing| {
            let listing = listing.clone();
            campo::button(Button::new(("ext-update", ix)).xsmall().label("Update"), cx).on_click(
                cx.listener(move |this, _, window, cx| this.install_listing(&listing, window, cx)),
            )
        });
        let (this, id, enabled) = (cx.weak_entity(), m.id.clone(), ext.enabled);
        let manage = Button::new(("ext-manage", ix))
            .ghost()
            .xsmall()
            .icon(Lucide::Ellipsis)
            .tooltip(format!("Manage {}", clamp(&m.name, NAME_CHARS)))
            .dropdown_menu(move |menu, _, _| {
                let (toggle, remove) = (this.clone(), this.clone());
                let (on, off) = (id.clone(), id.clone());
                let label = if enabled { "Disable" } else { "Enable" };
                menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    (toggle.update(cx, |this, cx| this.set_enabled(&on, !enabled, window, cx)))
                        .ok();
                }))
                .item(
                    PopupMenuItem::new("Uninstall…").on_click(move |_, window, cx| {
                        remove
                            .update(cx, |this, cx| this.confirm_uninstall(&off, window, cx))
                            .ok();
                    }),
                )
            });
        let trail = (h_flex().flex_none().gap_2().items_center())
            .child(status_line(&status, cx))
            .children(update)
            .child(manage);
        let fields = (&m.id, &*m.name, m.description.as_deref(), panel_icon(m));
        self.row(("ext-row", ix).into(), selected, fields, trail, cx)
    }

    /// A listing that is not installed: Install, or why it cannot be.
    fn listing_row(
        &self,
        ix: usize,
        entry: &Entry,
        selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let l = &entry.listing;
        let trail = h_flex().flex_none().gap_2().items_center();
        let trail = match l.package() {
            Some(_) => {
                let listing = l.clone();
                trail.child(
                    campo::button(
                        Button::new(("ext-available", ix)).xsmall().label("Install"),
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.install_listing(&listing, window, cx)
                    })),
                )
            }
            None => trail.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Not on this platform"),
            ),
        };
        let fields = (&l.id, &*l.name, l.description.as_deref(), None);
        self.row(("ext-listing", ix).into(), selected, fields, trail, cx)
    }

    fn detail(
        &self,
        installed: &[Installed],
        current: Option<&ExtId>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let subject = current.and_then(|id| {
            let mut installed = installed.iter().enumerate();
            match installed.find(|(_, i)| i.manifest.id == *id) {
                Some((ix, ext)) => Some(Subject::Installed(ix, ext)),
                None => listing_for(id, self.entries()).map(Subject::Listed),
            }
        });
        let Some(subject) = subject else {
            return (v_flex().flex_1().items_center().justify_center())
                .text_color(cx.theme().muted_foreground)
                .debug_selector(|| "ext-empty-detail".into())
                .child("Select an extension")
                .into_any_element();
        };
        let (id, tab) = match subject {
            Subject::Installed(_, ext) => (ext.manifest.id.clone(), self.tab),
            Subject::Listed(entry) => (entry.listing.id.clone(), DetailTab::Details),
        };
        let selector = format!("ext-detail: {}", id.as_str());
        v_flex()
            .id("ext-detail")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .gap_4()
            .p_6()
            .debug_selector(move || selector)
            .child(self.hero(&subject, cx))
            .children(self.problem(&subject, cx))
            .child(self.meta(&subject, cx))
            .children(self.rail_toggle(&subject, cx))
            .child(self.tabs(&subject, tab, cx))
            .child(match (tab, &subject) {
                (DetailTab::Features, Subject::Installed(_, ext)) => {
                    features_tab(ext, cx).into_any_element()
                }
                (DetailTab::Permissions, Subject::Installed(_, ext)) => {
                    permissions_tab(ext, cx).into_any_element()
                }
                _ => self.details(&subject, cx).into_any_element(),
            })
            .into_any_element()
    }

    /// The facts, two to a row: Identifier and Version, API version and Index, Repository and
    /// Releases (when known), then the Folder or the platforms across.
    fn meta(&self, subject: &Subject, cx: &Context<Self>) -> impl IntoElement + use<> {
        let entries = self.entries();
        let (id, version, api, entry, folder) = match subject {
            Subject::Installed(_, ext) => {
                let m = &ext.manifest;
                let update = listed_update(ext, entries).map(|l| {
                    let to = format!(" → {}", clamp(&l.version, NAME_CHARS));
                    div().text_color(aurora::boreal(cx)).child(to)
                });
                let version = (h_flex().text_sm())
                    .child(clamp(&m.version, NAME_CHARS))
                    .children(update)
                    .into_any_element();
                let api = m.api.map_or("1.0".into(), |(a, b)| format!("{a}.{b}"));
                (
                    &m.id,
                    version,
                    api,
                    listing_for(&m.id, entries),
                    Some(ext.dir.display().to_string()),
                )
            }
            Subject::Listed(entry) => {
                let l = &entry.listing;
                let version = div()
                    .child(clamp(&l.version, NAME_CHARS))
                    .into_any_element();
                (&l.id, version, String::new(), Some(*entry), None)
            }
        };
        let index = match (entry, subject) {
            (Some(e), _) => index_label(e),
            (None, _) => "Not listed".into(),
        };
        let repository = (entry.and_then(|e| e.listing.repository.clone()))
            .filter(|url| wai_ext::index::https_url(url));
        let releases = repository.as_deref().and_then(releases_url);
        let installed = matches!(subject, Subject::Installed(..));
        let row = || h_flex().gap_6().items_center().min_h(px(24.));
        v_flex()
            .gap_1()
            .child(
                row()
                    .child(pair(
                        "Identifier",
                        mono(clamp(id.as_str(), NAME_CHARS), cx),
                        cx,
                    ))
                    .child(pair("Version", version, cx)),
            )
            .child(
                row()
                    .when(installed, |el| el.child(pair("API version", api, cx)))
                    .child(pair("Index", index, cx))
                    .when(!installed, |el| el.child(div().flex_1())),
            )
            .when(repository.is_some(), |el| {
                el.child(
                    row()
                        .child(pair(
                            "Repository",
                            link(
                                "ext-link-repository",
                                "Repository",
                                repository.clone().unwrap_or_default(),
                                cx,
                            ),
                            cx,
                        ))
                        .child(match releases {
                            Some(url) => pair(
                                "Releases",
                                link("ext-link-releases", "Releases", url, cx),
                                cx,
                            ),
                            None => div().flex_1(),
                        }),
                )
            })
            .children(folder.map(|folder| row().child(pair("Folder", mono(folder, cx), cx))))
            .when_some(
                match subject {
                    Subject::Listed(entry) => {
                        Some(entry.listing.packages.keys().cloned().collect())
                    }
                    _ => None,
                },
                |el, keys: Vec<String>| {
                    el.child(
                        row().child(pair(
                            "Platforms",
                            div().text_color(cx.theme().muted_foreground).child(
                                keys.iter()
                                    .map(|k| platform_label(k))
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            ),
                            cx,
                        )),
                    )
                },
            )
    }

    /// The name, its one line, and the actions at the right: Update, Enable or Disable,
    /// Uninstall (grey with a red label).
    fn hero(&self, subject: &Subject, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let entries = self.entries();
        let (id, name, description, icon) = match subject {
            Subject::Installed(_, ext) => {
                let m = &ext.manifest;
                (&m.id, &m.name, m.description.as_deref(), panel_icon(m))
            }
            Subject::Listed(entry) => {
                let l = &entry.listing;
                (&l.id, &l.name, l.description.as_deref(), None)
            }
        };
        let update = match subject {
            Subject::Installed(_, ext) => listed_update(ext, entries),
            Subject::Listed(..) => None,
        };
        let actions = match subject {
            Subject::Installed(ix, ext) => {
                let (ix, enabled) = (*ix, ext.enabled);
                let (toggle, remove) = (ext.manifest.id.clone(), ext.manifest.id.clone());
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .justify_end()
                    .children(update.map(|listing| {
                        let label = format!("Update to {}", clamp(&listing.version, NAME_CHARS));
                        let listing = listing.clone();
                        campo::primary(
                            Button::new("ext-update-detail")
                                .small()
                                .icon(Lucide::Download)
                                .label(label),
                            cx,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.install_listing(&listing, window, cx),
                        ))
                    }))
                    .child(
                        campo::button(
                            Button::new(("ext-enabled", ix)).small().label(if enabled {
                                "Disable"
                            } else {
                                "Enable"
                            }),
                            cx,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.set_enabled(&toggle, !enabled, window, cx)
                            },
                        )),
                    )
                    .child(
                        campo::danger(
                            Button::new(("ext-uninstall", ix))
                                .small()
                                .label("Uninstall…"),
                            cx,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.confirm_uninstall(&remove, window, cx),
                        )),
                    )
            }
            Subject::Listed(entry) => {
                let action = match entry.listing.package() {
                    Some(_) => {
                        let listing = entry.listing.clone();
                        campo::primary(
                            Button::new("ext-install")
                                .small()
                                .icon(Lucide::Download)
                                .label("Install"),
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.install_listing(&listing, window, cx)
                        }))
                        .into_any_element()
                    }
                    None => div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("Not available for this platform")
                        .into_any_element(),
                };
                h_flex().gap_2().items_center().justify_end().child(action)
            }
        };
        h_flex()
            .gap_4()
            .items_center()
            .child(monogram(id, name, icon, 64., cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(fonts::ui(cx, 22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(clamp(name, NAME_CHARS)),
                    )
                    .children(description.map(|d| {
                        (div()
                            .text_size(fonts::ui(cx, 13.))
                            .text_color(theme.muted_foreground))
                        .child(clamp(d, DESCRIPTION_CHARS))
                    })),
            )
            .child(div().max_w(px(260.)).child(actions))
    }

    /// A crash or failure: the tail of its log, Restart and Copy Log.
    fn problem(&self, subject: &Subject, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let Subject::Installed(ix, ext) = subject else {
            return None;
        };
        let (title, text) =
            match row_status(ext.enabled, self.host.read(cx).status(&ext.manifest.id)) {
                RowStatus::Failed(error) => ("Failed", error),
                RowStatus::Crashed(tail) => ("Crashed", tail),
                _ => return None,
            };
        let (id, ix) = (ext.manifest.id.clone(), *ix);
        let text = clamp(&text, DESCRIPTION_CHARS);
        let copied = text.clone();
        let p = Palette::global(cx);
        Some(
            campo::card(cx)
                .id("ext-problem")
                .flex()
                .flex_col()
                .gap_2()
                .px_4()
                .py_3()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(
                            Icon::new(Lucide::CircleX)
                                .with_size(px(14.))
                                .text_color(p.erro),
                        )
                        .child(title),
                )
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .bg(campo::recessed(cx))
                        .text_xs()
                        .font_family(fonts::editor_family(cx))
                        .child(text),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            campo::button(
                                Button::new(("ext-restart", ix))
                                    .small()
                                    .icon(Lucide::RotateCw)
                                    .label("Restart"),
                                cx,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.restart(&id, cx))),
                        )
                        .child(
                            campo::button(
                                Button::new(("ext-copy-log", ix))
                                    .small()
                                    .ghost()
                                    .icon(Lucide::Copy)
                                    .label("Copy Log"),
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                            }),
                        ),
                ),
        )
    }

    /// "Show <name>'s panel in the sidebar bar": whether the rail keeps its panels. The rest are
    /// under More.
    fn rail_toggle(
        &self,
        subject: &Subject,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let Subject::Installed(ix, ext) = subject else {
            return None;
        };
        let m = &ext.manifest;
        let keys: Vec<String> = (m.contributes.panels.iter())
            .filter(|p| !p.location.docked())
            .map(|p| format!("{}/{}", m.id.as_str(), p.id))
            .collect();
        if keys.is_empty() {
            return None;
        }
        let shown = keys.iter().all(|k| !self.hidden.contains(k));
        let noun = if keys.len() == 1 { "panel" } else { "panels" };
        let label = format!(
            "Show {}'s {noun} in the sidebar bar",
            clamp(&m.name, NAME_CHARS)
        );
        Some(
            Checkbox::new(("ext-rail", *ix))
                .label(label)
                .checked(shown)
                .on_click(
                    cx.listener(move |_, _: &bool, _, cx| {
                        cx.emit(ToggleRail(keys.clone(), !shown))
                    }),
                ),
        )
    }

    /// Details, Features, Permissions; a listing has only Details.
    fn tabs(
        &self,
        subject: &Subject,
        tab: DetailTab,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        let all = [
            DetailTab::Details,
            DetailTab::Features,
            DetailTab::Permissions,
        ];
        let tabs = [
            ("ext-tab-details", "Details", tab == DetailTab::Details),
            ("ext-tab-features", "Features", tab == DetailTab::Features),
            (
                "ext-tab-permissions",
                "Permissions",
                tab == DetailTab::Permissions,
            ),
        ];
        let pick = move |ix: usize, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.tab = all[ix];
                cx.notify();
            })
            .ok();
        };
        let bar = match subject {
            Subject::Installed(..) => campo::segmented(tabs, pick, cx),
            Subject::Listed(..) => {
                let [details, ..] = tabs;
                campo::segmented([details], pick, cx)
            }
        };
        v_flex().child(bar.w_full())
    }

    /// About, and the Claude Code plugins to install in the terminal.
    fn details(&self, subject: &Subject, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (description, ext) = match subject {
            Subject::Installed(_, ext) => (ext.manifest.description.as_deref(), Some(*ext)),
            Subject::Listed(entry) => (entry.listing.description.as_deref(), None),
        };
        let plugins: Vec<_> = ext
            .filter(|ext| ext.enabled)
            .map(|ext| self.plugin_rows(ext, cx))
            .unwrap_or_default();
        let requirements = ext.map(|ext| self.requirement_rows(ext, cx));
        let requirements = requirements.unwrap_or_default();
        v_flex()
            .gap_4()
            .child(v_flex().gap_1().child(heading("About", cx)).child(
                div().text_sm().text_color(theme.foreground).child(
                    description.map_or("No description.".into(), |d| clamp(d, DESCRIPTION_CHARS)),
                ),
            ))
            .when(!plugins.is_empty(), |el| {
                el.child(
                    v_flex()
                        .gap_1()
                        .child(heading("Claude Code plugins", cx))
                        .children(plugins),
                )
            })
            .when(!requirements.is_empty(), |el| {
                el.child(
                    v_flex()
                        .gap_1()
                        .child(heading("Requirements", cx))
                        .children(requirements),
                )
            })
            .when(ext.is_none(), |el| {
                el.child(div().text_xs().text_color(theme.muted_foreground).child(
                    "Permissions and features are listed when you install: wai downloads the \
                     package and shows what it asks for before anything runs.",
                ))
            })
    }

    /// What the manifest says the extension needs on this Mac, found or missing: a program on
    /// PATH, an app in `/Applications`.
    // ponytail: probed on every render (a few stats); cache if the page ever gets heavy.
    fn requirement_rows(&self, ext: &Installed, cx: &Context<Self>) -> Vec<Div> {
        let theme = cx.theme();
        (ext.manifest.requires.probe().into_iter())
            .map(|r| {
                let (tone, word) = match r.found {
                    Some(_) => (Tone::Success, "Found"),
                    None => (Tone::Danger, "Missing"),
                };
                let kind = if r.app { "App" } else { "Command" };
                let place = r.found.map(|p| clamp(&p.display().to_string(), PATH_CHARS));
                h_flex()
                    .gap_2()
                    .py_1()
                    .items_center()
                    .text_sm()
                    .child(div().flex_none().child(clamp(&r.name, NAME_CHARS)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(place.unwrap_or_else(|| kind.to_string())),
                    )
                    .child(campo::badge(word.to_string(), tone, cx))
            })
            .collect()
    }

    /// Required plugins, then suggested ones. Never installed silently: typed into the
    /// terminal, and the user presses Enter.
    fn plugin_rows(&self, ext: &Installed, cx: &Context<Self>) -> Vec<Div> {
        let theme = cx.theme();
        let m = &ext.manifest;
        let required = (m.requires.claude_plugins.iter()).map(|p| {
            let line = Some(claude_plugins::terminal_line(p));
            (clamp(&p.name, NAME_CHARS), "Required", line)
        });
        let suggested = (m.contributes.claude_plugins.iter())
            .map(|name| (clamp(name, NAME_CHARS), "Suggested", plugin_install(name)));
        (required.chain(suggested).take(PLUGINS_SHOWN).enumerate())
            .map(|(p, (name, kind, command))| {
                let id = ElementId::Name(format!("ext-plugin:{}:{p}", m.id.as_str()).into());
                let row = h_flex()
                    .gap_2()
                    .py_1()
                    .items_center()
                    .text_sm()
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(kind),
                    );
                match command {
                    Some(command) => row.child(
                        Button::new(id)
                            .xsmall()
                            .label("Install in terminal")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(InstallPlugin(command.clone()))
                            })),
                    ),
                    None => row.child(
                        div()
                            .text_xs()
                            .text_color(theme.danger)
                            .child("Invalid name"),
                    ),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use wai_ext::index::Package;
    use wai_ext::parse_manifest;

    use std::prelude::v1::test; // not gpui_kit's, which `super::*` brings in

    use super::*;

    fn manifest(text: &str) -> Manifest {
        parse_manifest(text, Path::new("/x")).unwrap()
    }

    fn installed(version: &str) -> Installed {
        let text = format!("id = \"s\"\nname = \"S\"\nversion = \"{version}\"\n");
        Installed {
            manifest: manifest(&text),
            dir: "/x/s".into(),
            data: "/x/data/s".into(),
            enabled: true,
            granted: vec![],
        }
    }

    fn listed(id: &str, version: &str, platform: Option<&str>) -> Entry {
        let package = Package {
            url: "https://example.com/s.tar.gz".into(),
            sha256: "0".repeat(64),
        };
        let packages = platform.map(|p| (p.to_string(), package)).into_iter();
        Entry {
            listing: Listing {
                id: ExtId::new(id).unwrap(),
                name: id.into(),
                version: version.into(),
                description: None,
                repository: None,
                packages: packages.collect::<BTreeMap<_, _>>(),
            },
            from: None,
        }
    }

    #[test]
    fn status_labels() {
        use ExtStatus::*;
        assert_eq!(row_status(false, Some(&Ready)).label(), "Disabled");
        assert_eq!(row_status(true, Some(&Ready)).label(), "Running");
        assert_eq!(row_status(true, Some(&Starting)).label(), "Starting");
        assert_eq!(row_status(true, None).label(), "Enabled");
        let crashed = row_status(true, Some(&Crashed("boom".into())));
        assert_eq!(crashed, RowStatus::Crashed("boom".into()));
        assert_eq!(crashed.label(), "Crashed");
        let failed = row_status(true, Some(&Failed("nope".into())));
        assert_eq!(failed, RowStatus::Failed("nope".into()));
        assert_eq!(failed.label(), "Failed");
    }

    #[test]
    fn links_and_labels() {
        assert_eq!(
            releases_url("https://github.com/o/r/").as_deref(),
            Some("https://github.com/o/r/releases")
        );
        assert_eq!(releases_url("https://github.com/o"), None);
        assert_eq!(releases_url("https://gitlab.com/o/r"), None);
        assert_eq!(platform_label("darwin-arm64"), "macOS arm64");
        assert_eq!(platform_label("darwin-x64"), "macOS x64");
        assert_eq!(platform_label("linux-x64"), "Linux x64");
        assert_eq!(platform_label("windows-x64"), "Windows x64");
        assert_eq!(platform_label("any"), "Any");
        assert!(matches("", &["x"]));
        assert!(matches(" USa ", &["wai-usage", "Usage"]));
        assert!(!matches("zzz", &["Usage", "wai-usage"]));
        assert_eq!(tint("wai-usage"), tint("wai-usage"));
        assert!((0..50).all(|n| tint(&format!("ext-{n}")) < 6));
        assert_ne!(tint("a"), tint("b"));
    }

    #[test]
    fn features_group_by_kind() {
        let m = manifest(
            "id = \"s\"\nname = \"S\"\nversion = \"1\"\npermissions = [\"panels\", \"process\"]\n\
             [process]\ncommand = \"bin/run\"\n\
             [[contributes.commands]]\nid = \"go\"\ntitle = \"Go now\"\nprompt = \"go\"\n\
             [[contributes.panels]]\nid = \"p\"\ntitle = \"Pet\"\n\
             [[contributes.mcp_servers]]\nname = \"playwright\"\ncommand = \"npx\"\n",
        );
        let kinds = features(&m);
        assert_eq!(
            kinds,
            vec![
                ("Panels", vec!["Pet".to_string()]),
                ("Commands", vec!["Go now".to_string()]),
                ("MCP servers", vec!["playwright".to_string()]),
            ]
        );
        assert!(features(&installed("1").manifest).is_empty());
    }

    #[test]
    fn update_needs_another_listed_version() {
        let ext = installed("1.0.0");
        let same = [listed("s", "1.0.0", Some("any"))];
        assert!(listed_update(&ext, &same).is_none());
        let other_id = [listed("t", "2.0.0", Some("any"))];
        assert!(listed_update(&ext, &other_id).is_none());
        let no_package = [listed("s", "2.0.0", None)];
        assert!(listed_update(&ext, &no_package).is_none());
        let newer = [
            listed("t", "1.0.0", Some("any")),
            listed("s", "1.1.0", Some("any")),
        ];
        assert_eq!(
            listed_update(&ext, &newer).map(|l| l.version.as_str()),
            Some("1.1.0")
        );
        assert_eq!(
            listing_for(&ext.manifest.id, &newer).map(|e| e.listing.version.as_str()),
            Some("1.1.0")
        );
    }
}
