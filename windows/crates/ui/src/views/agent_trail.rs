//! Local patch: the Trail tab beside Changes and Log. The focused coding-agent session's path through the code,
//! as a chain of nodes: one per function (or XML record) it looked at, in the order it first got there, with an
//! arrow for every move from one to the next. Moves back to an earlier node arc along the right. A click on a node
//! opens its file where the session last was in it.

use crate::app::agent_sessions::Session;
use crate::app::App;
use crate::geom::{Color, Point, Rect};
use crate::icons::Icon;
use crate::paint::{Overflow, Placement, VectorPath, Weight};
use crate::ui::{Align, Id, Ui};
use crate::widgets::{icon_button, scroll_area};
use std::path::PathBuf;

const HEADER: f32 = 34.0;
const NODE: f32 = 42.0;
const GAP: f32 = 22.0;
/// Room on the right for the arcs of moves back.
const ARCS: f32 = 34.0;

/// One function the session looked at.
struct Node {
    path: PathBuf,
    symbol: String,
    /// The trail's index of the last visit to it: where a click goes.
    last: usize,
    visits: usize,
}

/// The nodes in first-visit order, and the moves between them (from, to), each once.
fn graph(s: &Session) -> (Vec<Node>, Vec<(usize, usize)>, Vec<usize>) {
    let mut nodes: Vec<Node> = Vec::new();
    let mut of_visit = Vec::with_capacity(s.trail.len());
    for (i, v) in s.trail.iter().enumerate() {
        let at = match nodes.iter().position(|n| n.path == v.path && n.symbol == v.symbol) {
            Some(at) => at,
            None => {
                nodes.push(Node { path: v.path.clone(), symbol: v.symbol.clone(), last: i, visits: 0 });
                nodes.len() - 1
            }
        };
        nodes[at].last = i;
        nodes[at].visits += 1;
        of_visit.push(at);
    }
    let mut edges = Vec::new();
    for pair in of_visit.windows(2) {
        let edge = (pair[0], pair[1]);
        if edge.0 != edge.1 && !edges.contains(&edge) {
            edges.push(edge);
        }
    }
    (nodes, edges, of_visit)
}

fn arrowhead(ui: &mut Ui, tip: Point, dx: f32, dy: f32, size: f32, color: Color) {
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let (ux, uy) = (dx / len, dy / len);
    let (bx, by) = (tip.x - ux * size, tip.y - uy * size);
    let mut path = VectorPath::new();
    path.move_to(tip.x, tip.y)
        .line_to(bx - uy * size * 0.55, by + ux * size * 0.55)
        .line_to(bx + uy * size * 0.55, by - ux * size * 0.55)
        .close();
    ui.painter.fill_path(&path, Placement { offset: Point::new(0.0, 0.0), scale: 1.0 }, color);
}

pub fn panel(app: &mut App, ui: &mut Ui, rect: Rect) {
    let t = ui.theme;
    let mut area = rect;
    let focused = app.agent.focused.clone().or_else(|| app.agent.list.iter().max_by_key(|s| s.last).map(|s| s.id.clone()));
    let Some(session) = focused.and_then(|id| app.agent.list.iter().find(|s| s.id == id)).cloned() else {
        super::components::empty_state(ui, area, Icon::Target, "No session trail yet", "Where a coding-agent session goes in the code shows here");
        return;
    };

    // The header: whose trail, and buttons to switch to the other sessions'.
    let header = area.take_top(t.s(HEADER));
    let dot = t.s(9.0);
    ui.round(Rect::new(header.x + t.s(12.0), header.center().y - dot / 2.0, dot, dot), dot / 2.0, session.color);
    let others = app.agent.list.len() > 1;
    let buttons = if others { t.s(56.0) } else { 0.0 };
    let title = Rect::new(header.x + t.s(28.0), header.y, header.w - t.s(36.0) - buttons, header.h);
    ui.label_with(title, &session.label, t.font_w(12.0, Weight::Semibold), t.text, Align::Left, Overflow::Ellipsis);
    if others {
        let b = |i: f32| Rect::new(header.right() - t.s(8.0) - t.s(24.0) * i, header.center().y - t.s(11.0), t.s(22.0), t.s(22.0));
        let mut ids: Vec<(std::time::Instant, String)> = app.agent.list.iter().map(|s| (s.last, s.id.clone())).collect();
        ids.sort_by(|a, b| b.0.cmp(&a.0));
        let at = ids.iter().position(|(_, id)| *id == session.id).unwrap_or(0);
        let step = |d: isize| ids[(at as isize + d).rem_euclid(ids.len() as isize) as usize].1.clone();
        if icon_button(ui, Id::new("trail-prev"), b(2.0), Icon::ArrowLeft, "Previous session's trail", true, false).clicked {
            app.agent.focused = Some(step(-1));
        }
        if icon_button(ui, Id::new("trail-next"), b(1.0), Icon::ArrowRight, "Next session's trail", true, false).clicked {
            app.agent.focused = Some(step(1));
        }
    }
    ui.hline(area.x, area.y, area.w, t.hairline.alpha(0.5));
    area.take_top(1.0);

    let (nodes, edges, of_visit) = graph(&session);
    if nodes.is_empty() {
        super::components::empty_state(ui, area, Icon::Target, "Nothing visited yet", "");
        return;
    }
    let current = of_visit.get(session.pos.unwrap_or(session.trail.len().saturating_sub(1))).copied();
    let step = t.s(NODE + GAP);
    let top_pad = t.s(14.0);
    let content = top_pad * 2.0 + nodes.len() as f32 * step - t.s(GAP);

    // A new node while the session is followed: bring it into view.
    if nodes.len() != app.agent.trail_seen.1 || app.agent.trail_seen.0 != session.id {
        let grew = app.agent.trail_seen.0 == session.id && nodes.len() > app.agent.trail_seen.1;
        app.agent.trail_seen = (session.id.clone(), nodes.len());
        if grew && session.pos.is_none() {
            app.agent.trail_scroll.offset = content;
        }
    }
    let mut scroll = app.agent.trail_scroll;
    scroll_area(ui, Id::new("trail-scroll"), area, content, &mut scroll);
    app.agent.trail_scroll = scroll;
    let y0 = area.y + top_pad - scroll.offset;

    let left = area.x + t.s(12.0);
    let right = area.right() - t.s(ARCS);
    let node_rect = |i: usize| Rect::new(left, y0 + i as f32 * step, (right - left).max(t.s(60.0)), t.s(NODE));
    let circle = t.s(26.0);
    let at = Placement { offset: Point::new(0.0, 0.0), scale: 1.0 };
    let line = session.color.with_alpha(0.55);

    ui.push_clip(area);
    // Arrows first, under the nodes.
    let mut arcs = 0usize;
    for &(from, to) in &edges {
        let (a, b) = (node_rect(from), node_rect(to));
        if to == from + 1 {
            let x = a.x + t.s(8.0) + circle / 2.0;
            let mut p = VectorPath::new();
            p.move_to(x, a.bottom()).line_to(x, b.y - t.s(2.0));
            ui.painter.stroke_path(&p, at, 1.6, line);
            arrowhead(ui, Point::new(x, b.y - t.s(1.0)), 0.0, 1.0, t.s(7.0), line);
        } else {
            // Any other move, forward or back: an arc on the right, wider the more there are.
            arcs += 1;
            let bulge = t.s(10.0) + t.s(5.0) * (arcs % 4) as f32;
            let (sy, ey) = (a.center().y, b.center().y);
            let start = Point::new(a.right(), sy);
            let end = Point::new(b.right() + t.s(2.0), ey);
            let mut p = VectorPath::new();
            p.move_to(start.x, start.y)
                .cubic_to(Point::new(start.x + bulge * 2.0, sy), Point::new(end.x + bulge * 2.0, ey), end);
            ui.painter.stroke_path(&p, at, 1.4, line.with_alpha(0.4));
            arrowhead(ui, Point::new(end.x - t.s(1.0), ey), -1.0, 0.0, t.s(7.0), line.with_alpha(0.55));
        }
    }

    let mut open: Option<usize> = None;
    for (i, node) in nodes.iter().enumerate() {
        let r = node_rect(i);
        if r.bottom() < area.y || r.y > area.bottom() {
            continue;
        }
        let hit = ui.interact(Id::new("trail-node").with(i), r);
        let here = current == Some(i);
        let fill = if here { session.color.with_alpha(0.28) } else if hit.hovered { t.hover } else { t.panel };
        ui.round(r, t.s(NODE / 2.0), fill);
        ui.painter.stroke_round_rect(r, t.s(NODE / 2.0), if here { 1.8 } else { 1.0 }, session.color.with_alpha(if here { 0.95 } else { 0.5 }));
        // The circle: the order it was first reached in.
        let c = Rect::new(r.x + t.s(8.0), r.center().y - circle / 2.0, circle, circle);
        ui.round(c, circle / 2.0, session.color.with_alpha(if here { 1.0 } else { 0.75 }));
        let number = (i + 1).to_string();
        ui.label_with(c, &number, t.font_w(11.0, Weight::Bold), Color::WHITE, Align::Center, Overflow::Clip);
        let x = c.right() + t.s(8.0);
        let w = (r.right() - x - t.s(14.0)).max(0.0);
        // `Class.method`: the method as the title, the class under it.
        let (owner, name) = match node.symbol.rsplit_once('.') {
            Some((owner, name)) if !node.symbol.contains(':') => (Some(owner), name),
            _ => (None, node.symbol.as_str()),
        };
        ui.label_with(Rect::new(x, r.y + t.s(5.0), w, t.s(17.0)), name, t.font_w(12.0, Weight::Semibold), t.text, Align::Left, Overflow::Ellipsis);
        let file = node.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let line_no = session.trail.get(node.last).map_or(0, |v| v.line);
        let mut detail = match owner {
            Some(owner) => format!("{owner} · {file}:{line_no}"),
            None => format!("{file}:{line_no}"),
        };
        if node.visits > 1 {
            detail.push_str(&format!(" · {}×", node.visits));
        }
        ui.label_with(Rect::new(x, r.y + t.s(22.0), w, t.s(15.0)), &detail, t.font(10.5), t.text2, Align::Left, Overflow::Ellipsis);
        ui.tooltip(&hit, &format!("{}\n{}:{line_no}", node.symbol, node.path.display()));
        if hit.clicked {
            open = Some(node.last);
        }
    }
    ui.pop_clip();
    if let Some(index) = open {
        app.agent_trail_open(&session.id, index);
    }
}
