//! Grapheme-cluster and display-width accurate terminal composer editor with history,
//! multiline support, word navigation, bracketed paste, and mouse cursor placement.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Default)]
pub struct ComposerState {
    text: String,
    cursor: usize,
    history: Vec<String>,
    history_index: Option<usize>,
    draft_before_history: String,
    desired_col: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualLineSegment {
    pub text: String,
    pub start_byte: usize,
    pub end_byte: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposerVisualLayout {
    pub lines: Vec<VisualLineSegment>,
    pub cursor_row: usize,
    pub cursor_col: usize,
}

impl ComposerState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn cursor_byte(&self) -> usize {
        self.cursor
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.history_index = None;
        self.draft_before_history.clear();
        self.desired_col = None;
    }

    pub fn set_text(&mut self, value: impl Into<String>) {
        self.text = normalize_newlines(&value.into());
        self.cursor = self.text.len();
        self.desired_col = None;
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    pub fn commit_history(&mut self) -> String {
        let out = self.text.clone();
        let trimmed = out.trim();
        if !trimmed.is_empty() && self.history.last().map(|s| s.as_str()) != Some(trimmed) {
            self.history.push(out.clone());
        }
        self.clear();
        out
    }

    pub fn insert_char(&mut self, c: char) {
        if c == '\r' {
            self.insert_str("\n");
            return;
        }
        let mut buf = [0u8; 4];
        let s = c.encode_utf8(&mut buf);
        self.insert_str(s);
    }

    pub fn insert_str(&mut self, raw: &str) {
        let normalized = normalize_newlines(raw);
        if normalized.is_empty() {
            return;
        }
        self.ensure_valid_cursor();
        self.text.insert_str(self.cursor, &normalized);
        self.cursor += normalized.len();
        self.desired_col = None;
    }

    pub fn backspace(&mut self) {
        self.ensure_valid_cursor();
        if self.cursor == 0 {
            return;
        }
        let prev = self.prev_grapheme_boundary(self.cursor);
        self.text.drain(prev..self.cursor);
        self.cursor = prev;
        self.desired_col = None;
    }

    pub fn delete_forward(&mut self) {
        self.ensure_valid_cursor();
        if self.cursor >= self.text.len() {
            return;
        }
        let next = self.next_grapheme_boundary(self.cursor);
        self.text.drain(self.cursor..next);
        self.desired_col = None;
    }

    pub fn move_left(&mut self) {
        self.ensure_valid_cursor();
        if self.cursor > 0 {
            self.cursor = self.prev_grapheme_boundary(self.cursor);
        }
        self.desired_col = None;
    }

    pub fn move_right(&mut self) {
        self.ensure_valid_cursor();
        if self.cursor < self.text.len() {
            self.cursor = self.next_grapheme_boundary(self.cursor);
        }
        self.desired_col = None;
    }

    pub fn move_home(&mut self) {
        self.ensure_valid_cursor();
        self.cursor = self.line_start(self.cursor);
        self.desired_col = None;
    }

    pub fn move_end(&mut self) {
        self.ensure_valid_cursor();
        self.cursor = self.line_end(self.cursor);
        self.desired_col = None;
    }

    pub fn move_word_left(&mut self) {
        self.ensure_valid_cursor();
        if self.cursor == 0 {
            return;
        }
        let mut idx = self.cursor;
        // Skip whitespace/punctuation backwards, then skip word graphemes backwards.
        while idx > 0 {
            let prev = self.prev_grapheme_boundary(idx);
            let g = &self.text[prev..idx];
            if is_word_grapheme(g) {
                break;
            }
            idx = prev;
        }
        while idx > 0 {
            let prev = self.prev_grapheme_boundary(idx);
            let g = &self.text[prev..idx];
            if !is_word_grapheme(g) {
                break;
            }
            idx = prev;
        }
        self.cursor = idx;
        self.desired_col = None;
    }

    pub fn move_word_right(&mut self) {
        self.ensure_valid_cursor();
        let len = self.text.len();
        if self.cursor >= len {
            return;
        }
        let mut idx = self.cursor;
        while idx < len {
            let next = self.next_grapheme_boundary(idx);
            let g = &self.text[idx..next];
            if is_word_grapheme(g) {
                break;
            }
            idx = next;
        }
        while idx < len {
            let next = self.next_grapheme_boundary(idx);
            let g = &self.text[idx..next];
            if !is_word_grapheme(g) {
                break;
            }
            idx = next;
        }
        self.cursor = idx;
        self.desired_col = None;
    }

    pub fn delete_word_left(&mut self) {
        self.ensure_valid_cursor();
        let end = self.cursor;
        self.move_word_left();
        let start = self.cursor;
        if start < end {
            self.text.drain(start..end);
        }
        self.desired_col = None;
    }

    pub fn delete_word_right(&mut self) {
        self.ensure_valid_cursor();
        let start = self.cursor;
        self.move_word_right();
        let end = self.cursor;
        if start < end {
            self.text.drain(start..end);
            self.cursor = start;
        }
        self.desired_col = None;
    }

    pub fn kill_to_end_of_line(&mut self) {
        self.ensure_valid_cursor();
        let end = self.line_end(self.cursor);
        if end > self.cursor {
            self.text.drain(self.cursor..end);
        } else if self.cursor < self.text.len() && self.text.as_bytes()[self.cursor] == b'\n' {
            self.text.remove(self.cursor);
        }
        self.desired_col = None;
    }

    pub fn kill_to_start_of_line(&mut self) {
        self.ensure_valid_cursor();
        let start = self.line_start(self.cursor);
        if start < self.cursor {
            self.text.drain(start..self.cursor);
            self.cursor = start;
        }
        self.desired_col = None;
    }

    /// Moves cursor up one logical line; if already on the first line, navigates input history older.
    pub fn move_up_or_history(&mut self) {
        self.ensure_valid_cursor();
        let cur_start = self.line_start(self.cursor);
        if cur_start > 0 {
            let col = self
                .desired_col
                .unwrap_or_else(|| self.text[cur_start..self.cursor].width());
            self.desired_col = Some(col);
            let prev_end = cur_start - 1;
            let prev_start = self.line_start(prev_end);
            self.cursor = self.byte_at_display_col(prev_start, prev_end, col);
            return;
        }
        self.history_prev();
    }

    /// Moves cursor down one logical line; if already on the last line, navigates input history newer.
    pub fn move_down_or_history(&mut self) {
        self.ensure_valid_cursor();
        let cur_start = self.line_start(self.cursor);
        let cur_end = self.line_end(self.cursor);
        if cur_end < self.text.len() {
            let col = self
                .desired_col
                .unwrap_or_else(|| self.text[cur_start..self.cursor].width());
            self.desired_col = Some(col);
            let next_start = cur_end + 1;
            let next_end = self.line_end(next_start);
            self.cursor = self.byte_at_display_col(next_start, next_end, col);
            return;
        }
        self.history_next();
    }

    pub fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next_idx = match self.history_index {
            None => {
                self.draft_before_history = self.text.clone();
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_index = Some(next_idx);
        self.text = self.history[next_idx].clone();
        self.cursor = self.text.len();
        self.desired_col = None;
    }

    pub fn history_next(&mut self) {
        let Some(idx) = self.history_index else {
            return;
        };
        if idx + 1 < self.history.len() {
            let next = idx + 1;
            self.history_index = Some(next);
            self.text = self.history[next].clone();
            self.cursor = self.text.len();
        } else {
            self.history_index = None;
            self.text = std::mem::take(&mut self.draft_before_history);
            self.cursor = self.text.len();
        }
        self.desired_col = None;
    }

    pub fn visual_layout(&self, text_width: usize) -> ComposerVisualLayout {
        let width = text_width.max(4);
        let mut lines = Vec::new();
        let bytes = self.text.as_bytes();
        let mut line_start = 0usize;

        loop {
            let line_end = bytes[line_start..]
                .iter()
                .position(|&b| b == b'\n')
                .map(|rel| line_start + rel)
                .unwrap_or(self.text.len());
            let slice = &self.text[line_start..line_end];

            if slice.is_empty() {
                lines.push(VisualLineSegment {
                    text: String::new(),
                    start_byte: line_start,
                    end_byte: line_start,
                });
            } else {
                let mut seg_start = line_start;
                let mut seg_w = 0usize;
                for (rel_off, g) in slice.grapheme_indices(true) {
                    let abs_off = line_start + rel_off;
                    let gw = g.width().max(1);
                    if seg_w + gw > width && abs_off > seg_start {
                        lines.push(VisualLineSegment {
                            text: self.text[seg_start..abs_off].to_string(),
                            start_byte: seg_start,
                            end_byte: abs_off,
                        });
                        seg_start = abs_off;
                        seg_w = 0;
                    }
                    seg_w += gw;
                }
                lines.push(VisualLineSegment {
                    text: self.text[seg_start..line_end].to_string(),
                    start_byte: seg_start,
                    end_byte: line_end,
                });
            }

            if line_end >= self.text.len() {
                break;
            }
            line_start = line_end + 1;
        }

        let cursor = self.cursor.min(self.text.len());
        let mut cursor_row = lines.len().saturating_sub(1);
        let mut cursor_col = 0usize;

        for (r, seg) in lines.iter().enumerate() {
            if cursor >= seg.start_byte && cursor <= seg.end_byte {
                // If cursor sits right at a soft-wrap boundary between segments of the same logical line,
                // prefer placing it at the start of the next wrapped segment unless it's at line end.
                let next_same_line = lines
                    .get(r + 1)
                    .is_some_and(|next| next.start_byte == seg.end_byte && cursor == seg.end_byte);
                if next_same_line {
                    continue;
                }
                cursor_row = r;
                cursor_col = self.text[seg.start_byte..cursor].width();
                break;
            }
        }

        ComposerVisualLayout {
            lines,
            cursor_row,
            cursor_col,
        }
    }

    pub fn click_at(
        &mut self,
        text_width: usize,
        visible_row_offset: usize,
        row: usize,
        col: usize,
    ) {
        let layout = self.visual_layout(text_width);
        let target_row = (visible_row_offset + row).min(layout.lines.len().saturating_sub(1));
        if let Some(seg) = layout.lines.get(target_row) {
            self.cursor = self.byte_at_display_col(seg.start_byte, seg.end_byte, col);
            self.desired_col = None;
        }
    }

    fn ensure_valid_cursor(&mut self) {
        if self.cursor > self.text.len() {
            self.cursor = self.text.len();
        }
        while self.cursor > 0 && !self.text.is_char_boundary(self.cursor) {
            self.cursor -= 1;
        }
    }

    fn prev_grapheme_boundary(&self, idx: usize) -> usize {
        self.text[..idx]
            .grapheme_indices(true)
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    fn next_grapheme_boundary(&self, idx: usize) -> usize {
        self.text[idx..]
            .grapheme_indices(true)
            .nth(1)
            .map(|(rel, _)| idx + rel)
            .unwrap_or(self.text.len())
    }

    fn line_start(&self, idx: usize) -> usize {
        self.text[..idx].rfind('\n').map(|p| p + 1).unwrap_or(0)
    }

    fn line_end(&self, idx: usize) -> usize {
        self.text[idx..]
            .find('\n')
            .map(|rel| idx + rel)
            .unwrap_or(self.text.len())
    }

    fn byte_at_display_col(&self, start: usize, end: usize, target_col: usize) -> usize {
        let mut acc_w = 0usize;
        for (rel, g) in self.text[start..end].grapheme_indices(true) {
            let gw = g.width();
            if acc_w + gw > target_col {
                // Snap to nearest boundary.
                if target_col.saturating_sub(acc_w) > (acc_w + gw).saturating_sub(target_col) {
                    return start + rel + g.len();
                }
                return start + rel;
            }
            acc_w += gw;
        }
        end
    }
}

fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn is_word_grapheme(g: &str) -> bool {
    g.chars().any(|c| c.is_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_left_right_mid_insertion_and_unicode_width() {
        let mut ed = ComposerState::new();
        ed.insert_str("hi 🚀 world");
        assert_eq!(ed.text(), "hi 🚀 world");
        // Move left 6 graphemes (" world") to sit right after 🚀
        for _ in 0..6 {
            ed.move_left();
        }
        ed.insert_char('!');
        assert_eq!(ed.text(), "hi 🚀! world");
        // Display column before " world" = "hi "(3) + "🚀"(2) + "!"(1) = 6
        let layout = ed.visual_layout(40);
        assert_eq!(layout.cursor_row, 0);
        assert_eq!(layout.cursor_col, 6);

        ed.move_home();
        assert_eq!(ed.visual_layout(40).cursor_col, 0);
        ed.delete_forward();
        assert_eq!(ed.text(), "i 🚀! world");
        ed.move_end();
        ed.move_word_left();
        ed.delete_word_right();
        assert_eq!(ed.text(), "i 🚀! ");
    }

    #[test]
    fn handles_multiline_history_and_mouse_click() {
        let mut ed = ComposerState::new();
        ed.insert_str("first prompt");
        ed.commit_history();
        ed.insert_str("line one\nline two");
        let layout = ed.visual_layout(40);
        assert_eq!(layout.lines.len(), 2);
        assert_eq!(layout.cursor_row, 1);
        assert_eq!(layout.cursor_col, 8);

        ed.move_up_or_history();
        assert_eq!(ed.visual_layout(40).cursor_row, 0);
        assert_eq!(ed.visual_layout(40).cursor_col, 8);

        // On first line, moving up navigates history.
        ed.move_up_or_history();
        assert_eq!(ed.text(), "first prompt");

        // Moving down returns to draft.
        ed.move_down_or_history();
        assert_eq!(ed.text(), "line one\nline two");

        // Clicking at row 0, col 4 places cursor after "line".
        ed.click_at(40, 0, 0, 4);
        assert_eq!(ed.cursor_byte(), 4);
    }
}
