<h1 align="center">DiffCode Agent</h1>

<p align="center">
  <b>A fork of <a href="https://github.com/ihou/DiffCode">DiffCode</a> that watches coding agents work.</b><br>
  See which files and functions each Claude Code session reads and changes, as it happens, next to a diff viewer and editor.
</p>

<p align="center">
  <img src="docs/agent/window.png" width="900" alt="DiffCode Agent: the Sessions panel, the Trail tab and the lines a session read">
</p>

DiffCode is a light diff viewer and editor. This fork adds a channel for an agent's hooks to drive it, and a set
of views built on that channel. With several agent sessions running at once, it shows where each one is, what it
read, what it changed, and how it got there.

The fork changes only the Linux (GTK) build. The macOS and Windows builds are upstream's, unchanged. Upstream's
README is kept as [README.upstream.md](README.upstream.md).

## What the fork adds

**An agent channel.** `DiffCode --agent '<command>'` hands a command to the running main window over its
single-instance socket, without raising it, and opens the window when none is running. Fields are tab-separated:

| Command | Effect |
|---|---|
| `reveal <path> <line> [<group>]` | Open a file at a line, adding its repository (or its group folder) first |
| `compare <repo> <ref> [<group>]` | List in the Changes tab what the repository changed since it forked from `<ref>` |
| `add <folder>` | List a folder as a group of the repositories in it |
| `event <session> <title> <kind> ...` | Report what a session did (below) |
| `session-changes <session>` | What that session changed since it started |
| `show trail` | Open the Trail tab |

Event kinds are `read` and `edit` with a path and line spans (`12-12,40-44`), `state` with `working`, `waiting` or
`idle`, `start` with a repository and a snapshot commit, and `end`. The code is in
`windows/crates/ui/src/app/agent_follow.rs` and `agent_sessions.rs`.

**Line marks.** The lines each session read or changed are tinted in its colour, with a bar on the gutter's edge
and a strip on the overview ruler. Marks stay at full strength for 20 seconds, then fade over 15 minutes. Several
sessions in one file each keep their own colour.

**A Sessions panel.** It sits at the top of the sidebar, one row per session. A row shows the session's title (as
the Claude app names it), its state (working, waiting, idle) and the file and line it is on. Clicking a
row opens that file and selects the session's group. While sessions are listed, the Projects list folds under its
header.

**Follow and Watch.** In Follow mode the window moves with a session. In Watch mode it stays put and the
session's row lights up when the session moves. A button in the panel's header pauses following for every
session.

**A trail.** Alt+[ and Alt+] step back and forward through the places the focused session visited.

**A Trail tab.** It sits beside Changes and Log (Alt+T) and draws the focused session's path as a chain of nodes.
Each node is a function it looked at: `Class.method` for Python, `record id` for XML, a function or method for
JavaScript, and `file:line` otherwise. Nodes are numbered in the order the session first reached them. A down
arrow is a move to the next new node, and an arc is any other move, such as a jump back. Clicking a node opens
its file where the session last was in it.

<p align="center"><img src="docs/agent/trail.png" width="320" alt="The Trail tab"></p>

**Changes since the session started.** The first time a session touches a repository, the hook commits a
snapshot of its tracked files, uncommitted changes included. It builds the snapshot with an index of its own,
so it never locks the repository's index under the agent's git commands. Right-click a session's row and choose
"Changes Since Session Start" to list only what that session changed, commits included.

**Scratch files.** Code a session writes outside every repository, such as a one-off script in its scratch
folder, opens as a plain file with the session's marks. The row's right-click menu lists these files.

**Groups.** A folder holding a `.agent-group.json` is listed as one group of the repositories in it, for
example one task's worktrees. The file can record a base for each repository, `{"base": {"backend": "origin/main"}}`,
and the hook compares each repository that has commits of its own against its base. A main checkout no longer
lists its linked worktrees under it, so they appear through their groups instead.
`DIFFCODE_LIST_WORKTREES=1` brings the listing back.

**Hardening.** Every git call runs with `core.fsmonitor=false`, so a repository's config cannot make DiffCode
run a program. The scratch folder for diffed copies is created with mode 0700.

## Setup (Linux)

Build the app (Rust and GTK 3; see [README.upstream.md](README.upstream.md#install) for the dependencies):

```bash
cd windows && cargo build --release -p diffcode
```

Then register the hook in `~/.claude/settings.json`. `agent/claude-settings.example.json` lists the events, and
`/path/to/diffcode-agent` is wherever you cloned this repository. Turn following on:

```bash
agent/follow on        # also: off, pause, resume, status, base <ref>
agent/diffcode         # starts the main window with a private temp folder
```

Start the window from a folder outside any repository (your home folder, say). Started inside a repository, it
opens a window of that repository's own, and the hook's commands go to the main window instead.

To keep folders out of the viewer (client data, logs), list their names, one per line, in
`~/.config/diffcode-follow/private`. Their files are never shown, except code a session wrote there itself.
Files over 5 MB are never shown.

## Limits

- Bash commands are followed when they read a file with grep, rg, sed, cat, head, tail, awk, nl, less or bat.
  `git show <rev>:<path>` and `git grep` are not.
- A whole-file Read marks every line it returned.
- Function names are worked out when a visit is recorded; a session's trail from before DiffCode started is lost.
- The hook targets Claude Code's hook events. Another agent can drive the window through `DiffCode --agent`.

## License

GPL-3.0, as upstream. DiffCode is © 2026 the DiffCode authors. The changes in this fork were made in December
2026; the files they touch mark them with "Local patch" comments, and `git log` lists them. As upstream asks of
modified versions, this fork goes by its own name.
