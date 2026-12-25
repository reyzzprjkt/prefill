use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::engine::state::UserCommand;
use crate::tui::app::{AppState, FeedItem, UiAction};
use crate::tui::commands::{execute_slash_command, matching_commands};

const SCROLL_STEP: u16 = 6;

impl AppState {
    /// Processes a terminal key event and returns the resulting `UiAction`.
    pub fn handle_key(&mut self, key: KeyEvent) -> UiAction {
        if self.modal.is_some() {
            return self.handle_modal_key(key);
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);

        if key.code == KeyCode::PageUp || (ctrl && key.code == KeyCode::Char('u')) {
            self.scroll_lines(true, SCROLL_STEP);
            return UiAction::None;
        }
        if key.code == KeyCode::PageDown || (ctrl && key.code == KeyCode::Char('d')) {
            self.scroll_lines(false, SCROLL_STEP);
            return UiAction::None;
        }
        if ctrl && key.code == KeyCode::Char('g') {
            self.scroll_offset = 0;
            self.auto_scroll = true;
            return UiAction::None;
        }
        if ctrl && key.code == KeyCode::Char('t') {
            self.toggle_thinking();
            return UiAction::None;
        }
        if ctrl && key.code == KeyCode::Char('p') {
            self.open_command_palette();
            return UiAction::None;
        }
        if key.code == KeyCode::BackTab {
            return self.cycle_reasoning();
        }
        if self.pending_approval.is_some() {
            return self.handle_approval_key(key, ctrl, alt);
        }
        if ctrl && key.code == KeyCode::Char('c') {
            return if self.is_busy() {
                self.last_run_cancelled = true;
                UiAction::Send(UserCommand::Cancel)
            } else {
                UiAction::Quit
            };
        }
        if (alt || ctrl) && key.code == KeyCode::Char('s') {
            return self.submit_as_steer();
        }
        if alt && key.code == KeyCode::Up && self.input.is_empty() {
            if let Some(last) = self.queue.pop_back() {
                self.set_input(last);
                self.set_toast("Popped queued prompt to edit");
            }
            return UiAction::None;
        }

        if let Some(action) = self.handle_command_popup_key(key.code) {
            return action;
        }

        self.handle_composer_key(key.code, ctrl, alt, shift)
    }

    fn handle_command_popup_key(&mut self, code: KeyCode) -> Option<UiAction> {
        let matches = matching_commands(&self.input);
        if matches.is_empty() {
            return None;
        }
        match code {
            KeyCode::Up => {
                self.cmd_selected = self.cmd_selected.saturating_sub(1);
                Some(UiAction::None)
            }
            KeyCode::Down => {
                self.cmd_selected = (self.cmd_selected + 1).min(matches.len() - 1);
                Some(UiAction::None)
            }
            KeyCode::Tab => {
                let chosen = matches[self.cmd_selected.min(matches.len() - 1)];
                let mut filled = chosen.name.to_string();
                if chosen.takes_args {
                    filled.push(' ');
                }
                self.set_input(filled);
                Some(UiAction::None)
            }
            KeyCode::Esc => {
                self.clear_input();
                Some(UiAction::None)
            }
            _ => None,
        }
    }

    fn handle_composer_key(
        &mut self,
        code: KeyCode,
        ctrl: bool,
        alt: bool,
        shift: bool,
    ) -> UiAction {
        match code {
            KeyCode::Esc if self.is_busy() => {
                self.last_run_cancelled = true;
                UiAction::Send(UserCommand::Cancel)
            }
            KeyCode::Up if !self.input.contains('\n') => {
                self.cycle_history(true);
                UiAction::None
            }
            KeyCode::Down if !self.input.contains('\n') => {
                self.cycle_history(false);
                UiAction::None
            }
            KeyCode::Left => {
                self.cursor = prev_char_boundary(&self.input, self.cursor);
                UiAction::None
            }
            KeyCode::Right => {
                self.cursor = next_char_boundary(&self.input, self.cursor);
                UiAction::None
            }
            KeyCode::Home => {
                self.cursor = 0;
                UiAction::None
            }
            KeyCode::End => {
                self.cursor = self.input.len();
                UiAction::None
            }
            KeyCode::Char('a') if ctrl => {
                self.cursor = 0;
                UiAction::None
            }
            KeyCode::Char('e') if ctrl => {
                self.cursor = self.input.len();
                UiAction::None
            }
            KeyCode::Char('w') if ctrl => {
                self.delete_prev_word();
                UiAction::None
            }
            KeyCode::Char('k') if ctrl => {
                self.input.truncate(self.cursor);
                UiAction::None
            }
            KeyCode::Enter if alt || shift => {
                self.insert_char('\n');
                UiAction::None
            }
            KeyCode::Enter => self.submit_input(),
            KeyCode::Backspace => {
                self.delete_char_before();
                UiAction::None
            }
            KeyCode::Delete => {
                self.delete_char_at();
                UiAction::None
            }
            KeyCode::Char(ch) if !ctrl && !alt => {
                self.insert_char(ch);
                UiAction::None
            }
            _ => UiAction::None,
        }
    }

    fn handle_approval_key(&mut self, key: KeyEvent, ctrl: bool, alt: bool) -> UiAction {
        if key.code == KeyCode::Esc || (ctrl && key.code == KeyCode::Char('c')) {
            self.pending_approval = None;
            self.last_run_cancelled = true;
            return UiAction::Send(UserCommand::Cancel);
        }
        match key.code {
            KeyCode::Char('y' | 'Y') if !ctrl && !alt => {
                self.pending_approval.take().map_or(UiAction::None, |a| {
                    UiAction::Send(UserCommand::Approve { tool_use_id: a.id })
                })
            }
            KeyCode::Char('n' | 'N') if !ctrl && !alt => {
                let reason = Some("denied in TUI".to_string());
                self.pending_approval.take().map_or(UiAction::None, |a| {
                    UiAction::Send(UserCommand::Deny {
                        tool_use_id: a.id,
                        reason,
                    })
                })
            }
            _ => UiAction::None,
        }
    }

    fn submit_as_steer(&mut self) -> UiAction {
        let text = self.input.trim().to_string();
        if text.is_empty() {
            return UiAction::None;
        }
        self.clear_input();
        self.dispatch_steer(text)
    }

    fn submit_input(&mut self) -> UiAction {
        let matches = matching_commands(&self.input);
        let raw = if !matches.is_empty() && !matches.iter().any(|c| c.name == self.input.trim()) {
            let chosen = matches[self.cmd_selected.min(matches.len() - 1)];
            if chosen.takes_args {
                self.set_input(format!("{} ", chosen.name));
                return UiAction::None;
            }
            chosen.name.to_string()
        } else {
            self.input.trim().to_string()
        };

        if raw.is_empty() {
            return UiAction::None;
        }
        self.clear_input();

        if raw.starts_with('/') {
            return execute_slash_command(self, &raw);
        }

        if self.is_busy() {
            self.queue.push_back(raw);
            let n = self.queue.len();
            self.set_toast(format!("Queued #{n} · Alt+↑ edit · Alt+S steer"));
            return UiAction::None;
        }

        self.record_history(&raw);
        self.feed.push(FeedItem::User(raw.clone()));
        self.scroll_offset = 0;
        self.auto_scroll = true;
        self.run_started_at = Some(Instant::now());
        self.last_run_cancelled = false;
        UiAction::Send(UserCommand::Prompt(raw))
    }

    fn set_input(&mut self, text: String) {
        self.cursor = text.len();
        self.input = text;
        self.history_idx = None;
        self.cmd_selected = 0;
    }

    fn clear_input(&mut self) {
        self.input.clear();
        self.cursor = 0;
        self.history_idx = None;
        self.cmd_selected = 0;
    }

    fn insert_char(&mut self, ch: char) {
        self.input.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
        self.history_idx = None;
        self.cmd_selected = 0;
    }

    fn delete_char_before(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let prev = prev_char_boundary(&self.input, self.cursor);
        self.input.drain(prev..self.cursor);
        self.cursor = prev;
        self.history_idx = None;
        self.cmd_selected = 0;
    }

    fn delete_char_at(&mut self) {
        if self.cursor >= self.input.len() {
            return;
        }
        let next = next_char_boundary(&self.input, self.cursor);
        self.input.drain(self.cursor..next);
        self.history_idx = None;
    }

    fn delete_prev_word(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let mut idx = self.cursor;
        while idx > 0 {
            let prev = prev_char_boundary(&self.input, idx);
            if !self.input[prev..idx].chars().all(char::is_whitespace) {
                break;
            }
            idx = prev;
        }
        while idx > 0 {
            let prev = prev_char_boundary(&self.input, idx);
            if self.input[prev..idx].chars().all(char::is_whitespace) {
                break;
            }
            idx = prev;
        }
        self.input.drain(idx..self.cursor);
        self.cursor = idx;
    }

    fn cycle_history(&mut self, up: bool) {
        if up {
            if self.history.is_empty() {
                return;
            }
            let next = self
                .history_idx
                .map_or(self.history.len() - 1, |i| i.saturating_sub(1));
            self.history_idx = Some(next);
            self.input = self.history[next].clone();
            self.cursor = self.input.len();
        } else if let Some(idx) = self.history_idx {
            if idx + 1 < self.history.len() {
                self.history_idx = Some(idx + 1);
                self.input = self.history[idx + 1].clone();
                self.cursor = self.input.len();
            } else {
                self.clear_input();
            }
        }
    }
}

fn prev_char_boundary(s: &str, idx: usize) -> usize {
    s[..idx.min(s.len())]
        .char_indices()
        .next_back()
        .map_or(0, |(i, _)| i)
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    let clamped = idx.min(s.len());
    s[clamped..]
        .chars()
        .next()
        .map_or(s.len(), |ch| clamped + ch.len_utf8())
}
