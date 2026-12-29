//! First-party Helix/Ghostty/Linear-craft Sessions, Inspector, and Palette panes.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use crate::ui_state::{FocusPane, InspectorTab, MilieuApp, TimelineEntry};

pub(crate) fn render_sessions_rail(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect) {
    let t = &app.theme;
    let bg = t.bg_panel;
    let focused = app.focus_pane == FocusPane::Sessions || app.show_sessions_drawer;
    let mut lines = Vec::with_capacity(usize::from(area.height));
    lines.push(Line::from(vec![
        Span::styled(
            if focused { " ▎" } else { "  " },
            t.fg(t.accent_primary, bg),
        ),
        Span::styled(
            "Sessions",
            if focused {
                t.bold(t.fg_primary, bg)
            } else {
                t.muted(bg)
            },
        ),
    ]));
    for (idx, item) in app.runs_view.work_items.iter().enumerate() {
        let selected = focused && idx == app.runs_view.selected_work_item;
        let highlighted = selected || item.active;
        let row_bg = if highlighted { t.bg_elevated } else { bg };
        let rail = if selected || item.active { "▎" } else { " " };
        let rail_color = if selected {
            t.accent_primary
        } else {
            t.fg_muted
        };
        let (glyph, gcol) = match item.turn_status.as_str() {
            "parked" => ("◐", t.state_warn),
            "live" | "active" => ("●", t.state_ok),
            _ => ("·", t.fg_muted),
        };
        let max_name = usize::from(area.width).saturating_sub(5);
        let name = clip(&item.name, max_name);
        lines.push(Line::from(vec![
            Span::styled(rail, t.fg(rail_color, row_bg)),
            Span::styled(
                format!(" {name} "),
                if highlighted {
                    t.fg(t.fg_primary, row_bg)
                } else {
                    t.muted(row_bg)
                },
            ),
            Span::styled(glyph, t.fg(gcol, row_bg)),
        ]));
    }
    frame.render_widget(Paragraph::new(lines).style(t.panel()), area);
}

pub(crate) fn render_inspector_pane(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect) {
    let t = &app.theme;
    let bg = t.bg_panel;
    let focused = app.focus_pane == FocusPane::Inspector || app.show_inspector_drawer;
    let mut tabs = vec![Span::styled(
        if focused { "▎" } else { " " },
        if focused {
            t.fg(t.accent_primary, bg)
        } else {
            t.panel()
        },
    )];
    let mut tab_defs: Vec<(InspectorTab, &str)> = vec![(InspectorTab::Trace, "Trace")];
    if app.show_perf_tab {
        tab_defs.push((InspectorTab::Perf, "Perf"));
    }
    tab_defs.push((InspectorTab::Memory, "Mem"));
    tab_defs.push((InspectorTab::Evidence, "Evid"));
    tab_defs.push((InspectorTab::Runs, "Runs"));
    for (tab, label) in tab_defs {
        let active = app.inspector_tab == tab;
        tabs.push(Span::styled(
            format!("{label} "),
            if active {
                t.bold(t.fg_primary, bg)
            } else {
                t.muted(bg)
            },
        ));
    }
    let mut lines = vec![Line::from(tabs)];
    let max_text = usize::from(area.width).saturating_sub(4);
    match app.inspector_tab {
        InspectorTab::Trace => {
            let tools: Vec<_> = app
                .timeline
                .iter()
                .rev()
                .filter_map(|e| match e {
                    TimelineEntry::ToolCall {
                        tool_name,
                        duration_ms,
                        running,
                        ..
                    } => Some((tool_name, duration_ms, *running)),
                    _ => None,
                })
                .take(8)
                .collect();
            for (name, ms, running) in tools {
                let dur = ms.map_or_else(
                    || String::from(if running { "…" } else { "—" }),
                    |m| format!("{m}ms"),
                );
                let name_s = clip(name, usize::from(area.width).saturating_sub(10));
                lines.push(Line::from(vec![
                    Span::styled(
                        if running { " ◐ " } else { " ✓ " },
                        t.fg(if running { t.state_warn } else { t.state_ok }, bg),
                    ),
                    Span::styled(format!("{name_s} "), t.fg(t.fg_primary, bg)),
                    Span::styled(dur, t.muted(bg)),
                ]));
            }
            lines.push(Line::from(vec![
                Span::styled(" profile ", t.muted(bg)),
                Span::styled(app.ui_state.profile_label.clone(), t.fg(t.fg_primary, bg)),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" kv    ", t.muted(bg)),
                Span::styled(app.ui_state.kv_label.clone(), t.fg(t.fg_primary, bg)),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" cost  ", t.muted(bg)),
                Span::styled(app.ui_state.cost_label.clone(), t.fg(t.fg_primary, bg)),
            ]));
            crate::perf_pane::render_trace_models_lines(
                &app.perf_report,
                app.show_trace_models,
                t,
                area.width,
                &mut lines,
            );
            if let Some(route_ev) = app
                .evidence_items
                .iter()
                .rev()
                .find(|ev| ev.title.starts_with("profile ·"))
            {
                let mut rest = route_ev.summary.as_str();
                while !rest.is_empty() && lines.len() < usize::from(area.height) {
                    let take_chars = max_text.max(1);
                    let end = rest
                        .char_indices()
                        .nth(take_chars)
                        .map_or(rest.len(), |(idx, _)| idx);
                    lines.push(Line::from(Span::styled(
                        format!("   {}", &rest[..end]),
                        t.muted(bg),
                    )));
                    rest = &rest[end..];
                }
            }
        }
        InspectorTab::Perf => {
            lines = crate::perf_pane::render_perf_lines(&app.perf_report, t, area.width, lines);
        }
        InspectorTab::Memory => {
            if let Some(mem) = app.latent_memory() {
                let gdn = milieu_core::format_bytes_compact(mem.gdn_state_bytes);
                let hlpt = milieu_core::format_bytes_compact(mem.hlpt_shared_kv_bytes);
                let engram = milieu_core::format_bps_pct(mem.engram_hit_bps);
                let wealth = milieu_core::format_q16_factor(mem.conformal_wealth_q16);
                let (alarm_lbl, alarm_style) = if mem.ville_alarm {
                    ("ALARM", t.bold(t.state_err, bg))
                } else {
                    ("ok", t.fg(t.state_ok, bg))
                };
                lines.push(Line::from(vec![
                    Span::styled(" gdn    ", t.muted(bg)),
                    Span::styled(clip(&gdn, max_text), t.fg(t.fg_primary, bg)),
                ]));
                lines.push(Line::from(vec![
                    Span::styled(" hola   ", t.muted(bg)),
                    Span::styled(
                        clip(&format!("{} slots", mem.hola_active_slots), max_text),
                        t.fg(t.fg_primary, bg),
                    ),
                ]));
                lines.push(Line::from(vec![
                    Span::styled(" hlpt   ", t.muted(bg)),
                    Span::styled(clip(&hlpt, max_text), t.fg(t.fg_primary, bg)),
                ]));
                lines.push(Line::from(vec![
                    Span::styled(" dedup  ", t.muted(bg)),
                    Span::styled(
                        clip(&format!("{} tok", mem.loop_dedup_pruned_tokens), max_text),
                        t.fg(t.fg_primary, bg),
                    ),
                ]));
                lines.push(Line::from(vec![
                    Span::styled(" engram ", t.muted(bg)),
                    Span::styled(clip(&engram, max_text), t.fg(t.fg_primary, bg)),
                ]));
                lines.push(Line::from(vec![
                    Span::styled(" wealth ", t.muted(bg)),
                    Span::styled(clip(&wealth, max_text), t.fg(t.fg_primary, bg)),
                ]));
                lines.push(Line::from(vec![
                    Span::styled(" ville  ", t.muted(bg)),
                    Span::styled(alarm_lbl, alarm_style),
                ]));
            } else {
                lines.push(Line::from(Span::styled(
                    "  no latent memory telemetry",
                    t.muted(bg),
                )));
            }
        }
        InspectorTab::Evidence => {
            if app.evidence_items.is_empty() {
                lines.push(Line::from(Span::styled(
                    "  no evidence published",
                    t.muted(bg),
                )));
                lines.push(Line::from(vec![
                    Span::styled("  lat  ", t.muted(bg)),
                    Span::styled(app.ui_state.latency_label.clone(), t.fg(t.fg_primary, bg)),
                ]));
            } else {
                for ev in app.evidence_items.iter().rev().take(6) {
                    let (glyph, gcol) = match ev.admission.as_str() {
                        "checked" => ("✓", t.state_ok),
                        "assumed" | "trusted_from_cache" => ("◐", t.state_warn),
                        _ => ("·", t.fg_muted),
                    };
                    lines.push(Line::from(vec![
                        Span::styled(format!(" {glyph} "), t.fg(gcol, bg)),
                        Span::styled(clip(&ev.title, max_text), t.fg(t.fg_primary, bg)),
                    ]));
                    let meta = match &ev.exit_label {
                        Some(ex) => format!("   {} · {ex}", ev.admission),
                        None => format!("   {}", ev.admission),
                    };
                    lines.push(Line::from(Span::styled(
                        clip(&meta, max_text + 3),
                        t.muted(bg),
                    )));
                    let detail = if ev.title.starts_with("visual · ") {
                        if let Ok(doc) = graph_ir::decode_document(&ev.summary) {
                            format!("{} ({})", doc.title, doc.spec.primary_count())
                        } else {
                            ev.summary.clone()
                        }
                    } else if !ev.summary.is_empty() {
                        ev.summary.clone()
                    } else if let Some(art) = &ev.artifact_ref {
                        art.clone()
                    } else {
                        String::new()
                    };
                    if !detail.is_empty() {
                        lines.push(Line::from(Span::styled(
                            format!("   {}", clip(&detail, max_text)),
                            t.muted(bg),
                        )));
                    }
                }
            }
        }
        InspectorTab::Runs => {
            if let Some(wf) = &app.runs_view.active_workflow {
                let wf_txt = if wf.label.is_empty() {
                    format!(
                        " {} ({}/{})",
                        wf.workflow, wf.completed_steps, wf.total_steps
                    )
                } else {
                    format!(
                        " {} · {} ({}/{})",
                        wf.workflow, wf.label, wf.completed_steps, wf.total_steps
                    )
                };
                lines.push(Line::from(Span::styled(
                    clip(&wf_txt, max_text + 3),
                    t.fg(t.state_ok, bg),
                )));
            }
            for item in &app.runs_view.work_items {
                lines.push(Line::from(vec![
                    Span::styled(" · ", t.muted(bg)),
                    Span::styled(clip(&item.name, 16), t.fg(t.fg_primary, bg)),
                    Span::styled(format!(" {}", item.turn_status), t.muted(bg)),
                ]));
            }
        }
    }
    frame.render_widget(Paragraph::new(lines).style(t.panel()), area);
}

pub(crate) fn render_palette_overlay(frame: &mut Frame<'_>, app: &MilieuApp, area: Rect) {
    let t = &app.theme;
    let h = 6u16.min(area.height);
    let rect = Rect::new(area.x, area.y, area.width, h);
    frame.render_widget(Clear, rect);
    let lines = vec![
        Line::from(vec![
            Span::styled(" ▎ ", t.fg(t.accent_primary, t.bg_elevated)),
            Span::styled(format!("Command › {}", app.palette_query), t.elevated()),
        ]),
        Line::from(Span::styled(
            "   theme   toggle obsidian / paper",
            t.muted(t.bg_elevated),
        )),
        Line::from(Span::styled(
            "   runs    open read-only runs & sessions",
            t.muted(t.bg_elevated),
        )),
        Line::from(Span::styled(
            "   abort   abort active turn (^X)",
            t.muted(t.bg_elevated),
        )),
        Line::from(Span::styled(
            "   esc     close palette",
            t.muted(t.bg_elevated),
        )),
    ];
    frame.render_widget(Paragraph::new(lines).style(t.elevated()), rect);
}

pub(crate) fn clip(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}
