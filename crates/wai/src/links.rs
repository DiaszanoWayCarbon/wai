//! Links open in a session's page instead of the system browser (Settings › Browser).
//!
//! Programs that agents and terminals run find wai through `BROWSER`, read by Python, gh and
//! xdg-open: it names wai's own binary, which hands the URL to the running wai over `WAI_LINKS`
//! and exits (see `send_link`).

use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use gpui_kit::*;

use crate::workspace::Workspace;

/// `127.0.0.1:<port>/<token>`: where a `BROWSER` call finds the wai that started it.
const VAR: &str = "WAI_LINKS";

const WAIT: Duration = Duration::from_secs(2);

pub(crate) fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// The running wai's link server and where links go, set by `Workspace::serve_links`.
pub(crate) struct Links {
    /// `WAI_LINKS`' value.
    pub addr: String,
    /// Settings › Browser › Open links in wai.
    pub on: bool,
    pub workspace: WeakEntity<Workspace>,
    pub window: AnyWindowHandle,
}

impl Global for Links {}

/// Listens on a free local port; every URL sent with `token` comes out of the channel.
pub(crate) fn serve(token: String) -> io::Result<(String, smol::channel::Receiver<String>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = format!("{}/{token}", listener.local_addr()?);
    let (tx, rx) = smol::channel::unbounded();
    // ponytail: one connection at a time, each cut off after `WAIT`; links come one per click.
    std::thread::Builder::new()
        .name("wai-links".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if let Some(url) = receive(stream, &token)
                    && tx.send_blocking(url).is_err()
                {
                    break;
                }
            }
        })?;
    Ok((addr, rx))
}

/// One `<token> <url>` line, answered `ok` when the token matches and the URL is a web one.
fn receive(mut stream: TcpStream, token: &str) -> Option<String> {
    stream.set_read_timeout(Some(WAIT)).ok()?;
    let mut line = String::new();
    BufReader::new((&stream).take(8 * 1024))
        .read_line(&mut line)
        .ok()?;
    let (sent, url) = line.trim_end().split_once(' ')?;
    if sent != token || !is_web(url) {
        return None;
    }
    stream.write_all(b"ok\n").ok()?;
    Some(url.to_string())
}

/// Hands `url` to the wai at `addr` (`WAI_LINKS`' value); `Ok` once it took it.
fn send(addr: &str, url: &str) -> io::Result<()> {
    let (socket, token) = (addr.split_once('/')).ok_or_else(|| io::Error::other("no token"))?;
    let socket = socket.parse().map_err(io::Error::other)?;
    let mut stream = TcpStream::connect_timeout(&socket, WAIT)?;
    stream.set_read_timeout(Some(WAIT))?;
    stream.write_all(format!("{token} {url}\n").as_bytes())?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    match reply == "ok\n" {
        true => Ok(()),
        false => Err(io::Error::other("wai refused the link")),
    }
}

/// `wai <url>`, wai as `BROWSER`: the wai that set `WAI_LINKS` opens it, else the system
/// browser.
pub(crate) fn send_link(url: &str) -> io::Result<()> {
    let sent = (std::env::var(VAR).map_err(io::Error::other)).and_then(|addr| send(&addr, url));
    sent.or_else(|_| system_open(url))
}

/// The system browser, never wai again: xdg-open reads `BROWSER`.
fn system_open(url: &str) -> io::Result<()> {
    let mut failed = io::Error::other("nothing opens links here");
    for mut command in open::commands(url) {
        match command.env_remove("BROWSER").env_remove(VAR).status() {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => failed = io::Error::other(format!("{command:?}: {status}")),
            Err(e) => failed = e,
        }
    }
    Err(failed)
}

/// What agents and terminals get while links open in wai: `BROWSER` and `WAI_LINKS`. Taken at
/// spawn, so a change applies to the ones started after it.
pub(crate) fn env(cx: &App) -> Vec<(String, String)> {
    let Some(links) = cx.try_global::<Links>().filter(|l| l.on) else {
        return Vec::new();
    };
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    vec![
        ("BROWSER".into(), exe.to_string_lossy().into_owned()),
        (VAR.into(), links.addr.clone()),
    ]
}

/// Opens `url` in `session`'s page (else the focused session's) while links open in wai; the
/// system browser otherwise, or when no page can take it.
pub(crate) fn open(url: impl Into<String>, session: Option<EntityId>, cx: &mut App) {
    let url = url.into();
    let Some(links) = cx.try_global::<Links>().filter(|l| l.on && is_web(&url)) else {
        return cx.open_url(&url);
    };
    let (workspace, window) = (links.workspace.clone(), links.window);
    // Deferred: a click may come from inside a workspace update.
    cx.defer(move |cx| {
        let opened = window.update(cx, |_, window, cx| {
            workspace.update(cx, |w, cx| w.open_link(&url, session, window, cx))
        });
        if !matches!(opened, Ok(Ok(true))) {
            cx.open_url(&url);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{send, serve};

    #[test]
    fn links_need_the_token() {
        let (addr, links) = serve("secret".into()).unwrap();
        send(&addr, "https://example.com/a b").unwrap();
        assert_eq!(links.recv_blocking().unwrap(), "https://example.com/a b");
        let wrong = addr.replace("/secret", "/guess");
        assert!(send(&wrong, "https://example.com").is_err());
        assert!(send(&addr, "file:///etc/passwd").is_err());
        assert!(links.try_recv().is_err());
    }
}
