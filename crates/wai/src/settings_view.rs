//! The Settings view, a full-window page: a section nav, a search over the page and the rows of the sections. It
//! shows what the workspace gives it (`set`) and says what the user changed (`SettingsEvent`);
//! the workspace writes the user's file.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, ThemeMode, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wai_ext::panel::{Pick, Tone};
use wai_ext::{ExtId, SelectOptions, SettingKind, SettingOption, SettingSpec};
use wai_settings::claude::{ClaudeData, Stamp};
use wai_settings::{
    Change, FontKey, Processing, SeenModel, Settings, ThemeChoice, agent_label, builtin,
    clean_secret,
};

use crate::appearance::catalog::ThemeCatalog;
use crate::appearance::{Fonts, fonts};
use crate::aurora;
use crate::campo;
use crate::ext_host::PanelIcon;
use crate::extensions_view::ExtensionsView;
use crate::path_field::{self, PathField};
use crate::sidebar;
use crate::update::UpdateStatus;

pub(crate) mod claude;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Section {
    Ai,
    Appearance,
    Conversation,
    Terminal,
    Browser,
    Updates,
    Extensions,
    Plugins,
    Mcp,
    Skills,
    Instructions,
    Agents,
    Hooks,
    Codex,
    Copilot,
    Antigravity,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Section::Ai => "AI",
            Section::Appearance => "Appearance",
            Section::Conversation => "Conversation",
            Section::Terminal => "Terminal",
            Section::Browser => "Browser",
            Section::Updates => "Updates",
            Section::Extensions => "Extensions",
            Section::Plugins => "Plugins",
            Section::Mcp => "MCP Servers",
            Section::Skills => "Skills",
            Section::Instructions => "Instructions",
            Section::Agents => "Agents",
            Section::Hooks => "Hooks",
            Section::Codex => "Codex",
            Section::Copilot => "Copilot",
            Section::Antigravity => "Antigravity",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Section::Ai => "ai",
            Section::Appearance => "appearance",
            Section::Conversation => "conversation",
            Section::Terminal => "terminal",
            Section::Browser => "browser",
            Section::Updates => "updates",
            Section::Extensions => "extensions",
            Section::Plugins => "plugins",
            Section::Mcp => "mcp",
            Section::Skills => "skills",
            Section::Instructions => "instructions",
            Section::Agents => "agents",
            Section::Hooks => "hooks",
            Section::Codex => "codex",
            Section::Copilot => "copilot",
            Section::Antigravity => "antigravity",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Section::Ai => "Which AI starts new sessions, and how wai runs each one.",
            Section::Appearance => "Theme, colors and fonts. Changes apply right away.",
            Section::Conversation => {
                "What a conversation shows while the agent works. Permission cards, questions and file edits always show."
            }
            Section::Terminal => "The terminal under the panes.",
            Section::Browser => {
                "Where links open: from the chat, extensions, agents and terminals."
            }
            Section::Updates => {
                "wai checks for a new release each time it opens, downloads it in the background and installs it when you click Restart now."
            }
            Section::Extensions => {
                "Extensions add panels, commands, agents and MCP servers to wai. They run with your permissions."
            }
            Section::Plugins => {
                "What Claude loads from ~/.claude/plugins: commands, skills, agents, hooks and MCP servers. A change applies to new Claude sessions."
            }
            Section::Skills => {
                "Instructions Claude loads on its own when a task fits. They come with plugins; turn the plugin off to drop its skills."
            }
            Section::Instructions => {
                "Files Claude reads at the start of every session (CLAUDE.md and what it includes)."
            }
            Section::Agents => "Subagents Claude can hand work to.",
            Section::Hooks => {
                "Commands Claude Code runs on its own at set moments. They run with your permissions."
            }
            Section::Codex => {
                "Plugins, MCP servers, skills, instructions, agents and hooks of Codex, like the Claude ones."
            }
            Section::Copilot => {
                "Plugins, MCP servers, skills, instructions, agents and hooks of Copilot, like the Claude ones."
            }
            Section::Antigravity => {
                "Plugins, MCP servers, skills, instructions, agents and hooks of Antigravity, like the Claude ones."
            }
            Section::Mcp => {
                "Servers that give Claude more tools. Turning one off applies to this project, in new Claude sessions, and keeps its configuration. Servers from a .mcp.json file and your claude.ai connectors cannot be turned off here yet."
            }
        }
    }
}

impl Section {
    /// The colour and glyph of the section's tile in the nav.
    fn tile(self) -> (campo::Tile, Lucide) {
        use campo::Tile::*;
        match self {
            Section::Ai => (Purple, Lucide::Sparkles),
            Section::Appearance => (Pink, Lucide::Palette),
            Section::Conversation => (Blue, Lucide::MessageSquare),
            Section::Terminal => (Grey, Lucide::SquareTerminal),
            Section::Browser => (Teal, Lucide::Globe),
            Section::Updates => (Green, Lucide::RefreshCw),
            Section::Extensions => (Orange, Lucide::Blocks),
            Section::Plugins => (Indigo, Lucide::Plug),
            Section::Mcp => (Teal, Lucide::Server),
            Section::Skills => (Purple, Lucide::WandSparkles),
            Section::Instructions => (Blue, Lucide::FileText),
            Section::Agents => (Orange, Lucide::Bot),
            Section::Hooks => (Grey, Lucide::Webhook),
            Section::Codex | Section::Copilot | Section::Antigravity => (Grey, Lucide::Bot),
        }
    }

    fn is_soon(self) -> bool {
        matches!(
            self,
            Section::Codex | Section::Copilot | Section::Antigravity
        )
    }
}

/// What a Coming soon page says under "Not in wai yet".
pub(crate) fn soon_text(section: Section) -> String {
    let x = section.title();
    format!(
        "Today wai shows what Claude uses. {x} comes next; its own settings stay in its CLI meanwhile."
    )
}

/// The nav's groups, each with its label and sections.
pub(crate) const NAV: &[(&str, &[Section])] = &[
    (
        "wai",
        &[
            Section::Ai,
            Section::Appearance,
            Section::Conversation,
            Section::Terminal,
            Section::Browser,
            Section::Updates,
            Section::Extensions,
        ],
    ),
    (
        "Claude",
        &[
            Section::Plugins,
            Section::Mcp,
            Section::Skills,
            Section::Instructions,
            Section::Agents,
            Section::Hooks,
        ],
    ),
    (
        "Other Agents",
        &[Section::Codex, Section::Copilot, Section::Antigravity],
    ),
];

/// Every row with its section, the card it sits in (titled unless empty), its label and what it
/// does: the search matches all three.
const ROWS: [(Section, &str, &str, &str); 17] = [
    (
        Section::Appearance,
        "Theme",
        "Mode",
        "System follows macOS, switching with it.",
    ),
    (Section::Appearance, "Theme", "Light theme", ""),
    (Section::Appearance, "Theme", "Dark theme", ""),
    (
        Section::Appearance,
        "Theme",
        "Themes folder",
        "Theme files saved there (*.json) join the lists above.",
    ),
    (
        Section::Appearance,
        "Theme",
        "Colors",
        "Override single colors in the [theme.overrides] table of settings.toml.",
    ),
    (Section::Appearance, "Fonts", "Interface", FONT_HINT),
    (Section::Appearance, "Fonts", "Editor", FONT_HINT),
    (Section::Appearance, "Fonts", "Terminal", FONT_HINT),
    (Section::Appearance, "Fonts", "Chat", FONT_HINT),
    (Section::Appearance, "Fonts", "Code in Chat", FONT_HINT),
    (
        Section::Conversation,
        "",
        "Processing",
        "How the agent's steps show while it works.",
    ),
    (
        Section::Terminal,
        "",
        "Shell",
        "Leave it empty for the system default.",
    ),
    (
        Section::Browser,
        "",
        "Open links in wai",
        "Links open in the session's page instead of the system browser. Agents and terminals started after a change follow it.",
    ),
    (
        Section::Updates,
        "",
        "Automatic updates",
        "Look for a new release each time wai opens.",
    ),
    (Section::Updates, "", "Version", ""),
    (
        Section::Updates,
        "Troubleshooting",
        "Diagnostics",
        "What wai and its agents report, ready to paste in an issue.",
    ),
    (
        Section::Updates,
        "Troubleshooting",
        "Repository",
        "The GitHub repository wai's releases come from.",
    ),
];

const FONT_HINT: &str = "Family, then size. Empty uses the default.";

/// The file row of the AI page: its title and what it says.
const FILE_ROW: (&str, &str) = ("settings.toml", "Everything above, as a file.");

/// The font areas of Settings > Appearance: label, key and the id its row carries.
const FONT_AREAS: [(&str, FontKey, &str); 5] = [
    ("Interface", FontKey::Interface, "interface"),
    ("Editor", FontKey::Editor, "editor"),
    ("Terminal", FontKey::Terminal, "terminal"),
    ("Chat", FontKey::Chat, "chat"),
    ("Code in Chat", FontKey::ChatCode, "chat-code"),
];

/// The page's column (padding included) and the width of a select or text field in it.
const COLUMN: f32 = 720.;
const FIELD: f32 = 200.;
/// Width of the nav.
const NAV_WIDTH: f32 = 336.;

/// `inner` as the page's column, centered.
fn column(inner: Div) -> Div {
    h_flex()
        .w_full()
        .flex_none()
        .justify_center()
        .child(inner.w_full().max_w(px(COLUMN)).px(px(20.)))
}

/// Rows in an inset group: `noite_2` on the pane, a hairline between rows that starts under the
/// label.
pub(crate) fn card(rows: impl IntoIterator<Item = Div>, cx: &App) -> Div {
    let line = aurora::borda(cx);
    let mut group = v_flex()
        .rounded(px(10.))
        .border_1()
        .border_color(line)
        .bg(aurora::noite_2(cx))
        .overflow_hidden();
    for (ix, row) in rows.into_iter().enumerate() {
        if ix > 0 {
            group = group.child(div().flex_none().h(px(1.)).ml_4().bg(line));
        }
        group = group.child(row);
    }
    group
}

/// `body` under its heading (none when `title` is empty) and, under it, the group's help text.
fn titled(title: &str, body: Div, footnote: Option<&str>, cx: &App) -> Div {
    v_flex()
        .gap_2()
        .children((!title.is_empty()).then(|| {
            div()
                .pl_4()
                .text_size(fonts::ui(cx, 14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string())
        }))
        .child(body)
        .children(footnote.map(|text| {
            div()
                .px_4()
                .text_size(fonts::ui(cx, 12.))
                .text_color(cx.theme().muted_foreground)
                .child(text.to_string())
        }))
}

/// What a row is on the left, its control on the right: every control ends on the card's edge.
fn grid(left: impl IntoElement, control: impl IntoElement) -> Div {
    h_flex()
        .items_center()
        .gap(px(24.))
        .child(div().flex_1().min_w_0().child(left))
        .child(
            h_flex()
                .flex_none()
                .justify_end()
                .items_center()
                .gap_2()
                .child(control),
        )
}

/// A row of a card.
pub(crate) fn setting(left: impl IntoElement, control: impl IntoElement) -> Div {
    grid(left, control).pl_4().pr_3().py(px(8.)).min_h(px(44.))
}

/// A line under an agent's header, indented past its radio.
fn sub_setting(left: impl IntoElement, control: impl IntoElement, cx: &App) -> Div {
    sub_fill(grid(left, control), cx)
}

fn sub_fill(el: Div, cx: &App) -> Div {
    el.pl(px(40.))
        .pr_3()
        .py(px(8.))
        .text_size(fonts::ui(cx, 12.))
        .bg(campo::recessed(cx))
}

/// A row's name and, under it, what it does; the parts of `query` in them are marked.
fn named(label: impl Into<SharedString>, hint: Option<SharedString>, query: &str, cx: &App) -> Div {
    let label: SharedString = label.into();
    v_flex()
        .gap(px(2.))
        .child(
            div()
                .text_size(fonts::ui(cx, 13.))
                .text_color(cx.theme().foreground)
                .child(campo::marked(&label, query, cx)),
        )
        .children(hint.map(|h| {
            div()
                .text_size(fonts::ui(cx, 12.))
                .text_color(cx.theme().muted_foreground)
                .child(campo::marked(&h, query, cx))
        }))
}

/// A select or text field, as wide as every other one.
fn field(control: impl IntoElement) -> Div {
    div().w(px(FIELD)).child(control)
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowStatus {
    CliNotFound,
    NotChecked,
    Starting,
    Ready,
    SignedOut,
    Failed(String),
}

impl RowStatus {
    pub fn text(&self, login: Option<&str>) -> String {
        match self {
            RowStatus::CliNotFound => "CLI not found".into(),
            RowStatus::NotChecked => "Not checked".into(),
            RowStatus::Starting => "Starting…".into(),
            RowStatus::Ready => "Ready".into(),
            RowStatus::SignedOut => match login {
                Some(login) => format!("Not signed in. Run {login}"),
                None => "Not signed in".into(),
            },
            RowStatus::Failed(error) => {
                format!("Failed: {}", error.lines().last().unwrap_or_default())
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct AgentRow {
    pub id: String,
    pub label: String,
    pub extension: Option<String>,
    pub status: RowStatus,
    /// `"<name> <version>"` of the running adapter; `None` until it is `Ready`.
    pub adapter: Option<String>,
    /// `"<version> is out (wai runs <pinned>)"` when npm has a newer adapter.
    pub adapter_note: Option<String>,
    /// The command in force (approved).
    pub command: String,
    pub models: Vec<SeenModel>,
    pub default_model: Option<String>,
    pub is_default: bool,
}

fn warning(row: &AgentRow) -> Option<&'static str> {
    (row.id == "copilot").then_some("Copilot may edit files and run commands without asking.")
}

/// API 1.20: an enabled extension's settings page.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtPage {
    pub id: ExtId,
    pub name: String,
    /// Its first panel's icon, when it has one.
    pub icon: Option<PanelIcon>,
    pub fields: Vec<ExtField>,
    /// Whether this system has a credential store: secrets can be saved.
    pub store: bool,
}

/// One declared setting. A secret's value is never here: `saved` says whether one is stored.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtField {
    pub spec: SettingSpec,
    /// The saved value of a string or select.
    pub value: Option<String>,
    pub saved: bool,
    /// A dynamic select's options and note, once the running extension sent them.
    pub options: Option<(Vec<SettingOption>, Option<String>)>,
}

pub struct SettingsData {
    pub settings: Settings,
    pub agents: Vec<AgentRow>,
    /// The project's own default agent, when it is the one in force.
    pub project_default: Option<String>,
    /// Why `settings.toml` cannot be read: the screen is read-only then.
    pub error: Option<String>,
    pub notice: Option<SharedString>,
    pub extensions: Option<Entity<ExtensionsView>>,
    /// Where `~/.claude` lives: paths on the Claude pages are shown relative to it.
    pub home: PathBuf,
    pub update: UpdateStatus,
    /// Why this copy cannot install an update; shown whatever the status says.
    pub update_blocker: Option<String>,
    /// Where user theme files go: shown in Appearance.
    pub themes_dir: PathBuf,
    /// API 1.20: a page per enabled extension that declares settings.
    pub ext_pages: Vec<ExtPage>,
}

pub enum SettingsEvent {
    /// Back: Esc, or the toolbar button.
    Close,
    /// The nav's Extensions item: the manager is a stage view, not a settings page.
    OpenExtensions,
    Change(Change),
    OpenFile,
    CheckUpdates,
    RestartToUpdate,
    CopyDiagnostics,
    /// Creates the themes folder when missing and shows it in the file manager.
    OpenThemes,
    Test(String),
    CheckMcp,
    Open {
        path: PathBuf,
        read_only: bool,
    },
    /// `seen` is the settings.json stamp the switch was shown with.
    TogglePlugin {
        id: String,
        on: bool,
        seen: Stamp,
    },
    ToggleMcp {
        name: String,
        on: bool,
    },
    /// An extension setting: `None` clears it. A secret goes to the credential store.
    ExtSetting {
        ext: ExtId,
        key: String,
        value: Option<String>,
    },
}

#[derive(Clone)]
struct Theme(ThemeChoice);

impl SelectItem for Theme {
    type Value = ThemeChoice;

    fn title(&self) -> SharedString {
        match self.0 {
            ThemeChoice::Dark => "Dark",
            ThemeChoice::Light => "Light",
            ThemeChoice::System => "System",
        }
        .into()
    }

    fn value(&self) -> &ThemeChoice {
        &self.0
    }
}

/// A theme of the Light theme or Dark theme select.
#[derive(Clone)]
struct ThemeName(String);

impl SelectItem for ThemeName {
    type Value = String;

    fn title(&self) -> SharedString {
        self.0.clone().into()
    }

    fn value(&self) -> &String {
        &self.0
    }
}

#[derive(Clone)]
struct Steps(Processing);

impl SelectItem for Steps {
    type Value = Processing;

    fn title(&self) -> SharedString {
        match self.0 {
            Processing::Steps => "Step by step",
            Processing::Grouped => "Grouped",
            Processing::Hidden => "Hidden",
        }
        .into()
    }

    fn value(&self) -> &Processing {
        &self.0
    }
}

/// A model of the Default model select; the empty id is the agent's own choice.
#[derive(Clone)]
struct ModelChoice {
    id: String,
    name: String,
}

impl SelectItem for ModelChoice {
    type Value = String;

    fn title(&self) -> SharedString {
        self.name.clone().into()
    }

    fn value(&self) -> &String {
        &self.id
    }
}

fn model_choices(row: &AgentRow) -> Vec<ModelChoice> {
    let first = ModelChoice {
        id: String::new(),
        name: "Agent's choice".into(),
    };
    (std::iter::once(first))
        .chain(row.models.iter().map(|m| ModelChoice {
            id: m.id.clone(),
            name: m.name.clone(),
        }))
        .collect()
}

/// An option of an extension's select: its value, shown by its label.
#[derive(Clone)]
struct ExtChoice(SettingOption);

impl SelectItem for ExtChoice {
    type Value = String;

    fn title(&self) -> SharedString {
        self.0.label.clone().into()
    }

    fn value(&self) -> &String {
        &self.0.value
    }
}

/// A select's options and the note under it: the pushed ones, else the declared ones. The saved
/// value is listed even when they lack it (a deleted vault still shows which one is set).
fn ext_choices(field: &ExtField) -> (Vec<ExtChoice>, Option<String>) {
    let (mut options, note) = match (&field.options, &field.spec.kind) {
        (Some((options, note)), _) => (options.clone(), note.clone()),
        (None, SettingKind::Select(SelectOptions::Static(options))) => (options.clone(), None),
        (None, _) => (Vec::new(), Some("Not available".into())),
    };
    if let Some(value) = &field.value
        && !options.iter().any(|o| &o.value == value)
    {
        options.push(SettingOption {
            value: value.clone(),
            label: value.clone(),
        });
    }
    (options.into_iter().map(ExtChoice).collect(), note)
}

pub struct SettingsView {
    section: Section,
    /// Takes the focus when the view opens and on Esc; the page closes on Esc.
    pub(crate) focus: FocusHandle,
    data: SettingsData,
    pub(crate) search: Entity<InputState>,
    /// The search text, lowercased and trimmed, as of the last render: rows mark it.
    query: String,
    theme: Entity<SelectState<Vec<Theme>>>,
    /// The Light theme and Dark theme selects.
    themes: [Entity<SelectState<Vec<ThemeName>>>; 2],
    /// Family and size of each of `FONT_AREAS`, in that order.
    font_inputs: Vec<Entity<InputState>>,
    /// Per font input: it holds edits not committed yet.
    font_editing: [bool; 10],
    /// The placeholder each font input shows (the value in effect).
    font_hints: Vec<String>,
    processing: Entity<SelectState<Vec<Steps>>>,
    /// Per agent id.
    models: BTreeMap<String, Entity<SelectState<Vec<ModelChoice>>>>,
    pub(crate) shell: Entity<InputState>,
    repo: Entity<InputState>,
    /// The unfolded Advanced row's command; Enter asks to run it.
    pub(crate) command: Entity<InputState>,
    /// The agent whose Advanced is unfolded.
    advanced: Option<String>,
    /// A text field holds edits not committed yet (Enter, or blur but for the command): a reload
    /// leaves it alone.
    editing: [bool; 3],
    /// The nav is folded away (its panel-left button).
    nav_hidden: bool,
    /// `data` changed: the fields show it at the next frame.
    stale: bool,
    /// Read off the UI thread: `None` until it lands.
    claude: Option<ClaudeData>,
    /// A write is out: the switches wait for it.
    busy: bool,
    mcp_check: claude::McpCheck,
    /// Groups the user flipped from their default (open or closed), per page.
    toggled: HashSet<(Section, String)>,
    /// The extension page shown instead of `section`.
    ext_page: Option<ExtId>,
    /// Per extension and key: its select or text field.
    ext_selects: BTreeMap<(String, String), Entity<SelectState<Vec<ExtChoice>>>>,
    ext_inputs: BTreeMap<(String, String), Entity<InputState>>,
    /// The text fields of `ext_inputs` that hold edits not committed yet.
    ext_editing: HashSet<(String, String)>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl SettingsView {
    pub fn new(
        section: Section,
        data: SettingsData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        let choices = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];
        let choices: Vec<Theme> = choices.into_iter().map(Theme).collect();
        let theme = cx.new(|cx| SelectState::new(choices, None, window, cx));
        let themes = [false, true]
            .map(|_| cx.new(|cx| SelectState::new(Vec::<ThemeName>::new(), None, window, cx)));
        let font_inputs: Vec<_> = (0..10)
            .map(|_| cx.new(|cx| InputState::new(window, cx)))
            .collect();
        let choices = [Processing::Steps, Processing::Grouped, Processing::Hidden];
        let choices: Vec<Steps> = choices.into_iter().map(Steps).collect();
        let processing = cx.new(|cx| SelectState::new(choices, None, window, cx));
        let shell = cx.new(|cx| InputState::new(window, cx).placeholder("System default"));
        let repo = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repo"));
        let command = cx.new(|cx| InputState::new(window, cx));
        let mut subscriptions = vec![
            cx.observe(&search, |_, _, cx| cx.notify()),
            cx.subscribe(
                &theme,
                |this, _, SelectEvent::Confirm(choice): &SelectEvent<Vec<Theme>>, cx| {
                    if let Some(choice) = choice
                        && *choice != this.data.settings.theme.mode
                    {
                        this.change(Change::ThemeMode(*choice), cx);
                    }
                },
            ),
            cx.subscribe(
                &processing,
                |this, _, SelectEvent::Confirm(choice): &SelectEvent<Vec<Steps>>, cx| {
                    if let Some(choice) = choice
                        && *choice != this.data.settings.conversation.processing
                    {
                        this.change(Change::Processing(*choice), cx);
                    }
                },
            ),
        ];
        for (dark, select) in themes.iter().enumerate() {
            subscriptions.push(cx.subscribe(
                select,
                move |this, _, SelectEvent::Confirm(choice): &SelectEvent<Vec<ThemeName>>, cx| {
                    let dark = dark == 1;
                    if let Some(name) = choice
                        && *name != this.picked_theme(dark)
                    {
                        let name = Some(name.clone());
                        this.change(Change::ThemeName { dark, name }, cx);
                    }
                },
            ));
        }
        for (ix, input) in font_inputs.iter().enumerate() {
            subscriptions.push(cx.subscribe(input, move |this, _, event: &InputEvent, cx| {
                match event {
                    InputEvent::Change => this.font_editing[ix] = true,
                    InputEvent::PressEnter { .. } | InputEvent::Blur => this.commit_font(ix, cx),
                    _ => {}
                }
            }));
        }
        for (ix, input) in [&shell, &repo].into_iter().enumerate() {
            subscriptions.push(cx.subscribe(input, move |this, _, event: &InputEvent, cx| {
                match event {
                    InputEvent::Change => this.editing[ix] = true,
                    InputEvent::PressEnter { .. } | InputEvent::Blur => this.commit(ix, cx),
                    _ => {}
                }
            }));
        }
        subscriptions.push(
            cx.subscribe(&command, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => this.editing[2] = true,
                InputEvent::PressEnter { .. } => this.commit_command(cx),
                _ => {}
            }),
        );
        let mut this = Self {
            section,
            focus: cx.focus_handle(),
            data,
            search,
            query: String::new(),
            theme,
            themes,
            font_inputs,
            font_editing: [false; 10],
            font_hints: vec![String::new(); 10],
            processing,
            models: BTreeMap::new(),
            shell,
            repo,
            command,
            advanced: None,
            editing: [false; 3],
            nav_hidden: false,
            stale: true,
            claude: None,
            busy: false,
            mcp_check: Default::default(),
            toggled: HashSet::new(),
            ext_page: None,
            ext_selects: BTreeMap::new(),
            ext_inputs: BTreeMap::new(),
            ext_editing: HashSet::new(),
            _subscriptions: subscriptions,
        };
        this.sync(window, cx);
        this
    }

    /// Shows `data` (a reload of the file): a field being edited keeps its text.
    pub fn set(&mut self, data: SettingsData, cx: &mut Context<Self>) {
        self.data = data;
        self.stale = true;
        cx.notify();
    }

    /// Shows `section`'s page with an empty search.
    pub fn show(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.section = section;
        self.ext_page = None;
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    /// The count the nav shows beside `section`.
    #[cfg(test)]
    pub(crate) fn nav_count(&self, section: Section, cx: &App) -> Option<usize> {
        match section {
            Section::Ai => Some(self.data.agents.len()),
            Section::Extensions => {
                (self.data.extensions.as_ref()).map(|ext| ext.read(cx).store().list().len())
            }
            Section::Plugins => self.claude.as_ref().map(|d| d.plugins.len()),
            Section::Mcp => self.claude.as_ref().map(|d| d.mcp.len()),
            Section::Skills => self.claude.as_ref().map(|d| d.skills.len()),
            Section::Instructions => self.claude.as_ref().map(|d| d.instructions.len()),
            Section::Agents => self.claude.as_ref().map(|d| d.agents.len()),
            Section::Hooks => self.claude.as_ref().map(|d| d.hooks.len()),
            _ => None,
        }
    }

    /// Updates an index lists for installed extensions: the nav shows the number beside
    /// Extensions.
    pub(crate) fn nav_updates(&self, section: Section, cx: &App) -> usize {
        match section {
            Section::Extensions => {
                (self.data.extensions.as_ref()).map_or(0, |ext| ext.read(cx).updates())
            }
            _ => 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn section(&self) -> Section {
        self.section
    }

    pub(crate) fn notice(&self) -> Option<SharedString> {
        self.data.notice.clone()
    }

    pub(crate) fn banner(&self) -> Option<String> {
        (self.data.error.as_ref()).map(|e| format!("settings.toml has an error: {e}"))
    }

    /// Says what the user changed, unless the file is broken: nothing is written over it.
    pub(crate) fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        if self.data.error.is_none() {
            cx.emit(SettingsEvent::Change(change));
        }
    }

    /// The theme in effect for the mode: the one named in the settings, else the bundled one.
    fn picked_theme(&self, dark: bool) -> String {
        let theme = &self.data.settings.theme;
        match (dark, &theme.dark, &theme.light) {
            (true, Some(name), _) | (false, _, Some(name)) => name.clone(),
            (true, ..) => crate::appearance::BUNDLED_DARK.into(),
            _ => crate::appearance::BUNDLED_LIGHT.into(),
        }
    }

    /// Writes font input `ix` (2 per area: family, size); empty removes the key, a size that is
    /// not a number is dropped.
    fn commit_font(&mut self, ix: usize, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.font_editing[ix]) {
            return;
        }
        let text = self.font_inputs[ix].read(cx).value().trim().to_string();
        let key = FONT_AREAS[ix / 2].1;
        let (saved_family, saved_size) = self.saved_font(key);
        let change = if ix.is_multiple_of(2) {
            let family = (!text.is_empty()).then_some(text);
            (family != saved_family).then_some(Change::FontFamily(key, family))
        } else {
            let size = match text.parse::<f32>() {
                Ok(size) if size.is_finite() => Some(size),
                _ if text.is_empty() => None,
                _ => {
                    // Not a number: show the saved size again.
                    self.stale = true;
                    cx.notify();
                    return;
                }
            };
            (size != saved_size).then_some(Change::FontSize(key, size))
        };
        if let Some(change) = change {
            self.change(change, cx);
        }
    }

    /// The family and size the settings set for `key`.
    fn saved_font(&self, key: FontKey) -> (Option<String>, Option<f32>) {
        let s = &self.data.settings;
        let (family, size) = match key {
            FontKey::Interface => (&s.interface.font_family, s.interface.font_size),
            FontKey::Editor => (&s.editor.font_family, s.editor.font_size),
            FontKey::Terminal => (&s.terminal.font_family, s.terminal.font_size),
            FontKey::Chat => (&s.conversation.font_family, s.conversation.font_size),
            FontKey::ChatCode => (
                &s.conversation.code_font_family,
                s.conversation.code_font_size,
            ),
        };
        (family.clone(), size)
    }

    fn commit(&mut self, ix: usize, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.editing[ix]) {
            return;
        }
        let text = match ix {
            0 => path_field::value(&self.shell, cx),
            _ => self.repo.read(cx).value().trim().to_string(),
        };
        let value = (!text.is_empty()).then_some(text);
        self.change(
            if ix == 0 {
                Change::Shell(value)
            } else {
                Change::UpdatesRepo(value)
            },
            cx,
        );
    }

    /// The shell: typed or picked; a saved path that is gone shows in red.
    fn shell_field(&self, off: bool, cx: &mut Context<Self>) -> PathField {
        let saved = self
            .data
            .settings
            .terminal
            .shell
            .as_deref()
            .unwrap_or_default();
        let gone = saved.contains(['/', '\\']) && !Path::new(saved).exists();
        let this = cx.entity().downgrade();
        PathField::new("settings-shell-path", &self.shell, Pick::File)
            .disabled(off)
            .error(gone.then(|| "This file no longer exists.".into()))
            .on_change(move |_, cx| {
                this.update(cx, |this, cx| {
                    this.editing[0] = true;
                    this.commit(0, cx)
                })
                .ok();
            })
    }

    /// The run goes through the reload, which asks for approval.
    fn commit_command(&mut self, cx: &mut Context<Self>) {
        self.editing[2] = false;
        let command = self.command.read(cx).value().trim().to_string();
        if let Some(agent) = self.advanced.clone()
            && !command.is_empty()
        {
            self.change(Change::AgentCommand { agent, command }, cx);
        }
    }

    fn toggle_advanced(&mut self, id: &str, cx: &mut Context<Self>) {
        self.advanced = (self.advanced.as_deref() != Some(id)).then(|| id.to_string());
        self.editing[2] = false;
        self.stale = true;
        cx.notify();
    }

    /// The theme selects list what the catalog loaded now.
    fn sync_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_global::<ThemeCatalog>() {
            return;
        }
        for (dark, select) in self.themes.clone().into_iter().enumerate() {
            let mode = if dark == 1 {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            let names = ThemeCatalog::global(cx).names(mode);
            let items = names.iter().map(|n| ThemeName(n.to_string())).collect();
            let picked = self.picked_theme(dark == 1);
            select.update(cx, |s, cx| {
                s.set_items(items, window, cx);
                s.set_selected_value(&picked, window, cx);
            });
        }
    }

    /// Each font field shows what the settings set, and the value in effect as its placeholder.
    fn sync_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let faces = cx.try_global::<Fonts>().map(|f| f.0.clone());
        for (area, (_, key, _)) in FONT_AREAS.iter().enumerate() {
            let (family, size) = self.saved_font(*key);
            let effective = faces.as_ref().map(|f| {
                let face = [&f.ui, &f.editor, &f.terminal, &f.chat, &f.chat_code][area];
                (face.family.clone(), face.size.to_string())
            });
            let (family_hint, size_hint) = effective.unwrap_or_default();
            let shown = [
                family.unwrap_or_default(),
                size.map(|s| s.to_string()).unwrap_or_default(),
            ];
            for (ix, (text, hint)) in [(0, (&shown[0], family_hint)), (1, (&shown[1], size_hint))] {
                let ix = area * 2 + ix;
                let (input, text) = (self.font_inputs[ix].clone(), text.clone());
                let editing = self.font_editing[ix];
                self.font_hints[ix] = hint.clone();
                input.update(cx, |i, cx| {
                    i.set_placeholder(hint, window, cx);
                    if !editing {
                        i.set_value(text, window, cx);
                    }
                });
            }
        }
    }

    fn sync_models(&mut self, row: &AgentRow, window: &mut Window, cx: &mut Context<Self>) {
        let items = model_choices(row);
        let current = row.default_model.clone().unwrap_or_default();
        let select = match self.models.get(&row.id) {
            Some(select) => {
                select.update(cx, |s, cx| s.set_items(items, window, cx));
                select.clone()
            }
            None => {
                let select = cx.new(|cx| SelectState::new(items, None, window, cx));
                let agent = row.id.clone();
                self._subscriptions.push(cx.subscribe(
                    &select,
                    move |this, _, event: &SelectEvent<Vec<ModelChoice>>, cx| {
                        let SelectEvent::Confirm(Some(id)) = event else {
                            return;
                        };
                        let model = (!id.is_empty()).then(|| id.clone());
                        if model != this.data.settings.models.get(&agent).cloned() {
                            this.change(
                                Change::Model {
                                    agent: agent.clone(),
                                    model,
                                },
                                cx,
                            );
                        }
                    },
                ));
                self.models.insert(row.id.clone(), select.clone());
                select
            }
        };
        select.update(cx, |s, cx| s.set_selected_value(&current, window, cx));
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stale = false;
        let settings = &self.data.settings;
        let theme = settings.theme.mode;
        self.theme
            .update(cx, |s, cx| s.set_selected_value(&theme, window, cx));
        let processing = settings.conversation.processing;
        self.processing
            .update(cx, |s, cx| s.set_selected_value(&processing, window, cx));
        self.sync_themes(window, cx);
        self.sync_fonts(window, cx);
        for row in self.data.agents.clone() {
            self.sync_models(&row, window, cx);
        }
        let settings = &self.data.settings;
        let texts = [
            settings.terminal.shell.clone(),
            settings.updates.repo.clone(),
        ];
        for (ix, input) in [self.shell.clone(), self.repo.clone()]
            .into_iter()
            .enumerate()
        {
            if !self.editing[ix] {
                let text = texts[ix].clone().unwrap_or_default();
                match ix {
                    0 => path_field::set(&input, &text, window, cx),
                    _ => input.update(cx, |i, cx| i.set_value(text, window, cx)),
                }
            }
        }
        let advanced =
            (self.advanced.as_ref()).and_then(|id| self.data.agents.iter().find(|a| &a.id == id));
        if let Some(row) = advanced
            && !self.editing[2]
        {
            let text = row.command.clone();
            (self.command).update(cx, |i, cx| i.set_value(text, window, cx));
        }
        self.sync_ext(window, cx);
    }

    /// Says an extension setting changed, unless the file is broken (as `change`).
    fn ext_change(
        &mut self,
        ext: ExtId,
        key: String,
        value: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.data.error.is_none() {
            cx.emit(SettingsEvent::ExtSetting { ext, key, value });
        }
    }

    /// The saved value of a string or select.
    fn ext_value(&self, ext: &ExtId, key: &str) -> Option<String> {
        let page = self.data.ext_pages.iter().find(|p| &p.id == ext)?;
        let field = page.fields.iter().find(|f| f.spec.key == key)?;
        field.value.clone()
    }

    fn commit_ext(&mut self, ext: &ExtId, key: &str, cx: &mut Context<Self>) {
        let at = (ext.as_str().to_string(), key.to_string());
        if !self.ext_editing.remove(&at) {
            return;
        }
        let Some(input) = self.ext_inputs.get(&at) else {
            return;
        };
        let text = input.read(cx).value().trim().to_string();
        let value = (!text.is_empty()).then_some(text);
        if value != self.ext_value(ext, key) {
            self.ext_change(ext.clone(), key.to_string(), value, cx);
        }
    }

    /// Each select and text field of the extension pages shows the saved value; they are made
    /// the first time a page lists them.
    fn sync_ext(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for page in self.data.ext_pages.clone() {
            for field in &page.fields {
                let at = (page.id.as_str().to_string(), field.spec.key.clone());
                let (ext, key) = (page.id.clone(), field.spec.key.clone());
                let value = field.value.clone().unwrap_or_default();
                match field.spec.kind {
                    SettingKind::Select(_) => {
                        let (items, _) = ext_choices(field);
                        let select = match self.ext_selects.get(&at) {
                            Some(select) => select.clone(),
                            None => {
                                let select =
                                    cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
                                self._subscriptions.push(cx.subscribe(
                                    &select,
                                    move |this, _, event: &SelectEvent<Vec<ExtChoice>>, cx| {
                                        let SelectEvent::Confirm(Some(v)) = event else {
                                            return;
                                        };
                                        if this.ext_value(&ext, &key).as_ref() != Some(v) {
                                            let (ext, key) = (ext.clone(), key.clone());
                                            this.ext_change(ext, key, Some(v.clone()), cx);
                                        }
                                    },
                                ));
                                self.ext_selects.insert(at, select.clone());
                                select
                            }
                        };
                        select.update(cx, |s, cx| {
                            s.set_items(items, window, cx);
                            s.set_selected_value(&value, window, cx);
                        });
                    }
                    SettingKind::String => {
                        let input = match self.ext_inputs.get(&at) {
                            Some(input) => input.clone(),
                            None => {
                                let input = cx.new(|cx| InputState::new(window, cx));
                                let mark = at.clone();
                                self._subscriptions.push(cx.subscribe(
                                    &input,
                                    move |this, _, event: &InputEvent, cx| match event {
                                        InputEvent::Change => {
                                            this.ext_editing.insert(mark.clone());
                                        }
                                        InputEvent::PressEnter { .. } | InputEvent::Blur => {
                                            this.commit_ext(&ext, &key, cx)
                                        }
                                        _ => {}
                                    },
                                ));
                                self.ext_inputs.insert(at.clone(), input.clone());
                                input
                            }
                        };
                        if !self.ext_editing.contains(&at) {
                            input.update(cx, |i, cx| i.set_value(value, window, cx));
                        }
                    }
                    SettingKind::Secret => {}
                }
            }
        }
    }

    fn row(
        &self,
        label: &'static str,
        selector: &'static str,
        control: impl IntoElement,
        cx: &App,
    ) -> Div {
        let hint = ROWS.iter().find(|r| r.2 == label).map_or("", |r| r.3);
        let left = named(
            label,
            (!hint.is_empty()).then(|| hint.into()),
            &self.query,
            cx,
        );
        setting(left, control).debug_selector(move || selector.into())
    }

    /// An agent's lines in the shared card: the radio, status, Test and default model, then its own
    /// lines indented under it.
    fn agent_row(&self, row: &AgentRow, cx: &mut Context<Self>) -> Vec<Div> {
        let id = row.id.clone();
        let test = row.id.clone();
        let (off, muted) = (self.data.error.is_some(), cx.theme().muted_foreground);
        let login = builtin(&row.id).map(|a| a.login);
        let title = match &row.extension {
            Some(ext) => format!("{} ({ext})", row.label),
            None => row.label.clone(),
        };
        let install = builtin(&row.id)
            .filter(|_| row.status == RowStatus::CliNotFound)
            .map(|a| div().text_color(muted).child(a.install));
        let warn = warning(row).map(|w| campo::status(Tone::Warning, false, w, cx));
        let selector = format!("settings-agent-{}", row.id);
        let test_selector = format!("settings-test-{}", row.id);
        // Under the name, past the radio.
        let indent = px(24.);
        let adapter = row.adapter.as_ref().map(|a| {
            let selector = format!("settings-adapter-{}", row.id);
            div()
                .debug_selector(move || selector)
                .pl(indent)
                .text_size(fonts::ui(cx, 12.))
                .text_color(muted)
                .child(format!("Adapter {a}"))
        });
        let adapter_note = row.adapter_note.as_ref().map(|note| {
            let selector = format!("settings-adapter-note-{}", row.id);
            div()
                .debug_selector(move || selector)
                .pl(indent)
                .text_size(fonts::ui(cx, 12.))
                .text_color(muted)
                .child(note.clone())
        });
        let tone = match row.status {
            RowStatus::Ready => Tone::Success,
            RowStatus::SignedOut => Tone::Warning,
            RowStatus::Failed(_) | RowStatus::CliNotFound => Tone::Danger,
            _ => Tone::Neutral,
        };
        let busy = row.status == RowStatus::Starting;
        let name = v_flex()
            .gap(px(2.))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .debug_selector(move || selector)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(
                                Radio::new(SharedString::from(format!("agent-{}", row.id)))
                                    .label(title)
                                    .checked(row.is_default)
                                    .disabled(off)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.change(Change::DefaultAgent(id.clone()), cx)
                                    })),
                            ),
                    )
                    .children(
                        row.is_default
                            .then(|| campo::badge("Default", Tone::Info, cx).rounded_full()),
                    ),
            )
            .children(adapter)
            .children(adapter_note);
        let status = h_flex()
            .gap_2()
            .items_center()
            .child(campo::status(tone, busy, row.status.text(login), cx))
            .child(
                div().debug_selector(move || test_selector).child(
                    pill_button(
                        Button::new(SharedString::from(format!("test-{}", row.id)))
                            .small()
                            .label("Test"),
                        cx,
                    )
                    .on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(SettingsEvent::Test(test.clone()))),
                    ),
                ),
            )
            .child(self.default_model(row, cx));
        let mut lines = vec![setting(name, status)];
        lines.extend(warn.map(|w| sub_setting(w, div(), cx)));
        lines.extend(install.map(|i| sub_setting(i, div(), cx)));
        if row.extension.is_none() {
            lines.extend(self.advanced(row, cx));
        }
        lines
    }

    /// The model popup at the end of an agent's header row (a disabled one until models are known).
    fn default_model(&self, row: &AgentRow, cx: &mut Context<Self>) -> Div {
        let selector = format!("settings-model-{}", row.id);
        let control = match (row.models.is_empty(), self.models.get(&row.id)) {
            (false, Some(select)) => field(popup(
                Select::new(select)
                    .small()
                    .disabled(self.data.error.is_some()),
                cx,
            )),
            _ => field(popup(
                h_flex()
                    .px_3()
                    .items_center()
                    .overflow_hidden()
                    .text_size(fonts::ui(cx, 12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        div()
                            .truncate()
                            .child("Start a session or press Test to see the models."),
                    ),
                cx,
            )),
        };
        control.debug_selector(move || selector)
    }

    /// Folded: the command, which Enter asks to run.
    fn advanced(&self, row: &AgentRow, cx: &mut Context<Self>) -> Vec<Div> {
        let open = self.advanced.as_deref() == Some(row.id.as_str());
        let id = row.id.clone();
        let muted = cx.theme().muted_foreground;
        let toggle = h_flex()
            .id(ElementId::Name(format!("advanced-{}", row.id).into()))
            .gap_1()
            .items_center()
            .cursor_pointer()
            .text_size(fonts::ui(cx, 12.))
            .text_color(muted)
            .hover(|el| el.text_color(cx.theme().foreground))
            .child(
                gpui_kit::component::Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .with_size(px(14.)),
            )
            .child("Advanced")
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_advanced(&id, cx)))
            .test_support();
        let mut lines = vec![sub_setting(h_flex().child(toggle), div(), cx)];
        if open {
            let selector = format!("settings-command-{}", row.id);
            let command = h_flex()
                .debug_selector(move || selector)
                .gap(px(24.))
                .items_center()
                .child(div().w(px(110.)).flex_none().child("Command"))
                .child(
                    div().flex_1().child(campo::field(
                        Input::new(&self.command)
                            .small()
                            .disabled(self.data.error.is_some()),
                        false,
                        cx,
                    )),
                );
            lines.push(sub_fill(command, cx));
        }
        lines
    }

    /// The version and what the last check found on the left; the one button that fits it.
    fn version_row(&self, cx: &mut Context<Self>) -> Div {
        let status = &self.data.update;
        let (label, page) = match status {
            UpdateStatus::Ready(_) => ("Restart now", None),
            UpdateStatus::Available { release, .. } => {
                ("Open release page", Some(release.page.clone()))
            }
            _ => ("Check now", None),
        };
        let ready = matches!(status, UpdateStatus::Ready(_));
        let busy = matches!(status, UpdateStatus::Checking);
        let button = pill_button(Button::new("settings-update-action").label(label), cx)
            .disabled(busy)
            .on_click(cx.listener(move |_, _, _, cx| match &page {
                Some(page) => cx.open_url(page),
                None if ready => cx.emit(SettingsEvent::RestartToUpdate),
                None => cx.emit(SettingsEvent::CheckUpdates),
            }));
        // A blocked copy opens the release page, but "turn on admin rights and install the next
        // update from here" needs a way to look again without reopening wai.
        let blocked_page = matches!(status, UpdateStatus::Available { why: Some(_), .. });
        let check = blocked_page.then(|| {
            pill_button(Button::new("settings-update-check").label("Check now"), cx)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::CheckUpdates)))
        });
        let muted = cx.theme().muted_foreground;
        let color = |status: &UpdateStatus| match status {
            UpdateStatus::Failed(_) => cx.theme().danger,
            _ => muted,
        };
        let text = |id: &'static str, line: String, color| {
            div()
                .id(id)
                .aria_label(line.clone())
                .test_support()
                .text_size(fonts::ui(cx, 12.))
                .text_color(color)
                .child(line)
        };
        let status_line = status
            .line()
            .map(|line| text("settings-update-status", line, color(status)));
        // `Available` already carries the sentence; otherwise it shows on its own.
        let shown = matches!(
            status,
            UpdateStatus::Available { why: Some(_), .. } | UpdateStatus::Ready(_)
        );
        let blocker = (self.data.update_blocker.clone())
            .filter(|_| !shown)
            .map(|why| text("settings-update-blocker", why, muted));
        let left = named(
            "Version",
            Some(format!("wai {}", crate::bars::version()).into()),
            &self.query,
            cx,
        )
        .children(status_line)
        .children(blocker);
        setting(left, h_flex().gap_2().children(check).child(button))
            .debug_selector(|| "settings-update".into())
    }

    /// An area's family and size fields.
    fn font_row(&self, label: &str, off: bool, cx: &App) -> Div {
        let area = FONT_AREAS
            .iter()
            .position(|(l, ..)| *l == label)
            .unwrap_or(0);
        let id = FONT_AREAS[area].2;
        let (family, size) = (&self.font_inputs[area * 2], &self.font_inputs[area * 2 + 1]);
        let controls = h_flex()
            .gap_2()
            .child(field(campo::field(
                Input::new(family).small().disabled(off),
                false,
                cx,
            )))
            .child(div().w(px(80.)).child(campo::field(
                Input::new(size).small().disabled(off),
                false,
                cx,
            )));
        let selector = format!("settings-font-{id}");
        let left = named(label.to_string(), Some(FONT_HINT.into()), &self.query, cx);
        setting(left, controls).debug_selector(move || selector.clone())
    }

    fn rows(&self, label: &str, cx: &mut Context<Self>) -> Div {
        let off = self.data.error.is_some();
        match label {
            "Mode" => {
                let now = self.data.settings.theme.mode;
                let choices = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];
                let this = cx.entity().downgrade();
                let control = campo::segmented(
                    [
                        ("settings-mode-system", "System", now == choices[0]),
                        ("settings-mode-light", "Light", now == choices[1]),
                        ("settings-mode-dark", "Dark", now == choices[2]),
                    ],
                    move |ix, _, cx| {
                        this.update(cx, |this, cx| {
                            if choices[ix] != this.data.settings.theme.mode {
                                this.change(Change::ThemeMode(choices[ix]), cx);
                            }
                        })
                        .ok();
                    },
                    cx,
                );
                self.row("Mode", "settings-theme", control.opacity(opacity(off)), cx)
            }
            "Light theme" => self.row(
                "Light theme",
                "settings-theme-light",
                field(popup(
                    Select::new(&self.themes[0]).small().disabled(off),
                    cx,
                )),
                cx,
            ),
            "Dark theme" => self.row(
                "Dark theme",
                "settings-theme-dark",
                field(popup(
                    Select::new(&self.themes[1]).small().disabled(off),
                    cx,
                )),
                cx,
            ),
            "Themes folder" => self.row(
                "Themes folder",
                "settings-themes-folder",
                h_flex()
                    .gap(px(8.))
                    .child(
                        // The mockup's read-only `.path-field`: 240 px, mono, `~` for the home.
                        popup(div().w(px(240.)).px_3().flex().items_center(), cx)
                            .id("settings-themes-path")
                            .font_family(fonts::editor_family(cx))
                            .text_size(fonts::editor(cx, 12.))
                            .child(div().min_w_0().truncate().child(crate::path_field::shorten(
                                &self.data.themes_dir.to_string_lossy(),
                                dirs::home_dir().as_deref(),
                            )))
                            .test_support(),
                    )
                    .child(
                        pill_button(
                            Button::new("settings-themes-open").label("Open themes folder"),
                            cx,
                        )
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenThemes))),
                    ),
                cx,
            ),
            "Colors" => self.row(
                "Colors",
                "settings-colors",
                pill_button(
                    Button::new("settings-colors-open").label("Open settings.toml"),
                    cx,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenFile))),
                cx,
            ),
            "Interface" | "Editor" | "Terminal" | "Chat" | "Code in Chat" => {
                self.font_row(label, off, cx)
            }
            "Processing" => {
                let now = self.data.settings.conversation.processing;
                let choices = [Processing::Steps, Processing::Grouped, Processing::Hidden];
                let this = cx.entity().downgrade();
                let control = campo::segmented(
                    [
                        ("settings-steps-steps", "Step by step", now == choices[0]),
                        ("settings-steps-grouped", "Grouped", now == choices[1]),
                        ("settings-steps-hidden", "Hidden", now == choices[2]),
                    ],
                    move |ix, _, cx| {
                        this.update(cx, |this, cx| {
                            if choices[ix] != this.data.settings.conversation.processing {
                                this.change(Change::Processing(choices[ix]), cx);
                            }
                        })
                        .ok();
                    },
                    cx,
                );
                self.row(
                    "Processing",
                    "settings-processing",
                    control.opacity(opacity(off)),
                    cx,
                )
            }
            "Shell" => self.row(
                "Shell",
                "settings-shell",
                field(self.shell_field(off, cx)),
                cx,
            ),
            "Automatic updates" => self.row(
                "Automatic updates",
                "settings-updates-check",
                Switch::new("settings-updates-switch")
                    .checked(self.data.settings.updates.check)
                    .disabled(off)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.change(Change::UpdatesCheck(*on), cx)
                    })),
                cx,
            ),
            "Open links in wai" => self.row(
                "Open links in wai",
                "settings-open-links",
                Switch::new("settings-open-links-switch")
                    .checked(self.data.settings.browser.open_links)
                    .disabled(off)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.change(Change::OpenLinks(*on), cx)
                    })),
                cx,
            ),
            "Version" => self.version_row(cx),
            "Diagnostics" => self.row(
                "Diagnostics",
                "settings-diagnostics",
                pill_button(
                    Button::new("settings-diagnostics-copy").label("Copy diagnostics"),
                    cx,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::CopyDiagnostics))),
                cx,
            ),
            _ => self.row(
                "Repository",
                "settings-updates-repo",
                field(campo::field(
                    Input::new(&self.repo).small().disabled(off),
                    false,
                    cx,
                )),
                cx,
            ),
        }
    }
}

/// A button as a capsule: settings buttons are capsules, the 28 px default otherwise.
fn pill_button(b: Button, cx: &App) -> Button {
    campo::button(b, cx).rounded_full()
}

/// A select as a popup capsule: glass fill, hairline.
fn popup<E: Styled>(el: E, cx: &App) -> E {
    campo::field(el, false, cx)
        .rounded_full()
        .bg(campo::glass(cx))
}

/// A control dimmed while the file cannot be written.
fn opacity(off: bool) -> f32 {
    if off { 0.5 } else { 1. }
}

/// Whether `row` of `ROWS` answers a lowercase `query`: its label, what it says or its card.
fn row_matches(row: &(Section, &str, &str, &str), query: &str) -> bool {
    let has = |s: &str| s.to_lowercase().contains(query);
    has(row.1) || has(row.2) || has(row.3)
}

impl SettingsView {
    /// How many rows of `section` answer `query`: the count the nav shows while searching.
    fn hits(&self, section: Section, query: &str, cx: &App) -> usize {
        let rows = ROWS
            .iter()
            .filter(|r| r.0 == section && row_matches(r, query))
            .count();
        match section {
            Section::Ai => {
                let agents = (self.data.agents.iter())
                    .filter(|a| a.label.to_lowercase().contains(query))
                    .count();
                agents + usize::from(file_row_matches(query))
            }
            Section::Plugins
            | Section::Mcp
            | Section::Skills
            | Section::Instructions
            | Section::Agents
            | Section::Hooks => self.claude_hits(section, query),
            _ => {
                let _ = cx;
                rows
            }
        }
    }

    /// The body of `section`'s page: with a `query`, only what answers it.
    fn page(&self, section: Section, query: &str, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let searching = !query.is_empty();
        // Rows with the same card title share a card.
        let mut cards: Vec<(&str, Vec<Div>)> = Vec::new();
        for (_, title, label, _) in ROWS
            .iter()
            .filter(|r| r.0 == section && row_matches(r, query))
        {
            let row = self.rows(label, cx);
            match cards.last_mut() {
                Some((t, rows)) if t == title => rows.push(row),
                _ => cards.push((title, vec![row])),
            }
        }
        let cards: Vec<_> = (cards.into_iter())
            .map(|(title, rows)| titled(title, card(rows, cx), None, cx))
            .collect();
        let ai = section == Section::Ai;
        let soon_page = section.is_soon();
        let claude_page = matches!(
            section,
            Section::Plugins
                | Section::Mcp
                | Section::Skills
                | Section::Instructions
                | Section::Agents
                | Section::Hooks
        );
        let agents: Vec<_> = if ai {
            (self.data.agents.iter())
                .filter(|a| a.label.to_lowercase().contains(query))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let agents = (!agents.is_empty()).then(|| {
            titled(
                "Agents",
                card(
                    agents
                        .iter()
                        .flat_map(|a| self.agent_row(a, cx))
                        .collect::<Vec<_>>(),
                    cx,
                ),
                None,
                cx,
            )
        });
        let project = (ai && !searching)
            .then(|| self.data.project_default.as_deref().map(agent_label))
            .flatten()
            .map(|a| {
                h_flex()
                    .gap_2()
                    .items_start()
                    .px_4()
                    .py_3()
                    .rounded(px(10.))
                    .bg(aurora::noite_2(cx))
                    .border_1()
                    .border_color(aurora::borda(cx))
                    .child(
                        Icon::new(Lucide::Info)
                            .with_size(px(16.))
                            .text_color(aurora::ceu(cx)),
                    )
                    .child(
                        v_flex()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("This project uses {a}.")),
                            )
                            .child(div().text_size(fonts::ui(cx, 12.)).text_color(muted).child(
                                "New sessions here start with it unless you pick another agent in the draft.",
                            )),
                    )
            });
        let notice = (ai && !searching)
            .then(|| self.notice())
            .flatten()
            .map(|n| campo::status(Tone::Warning, false, n, cx));
        let advanced = (ai && (!searching || file_row_matches(query))).then(|| {
            let file = setting(
                named(FILE_ROW.0, Some(FILE_ROW.1.into()), &self.query, cx),
                pill_button(Button::new("settings-open-file").label("Open"), cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenFile))),
            );
            titled("Advanced", card([file], cx), None, cx)
        });
        v_flex()
            .gap(px(22.))
            .children(notice)
            .children(project)
            .children(agents)
            .children(cards)
            .children(soon_page.then(|| {
                v_flex()
                    .debug_selector(|| "settings-soon-page".into())
                    .items_center()
                    .gap_2()
                    .py(px(40.))
                    .child(aurora::soon(cx))
                    .child(
                        div()
                            .text_size(fonts::ui(cx, 22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Not in wai yet"),
                    )
                    .child(div().text_color(muted).child(soon_text(section)))
            }))
            .children(claude_page.then(|| self.claude_page(section, query, cx)))
            .children(advanced)
    }

    /// One nav row: the section's tile and name, then its tag or count.
    fn nav_item(
        &self,
        s: Section,
        selected: bool,
        count: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (kind, icon) = s.tile();
        let updates = self.nav_updates(s, cx);
        let (on, boreal) = (aurora::on_boreal(cx), aurora::boreal(cx));
        let hover = cx.theme().list_hover;
        let faint = aurora::nevoa(cx);
        let (ink, chip, chip_ink) = match selected {
            true => (on, on.opacity(0.22), on),
            false => (aurora::tinta(cx), aurora::vidro(cx), aurora::tinta_2(cx)),
        };
        h_flex()
            .id(ElementId::Name(format!("settings-nav-{}", s.key()).into()))
            .h(px(32.))
            .px(px(8.))
            .gap_2()
            .items_center()
            .rounded(px(8.))
            .cursor_pointer()
            .text_size(fonts::ui(cx, 13.))
            .text_color(ink)
            .when(selected, |el| el.bg(boreal))
            .when(!selected, |el| el.hover(move |el| el.bg(hover)))
            .child(campo::tile(kind, icon, cx))
            .child(div().flex_1().min_w_0().child(s.title()))
            .children((updates > 0).then(|| {
                div()
                    .id(ElementId::Name(
                        format!("settings-nav-updates-{}", s.key()).into(),
                    ))
                    .debug_selector(move || format!("settings-nav-dot-{}", s.key()))
                    .aria_label(format!("{updates} updates"))
                    .px(px(6.))
                    .rounded_full()
                    .bg(match selected {
                        true => on,
                        false => boreal,
                    })
                    .text_size(fonts::ui(cx, 11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(match selected {
                        true => boreal,
                        false => on,
                    })
                    .child(format!("{updates} new"))
            }))
            .children(s.is_soon().then(|| {
                div()
                    .px(px(6.))
                    .rounded_full()
                    .bg(chip)
                    .text_size(fonts::ui(cx, 11.))
                    .text_color(match selected {
                        true => chip_ink,
                        false => faint,
                    })
                    .child("Soon")
            }))
            .children(count.map(|n| {
                div()
                    .min_w(px(20.))
                    .px(px(6.))
                    .rounded_full()
                    .bg(chip)
                    .text_size(fonts::ui(cx, 11.))
                    .text_align(TextAlign::Center)
                    .text_color(chip_ink)
                    .child(n.to_string())
            }))
            .on_click(cx.listener(move |this, _, window, cx| match s {
                Section::Extensions => cx.emit(SettingsEvent::OpenExtensions),
                _ => this.show(s, window, cx),
            }))
            .test_support()
            .into_any_element()
    }

    /// An extension page's nav row: its first panel's icon (else the Extensions tile) and name.
    fn ext_nav_item(&self, page: &ExtPage, selected: bool, cx: &mut Context<Self>) -> AnyElement {
        let (on, boreal, hover) = (
            aurora::on_boreal(cx),
            aurora::boreal(cx),
            cx.theme().list_hover,
        );
        let tile = match &page.icon {
            Some(PanelIcon::Lucide(icon)) => campo::tile(campo::Tile::Orange, *icon, cx),
            // As `campo::tile`, with the extension's own glyph.
            Some(PanelIcon::Svg(path)) => div()
                .flex_none()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(campo::Tile::Orange.color(cx))
                .child(
                    svg()
                        .external_path(path.clone())
                        .size(px(14.))
                        .text_color(aurora::noite(cx)),
                ),
            None => campo::tile(campo::Tile::Orange, Lucide::Blocks, cx),
        };
        let id = page.id.clone();
        h_flex()
            .id(ElementId::Name(
                format!("settings-nav-ext-{}", page.id.as_str()).into(),
            ))
            .aria_label(page.name.clone())
            .h(px(32.))
            .px(px(8.))
            .gap_2()
            .items_center()
            .rounded(px(8.))
            .cursor_pointer()
            .text_size(fonts::ui(cx, 13.))
            .text_color(if selected { on } else { aurora::tinta(cx) })
            .when(selected, |el| el.bg(boreal))
            .when(!selected, |el| el.hover(move |el| el.bg(hover)))
            .child(tile)
            .child(div().flex_1().min_w_0().child(page.name.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.ext_page = Some(id.clone());
                this.search.update(cx, |s, cx| s.set_value("", window, cx));
                cx.notify();
            }))
            .test_support()
            .into_any_element()
    }

    /// An extension's page: a row per declared setting. A secret is never on screen: Paste puts
    /// the clipboard's text in the credential store, and a saved one shows as a mask.
    fn ext_page_body(&self, page: &ExtPage, cx: &mut Context<Self>) -> Div {
        let off = self.data.error.is_some();
        let muted = cx.theme().muted_foreground;
        let rows = page.fields.iter().map(|f| {
            let spec = &f.spec;
            let id = format!("settings-ext-{}-{}", page.id.as_str(), spec.key);
            let (control, note) = match &spec.kind {
                SettingKind::Select(_) => {
                    let at = (page.id.as_str().to_string(), spec.key.clone());
                    let control = (self.ext_selects.get(&at)).map(|s| {
                        field(popup(Select::new(s).small().disabled(off), cx)).into_any_element()
                    });
                    (control, ext_choices(f).1)
                }
                SettingKind::String => {
                    let at = (page.id.as_str().to_string(), spec.key.clone());
                    let control = (self.ext_inputs.get(&at)).map(|i| {
                        field(campo::field(Input::new(i).small().disabled(off), false, cx))
                            .into_any_element()
                    });
                    (control, None)
                }
                SettingKind::Secret => {
                    let off = off || !page.store;
                    let paste = |label: &str, button: &str, cx: &mut Context<Self>| {
                        let (ext, key) = (page.id.clone(), spec.key.clone());
                        pill_button(
                            Button::new(SharedString::from(format!("{id}-{button}"))),
                            cx,
                        )
                        .small()
                        .label(label.to_string())
                        .disabled(off)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let text = cx.read_from_clipboard().and_then(|c| c.text());
                            if let Some(value) = text.as_deref().and_then(clean_secret) {
                                this.ext_change(ext.clone(), key.clone(), Some(value), cx);
                            }
                        }))
                    };
                    let control = match f.saved {
                        false => h_flex().child(paste("Paste from clipboard", "paste", cx)),
                        true => {
                            let (ext, key) = (page.id.clone(), spec.key.clone());
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("{id}-mask").into()))
                                        .aria_label("Saved")
                                        .text_color(muted)
                                        .child("••••••••")
                                        .test_support(),
                                )
                                .child(paste("Replace", "replace", cx))
                                .child(
                                    pill_button(
                                        Button::new(SharedString::from(format!("{id}-clear"))),
                                        cx,
                                    )
                                    .small()
                                    .label("Clear")
                                    .disabled(off)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.ext_change(ext.clone(), key.clone(), None, cx)
                                        },
                                    )),
                                )
                        }
                    };
                    let note = (!page.store).then(|| "No credential store on this system".into());
                    (Some(control.into_any_element()), note)
                }
            };
            let note = note.map(|note: String| {
                div()
                    .id(ElementId::Name(format!("{id}-note").into()))
                    .aria_label(note.clone())
                    .text_size(fonts::ui(cx, 12.))
                    .text_color(muted)
                    .child(note)
                    .test_support()
            });
            let hint = spec.description.clone().map(SharedString::from);
            let left = v_flex()
                .gap(px(2.))
                .child(named(spec.label.clone(), hint, "", cx))
                .children(note);
            div().child(
                setting(left, div().children(control))
                    .id(ElementId::Name(id.into()))
                    .test_support(),
            )
        });
        let rows: Vec<_> = rows.collect();
        titled("", card(rows, cx), None, cx)
    }
}

/// Whether the AI page's file row answers a lowercase `query`.
fn file_row_matches(query: &str) -> bool {
    FILE_ROW.0.contains(query) || FILE_ROW.1.to_lowercase().contains(query)
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.stale {
            self.sync(window, cx);
        }
        let query = self.search.read(cx).value().trim().to_lowercase();
        self.query = query.clone();
        let searching = !query.is_empty();
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let faint = aurora::nevoa_2(cx);
        // Searching: every page with a match, with its count. Else the current page alone.
        let found: Vec<(Section, usize)> = NAV
            .iter()
            .flat_map(|(_, sections)| sections.iter().copied())
            .filter_map(|s| {
                let n = self.hits(s, &query, cx);
                (n > 0).then_some((s, n))
            })
            .collect();
        let total: usize = found.iter().map(|(_, n)| n).sum();
        let section = match found.iter().any(|(s, _)| *s == self.section) {
            _ if !searching => self.section,
            true => self.section,
            false => found.first().map_or(self.section, |(s, _)| *s),
        };
        // An extension's page, shown instead of the section; not searched.
        let ext_shown = (self.ext_page.as_ref())
            .filter(|_| !searching)
            .and_then(|id| self.data.ext_pages.iter().find(|p| &p.id == id))
            .cloned();
        let mut nav = Vec::new();
        for (label, sections) in NAV {
            let mut items = Vec::new();
            for &s in *sections {
                let count = match searching {
                    true => match found.iter().find(|(f, _)| *f == s) {
                        Some((_, n)) => Some(*n),
                        None => continue,
                    },
                    // ponytail: counts show only while searching; the page lists its own rows.
                    false => None,
                };
                let selected = s == section && ext_shown.is_none();
                items.push(self.nav_item(s, selected, count, cx));
                if s == Section::Extensions && !searching {
                    for page in self.data.ext_pages.clone() {
                        let selected = ext_shown.as_ref().is_some_and(|p| p.id == page.id);
                        items.push(self.ext_nav_item(&page, selected, cx));
                    }
                }
            }
            if items.is_empty() {
                continue;
            }
            nav.push(
                v_flex()
                    .child(
                        div()
                            .px(px(8.))
                            .pt(px(10.))
                            .pb(px(2.))
                            .text_size(fonts::ui(cx, 12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(faint)
                            .child(*label),
                    )
                    .children(items),
            );
        }
        let banner = self.banner().map(|text| {
            h_flex()
                .justify_between()
                .items_center()
                .gap_4()
                .px_3()
                .py_2()
                .rounded(px(10.))
                .border_1()
                .border_color(danger.opacity(0.4))
                .bg(danger.opacity(0.08))
                .child(campo::status(Tone::Danger, false, text, cx))
                .child(
                    pill_button(Button::new("settings-error-open").small().label("Open"), cx)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenFile))),
                )
        });
        let lead = match searching {
            true => format!(
                "Showing matches for \u{201c}{}\u{201d} across all pages.",
                query
            ),
            false if ext_shown.is_some() => "What this extension lets you set. Secrets go to \
                the system's credential store, never to settings.toml."
                .to_string(),
            false => section.description().to_string(),
        };
        let actions = (!searching && ext_shown.is_none())
            .then(|| self.claude_actions(section, cx))
            .flatten();
        let lead = h_flex()
            .items_start()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(fonts::ui(cx, 14.))
                    .text_color(cx.theme().muted_foreground)
                    .child(lead),
            )
            .children(actions);
        let results: Vec<_> = match searching {
            true => found
                .iter()
                .map(|&(s, n)| {
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_baseline()
                                .pl_4()
                                .child(
                                    div()
                                        .text_size(fonts::ui(cx, 15.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(s.title()),
                                )
                                .child(
                                    div()
                                        .text_size(fonts::ui(cx, 12.))
                                        .text_color(muted)
                                        .child(n.to_string()),
                                ),
                        )
                        .child(self.page(s, &query, cx))
                })
                .collect(),
            false => match &ext_shown {
                Some(page) => vec![self.ext_page_body(page, cx)],
                None => vec![self.page(section, "", cx)],
            },
        };
        let title = match (searching, total) {
            (false, _) => match &ext_shown {
                Some(page) => page.name.clone(),
                None => section.title().to_string(),
            },
            (true, 1) => "1 setting matches".to_string(),
            (true, n) => format!("{n} settings match"),
        };
        let empty = (searching && total == 0).then(|| {
            div()
                .py(px(40.))
                .text_align(TextAlign::Center)
                .text_color(muted)
                .child(format!("No settings match \u{201c}{query}\u{201d}."))
        });
        let body = column(
            v_flex()
                .pt(px(20.))
                .pb(px(40.))
                .gap(px(22.))
                .children(banner)
                .child(lead)
                .children(empty)
                .children(results),
        );
        let focused = self.search.focus_handle(cx).contains_focused(window, cx);
        let nav_toggle = |id: &'static str, label: &'static str, cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .w(px(30.))
                .h(px(30.))
                .flex_none()
                .icon(Icon::new(Lucide::PanelLeft).size(px(16.)))
                .tooltip(label)
                .accessibility_label(label)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.nav_hidden = !this.nav_hidden;
                    cx.notify();
                }))
        };
        let search = campo::field(h_flex(), focused, cx)
            .flex_1()
            .pl_2()
            .pr_1()
            .gap_1()
            .items_center()
            .child(
                Icon::new(Lucide::Search)
                    .with_size(px(14.))
                    .text_color(muted),
            )
            .child(Input::new(&self.search).appearance(false).flex_1());
        let toolbar = h_flex()
            .flex_none()
            .h(px(56.))
            .pr_3()
            .pl(px(if self.nav_hidden { 88. } else { 12. }))
            .gap_3()
            .items_center()
            .children(
                self.nav_hidden
                    .then(|| nav_toggle("settings-nav-show", "Show Sidebar", cx)),
            )
            .child(
                pill_button(
                    Button::new("settings-close")
                        .icon(Lucide::ChevronLeft)
                        .label("Back to Sessions")
                        .tooltip("Back to Sessions, Esc"),
                    cx,
                )
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
            )
            .child(
                div()
                    .id("settings-title")
                    .flex_1()
                    .min_w_0()
                    .text_size(fonts::ui(cx, 15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title)
                    .test_support(),
            );
        // The traffic lights sit over the nav's top row, as over the rail.
        let nav_top = match window.is_fullscreen() {
            true => h_flex().h(px(sidebar::TOP_ROW)).px(px(8.)).items_center(),
            false => h_flex()
                .h(px(sidebar::TOP_ROW))
                .pl(px(80.))
                .pr(px(8.))
                .items_center(),
        };
        h_flex()
            .id("settings-view")
            .key_context("Settings")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(SettingsEvent::Close);
                }
            }))
            .size_full()
            .debug_selector(|| "settings-modal".into())
            .children((!self.nav_hidden).then(|| {
                // The nav is the sessions panel's place: glass, as tall as the window.
                div()
                    .flex_none()
                    .h_full()
                    .p_2()
                    .pr_0()
                    .relative()
                    .child(aurora::panel_shadow([8., 0., 8., 8.], cx))
                    .child(
                        aurora::glass_edge(aurora::card(false, cx).bg(aurora::glass(cx)), cx)
                            .w(px(NAV_WIDTH))
                            .h_full()
                            .child(
                                v_flex()
                                    .size_full()
                                    .child(
                                        nav_top.flex_none().gap(px(8.)).child(search).child(
                                            nav_toggle("settings-nav-hide", "Hide Sidebar", cx),
                                        ),
                                    )
                                    .child(
                                        v_flex()
                                            .id("settings-nav")
                                            .flex_1()
                                            .min_h_0()
                                            .overflow_y_scroll()
                                            .px(px(8.))
                                            .pb(px(16.))
                                            .children(nav),
                                    ),
                            ),
                    )
            }))
            .child(
                div().flex_1().min_w_0().h_full().p_2().child(
                    div().size_full().child(
                        v_flex().size_full().child(toolbar).child(
                            v_flex()
                                .id("settings-content")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .bg(campo::recessed(cx))
                                .child(body)
                                .test_support(),
                        ),
                    ),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestQueryExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{Entity, Hsla, TestAppContext, VisualTestContext};
    use wai_settings::{Change, Processing, Settings, ThemeChoice};

    use super::{RowStatus, Section, SelectEvent, SelectItem, SettingsData, SettingsView};
    use crate::appearance::catalog::ThemeCatalog;
    use crate::workspace::tests::{click, fake_settings, live, open, question, wait_until};
    use crate::workspace::{Pane, Workspace};
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::component::select::{SelectDelegate, SelectState};
    use gpui_kit::component::{IndexPath, ThemeMode};
    use gpui_kit::{ClipboardItem, point, px};
    use std::cell::RefCell;
    use std::rc::Rc;
    use wai_ext::SettingOption;

    fn settings_ws(
        cx: &mut TestAppContext,
    ) -> (Entity<Workspace>, &mut VisualTestContext, tempfile::TempDir) {
        let (workspace, cx) = open(cx, Settings::default());
        let dir = tempfile::tempdir().unwrap();
        workspace.update(cx, |w, _| w.user_dir = dir.path().into());
        (workspace, cx, dir)
    }

    fn view(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Entity<SettingsView> {
        workspace
            .read_with(cx, |w, _| w.settings_view())
            .expect("the settings modal")
    }

    fn data(error: Option<&str>) -> SettingsData {
        SettingsData {
            settings: Settings::default(),
            error: error.map(Into::into),
            notice: None,
            agents: Vec::new(),
            project_default: None,
            extensions: None,
            home: Default::default(),
            update: crate::update::UpdateStatus::Idle,
            update_blocker: None,
            themes_dir: Default::default(),
            ext_pages: Vec::new(),
        }
    }

    fn fake_ws<'a>(
        cx: &'a mut TestAppContext,
        flag: &str,
    ) -> (
        Entity<Workspace>,
        &'a mut VisualTestContext,
        tempfile::TempDir,
    ) {
        cx.executor().allow_parking(); // the fake agent is a real process
        let mut settings = Settings::default();
        settings.agents.extend(fake_settings(flag).agents);
        settings.default_agent = Some("fake".into());
        let (workspace, cx) = open(cx, settings);
        let dir = tempfile::tempdir().unwrap();
        workspace.update(cx, |w, _| w.user_dir = dir.path().into());
        (workspace, cx, dir)
    }

    fn row(workspace: &Entity<Workspace>, id: &str, cx: &mut VisualTestContext) -> super::AgentRow {
        workspace.read_with(cx, |w, cx| {
            w.agent_rows(cx).into_iter().find(|r| r.id == id).unwrap()
        })
    }

    #[gpui_kit::test]
    fn rows_list_builtins_and_user_agents(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = fake_ws(cx, "");
        let rows = workspace.read_with(cx, |w, cx| w.agent_rows(cx));
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["antigravity", "claude", "codex", "copilot", "fake"]);
        assert!(rows[4].is_default && !rows[0].is_default);
        assert_eq!(rows[4].status, RowStatus::NotChecked);
        if wai_agent::program("agy acp").is_none() {
            assert_eq!(rows[0].status, RowStatus::CliNotFound);
        }
    }

    /// The row the screen shows, not the workspace's.
    fn shown(view: &Entity<SettingsView>, id: &str, cx: &mut VisualTestContext) -> RowStatus {
        view.read_with(cx, |v, _| {
            let row = v.data.agents.iter().find(|r| r.id == id).unwrap();
            row.status.clone()
        })
    }

    /// Choosing a default starts it; the open screen's row follows it to Ready.
    #[gpui_kit::test]
    fn row_status_follows_the_agent(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = fake_ws(cx, "");
        let mut chosen = workspace.read_with(cx, |w, _| w.settings.clone());
        chosen.default_agent = Some("fake".into());
        workspace.update(cx, |w, _| w.settings.default_agent = None);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        let view = view(&workspace, cx);
        assert_eq!(shown(&view, "fake", cx), RowStatus::NotChecked);
        workspace.update_in(cx, |w, window, cx| {
            w.apply_settings(chosen, vec![], window, cx)
        });
        wait_until(cx, "Ready on the screen", |cx| {
            shown(&view, "fake", cx) == RowStatus::Ready
        });
    }

    /// A first run has no `settings.toml` yet: Open settings.toml creates it.
    #[gpui_kit::test]
    fn open_file_creates_a_missing_settings_toml(cx: &mut TestAppContext) {
        let (workspace, cx, dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        let view = view(&workspace, cx);
        view.update(cx, |_, cx| cx.emit(super::SettingsEvent::OpenFile));
        let path = crate::sidebar::canonical(&dir.path().join("settings.toml"));
        wait_until(cx, "the editor tab", |cx| {
            workspace.read_with(cx, |w, cx| {
                w.panes.iter().any(|p| match p {
                    Pane::Editor(pane) => {
                        (pane.read(cx).tabs.iter()).any(|tab| tab.read(cx).path == path)
                    }
                    _ => false,
                })
            })
        });
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        assert!(workspace.read_with(cx, |w, _| w.settings_view().is_none()));
        assert!(cx.update(|window, cx| window.notifications(cx).is_empty()));
    }

    #[gpui_kit::test]
    fn settings_button_copies_diagnostics(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Updates, None, window, cx)
        });
        click("settings-diagnostics-copy", cx);
        wait_until(cx, "the clipboard", |cx| cx.read_from_clipboard().is_some());
        let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
        assert!(text.contains("\nAgents\n"));
    }

    #[gpui_kit::test]
    fn test_learns_ready_and_models(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = fake_ws(cx, "--models");
        workspace.update_in(cx, |w, window, cx| w.test_agent("fake", window, cx));
        wait_until(cx, "the models", |cx| {
            workspace.read_with(cx, |w, _| w.models_seen.contains_key("fake"))
        });
        assert_eq!(row(&workspace, "fake", cx).status, RowStatus::Ready);
        let seen = workspace.read_with(cx, |w, _| w.models_seen["fake"].clone());
        let ids: Vec<_> = seen.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["fake-small", "fake-large"]);
    }

    #[gpui_kit::test]
    fn settings_lists_seen_models(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = fake_ws(cx, "--models");
        workspace.update_in(cx, |w, window, cx| {
            w.start_session("fake".into(), None, false, None, window, cx)
        });
        wait_until(cx, "the session", |cx| {
            workspace.read_with(cx, |w, _| w.panes[0].session().is_some())
        });
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-model-fake").is_some());
        let names: Vec<_> = super::model_choices(&row(&workspace, "fake", cx))
            .iter()
            .map(|c| c.name.clone())
            .collect();
        assert_eq!(names, ["Agent's choice", "Fake Small", "Fake Large"]);
    }

    #[gpui_kit::test]
    fn test_reports_signed_out(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = fake_ws(cx, "--require-auth");
        workspace.update_in(cx, |w, window, cx| w.test_agent("fake", window, cx));
        wait_until(cx, "SignedOut", |cx| {
            row(&workspace, "fake", cx).status == RowStatus::SignedOut
        });
        assert_eq!(RowStatus::SignedOut.text(None), "Not signed in");
        assert_eq!(
            RowStatus::SignedOut.text(Some("agy login")),
            "Not signed in. Run agy login"
        );
    }

    #[gpui_kit::test]
    fn copilot_row_warns(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = fake_ws(cx, "");
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-agent-copilot").is_some());
        assert!(cx.debug_bounds("settings-test-fake").is_some());
        let copilot = row(&workspace, "copilot", cx);
        assert_eq!(
            super::warning(&copilot),
            Some("Copilot may edit files and run commands without asking.")
        );
        assert_eq!(super::warning(&row(&workspace, "claude", cx)), None);
    }

    #[gpui_kit::test]
    fn advanced_command_is_written_on_allow(cx: &mut TestAppContext) {
        let (workspace, cx, dir) = fake_ws(cx, "");
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        cx.update(|window, cx| {
            // The page scrolls under its header; `fake` is the last card.
            let delta = gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-2000.)));
            window.scroll("settings-content", delta, cx);
            window.click("advanced-fake", cx);
        });
        cx.run_until_parked();
        let view = view(&workspace, cx);
        let input = view.read_with(cx, |v, _| v.command.clone());
        let shown = input.read_with(cx, |i, _| i.value().to_string());
        assert_eq!(shown, fake_settings("").agents["fake"].command);
        input.update_in(cx, |i, window, cx| i.focus(window, cx));
        cx.simulate_input("--reply other");
        cx.simulate_keystrokes("enter");
        assert!(question(&workspace, cx).is_some());
        click("approval-allow", cx);
        assert!(workspace.read_with(cx, |w, _| w.settings_view().is_some()));
        let (settings, _) = Settings::load(dir.path(), None).unwrap();
        let typed = fake_settings("--reply other").agents["fake"]
            .command
            .clone();
        assert_eq!(settings.agents["fake"].command, typed);
    }

    /// A page taller than the window scrolls inside its card: the nav and the toolbar stay.
    #[gpui_kit::test]
    fn tall_page_keeps_the_window_height(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = fake_ws(cx, "");
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        cx.update(|window, cx| window.render_frame(cx));
        let viewport = cx.update(|window, _| window.viewport_size());
        let view = cx.debug_bounds("settings-modal").unwrap();
        assert!(
            view.size.height <= viewport.height,
            "{view:?} in {viewport:?}"
        );
        // The page scrolls inside the view instead of spilling past it.
        let page = cx.update(|window, _| window.find("settings-content").bounds());
        assert!(page.bottom() <= view.bottom(), "{page:?} in {view:?}");
    }

    /// However wide the window, the rows keep to one column and their controls end on one
    /// edge.
    #[gpui_kit::test]
    fn rows_share_one_column(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Updates, None, window, cx)
        });
        cx.update(|window, cx| window.render_frame(cx));
        let rows = [
            "settings-updates-check",
            "settings-update",
            "settings-diagnostics",
            "settings-updates-repo",
        ]
        .map(|s| cx.debug_bounds(s).unwrap_or_else(|| panic!("{s}")));
        for row in &rows[1..] {
            assert_eq!(row.right(), rows[0].right());
            assert_eq!(row.size.width, rows[0].size.width);
        }
        assert!(rows[0].size.width <= px(696.), "{:?}", rows[0].size.width);
    }

    #[gpui_kit::test]
    fn ai_row_shows_the_adapter_version(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = fake_ws(cx, "");
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-adapter-fake").is_none());
        workspace.update_in(cx, |w, window, cx| w.test_agent("fake", window, cx));
        wait_until(cx, "the adapter version", |cx| {
            row(&workspace, "fake", cx).adapter.is_some()
        });
        cx.update(|window, cx| window.render_frame(cx));
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(
            row(&workspace, "fake", cx).adapter.as_deref(),
            Some(format!("wai-fake-agent {version}").as_str())
        );
        assert!(cx.debug_bounds("settings-adapter-fake").is_some());
    }

    #[gpui_kit::test]
    fn settings_shows_update_status(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Updates, None, window, cx)
        });
        let release = crate::update::Release {
            tag: "v9.0.0".into(),
            page: "https://github.com/Guilbritto/wai/releases/tag/v9.0.0".into(),
            assets: vec![],
        };
        let found = crate::update::UpdateStatus::Available {
            release,
            why: Some("x".into()),
        };
        workspace.update(cx, |w, cx| w.set_update(found, cx));
        cx.update(|window, cx| window.render_frame(cx));
        assert!(
            cx.debug_bounds("settings-update").is_some(),
            "the Version row"
        );
        cx.update(|window, _| window.find_by_label("wai 9.0.0 is available. x"));
        cx.update(|window, _| window.find_by_label("Open release page"));
        // Blocked: the page is not the only way on; Check now stays beside it.
        cx.update(|window, _| window.find_by_label("Check now"));
        // Up to date, but this copy cannot install the next update: the sentence still shows.
        workspace.update(cx, |w, cx| {
            w.update_blocker = Some("cannot update itself here".into());
            w.set_update(crate::update::UpdateStatus::UpToDate, cx)
        });
        cx.update(|window, cx| window.render_frame(cx));
        cx.update(|window, _| window.find_by_label("cannot update itself here"));
        // A staged build turns the same button into Restart now, which goes through the quit flow.
        let staged = crate::update::Staged {
            tag: "v9.0.0".into(),
            file: "/nonexistent/wai.zip".into(),
            sha256: "00".into(),
        };
        workspace.update(cx, |w, cx| {
            w.set_update(crate::update::UpdateStatus::Ready(staged), cx)
        });
        cx.update(|window, cx| window.render_frame(cx));
        cx.update(|window, _| window.find_by_label("Restart now"));
        click("settings-update-action", cx);
        let status = workspace.read_with(cx, |w, _| w.update.clone());
        assert!(
            matches!(status, crate::update::UpdateStatus::Failed(_)),
            "{status:?}"
        );
    }

    #[gpui_kit::test]
    fn cmd_comma_opens_one_settings_view(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        cx.simulate_keystrokes("secondary-,");
        cx.simulate_keystrokes("secondary-,");
        workspace.read_with(cx, |w, _| {
            assert!(w.settings_view().is_some());
            assert_eq!(w.panes.len(), 1, "no pane for settings");
        });
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        cx.simulate_keystrokes("escape");
        assert!(workspace.read_with(cx, |w, _| w.settings_view().is_none()));
    }

    #[gpui_kit::test]
    fn back_button_and_escape_close_settings(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        let open = |cx: &mut VisualTestContext| {
            workspace.update_in(cx, |w, window, cx| {
                w.open_settings(Section::Ai, None, window, cx)
            });
            cx.run_until_parked();
        };
        let closed = |cx: &mut VisualTestContext| {
            workspace.read_with(cx, |w, _| w.settings_view().is_none())
        };
        open(cx);
        assert!(!closed(cx));
        click("settings-close", cx);
        assert!(closed(cx));
        open(cx);
        cx.simulate_keystrokes("escape");
        assert!(closed(cx));
        // The workspace is back: the rail shows again.
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("sidebar").is_some());
    }

    #[test]
    fn nav_groups_match_the_spec() {
        use Section::*;
        let want: &[(&str, &[Section])] = &[
            (
                "wai",
                &[
                    Ai,
                    Appearance,
                    Conversation,
                    Terminal,
                    Browser,
                    Updates,
                    Extensions,
                ],
            ),
            (
                "Claude",
                &[Plugins, Mcp, Skills, Instructions, Agents, Hooks],
            ),
            ("Other Agents", &[Codex, Copilot, Antigravity]),
        ];
        assert_eq!(super::NAV, want);
    }

    #[gpui_kit::test]
    fn other_agents_are_coming_soon(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        click("settings-nav-codex", cx);
        assert!(cx.debug_bounds("settings-soon-page").is_some());
        let view = view(&workspace, cx);
        assert_eq!(
            view.read_with(cx, |v, cx| v.nav_count(Section::Codex, cx)),
            None
        );
        assert_eq!(
            super::soon_text(Section::Codex),
            "Today wai shows what Claude uses. Codex comes next; its own settings stay in its CLI meanwhile."
        );
    }

    #[gpui_kit::test]
    fn nav_switches_pages_and_clears_the_search(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Appearance, None, window, cx)
        });
        let view = view(&workspace, cx);
        view.update_in(cx, |v, window, cx| {
            v.search
                .update(cx, |s, cx| s.set_value("shell", window, cx));
        });
        cx.run_until_parked();
        click("settings-nav-terminal", cx);
        view.read_with(cx, |v, cx| {
            assert_eq!(v.section(), Section::Terminal);
            assert_eq!(v.search.read(cx).value(), "");
        });
        assert!(cx.debug_bounds("settings-shell").is_some());
    }

    #[gpui_kit::test]
    fn theme_change_writes_the_user_file(cx: &mut TestAppContext) {
        let (workspace, cx, dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.change_setting(Change::ThemeMode(ThemeChoice::Light), window, cx)
        });
        let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
        assert!(text.contains("[theme]\nmode = \"light\""), "{text}");
    }

    /// Conversation has the processing mode: its three choices, and a pick is written.
    #[gpui_kit::test]
    fn processing_pick_writes_the_user_file(cx: &mut TestAppContext) {
        let (workspace, cx, dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Conversation, None, window, cx)
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-processing").is_some());
        let view = view(&workspace, cx);
        let picked = view.read_with(cx, |v, cx| v.processing.read(cx).selected_value().copied());
        assert_eq!(picked, Some(Processing::Steps));
        let titles = [Processing::Steps, Processing::Grouped, Processing::Hidden]
            .map(|mode| SelectItem::title(&super::Steps(mode)).to_string());
        assert_eq!(titles, ["Step by step", "Grouped", "Hidden"]);

        view.update_in(cx, |v, window, cx| {
            v.processing.update(cx, |s, cx| {
                s.set_selected_value(&Processing::Grouped, window, cx);
                cx.emit(SelectEvent::Confirm(Some(Processing::Grouped)));
            })
        });
        cx.run_until_parked();
        let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
        assert_eq!(text, "[conversation]\nprocessing = \"grouped\"\n");
    }

    #[gpui_kit::test]
    fn search_filters_the_page(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Updates, None, window, cx)
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-updates-check").is_some());
        let view = view(&workspace, cx);
        view.update_in(cx, |v, window, cx| {
            v.search.update(cx, |s, cx| s.set_value("repo", window, cx));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-updates-repo").is_some());
        assert!(cx.debug_bounds("settings-updates-check").is_none());
    }

    #[gpui_kit::test]
    fn broken_file_makes_the_screen_read_only(cx: &mut TestAppContext) {
        let (workspace, cx, dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Appearance, None, window, cx)
        });
        let view = view(&workspace, cx);
        view.update(cx, |v, cx| v.set(data(Some("x")), cx));
        view.read_with(cx, |v, _| {
            assert_eq!(v.banner().unwrap(), "settings.toml has an error: x")
        });
        view.update(cx, |v, cx| {
            v.change(Change::ThemeMode(ThemeChoice::Light), cx)
        });
        cx.run_until_parked();
        assert!(!dir.path().join("settings.toml").exists());
    }

    #[gpui_kit::test]
    fn updates_switch_is_off_under_the_error(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Updates, None, window, cx)
        });
        let view = view(&workspace, cx);
        view.update(cx, |v, cx| v.set(data(Some("x")), cx));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("settings-updates-switch").disabled(),
                Some(true)
            );
        });
    }

    #[gpui_kit::test]
    fn reload_keeps_a_field_being_edited(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Terminal, None, window, cx)
        });
        cx.run_until_parked();
        let view = view(&workspace, cx);
        let shell = view.read_with(cx, |v, _| v.shell.clone());
        shell.update_in(cx, |s, window, cx| s.focus(window, cx));
        cx.simulate_input("/bin/zsh");
        let mut reloaded = data(None);
        reloaded.settings.terminal.shell = Some("/bin/fish".into());
        view.update(cx, |v, cx| v.set(reloaded, cx));
        cx.run_until_parked();
        // Typed after the shell the harness configured.
        let text = shell.read_with(cx, |s, _| s.value());
        assert!(
            text.ends_with("/bin/zsh") && !text.contains("fish"),
            "{text}"
        );
    }

    #[gpui_kit::test]
    fn ai_row_shows_the_adapter_note(cx: &mut TestAppContext) {
        let mut settings = Settings::default();
        settings.agents.insert(
            "npx".into(),
            wai_settings::AgentConfig {
                command: "npx -y @a/b@1.0.0".into(),
            },
        );
        let (workspace, cx) = open(cx, settings);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-adapter-note-npx").is_none());
        workspace.update(cx, |w, cx| {
            w.registry
                .update(cx, |r, _| r.set_latest("@a/b".into(), Some("1.1.0".into())));
            w.sync_settings_view(cx);
        });
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(
            row(&workspace, "npx", cx).adapter_note.as_deref(),
            Some("1.1.0 is out (wai runs 1.0.0)")
        );
        assert!(cx.debug_bounds("settings-adapter-note-npx").is_some());
    }

    /// A user theme file in the config folder, loaded by an apply with `dark = "Mine"` chosen.
    fn with_user_theme(
        workspace: &Entity<Workspace>,
        dir: &tempfile::TempDir,
        cx: &mut VisualTestContext,
    ) {
        std::fs::create_dir(dir.path().join("themes")).unwrap();
        std::fs::write(
            dir.path().join("themes/mine.json"),
            r#"{"name":"set","themes":[{"name":"Mine","mode":"dark"},{"name":"Mine Light","mode":"light"}]}"#,
        )
        .unwrap();
        let mut settings = Settings::default();
        settings.theme.dark = Some("Mine".into());
        workspace.update_in(cx, |w, window, cx| {
            w.apply_settings(settings, vec![], window, cx)
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn appearance_lists_modes_and_themes(cx: &mut TestAppContext) {
        let (workspace, cx, dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Appearance, None, window, cx)
        });
        cx.run_until_parked();
        for id in [
            "settings-theme",
            "settings-theme-light",
            "settings-theme-dark",
            "settings-themes-folder",
        ] {
            assert!(cx.debug_bounds(id).is_some(), "{id}");
        }
        let view = view(&workspace, cx);
        let picked = |view: &Entity<SettingsView>, cx: &mut VisualTestContext| {
            view.read_with(cx, |v, cx| {
                (
                    v.themes[0].read(cx).selected_value().cloned(),
                    v.themes[1].read(cx).selected_value().cloned(),
                )
            })
        };
        // Only the bundled themes load: each select shows its bundled one.
        assert_eq!(
            picked(&view, cx),
            (Some("wai Aurora Light".into()), Some("wai Aurora".into()))
        );
        // A theme from the folder joins the list: it can be the selected one.
        with_user_theme(&workspace, &dir, cx);
        assert_eq!(picked(&view, cx).1, Some("Mine".into()));
        // The Mode select lists the three choices; each picker only the themes of its mode.
        let (mode, light, dark) = view.read_with(cx, |v, _| {
            (v.theme.clone(), v.themes[0].clone(), v.themes[1].clone())
        });
        let modes = listed(&mode, cx);
        let titles: Vec<_> = (modes.iter())
            .map(|m| SelectItem::title(&super::Theme(*m)).to_string())
            .collect();
        assert_eq!(titles, ["System", "Light", "Dark"]);
        let mut light = listed(&light, cx);
        let mut dark = listed(&dark, cx);
        light.sort();
        dark.sort();
        let (light_names, dark_names) = cx.update(|_, cx| {
            let catalog = ThemeCatalog::global(cx);
            let sorted = |mode| {
                let mut names: Vec<_> = catalog.names(mode).iter().map(|n| n.to_string()).collect();
                names.sort();
                names
            };
            (sorted(ThemeMode::Light), sorted(ThemeMode::Dark))
        });
        assert_eq!(light, ["Mine Light", "wai Aurora Light"]);
        assert_eq!(dark, ["Mine", "wai Aurora"]);
        assert_eq!((light, dark), (light_names, dark_names));
    }

    /// What a select lists, read by walking its items.
    fn listed<D>(
        select: &Entity<SelectState<D>>,
        cx: &mut VisualTestContext,
    ) -> Vec<<D::Item as SelectItem>::Value>
    where
        D: SelectDelegate + 'static,
        <D::Item as SelectItem>::Value: Clone,
    {
        select.update_in(cx, |s, window, cx| {
            let mut items = Vec::new();
            for ix in 0.. {
                s.set_selected_index(Some(IndexPath::new(ix)), window, cx);
                match s.selected_value() {
                    Some(value) => items.push(value.clone()),
                    None => break,
                }
            }
            items
        })
    }

    #[gpui_kit::test]
    fn picking_a_theme_writes_settings(cx: &mut TestAppContext) {
        let (workspace, cx, dir) = live(cx, Settings::default(), None);
        std::fs::create_dir(dir.path().join("themes")).unwrap();
        std::fs::write(
            dir.path().join("themes/mine.json"),
            r##"{"name":"set","themes":[{"name":"Mine","mode":"dark","colors":{"background":"#101010"}}]}"##,
        )
        .unwrap();
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Appearance, None, window, cx)
        });
        let view = view(&workspace, cx);
        let dark = view.read_with(cx, |v, _| v.themes[1].clone());
        wait_until(cx, "Mine in the dark picker", |cx| {
            listed(&dark, cx).contains(&"Mine".to_string())
        });
        dark.update_in(cx, |s, window, cx| {
            s.set_selected_value(&"wai Aurora".to_string(), window, cx);
            s.focus(window, cx);
        });
        cx.simulate_keystrokes("enter down enter");
        wait_until(cx, "the theme applied", |cx| {
            cx.update(|_, cx| cx.theme().theme_name() == "Mine")
        });
        let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
        assert_eq!(text, "[theme]\ndark = \"Mine\"\n");
        cx.update(|_, cx| {
            let background = Hsla::from(gpui_kit::Rgba::try_from("#101010").unwrap());
            assert_eq!(cx.theme().colors.background, background);
            assert_eq!(crate::aurora::noite(cx), background);
        });
    }

    #[gpui_kit::test]
    fn open_themes_folder_creates_it(cx: &mut TestAppContext) {
        let (workspace, cx, dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Appearance, None, window, cx)
        });
        assert!(!dir.path().join("themes").exists());
        click("settings-themes-open", cx);
        assert!(dir.path().join("themes").is_dir());
    }

    #[gpui_kit::test]
    fn colors_row_opens_settings_toml(cx: &mut TestAppContext) {
        let (workspace, cx, dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Appearance, None, window, cx)
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-colors").is_some());
        click("settings-colors-open", cx);
        let path = crate::sidebar::canonical(&dir.path().join("settings.toml"));
        wait_until(cx, "the editor tab", |cx| {
            workspace.read_with(cx, |w, cx| {
                w.panes.iter().any(|p| match p {
                    Pane::Editor(pane) => {
                        (pane.read(cx).tabs.iter()).any(|tab| tab.read(cx).path == path)
                    }
                    _ => false,
                })
            })
        });
        assert!(path.exists());
    }

    #[gpui_kit::test]
    fn fonts_group_shows_areas_with_placeholders(cx: &mut TestAppContext) {
        let (workspace, cx, _dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Appearance, None, window, cx)
        });
        cx.run_until_parked();
        for id in [
            "settings-font-interface",
            "settings-font-editor",
            "settings-font-terminal",
            "settings-font-chat",
            "settings-font-chat-code",
        ] {
            assert!(cx.debug_bounds(id).is_some(), "{id}");
        }
        let view = view(&workspace, cx);
        let shown = |cx: &mut VisualTestContext| {
            view.read_with(cx, |v, cx| {
                v.font_inputs
                    .iter()
                    .map(|i| i.read(cx).value().to_string())
                    .zip(v.font_hints.clone())
                    .collect::<Vec<_>>()
            })
        };
        let faces = cx.update(|_, cx| cx.global::<crate::appearance::Fonts>().0.clone());
        let shown_now = shown(cx);
        for (area, face) in [
            &faces.ui,
            &faces.editor,
            &faces.terminal,
            &faces.chat,
            &faces.chat_code,
        ]
        .into_iter()
        .enumerate()
        {
            // Unset: empty, with the family and size in effect as placeholders.
            assert_eq!(shown_now[area * 2], (String::new(), face.family.clone()));
            assert_eq!(
                shown_now[area * 2 + 1],
                (String::new(), face.size.to_string())
            );
        }
        // A set size shows as the value, and is the one in effect.
        let mut settings = Settings::default();
        settings.interface.font_size = Some(20.);
        workspace.update_in(cx, |w, window, cx| {
            w.apply_settings(settings, vec![], window, cx)
        });
        cx.update(|window, cx| window.render_frame(cx));
        assert_eq!(shown(cx)[1], ("20".to_string(), "20".to_string()));
    }

    /// Opens Appearance over `file` and types `text` into font input `ix`, left uncommitted.
    fn edit_font<'a>(
        cx: &'a mut TestAppContext,
        file: Option<&str>,
        ix: usize,
        text: &str,
    ) -> (
        (Entity<Workspace>, Entity<SettingsView>),
        &'a mut VisualTestContext,
        tempfile::TempDir,
    ) {
        let settings = file.map_or_else(Settings::default, |f| toml::from_str(f).unwrap());
        let (workspace, cx, dir) = live(cx, settings, file);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Appearance, None, window, cx)
        });
        cx.run_until_parked();
        // The modal holds the view weakly: the caller keeps it alive.
        let settings = view(&workspace, cx);
        let input = settings.read_with(cx, |v, _| v.font_inputs[ix].clone());
        input.update_in(cx, |i, window, cx| i.focus(window, cx));
        cx.simulate_keystrokes("secondary-a backspace");
        cx.simulate_input(text);
        ((workspace, settings), cx, dir)
    }

    fn settings_file(dir: &tempfile::TempDir) -> String {
        std::fs::read_to_string(dir.path().join("settings.toml")).unwrap_or_default()
    }

    fn ui_size(cx: &mut VisualTestContext) -> (f32, gpui_kit::Pixels) {
        cx.update(|_, cx| {
            (
                cx.global::<crate::appearance::Fonts>().0.ui.size,
                cx.theme().font_size,
            )
        })
    }

    #[gpui_kit::test]
    fn font_size_field_writes_settings(cx: &mut TestAppContext) {
        let (_ws, cx, dir) = edit_font(cx, None, 1, "18");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        wait_until(cx, "the size applied", |cx| {
            ui_size(cx) == (18., px(18. * crate::appearance::REM_SCALE))
        });
        assert_eq!(settings_file(&dir), "[interface]\nfont_size = 18.0\n");
    }

    #[gpui_kit::test]
    fn font_family_field_writes_settings(cx: &mut TestAppContext) {
        let (_ws, cx, dir) = edit_font(cx, None, 0, "Menlo");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        wait_until(cx, "the family written", |_| {
            settings_file(&dir).contains("Menlo")
        });
        assert_eq!(
            settings_file(&dir),
            "[interface]\nfont_family = \"Menlo\"\n"
        );
    }

    #[gpui_kit::test]
    fn font_family_field_clearing_removes_the_key(cx: &mut TestAppContext) {
        let seeded = "[interface]\nfont_family = \"Menlo\"\nfont_size = 18.0\n";
        let (_ws, cx, dir) = edit_font(cx, Some(seeded), 0, "");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        wait_until(cx, "the family removed", |_| {
            !settings_file(&dir).contains("font_family")
        });
        assert_eq!(settings_file(&dir), "[interface]\nfont_size = 18.0\n");
        wait_until(cx, "the size still applied", |cx| ui_size(cx).0 == 18.);
    }

    #[gpui_kit::test]
    fn font_size_field_rejects_a_non_number(cx: &mut TestAppContext) {
        let seeded = "[interface]\nfont_size = 18.0\n";
        let ((_, settings), cx, dir) = edit_font(cx, Some(seeded), 1, "abc");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(settings_file(&dir), seeded, "a non-number writes nothing");
        // The paint's sync skipped the field: Enter came while it was still being edited.
        settings.update_in(cx, |v, window, cx| {
            v.font_editing[1] = false;
            v.sync(window, cx)
        });
        let input = settings.read_with(cx, |v, _| v.font_inputs[1].clone());
        assert_eq!(input.read_with(cx, |i, _| i.value().to_string()), "18");
        assert_eq!(ui_size(cx).0, 18.);
    }

    // API 1.20: an extension's own page.

    const VAULTS: &str = "id = \"wai-1password\"\nname = \"1Password\"\nversion = \"0.2.0\"\n\
        [[contributes.settings]]\nkey = \"vault\"\ntype = \"select\"\nlabel = \"Vault\"\n\
        options = \"dynamic\"\n\
        [[contributes.settings]]\nkey = \"account\"\ntype = \"string\"\nlabel = \"Account\"\n\
        [[contributes.settings]]\nkey = \"token\"\ntype = \"secret\"\nlabel = \"Token\"\n";

    fn ext_field(key: &str, value: Option<&str>, saved: bool) -> super::ExtField {
        let manifest = wai_ext::parse_manifest(VAULTS, std::path::Path::new("/x")).unwrap();
        let spec = manifest
            .contributes
            .settings
            .into_iter()
            .find(|s| s.key == key);
        super::ExtField {
            spec: spec.unwrap(),
            value: value.map(Into::into),
            saved,
            options: None,
        }
    }

    fn ext_page(fields: Vec<super::ExtField>, store: bool) -> super::ExtPage {
        super::ExtPage {
            id: wai_ext::ExtId::new("wai-1password").unwrap(),
            name: "1Password".into(),
            icon: None,
            fields,
            store,
        }
    }

    /// The settings screen showing `pages` (not the host's: none is installed).
    fn ext_open(
        pages: Vec<super::ExtPage>,
        cx: &mut TestAppContext,
    ) -> (
        Entity<Workspace>,
        &mut VisualTestContext,
        Entity<SettingsView>,
    ) {
        let (workspace, cx, _dir) = settings_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        let view = view(&workspace, cx);
        let mut shown = data(None);
        shown.ext_pages = pages;
        view.update(cx, |v, cx| v.set(shown, cx));
        cx.run_until_parked();
        (workspace, cx, view)
    }

    /// The settings screen of a workspace whose host has the 1Password extension enabled.
    fn ext_ws(
        cx: &mut TestAppContext,
    ) -> (Entity<Workspace>, &mut VisualTestContext, tempfile::TempDir) {
        let (workspace, cx, dir) = settings_ws(cx);
        let installed = wai_ext::Installed {
            manifest: wai_ext::parse_manifest(VAULTS, dir.path()).unwrap(),
            dir: dir.path().join("ext"),
            data: dir.path().join("data"),
            enabled: true,
            granted: Vec::new(),
        };
        workspace.update(cx, |w, cx| {
            (w.ext_host).update(cx, |h, cx| h.sync(&[installed], cx))
        });
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Ai, None, window, cx)
        });
        cx.run_until_parked();
        (workspace, cx, dir)
    }

    fn snapshot(id: &str, cx: &mut VisualTestContext) -> Option<gpui_kit::test::ElementSnapshot> {
        let id = gpui_kit::ElementId::Name(id.to_string().into());
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find(id)
        })
    }

    /// Key and value of each `ExtSetting` event seen.
    type ExtEvents = Rc<RefCell<Vec<(String, Option<String>)>>>;

    /// The `ExtSetting` events `view` emits from now on.
    fn ext_events(view: &Entity<SettingsView>, cx: &mut VisualTestContext) -> ExtEvents {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        cx.update(|_, cx| {
            cx.subscribe(view, move |_, event: &super::SettingsEvent, _| {
                if let super::SettingsEvent::ExtSetting { key, value, .. } = event {
                    sink.borrow_mut().push((key.clone(), value.clone()));
                }
            })
            .detach()
        });
        seen
    }

    #[gpui_kit::test]
    fn ext_page_listed_after_extensions(cx: &mut TestAppContext) {
        let page = ext_page(vec![ext_field("vault", None, false)], true);
        let (_ws, cx, view) = ext_open(vec![page], cx);
        let item = snapshot("settings-nav-ext-wai-1password", cx).expect("the page's nav item");
        assert_eq!(item.label(), Some("1Password"));
        let y = |id, cx: &mut VisualTestContext| snapshot(id, cx).unwrap().bounds().origin.y;
        let (before, after) = (
            y("settings-nav-extensions", cx),
            y("settings-nav-plugins", cx),
        );
        let at = item.bounds().origin.y;
        assert!(before < at && at < after, "{before:?} {at:?} {after:?}");

        click("settings-nav-ext-wai-1password", cx);
        assert!(snapshot("settings-ext-wai-1password-vault", cx).is_some());
        click("settings-nav-terminal", cx);
        assert!(snapshot("settings-ext-wai-1password-vault", cx).is_none());

        view.update(cx, |v, cx| v.set(data(None), cx));
        assert!(snapshot("settings-nav-ext-wai-1password", cx).is_none());
    }

    #[gpui_kit::test]
    fn secret_field_shows_mask_only(cx: &mut TestAppContext) {
        let page = ext_page(vec![ext_field("token", None, true)], true);
        let (_ws, cx, view) = ext_open(vec![page], cx);
        click("settings-nav-ext-wai-1password", cx);
        let events = ext_events(&view, cx);
        let mask = snapshot("settings-ext-wai-1password-token-mask", cx).expect("the mask");
        assert_eq!(mask.label(), Some("Saved"));
        assert!(snapshot("settings-ext-wai-1password-token-replace", cx).is_some());
        assert!(snapshot("settings-ext-wai-1password-token-paste", cx).is_none());

        click("settings-ext-wai-1password-token-clear", cx);
        assert_eq!(*events.borrow(), [("token".to_string(), None)]);
    }

    #[gpui_kit::test]
    fn paste_saves_trimmed_secret(cx: &mut TestAppContext) {
        let (_ws, cx, dir) = ext_ws(cx);
        click("settings-nav-ext-wai-1password", cx);
        cx.write_to_clipboard(ClipboardItem::new_string(" ops_x\n".into()));
        click("settings-ext-wai-1password-token-paste", cx);
        cx.update(|_, cx| {
            let saved = crate::ext_host::secrets(cx).get("wai-1password", "token");
            assert_eq!(saved.as_deref(), Some("ops_x"));
        });
        let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap_or_default();
        assert!(!text.contains("token") && !text.contains("ops_x"), "{text}");
        assert!(snapshot("settings-ext-wai-1password-token-mask", cx).is_some());
    }

    #[gpui_kit::test]
    fn dynamic_select_keeps_unknown_value(cx: &mut TestAppContext) {
        let mut vault = ext_field("vault", Some("v9"), true);
        let dev = SettingOption {
            value: "1".into(),
            label: "Dev".into(),
        };
        vault.options = Some((vec![dev], Some("Connected".into())));
        let titles = |field: &super::ExtField| {
            let (items, note) = super::ext_choices(field);
            let titles: Vec<String> = items.iter().map(|i| i.title().to_string()).collect();
            (titles, note)
        };
        assert_eq!(
            titles(&vault),
            (vec!["Dev".into(), "v9".into()], Some("Connected".into()))
        );
        let unsent = ext_field("vault", Some("v9"), true);
        assert_eq!(
            titles(&unsent),
            (vec!["v9".into()], Some("Not available".into()))
        );

        let (_ws, cx, view) = ext_open(vec![ext_page(vec![vault], true)], cx);
        click("settings-nav-ext-wai-1password", cx);
        let key = ("wai-1password".to_string(), "vault".to_string());
        let select = view.read_with(cx, |v, _| v.ext_selects[&key].clone());
        let picked = select.read_with(cx, |s, _| s.selected_value().cloned());
        assert_eq!(picked.as_deref(), Some("v9"));
        let note = snapshot("settings-ext-wai-1password-vault-note", cx).expect("the note");
        assert_eq!(note.label(), Some("Connected"));
    }

    #[gpui_kit::test]
    fn no_store_disables_secret(cx: &mut TestAppContext) {
        let page = ext_page(vec![ext_field("token", None, false)], false);
        let (_ws, cx, _view) = ext_open(vec![page], cx);
        click("settings-nav-ext-wai-1password", cx);
        let paste = snapshot("settings-ext-wai-1password-token-paste", cx).expect("Paste");
        assert_eq!(paste.disabled(), Some(true));
        let note = snapshot("settings-ext-wai-1password-token-note", cx).expect("the note");
        assert_eq!(note.label(), Some("No credential store on this system"));
    }

    #[gpui_kit::test]
    fn select_change_reaches_extension(cx: &mut TestAppContext) {
        let (workspace, cx, dir) = ext_ws(cx);
        click("settings-nav-ext-wai-1password", cx);
        let view = view(&workspace, cx);
        let key = ("wai-1password".to_string(), "vault".to_string());
        let select = view.read_with(cx, |v, _| v.ext_selects[&key].clone());
        select.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some("1".to_string())))
        });
        cx.run_until_parked();
        let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
        assert_eq!(text, "[extensions.settings.wai-1password]\nvault = \"1\"\n");
        let given = workspace.read_with(cx, |w, cx| w.ext_host.read(cx).values.clone());
        assert_eq!(given["wai-1password"]["vault"], "1");
    }

    /// A string field is said on Enter, trimmed.
    #[gpui_kit::test]
    fn string_field_saves_on_enter(cx: &mut TestAppContext) {
        let page = ext_page(vec![ext_field("account", None, false)], true);
        let (_ws, cx, view) = ext_open(vec![page], cx);
        click("settings-nav-ext-wai-1password", cx);
        let events = ext_events(&view, cx);
        let key = ("wai-1password".to_string(), "account".to_string());
        let input = view.read_with(cx, |v, _| v.ext_inputs[&key].clone());
        input.update_in(cx, |s, window, cx| s.focus(window, cx));
        cx.simulate_input(" me ");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(
            *events.borrow(),
            [("account".to_string(), Some("me".to_string()))]
        );
    }
}
