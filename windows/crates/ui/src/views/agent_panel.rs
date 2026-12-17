//! Local patch: the Sessions panel at the top of the sidebar, one row per coding-agent session the follow hook
//! reports (`app::agent_sessions`).
//!
//! A row: the session's colour, its ticket, what it is doing (working, waiting for you, idle), the file and line it
//! is on and how long ago. A click goes there; the eye toggles Follow (the window moves with it) and Watch (the
//! row lights up instead). The header's button pauses following for every session.

use crate::app::agent_sessions::SessionState;
use crate::app::App;
use crate::geom::Rect;
use crate::icons::Icon;
use crate::paint::{Overflow, Weight};
use crate::ui::{Align, Id, Ui};
use crate::widgets::icon_button;
use std::time::Instant;

const HEADER: f32 = 26.0;
const ROW: f32 = 36.0;
/// Rows shown before the panel stops growing (the rest are the oldest, left out).
const MOST: usize = 12;

/// The height the panel needs: none without sessions.
pub fn height(app: &App, ui: &Ui) -> f32 {
    let n = app.agent.list.len().min(MOST);
    if n == 0 {
        return 0.0;
    }
    let t = ui.theme;
    t.s(HEADER) + n as f32 * t.s(ROW) + t.s(6.0)
}

pub fn panel(app: &mut App, ui: &mut Ui, rect: Rect) {
    let t = ui.theme;
    let mut area = rect;
    let header = area.take_top(t.s(HEADER));
    super::components::section_label(ui, header.x + t.s(16.0), header.center().y, header.w - t.s(60.0), "Sessions");
    let b = Rect::new(header.right() - t.s(8.0) - t.s(24.0), header.center().y - t.s(11.0), t.s(24.0), t.s(22.0));
    let paused = app.agent.paused;
    let tip = if paused { "Resume following (every session marks where it goes meanwhile)" } else { "Pause following for every session" };
    if icon_button(ui, Id::new("agent-pause"), b, Icon::Pin, tip, true, paused).clicked {
        app.agent_toggle_paused();
    }

    let now = Instant::now();
    let mut rows: Vec<_> = app.agent.list.iter().collect();
    rows.sort_by_key(|s| std::cmp::Reverse(s.last));
    let rows: Vec<_> = rows
        .into_iter()
        .take(MOST)
        .map(|s| {
            let place = s.current().map(|v| {
                let name = v.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                (format!("{name}:{}", v.line), v.path.display().to_string())
            });
            (s.id.clone(), s.label.clone(), s.color, s.state, s.watch, s.unseen, now.duration_since(s.last), place)
        })
        .collect();
    let focused = app.agent.focused.clone();
    for (id, label, color, state, watch, unseen, age, place) in rows {
        let row = area.take_top(t.s(ROW));
        let row = Rect::new(row.x + t.s(6.0), row.y + t.s(1.0), row.w - t.s(12.0), row.h - t.s(2.0));
        let r = ui.interact(Id::new("agent-row").with(&id), row);
        if unseen {
            ui.round(row, t.s(7.0), color.with_alpha(0.16));
        } else if r.hovered {
            ui.round(row, t.s(7.0), t.hover);
        } else if focused.as_deref() == Some(id.as_str()) {
            ui.round(row, t.s(7.0), t.hover.alpha(0.6));
        }
        // The colour the editor marks its lines in.
        let dot = t.s(9.0);
        ui.round(Rect::new(row.x + t.s(8.0), row.y + t.s(8.0), dot, dot), dot / 2.0, color);

        // Right: the Follow/Watch switch.
        let eye = Rect::new(row.right() - t.s(26.0), row.center().y - t.s(11.0), t.s(22.0), t.s(22.0));
        let eye_tip = if watch { "Watch: stays put and lights up this row. Click to follow" } else { "Follow: the window moves with this session. Click to only watch" };
        let eye_hit = icon_button(ui, Id::new("agent-watch").with(&id), eye, if watch { Icon::Eye } else { Icon::Target }, eye_tip, true, !watch);

        let x = row.x + t.s(24.0);
        let w = (eye.x - x - t.s(4.0)).max(0.0);
        let (state_text, state_color) = match state {
            SessionState::Working => ("working", t.text2),
            SessionState::Waiting => ("waiting", t.warning),
            SessionState::Idle => ("idle", t.text3),
        };
        let state_w = ui.text_width(state_text, t.font_w(11.0, Weight::Semibold));
        let title_w = (w - state_w - t.s(8.0)).max(0.0);
        ui.label_with(Rect::new(x, row.y + t.s(2.0), title_w, t.s(16.0)), &label, t.font_w(12.5, Weight::Medium), t.text, Align::Left, Overflow::Ellipsis);
        ui.label(Rect::new(x + w - state_w, row.y + t.s(3.0), state_w, t.s(15.0)), state_text, t.font_w(11.0, Weight::Semibold), state_color);
        let detail = match &place {
            Some((short, _)) => format!("{short} · {}", ago(age.as_secs())),
            None => ago(age.as_secs()),
        };
        ui.label_with(Rect::new(x, row.y + t.s(18.0), w, t.s(15.0)), &detail, t.font(11.0), t.text2, Align::Left, Overflow::Ellipsis);

        let tip = match &place {
            Some((_, full)) => format!("{label}\n{full}\nClick to go there · right-click for its changes and scratch files · Alt+[ / Alt+] step through its trail"),
            None => label.clone(),
        };
        if !eye_hit.hovered {
            ui.tooltip(&r, &tip);
        }
        if eye_hit.clicked {
            app.agent_toggle_watch(&id);
        } else if r.secondary {
            app.agent_menu(&id, ui.mouse());
        } else if r.clicked {
            app.agent_go_to(&id);
        }
    }
}

fn ago(secs: u64) -> String {
    match secs {
        0..=4 => "now".into(),
        5..=59 => format!("{secs}s ago"),
        60..=3599 => format!("{}m ago", secs / 60),
        _ => format!("{}h ago", secs / 3600),
    }
}
