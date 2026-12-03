//! The workspace's side of the Claude pages in Settings: reading `~/.claude` off the UI thread
//! and writing a plugin's switch.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use wai_settings::claude::{
    Stamp, WriteError, parse_mcp_list, project_key_for, read_claude, set_mcp_enabled,
    set_plugin_enabled,
};

use crate::campo;
use crate::settings_view::claude::McpCheck;
use crate::workspace::Workspace;

/// What the check says when there is no `claude` to run.
pub(crate) const NO_CLAUDE: &str = "Needs the claude CLI";

/// Runs `claude mcp list` in `cwd` and returns its output; a hung or failing run is an `Err`.
pub(crate) async fn run_mcp_list(
    program: PathBuf,
    cwd: PathBuf,
    timeout: Duration,
) -> Result<String, String> {
    let run = async {
        let mut command = smol::process::Command::new(program);
        command
            .args(["mcp", "list"])
            .current_dir(cwd)
            .stdin(smol::process::Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        smol::process::windows::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
        let out = command.output().await.map_err(|e| e.to_string())?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().rev().find(|l| !l.trim().is_empty());
        Err(last.unwrap_or("claude mcp list failed").trim().to_string())
    };
    let timed_out = async {
        smol::Timer::after(timeout).await;
        Err(format!("claude mcp list took over {}s", timeout.as_secs()))
    };
    smol::future::or(run, timed_out).await
}

impl Workspace {
    /// Reads Claude's files in the background and hands them to the open modal.
    pub(crate) fn refresh_claude(&mut self, cx: &mut Context<Self>) {
        let (home, project) = (self.claude_home.clone(), self.project.clone());
        self.claude_task = Some(cx.spawn(async move |this, cx| {
            let data = cx
                .background_spawn(async move { read_claude(&home, &project) })
                .await;
            this.update(cx, |this, cx| {
                if let Some(view) = this.settings_view() {
                    view.update(cx, |v, cx| v.set_claude(data, cx));
                }
            })
            .ok();
        }));
    }

    /// Runs `claude mcp list` in the project: at launch, on a project change, and on a Check or
    /// item click. The result goes to the bottom bar and to an open Settings page. A newer run
    /// replaces an older one: dropping its task kills its `claude`.
    pub(crate) fn check_mcp(&mut self, cx: &mut Context<Self>) {
        let claude =
            (self.claude_program.clone()).or_else(|| wai_settings::find_program("claude".as_ref()));
        let project = self.project.clone();
        self.set_mcp(McpCheck::Running, cx);
        self.mcp_task = Some(cx.spawn(async move |this, cx| {
            let out = cx
                .background_spawn(async move {
                    match claude.filter(|p| p.is_file()) {
                        Some(program) => {
                            run_mcp_list(program, project, Duration::from_secs(60)).await
                        }
                        None => Err(String::new()),
                    }
                })
                .await;
            let check = match out {
                Ok(out) => McpCheck::Done(parse_mcp_list(&out)),
                Err(e) if e.is_empty() => McpCheck::Failed(NO_CLAUDE.into()),
                Err(e) => McpCheck::Failed(format!("Check failed: {e}")),
            };
            this.update(cx, |this, cx| this.set_mcp(check, cx)).ok();
        }));
    }

    /// Records `check` and shows it in the open Settings page.
    pub(crate) fn set_mcp(&mut self, check: McpCheck, cx: &mut Context<Self>) {
        self.mcp = check.clone();
        if let Some(view) = self.settings_view() {
            view.update(cx, |v, cx| v.set_mcp_check(check, cx));
        }
        cx.notify();
    }

    /// Writes `enabledPlugins` unless the file changed since `seen`, then shows what is on disk.
    pub(crate) fn toggle_plugin(
        &mut self,
        id: String,
        on: bool,
        seen: Stamp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let home = self.claude_home.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { set_plugin_enabled(&home, &id, on, seen) })
                .await;
            this.update_in(cx, |this, window, cx| {
                let notice = match result {
                    Ok(_) => campo::toast::done("Applies to new Claude sessions", cx),
                    Err(WriteError::Changed) => campo::toast::warn(
                        "Claude's settings changed since they were shown; showing them again",
                        cx,
                    ),
                    Err(e) => campo::toast::warn(
                        format!("Could not change ~/.claude/settings.json: {e}"),
                        cx,
                    ),
                };
                window.push_notification(notice, cx);
                this.write_done(cx);
                this.refresh_claude(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Adds or removes `name` in this project's `disabledMcpServers`, then shows what is on disk.
    pub(crate) fn toggle_mcp(
        &mut self,
        name: String,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let home = self.claude_home.clone();
        let key = (self.settings_view())
            .and_then(|v| v.read(cx).project_key())
            .unwrap_or_else(|| project_key_for(&self.project));
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    match set_mcp_enabled(&home, &key, &name, on) {
                        Err(WriteError::Changed | WriteError::Busy) => {
                            set_mcp_enabled(&home, &key, &name, on)
                        }
                        r => r,
                    }
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let notice = match result {
                    Ok(()) => campo::toast::done("Applies to new Claude sessions", cx),
                    Err(WriteError::Changed) => campo::toast::warn(
                        "Could not change ~/.claude.json: Claude was writing it; try again",
                        cx,
                    ),
                    Err(e) => {
                        campo::toast::warn(format!("Could not change ~/.claude.json: {e}"), cx)
                    }
                };
                window.push_notification(notice, cx);
                this.write_done(cx);
                this.refresh_claude(cx);
            })
            .ok();
        })
        .detach();
    }

    fn write_done(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.settings_view() {
            view.update(cx, |v, cx| v.write_done(cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{ElementId, Entity, TestAppContext, VisualTestContext};
    use wai_settings::Settings;

    use crate::settings_view::Section;
    use crate::settings_view::claude::McpCheck;
    use crate::sidebar::tests::label;
    use crate::workspace::tests::{click, open, wait_until};
    use crate::workspace::{Pane, Workspace};

    fn put(path: impl AsRef<Path>, text: &str) {
        let path = path.as_ref();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// `alpha@m` (on) and `beta@m` (off), both user scope; `model` is a key the writer must keep.
    pub(crate) fn claude_fixture(home: &Path, project: &Path) {
        let h = home.display();
        std::fs::create_dir_all(project).unwrap();
        let installed = |name: &str, version: &str| {
            format!(
                r#"[{{"scope":"user","installPath":"{h}/.claude/plugins/cache/m/{name}/{version}","version":"{version}"}}]"#
            )
        };
        put(
            home.join(".claude/plugins/installed_plugins.json"),
            &format!(
                r#"{{"version":2,"plugins":{{"alpha@m":{},"beta@m":{}}}}}"#,
                installed("alpha", "1.2.0"),
                installed("beta", "abc1234")
            ),
        );
        for (name, version) in [("alpha", "1.2.0"), ("beta", "abc1234")] {
            put(
                home.join(format!(
                    ".claude/plugins/cache/m/{name}/{version}/.claude-plugin/plugin.json"
                )),
                &format!(r#"{{"name":"{name}","description":"{name} tools"}}"#),
            );
        }
        put(
            home.join(".claude/plugins/cache/m/alpha/1.2.0/skills/one/SKILL.md"),
            "---\nname: one\ndescription: Plugin skill\n---\n",
        );
        put(
            home.join(".claude/skills/mine/SKILL.md"),
            "---\nname: mine\ndescription: My skill\n---\n",
        );
        put(
            project.join(".claude/skills/local/SKILL.md"),
            "---\nname: local\ndescription: Project skill\n---\n",
        );
        put(
            home.join(".claude/plugins/cache/m/alpha/1.2.0/.mcp.json"),
            r#"{"mcpServers":{"db":{"command":"db-mcp","env":{"KEY":"s3cr3t"}}}}"#,
        );
        put(
            home.join(".claude/CLAUDE.md"),
            "# Global rules\n@instructions/a.md\n@~/extra.md\n@missing.md\n",
        );
        put(home.join(".claude/instructions/a.md"), "@b.md");
        put(home.join(".claude/instructions/b.md"), "x");
        put(home.join("extra.md"), "x");
        put(project.join("CLAUDE.md"), "x");
        put(
            home.join(".claude/agents/helper.md"),
            "---\nname: helper\ndescription: Helps\n---\n",
        );
        put(project.join(".claude/agents/proj.md"), "x");
        put(
            home.join(".claude/plugins/cache/m/alpha/1.2.0/agents/rev.md"),
            "x",
        );
        put(
            home.join(".claude/plugins/cache/m/alpha/1.2.0/hooks/hooks.json"),
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo s3cr3t"}]}]}}"#,
        );
        let key = wai_settings::claude::project_key_for(project);
        put(
            home.join(".claude.json"),
            &format!(
                r#"{{"oauthAccount":{{"emailAddress":"s3cr3t@x.test"}},"mcpServers":{{"u":{{"command":"u-mcp"}}}},"projects":{{"{key}":{{"mcpServers":{{"l":{{"type":"sse","url":"https://l.test"}}}},"disabledMcpServers":["plugin:alpha:db"]}}}}}}"#
            ),
        );
        put(
            project.join(".mcp.json"),
            r#"{"mcpServers":{"p":{"type":"ws","url":"wss://p.test"}}}"#,
        );
        put(
            home.join(".claude/settings.json"),
            r#"{"model":"opus","enabledPlugins":{"beta@m":false},"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"echo s3cr3t"}]}],"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"x"},{"type":"command","command":"y"}]}]}}"#,
        );
    }

    pub(crate) fn claude_ws(
        cx: &mut TestAppContext,
    ) -> (Entity<Workspace>, &mut VisualTestContext, tempfile::TempDir) {
        let (workspace, cx) = open(cx, Settings::default());
        let tmp = tempfile::tempdir().unwrap();
        let (home, project) = (tmp.path().join("home"), tmp.path().join("project"));
        claude_fixture(&home, &project);
        workspace.update(cx, |w, _| {
            w.claude_home = home;
            w.project = project;
        });
        (workspace, cx, tmp)
    }

    fn open_plugins(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Plugins, None, window, cx)
        });
        cx.run_until_parked();
    }

    fn settings_json(tmp: &tempfile::TempDir) -> String {
        std::fs::read_to_string(tmp.path().join("home/.claude/settings.json")).unwrap()
    }

    fn enabled(workspace: &Entity<Workspace>, ix: usize, cx: &mut VisualTestContext) -> bool {
        let view = workspace.read_with(cx, |w, _| w.settings_view()).unwrap();
        view.read_with(cx, |v, _| v.claude().unwrap().plugins[ix].enabled)
    }

    fn open_mcp(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Mcp, None, window, cx)
        });
        cx.run_until_parked();
    }

    /// The statuses of the rows the page shows, by label.
    fn mcp_statuses(
        workspace: &Entity<Workspace>,
        cx: &mut VisualTestContext,
    ) -> Vec<(String, (crate::settings_view::claude::Tone, String))> {
        let view = workspace.read_with(cx, |w, _| w.settings_view()).unwrap();
        view.read_with(cx, |v, _| {
            let groups =
                crate::settings_view::claude::mcp_groups(v.claude().unwrap(), v.mcp_check());
            groups
                .into_iter()
                .flat_map(|g| g.rows)
                .filter_map(|r| Some((r.name, r.status?)))
                .collect()
        })
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn check_status_runs_claude_mcp_list_in_the_project(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the check is a real process
        use std::os::unix::fs::PermissionsExt as _;
        let (workspace, cx, tmp) = claude_ws(cx);
        // The fixture disables plugin:alpha:db for this project; the check needs it on.
        let key = wai_settings::claude::project_key_for(&tmp.path().join("project"));
        put(
            tmp.path().join("home/.claude.json"),
            &format!(r#"{{"projects":{{"{key}":{{}}}}}}"#),
        );
        let bin = tmp.path().join("bin/claude");
        put(
            &bin,
            "#!/bin/sh\npwd > \"$0.cwd\"\necho \"$@\" > \"$0.args\"\nprintf '%s\\n' 'plugin:alpha:db: db-mcp - ✔ Connected'\n",
        );
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        workspace.update(cx, |w, _| w.claude_program = Some(bin.clone()));
        open_mcp(&workspace, cx);
        click("mcp-check", cx);
        wait_until(cx, "the check", |cx| {
            mcp_statuses(&workspace, cx)
                .iter()
                .any(|(name, s)| name == "db" && s.1 == "Connected")
        });
        let statuses = mcp_statuses(&workspace, cx);
        let db = statuses.iter().find(|(n, _)| n == "db").unwrap();
        assert_eq!(db.1.0, crate::settings_view::claude::Tone::Ok);
        let args = std::fs::read_to_string(tmp.path().join("bin/claude.args")).unwrap();
        assert_eq!(args, "mcp list\n");
        let cwd = std::fs::read_to_string(tmp.path().join("bin/claude.cwd")).unwrap();
        assert_eq!(
            std::fs::canonicalize(cwd.trim()).unwrap(),
            std::fs::canonicalize(tmp.path().join("project")).unwrap()
        );
    }

    /// A `claude` whose runs are counted in `claude.runs`; the first one sleeps when `slow`.
    #[cfg(unix)]
    fn counting_claude(tmp: &tempfile::TempDir, slow: bool) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let bin = tmp.path().join("bin/claude");
        let nap = if slow {
            "[ \"$n\" = 0 ] && sleep 30\n"
        } else {
            ""
        };
        put(
            &bin,
            &format!(
                "#!/bin/sh\nn=$(cat \"$0.runs\" 2>/dev/null | wc -l | tr -d ' ')\necho x >> \"$0.runs\"\n{nap}printf '%s\\n' 'u: url - ✔ Connected' 'plugin:alpha:db: url - ✘ Failed to connect — down'\n"
            ),
        );
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin
    }

    #[cfg(unix)]
    fn runs(tmp: &tempfile::TempDir) -> usize {
        std::fs::read_to_string(tmp.path().join("bin/claude.runs"))
            .map(|s| s.lines().count())
            .unwrap_or(0)
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn mcp_item_runs_once_per_launch_and_project(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx, tmp) = claude_ws(cx);
        let bin = counting_claude(&tmp, false);
        workspace.update(cx, |w, _| w.claude_program = Some(bin));
        workspace.update(cx, |w, cx| w.check_mcp(cx));
        wait_until(cx, "the launch check", |cx| {
            label("bottombar-mcp", cx).as_deref() == Some("MCP 1 · 1 failed")
        });
        assert_eq!(runs(&tmp), 1);
        let other = tmp.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        workspace.update_in(cx, |w, window, cx| w.set_project(other, window, cx));
        wait_until(cx, "the project check", |_| runs(&tmp) == 2);
        click("bottombar-mcp", cx);
        let view = workspace.read_with(cx, |w, _| w.settings_view().expect("settings open"));
        assert_eq!(view.read_with(cx, |v, _| v.section()), Section::Mcp);
        wait_until(cx, "the click check", |_| runs(&tmp) == 3);
        wait_until(cx, "the page", |cx| {
            mcp_statuses(&workspace, cx)
                .iter()
                .any(|(n, s)| n == "db" && s.1.contains("Failed"))
        });
    }

    #[cfg(unix)]
    #[gpui_kit::test]
    fn settings_check_replaces_the_launch_check(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (workspace, cx, tmp) = claude_ws(cx);
        let bin = counting_claude(&tmp, true);
        workspace.update(cx, |w, _| w.claude_program = Some(bin));
        workspace.update(cx, |w, cx| w.check_mcp(cx));
        wait_until(cx, "the slow launch check to start", |_| runs(&tmp) == 1);
        open_mcp(&workspace, cx);
        click("mcp-check", cx);
        wait_until(cx, "the newer check", |cx| {
            label("bottombar-mcp", cx).as_deref() == Some("MCP 1 · 1 failed")
        });
        let view = workspace.read_with(cx, |w, _| w.settings_view().unwrap());
        assert_eq!(
            view.read_with(cx, |v, _| v.mcp_check().clone()),
            workspace.read_with(cx, |w, _| w.mcp.clone())
        );
        assert!(matches!(
            workspace.read_with(cx, |w, _| w.mcp.clone()),
            McpCheck::Done(_)
        ));
    }

    #[gpui_kit::test]
    fn mcp_item_is_absent_without_the_cli(cx: &mut TestAppContext) {
        let (workspace, cx) = open(cx, Settings::default());
        workspace.update(cx, |w, cx| w.check_mcp(cx));
        cx.run_until_parked();
        assert_eq!(label("bottombar-mcp", cx), None);
    }

    #[gpui_kit::test]
    fn check_status_without_the_cli_says_so(cx: &mut TestAppContext) {
        cx.executor().allow_parking(); // the check is a real process
        let (workspace, cx, _tmp) = claude_ws(cx);
        open_mcp(&workspace, cx);
        click("mcp-check", cx);
        let statuses = mcp_statuses(&workspace, cx);
        assert!(!statuses.is_empty());
        for (name, (tone, text)) in statuses {
            if text == "Off for this project" {
                continue;
            }
            assert_eq!(
                (tone, text.as_str()),
                (
                    crate::settings_view::claude::Tone::Warn,
                    "Needs the claude CLI"
                ),
                "{name}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn mcp_list_gives_up_after_the_timeout() {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let script = tmp.path().join("claude");
        put(&script, "#!/bin/sh\nexec sleep 5\n");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = std::time::Instant::now();
        let out = smol::block_on(super::run_mcp_list(
            script,
            tmp.path().to_path_buf(),
            std::time::Duration::from_millis(200),
        ));
        assert_eq!(out, Err("claude mcp list took over 0s".to_string()));
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }

    #[gpui_kit::test]
    fn modal_opens_before_claude_is_read(cx: &mut TestAppContext) {
        let (workspace, cx, _tmp) = claude_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Plugins, None, window, cx)
        });
        let view = workspace
            .read_with(cx, |w, _| w.settings_view())
            .expect("open at once");
        assert!(
            view.read_with(cx, |v, _| v.claude().is_none()),
            "read off the UI thread"
        );
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |v, _| v.claude().map(|d| d.plugins.len())),
            Some(2)
        );
        assert_eq!(
            view.read_with(cx, |v, cx| v.nav_count(Section::Plugins, cx)),
            Some(2)
        );
    }

    #[gpui_kit::test]
    fn plugin_toggle_writes_enabled_plugins(cx: &mut TestAppContext) {
        let (workspace, cx, tmp) = claude_ws(cx);
        open_plugins(&workspace, cx);
        click(("plugin-toggle", 0usize), cx);
        let json: serde_json::Value = serde_json::from_str(&settings_json(&tmp)).unwrap();
        assert_eq!(json["enabledPlugins"]["alpha@m"], false);
        assert_eq!(json["model"], "opus");
        assert!(!enabled(&workspace, 0, cx));
        assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
    }

    #[gpui_kit::test]
    fn changed_settings_are_not_overwritten(cx: &mut TestAppContext) {
        let (workspace, cx, tmp) = claude_ws(cx);
        open_plugins(&workspace, cx);
        put(
            tmp.path().join("home/.claude/settings.json"),
            r#"{"model":"other"}"#,
        );
        click(("plugin-toggle", 0usize), cx);
        assert_eq!(settings_json(&tmp), r#"{"model":"other"}"#);
        assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
        assert!(enabled(&workspace, 0, cx), "no entry means on");
    }

    #[gpui_kit::test]
    fn toggles_wait_for_the_write(cx: &mut TestAppContext) {
        let (workspace, cx, _tmp) = claude_ws(cx);
        open_plugins(&workspace, cx);
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(("plugin-toggle", 0usize), cx);
            window.render_frame(cx);
        });
        let disabled = cx.update(|window, _| window.find(("plugin-toggle", 0usize)).disabled());
        assert_eq!(disabled, Some(true));
    }

    #[gpui_kit::test]
    fn coming_soon_controls_are_disabled(cx: &mut TestAppContext) {
        let (workspace, cx, _tmp) = claude_ws(cx);
        open_plugins(&workspace, cx);
        cx.update(|window, cx| window.render_frame(cx));
        cx.update(|window, _| {
            assert_eq!(window.find("soon-browse").disabled(), Some(true));
            assert_eq!(window.find("soon-plugins-menu").disabled(), Some(true));
            assert_eq!(window.find(("plugin-menu", 0usize)).disabled(), Some(true));
            assert_eq!(window.find(("soon-add", 0usize)).disabled(), Some(true));
        });
    }

    #[test]
    fn mcp_rows_carry_no_secret() {
        let tmp = tempfile::tempdir().unwrap();
        let (home, project) = (tmp.path().join("home"), tmp.path().join("project"));
        claude_fixture(&home, &project);
        let groups = crate::settings_view::claude::mcp_groups(
            &wai_settings::claude::read_claude(&home, &project),
            &McpCheck::NotRun,
        );
        assert!(!format!("{groups:?}").contains("s3cr3t"));
        assert_eq!(groups.iter().map(|g| g.rows.len()).sum::<usize>(), 5);
    }

    fn claude_json(tmp: &tempfile::TempDir) -> Vec<u8> {
        std::fs::read(tmp.path().join("home/.claude.json")).unwrap()
    }

    fn mcp_ix(workspace: &Entity<Workspace>, name: &str, cx: &mut VisualTestContext) -> usize {
        let view = workspace.read_with(cx, |w, _| w.settings_view()).unwrap();
        view.read_with(cx, |v, _| {
            v.claude().unwrap().mcp.iter().position(|s| s.name == name)
        })
        .unwrap()
    }

    fn disabled_servers(tmp: &tempfile::TempDir) -> Vec<String> {
        let json: serde_json::Value = serde_json::from_slice(&claude_json(tmp)).unwrap();
        let project = tmp.path().join("project");
        let key = wai_settings::claude::project_key_for(&project);
        json["projects"][key.as_str()]["disabledMcpServers"]
            .as_array()
            .map(|a| a.iter().map(|v| v.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    }

    #[gpui_kit::test]
    fn mcp_toggle_writes_disabled_list(cx: &mut TestAppContext) {
        let (workspace, cx, tmp) = claude_ws(cx);
        open_mcp(&workspace, cx);
        let ix = mcp_ix(&workspace, "plugin:alpha:db", cx);
        let rest = |tmp: &tempfile::TempDir| {
            let mut json: serde_json::Value = serde_json::from_slice(&claude_json(tmp)).unwrap();
            let key = wai_settings::claude::project_key_for(&tmp.path().join("project"));
            json["projects"][key.as_str()]
                .as_object_mut()
                .unwrap()
                .remove("disabledMcpServers");
            json
        };
        let (before, settings) = (rest(&tmp), settings_json(&tmp));
        click(("mcp-toggle", ix), cx);
        assert!(disabled_servers(&tmp).is_empty());
        assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
        click(("mcp-toggle", ix), cx);
        assert_eq!(disabled_servers(&tmp), ["plugin:alpha:db"]);
        assert_eq!(rest(&tmp), before);
        assert_eq!(settings_json(&tmp), settings);
    }

    #[gpui_kit::test]
    fn mcp_project_servers_stay_coming_soon(cx: &mut TestAppContext) {
        let (workspace, cx, tmp) = claude_ws(cx);
        open_mcp(&workspace, cx);
        let p = mcp_ix(&workspace, "p", cx);
        let before = claude_json(&tmp);
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(("mcp-toggle", p)).disabled(), Some(true));
            assert_eq!(window.find("soon-add-server").disabled(), Some(true));
            window.click(("mcp-toggle", p), cx);
        });
        cx.run_until_parked();
        assert_eq!(claude_json(&tmp), before);
        assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 0);
        let view = workspace.read_with(cx, |w, _| w.settings_view()).unwrap();
        let soon = view.read_with(cx, |v, _| {
            let groups =
                crate::settings_view::claude::mcp_groups(v.claude().unwrap(), v.mcp_check());
            groups.last().unwrap().rows[0].control == crate::settings_view::claude::Control::Soon
        });
        assert!(soon);
    }

    #[gpui_kit::test]
    fn mcp_toggles_wait_for_the_write(cx: &mut TestAppContext) {
        let (workspace, cx, tmp) = claude_ws(cx);
        open_mcp(&workspace, cx);
        let (db, u) = (
            mcp_ix(&workspace, "plugin:alpha:db", cx),
            mcp_ix(&workspace, "u", cx),
        );
        let view = workspace.read_with(cx, |w, _| w.settings_view()).unwrap();
        let disabled = |ix: usize, cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.find(("mcp-toggle", ix)).disabled()
            })
        };
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(("mcp-toggle", db), cx);
        });
        assert_eq!(disabled(u, cx), Some(true));
        // A read that lands mid-write must not bring the switches back.
        let data = view.read_with(cx, |v, _| v.claude().unwrap().clone());
        view.update(cx, |v, cx| v.set_claude(data, cx));
        assert_eq!(disabled(u, cx), Some(true));
        cx.update(|window, cx| window.click(("mcp-toggle", u), cx));
        cx.run_until_parked();
        assert!(disabled_servers(&tmp).is_empty());
        assert_eq!(disabled(u, cx), None);
    }

    #[gpui_kit::test]
    fn mcp_toggle_reports_invalid_file(cx: &mut TestAppContext) {
        let (workspace, cx, tmp) = claude_ws(cx);
        open_mcp(&workspace, cx);
        let db = mcp_ix(&workspace, "plugin:alpha:db", cx);
        put(tmp.path().join("home/.claude.json"), r#"{"projects":"x"}"#);
        let before = claude_json(&tmp);
        click(("mcp-toggle", db), cx);
        assert_eq!(claude_json(&tmp), before);
        assert_eq!(cx.update(|window, cx| window.notifications(cx).len()), 1);
        let db = mcp_ix(&workspace, "plugin:alpha:db", cx);
        let idle = cx.update(|window, cx| {
            window.render_frame(cx);
            window.find(("mcp-toggle", db)).disabled()
        });
        assert_eq!(idle, None);
    }

    #[gpui_kit::test]
    fn groups_collapse_and_search_opens_them(cx: &mut TestAppContext) {
        let (workspace, cx, _tmp) = claude_ws(cx);
        open_plugins(&workspace, cx);
        click(("settings-group", 0usize), cx);
        let shown = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.try_find(("plugin-toggle", 0usize)).is_some()
            })
        };
        assert!(!shown(cx));
        let view = workspace.read_with(cx, |w, _| w.settings_view()).unwrap();
        let search = view.read_with(cx, |v, _| v.search.clone());
        cx.update(|window, cx| search.update(cx, |s, cx| s.set_value("alpha", window, cx)));
        assert!(shown(cx));
    }

    /// The editor tabs open now, as (path, read_only).
    fn editor_tabs(
        workspace: &Entity<Workspace>,
        cx: &mut VisualTestContext,
    ) -> Vec<(PathBuf, bool)> {
        workspace.read_with(cx, |w, cx| {
            w.panes
                .iter()
                .filter_map(|p| match p {
                    Pane::Editor(pane) => Some(pane.read(cx).tabs.clone()),
                    _ => None,
                })
                .flatten()
                .map(|t| (t.read(cx).path.clone(), t.read(cx).read_only))
                .collect()
        })
    }

    #[gpui_kit::test]
    fn skills_page_opens_skill_md(cx: &mut TestAppContext) {
        let (workspace, cx, tmp) = claude_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Skills, None, window, cx)
        });
        cx.run_until_parked();
        let view = workspace.read_with(cx, |w, _| w.settings_view()).unwrap();
        assert_eq!(
            view.read_with(cx, |v, cx| v.nav_count(Section::Skills, cx)),
            Some(3)
        );
        click(ElementId::NamedInteger("open-skill".into(), 0), cx);
        wait_until(cx, "an editor tab", |cx| {
            !editor_tabs(&workspace, cx).is_empty()
        });
        let want = crate::sidebar::canonical(&tmp.path().join("home/.claude/skills/mine/SKILL.md"));
        assert_eq!(editor_tabs(&workspace, cx), [(want, false)]);
        assert!(workspace.read_with(cx, |w, _| w.settings_view().is_none()));
    }

    #[gpui_kit::test]
    fn plugin_skill_opens_read_only(cx: &mut TestAppContext) {
        let (workspace, cx, _tmp) = claude_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Skills, None, window, cx)
        });
        cx.run_until_parked();
        let view = workspace.read_with(cx, |w, _| w.settings_view()).unwrap();
        let ix = view.read_with(cx, |v, _| {
            v.claude()
                .unwrap()
                .skills
                .iter()
                .position(|e| e.group == "alpha")
        });
        click(
            ElementId::NamedInteger("open-skill".into(), ix.unwrap() as u64),
            cx,
        );
        wait_until(cx, "an editor tab", |cx| {
            !editor_tabs(&workspace, cx).is_empty()
        });
        assert!(editor_tabs(&workspace, cx)[0].1);
    }

    type PageRow = (String, String, String);

    /// The rows the page shows: (group, [(name, path, summary)]).
    fn page_groups(
        workspace: &Entity<Workspace>,
        pick: fn(&wai_settings::claude::ClaudeData) -> &[wai_settings::claude::Entry],
        kind: &'static str,
        cx: &mut VisualTestContext,
    ) -> Vec<(String, Vec<PageRow>)> {
        let home = workspace.read_with(cx, |w, _| w.claude_home.clone());
        let view = workspace.read_with(cx, |w, _| w.settings_view()).unwrap();
        view.read_with(cx, |v, _| {
            let entries = pick(v.claude().unwrap());
            crate::settings_view::claude::entry_groups(entries, kind, &home)
                .into_iter()
                .map(|g| {
                    let rows = (g.rows.into_iter())
                        .map(|r| {
                            (
                                r.name,
                                r.path.unwrap_or_default(),
                                r.summary.unwrap_or_default(),
                            )
                        })
                        .collect();
                    (g.title, rows)
                })
                .collect()
        })
    }

    #[gpui_kit::test]
    fn instructions_page_lists_imports(cx: &mut TestAppContext) {
        let (workspace, cx, tmp) = claude_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Instructions, None, window, cx)
        });
        cx.run_until_parked();
        let view = workspace.read_with(cx, |w, _| w.settings_view()).unwrap();
        assert_eq!(
            view.read_with(cx, |v, cx| v.nav_count(Section::Instructions, cx)),
            Some(5)
        );
        let groups = page_groups(&workspace, |d| &d.instructions, "instruction", cx);
        assert_eq!(groups[0].0, "User");
        let names: Vec<_> = groups[0].1.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(names, ["CLAUDE.md", "a.md", "b.md", "extra.md"]);
        assert_eq!(groups[1].0, "Project");
        assert_eq!(groups[1].1[0].0, "CLAUDE.md");
        assert_eq!(groups[1].1[0].2, "This project");
        click(ElementId::NamedInteger("open-instruction".into(), 0), cx);
        wait_until(cx, "an editor tab", |cx| {
            !editor_tabs(&workspace, cx).is_empty()
        });
        let want = crate::sidebar::canonical(&tmp.path().join("home/.claude/CLAUDE.md"));
        assert_eq!(editor_tabs(&workspace, cx), [(want, false)]);
    }

    #[gpui_kit::test]
    fn agents_page_lists_user_project_and_plugin_agents(cx: &mut TestAppContext) {
        let (workspace, cx, tmp) = claude_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Agents, None, window, cx)
        });
        cx.run_until_parked();
        let groups = page_groups(&workspace, |d| &d.agents, "agent", cx);
        let titles: Vec<_> = groups.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(titles, ["User", "Project", "alpha"]);
        assert!(groups[2].1.iter().all(|r| r.1 == "plugin: alpha"));
        click(ElementId::NamedInteger("open-agent".into(), 0), cx);
        wait_until(cx, "an editor tab", |cx| {
            !editor_tabs(&workspace, cx).is_empty()
        });
        let want = crate::sidebar::canonical(&tmp.path().join("home/.claude/agents/helper.md"));
        assert_eq!(editor_tabs(&workspace, cx), [(want, false)]);
    }

    #[gpui_kit::test]
    fn hooks_page_shows_events_not_commands(cx: &mut TestAppContext) {
        let (workspace, cx, tmp) = claude_ws(cx);
        workspace.update_in(cx, |w, window, cx| {
            w.open_settings(Section::Hooks, None, window, cx)
        });
        cx.run_until_parked();
        let groups = page_groups(&workspace, |d| &d.hooks, "hook", cx);
        let titles: Vec<_> = groups.iter().map(|g| g.0.as_str()).collect();
        assert_eq!(titles, ["User", "From plugins"]);
        let user: Vec<_> = groups[0]
            .1
            .iter()
            .map(|r| (r.0.as_str(), r.2.as_str()))
            .collect();
        assert_eq!(
            user,
            [("SessionStart", "1 hook"), ("PreToolUse", "2 hooks")]
        );
        assert_eq!(groups[1].1[0].1, "plugin: alpha");
        assert!(!format!("{groups:?}").contains("s3cr3t"));
        click(ElementId::NamedInteger("open-hook".into(), 0), cx);
        wait_until(cx, "an editor tab", |cx| {
            !editor_tabs(&workspace, cx).is_empty()
        });
        let want = crate::sidebar::canonical(&tmp.path().join("home/.claude/settings.json"));
        assert_eq!(editor_tabs(&workspace, cx), [(want, false)]);
    }
}
