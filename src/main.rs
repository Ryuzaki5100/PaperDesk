//! desk: a small desktop that lives in a terminal.
//!
//! Two parts in one program. The desktop itself (`desk serve`) runs on by itself and holds the windows; `desk` in a
//! terminal connects to it, passes keys and pictures through, and can go away at any time without anything being lost.

mod apps;
mod books;
mod canvas;
mod client;
mod colors;
mod config;
mod days;
mod desk;
mod draw;
mod edit;
mod epub;
mod files;
mod icons;
mod fox;
mod keys;
mod kit;
mod lens;
mod letters;
mod machine;
mod motion;
mod github;
mod music;
mod pace;
mod page;
mod screen;
mod server;
mod settings;
mod shell;
mod sky;
mod sound;
#[cfg(target_os = "macos")]
mod speaker;
mod tuner;
mod kept;
mod stage;
mod spotify;
mod store;
mod tabs;
mod talk;
mod theme;
mod tiles;
mod viewer;
mod web;
mod widgets;
mod wings;

use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    std::env::var_os("PAPERDESK_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
            std::env::var_os("XDG_CONFIG_HOME")
                .map_or(home.join(".config"), PathBuf::from)
                .join("paperdesk")
        })
}

/// Only its owner may open the folder the socket is in.
pub fn socket() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    if let Some(p) = std::env::var_os("PAPERDESK_SOCKET") {
        return Ok(p.into());
    }
    let me = unsafe { libc::getuid() };
    let dir = match std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
    {
        Some(d) => d.join("paperdesk"),
        None => PathBuf::from(format!("/tmp/paperdesk-{me}")),
    };
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
    let m = std::fs::symlink_metadata(&dir)?;
    if !m.is_dir() || m.uid() != me || m.mode() & 0o077 != 0 {
        return Err(std::io::Error::other(format!(
            "{} is not only yours",
            dir.display()
        )));
    }
    Ok(dir.join("desk.sock"))
}

const HELP: &str = "desk            open the desktop, or come back to it
desk stop       close it with everything in it
desk status     is it running?
desk export     write the settings changed here as settings.nix
desk edit       the best editor there is here, for a file
desk --plain    without pixel pictures

Keys: Ctrl+Space searches, F10 opens the menu, Alt+K shows all keys.
Settings: ~/.config/paperdesk/settings.toml";

/// Who comes in through SSH without a login shell may lack the places where Nix puts programs, and this one itself.
fn paths() {
    let old = std::env::var_os("PATH").unwrap_or_default();
    let mut all: Vec<PathBuf> = std::env::split_paths(&old).collect();
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let own = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf()));
    // this one first: what it starts as `desk` is to be itself and not an older one
    if let Some(d) = own {
        all.retain(|a| *a != d);
        all.insert(0, d);
    }
    let more = [Some(home.join(".nix-profile/bin")), Some("/nix/var/nix/profiles/default/bin".into()), Some("/opt/homebrew/bin".into()), Some("/usr/local/bin".into())];
    let got = kit::tools().join("bin");
    for d in more.into_iter().flatten().filter(|d| d.is_dir()).chain([got]) {
        if !all.contains(&d) {
            all.push(d);
        }
    }
    if let Ok(p) = std::env::join_paths(all) {
        // nothing else runs yet
        unsafe { std::env::set_var("PATH", p) };
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        None => client::run(false),
        Some("--plain") => client::run(true),
        Some("serve") => {
            paths();
            server::run()
        }
        Some("edit") => {
            paths();
            edit::run(&args[1..])
        }
        Some("stop") => client::order(b'Q').map(|_| println!("closed")),
        Some("status") => {
            let on = client::order(b'?').is_ok();
            println!("{}", if on { "running" } else { "not running" });
            Ok(())
        }
        Some("export") => config::Store::open(config_dir())
            .write_nix()
            .map(|p| println!("{}", p.display())),
        Some("--version") => {
            println!("desk {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("--help" | "-h" | "help") => {
            println!("{HELP}");
            Ok(())
        }
        Some(x) => Err(std::io::Error::other(format!(
            "no such command: {x}\n\n{HELP}"
        ))),
    };
    if let Err(e) = done {
        eprintln!("desk: {e}");
        std::process::exit(1);
    }
}
