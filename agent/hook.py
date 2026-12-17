#!/usr/bin/env python3
"""Claude Code hook: a patched DiffCode (DiffCode Agent) follows what each agent session reads and changes.

Everything goes to DiffCode's main window, as `DiffCode --agent '<command>'` (see
windows/crates/ui/src/app/agent_follow.rs and agent_sessions.rs for the commands).

- PostToolUse on Read, Edit, MultiEdit, Write, Grep, and Bash commands that read a file (grep, rg, sed -n, cat,
  head, ...): an `event` with the lines the session read or changed. DiffCode marks them in the session's colour,
  adds them to its trail, and (in Follow mode) opens the file there.
- SessionStart, UserPromptSubmit, Stop, Notification, SessionEnd: the session's state for the Sessions panel.
- The first time a session touches a repository: a snapshot commit, for "Changes Since Session Start".
- A folder holding a `.agent-group.json` is a group: the repositories in it are listed together, and each one
  with commits on top of the base the file records is compared with it.
- Scratch files: code the session writes outside every repository, or inside a private folder (see PRIVATE), is
  followed too, as a plain file.

Off unless ~/.config/diffcode-follow/enabled exists (see the `follow` script). Never blocks or fails the agent:
every error is swallowed and the hook exits 0 with no output.
"""
import json
import os
import re
import shlex
import subprocess
import sys
import time
from pathlib import Path

CONFIG = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "diffcode-follow"
STATE = Path(os.environ.get("XDG_RUNTIME_DIR", "/tmp")) / "diffcode-follow"
DIFFCODE = os.environ.get("DIFFCODE_BIN", str(Path(__file__).resolve().parent / "diffcode"))
BUILT = Path(__file__).resolve().parent.parent / "windows/target/release/DiffCode"
# Reveals closer together than this replace each other: the window shows the latest, not a flicker of all.
SETTLE = 0.4
# Folders whose files are never shown, nor files larger than MAX_BYTES.
SKIP_PARTS = {".git", "node_modules"}
# Private folders: names listed one per line in ~/.config/diffcode-follow/private (client data, logs, notes). Their
# files are never shown, except scratch files: code a session wrote there itself (a one-off script).
try:
    PRIVATE = {l.strip() for l in (CONFIG / "private").read_text().splitlines() if l.strip()}
except OSError:
    PRIVATE = set()
SKIP_PARTS |= PRIVATE
SCRATCH_SUFFIXES = {".py", ".xml", ".js", ".ts", ".sql", ".sh", ".html", ".css", ".scss"}
MAX_BYTES = 5 * 1024 * 1024


def git(cwd, *args):
    out = subprocess.run(["git", "-C", cwd, *args], capture_output=True, text=True, timeout=5)
    return out.stdout.strip() if out.returncode == 0 else ""


def send(command, group=None):
    """Hands `command` to DiffCode's main window, opening it if needed, without waiting for it. `group`: the
    ticket folder, added as the group of its repositories when the window does not list the repository yet."""
    if group and Path(group, GROUP_FILE).is_file():
        command += "\t" + group
    subprocess.Popen(
        [DIFFCODE, "--agent", command],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        start_new_session=True, cwd=str(Path.home()),
    )


def base_ref(worktree):
    """The ref a plain repository is compared with: the `follow base` override, the branch's upstream when it is
    another branch, origin's default branch, or a local main/master."""
    override = (CONFIG / "base").read_text().strip() if (CONFIG / "base").exists() else ""
    if override:
        return override
    upstream = git(worktree, "rev-parse", "--symbolic-full-name", "@{upstream}")
    branch = git(worktree, "symbolic-ref", "-q", "--short", "HEAD")
    # A branch's own pushed copy is no base: it shows nothing that is not pushed yet.
    if upstream and not upstream.endswith("/" + branch):
        return upstream
    default = git(worktree, "symbolic-ref", "-q", "refs/remotes/origin/HEAD")
    if default:
        return default
    for name in ("refs/heads/main", "refs/heads/master"):
        if git(worktree, "rev-parse", "-q", "--verify", name):
            return name
    return ""


GROUP_FILE = ".agent-group.json"


def ticket_dir(path):
    """The nearest folder above `path` holding a group file, or None."""
    p = Path(path)
    for parent in p.parents:
        if (parent / GROUP_FILE).is_file():
            return str(parent)
    return None


def session_file(session):
    return STATE / ("session-" + "".join(c for c in session if c.isalnum() or c == "-"))


def window_for(session, path):
    """The folder whose window shows `path`, remembering a ticket for the session."""
    ticket = ticket_dir(path)
    if ticket:
        session_file(session).write_text(ticket)
        return ticket
    remembered = session_file(session)
    if remembered.exists() and Path(remembered.read_text()).is_dir():
        return remembered.read_text()
    return git(str(Path(path).parent), "rev-parse", "--show-toplevel") or None


def compare_targets(window):
    """(repository, base) pairs to compare in `window`."""
    meta_path = Path(window) / GROUP_FILE
    if not meta_path.is_file():
        ref = base_ref(window)
        return [(window, ref)] if ref else []
    # {"base": {"<repository folder, relative to the group>": "<commit or ref>", ...}}
    meta = json.loads(meta_path.read_text())
    return [(str(Path(window) / repo), ref) for repo, ref in (meta.get("base") or {}).items()]


def compare(window, session):
    """Sends `compare` for each repository of the ticket that has commits on top of its base and has not been
    compared at this HEAD in this session yet."""
    marker = STATE / "compared"
    seen = marker.read_text().splitlines() if marker.exists() else []
    added = []
    for repo, ref in compare_targets(window):
        if not Path(repo).is_dir():
            continue
        head = git(repo, "rev-parse", "HEAD")
        key = f"{session}:{repo}:{head}"
        # Only a tree with commits of its own: one merely behind its base has nothing to review.
        if not head or key in seen or git(repo, "rev-list", "--count", f"{ref}..HEAD") in ("", "0"):
            continue
        send(f"compare\t{repo}\t{ref}", window)
        added.append(key)
    if added:
        marker.write_text("\n".join((seen + added)[-500:]) + "\n")


def line_of(path, text):
    """The 1-based line where `text` starts in the file at `path`, or 1."""
    if not text:
        return 1
    try:
        content = Path(path).read_text(errors="replace")
    except OSError:
        return 1
    at = content.find(text)
    return content.count("\n", 0, at) + 1 if at >= 0 else 1


# Commands that read a file, whose file argument the hook follows.
READERS = {"grep", "egrep", "rg", "sed", "cat", "head", "tail", "less", "bat", "nl", "awk"}
SEPARATORS = {";", "&&", "||", "|"}
# "path:line:" (several files) or "line:" / "line-" (one file) at the start of a grep or rg output line.
MATCH_WITH_PATH = re.compile(r"^(?P<path>[^:\n]+):(?P<line>\d+)[:-]", re.M)
MATCH_LINE = re.compile(r"^(?P<line>\d+)[:-]", re.M)


def response_text(response):
    """The text a tool printed, whatever shape its response has."""
    if isinstance(response, str):
        return response
    if isinstance(response, dict):
        for key in ("stdout", "output", "content", "result"):
            if isinstance(response.get(key), str):
                return response[key]
        return json.dumps(response)
    return ""


def segments(command):
    """The command's simple commands, as argument lists, split at ; && || and |."""
    try:
        lexer = shlex.shlex(command, posix=True, punctuation_chars=";&|")
        lexer.whitespace_split = True
        tokens = list(lexer)
    except ValueError:
        return []
    out, current = [], []
    for token in tokens:
        if token in SEPARATORS:
            out.append(current)
            current = []
        else:
            current.append(token)
    out.append(current)
    return [seg for seg in out if seg]


# grep/rg hit lines kept per call: enough to mark what a search turned up without flooding the editor.
HITS_KEPT = 60


def grep_hits(output, cwd):
    """{path: [lines]} from grep/rg output: "path:line:" (several files), else "line:" for one file (key None)."""
    hits = {}
    for m in MATCH_WITH_PATH.finditer(output):
        path = os.path.normpath(os.path.join(cwd, m["path"]))
        if os.path.isfile(path):
            hits.setdefault(path, []).append(int(m["line"]))
    if not hits:
        lines = [int(m["line"]) for m in MATCH_LINE.finditer(output)]
        if lines:
            hits[None] = lines
    return hits


def from_bash(command, cwd, output):
    """(path, [(start, end)]) of the first file a shell command reads, or None. Follows `cd` along the way."""
    for args in segments(command):
        name = os.path.basename(args[0])
        if name == "cd" and len(args) > 1:
            cwd = os.path.normpath(os.path.join(cwd, os.path.expanduser(args[1])))
            continue
        if name not in READERS:
            continue
        files = []
        for arg in args[1:]:
            if arg.startswith("-"):
                continue
            path = os.path.normpath(os.path.join(cwd, os.path.expanduser(arg)))
            if os.path.isfile(path):
                files.append(path)
        if name in ("grep", "egrep", "rg"):
            hits = grep_hits(output, cwd)
            if None in hits and files:
                return files[0], [(n, n) for n in hits[None][:HITS_KEPT]]
            for path, lines in hits.items():
                if path:
                    return path, [(n, n) for n in lines[:HITS_KEPT]]
            if files:
                return files[0], [(1, 1)]
            continue
        if not files:
            continue
        if name == "sed":
            return files[0], [sed_range(args[1:], files)]
        if name == "head":
            count = next((int(a[1:]) for a in args[1:] if re.fullmatch(r"-\d+", a)), 10)
            return files[0], [(1, count)]
        return files[0], [(1, 1)]
    return None


def sed_range(args, files):
    """The lines a sed script prints: `120,180p` gives (120, 180), `120p;130p` (120, 120), `/def foo/,+30p` the
    first line matching `def foo` and the 30 after it; (1, 1) otherwise."""
    for arg in args:
        if arg.startswith("-") or (files and os.path.normpath(arg) == os.path.normpath(files[0])):
            continue
        numbers = re.match(r"^(\d+)(?:,(\+?)(\d+))?", arg)
        if numbers:
            first = int(numbers[1])
            if numbers[3] is None:
                return first, first
            last = first + int(numbers[3]) if numbers[2] else int(numbers[3])
            return first, max(first, last)
        pattern = re.match(r"^/((?:[^/\\]|\\.)+)/(?:,\+(\d+))?", arg)
        if pattern and files:
            # sed's basic regex: \| is alternation, ( ) are literal; good enough for Python's re after swapping.
            expr = pattern[1].replace("\\|", "|").replace("\\(", "(").replace("\\)", ")")
            after = int(pattern[2]) if pattern[2] else 0
            try:
                regex = re.compile(expr)
                with open(files[0], errors="replace") as f:
                    for number, text in enumerate(f, 1):
                        if regex.search(text):
                            return number, number + after
            except (re.error, OSError):
                pass
            return 1, 1
    return 1, 1


def from_grep_tool(output):
    """(path, [(line, line)]) of the Grep tool's hits in the first file, or that file at line 1 when the output
    lists files only."""
    hits = {}
    for m in re.finditer(r"^(?P<path>/[^:\n]+):(?P<line>\d+):", output, re.M):
        if os.path.isfile(m["path"]):
            hits.setdefault(m["path"], []).append(int(m["line"]))
    if hits:
        path, lines = next(iter(hits.items()))
        return path, [(n, n) for n in lines[:HITS_KEPT]]
    for candidate in re.findall(r"(/[^\s:\"]+)", output):
        if os.path.isfile(candidate):
            return candidate, [(1, 1)]
    return None


def read_range(tool_input, response):
    """The lines a Read call returned: from its response when it says, else from offset and limit."""
    start = int(tool_input.get("offset") or 1)
    count = None
    if isinstance(response, dict):
        info = response.get("file") if isinstance(response.get("file"), dict) else response
        count = info.get("numLines")
        start = int(info.get("startLine") or start)
    if not isinstance(count, int):
        count = int(tool_input.get("limit") or 2000)
    return start, start + max(count, 1) - 1


def target(event):
    """(kind, path, [(start, end)]) the tool call looked at or changed, or None."""
    tool = event.get("tool_name", "")
    tool_input = event.get("tool_input") or {}
    response = event.get("tool_response")
    if tool == "Bash":
        found = from_bash(tool_input.get("command", ""), event.get("cwd") or os.getcwd(), response_text(response))
        return ("read", *found) if found else None
    if tool == "Grep":
        found = from_grep_tool(response_text(response))
        return ("read", *found) if found else None
    path = tool_input.get("file_path") or ""
    if tool == "Read":
        return "read", path, [read_range(tool_input, response)]
    if tool in ("Edit", "MultiEdit"):
        edits = tool_input.get("edits") or [tool_input]
        ranges = []
        for edit in edits[:20]:
            text = edit.get("new_string", "")
            first = line_of(path, text)
            ranges.append((first, first + text.count("\n")))
        return "edit", path, ranges
    if tool == "Write":
        lines = (tool_input.get("content") or "").count("\n") + 1
        return "edit", path, [(1, lines)]
    return None


# How much of a transcript's end to search for the session's title; the app writes it again every turn or so.
TITLE_TAIL = 512 * 1024


def session_title(event):
    """The session's title as the Claude app shows it: the transcript's last `custom-title` line, or None."""
    path = event.get("transcript_path")
    if not path:
        return None
    try:
        with open(path, "rb") as f:
            f.seek(0, os.SEEK_END)
            f.seek(max(0, f.tell() - TITLE_TAIL))
            tail = f.read().decode("utf-8", "replace")
    except OSError:
        return None
    for line in reversed(tail.splitlines()):
        if '"custom-title"' not in line and '"agent-name"' not in line:
            continue
        try:
            entry = json.loads(line)
        except ValueError:
            continue
        title = entry.get("customTitle") or entry.get("agentName")
        if title:
            # A tab would split the command's fields.
            return " ".join(title.split())
    return None


def session_label(session, event):
    """What the Sessions panel calls the session: its title, else its ticket, else its working folder."""
    title = session_title(event)
    if title:
        return title
    remembered = session_file(session)
    if remembered.exists():
        return Path(remembered.read_text()).name
    return Path(event.get("cwd") or os.getcwd()).name


def send_event(session, label, *fields, group=None, scratch=False):
    """Hands an `event` to DiffCode's main window (see app::agent_sessions)."""
    command = "\t".join(["event", session, label, *map(str, fields)])
    if scratch:
        command += "\t:scratch"
        group = None
    send(command, group)


def written_file(session):
    return STATE / f"written-{session}"


def scratch_files(session):
    try:
        return set(written_file(session).read_text().splitlines())
    except OSError:
        return set()


def is_scratch(session, kind, path, toplevel):
    """Whether `path` is a scratch file of the session: code it wrote outside the repositories, or in a private
    folder; and, once it has, its later reads of that file."""
    if path in scratch_files(session):
        return True
    parts = Path(path).parts
    if kind != "edit" or Path(path).suffix not in SCRATCH_SUFFIXES or (SKIP_PARTS - PRIVATE).intersection(parts):
        return False
    if not PRIVATE.intersection(parts) and toplevel:
        return False
    with open(written_file(session), "a") as f:
        f.write(path + "\n")
    return True


def snapshot(session, label, toplevel):
    """The first time the session touches a repository: a commit of its tracked files as they are, uncommitted
    changes included, handed to DiffCode for "Changes Since Session Start". Built in a detached child with an
    index of its own, so the repository's index is never locked under the session's git commands."""
    import hashlib
    marker = STATE / f"start-{session}-{hashlib.sha1(toplevel.encode()).hexdigest()[:12]}"
    try:
        marker.touch(exist_ok=False)
    except FileExistsError:
        return
    if os.fork():
        return
    try:
        detach()
        head = git(toplevel, "rev-parse", "HEAD")
        commit = head
        index = git(toplevel, "rev-parse", "--path-format=absolute", "--git-path", "index")
        scratch = STATE / f"index-{os.getpid()}"
        if head and index and os.path.exists(index):
            import shutil
            shutil.copyfile(index, scratch)
            env = dict(os.environ, GIT_INDEX_FILE=str(scratch), GIT_OPTIONAL_LOCKS="0")
            run = lambda *a: subprocess.run(["git", "-C", toplevel, *a], capture_output=True, text=True, timeout=60, env=env)
            if run("add", "-u").returncode == 0:
                tree = run("write-tree").stdout.strip()
                made = run("commit-tree", tree, "-p", head, "-m", "diffcode: session start").stdout.strip() if tree else ""
                commit = made or head
            scratch.unlink(missing_ok=True)
        if commit:
            Path(f"{marker}.repo").write_text(toplevel)
            marker.write_text(commit)
            send_event(session, label, "start", toplevel, commit)
    finally:
        os._exit(0)


def reveal(session, event):
    found = target(event)
    if not found:
        return
    kind, path, ranges = found
    if not path or not os.path.isabs(path) or not os.path.isfile(path) or os.path.getsize(path) > MAX_BYTES:
        return
    spans = ",".join(f"{max(a, 1)}-{max(b, a, 1)}" for a, b in ranges[:HITS_KEPT])
    toplevel = git(str(Path(path).parent), "rev-parse", "--show-toplevel")
    label = session_label(session, event)
    if is_scratch(session, kind, path, toplevel):
        send_event(session, label, kind, path, spans, scratch=True)
        return
    # Client data and big logs stay out of the viewer.
    if any(part in SKIP_PARTS for part in Path(path).parts):
        return
    window = window_for(session, path)
    if not window:
        return
    if toplevel:
        snapshot(session, label, toplevel)
    send_event(session, label, kind, path, spans, group=window)


def detach():
    """In a forked child: a session of its own, and stdio off the hook's pipes, which Claude Code waits on."""
    os.setsid()
    null = os.open(os.devnull, os.O_RDWR)
    for fd in (0, 1, 2):
        os.dup2(null, fd)


def main():
    if not (CONFIG / "enabled").exists() or (CONFIG / "paused").exists():
        return
    if not os.access(DIFFCODE, os.X_OK) or ("DIFFCODE_BIN" not in os.environ and not BUILT.exists()):
        return
    event = json.load(sys.stdin)
    session = event.get("session_id", "")
    STATE.mkdir(mode=0o700, exist_ok=True)
    name = event.get("hook_event_name")
    if name == "PostToolUse":
        reveal(session, event)
    elif name in ("Notification", "SessionEnd"):
        label = session_label(session, event)
        if name == "SessionEnd":
            send_event(session, label, "end")
            for leftover in [written_file(session), *STATE.glob(f"start-{session}-*")]:  # .repo files too
                leftover.unlink(missing_ok=True)
        else:
            send_event(session, label, "state", "waiting")
    elif name in ("SessionStart", "UserPromptSubmit", "Stop"):
        remembered = session_file(session)
        label = session_label(session, event)
        send_event(session, label, "state", "idle" if name == "Stop" else "working")
        # The snapshots again, for a window opened since they were taken.
        if name == "UserPromptSubmit":
            for marker in (m for m in STATE.glob(f"start-{session}-*") if m.suffix != ".repo"):
                commit = marker.read_text().strip()
                if commit and (STATE / f"{marker.name}.repo").exists():
                    send_event(session, label, "start", (STATE / f"{marker.name}.repo").read_text(), commit)
        if remembered.exists():
            window = remembered.read_text()
        else:
            window = git(event.get("cwd") or os.getcwd(), "rev-parse", "--show-toplevel")
        if window and Path(window).is_dir():
            compare(window, session)


if __name__ == "__main__":
    try:
        main()
    except Exception:
        pass
    sys.exit(0)
