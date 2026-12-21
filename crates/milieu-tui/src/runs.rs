//! Read-only Runs & Work Items overlay view mapped from `WorkflowProgress` and daemon sessions.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};

use crate::theme::TuiTheme;

/// Per-step workflow status projected into the Runs overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowStepView {
    pub name: String,
    pub status: String,
}

/// Active workflow progress snapshot rendered in `ActiveView::Runs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRunView {
    pub turn_id: u64,
    pub workflow: String,
    pub label: String,
    pub completed_steps: u32,
    pub total_steps: u32,
    pub steps: Vec<WorkflowStepView>,
}

/// Read-only daemon work-item entry rendered in `Sessions` and `ActiveView::Runs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkItemView {
    pub work_item_id: String,
    pub name: String,
    pub model_id: String,
    pub active: bool,
    pub turn_status: String,
}

/// Read-only state for the Runs/Work Items view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunsViewState {
    pub active_workflow: Option<WorkflowRunView>,
    pub work_items: Vec<WorkItemView>,
    pub read_only_notice: Option<String>,
    pub(crate) selected_work_item: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunsKeyOutcome {
    Stay,
    Close,
    SwitchWorkItem(String),
}

impl RunsViewState {
    #[must_use]
    pub fn selected_work_item(&self) -> usize {
        self.selected_work_item
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        matches!(self.handle_key_outcome(key), RunsKeyOutcome::Close)
    }

    pub(crate) fn handle_key_outcome(&mut self, key: KeyEvent) -> RunsKeyOutcome {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | 'Q') | KeyCode::F(2) => RunsKeyOutcome::Close,
            KeyCode::Up | KeyCode::Char('k' | 'K') => {
                self.selected_work_item = self.selected_work_item.saturating_sub(1);
                RunsKeyOutcome::Stay
            }
            KeyCode::Down | KeyCode::Char('j' | 'J') => {
                let max_idx = self.work_items.len().saturating_sub(1);
                self.selected_work_item = self.selected_work_item.saturating_add(1).min(max_idx);
                RunsKeyOutcome::Stay
            }
            KeyCode::Enter => {
                if let Some(item) = self.work_items.get(self.selected_work_item) {
                    self.read_only_notice = None;
                    RunsKeyOutcome::SwitchWorkItem(item.work_item_id.clone())
                } else {
                    RunsKeyOutcome::Stay
                }
            }
            KeyCode::Char('n' | 'd' | 'e' | 'm' | 'c' | 'N' | 'D' | 'E' | 'M' | 'C') => {
                self.read_only_notice = Some(String::from(
                    "Read-only Runs view: task/work-item mutations are owned by HexCore",
                ));
                RunsKeyOutcome::Stay
            }
            _ => RunsKeyOutcome::Stay,
        }
    }
}

/// Renders the flat hairline read-only Runs & Work Items overlay.
pub fn render_runs_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    runs: &RunsViewState,
    theme: &TuiTheme,
) {
    if area.height < 3 || area.width < 16 {
        return;
    }
    frame.render_widget(Clear, area);
    let bg = theme.bg_canvas;
    frame.render_widget(Paragraph::new("").style(theme.canvas()), area);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(area);

    let hdr = Line::from(vec![
        Span::styled(" ▎ ", theme.fg(theme.accent_primary, theme.bg_panel)),
        Span::styled(
            "Runs & Work Items",
            theme.bold(theme.fg_primary, theme.bg_panel),
        ),
        Span::styled(" · read-only", theme.muted(theme.bg_panel)),
    ]);
    frame.render_widget(Paragraph::new(hdr).style(theme.panel()), chunks[0]);

    let mut lines = Vec::new();
    if let Some(wf) = &runs.active_workflow {
        let mut wf_spans = vec![
            Span::styled(" Workflow  ", theme.muted(bg)),
            Span::styled(wf.workflow.clone(), theme.bold(theme.fg_primary, bg)),
        ];
        if !wf.label.is_empty() {
            wf_spans.push(Span::styled(format!(" · {}", wf.label), theme.muted(bg)));
        }
        wf_spans.push(Span::styled(
            format!(
                " ({}/{}) · turn {}",
                wf.completed_steps, wf.total_steps, wf.turn_id
            ),
            theme.fg(theme.state_ok, bg),
        ));
        lines.push(Line::from(wf_spans));
        for step in &wf.steps {
            let (glyph, color) = match step.status.as_str() {
                "done" => ("✓", theme.state_ok),
                "active" => ("◐", theme.accent_primary),
                _ => ("·", theme.fg_muted),
            };
            lines.push(Line::from(vec![
                Span::styled(format!("   {glyph} "), theme.fg(color, bg)),
                Span::styled(step.name.clone(), theme.fg(theme.fg_primary, bg)),
            ]));
        }
    } else {
        lines.push(Line::from(Span::styled(
            " Workflow  none active",
            theme.muted(bg),
        )));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(" Sessions", theme.muted(bg))));
    if runs.work_items.is_empty() {
        lines.push(Line::from(Span::styled(
            "   (no work items reported)",
            theme.muted(bg),
        )));
    } else {
        for (idx, item) in runs.work_items.iter().enumerate() {
            let selected = idx == runs.selected_work_item;
            let row_bg = if selected { theme.bg_elevated } else { bg };
            let rail = if selected || item.active { "▎" } else { " " };
            let status_color = match item.turn_status.as_str() {
                "parked" => theme.state_warn,
                "live" | "active" => theme.state_ok,
                _ => theme.fg_muted,
            };
            lines.push(Line::from(vec![
                Span::styled(format!(" {rail} "), theme.fg(theme.accent_primary, row_bg)),
                Span::styled(item.name.clone(), theme.fg(theme.fg_primary, row_bg)),
                Span::styled(
                    format!(" · {} · {}", item.work_item_id, item.turn_status),
                    theme.fg(status_color, row_bg),
                ),
            ]));
        }
    }

    frame.render_widget(
        Paragraph::new(lines)
            .style(theme.canvas())
            .wrap(Wrap { trim: false }),
        chunks[1],
    );

    let footer = if let Some(notice) = &runs.read_only_notice {
        Line::from(Span::styled(
            format!(" {notice}"),
            theme.bold(theme.state_warn, theme.bg_panel),
        ))
    } else {
        Line::from(Span::styled(
            " j/k select · ⏎ switch · esc/q/f2 close · read-only",
            theme.muted(theme.bg_panel),
        ))
    };
    frame.render_widget(Paragraph::new(footer).style(theme.panel()), chunks[2]);
}
