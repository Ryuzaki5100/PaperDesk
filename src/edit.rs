//! `desk edit`: the editor that is there. Nixvim as it was fetched last comes first, because it starts at once and without a
//! network; whatever ends with a fault right after its start gives way to the next.

use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime},
};

use crate::kit::on_path;

/// Where the wrapper of the dotfiles keeps what it fetched, and we as well.
fn kept() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME").map_or(crate::files::home().join(".cache"), PathBuf::from).join("nixvim-editor")
}
/// The flake a wrapper names, as github:someone/nixvim.
fn flake(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || c == '"' || c == '\'').find(|w| w.starts_with("github:") && w.contains("vim")).map(Into::into)
}
/// Fetches it behind everything, at most once a day.
fn fetch() {
    let to = kept();
    let young = std::fs::symlink_metadata(&to).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d < Duration::from_secs(86_400));
    let from = on_path("nixvim-editor").and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| flake(&t));
    if let (false, Some(from), Some(nix)) = (young, from, on_path("nix")) {
        use std::os::unix::process::CommandExt;
        let _ = std::fs::create_dir_all(to.parent().unwrap_or(&to));
        let _ = Command::new(nix).args(["build", &from, "--refresh", "--out-link"]).arg(&to).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
    }
}

pub fn run(files: &[String]) -> std::io::Result<()> {
    let mine = std::env::var("EDITOR").unwrap_or_default();
    // one that asks for something else than a vim is meant
    let other = !mine.is_empty() && !mine.contains("vim") && !matches!(mine.as_str(), "vi" | "nano" | "ed");
    let mut all = vec![];
    if other {
        all.push(mine);
    }
    let nixvim = kept().join("bin/nvim");
    if nixvim.is_file() {
        all.push(nixvim.display().to_string());
    }
    all.extend(["nvim", "nixvim-editor", "vim", "vi", "nano"].iter().filter_map(|n| on_path(n)).map(|p| p.display().to_string()));
    fetch();
    for e in all {
        let begun = Instant::now();
        // it may have words of its own behind it
        let mut words = e.split(' ');
        let done = Command::new(words.next().unwrap_or("vi")).args(words).args(files).status();
        if done.is_ok_and(|s| s.success()) || begun.elapsed() > Duration::from_secs(4) {
            return Ok(());
        }
    }
    Err(std::io::Error::other("no editor starts here: nvim, vim, vi and nano were tried"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_flake_of_a_wrapper() {
        assert_eq!(super::flake("exec nix run github:a/nixvim --refresh -- \"$@\""), Some("github:a/nixvim".into()));
        assert_eq!(super::flake("exec vi"), None);
    }
}
