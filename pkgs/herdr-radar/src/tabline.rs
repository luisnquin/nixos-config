use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::herdr::Herdr;

const RESERVED_CELLS: usize = 24;
const RESERVED_PER_TAB: usize = 5;
const FALLBACK_WIDTH: usize = 80;

pub fn current(herdr: &Herdr, home: &str) -> Option<String> {
    let panes = herdr.list("pane.list", "panes")?;
    let Some(pane) = panes.iter().find(|pane| pane["focused"] == true) else {
        return Some(String::new());
    };
    let id = json!({"pane_id": pane["pane_id"]});
    let process = herdr.call("pane.process_info", id.clone());
    let cwd = process
        .as_ref()
        .and_then(|reply| {
            reply["result"]["process_info"]["foreground_processes"][0]["cwd"].as_str()
        })
        .or_else(|| pane["cwd"].as_str())
        .unwrap_or_default();
    let width = herdr
        .call("pane.layout", id)
        .and_then(|reply| reply["result"]["layout"]["area"]["width"].as_u64())
        .map_or(FALLBACK_WIDTH, |width| width as usize);
    let tabs = herdr
        .list("tab.list", "tabs")
        .unwrap_or_default()
        .iter()
        .filter(|tab| tab["workspace_id"] == pane["workspace_id"])
        .count();
    Some(compose(
        cwd,
        home,
        branch(Path::new(cwd)).as_deref(),
        width,
        tabs.max(1),
    ))
}

fn compose(cwd: &str, home: &str, branch: Option<&str>, width: usize, tabs: usize) -> String {
    if cwd.is_empty() {
        return String::new();
    }
    let budget = width
        .saturating_sub(RESERVED_CELLS + RESERVED_PER_TAB * tabs)
        .clamp(12, 48);
    let mut paths: Vec<String> = [200, 40, 24].map(|max| shorten(cwd, home, max)).into();
    paths.extend(
        Path::new(cwd)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
    );

    let mut options = Vec::new();
    if let Some(branch) = branch {
        options.extend(paths.iter().map(|path| format!("{path} · {branch}")));
    }
    options.extend(paths);
    options.extend(branch.map(str::to_owned));
    let fits = options
        .iter()
        .position(|option| option.chars().count() <= budget);
    options.swap_remove(fits.unwrap_or(options.len() - 1))
}

fn shorten(cwd: &str, home: &str, max: usize) -> String {
    let cwd = cwd.trim_end_matches('/');
    let path = match cwd.strip_prefix(home) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => {
            format!("~{rest}")
        }
        _ => cwd.to_owned(),
    };
    if path.is_empty() {
        return "/".to_owned();
    }
    if path.chars().count() <= max {
        return path;
    }
    let mut tail = path.as_str();
    while tail.matches('/').count() > 1 && tail.chars().count() > max {
        tail = tail.split_once('/').map_or(tail, |(_, rest)| rest);
    }
    format!("…/{tail}")
}

fn branch(cwd: &Path) -> Option<String> {
    let head = cwd.ancestors().find_map(git_dir)?.join("HEAD");
    let head = fs::read_to_string(head).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => Some(branch.to_owned()),
        None if head.len() >= 7 && head.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
            Some(head[..7].to_owned())
        }
        None => None,
    }
}

fn git_dir(dir: &Path) -> Option<PathBuf> {
    let git = dir.join(".git");
    if git.is_dir() {
        return Some(git);
    }
    let pointer = fs::read_to_string(git).ok()?;
    Some(dir.join(pointer.trim().strip_prefix("gitdir:")?.trim()))
}

#[cfg(test)]
mod tests {
    use super::{compose, shorten};

    #[test]
    fn path_gives_way_before_the_branch() {
        let cwd = "/home/u/Projects/github.com/acme/some-long-project/packages/api";
        assert_eq!(
            compose(cwd, "/home/u", Some("main"), 200, 1),
            "…/acme/some-long-project/packages/api · main"
        );
        assert_eq!(compose(cwd, "/home/u", Some("main"), 40, 1), "api · main");
        assert_eq!(compose("/home/u", "/home/u", None, 200, 1), "~");
        assert_eq!(shorten("/home/user2/x", "/home/u", 200), "/home/user2/x");
        assert_eq!(shorten("/", "/home/u", 200), "/");
    }
}
