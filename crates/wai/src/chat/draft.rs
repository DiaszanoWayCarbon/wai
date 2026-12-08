use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wai_settings::{SeenModel, SeenModes, agent_label, builtin, canonical, shown};

use super::composer;
use super::input::{
    Message, attach_button, insert_files, joined, paste_into, pick_paths, send_button, token_pill,
    trimmed,
};
use super::mentions::{self, Mentions};
use super::view::ChatSession;
use crate::appearance::fonts;
use crate::aurora;
use crate::campo;
use crate::git::{self, Repo};
use crate::workspace::{Dragged, DraggedSession, START_KEY};

pub enum DraftEvent {
    Send,
    Changed,
}

/// What the workspace tells a draft for its menus; `Workspace::draft_data` builds it.
#[derive(Clone, Default)]
pub struct DraftData {
    /// The project, the open sessions' folders and History's, without duplicates.
    pub known: Vec<PathBuf>,
    /// Agent ids in the menu's order.
    pub agents: Vec<String>,
    /// Agent id -> its command, for the installed check.
    pub commands: BTreeMap<String, String>,
    /// Agent id -> the models its last session offered.
    pub models: BTreeMap<String, Vec<SeenModel>>,
    /// Agent id -> the model Settings starts it with.
    pub default_models: BTreeMap<String, String>,
    /// Agent id -> the modes its last session reported, and the one it was in.
    pub modes: BTreeMap<String, SeenModes>,
    /// Agent id -> the model its last draft sent with.
    pub last_models: BTreeMap<String, String>,
    /// Repository root -> the base its last worktree draft sent from.
    pub last_bases: BTreeMap<PathBuf, String>,
}

impl DraftData {
    fn start_model(&self, agent: &str) -> Option<String> {
        let last = self.last_models.get(agent);
        last.or_else(|| self.default_models.get(agent)).cloned()
    }

    fn start_mode(&self, agent: &str) -> Option<String> {
        self.modes.get(agent)?.current.clone()
    }

    fn base(&self, repo: &Repo) -> String {
        let last = self.last_bases.get(&repo.root);
        last.unwrap_or(&repo.default).clone()
    }
}

const OPEN_FOLDER: &str = "\0open-folder";
const CLONE: &str = "\0clone";
const FOOTER: &str = "\0footer";
const CURRENT: &str = "\0current";
const LOCAL: &str = "local";
const WORKTREE: &str = "worktree";

#[derive(Clone)]
enum Lead {
    None,
    Folder,
    Glyph(&'static str, Hsla),
    Icon(gpui_kit::assets::IconName),
}

/// A row of any of the three menus.
#[derive(Clone)]
struct Pick {
    value: String,
    title: SharedString,
    detail: Option<SharedString>,
    lead: Lead,
    tag: Option<&'static str>,
    /// What the closed chip reads, when it differs from the row's title.
    chip: Option<SharedString>,
    /// An `ambar` pill beside the chip's text.
    count: Option<usize>,
    disabled: bool,
    tones: Tones,
}

/// The palette colors a row draws with; a menu has no `cx` when it draws its closed chip.
#[derive(Clone, Copy)]
struct Tones {
    ambar: Hsla,
    nevoa: Hsla,
    /// The chat's 12 px and 11.5 px text.
    small: Pixels,
    count: Pixels,
}

impl Tones {
    fn of(cx: &App) -> Self {
        Self {
            ambar: aurora::ambar(cx),
            nevoa: aurora::nevoa(cx),
            small: fonts::chat(cx, 12.),
            count: fonts::chat(cx, 12.),
        }
    }

    fn on(self, mut items: Vec<Pick>) -> Vec<Pick> {
        for item in &mut items {
            item.tones = self;
        }
        items
    }
}

impl Pick {
    fn new(value: impl Into<String>, title: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            title: title.into(),
            detail: None,
            lead: Lead::None,
            tag: None,
            chip: None,
            count: None,
            disabled: false,
            tones: Tones {
                ambar: gpui_kit::transparent_black(),
                nevoa: gpui_kit::transparent_black(),
                small: px(0.),
                count: px(0.),
            },
        }
    }

    fn section(text: &str) -> Self {
        Self {
            disabled: true,
            ..Self::new(format!("\0{text}"), text.to_string())
        }
    }

    fn footer(text: String) -> Self {
        Self {
            disabled: true,
            ..Self::new(FOOTER, text)
        }
    }

    fn folder(path: &Path) -> Self {
        let name = path
            .file_name()
            .map_or_else(|| shown(path), |name| name.to_string_lossy().into_owned());
        Self {
            detail: path.parent().map(|parent| shown(parent).into()),
            lead: Lead::Folder,
            ..Self::new(path.to_string_lossy(), name)
        }
    }

    fn row(&self, full: bool) -> Div {
        let row = h_flex().gap_2().items_center().min_w_0();
        let row = match self.lead {
            Lead::Folder => row.child(Icon::new(IconName::Folder).with_size(px(12.))),
            Lead::Glyph(glyph, color) => row.child(div().text_color(color).child(glyph)),
            Lead::Icon(icon) => row.child(Icon::new(icon).with_size(px(12.))),
            Lead::None => row,
        };
        let title = match (full, &self.chip) {
            (false, Some(chip)) => chip.clone(),
            _ => self.title.clone(),
        };
        let row = row.child(div().truncate().child(title));
        if !full {
            return row.when_some(self.count, |el, count| {
                let pill = div()
                    .px(px(6.))
                    .rounded_full()
                    .text_size(self.tones.count)
                    .text_color(self.tones.ambar)
                    .bg(self.tones.ambar.opacity(0.12))
                    .child(count.to_string());
                el.child(pill)
            });
        }
        row.when(self.disabled, |el| {
            el.text_size(self.tones.small).text_color(self.tones.nevoa)
        })
        .when_some(self.detail.clone(), |el, detail| {
            let text = div()
                .truncate()
                .text_size(self.tones.small)
                .text_color(self.tones.nevoa);
            el.child(text.child(detail))
        })
        .when_some(self.tag, |el, tag| {
            el.child(
                div()
                    .text_size(self.tones.small)
                    .text_color(self.tones.nevoa)
                    .child(tag),
            )
        })
    }
}

impl SelectItem for Pick {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.row(false).into_any_element())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.row(true)
    }

    fn value(&self) -> &String {
        &self.value
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        let detail = self.detail.as_deref().unwrap_or_default();
        self.title.to_lowercase().contains(&query) || detail.to_lowercase().contains(&query)
    }

    fn disabled(&self) -> bool {
        self.disabled
    }
}

// `Vec` ignores the search box; `SearchableVec` filters with `Pick::matches`.
type Picks = SearchableVec<Pick>;
type Menu = Entity<SelectState<Picks>>;

/// The agent's mark, as the mockup draws it; an agent without one shows none.
fn glyph(agent: &str, cx: &App) -> Lead {
    match agent {
        "claude" => Lead::Glyph("✳", aurora::brasa(cx)),
        "codex" => Lead::Glyph("◎", aurora::tinta_2(cx)),
        "copilot" => Lead::Glyph("◉", aurora::ceu(cx)),
        "antigravity" => Lead::Glyph("▲", aurora::tile_pink(cx)),
        _ => Lead::None,
    }
}

/// A session that has not started: where, with whom, and what to ask. Nothing runs until Send.
pub struct DraftView {
    pub agent: String,
    pub folder: PathBuf,
    pub model: Option<String>,
    pub mode: Option<String>,
    /// The folder's repository; `None` while it is read, or when the folder is not one.
    pub(crate) repo: Option<Repo>,
    /// A `read_repo` is running.
    pub(crate) reading: bool,
    /// Work in a new worktree instead of the folder itself.
    pub(crate) worktree: bool,
    /// Local: the branch to check out (`None` stays on the current one). Worktree: the base.
    pub(crate) branch: Option<String>,
    pub notice: Option<String>,
    /// The URL being cloned.
    pub(crate) cloning: Option<String>,
    /// The chat of a send in flight: the draft shows it until the session starts.
    pub starting: Option<Entity<ChatSession>>,
    pub(super) input: Entity<TextareaState>,
    /// The `@` menu over the prompt box.
    mentions: Entity<Mentions>,
    /// A worktree is being created for this draft: the next send waits for it to be recorded.
    pub(crate) creating: bool,
    pub(crate) data: DraftData,
    /// Agent id -> its program is on PATH; empty until the check ends.
    installed: HashMap<String, bool>,
    show_install: bool,
    /// The prompt box's row width last frame: whether its prompt panels fit.
    prompt_width: Pixels,
    folders: Menu,
    agents: Menu,
    models: Menu,
    modes: Menu,
    places: Menu,
    branches: Menu,
    _read: Option<Task<()>>,
    /// The menus' items and selections are rebuilt at the next frame (it has the window).
    menus_stale: bool,
    _check: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DraftEvent> for DraftView {}

impl DraftView {
    pub(crate) fn prompt_typed(&self, cx: &App) -> bool {
        !self.input.read(cx).value().is_empty()
    }

    pub fn new(
        agent: String,
        folder: PathBuf,
        data: DraftData,
        prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx)
                .auto_grow(3, 12)
                .placeholder("Pitch your idea");
            input.set_submit_on_enter(true, cx);
            if let Some(prompt) = prompt {
                input.set_value(prompt, window, cx);
            }
            input
        });
        let menu = |searchable, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                SelectState::new(Picks::from(Vec::new()), None, window, cx).searchable(searchable)
            })
        };
        let (folders, agents, models) = (
            menu(true, window, cx),
            menu(false, window, cx),
            menu(false, window, cx),
        );
        let (places, branches) = (menu(false, window, cx), menu(true, window, cx));
        let modes = menu(false, window, cx);
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
                match event {
                    // Shift+Enter inserted a newline already.
                    InputEvent::PressEnter { shift: false, .. } => cx.emit(DraftEvent::Send),
                    InputEvent::Change => {
                        composer::set_typing(cx.entity_id(), this.prompt_typed(cx), cx);
                        this.mentions
                            .update(cx, |m, cx| m.changed(&this.folder, cx));
                        cx.emit(DraftEvent::Changed);
                    }
                    _ => {}
                }
            }),
            cx.subscribe_in(
                &folders,
                window,
                |this, _, event: &SelectEvent<Picks>, window, cx| {
                    let SelectEvent::Confirm(Some(value)) = event else {
                        return;
                    };
                    match value.as_str() {
                        OPEN_FOLDER => this.open_folder(cx),
                        CLONE => this.clone_dialog(window, cx),
                        _ => this.set_folder(PathBuf::from(value), cx),
                    }
                },
            ),
            cx.subscribe(&agents, |this, _, event: &SelectEvent<Picks>, cx| {
                if let SelectEvent::Confirm(Some(agent)) = event {
                    this.set_agent(agent.clone(), cx);
                }
            }),
            cx.subscribe(&places, |this, _, event: &SelectEvent<Picks>, cx| {
                if let SelectEvent::Confirm(Some(place)) = event {
                    this.set_worktree(place == WORKTREE, cx);
                }
            }),
            cx.subscribe(&branches, |this, _, event: &SelectEvent<Picks>, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                let current = this.repo.as_ref().and_then(|r| r.current.as_ref());
                let stay = value == CURRENT || (!this.worktree && Some(value) == current);
                this.set_branch((!stay).then(|| value.clone()), cx);
            }),
            cx.subscribe(&models, |this, _, event: &SelectEvent<Picks>, cx| {
                if let SelectEvent::Confirm(Some(model)) = event {
                    this.set_model(Some(model.clone()), cx);
                }
            }),
            cx.subscribe(&modes, |this, _, event: &SelectEvent<Picks>, cx| {
                if let SelectEvent::Confirm(Some(mode)) = event {
                    this.set_mode(Some(mode.clone()), cx);
                }
            }),
        ];
        let mut this = Self {
            model: data.start_model(&agent),
            mode: data.start_mode(&agent),
            agent,
            folder,
            repo: None,
            reading: false,
            worktree: false,
            branch: None,
            notice: None,
            cloning: None,
            starting: None,
            mentions: cx.new(|_| Mentions::new(input.clone())),
            input,
            creating: false,
            data,
            installed: HashMap::new(),
            show_install: false,
            prompt_width: px(0.),
            folders,
            agents,
            models,
            modes,
            places,
            branches,
            _read: None,
            menus_stale: true,
            _check: None,
            _subscriptions: subscriptions,
        };
        this.check_installed(cx);
        this.read_repo(cx);
        this
    }

    /// New menu data; the installed check runs again.
    pub fn set_data(&mut self, data: DraftData, cx: &mut Context<Self>) {
        self.data = data;
        if self.mode.is_none() {
            self.mode = self.data.start_mode(&self.agent);
        }
        self.menus_stale = true;
        self.check_installed(cx);
        cx.notify();
    }

    /// Where the session will work. The workspace's project does not follow.
    pub fn set_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let folder = canonical(&folder);
        self.menus_stale = true;
        if folder != self.folder {
            self.folder = folder;
            self.read_repo(cx);
            cx.emit(DraftEvent::Changed);
        }
        cx.notify();
    }

    /// Reads the folder's repository off the UI thread; the chips wait for it.
    pub fn read_repo(&mut self, cx: &mut Context<Self>) {
        self.repo = None;
        self.reading = true;
        self.menus_stale = true;
        let folder = self.folder.clone();
        let read = cx.background_spawn(async move { git::repo(&folder) });
        // A newer read replaces this one: dropping the task cancels it.
        self._read = Some(cx.spawn(async move |this, cx| {
            let repo = read.await;
            this.update(cx, |this, cx| {
                this.reading = false;
                this.menus_stale = true;
                let blocked = repo
                    .as_ref()
                    .is_none_or(|r| git::worktree_blocked(r).is_some());
                if blocked {
                    this.worktree = false;
                }
                this.branch = match &repo {
                    Some(repo) if this.worktree => Some(this.data.base(repo)),
                    _ => None,
                };
                this.repo = repo;
                cx.emit(DraftEvent::Changed);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Why New worktree is off in this folder.
    pub fn worktree_blocked(&self) -> Option<&'static str> {
        self.repo.as_ref().and_then(git::worktree_blocked)
    }

    /// Refused while the repository is unknown or blocks worktrees.
    pub fn set_worktree(&mut self, on: bool, cx: &mut Context<Self>) {
        if on && (self.repo.is_none() || self.worktree_blocked().is_some()) {
            return;
        }
        self.worktree = on;
        self.branch = (self.repo.as_ref().filter(|_| on)).map(|r| self.data.base(r));
        self.menus_stale = true;
        cx.emit(DraftEvent::Changed);
        cx.notify();
    }

    pub fn set_branch(&mut self, branch: Option<String>, cx: &mut Context<Self>) {
        self.branch = branch;
        self.menus_stale = true;
        cx.emit(DraftEvent::Changed);
        cx.notify();
    }

    /// A send created the worktree at `cwd` for the draft's `from` folder: the draft moves
    /// there, so a retry reuses it.
    pub(crate) fn use_worktree(&mut self, from: &Path, cwd: PathBuf, cx: &mut Context<Self>) {
        if self.folder != from || !self.worktree {
            return;
        }
        self.folder = cwd;
        self.worktree = false;
        self.read_repo(cx);
        cx.emit(DraftEvent::Changed);
    }

    /// The model goes back to the last one used with the agent, else what Settings starts it with.
    pub fn set_agent(&mut self, agent: String, cx: &mut Context<Self>) {
        self.model = self.data.start_model(&agent);
        self.mode = self.data.start_mode(&agent);
        self.agent = agent;
        self.show_install = false;
        self.menus_stale = true;
        self.check_installed(cx);
        cx.emit(DraftEvent::Changed);
        cx.notify();
    }

    pub fn set_model(&mut self, model: Option<String>, cx: &mut Context<Self>) {
        self.model = model;
        self.menus_stale = true;
        cx.emit(DraftEvent::Changed);
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: Option<String>, cx: &mut Context<Self>) {
        self.mode = mode;
        self.menus_stale = true;
        cx.emit(DraftEvent::Changed);
        cx.notify();
    }

    /// Whether the chosen agent's program is on PATH; `None` until the check ends.
    pub fn installed(&self) -> Option<bool> {
        self.installed.get(&self.agent).copied()
    }

    fn check_installed(&mut self, cx: &mut Context<Self>) {
        let commands = self.data.commands.clone();
        let found = cx.background_spawn(async move {
            let found = commands.into_iter();
            let found = found.map(|(id, command)| (id, wai_agent::program(&command).is_some()));
            found.collect::<HashMap<_, _>>()
        });
        self._check = Some(cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                this.installed = found;
                this.menus_stale = true;
                cx.emit(DraftEvent::Changed);
                cx.notify();
            })
            .ok();
        }));
    }

    fn open_folder(&mut self, cx: &mut Context<Self>) {
        // The menu shows "Open folder…" as picked until it is rebuilt.
        self.menus_stale = true;
        cx.notify();
        let picked = pick_folder(cx);
        cx.spawn(async move |this, cx| {
            if let Some(folder) = picked.await {
                this.update(cx, |this, cx| this.set_folder(folder, cx)).ok();
            }
        })
        .detach();
    }

    /// Asks for the URL, then for the folder to clone into.
    pub(crate) fn clone_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menus_stale = true;
        cx.notify();
        let form = cx.new(|cx| CloneUrl::new(window, cx));
        let this = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let (form, this) = (form.clone(), this.clone());
            let choose = {
                let form = form.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let text = form.read(cx).input.read(cx).value().trim().to_string();
                    if text.is_empty() {
                        // The field says what is missing instead of ignoring the click.
                        form.update(cx, |form, cx| {
                            form.invalid = true;
                            cx.notify();
                        });
                        return;
                    }
                    window.close_dialog(cx);
                    let picked = pick_folder(cx);
                    let this = this.clone();
                    cx.spawn(async move |cx| {
                        if let Some(parent) = picked.await {
                            this.update(cx, |this, cx| this.clone_into(text, parent, cx))
                                .ok();
                        }
                    })
                    .detach();
                }
            };
            let cancel = campo::button(
                Button::new("clone-cancel")
                    .label("Cancel")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
                cx,
            );
            let choose = campo::primary(
                Button::new("clone-choose")
                    .label("Choose Folder…")
                    .on_click(choose),
                cx,
            );
            campo::sheet(
                dialog,
                gpui_kit::assets::IconName::GitFork,
                "Clone repository",
                cx,
            )
            .child(div().id("clone-url").child(form).test_support())
            .footer(DialogFooter::new().child(cancel).child(choose))
        });
    }

    /// Clones `url` into `parent` off the UI thread; the draft then works in the clone.
    pub fn clone_into(&mut self, url: String, parent: PathBuf, cx: &mut Context<Self>) {
        self.cloning = Some(url.clone());
        self.notice = None;
        cx.emit(DraftEvent::Changed);
        cx.notify();
        let job = {
            let url = url.clone();
            cx.background_spawn(async move { git::clone(&url, &parent) })
        };
        cx.spawn(async move |this, cx| {
            let done = job.await;
            this.update(cx, |this, cx| {
                this.cloning = None;
                match done {
                    Ok(dest) => this.set_folder(dest, cx),
                    Err(why) => this.notice = Some(format!("Could not clone {url}: {why}")),
                }
                cx.emit(DraftEvent::Changed);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn sync_menus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tones = Tones::of(cx);
        if !std::mem::take(&mut self.menus_stale) {
            return;
        }
        let mut known = self.data.known.clone();
        if !known.contains(&self.folder) {
            known.insert(0, self.folder.clone());
        }
        let mut items: Vec<Pick> = known.iter().map(|path| Pick::folder(path)).collect();
        items.push(Pick::new(OPEN_FOLDER, "Open folder…"));
        items.push(Pick::new(CLONE, "Clone repository…"));
        let current = self.folder.to_string_lossy().into_owned();
        self.folders.update(cx, |select, cx| {
            select.set_items(tones.on(items).into(), window, cx);
            select.set_selected_value(&current, window, cx);
        });

        let mut items: Vec<Pick> = (self.data.agents.iter())
            .map(|id| Pick {
                lead: glyph(id, cx),
                tag: (self.installed.get(id) == Some(&false)).then_some("Not installed"),
                ..Pick::new(id.clone(), agent_label(id))
            })
            .collect();
        items.push(Pick::footer(
            "Default agent comes from Settings → Agents.".into(),
        ));
        let current = self.agent.clone();
        self.agents.update(cx, |select, cx| {
            select.set_items(tones.on(items).into(), window, cx);
            select.set_selected_value(&current, window, cx);
        });

        self.sync_git_menus(window, cx);

        let seen = self.data.models.get(&self.agent).into_iter().flatten();
        let mut items: Vec<Pick> = seen
            .map(|m| Pick::new(m.id.clone(), m.name.clone()))
            .collect();
        items.push(Pick::footer(format!(
            "Last used for {}. The list refreshes when the session starts.",
            agent_label(&self.agent)
        )));
        let current = self.model.clone();
        self.models.update(cx, |select, cx| {
            select.set_items(tones.on(items).into(), window, cx);
            match &current {
                Some(model) => select.set_selected_value(model, window, cx),
                None => select.set_selected_index(None, window, cx),
            }
        });

        let seen = self.data.modes.get(&self.agent).into_iter();
        let items: Vec<Pick> = (seen.flat_map(|s| &s.modes))
            .map(|m| Pick {
                lead: Lead::Icon(gpui_kit::assets::IconName::Shield),
                ..Pick::new(m.id.clone(), m.name.clone())
            })
            .collect();
        let current = self.mode.clone();
        self.modes.update(cx, |select, cx| {
            select.set_items(tones.on(items).into(), window, cx);
            match &current {
                Some(mode) => select.set_selected_value(mode, window, cx),
                None => select.set_selected_index(None, window, cx),
            }
        });
    }

    /// The branch menu's rows for `repo`.
    fn branch_picks(&self, repo: &Repo) -> Vec<Pick> {
        let worktree = self.worktree;
        let pick = |branch: &str| Pick {
            chip: worktree.then(|| format!("from {branch}").into()),
            ..Pick::new(branch, branch.to_string())
        };
        let mut items = Vec::new();
        if !worktree {
            let title = repo
                .current
                .clone()
                .unwrap_or_else(|| "Detached HEAD".into());
            let detail = match repo.dirty {
                0 => "Current".to_string(),
                1 => "Current, 1 uncommitted file".to_string(),
                n => format!("Current, {n} uncommitted files"),
            };
            items.push(Pick {
                detail: Some(detail.into()),
                count: (repo.dirty > 0).then_some(repo.dirty),
                ..Pick::new(CURRENT, title)
            });
        }
        if worktree || repo.current.as_ref() != Some(&repo.default) {
            items.push(Pick::section("Default branch"));
            items.push(pick(&repo.default));
        }
        let rest: Vec<_> = (repo.branches.iter())
            .filter(|b| **b != repo.default && (worktree || Some(*b) != repo.current.as_ref()))
            .collect();
        if !rest.is_empty() {
            items.push(Pick::section("Branches"));
            items.extend(rest.into_iter().map(|b| pick(b)));
        }
        items.push(Pick::footer(
            match worktree {
                true => "The new worktree starts from this branch.",
                false => "Picking another branch checks it out when the session starts.",
            }
            .into(),
        ));
        items
    }

    fn sync_git_menus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tones = Tones::of(cx);
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let blocked = self.worktree_blocked();
        let place = |value: &str, icon, title: &str, detail: &str| Pick {
            lead: Lead::Icon(icon),
            detail: Some(detail.to_string().into()),
            ..Pick::new(value, title.to_string())
        };
        let local = place(
            LOCAL,
            gpui_kit::assets::IconName::Monitor,
            "Local",
            "Works in the folder already on this computer",
        );
        let new = Pick {
            disabled: blocked.is_some(),
            ..place(
                WORKTREE,
                gpui_kit::assets::IconName::GitFork,
                "New worktree",
                blocked.unwrap_or("Creates a separate copy for this session, on send"),
            )
        };
        let current = if self.worktree { WORKTREE } else { LOCAL };
        self.places.update(cx, |select, cx| {
            select.set_items(tones.on(vec![local, new]).into(), window, cx);
            select.set_selected_value(&current.to_string(), window, cx);
        });

        let items = self.branch_picks(&repo);
        let worktree = self.worktree;
        let selected = match (&self.branch, worktree) {
            (Some(branch), _) => branch.clone(),
            (None, true) => repo.default.clone(),
            (None, false) => CURRENT.to_string(),
        };
        self.branches.update(cx, |select, cx| {
            select.set_items(tones.on(items).into(), window, cx);
            select.set_selected_value(&selected, window, cx);
        });
    }

    /// Puts the caret in the prompt box.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = &self.starting {
            return chat.update(cx, |chat, cx| chat.focus(window, cx));
        }
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_string()
    }

    pub fn can_send(&self, cx: &App) -> bool {
        self.starting.is_none()
            && !self.creating
            && !(self.worktree && self.repo.is_none())
            && self.cloning.is_none()
            && self.installed() != Some(false)
            && !self.text(cx).is_empty()
    }

    /// What goes out, its files in place: the draft keeps it, in case the start fails.
    pub(crate) fn message(&self, cx: &App) -> Message {
        trimmed(&self.input.read(cx).content())
    }

    /// Empties the box.
    pub(crate) fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        super::composer::set_typing(cx.entity_id(), self.prompt_typed(cx), cx);
        cx.emit(DraftEvent::Changed);
        cx.notify();
    }

    /// Back to editing, with `error` (if any) shown above the prompt and what was typed in the
    /// chat meanwhile (`leftover`) after the draft's own text.
    pub fn fail(
        &mut self,
        error: Option<String>,
        leftover: Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.starting = None;
        if !leftover.text().is_empty() {
            let text = joined([self.input.read(cx).content(), leftover]);
            self.input
                .update(cx, |input, cx| input.set_value(text, window, cx));
            super::composer::set_typing(cx.entity_id(), self.prompt_typed(cx), cx);
        }
        self.notice = error;
        cx.emit(DraftEvent::Changed);
        cx.notify();
    }

    /// Dropped or picked files go in at the caret.
    pub(crate) fn attach(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        insert_files(&self.input, paths, &self.folder, window, cx);
    }

    fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = pick_paths(cx);
        cx.spawn_in(window, async move |this, cx| {
            if let Some(paths) = picked.await {
                this.update_in(cx, |this, window, cx| this.attach(&paths, window, cx))
                    .ok();
            }
        })
        .detach();
    }
}

/// The clone sheet's URL field: with `invalid`, a red edge and "Enter a repository URL" under it.
struct CloneUrl {
    input: Entity<InputState>,
    invalid: bool,
    _typing: Subscription,
}

impl CloneUrl {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx
            .new(|cx| InputState::new(window, cx).placeholder("https://github.com/owner/repo.git"));
        let typing = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.invalid {
                this.invalid = false;
                cx.notify();
            }
        });
        Self {
            input,
            invalid: false,
            _typing: typing,
        }
    }
}

impl Render for CloneUrl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.input.focus_handle(cx).contains_focused(window, cx);
        let field = campo::field(h_flex(), focused, cx)
            .px_3()
            .gap_2()
            .items_center()
            .when(self.invalid, |el| el.border_color(aurora::erro(cx)))
            .child(
                Icon::new(gpui_kit::assets::IconName::GitFork)
                    .with_size(px(14.))
                    .text_color(aurora::nevoa(cx)),
            )
            .child(Input::new(&self.input).appearance(false).flex_1());
        v_flex().gap_1().child(field).when(self.invalid, |el| {
            el.child(
                div()
                    .id("clone-error")
                    .text_size(fonts::ui(cx, 12.))
                    .text_color(aurora::erro(cx))
                    .child("Enter a repository URL")
                    .test_support(),
            )
        })
    }
}

fn pick_folder(cx: &mut App) -> impl Future<Output = Option<PathBuf>> + use<> {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    });
    async move { picked.await.ok()?.ok()??.into_iter().next() }
}

impl Render for DraftView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_menus(window, cx);
        if let Some(chat) = &self.starting {
            return chat.clone().into_any_element();
        }
        let theme = cx.theme();
        let muted = aurora::nevoa_2(cx);
        let dragged = DraggedSession {
            title: "New session".into(),
            source: Dragged::Draft(cx.entity()),
        };
        let header = h_flex().flex_none().gap_3().px_3().py_2().child(
            div()
                .id("draft-title")
                .flex_shrink(1.)
                .min_w_0()
                .truncate()
                .text_size(fonts::ui(cx, 14.))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_grab()
                .child("New session")
                .on_drag(dragged, DraggedSession::preview)
                // Registers the id so tests can find and drag it.
                .test_support(),
        );
        let missing = (self.installed() == Some(false)).then(|| {
            let label = agent_label(&self.agent);
            let command = self.data.commands.get(&self.agent);
            let program = command.and_then(|command| wai_agent::program_name(command));
            let program = program.map(|p| p.display().to_string()).unwrap_or_default();
            let install = builtin(&self.agent).map(|agent| agent.install);
            v_flex()
                .id("draft-notice")
                .gap_1()
                .text_size(fonts::chat(cx, 13.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.danger)
                        .child(format!("{label} is not installed")),
                )
                .child(div().text_color(muted).child(format!(
                    "wai runs {label} through its CLI and could not find {program} on your PATH."
                )))
                .when_some(install, |el, text| {
                    let button = Button::new("draft-install")
                        .ghost()
                        .small()
                        .label("How to Install")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if text.starts_with("https://") {
                                crate::links::open(text, None, cx);
                            } else {
                                this.show_install = true;
                                cx.notify();
                            }
                        }));
                    el.child(h_flex().child(button))
                })
                .when_some(install.filter(|_| self.show_install), |el, text| {
                    el.child(div().text_color(muted).child(text))
                })
                // Registers the id so tests can find it.
                .test_support()
                .into_any_element()
        });
        let cloning = self.cloning.as_ref().map(|url| format!("Cloning {url}…"));
        let notice = missing.or_else(|| {
            cloning.or_else(|| self.notice.clone()).map(|notice| {
                div()
                    .id("draft-notice")
                    .text_size(fonts::chat(cx, 13.))
                    .text_color(theme.danger)
                    .child(notice)
                    // Registers the id so tests can find it.
                    .test_support()
                    .into_any_element()
            })
        });
        let send = send_button(!self.can_send(cx), cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DraftEvent::Send)));
        let attach = attach_button()
            .on_click(cx.listener(|this, _, window, cx| this.pick_files(window, cx)));
        let max_h = window.viewport_size().height * 0.5;
        // The mockup's `.popup.is-field`: a labelled capsule above the composer.
        let chip = |id: &'static str,
                    icon: Option<gpui_kit::assets::IconName>,
                    label: &'static str,
                    menu: &Menu,
                    width: f32,
                    search: Option<&'static str>,
                    shrink: f32,
                    tag: Option<AnyElement>| {
            let select = Select::new(menu)
                .appearance(false)
                .small()
                .menu_width(px(width + 80.))
                .menu_max_h(max_h)
                .when_some(search, |select, text| select.search_placeholder(text));
            let capsule = h_flex()
                .id(id)
                .when(shrink == 0., |el| el.flex_none())
                .when(shrink > 0., |el| {
                    el.flex_shrink(shrink).min_w(px(48.)).overflow_hidden()
                })
                .h(px(28.))
                .pl(px(12.))
                .pr(px(4.))
                .gap(px(8.))
                .rounded_full()
                .bg(aurora::vidro(cx))
                .text_size(fonts::chat(cx, 13.))
                .text_color(aurora::tinta(cx))
                .children(icon.map(|icon| {
                    Icon::new(icon)
                        .with_size(px(13.))
                        .text_color(aurora::nevoa(cx))
                }))
                .child(div().flex_none().text_color(aurora::nevoa(cx)).child(label))
                .child(select)
                .children(tag);
            // Registers the id so tests can find it.
            capsule.test_support()
        };
        use gpui_kit::assets::IconName as Lucide;
        let not_installed = (self.installed() == Some(false)).then(|| {
            div()
                .flex_none()
                .h(px(18.))
                .px(px(8.))
                .flex()
                .items_center()
                .rounded_full()
                .bg(aurora::erro(cx).alpha(0.16))
                .text_color(aurora::erro(cx))
                .text_size(fonts::chat(cx, 11.))
                .child("Not installed")
                .into_any_element()
        });
        let strip = h_flex()
            .id("draft-strip")
            .w_full()
            .justify_center()
            .flex_wrap()
            .gap_2()
            .mb_4()
            .child(chip(
                "draft-folder",
                None, // the menu shows the folder icon itself
                "Folder",
                &self.folders,
                220.,
                Some("Search projects"),
                2.,
                None,
            ))
            .when(self.repo.is_some(), |el| {
                let places = chip(
                    "draft-workspace",
                    None,
                    "Workspace",
                    &self.places,
                    150.,
                    None,
                    0.,
                    None,
                );
                let branches = chip(
                    "draft-branch",
                    Some(Lucide::GitBranch),
                    "Branch",
                    &self.branches,
                    260.,
                    Some("Filter branches"),
                    4.,
                    None,
                );
                el.child(places).child(branches)
            })
            .child(chip(
                "draft-agent",
                Some(Lucide::Bot),
                "Agent",
                &self.agents,
                130.,
                None,
                0.,
                not_installed,
            ))
            .test_support();
        let bar_picker = |id: &'static str, menu: &Menu, width: f32| {
            let select = Select::new(menu)
                .appearance(false)
                .small()
                .menu_width(px(width + 80.))
                .menu_max_h(max_h);
            composer::chip(id, select, true, 0., cx)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                // Registers the id so tests can find it.
                .test_support()
        };
        let model = (!self
            .data
            .models
            .get(&self.agent)
            .is_none_or(|m| m.is_empty()))
        .then(|| bar_picker("draft-model", &self.models, 150.));
        let mode = self
            .data
            .modes
            .contains_key(&self.agent)
            .then(|| bar_picker("draft-mode", &self.modes, 150.));
        let this = cx.entity().downgrade();
        let textarea = Textarea::new(&self.input)
            .appearance(false)
            .token(|token, _, _| token_pill(token))
            .on_paste(move |item, window, cx| {
                let Some((input, folder)) = (this.upgrade())
                    .map(|this| (this.read(cx).input.clone(), this.read(cx).folder.clone()))
                else {
                    return false;
                };
                paste_into(&input, &folder, item, window, cx)
            });
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let prompt = v_flex()
            .id("draft-composer")
            .rounded(px(20.))
            .border_1()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus(window, cx)),
            );
        let prompt = prompt.bg(aurora::noite_2(cx));
        let prompt = match focused {
            true => prompt.border_color(aurora::borda_forte(cx)),
            false => prompt.border_color(aurora::borda(cx)),
        };
        let content = v_flex()
            .gap_2()
            .children(notice)
            // A taller prompt panel: the text takes the height, the bar stays at the bottom.
            .child(div().flex_grow(1.).child(textarea))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(attach)
                    .children(mode)
                    .child(div().flex_1())
                    .children(model)
                    .child(send),
            );
        let view = cx.entity().downgrade();
        let measured = move |width, cx: &mut App| {
            let set = |this: &mut Self, cx: &mut Context<Self>| {
                if this.prompt_width != width {
                    this.prompt_width = width;
                    cx.notify();
                }
            };
            view.update(cx, set).ok();
        };
        let row = composer::prompt_row(
            cx.entity_id(),
            None,
            prompt,
            content,
            self.prompt_width,
            measured,
            cx,
        );
        // `.hints`: plain text, centred.
        let hints = h_flex()
            .justify_center()
            .flex_wrap()
            .gap_x_4()
            .pt(px(10.))
            .text_size(fonts::chat(cx, 12.))
            .text_color(aurora::nevoa(cx))
            .child("Drop or paste files to attach, @ to mention")
            .child("Return start session")
            .child("⇧Return new line")
            .child(format!("{START_KEY} another draft"));
        let body = v_flex()
            .w_full()
            .max_w(px(820.))
            .child(
                v_flex()
                    .items_center()
                    .mb(px(20.))
                    .child(
                        div()
                            .text_size(fonts::ui(cx, 26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .mb(px(4.))
                            .child("What are we building?"),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(fonts::chat(cx, 14.))
                            .text_color(aurora::nevoa(cx))
                            .child("Pick where and with whom. Nothing starts until you send."),
                    ),
            )
            .child(strip)
            .child(mentions::keys(
                v_flex()
                    .relative()
                    .font_family(fonts::chat_family(cx))
                    .child(row)
                    .child(self.mentions.clone()),
                &self.mentions,
            ))
            .child(hints);
        v_flex()
            .key_context("DraftView")
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.attach(paths.paths(), window, cx)
            }))
            .size_full()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_start()
                    .justify_center()
                    .px_4()
                    .pb_4()
                    .pt(window.viewport_size().height * 0.09)
                    .child(body),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui_kit::component::select::SelectDelegate as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{TestAppContext, VisualTestContext, px, size};

    use super::{DraftView, Pick, Picks};
    use crate::app::NewSession;
    use crate::git::Repo;
    use crate::workspace::tests::{fake_settings, open};

    /// The menus' search box filters their rows.
    #[gpui_kit::test]
    fn search_filters_the_menu(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let rows = ["/p/alpha", "/p/beta"].map(|p| Pick::folder(Path::new(p)));
            let mut picks = Picks::from(rows.to_vec());
            picks.perform_search("bet", window, cx).detach();
            assert_eq!(picks.items_count(0), 1);
        });
    }

    /// In a narrow pane a long branch name shrinks its chip: no chip leaves the composer.
    #[gpui_kit::test]
    fn chips_stay_inside_the_composer_in_a_narrow_pane(cx: &mut TestAppContext) {
        narrow_pane(cx);
    }

    #[gpui_kit::test]
    fn current_default_branch_is_listed_once(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, fake_settings(""));
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| w.new_session(&NewSession, window, cx))
        });
        let draft = workspace.read_with(cx, |w, _| w.panes[0].draft().cloned());
        let draft = draft.expect("the draft");
        let repo = Repo {
            root: draft.read_with(cx, |d, _| d.folder.clone()),
            current: Some("main".into()),
            default: "main".into(),
            branches: vec!["main".into(), "dev".into()],
            dirty: 0,
            submodules: false,
            origin: false,
        };
        let mains = |d: &DraftView| {
            d.branch_picks(&repo)
                .iter()
                .filter(|p| p.value == "main")
                .count()
        };
        assert_eq!(draft.read_with(cx, |d, _| mains(d)), 0);
        draft.update(cx, |d, _| d.worktree = true);
        assert_eq!(draft.read_with(cx, |d, _| mains(d)), 1);
    }

    fn narrow_pane(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let (workspace, cx) = open(cx, fake_settings(""));
        cx.simulate_resize(size(px(860.), px(700.)));
        cx.update(|window, cx| {
            workspace.update(cx, |w, cx| w.new_session(&NewSession, window, cx))
        });
        let draft = workspace.read_with(cx, |w, _| w.panes[0].draft().cloned());
        let draft = draft.expect("the draft");
        draft.update(cx, |d, cx| {
            d.repo = Some(Repo {
                root: d.folder.clone(),
                current: Some("chore/ec-9688-energy-dashboard-with-a-very-long-name".into()),
                default: "main".into(),
                branches: vec!["main".into()],
                dirty: 3,
                submodules: false,
                origin: false,
            });
            d.menus_stale = true;
            cx.notify();
        });
        let right = |id: &'static str, cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.find(id).bounds().right()
            })
        };
        let composer = right("draft-composer", cx);
        for id in [
            "draft-folder",
            "draft-workspace",
            "draft-branch",
            "draft-agent",
        ] {
            let edge = right(id, cx);
            assert!(
                edge <= composer + px(0.5),
                "{id} ends at {edge:?} > {composer:?}"
            );
        }
    }
}
