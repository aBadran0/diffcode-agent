//! Local patch: a coding agent's hooks steer the main window (`DiffCode --agent '<command>'`).
//!
//! Commands, fields separated by tabs. `<group>` is optional: a folder (a ticket's) to add, as the group of the
//! repositories in it, when the repository needed is not listed yet; without it, that repository alone is added.
//! - `compare\t<ref>`: the Changes tab lists what the selected repository changed since it forked from `<ref>`.
//! - `compare\t<repository>\t<ref>[\t<group>]`: the same for that repository.
//! - `reveal\t<absolute path>\t<line>[\t<group>]`: opens that file at that 1-based line.
//! - `add\t<folder>`: lists the folder (a ticket's: as the group of its repositories), opening nothing.
//! - `show\ttrail`: the Trail tab.
//! - `session-changes\t<session>`: what that session changed since it started (as its row's menu does).
//! - `event\t<session>\t<label>\t<kind>...`: what a session did (`agent_sessions`).

use super::App;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a command waits for the repository it needs to be added before it is dropped.
const DEFER_LIMIT: Duration = Duration::from_secs(10);

impl App {
    /// A command from the agent's hooks. Before the window has started it waits, as handed folders do.
    pub fn agent_command(&mut self, command: String) {
        if self.started {
            self.run_agent_command(command, true);
        } else {
            self.pending_agent.push(command);
        }
    }

    /// Runs the commands that came before the window started, and those waiting for a repository to be added.
    pub fn retry_agent_commands(&mut self) {
        for command in std::mem::take(&mut self.pending_agent) {
            self.run_agent_command(command, true);
        }
        if self.agent_deferred.is_empty() {
            return;
        }
        let now = Instant::now();
        let deferred = std::mem::take(&mut self.agent_deferred);
        for (command, since) in deferred {
            if now.duration_since(since) < DEFER_LIMIT && !self.run_agent_command(command.clone(), false) {
                self.agent_deferred.push((command, since));
            }
        }
    }

    /// Runs `command`; `false` when it needs a repository that is not listed yet. `first`: the first try, which adds
    /// that repository and keeps the command for later.
    fn run_agent_command(&mut self, command: String, first: bool) -> bool {
        let parts: Vec<&str> = command.split('\t').collect();
        match parts.as_slice() {
            ["compare", target] => {
                // A window just opened lists its repository a moment later.
                let Some(id) = self.selected.or_else(|| self.projects.first().map(|p| p.id)) else {
                    if first {
                        self.agent_deferred.push((command, Instant::now()));
                    }
                    return false;
                };
                self.agent_compare(target, id);
                true
            }
            ["compare", repository, target, rest @ ..] => {
                let root = canonical(Path::new(repository));
                match self.projects.iter().find(|p| canonical(&p.url) == root).map(|p| p.id) {
                    Some(id) => {
                        self.agent_compare(target, id);
                        true
                    }
                    None => {
                        if first {
                            self.agent_add(rest.first().copied(), root);
                            self.agent_deferred.push((command, Instant::now()));
                        }
                        false
                    }
                }
            }
            ["show", "trail"] => {
                self.agent.trail_tab = true;
                true
            }
            ["session-changes", session] => {
                self.agent_session_changes(session);
                true
            }
            ["event", rest @ ..] => {
                self.agent_event(rest);
                true
            }
            ["add", folder] => {
                if first {
                    self.add_projects(vec![canonical(Path::new(folder))]);
                }
                true
            }
            ["reveal", path, line, rest @ ..] => {
                let line = line.parse::<usize>().ok().filter(|l| *l > 0);
                let path = canonical(Path::new(path));
                match self.project_containing(&path) {
                    Some((id, relative)) => {
                        self.open_file(id, relative, line);
                        true
                    }
                    None => {
                        if first {
                            self.agent_add(rest.first().copied(), path);
                            self.agent_deferred.push((command, Instant::now()));
                        }
                        false
                    }
                }
            }
            _ => true,
        }
    }

    /// Adds `group` (a folder, listed as the group of its repositories) when it holds `fallback`, else the
    /// repository of `fallback` alone. (Commands run once the window has started, which lists the saved projects.)
    fn agent_add(&mut self, group: Option<&str>, fallback: PathBuf) {
        let group = group.map(|g| canonical(Path::new(g))).filter(|g| fallback.starts_with(g));
        self.add_projects(vec![group.unwrap_or(fallback)]);
    }

    fn agent_compare(&mut self, target: &str, id: super::project::ProjectId) {
        let short = target.rsplit('/').next().unwrap_or(target);
        let title = if short.len() == 40 && short.bytes().all(|b| b.is_ascii_hexdigit()) { short[..10].to_string() } else { short.to_string() };
        self.compare_in(target.to_string(), title, true, id);
    }

    /// The listed repository deepest in the tree that holds `path`, and `path` relative to it (with `/`).
    fn project_containing(&self, path: &Path) -> Option<(super::project::ProjectId, String)> {
        self.projects
            .iter()
            .filter_map(|p| {
                let root = canonical(&p.url);
                let relative = path.strip_prefix(&root).ok()?;
                Some((root.components().count(), p.id, relative.to_string_lossy().replace('\\', "/")))
            })
            .filter(|(_, _, relative)| !relative.is_empty())
            .max_by_key(|(depth, _, _)| *depth)
            .map(|(_, id, relative)| (id, relative))
    }
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
