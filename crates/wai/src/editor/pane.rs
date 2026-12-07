//! An editor pane: open files in tabs, each a code editor kept in step with the disk.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, EditorState, InputEvent, Position};
use gpui_kit::component::{Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::file::{self, Loaded, OpenError, OpenMode, Stamp};
use super::recovery::{self, Recovered};
use crate::appearance::fonts;
use crate::{aurora, campo};

/// The banner of a tab reopened from the last run's unsaved edits.
pub(crate) const RECOVERED: &str = "Recovered unsaved changes";
/// Unsaved edits are kept this long after typing pauses.
const KEEP_AFTER: Duration = Duration::from_secs(1);

/// One open file.
pub struct FileEditor {
    pub path: PathBuf,
    /// Edited since it was read or saved.
    pub dirty: bool,
    /// Over 20 MB, or `scratch`: shown, never edited or saved.
    pub read_only: bool,
    /// A tool call's output (R21).
    pub scratch: bool,
    /// The file changed on disk while this buffer could not take the change (edited, or
    /// read-only); the banner asks what to do.
    pub disk_changed: bool,
    pub editor: Entity<EditorState>,
    /// The project folder, to show the path below it in the breadcrumb; empty shows the tail.
    pub root: PathBuf,
    /// The file as last read, saved or seen changed.
    stamp: Option<Stamp>,
    /// The resolved real path at load.
    real: Option<PathBuf>,
    /// The file's line ends are `\r\n` (the buffer holds `\n`).
    crlf: bool,
    /// The file is gone from disk (a clean tab can then only close).
    deleted: bool,
    /// Where its unsaved edits are kept (hot-exit); `None` keeps nothing (tests, tool outputs).
    recovery: Option<PathBuf>,
    /// The write of the edits that waits for typing to pause; each edit replaces it.
    keeping: Option<Task<()>>,
    /// Reopened from the last run's unsaved edits: the banner says so until they are saved or
    /// dropped.
    recovered: bool,
    /// A failed backup was shown (R61): the next one is not, until a backup works again.
    warned: bool,
    _edits: Subscription,
    _caret: Subscription,
}

impl FileEditor {
    pub fn new(
        path: PathBuf,
        loaded: Loaded,
        scratch: bool,
        recovery: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let read_only = scratch || loaded.mode == OpenMode::ReadOnlyLarge;
        let language = language(&path, read_only);
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .soft_wrap(false)
                .indent_guides(false)
                .language(language);
            state.set_value(loaded.text, window, cx);
            state
        });
        let edits = cx.subscribe_in(
            &editor,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                this.keep_later(window, cx);
                if !this.dirty {
                    this.dirty = true;
                    cx.notify();
                }
            },
        );
        // The position line follows the caret, which notifies the state but sends no event.
        let caret = cx.observe(&editor, |_, _, cx| cx.notify());
        Self {
            path,
            dirty: false,
            read_only,
            scratch,
            disk_changed: false,
            editor,
            root: PathBuf::new(),
            stamp: loaded.stamp,
            real: loaded.real,
            crlf: loaded.crlf,
            deleted: false,
            recovery,
            keeping: None,
            recovered: false,
            warned: false,
            _edits: edits,
            _caret: caret,
        }
    }

    /// A tab for the last run's unsaved edits, kept in `found.file`: edited, with the banner.
    /// Its file changed or gone since, the "Changed on disk" banner asks too (R39: Save waits
    /// for Reload or Keep mine), so neither side is dropped unasked.
    pub fn recovered(found: Recovered, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Recovered {
            file,
            entry,
            real,
            now,
        } = found;
        let loaded = Loaded {
            mode: OpenMode::Editable,
            text: entry.text,
            stamp: entry.stamp,
            real,
            crlf: entry.crlf,
        };
        let mut tab = Self::new(entry.path, loaded, false, Some(file), window, cx);
        tab.dirty = true;
        tab.recovered = true;
        tab.disk_changed = now != entry.stamp;
        tab.deleted = now.is_none();
        tab
    }

    /// Keeps the edits `KEEP_AFTER` after typing pauses: one write per burst, and no timer at
    /// all while nothing changes.
    fn keep_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recovery.is_none() {
            return;
        }
        self.keeping = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(KEEP_AFTER).await;
            this.update_in(cx, |this, window, cx| this.keep_or_warn(window, cx))
                .ok();
        }));
    }

    /// `keep_edits` after typing pauses. R61: a backup that fails says so, once until one works.
    fn keep_or_warn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let error = match self.keep_edits(cx) {
            Ok(()) => return self.warned = false,
            Err(_) if self.warned => return,
            Err(e) => e,
        };
        self.warned = true;
        let notice = match error.kind() {
            io::ErrorKind::FileTooLarge => format!("Too large to back up: {}", self.name()),
            _ => format!("Could not back up unsaved changes: {error}"),
        };
        window.push_notification(campo::toast::fail(notice, cx).autohide(false), cx);
    }

    /// Writes the unsaved edits to the recovery file, now: after typing pauses, and at quit.
    /// ponytail: on the main thread, like Save, so no write can land after the save or discard
    /// that deletes it; a buffer over 50 MB is not even copied, so up to 50 MB of JSON per pause.
    pub fn keep_edits(&self, cx: &App) -> io::Result<()> {
        let Some(file) = self.recovery.as_ref().filter(|_| self.dirty) else {
            return Ok(());
        };
        let text = self.editor.read(cx).text();
        if text.len() as u64 > recovery::MAX_BYTES {
            eprintln!("wai: too large to back up: {}", self.path.display());
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let entry = recovery::Entry {
            path: self.path.clone(),
            text: text.to_string(),
            crlf: self.crlf,
            stamp: self.stamp,
        };
        recovery::write(file, &entry).inspect_err(|e| {
            eprintln!("wai: could not back up {}: {e}", self.path.display());
        })
    }

    /// The edits were saved, or the user dropped them: nothing is left to recover.
    fn forget_edits(&mut self) {
        self.keeping = None;
        self.recovered = false;
        if let Some(file) = &self.recovery {
            std::fs::remove_file(file).ok();
        }
    }

    /// Don't save / Discard: the edits go, and no quit keeps them.
    pub fn discard(&mut self) {
        self.dirty = false;
        self.forget_edits();
    }

    pub fn name(&self) -> String {
        let name = self.path.file_name().map(|n| n.to_string_lossy());
        name.unwrap_or_default().into_owned()
    }

    /// Puts the caret at the start of `line` (1-based) and focuses the editor.
    pub fn go_to(&self, line: u32, window: &mut Window, cx: &mut App) {
        let position = Position::new(line.saturating_sub(1), 0);
        self.editor
            .update(cx, |s, cx| s.set_cursor_position(position, window, cx));
    }

    /// Writes the buffer (⌘S, Save all, the close dialog). `false` when nothing was written:
    /// read-only, the file changed on disk since it was read (R39: the banner asks first), or
    /// the write failed (a notice says why).
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.read_only {
            return false;
        }
        if let Ok(now) = wai_settings::try_canonical(&self.path)
            && Some(&now) != self.real.as_ref()
        {
            let notice = "File was replaced by a link — reopen it to edit";
            window.push_notification(campo::toast::fail(notice, cx), cx);
            return false;
        }
        // The stamp catches what no watcher reports (a file outside the project).
        if self.disk_changed || file::stamp(&self.path) != self.stamp {
            self.disk_changed = true;
            let notice = file::changed_notice(&self.name(), self.dirty);
            window.push_notification(campo::toast::warn(notice, cx), cx);
            cx.notify();
            return false;
        }
        // ponytail: written on the main thread; at most 20 MB, so tens of ms at worst. Move it to
        // the background executor (with an edit counter for `dirty`) if it ever shows.
        let text = file::line_ends(&self.editor.read(cx).text().to_string(), self.crlf);
        let target = self.real.as_deref().unwrap_or(&self.path);
        match file::save_resolved(target, &text) {
            Ok(stamp) => {
                self.stamp = stamp;
                (self.dirty, self.disk_changed) = (false, false);
                self.forget_edits();
                cx.emit(Saved);
                cx.notify();
                true
            }
            Err(e) => {
                let notice = format!("Could not save {}: {e}", self.name());
                window.push_notification(campo::toast::fail(notice, cx).autohide(false), cx);
                false
            }
        }
    }

    /// The watcher saw the file change. A clean buffer reloads; an edited or read-only one keeps
    /// what it shows, and the banner asks. A change that leaves the stamp as it was (wai's own
    /// save) is no change.
    pub fn disk_event(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // ponytail: one stat per touched open file, on the main thread.
        let now = file::stamp(&self.path);
        if now == self.stamp {
            return;
        }
        // The stamp stays: until Reload's text lands (or Keep mine), a Save must not pass.
        self.deleted = now.is_none();
        // R30: a large file, read-only already or grown past 20 MB now, is not reloaded on each
        // change (a growing log would block the main thread each time).
        let large = |(_, len): Stamp| len > file::READ_ONLY_ABOVE;
        if self.dirty || self.read_only || now.is_none_or(large) {
            self.disk_changed = true;
            cx.notify();
        } else {
            self.reload(false, window, cx);
        }
    }

    /// Reads the file again on the background executor. `force` (Reload) drops the edits;
    /// otherwise an edit made while it reads wins, and the banner asks.
    fn reload(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx.background_spawn(async move { file::load(&path) }).await;
            this.update_in(cx, |this, window, cx| {
                this.reloaded(loaded, force, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn reloaded(
        &mut self,
        loaded: Result<Loaded, OpenError>,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match loaded {
            Ok(_) if self.dirty && !force => self.disk_changed = true,
            Ok(loaded) => {
                let read_only = self.scratch || loaded.mode == OpenMode::ReadOnlyLarge;
                self.stamp = loaded.stamp;
                self.crlf = loaded.crlf;
                self.deleted = false;
                (self.dirty, self.disk_changed) = (false, false);
                self.forget_edits();
                self.editor.update(cx, |s, cx| {
                    // Crossing 20 MB either way switches the grammar too (before the text).
                    if read_only != self.read_only {
                        s.set_highlighter(language(&self.path, read_only), cx);
                    }
                    // The caret and the scroll stay where they were, as far as the text allows.
                    let (selection, scroll) = (s.selected_range(), s.scroll_offset());
                    s.set_value(loaded.text, window, cx);
                    s.set_selected_range(selection, cx);
                    s.set_scroll_offset(scroll, cx);
                });
                self.read_only = read_only;
            }
            Err(e) => {
                // R31: the buffer no longer shows the file; a Save must not pass for one.
                self.disk_changed = true;
                let notice = format!("Could not reload {}: {e}", self.name());
                window.push_notification(campo::toast::fail(notice, cx), cx);
            }
        }
        cx.notify();
    }
}

/// The grammar the extension names ("rs", "ts", "py"…). A large file shows plain: its parse
/// would hold a tree as big as the file.
fn language(path: &Path, read_only: bool) -> String {
    match path.extension() {
        Some(ext) if !read_only => ext.to_string_lossy().into_owned(),
        _ => "text".into(),
    }
}

/// The language shown at the right of the position line.
fn language_name(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("rs") => "Rust",
        Some("ts" | "tsx") => "TypeScript",
        Some("js" | "jsx" | "mjs") => "JavaScript",
        Some("go") => "Go",
        Some("py") => "Python",
        Some("md") => "Markdown",
        Some("toml") => "TOML",
        Some("json") => "JSON",
        Some("css") => "CSS",
        Some("html") => "HTML",
        Some("sh" | "bash" | "zsh") => "Shell",
        _ => "Plain text",
    }
}

/// A strip under the tabs: the notice of a tab. `warn` is the yellow one (the file changed on
/// disk); the others are a neutral fill.
fn banner(warn: bool, cx: &App) -> Div {
    let (fill, text) = match warn {
        true => (aurora::ambar(cx).opacity(0.16), aurora::ambar_text(cx)),
        false => (aurora::vidro(cx), aurora::tinta(cx)),
    };
    h_flex()
        .mx_3()
        .mb_2()
        .px_3()
        .py_2()
        .gap_2()
        .items_center()
        .rounded(px(10.))
        .text_size(fonts::ui(cx, 12.))
        .text_color(text)
        .bg(fill)
}

impl FileEditor {
    /// `crates > wai > src > terminals.rs` with `Ln 46, Col 9`, the encoding and the language at
    /// the right.
    fn crumbs(&self, cx: &App) -> impl IntoElement + use<> {
        let name = |c: std::path::Component| c.as_os_str().to_string_lossy().into_owned();
        let names: Vec<String> = match self.path.strip_prefix(&self.root) {
            Ok(shown) => shown.components().map(name).collect(),
            Err(_) => {
                let tail = self.path.components().rev().take(4).map(name);
                tail.collect::<Vec<_>>().into_iter().rev().collect()
            }
        };
        let muted = aurora::nevoa(cx);
        let last = names.len().saturating_sub(1);
        let mut trail = h_flex().min_w_0().gap_1().overflow_hidden();
        for (ix, name) in names.into_iter().enumerate() {
            if ix > 0 {
                trail = trail.child(
                    Icon::new(IconName::ChevronRight)
                        .with_size(px(10.))
                        .text_color(aurora::nevoa_2(cx)),
                );
            }
            trail = trail.child(match ix == last {
                true => div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(aurora::tinta(cx))
                    .child(name),
                false => div().flex_none().child(name),
            });
        }
        let at = self.editor.read(cx).cursor_position();
        h_flex()
            .debug_selector(|| "editor-crumbs".into())
            .flex_none()
            .h(px(24.))
            .px_4()
            .gap_3()
            .justify_between()
            .text_size(fonts::ui(cx, 12.))
            .text_color(muted)
            .child(trail)
            .child(
                h_flex()
                    .flex_none()
                    .gap_3()
                    .child(format!("Ln {}, Col {}", at.line + 1, at.character + 1))
                    .child("UTF-8")
                    .child(language_name(&self.path)),
            )
    }
}

impl Render for FileEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let why = match self.scratch {
            true => "Read-only: a tool call's full output.",
            false => "Read-only: files over 20 MB open read-only in wai.",
        };
        v_flex()
            .size_full()
            .child(self.crumbs(cx))
            .when(self.recovered && self.dirty, |el| {
                el.child(
                    banner(false, cx)
                        .debug_selector(|| "recovered-banner".into())
                        .child(RECOVERED),
                )
            })
            .when(self.read_only, |el| {
                el.child(
                    banner(false, cx)
                        .debug_selector(|| "read-only-banner".into())
                        .child(why),
                )
            })
            .when(self.disk_changed, |el| {
                // A clean tab has no edits to keep: it reloads, or closes when the file is gone.
                let gone = !self.dirty && self.deleted;
                let name = self.name();
                let (head, rest) = match gone {
                    true => ("Deleted on disk.", "was removed outside wai."),
                    false => (
                        "Changed on disk.",
                        "was edited outside wai. Reload or keep your version before saving.",
                    ),
                };
                el.child(
                    banner(true, cx)
                        .debug_selector(|| "disk-banner".into())
                        .child(
                            Icon::new(Lucide::FileExclamationPoint)
                                .with_size(px(16.))
                                .flex_none()
                                .text_color(aurora::ambar_text(cx)),
                        )
                        .child(
                            // Wraps, never clips: the sentence is the whole notice.
                            div().flex_1().min_w_0().child(
                                StyledText::new(format!("{head} {name} {rest}")).with_highlights([
                                    (
                                        0..head.len(),
                                        HighlightStyle {
                                            font_weight: Some(FontWeight::SEMIBOLD),
                                            ..Default::default()
                                        },
                                    ),
                                ]),
                            ),
                        )
                        .when(!gone, |el| {
                            el.child(div().debug_selector(|| "reload".into()).child(
                                campo::button(Button::new("reload").label("Reload"), cx).on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.reload(true, window, cx)
                                    }),
                                ),
                            ))
                        })
                        .child(
                            campo::button(Button::new("banner-close").label("Close"), cx)
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(CloseRequest))),
                        )
                        .when(self.dirty, |el| {
                            el.child(
                                div().debug_selector(|| "keep-mine".into()).child(
                                    campo::primary(Button::new("keep-mine").label("Keep Mine"), cx)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            // What is on disk now is what the next Save replaces.
                                            this.stamp = file::stamp(&this.path);
                                            this.disk_changed = false;
                                            cx.notify();
                                        })),
                                ),
                            )
                        }),
                )
            })
            .child(
                Editor::new(&self.editor)
                    .readonly(self.read_only)
                    .bordered(false)
                    .size_full(),
            )
    }
}

/// Open files in tabs; the workspace has one editor pane at most.
pub struct EditorPane {
    pub tabs: Vec<Entity<FileEditor>>,
    pub active: usize,
    _subs: Vec<Subscription>,
}

/// The last tab closed: the workspace drops the pane.
pub struct Emptied;

impl EventEmitter<Emptied> for EditorPane {}

/// Tabs were added, closed or switched: the workspace saves its state.
pub struct TabsChanged;

impl EventEmitter<TabsChanged> for EditorPane {}

/// A clean tab whose file is gone asks to be closed.
pub struct CloseRequest;

impl EventEmitter<CloseRequest> for FileEditor {}

/// Its buffer was written to its file.
pub struct Saved;

impl EventEmitter<Saved> for FileEditor {}

impl EditorPane {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            _subs: Vec::new(),
        }
    }

    pub fn find(&self, path: &Path, cx: &App) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.read(cx).path == path)
    }

    pub fn add(&mut self, tab: Entity<FileEditor>, window: &mut Window, cx: &mut Context<Self>) {
        let closing = cx.subscribe_in(&tab, window, |this, tab, _: &CloseRequest, window, cx| {
            if let Some(ix) = this.tabs.iter().position(|t| t == tab) {
                this.close(ix, window, cx)
            }
        });
        self._subs.push(closing);
        self.tabs.push(tab);
        self.activate(self.tabs.len() - 1, window, cx);
    }

    pub fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = ix;
        self.focus(window, cx);
        cx.emit(TabsChanged);
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(tab) = self.tabs.get(self.active) {
            let editor = tab.read(cx).editor.clone();
            editor.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get(self.active) {
            tab.update(cx, |tab, cx| tab.save(window, cx));
        }
    }

    /// Closes tab `ix`. With unsaved edits it asks first: Save, Don't save, or Cancel.
    pub fn close(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix).cloned() else {
            return;
        };
        if !tab.read(cx).dirty {
            return self.remove(&tab, window, cx);
        }
        let title = format!("Save changes to {}?", tab.read(cx).name());
        let pane = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let answer = |save: bool| {
                let (pane, tab) = (pane.clone(), tab.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    window.close_dialog(cx);
                    pane.update(cx, |pane, cx| {
                        let closes = tab.update(cx, |tab, cx| match save {
                            true => tab.save(window, cx),
                            false => {
                                tab.discard();
                                true
                            }
                        });
                        if closes {
                            pane.remove(&tab, window, cx);
                        }
                    })
                    .ok();
                }
            };
            let actions = [
                campo::primary(Button::new("save").label("Save").on_click(answer(true)), cx),
                campo::button(
                    Button::new("dont-save")
                        .label("Don't save")
                        .on_click(answer(false)),
                    cx,
                ),
                campo::button(
                    Button::new("cancel")
                        .label("Cancel")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                    cx,
                ),
            ];
            let body = "Your changes are lost if you don't save them.";
            campo::alert(dialog, Lucide::Save, title.clone(), body, cx)
                .footer(campo::alert_actions(actions, cx))
        });
    }

    fn remove(&mut self, tab: &Entity<FileEditor>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.tabs.iter().position(|t| t == tab) else {
            return;
        };
        self.tabs.remove(ix);
        drop(self._subs.remove(ix));
        if self.tabs.is_empty() {
            cx.emit(TabsChanged);
            return cx.emit(Emptied);
        }
        if ix < self.active || self.active == self.tabs.len() {
            self.active -= 1;
        }
        self.activate(self.active, window, cx);
    }
}

impl Render for EditorPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // ponytail: tabs show the file name only; two `mod.rs` look alike until a tooltip or the
        // parent folder tells them apart.
        let tabs = self.tabs.iter().enumerate().map(|(ix, tab)| {
            let tab = tab.read(cx);
            let label = if tab.dirty {
                format!("● {}", tab.name())
            } else {
                tab.name()
            };
            let active = ix == self.active;
            aurora::capsule_tab(active, cx)
                .id(("editor-tab", ix))
                .role(Role::Tab)
                .aria_selected(active)
                .aria_label(label.clone())
                .pl_3()
                .pr_1()
                .gap_1()
                .child(div().whitespace_nowrap().child(label))
                .child(
                    Button::new(("editor-tab-close", ix))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close(ix, window, cx);
                        })),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.activate(ix, window, cx)))
        });
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .w_full()
                    .flex_none()
                    .overflow_x_hidden()
                    .px_3()
                    .py_2()
                    .gap_1()
                    .children(tabs),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .children(self.tabs.get(self.active).cloned()),
            )
    }
}
