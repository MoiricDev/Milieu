//! Read-only Runs & Work Items overlay view mapped from `WorkflowProgress` and daemon sessions.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};

use crate::upstream::theme::Theme;

/// Active workflow progress snapshot rendered in `ActiveView::Runs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRunView {
    pub turn_id: u64,
    pub workflow: String,
    pub label: String,
    pub completed_steps: u32,
    pub total_steps: u32,
}

/// Read-only daemon work-item entry rendered in `ActiveView::Runs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkItemView {
    pub work_item_id: String,
    pub name: String,
    pub model_id: String,
    pub active: bool,
    pub turn_status: String,
}

/// Read-only state for the Runs/Work Items overlay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunsViewState {
    pub active_workflow: Option<WorkflowRunView>,
    pub work_items: Vec<WorkItemView>,
    pub read_only_notice: Option<String>,
}

impl RunsViewState {
    /// Handles keys inside `ActiveView::Runs`. Returns `true` when the view should close.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | 'Q') | KeyCode::F(2) => true,
            KeyCode::Char('n' | 'd' | 'e' | 'm' | 'c' | 'N' | 'D' | 'E' | 'M' | 'C') => {
                self.read_only_notice = Some(String::from(
                    "Read-only Runs view: task/work-item mutations are owned by HexCore",
                ));
                false
            }
            _ => false,
        }
    }
}

/// Renders the read-only Runs & Work Items overlay.
pub fn render_runs_overlay(frame: &mut Frame<'_>, area: Rect, runs: &RunsViewState, theme: &Theme) {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage(8),
            Constraint::Percentage(84),
            Constraint::Percentage(8),
        ])
        .split(area);
    let box_area = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(5),
            Constraint::Percentage(90),
            Constraint::Percentage(5),
        ])
        .split(vert[1])[1];

    frame.render_widget(Clear, box_area);
    let block = Block::default()
        .title(" Runs & Work Items (Read-Only) ")
        .borders(Borders::ALL)
        .border_style(theme.fg(theme.border_accent));
    let inner = block.inner(box_area);
    frame.render_widget(block, box_area);

    let mut lines = Vec::new();
    if let Some(wf) = &runs.active_workflow {
        lines.push(Line::from(vec![
            Span::styled("Workflow: ", theme.bold_fg(theme.accent)),
            Span::styled(wf.workflow.clone(), theme.fg(theme.text)),
            Span::styled(
                format!(" ({}/{}) ", wf.completed_steps, wf.total_steps),
                theme.bold_fg(theme.success),
            ),
            Span::styled(format!("turn {}", wf.turn_id), theme.fg(theme.muted)),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Step: ", theme.bold_fg(theme.muted)),
            Span::styled(wf.label.clone(), theme.fg(theme.text)),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            "Workflow: none active",
            theme.fg(theme.muted),
        )));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Work Items:",
        theme.bold_fg(theme.accent),
    )));
    if runs.work_items.is_empty() {
        lines.push(Line::from(Span::styled(
            "  (no work items reported)",
            theme.fg(theme.muted),
        )));
    } else {
        for item in &runs.work_items {
            let marker = if item.active { "* " } else { "  " };
            lines.push(Line::from(vec![
                Span::styled(marker, theme.bold_fg(theme.accent)),
                Span::styled(item.name.clone(), theme.bold_fg(theme.text)),
                Span::styled(
                    format!(
                        " [id={} model={} status={}]",
                        item.work_item_id, item.model_id, item.turn_status
                    ),
                    theme.fg(theme.muted),
                ),
            ]));
        }
    }

    lines.push(Line::from(""));
    if let Some(notice) = &runs.read_only_notice {
        lines.push(Line::from(Span::styled(
            notice.clone(),
            theme.bold_fg(theme.warning),
        )));
    } else {
        lines.push(Line::from(Span::styled(
            "Read-only view (Esc/q/F2 to close)",
            theme.fg(theme.dim),
        )));
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}
