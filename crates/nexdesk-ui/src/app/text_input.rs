//! Single-line text input entity used by every form field.

use super::*;

// ============================================================================
// Password input actions
// ============================================================================

gpui::actions!(
    nexdesk_text_input,
    [
        InputBackspace,
        InputDelete,
        InputLeft,
        InputRight,
        InputSelectLeft,
        InputSelectRight,
        InputSelectAll,
        InputHome,
        InputEnd,
        InputPaste,
        InputCopy,
        InputCut,
        InputSelectHome,
        InputSelectEnd,
        InputWordLeft,
        InputWordRight,
        InputSelectWordLeft,
        InputSelectWordRight,
        InputDeleteWordBack,
        InputDeleteWordForward,
        InputSubmit,
    ]
);

fn char_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

/// Start of the word before `offset`: skip spaces, then one run of the same kind of character.
fn word_back(s: &str, offset: usize) -> usize {
    let mut pos = offset.min(s.len());
    let mut chars = s[..pos].char_indices().rev().peekable();
    while let Some(&(i, c)) = chars.peek() {
        if char_class(c) == 0 {
            pos = i;
            chars.next();
        } else {
            break;
        }
    }
    if let Some(&(_, c)) = chars.peek() {
        let class = char_class(c);
        for (i, c) in chars {
            if char_class(c) != class {
                break;
            }
            pos = i;
        }
    }
    pos
}

/// End of the word after `offset`: skip spaces, then one run of the same kind of character.
fn word_fwd(s: &str, offset: usize) -> usize {
    let mut pos = offset.min(s.len());
    let mut chars = s[pos..].char_indices().peekable();
    while let Some(&(i, c)) = chars.peek() {
        if char_class(c) == 0 {
            pos = offset + i + c.len_utf8();
            chars.next();
        } else {
            break;
        }
    }
    if let Some(&(_, c)) = chars.peek() {
        let class = char_class(c);
        for (i, c) in chars {
            if char_class(c) != class {
                break;
            }
            pos = offset + i + c.len_utf8();
        }
    }
    pos
}

/// Raised by a text field when Enter is pressed in it.
pub enum TextInputEvent {
    Submit,
}

impl gpui::EventEmitter<TextInputEvent> for TextInput {}

// ============================================================================
// Application
// ============================================================================

pub struct TextInput {
    pub focus_handle: FocusHandle,

    masked: bool,
    placeholder: SharedString,

    content: String,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,

    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
}

impl TextInput {
    pub fn new(cx: &mut Context<Self>, masked: bool, placeholder: &'static str) -> Self {
        Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            masked,
            placeholder: SharedString::from(placeholder),
            content: String::new(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
        }
    }

    pub fn value(&self) -> String {
        self.content.clone()
    }

    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = text.into();
        cx.notify();
    }

    /// Show the text as bullets (`true`) or in clear (`false`).
    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        if self.masked != masked {
            self.masked = masked;
            cx.notify();
        }
    }

    pub fn set_value(&mut self, value: &str, cx: &mut Context<Self>) {
        self.content = value.replace(['\n', '\r'], " ");
        let end = self.content.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.content.clear();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.last_bounds = None;

        cx.notify();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content[..offset]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content[offset..]
            .char_indices()
            .nth(1)
            .map(|(index, _)| offset + index)
            .unwrap_or(self.content.len())
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = offset.min(self.content.len());

        self.selected_range = offset..offset;
        self.selection_reversed = false;

        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = offset.min(self.content.len());
        // The end of the selection that stays put while the other end moves.
        let anchor = if self.selection_reversed {
            self.selected_range.end
        } else {
            self.selected_range.start
        };

        if offset < anchor {
            self.selected_range = offset..anchor;
            self.selection_reversed = true;
        } else {
            self.selected_range = anchor..offset;
            self.selection_reversed = false;
        }

        cx.notify();
    }

    fn prev_word(&self, offset: usize) -> usize {
        word_back(&self.content, offset)
    }

    fn next_word(&self, offset: usize) -> usize {
        word_fwd(&self.content, offset)
    }

    fn select_home(&mut self, _a: &InputSelectHome, _w: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_end(&mut self, _a: &InputSelectEnd, _w: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    fn word_left(&mut self, _a: &InputWordLeft, _w: &mut Window, cx: &mut Context<Self>) {
        let to = self.prev_word(if self.selected_range.is_empty() {
            self.cursor_offset()
        } else {
            self.selected_range.start
        });
        self.move_to(to, cx);
    }

    fn word_right(&mut self, _a: &InputWordRight, _w: &mut Window, cx: &mut Context<Self>) {
        let to = self.next_word(if self.selected_range.is_empty() {
            self.cursor_offset()
        } else {
            self.selected_range.end
        });
        self.move_to(to, cx);
    }

    fn select_word_left(
        &mut self,
        _a: &InputSelectWordLeft,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.prev_word(self.cursor_offset()), cx);
    }

    fn select_word_right(
        &mut self,
        _a: &InputSelectWordRight,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.next_word(self.cursor_offset()), cx);
    }

    fn delete_word_back(
        &mut self,
        _a: &InputDeleteWordBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let c = self.cursor_offset();
            if c == 0 {
                window.play_system_bell();
                return;
            }
            self.selected_range = self.prev_word(c)..c;
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_word_forward(
        &mut self,
        _a: &InputDeleteWordForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let c = self.cursor_offset();
            if c >= self.content.len() {
                window.play_system_bell();
                return;
            }
            self.selected_range = c..self.next_word(c);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn submit(&mut self, _a: &InputSubmit, _w: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Submit);
    }

    fn left(&mut self, _action: &InputLeft, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _action: &InputRight, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn select_left(
        &mut self,
        _action: &InputSelectLeft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(
        &mut self,
        _action: &InputSelectRight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(
        &mut self,
        _action: &InputSelectAll,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;

        cx.notify();
    }

    fn home(&mut self, _action: &InputHome, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _action: &InputEnd, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn backspace(&mut self, _action: &InputBackspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();

            if cursor == 0 {
                window.play_system_bell();
                return;
            }

            let previous = self.previous_boundary(cursor);
            self.selected_range = previous..cursor;
        }

        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _action: &InputDelete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();

            if cursor >= self.content.len() {
                window.play_system_bell();
                return;
            }

            let next = self.next_boundary(cursor);
            self.selected_range = cursor..next;
        }

        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _action: &InputPaste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace('\n', ""), window, cx);
        }
    }

    fn copy(&mut self, _action: &InputCopy, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            return;
        }

        let text = self.content[self.selected_range.clone()].to_string();

        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn cut(&mut self, _action: &InputCut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&InputCopy, window, cx);

        self.replace_text_in_range(None, "", window, cx);
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }

            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }

        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;

        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }

            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }

        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }
}

// ============================================================================
// GPUI text input handler
// ============================================================================

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);

        actual_range.replace(self.range_to_utf16(&range));

        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());

        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            new_text,
            &self.content[range.end..],
        );

        let end = range.start + new_text.len();

        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;

        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());

        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            new_text,
            &self.content[range.end..],
        );

        if new_text.is_empty() {
            self.marked_range = None;
        } else {
            self.marked_range = Some(range.start..range.start + new_text.len());
        }

        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .map(|range| range.start + range.start..range.end + range.start)
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());

        self.selection_reversed = false;

        let _ = window;

        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;

        let range = self.range_from_utf16(&range_utf16);

        Some(Bounds::from_corners(
            Point::new(
                bounds.left() + last_layout.x_for_index(range.start),
                bounds.top(),
            ),
            Point::new(
                bounds.left() + last_layout.x_for_index(range.end),
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;

        let last_layout = self.last_layout.as_ref()?;

        let utf8_index = last_layout.index_for_x(point.x - line_point.x)?;

        Some(self.offset_to_utf16(utf8_index))
    }
}

// ============================================================================
// Password input element
// ============================================================================

struct TextInputElement {
    input: Entity<TextInput>,
}

struct TextInputPrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl IntoElement for TextInputElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextInputElement {
    type RequestLayoutState = ();
    type PrepaintState = TextInputPrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();

        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();

        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);

        let content = input.content.clone();

        let masked = input.masked;
        let display_text = if content.is_empty() {
            input.placeholder.clone()
        } else if masked {
            SharedString::from("•".repeat(content.chars().count()))
        } else {
            SharedString::from(content.clone())
        };
        // Byte offset in `content` -> byte offset in the displayed string. Bullets are 3 bytes
        // each, so masked fields need the char-count mapping (otherwise the caret drifts left).
        let to_display = |offset: usize| -> usize {
            let offset = offset.min(content.len());
            if masked && !content.is_empty() {
                content[..offset].chars().count() * '•'.len_utf8()
            } else if content.is_empty() {
                0
            } else {
                offset
            }
        };

        let selected_range = input.selected_range.clone();

        let cursor = input.cursor_offset();

        let style = window.text_style();

        let text_color = if content.is_empty() {
            muted().into()
        } else {
            text().into()
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };

        let font_size = style.font_size.to_pixels(window.rem_size());

        let line = window
            .text_system()
            .shape_line(display_text, font_size, &[run], None);

        let cursor_pos = line.x_for_index(to_display(cursor));

        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        Point::new(bounds.left() + cursor_pos, bounds.top()),
                        size(px(2.), bounds.bottom() - bounds.top()),
                    ),
                    accent(),
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        Point::new(
                            bounds.left() + line.x_for_index(to_display(selected_range.start)),
                            bounds.top(),
                        ),
                        Point::new(
                            bounds.left() + line.x_for_index(to_display(selected_range.end)),
                            bounds.bottom(),
                        ),
                    ),
                    rgba(0x335aa9ff),
                )),
                None,
            )
        };

        TextInputPrepaintState {
            line: Some(line),
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();

        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );

        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }

        let line = prepaint.line.take().unwrap();

        line.paint(
            bounds.origin,
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        )
        .unwrap();

        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }

        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

// ============================================================================
// Render TextInput
// ============================================================================

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .key_context("NexDeskTextInput")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
                    window.focus(&this.focus_handle, cx);
                }),
            )
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::delete_word_back))
            .on_action(cx.listener(Self::delete_word_forward))
            .on_action(cx.listener(Self::submit))
            .line_height(px(24.))
            .text_size(px(15.))
            .child(
                div()
                    .h(px(24.))
                    .w_full()
                    .child(TextInputElement { input: cx.entity() }),
            )
    }
}

#[cfg(test)]
mod word_tests {
    use super::*;

    #[test]
    fn words_are_found_in_both_directions() {
        let t = "foo  bar.baz é";
        assert_eq!(word_fwd(t, 0), 3);
        assert_eq!(word_fwd(t, 3), 8);
        assert_eq!(word_fwd(t, 8), 9, "punctuation is its own word");
        assert_eq!(word_fwd(t, 9), 12);
        assert_eq!(word_fwd(t, 12), t.len());
        assert_eq!(word_fwd(t, t.len()), t.len());
        assert_eq!(word_back(t, t.len()), 13);
        assert_eq!(word_back(t, 13), 9);
        assert_eq!(word_back(t, 9), 8);
        assert_eq!(word_back(t, 8), 5);
        assert_eq!(word_back(t, 5), 0);
        assert_eq!(word_back(t, 0), 0);
        assert_eq!(word_back("   ", 3), 0);
    }
}
