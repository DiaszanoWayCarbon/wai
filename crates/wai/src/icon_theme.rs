//! File and folder icons from an extension's icon theme (`contributes.icon_themes`), in the VS
//! Code icon-theme format: `iconDefinitions` name an `.svg` each; `file`, `folder`,
//! `folderExpanded`, `fileExtensions`, `fileNames` and `folderNames` pick one by name.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::{App, Global};
use serde_json::Value;

use crate::appearance::catalog::inside;

/// An icon is an `.svg` of at most this many bytes, as a panel's icon is.
const MAX_ICON: u64 = 32 * 1024;

#[derive(Debug, Default)]
pub(crate) struct IconTheme {
    file: Option<PathBuf>,
    folder: Option<PathBuf>,
    folder_open: Option<PathBuf>,
    extensions: HashMap<String, PathBuf>,
    names: HashMap<String, PathBuf>,
    folder_names: HashMap<String, PathBuf>,
    folder_names_open: HashMap<String, PathBuf>,
}

/// The theme the Files and Search views draw, if an enabled extension brings one, and the
/// (extension folder, file) it was read from.
pub(crate) struct ActiveIcons {
    from: Option<(PathBuf, PathBuf)>,
    theme: Option<Rc<IconTheme>>,
}

impl Global for ActiveIcons {}

impl ActiveIcons {
    pub fn get(cx: &App) -> Option<Rc<IconTheme>> {
        cx.try_global::<Self>().and_then(|g| g.theme.clone())
    }

    /// Makes `from`'s theme the active one, reading it only when it is not the one already
    /// active. An invalid file is skipped: the views keep wai's own icons.
    pub fn set(from: Option<(PathBuf, PathBuf)>, cx: &mut App) {
        if cx.try_global::<Self>().is_some_and(|g| g.from == from) {
            return;
        }
        let theme = (from.as_ref()).and_then(|(dir, file)| IconTheme::load(dir, file).ok());
        cx.set_global(Self {
            from,
            theme: theme.map(Rc::new),
        });
        cx.refresh_windows();
    }
}

impl IconTheme {
    /// Reads `file`, whose icons are relative to `dir` (the extension's folder). A file outside
    /// `dir` is an error. An icon that is missing, escapes `dir`, is not an `.svg`, is a link or
    /// is too big is left out, so the view falls back to wai's own icon for it.
    pub fn load(dir: &Path, file: &Path) -> Result<Self, String> {
        let root = dir.to_string_lossy();
        if !inside(&root, file) {
            return Err("outside the extension folder".into());
        }
        let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
        let json: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let defs = json
            .get("iconDefinitions")
            .and_then(Value::as_object)
            .ok_or("no iconDefinitions")?;
        // The icon paths are relative to the theme file, as in VS Code.
        let base = file.parent().unwrap_or(dir);
        let mut icons: HashMap<&str, PathBuf> = HashMap::new();
        for (id, def) in defs {
            let path = def.get("iconPath").and_then(Value::as_str);
            if let Some(path) = path.and_then(|p| safe_icon(&root, base, p)) {
                icons.insert(id, path);
            }
        }
        let one = |key: &str| {
            let id = json.get(key)?.as_str()?;
            icons.get(id).cloned()
        };
        let many = |key: &str| -> HashMap<String, PathBuf> {
            let Some(map) = json.get(key).and_then(Value::as_object) else {
                return HashMap::new();
            };
            let pick = |(name, id): (&String, &Value)| {
                Some((name.to_lowercase(), icons.get(id.as_str()?)?.clone()))
            };
            map.iter().filter_map(pick).collect()
        };
        Ok(Self {
            file: one("file"),
            folder: one("folder"),
            folder_open: one("folderExpanded"),
            extensions: many("fileExtensions"),
            names: many("fileNames"),
            folder_names: many("folderNames"),
            folder_names_open: many("folderNamesExpanded"),
        })
    }

    /// The icon of a file: its exact name, then its longest known extension (`spec.ts` before
    /// `ts` for `a.spec.ts`), then the theme's default file icon.
    pub fn file_icon(&self, name: &str) -> Option<&Path> {
        let name = name.to_lowercase();
        if let Some(icon) = self.names.get(&name) {
            return Some(icon);
        }
        let by_extension = name
            .match_indices('.')
            .find_map(|(i, _)| self.extensions.get(&name[i + 1..]));
        by_extension.or(self.file.as_ref()).map(PathBuf::as_path)
    }

    /// The icon of a folder, by its name, then the theme's default.
    pub fn folder_icon(&self, name: &str, open: bool) -> Option<&Path> {
        let name = name.to_lowercase();
        let (named, default) = match open {
            true => (&self.folder_names_open, self.folder_open.as_ref()),
            false => (&self.folder_names, self.folder.as_ref()),
        };
        named
            .get(&name)
            .or(default)
            .or(self.folder.as_ref())
            .map(PathBuf::as_path)
    }
}

/// `rel` (relative to `base`) when it is a regular, small `.svg` inside `dir`, links resolved:
/// a `..` that stays inside is fine, as VS Code themes in a `dist/` folder use.
fn safe_icon(dir: &str, base: &Path, rel: &str) -> Option<PathBuf> {
    let path = base.join(rel);
    let svg = (path.extension()).is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    if !svg || !inside(dir, &path) {
        return None;
    }
    let meta = std::fs::symlink_metadata(&path).ok()?;
    (meta.is_file() && meta.len() <= MAX_ICON).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(json: &str, icons: &[&str]) -> (tempfile::TempDir, IconTheme) {
        let dir = tempfile::tempdir().unwrap();
        for icon in icons {
            let path = dir.path().join(icon);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "<svg/>").unwrap();
        }
        let file = dir.path().join("theme.json");
        std::fs::write(&file, json).unwrap();
        let theme = IconTheme::load(dir.path(), &file).unwrap();
        (dir, theme)
    }

    const JSON: &str = r##"{
        "iconDefinitions": {
            "f": {"iconPath": "i/file.svg"}, "rs": {"iconPath": "i/rust.svg"},
            "spec": {"iconPath": "i/spec.svg"}, "docker": {"iconPath": "i/docker.svg"},
            "d": {"iconPath": "i/dir.svg"}, "dopen": {"iconPath": "i/dir-open.svg"},
            "src": {"iconPath": "i/src.svg"}, "out": {"iconPath": "../out.svg"},
            "gone": {"iconPath": "i/gone.svg"}, "txt": {"iconPath": "i/readme.txt"}
        },
        "file": "f", "folder": "d", "folderExpanded": "dopen",
        "fileExtensions": {"rs": "rs", "spec.ts": "spec", "out": "out", "gone": "gone", "txt": "txt"},
        "fileNames": {"Dockerfile": "docker"},
        "folderNames": {"src": "src"}
    }"##;
    const ICONS: &[&str] = &[
        "i/file.svg",
        "i/rust.svg",
        "i/spec.svg",
        "i/docker.svg",
        "i/dir.svg",
        "i/dir-open.svg",
        "i/src.svg",
        "i/readme.txt",
    ];

    #[test]
    fn a_file_takes_its_name_then_its_longest_extension_then_the_default() {
        let (dir, t) = theme(JSON, ICONS);
        let at = |n: &str| {
            t.file_icon(n)
                .map(|p| p.strip_prefix(dir.path()).unwrap().to_owned())
        };
        assert_eq!(at("main.rs"), Some("i/rust.svg".into()));
        assert_eq!(at("a.spec.ts"), Some("i/spec.svg".into()));
        assert_eq!(at("dockerfile"), Some("i/docker.svg".into()));
        assert_eq!(at("notes.zzz"), Some("i/file.svg".into()));
        assert_eq!(at("Makefile"), Some("i/file.svg".into()));
    }

    #[test]
    fn a_folder_takes_its_name_then_the_default_open_or_closed() {
        let (dir, t) = theme(JSON, ICONS);
        let at = |n: &str, open| {
            t.folder_icon(n, open)
                .map(|p| p.strip_prefix(dir.path()).unwrap().to_owned())
        };
        assert_eq!(at("src", false), Some("i/src.svg".into()));
        assert_eq!(at("src", true), Some("i/dir-open.svg".into()));
        assert_eq!(at("lib", false), Some("i/dir.svg".into()));
        assert_eq!(at("lib", true), Some("i/dir-open.svg".into()));
    }

    #[test]
    fn an_unsafe_missing_or_non_svg_icon_is_left_out() {
        let (_dir, t) = theme(JSON, ICONS);
        // `out` escapes the folder, `gone` is missing, `txt` is not an svg: each falls to the default.
        for name in ["a.out", "a.gone", "a.txt"] {
            assert!(t.file_icon(name).unwrap().ends_with("i/file.svg"), "{name}");
        }
    }

    #[test]
    fn an_icon_that_exists_outside_the_folder_is_left_out() {
        let root = tempfile::tempdir().unwrap();
        let (ext, out) = (root.path().join("ext"), root.path().join("out"));
        std::fs::create_dir_all(ext.join("dist")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(ext.join("icons")).unwrap();
        std::fs::write(out.join("x.svg"), "<svg/>").unwrap();
        std::fs::write(ext.join("icons/f.svg"), "<svg/>").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&out, ext.join("link")).unwrap();
        let file = ext.join("dist/theme.json");
        let json = r#"{"iconDefinitions": {"f": {"iconPath": "../icons/f.svg"},
            "up": {"iconPath": "../../out/x.svg"}, "link": {"iconPath": "../link/x.svg"}},
            "file": "f", "fileExtensions": {"up": "up", "link": "link"}}"#;
        std::fs::write(&file, json).unwrap();
        let t = IconTheme::load(&ext, &file).unwrap();
        // A `..` that stays inside is kept, as VS Code themes in `dist/` use.
        assert!(t.file_icon("a.zzz").unwrap().ends_with("icons/f.svg"));
        for name in ["a.up", "a.link"] {
            assert!(
                t.file_icon(name).unwrap().ends_with("icons/f.svg"),
                "{name}"
            );
        }
        // The theme file itself must be inside too.
        let outside = ext.join("../out/theme.json");
        std::fs::write(&outside, json).unwrap();
        assert!(IconTheme::load(&ext, &outside).is_err());
    }

    #[test]
    fn a_file_with_no_icon_definitions_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("t.json");
        std::fs::write(&file, "{}").unwrap();
        assert!(IconTheme::load(dir.path(), &file).is_err());
    }
}
