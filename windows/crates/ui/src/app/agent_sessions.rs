//! Local patch: what each coding-agent session is doing, from the follow hook's events (`agent_follow`).
//!
//! `event\t<session>\t<label>\t<kind>[\t...]`, kinds:
//! - `read\t<path>\t<spans>[\t<group>]` and `edit\t...`: lines the session looked at or changed, as 1-based
//!   inclusive spans `12-12,40-44`; the first is where the session is. They are marked in the editor in the session's colour and added to its trail. A session in Follow
//!   mode moves the window there; one in Watch mode only notes that it moved.
//! - `state\t<working|waiting|idle>`: what the session is doing, for the Sessions panel.
//! - `end`: the session ended; it leaves the panel.
//! - `start\t<repository>\t<commit>`: the repository as the session found it (a commit of its tracked files,
//!   uncommitted changes included); "Changes Since Session Start" compares with it.
//!
//! `<group>` `:scratch` marks a scratch file: one the session wrote outside the repositories (a server action, a
//! script). It opens as a plain file, outside any project.

use super::App;
use crate::canvas::AgentMark;
use crate::geom::Color;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Marks kept per session; the oldest go first.
const MARKS_KEPT: usize = 600;
/// Visits kept per session.
const TRAIL_KEPT: usize = 300;
/// A mark keeps full strength this long, then fades to `FADED` over `FADE`.
const FRESH: Duration = Duration::from_secs(20);
const FADE: Duration = Duration::from_secs(15 * 60);
const FADED: f32 = 0.2;
/// A session quiet this long, and not waiting, leaves the panel.
const FORGET: Duration = Duration::from_secs(6 * 60 * 60);

/// A colour each for up to eight sessions at once, picked to read on both dark and light themes.
const PALETTE: [u32; 8] = [0x4c9aff, 0xf5a623, 0x36c98e, 0xe5629a, 0x9b7bff, 0x2ec4d6, 0xff7a59, 0xc0ca33];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Working,
    /// Waiting for the user: a permission prompt, a question.
    Waiting,
    Idle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    pub path: PathBuf,
    pub line: usize,
    pub group: Option<String>,
    pub scratch: bool,
    /// What the line is in: `Class.method`, a function, an XML record; the Trail tab's node title.
    pub symbol: String,
}

#[derive(Clone, Debug)]
struct Mark {
    path: PathBuf,
    start: usize,
    end: usize,
    at: Instant,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub id: String,
    pub label: String,
    pub color: Color,
    pub state: SessionState,
    pub last: Instant,
    /// Watch: the window stays where it is and the panel shows where the session went.
    pub watch: bool,
    pub trail: Vec<Visit>,
    /// Where back and forward are in the trail; None when at its end (following live).
    pub pos: Option<usize>,
    /// It moved since the user last looked (Watch mode).
    pub unseen: bool,
    /// Each repository as the session found it: (repository, snapshot commit).
    pub starts: Vec<(PathBuf, String)>,
    /// The scratch files it wrote, oldest first.
    pub scratch: Vec<PathBuf>,
    marks: VecDeque<Mark>,
}

impl Session {
    pub fn current(&self) -> Option<&Visit> {
        self.pos.and_then(|p| self.trail.get(p)).or(self.trail.last())
    }
}

pub struct Sessions {
    /// The Projects list folded away under its header while there are sessions.
    pub projects_folded: bool,
    /// The Trail tab is on screen in place of Changes or Log.
    pub trail_tab: bool,
    pub trail_scroll: crate::widgets::Scroll,
    /// The session and node count the Trail tab last drew, to scroll a new node into view.
    pub trail_seen: (String, usize),
    pub list: Vec<Session>,
    /// Follow everything (false: every session behaves as in Watch mode).
    pub paused: bool,
    /// The session back and forward step through: the one last followed or picked.
    pub focused: Option<String>,
    /// Where to move the window at the next frame: the last of a burst of events.
    jump: Option<Visit>,
    /// The file on screen, canonical, and whether its marks need building again.
    shown: Option<PathBuf>,
    marks_dirty: bool,
    /// When the fading strengths were last worked out.
    faded_at: Option<Instant>,
    next_color: usize,
}

impl Default for Sessions {
    fn default() -> Self {
        Sessions {
            projects_folded: true,
            trail_tab: false,
            trail_scroll: Default::default(),
            trail_seen: Default::default(),
            list: Vec::new(),
            paused: false,
            focused: None,
            jump: None,
            shown: None,
            marks_dirty: false,
            faded_at: None,
            next_color: 0,
        }
    }
}

impl Sessions {
    fn session_mut(&mut self, id: &str, label: &str) -> &mut Session {
        if let Some(at) = self.list.iter().position(|s| s.id == id) {
            let s = &mut self.list[at];
            if !label.is_empty() {
                s.label = label.to_string();
            }
            return s;
        }
        let color = Color::hex(PALETTE[self.next_color % PALETTE.len()]);
        self.next_color += 1;
        self.list.push(Session {
            id: id.to_string(),
            label: if label.is_empty() { short(id) } else { label.to_string() },
            color,
            state: SessionState::Working,
            last: Instant::now(),
            watch: false,
            trail: Vec::new(),
            pos: None,
            unseen: false,
            starts: Vec::new(),
            scratch: Vec::new(),
            marks: VecDeque::new(),
        });
        self.list.last_mut().expect("pushed")
    }

    /// The marks of the file at `path` (canonical), for the canvas.
    fn marks_for(&self, path: &Path, now: Instant) -> Vec<AgentMark> {
        let mut out = Vec::new();
        for s in &self.list {
            for m in s.marks.iter().filter(|m| m.path == path) {
                out.push(AgentMark {
                    start: m.start.saturating_sub(1),
                    end: m.end.max(m.start).saturating_sub(1),
                    color: s.color,
                    strength: strength(now.duration_since(m.at)),
                });
            }
        }
        out
    }
}

fn strength(age: Duration) -> f32 {
    if age <= FRESH {
        return 1.0;
    }
    let t = ((age - FRESH).as_secs_f32() / FADE.as_secs_f32()).min(1.0);
    1.0 - t * (1.0 - FADED)
}

/// What line `line` (1-based) of the file at `path` is in, for the Trail tab: `Class.method` or `function` for
/// Python, `record id` for XML, a function or method for JavaScript; the file's name and line otherwise.
pub fn enclosing_symbol(path: &Path, line: usize) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let fallback = || format!("{name}:{line}");
    let Ok(text) = std::fs::read_to_string(path) else { return fallback() };
    let lines: Vec<&str> = text.lines().take(line.max(1)).collect();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let indent = |l: &str| l.len() - l.trim_start().len();
    let found = match ext {
        "py" => python_symbol(&lines, indent),
        "xml" => lines.iter().rev().find_map(|l| xml_symbol(l)),
        "js" | "ts" | "mjs" => lines.iter().rev().find_map(|l| js_symbol(l.trim())),
        _ => None,
    };
    found.unwrap_or_else(fallback)
}

fn python_symbol(lines: &[&str], indent: impl Fn(&str) -> usize) -> Option<String> {
    // The indentation of the line itself (or the nearest written line above it): what it is in starts left of it.
    let target = lines.iter().rev().find(|l| !l.trim().is_empty()).copied()?;
    let mut limit = indent(target) + 1;
    let mut function: Option<String> = None;
    for l in lines.iter().rev() {
        let t = l.trim_start();
        if t.is_empty() || t.starts_with('#') || indent(l) >= limit {
            continue;
        }
        let head = t.strip_prefix("async ").unwrap_or(t);
        let word = |prefix: &str| head.strip_prefix(prefix).map(|r| r.split(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("").to_string());
        if let Some(name) = word("def ") {
            if function.is_none() {
                function = Some(name);
                limit = indent(l);
                continue;
            }
        } else if let Some(class) = word("class ") {
            return Some(match function {
                Some(f) => format!("{class}.{f}"),
                None => class,
            });
        }
        limit = limit.min(indent(l));
        if limit == 0 {
            break;
        }
    }
    function
}

fn xml_symbol(line: &str) -> Option<String> {
    let t = line.trim_start();
    let tag = ["<record", "<template", "<menuitem", "<function"].into_iter().find(|tag| t.starts_with(tag))?;
    let id = t.split("id=\"").nth(1)?.split('"').next()?;
    Some(format!("{} {id}", &tag[1..]))
}

fn js_symbol(t: &str) -> Option<String> {
    let ident = |s: &str| s.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')).next().unwrap_or("").to_string();
    if let Some(rest) = t.strip_prefix("async function ").or(t.strip_prefix("function ")).or(t.strip_prefix("export function ")) {
        return Some(ident(rest)).filter(|s| !s.is_empty());
    }
    if let Some(rest) = t.strip_prefix("class ").or(t.strip_prefix("export class ")) {
        return Some(ident(rest)).filter(|s| !s.is_empty());
    }
    // A method: `name(args) {`, `async name(args) {`.
    let head = t.strip_prefix("async ").unwrap_or(t);
    let name = ident(head);
    let keyword = ["if", "for", "while", "switch", "catch", "return", "function"].contains(&name.as_str());
    (!name.is_empty() && !keyword && head[name.len()..].starts_with('(') && t.ends_with('{')).then_some(name)
}

/// `12-12,40-44` as 1-based inclusive spans; a bare `12` is `12-12`. Unreadable pieces are left out.
fn parse_spans(text: &str) -> Vec<(usize, usize)> {
    text.split(',')
        .filter_map(|piece| {
            let (a, b) = piece.split_once('-').unwrap_or((piece, piece));
            let (a, b) = (a.trim().parse::<usize>().ok()?.max(1), b.trim().parse::<usize>().ok()?);
            Some((a, b.max(a)))
        })
        .collect()
}

fn short(id: &str) -> String {
    id.chars().take(8).collect()
}

fn canonical(path: impl AsRef<Path>) -> PathBuf {
    let path = path.as_ref();
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

impl App {
    /// An `event` command from the follow hook; see the module's description.
    pub(super) fn agent_event(&mut self, parts: &[&str]) {
        let [session, label, kind, rest @ ..] = parts else { return };
        let now = Instant::now();
        let paused = self.agent.paused;
        match (*kind, rest) {
            ("read" | "edit", [path, spans, group @ ..]) => {
                let spans = parse_spans(spans);
                let Some(&(start, _)) = spans.first() else { return };
                let path = canonical(Path::new(path));
                let scratch = group.first() == Some(&":scratch");
                let group = group.first().filter(|_| !scratch).map(|g| g.to_string());
                let symbol = enclosing_symbol(&path, start);
                let visit = Visit { path: path.clone(), line: start, group, scratch, symbol };
                let s = self.agent.session_mut(session, label);
                s.last = now;
                if scratch && !s.scratch.contains(&path) {
                    s.scratch.push(path.clone());
                }
                if s.state != SessionState::Waiting {
                    s.state = SessionState::Working;
                }
                for (start, end) in spans {
                    s.marks.push_back(Mark { path: path.clone(), start, end, at: now });
                }
                while s.marks.len() > MARKS_KEPT {
                    s.marks.pop_front();
                }
                let near = s.trail.last().is_some_and(|v| v.path == visit.path && v.line.abs_diff(visit.line) <= 3);
                if !near {
                    s.trail.push(visit.clone());
                    if s.trail.len() > TRAIL_KEPT {
                        s.trail.remove(0);
                    }
                }
                let follows = !s.watch && !paused;
                if follows {
                    s.pos = None;
                    s.unseen = false;
                    self.agent.focused = Some(session.to_string());
                    self.agent.jump = Some(visit);
                } else {
                    s.unseen = true;
                }
                self.agent.marks_dirty = true;
            }
            ("state", [state, ..]) => {
                let s = self.agent.session_mut(session, label);
                s.last = now;
                s.state = match *state {
                    "waiting" => SessionState::Waiting,
                    "idle" => SessionState::Idle,
                    _ => SessionState::Working,
                };
            }
            ("start", [repository, commit, ..]) => {
                let repository = canonical(Path::new(repository));
                let s = self.agent.session_mut(session, label);
                s.starts.retain(|(r, _)| *r != repository);
                s.starts.push((repository, commit.to_string()));
            }
            ("end", _) => {
                self.agent.list.retain(|s| s.id != *session);
                self.agent.marks_dirty = true;
            }
            _ => {}
        }
    }

    /// Once a frame: moves the window for the last event of a burst, forgets old sessions, and hands the canvas
    /// the marks of the file on screen.
    pub(super) fn agent_frame(&mut self) {
        if let Some(visit) = self.agent.jump.take() {
            self.agent_open(&visit);
        }
        let now = Instant::now();
        let before = self.agent.list.len();
        self.agent.list.retain(|s| s.state == SessionState::Waiting || now.duration_since(s.last) < FORGET);
        if self.agent.list.len() != before {
            self.agent.marks_dirty = true;
        }
        let shown = self.viewer.request.as_ref().map(|r| canonical(&r.root.join(&r.path)));
        if shown != self.agent.shown {
            self.agent.shown = shown;
            self.agent.marks_dirty = true;
        }
        // Fading needs the strengths again now and then; a few times a minute is plenty.
        let fading = self.viewer.canvas.agent_marks.iter().any(|m| m.strength > FADED);
        let due = self.agent.faded_at.is_none_or(|at| now.duration_since(at) > Duration::from_secs(15));
        if self.agent.marks_dirty || (fading && due) {
            self.agent.marks_dirty = false;
            self.agent.faded_at = Some(now);
            self.viewer.canvas.agent_marks = match &self.agent.shown {
                Some(path) => self.agent.marks_for(path, now),
                None => Vec::new(),
            };
        }
    }

    /// Opens a visit: its file at its line, adding its ticket's group first when the window does not list it.
    fn agent_open(&mut self, visit: &Visit) {
        if visit.scratch {
            self.agent_open_scratch(&visit.path, visit.line);
            return;
        }
        let mut command = format!("reveal\t{}\t{}", visit.path.display(), visit.line);
        if let Some(group) = &visit.group {
            command.push('\t');
            command.push_str(group);
        }
        self.agent_command(command);
    }

    /// The Sessions panel's click on a row: where that session is now, and back and forward follow it.
    pub fn agent_go_to(&mut self, id: &str) {
        let Some(s) = self.agent.list.iter_mut().find(|s| s.id == id) else { return };
        s.unseen = false;
        s.pos = None;
        let visit = s.trail.last().cloned();
        self.agent.focused = Some(id.to_string());
        if let Some(visit) = visit {
            // The session's ticket: its group's changes list, every repository of it at once.
            if let Some(group) = visit.group.as_deref().map(canonical) {
                if !self.group_projects(&group).is_empty() {
                    self.select_group(group);
                }
            }
            self.agent_open(&visit);
        }
    }

    /// The Trail tab's click on a node: that visit, and back and forward go on from there.
    pub fn agent_trail_open(&mut self, id: &str, index: usize) {
        let Some(s) = self.agent.list.iter_mut().find(|s| s.id == id) else { return };
        let Some(visit) = s.trail.get(index).cloned() else { return };
        s.pos = if index + 1 == s.trail.len() { None } else { Some(index) };
        s.unseen = false;
        self.agent.focused = Some(id.to_string());
        self.agent_open(&visit);
    }

    /// A scratch file, outside any project: shown as a plain file, editable, with the session's marks.
    pub fn agent_open_scratch(&mut self, path: &Path, line: usize) {
        let (Some(root), Some(name)) = (path.parent(), path.file_name()) else { return };
        let request = crate::core::diff::DiffRequest {
            root: root.to_path_buf(),
            path: name.to_string_lossy().into_owned(),
            old_path: None,
            kind: None,
            source: crate::core::diff::Source::File,
            ignore_whitespace: false,
            index_version: None,
        };
        let same = self.viewer.request.as_ref() == Some(&request);
        self.viewer.set_base_stamp(None);
        self.viewer.open(request, Some(line.max(1)), same && line == 0);
    }

    /// Lists in the Changes tab what the session changed: each repository it touched against the snapshot taken
    /// when it first did.
    pub fn agent_session_changes(&mut self, id: &str) {
        let Some(s) = self.agent.list.iter().find(|s| s.id == id) else { return };
        let starts = s.starts.clone();
        let group = s.trail.iter().rev().find_map(|v| v.group.clone());
        let mut first = None;
        for (repository, commit) in starts {
            let found = self.projects.iter().find(|p| canonical(&p.url) == repository).map(|p| p.id);
            if let Some(pid) = found {
                self.compare_in(commit, "session start".into(), false, pid);
                first.get_or_insert(pid);
            }
        }
        let Some(pid) = first else {
            self.show_toast("This session has no snapshot in a listed repository yet");
            return;
        };
        match group.map(canonical).filter(|g| !self.group_projects(g).is_empty()) {
            Some(g) => self.select_group(g),
            None => {
                if self.selected != Some(pid) {
                    self.selected = Some(pid);
                    self.persist_projects();
                }
            }
        }
    }

    /// The right-click menu of a session's row.
    pub fn agent_menu(&mut self, id: &str, at: crate::geom::Point) {
        let Some(s) = self.agent.list.iter().find(|s| s.id == id) else { return };
        let (starts, scratch, watch) = (s.starts.len(), s.scratch.clone(), s.watch);
        let mut items = Vec::new();
        let owned = id.to_string();
        items.push(
            crate::app::MenuItem::new("Changes Since Session Start", move |a: &mut App| a.agent_session_changes(&owned)).disabled(starts == 0),
        );
        let owned = id.to_string();
        items.push(crate::app::MenuItem::new(if watch { "Follow This Session" } else { "Only Watch This Session" }, move |a: &mut App| a.agent_toggle_watch(&owned)));
        if !scratch.is_empty() {
            items.push(crate::app::MenuItem::separator());
            for path in scratch.into_iter().rev().take(10) {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                items.push(crate::app::MenuItem::new(format!("Scratch: {name}"), move |a: &mut App| a.agent_open_scratch(&path, 1)));
            }
        }
        let owned = id.to_string();
        items.push(crate::app::MenuItem::separator());
        items.push(crate::app::MenuItem::new("Remove From List", move |a: &mut App| {
            a.agent.list.retain(|s| s.id != owned);
            a.agent.marks_dirty = true;
        }));
        self.open_menu(at, items);
    }

    pub fn agent_toggle_watch(&mut self, id: &str) {
        if let Some(s) = self.agent.list.iter_mut().find(|s| s.id == id) {
            s.watch = !s.watch;
            s.unseen = false;
        }
    }

    pub fn agent_toggle_paused(&mut self) {
        self.agent.paused = !self.agent.paused;
        self.show_toast(if self.agent.paused { "Following paused: sessions only mark where they go" } else { "Following resumed" });
    }

    /// Back (-1) or forward (+1) through the focused session's trail.
    pub fn agent_step(&mut self, step: isize) {
        let focused = self.agent.focused.clone().or_else(|| self.agent.list.iter().max_by_key(|s| s.last).map(|s| s.id.clone()));
        let Some(s) = focused.and_then(|id| self.agent.list.iter_mut().find(|s| s.id == id)) else {
            self.show_toast("No session trail to step through");
            return;
        };
        if s.trail.is_empty() {
            return;
        }
        let end = s.trail.len() - 1;
        let at = s.pos.unwrap_or(end) as isize + step;
        if at < 0 || at as usize > end {
            let edge = if step < 0 { "Start of this session's trail" } else { "End of this session's trail" };
            self.show_toast(edge);
            return;
        }
        let at = at as usize;
        s.pos = if at == end { None } else { Some(at) };
        let visit = s.trail[at].clone();
        let label = format!("{} · {}/{}", s.label, at + 1, end + 1);
        self.agent_open(&visit);
        self.show_toast(label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_fade_from_fresh_to_faded() {
        assert_eq!(strength(Duration::from_secs(5)), 1.0);
        let mid = strength(FRESH + FADE / 2);
        assert!(mid < 1.0 && mid > FADED, "{mid}");
        assert!((strength(FRESH + FADE * 2) - FADED).abs() < 1e-6);
    }

    fn app() -> App {
        let dir = std::env::temp_dir().join(format!("agent-sessions-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        App::new(crate::app::settings::Settings::load(&dir.join("settings.ini")))
    }

    fn read(app: &mut App, session: &str, line: usize) {
        let spans = format!("{line}-{}", line + 5);
        app.agent_event(&[session, "T1", "read", "/nowhere/flow.py", &spans]);
    }

    #[test]
    fn a_followed_session_jumps_and_its_trail_steps_back_and_forward() {
        let mut app = app();
        for line in [20, 100, 180] {
            read(&mut app, "a", line);
        }
        assert_eq!(app.agent.jump.as_ref().map(|v| v.line), Some(180), "the last of a burst wins");
        let trail = |app: &App| app.agent.list[0].trail.iter().map(|v| v.line).collect::<Vec<_>>();
        assert_eq!(trail(&app), vec![20, 100, 180]);
        let pos = |app: &App| app.agent.list[0].pos;
        app.agent_step(-1);
        assert_eq!(pos(&app), Some(1));
        app.agent_step(-1);
        assert_eq!(pos(&app), Some(0));
        app.agent_step(-1);
        assert_eq!(pos(&app), Some(0), "stays at the start");
        app.agent_step(1);
        app.agent_step(1);
        assert_eq!(pos(&app), None, "back at the live end");
        // A read close to the last visit does not grow the trail.
        read(&mut app, "a", 182);
        assert_eq!(trail(&app).len(), 3);
    }

    #[test]
    fn a_watched_session_marks_without_moving_the_window() {
        let mut app = app();
        read(&mut app, "a", 20);
        app.agent.jump = None;
        app.agent_toggle_watch("a");
        read(&mut app, "a", 300);
        assert!(app.agent.jump.is_none());
        assert!(app.agent.list[0].unseen);
        assert_eq!(app.agent.list[0].marks.len(), 2);
        app.agent_go_to("a");
        assert!(!app.agent.list[0].unseen);
    }

    #[test]
    fn scratch_files_and_snapshots_are_kept_per_session() {
        let mut app = app();
        app.agent_event(&["a", "T1", "edit", "/nowhere/scratch/fix.py", "1-4", ":scratch"]);
        app.agent_event(&["a", "T1", "read", "/nowhere/scratch/fix.py", "2-2", ":scratch"]);
        let s = &app.agent.list[0];
        assert_eq!(s.scratch, vec![PathBuf::from("/nowhere/scratch/fix.py")]);
        assert!(s.trail[0].scratch && s.trail[0].group.is_none());
        app.agent_event(&["a", "", "start", "/nowhere/shop", "abc"]);
        app.agent_event(&["a", "", "start", "/nowhere/shop", "def"]);
        assert_eq!(app.agent.list[0].starts, vec![(PathBuf::from("/nowhere/shop"), "def".to_string())]);
    }

    #[test]
    fn symbols_name_the_enclosing_function() {
        let dir = std::env::temp_dir().join(format!("agent-symbols-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let py = dir.join("m.py");
        std::fs::write(&py, "import x\n\nclass Cart(Base):\n    currency = 'EUR'\n\n    def total(self):\n        a = 1\n\n        return a\n\ndef helper():\n    pass\n").unwrap();
        assert_eq!(enclosing_symbol(&py, 9), "Cart.total");
        assert_eq!(enclosing_symbol(&py, 6), "Cart.total");
        assert_eq!(enclosing_symbol(&py, 4), "Cart");
        assert_eq!(enclosing_symbol(&py, 12), "helper");
        assert_eq!(enclosing_symbol(&py, 1), "m.py:1");
        let xml = dir.join("v.xml");
        std::fs::write(&xml, "<data>\n  <record id=\"cart_form\" model=\"view\">\n    <field name=\"arch\"/>\n  </record>\n</data>\n").unwrap();
        assert_eq!(enclosing_symbol(&xml, 3), "record cart_form");
        let js = dir.join("a.js");
        std::fs::write(&js, "export class Foo extends Component {\n    async onClick(ev) {\n        if (x) {\n            go();\n").unwrap();
        assert_eq!(enclosing_symbol(&js, 4), "onClick");
    }

    #[test]
    fn states_and_end() {
        let mut app = app();
        app.agent_event(&["b", "T2", "state", "waiting"]);
        assert_eq!(app.agent.list[0].state, SessionState::Waiting);
        read(&mut app, "b", 5);
        assert_eq!(app.agent.list[0].state, SessionState::Waiting, "a read does not clear waiting");
        app.agent_event(&["b", "", "state", "working"]);
        assert_eq!(app.agent.list[0].state, SessionState::Working);
        app.agent_event(&["b", "", "end"]);
        assert!(app.agent.list.is_empty());
    }

    #[test]
    fn spans_parse_and_skip_junk() {
        assert_eq!(parse_spans("12-12,40-44,7,x-3,9-2"), vec![(12, 12), (40, 44), (7, 7), (9, 9)]);
        assert_eq!(parse_spans("0-0"), vec![(1, 1)]);
    }

    #[test]
    fn sessions_get_their_own_colour_and_keep_their_label() {
        let mut s = Sessions::default();
        let a = s.session_mut("aaaaaaaaaaaa", "T1").color;
        let b = s.session_mut("bbbbbbbbbbbb", "").color;
        assert_ne!(a, b);
        assert_eq!(s.list[1].label, "bbbbbbbb");
        s.session_mut("aaaaaaaaaaaa", "");
        assert_eq!(s.list[0].label, "T1");
    }
}
