//! `wai-extension.toml`: the model and its validation. Pure data, no I/O.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use wai_settings::Template;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExtId(String);

impl ExtId {
    /// `[a-z0-9][a-z0-9-]{0,62}`.
    pub fn new(s: &str) -> Result<Self, ManifestError> {
        let ok = (1..=63).contains(&s.len())
            && !s.starts_with('-')
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if ok {
            Ok(Self(s.to_string()))
        } else {
            Err(ManifestError::BadId(s.to_string()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    /// The declared `api` as (major, minor); none when the manifest has none.
    pub api: Option<(u32, u32)>,
    pub id: ExtId,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub contributes: Contributes,
    pub process: Option<ProcessSpec>,
    pub permissions: Vec<Permission>,
    pub requires: Requires,
}

impl Manifest {
    /// The keys of the selects whose options the extension sends (`options = "dynamic"`).
    pub fn dynamic_selects(&self) -> impl Iterator<Item = &str> {
        (self.contributes.settings.iter())
            .filter(|s| s.kind == SettingKind::Select(SelectOptions::Dynamic))
            .map(|s| s.key.as_str())
    }
}

/// Claude Code plugins the extension needs, installed on consent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Requires {
    pub claude_plugins: Vec<RequiredPlugin>,
    /// Programs the host looks for on PATH (API 1.19).
    pub commands: Vec<String>,
    /// Apps the host looks for in `/Applications` (API 1.19).
    pub apps: Vec<String>,
}

/// What a requirement probe found, for the extension's page in the manager.
#[derive(Debug, Clone, PartialEq)]
pub struct Requirement {
    pub name: String,
    pub app: bool,
    /// `None`: missing.
    pub found: Option<PathBuf>,
}

impl Requires {
    /// Looks up each `commands` entry on PATH and each `apps` entry as `/Applications/<name>.app`.
    pub fn probe(&self) -> Vec<Requirement> {
        let commands = self.commands.iter().map(|name| Requirement {
            found: wai_settings::find_program(Path::new(name)),
            name: name.clone(),
            app: false,
        });
        let apps = self.apps.iter().map(|name| Requirement {
            found: Some(Path::new("/Applications").join(format!("{name}.app")))
                .filter(|path| path.is_dir()),
            name: name.clone(),
            app: true,
        });
        commands.chain(apps).collect()
    }
}

/// `name` is a bare plugin name; `marketplace` is `owner/repo` or an `https://` URL.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequiredPlugin {
    pub name: String,
    pub marketplace: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contributes {
    pub templates: Vec<Template>,
    pub commands: Vec<CommandSpec>,
    pub agents: Vec<AgentContribution>,
    pub mcp_servers: Vec<McpServerSpec>,
    pub claude_plugins: Vec<String>,
    pub panels: Vec<PanelSpec>,
    pub items: Vec<ItemSpec>,
    pub themes: Vec<String>,
    /// API 1.21: VS Code icon-theme `.json` files, for the file icons in Files and Search.
    pub icon_themes: Vec<String>,
    /// API 1.20: what the owner sets in Settings > <extension>.
    pub settings: Vec<SettingSpec>,
}

/// `key` is `[a-z0-9_]+`, unique in the manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingSpec {
    pub key: String,
    pub kind: SettingKind,
    pub label: String,
    pub description: Option<String>,
}

/// A `Secret` lives in the OS credential store, never in settings.toml.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingKind {
    String,
    Secret,
    Select(SelectOptions),
}

/// `Dynamic`: the extension sends them with `settings/options`.
#[derive(Debug, Clone, PartialEq)]
pub enum SelectOptions {
    Dynamic,
    Static(Vec<SettingOption>),
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SettingOption {
    pub value: String,
    pub label: String,
}

/// Without a `prompt`, the command is served by the extension process.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub prompt: Option<String>,
}

/// `command`: a bare program name (resolved on PATH) or a path relative to the extension dir.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentContribution {
    pub name: String,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct McpServerSpec {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Passed only to the sessions this extension opens with `sessions/open` (API 1.15).
    pub own_sessions: bool,
}

/// The extension API this wai speaks: `initialize` sends it, and a manifest's `api` may not be
/// newer.
pub const API: &str = "1.21";

pub const MAX_ITEMS: usize = 3;

pub const MAX_REQUIRED_PLUGINS: usize = 5;

/// At most this many `requires.commands`, and as many `requires.apps`.
pub const MAX_REQUIRED_PROBES: usize = 5;

/// A bare program name: `[A-Za-z0-9._+-]`, 1-64 chars, no leading `-`. An app's name also takes
/// spaces; neither may hold a `/`.
fn probe_name_ok(name: &str, app: bool) -> bool {
    let byte = |b: u8| b.is_ascii_alphanumeric() || b"._+-".contains(&b) || (app && b == b' ');
    (1..=64).contains(&name.len()) && !name.starts_with(['-', ' ', '.']) && name.bytes().all(byte)
}

/// `[A-Za-z0-9._-]`, 1-214 chars, no leading `-`.
pub fn plugin_name_ok(name: &str) -> bool {
    (1..=214).contains(&name.len()) && name_part(name)
}

/// `owner/repo`, or `https://` followed by URL characters only: the marketplace is typed into a
/// shell by "Install in terminal", so no `;`, `|`, `&`, `$`, backtick, quote, `?` or `#`.
pub fn marketplace_ok(source: &str) -> bool {
    if let Some(rest) = source.strip_prefix("https://") {
        return !rest.is_empty()
            && source.len() <= 2048
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._~:/@%+=,-".contains(&b));
    }
    source
        .split_once('/')
        .is_some_and(|(o, r)| name_part(o) && name_part(r))
}

/// Not empty, not leading `-`, not only dots (the claude CLI would read `.`/`..` as a path).
fn name_part(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.bytes().all(|b| b == b'.')
        && s.bytes().all(repo_byte)
}

fn repo_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')
}

/// `icon`: a Lucide name (one wai does not have falls back to the title's initials), or a
/// relative path to an `.svg` inside the extension.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub location: PanelLocation,
    /// A prompt panel's width in px, clamped to [`PROMPT_WIDTH`].
    #[serde(default)]
    pub width: Option<u16>,
    /// A sidebar panel that takes the main area's place while it is shown.
    #[serde(default)]
    pub wide: bool,
    /// Whether a `prompt-side` panel is drawn in a box of its own (API 1.7). Absent means yes.
    #[serde(default)]
    pub frame: Option<bool>,
}

impl PanelSpec {
    pub fn svg_icon(&self) -> Option<&Path> {
        let icon = self.icon.as_deref()?;
        (icon.ends_with(".svg") && relative_inside(icon)).then(|| Path::new(icon))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bar {
    Top,
    Bottom,
}

/// `title` names the item in the consent dialog and the hide menu.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemSpec {
    pub id: String,
    pub bar: Bar,
    pub title: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelLocation {
    /// A sidebar tab.
    #[default]
    Sidebar,
    /// A pane in the main area, opened from the activity bar.
    Main,
    /// Inside the focused session's prompt box, at its right (API 1.6).
    Prompt,
    /// Beside the focused session's prompt box, at its right (API 1.6).
    #[serde(rename = "prompt-side")]
    PromptSide,
    /// At the foot of the sidebar, on every tab (API 1.9).
    #[serde(rename = "sidebar-foot")]
    SidebarFoot,
}

impl PanelLocation {
    /// Drawn by the prompt box, not the activity bar.
    pub fn in_prompt(self) -> bool {
        matches!(self, Self::Prompt | Self::PromptSide)
    }

    /// Drawn in a fixed spot, not from the activity bar: one per location.
    pub fn docked(self) -> bool {
        matches!(self, Self::Prompt | Self::PromptSide | Self::SidebarFoot)
    }
}

/// The width range of a prompt panel, in px.
pub const PROMPT_WIDTH: std::ops::RangeInclusive<u16> = 80..=320;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessSpec {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Permission {
    Process,
    SessionsRead,
    SessionsControl,
    SessionsContent,
    Mentions,
    Notify,
    Panels,
    Bar,
    Network,
    Listen,
    Fs(PathBuf),
    Events(ExtId),
}

impl std::fmt::Display for Permission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Process => f.write_str("process"),
            Self::SessionsRead => f.write_str("sessions:read"),
            Self::SessionsControl => f.write_str("sessions:control"),
            Self::SessionsContent => f.write_str("sessions:content"),
            Self::Mentions => f.write_str("mentions"),
            Self::Notify => f.write_str("notify"),
            Self::Panels => f.write_str("panels"),
            Self::Bar => f.write_str("bar"),
            Self::Network => f.write_str("network"),
            Self::Listen => f.write_str("listen"),
            Self::Fs(p) => write!(f, "fs:{}", p.display()),
            Self::Events(id) => write!(f, "events:{}", id.as_str()),
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ManifestError {
    #[error("invalid manifest: {0}")]
    Parse(String),
    #[error("invalid extension id {0:?} (expected [a-z0-9][a-z0-9-]{{0,62}})")]
    BadId(String),
    #[error("path {0:?} must be a bare program name or a relative path inside the extension dir")]
    EscapingPath(String),
    #[error("missing permission `{0}`")]
    MissingPermission(Permission),
    #[error("{0}")]
    Unknown(String),
    #[error("{name} needs a newer wai (extension API {api}; this wai has {own})", own = API)]
    TooOld { name: String, api: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    /// Checked before this strict parse, in `check_api`.
    #[serde(default)]
    api: Option<String>,
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default)]
    process: Option<ProcessSpec>,
    #[serde(default)]
    contributes: RawContributes,
    #[serde(default)]
    requires: RawRequires,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawRequires {
    #[serde(default)]
    claude_plugins: Vec<RequiredPlugin>,
    #[serde(default)]
    commands: Vec<String>,
    #[serde(default)]
    apps: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawContributes {
    #[serde(default)]
    templates: Vec<RawTemplate>,
    #[serde(default)]
    commands: Vec<CommandSpec>,
    #[serde(default)]
    agents: Vec<AgentContribution>,
    #[serde(default)]
    mcp_servers: Vec<RawMcp>,
    #[serde(default)]
    claude_plugins: Vec<String>,
    #[serde(default)]
    panels: Vec<PanelSpec>,
    #[serde(default)]
    items: Vec<ItemSpec>,
    #[serde(default)]
    themes: Vec<String>,
    #[serde(default)]
    icon_themes: Vec<String>,
    #[serde(default)]
    settings: Vec<RawSetting>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSetting {
    key: String,
    #[serde(rename = "type")]
    kind: String,
    label: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    options: Option<toml::Value>,
}

fn setting(raw: RawSetting) -> Result<SettingSpec, ManifestError> {
    let key = raw.key;
    let bad = |what: String| ManifestError::Unknown(format!("setting {key:?}: {what}"));
    let kind = match (raw.kind.as_str(), raw.options) {
        ("string" | "secret", Some(_)) => return Err(bad("options are for select only".into())),
        ("string", None) => SettingKind::String,
        ("secret", None) => SettingKind::Secret,
        ("select", None) => return Err(bad("a select needs options".into())),
        ("select", Some(toml::Value::String(s))) if s == "dynamic" => {
            SettingKind::Select(SelectOptions::Dynamic)
        }
        ("select", Some(options)) => {
            let list = Vec::<SettingOption>::deserialize(options).map_err(|_| {
                bad("options must be \"dynamic\" or a list of {value, label}".into())
            })?;
            if list.is_empty() {
                return Err(bad("a select needs options".into()));
            }
            SettingKind::Select(SelectOptions::Static(list))
        }
        (other, _) => {
            return Err(bad(format!(
                "unknown type {other:?} (expected string, secret or select)"
            )));
        }
    };
    Ok(SettingSpec {
        key,
        kind,
        label: raw.label,
        description: raw.description,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTemplate {
    name: String,
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    prompt: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMcp {
    name: String,
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    own_sessions: bool,
}

pub(crate) fn parse_permission(s: &str) -> Result<Permission, ManifestError> {
    Ok(match s {
        "process" => Permission::Process,
        "sessions:read" => Permission::SessionsRead,
        "sessions:control" => Permission::SessionsControl,
        "sessions:content" => Permission::SessionsContent,
        "mentions" => Permission::Mentions,
        "notify" => Permission::Notify,
        "panels" => Permission::Panels,
        "bar" => Permission::Bar,
        "network" => Permission::Network,
        "listen" => Permission::Listen,
        _ => match s.strip_prefix("events:") {
            Some(id) => Permission::Events(ExtId::new(id).map_err(|_| {
                ManifestError::Unknown(format!("events permission {s:?} must name an extension id"))
            })?),
            None => match s.strip_prefix("fs:") {
                Some(p) => {
                    if !relative_inside(p) {
                        return Err(ManifestError::Unknown(format!(
                            "fs permission path {p:?} must be a relative path inside the extension"
                        )));
                    }
                    Permission::Fs(PathBuf::from(p))
                }
                None => return Err(ManifestError::Unknown(format!("unknown permission {s:?}"))),
            },
        },
    })
}

/// Lexical check: no root/prefix/NUL, and `..` never climbs above the starting dir.
/// Symlink escapes are the installer's job (the dir does not exist yet at parse time).
pub(crate) fn relative_inside(p: &str) -> bool {
    if p.is_empty() || p.contains('\0') || (p.contains('\\') && !cfg!(windows)) {
        return false;
    }
    let mut depth = 0usize;
    for c in Path::new(p).components() {
        match c {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => return false,
            },
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

/// A bare program name (no separators) or a relative path that stays inside the extension dir.
fn check_command(cmd: &str) -> Result<(), ManifestError> {
    let only_dots = Path::new(cmd)
        .components()
        .all(|c| matches!(c, Component::CurDir));
    if !relative_inside(cmd) || only_dots {
        return Err(ManifestError::EscapingPath(cmd.to_string()));
    }
    Ok(())
}

/// `major.minor`, both decimal.
fn api_version(api: &str) -> Option<(u32, u32)> {
    let number = |s: &str| {
        let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| s.parse().ok()).flatten()
    };
    let (major, minor) = api.split_once('.')?;
    Some((number(major)?, number(minor)?))
}

/// A manifest's `api` is read before the strict parse, so the fields a newer API added do not
/// hide why it is refused.
fn check_api(text: &str) -> Result<(), ManifestError> {
    let loose: toml::Table =
        toml::from_str(text).map_err(|e| ManifestError::Parse(e.to_string()))?;
    let Some(api) = loose.get("api") else {
        return Ok(());
    };
    let Some(wanted) = api.as_str().and_then(api_version) else {
        let error = format!("api {api} is not \"major.minor\"");
        return Err(ManifestError::Parse(error));
    };
    if Some(wanted) <= api_version(API) {
        return Ok(());
    }
    let field = |key| loose.get(key).and_then(toml::Value::as_str);
    let name = field("name").or(field("id")).unwrap_or("This extension");
    Err(ManifestError::TooOld {
        name: name.to_owned(),
        api: api.as_str().unwrap_or_default().to_owned(),
    })
}

/// `ext_dir` is the directory the manifest will live in; paths are checked lexically against
/// it, so it is not touched on disk.
pub fn parse_manifest(text: &str, _ext_dir: &Path) -> Result<Manifest, ManifestError> {
    check_api(text)?;
    let raw: RawManifest = toml::from_str(text).map_err(|e| ManifestError::Parse(e.to_string()))?;
    let id = ExtId::new(&raw.id)?;
    let permissions = raw
        .permissions
        .iter()
        .map(|p| parse_permission(p))
        .collect::<Result<Vec<_>, _>>()?;
    let need = |p: Permission| {
        if permissions.contains(&p) {
            Ok(())
        } else {
            Err(ManifestError::MissingPermission(p))
        }
    };

    if let Some(p) = &raw.process {
        need(Permission::Process)?;
        check_command(&p.command)?;
    }
    if raw.requires.claude_plugins.len() > MAX_REQUIRED_PLUGINS {
        return Err(ManifestError::Unknown(format!(
            "at most {MAX_REQUIRED_PLUGINS} required Claude plugins, found {}",
            raw.requires.claude_plugins.len()
        )));
    }
    for p in &raw.requires.claude_plugins {
        if !plugin_name_ok(&p.name) || !marketplace_ok(&p.marketplace) {
            return Err(ManifestError::Unknown(format!(
                "invalid required Claude plugin {} from {}",
                p.name, p.marketplace
            )));
        }
    }
    for (names, app) in [(&raw.requires.commands, false), (&raw.requires.apps, true)] {
        let kind = if app { "apps" } else { "commands" };
        if names.len() > MAX_REQUIRED_PROBES {
            return Err(ManifestError::Unknown(format!(
                "at most {MAX_REQUIRED_PROBES} required {kind}, found {}",
                names.len()
            )));
        }
        if let Some(name) = names.iter().find(|n| !probe_name_ok(n, app)) {
            return Err(ManifestError::Unknown(format!(
                "invalid required {kind} entry {name:?}"
            )));
        }
    }
    let c = raw.contributes;
    if !c.panels.is_empty() {
        need(Permission::Panels)?;
    }
    for (i, p) in c.panels.iter().enumerate() {
        if p.width.is_some() && !p.location.in_prompt() {
            return Err(ManifestError::Unknown(format!(
                "panel {:?}: width is for prompt panels only",
                p.id
            )));
        }
        if p.location.docked() && c.panels[..i].iter().any(|o| o.location == p.location) {
            let location = match p.location {
                PanelLocation::Prompt => "prompt",
                PanelLocation::PromptSide => "prompt-side",
                _ => "sidebar-foot",
            };
            return Err(ManifestError::Unknown(format!(
                "panel {:?}: one panel per {location} location",
                p.id
            )));
        }
        if p.frame.is_some() && p.location != PanelLocation::PromptSide {
            return Err(ManifestError::Unknown(format!(
                "panel {:?}: frame is for prompt-side panels only",
                p.id
            )));
        }
        if p.wide && p.location != PanelLocation::Sidebar {
            return Err(ManifestError::Unknown(format!(
                "panel {:?} is wide, which only a sidebar panel can be",
                p.id
            )));
        }
    }
    if !c.items.is_empty() {
        need(Permission::Bar)?;
    }
    if c.items.len() > MAX_ITEMS {
        return Err(ManifestError::Unknown(format!(
            "at most {MAX_ITEMS} items, found {}",
            c.items.len()
        )));
    }
    for (i, item) in c.items.iter().enumerate() {
        if c.items[..i].iter().any(|o| o.id == item.id) {
            return Err(ManifestError::Unknown(format!(
                "item id {:?} is declared twice",
                item.id
            )));
        }
    }
    for cmd in &c.commands {
        if cmd.prompt.is_none() && raw.process.is_none() {
            return Err(ManifestError::Unknown(format!(
                "command {:?} has neither a prompt nor an extension process",
                cmd.id
            )));
        }
    }
    if !c.agents.is_empty() || !c.mcp_servers.is_empty() {
        need(Permission::Process)?;
    }
    for a in &c.agents {
        check_command(&a.command)?;
    }
    for m in &c.mcp_servers {
        check_command(&m.command)?;
        if m.own_sessions {
            need(Permission::SessionsControl)?;
        }
    }
    let mut settings: Vec<SettingSpec> = Vec::new();
    for raw in c.settings {
        let valid = |k: &str| {
            !k.is_empty()
                && k.bytes()
                    .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
        };
        if !valid(&raw.key) {
            return Err(ManifestError::Unknown(format!(
                "invalid setting key {:?} (expected [a-z0-9_]+)",
                raw.key
            )));
        }
        if settings.iter().any(|s| s.key == raw.key) {
            return Err(ManifestError::Unknown(format!(
                "duplicate setting key {:?}",
                raw.key
            )));
        }
        settings.push(setting(raw)?);
    }

    Ok(Manifest {
        api: raw.api.as_deref().and_then(api_version),
        id,
        name: raw.name,
        version: raw.version,
        description: raw.description,
        process: raw.process,
        permissions,
        requires: Requires {
            claude_plugins: raw.requires.claude_plugins,
            commands: raw.requires.commands,
            apps: raw.requires.apps,
        },
        contributes: Contributes {
            templates: c
                .templates
                .into_iter()
                .map(|t| Template {
                    name: t.name,
                    agent: t.agent,
                    prompt: t.prompt,
                })
                .collect(),
            commands: c.commands,
            agents: c.agents,
            mcp_servers: c
                .mcp_servers
                .into_iter()
                .map(|m| McpServerSpec {
                    name: m.name,
                    command: m.command,
                    args: m.args,
                    env: m.env.into_iter().collect(),
                    own_sessions: m.own_sessions,
                })
                .collect(),
            claude_plugins: c.claude_plugins,
            panels: c.panels,
            items: c.items,
            themes: c.themes,
            icon_themes: c.icon_themes,
            settings,
        },
    })
}
