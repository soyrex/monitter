use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Bounds, ContentMask, Entity, Hsla, IntoElement, Pixels, RenderOnce, Styled as _, Window,
    canvas, fill,
};

use super::{InputBaseState, TextareaMode};

/// State for editing ordinary multi-line text.
///
/// This is the shared editing engine in its multi-line kind. Code-editor
/// facilities such as languages, diagnostics, folding, and LSP do not exist on
/// this type — those methods live on [`super::EditorState`].
pub type TextareaState = InputBaseState<TextareaMode>;

pub(super) struct CaretPaint {
    pub bounds: Vec<Bounds<Pixels>>,
    pub color: Hsla,
    pub mask: ContentMask<Pixels>,
}

pub(super) type CaretLayer = Rc<Cell<Option<Rc<CaretPaint>>>>;

impl TextareaState {
    /// Host the caret outside a cached parent. Once enabled, mount this
    /// hitbox-free canvas after that parent for the lifetime of the textarea.
    pub fn caret_layer(&self) -> impl IntoElement + use<> {
        let layer = self.caret_layer.get_or_init(Default::default).clone();
        let blink = self.blink_cursor.clone();
        let focus = self.focus_handle.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let paint = layer.take();
                // When the whole host is replayed, consume that frame's geometry
                // too. A hidden or unmounted input must never leave a stale caret.
                window.observe_paint(move || layer.set(None));
                if let Some(paint) = paint
                    && focus.is_focused(window)
                    && window.is_window_active()
                    && blink.read(cx).visible()
                {
                    window.with_content_mask(Some(paint.mask), |window| {
                        for bounds in &paint.bounds {
                            window.paint_quad(fill(*bounds, paint.color));
                        }
                    });
                }
            },
        )
        .absolute()
        .size_full()
    }
}

/// An unstyled ordinary multi-line text input.
#[derive(IntoElement)]
pub struct Textarea {
    presentation: super::InlineTokenPresentation,
    state: Entity<TextareaState>,
}

impl Textarea {
    pub fn new(state: &Entity<TextareaState>) -> Self {
        Self {
            state: state.clone(),
            presentation: Default::default(),
        }
    }
    /// The element each atomic token renders as; the input keeps editing and history.
    pub fn token<R: IntoElement>(
        mut self,
        render: impl Fn(&super::InlineTokenContext, &mut Window, &mut App) -> R + 'static,
    ) -> Self {
        self.presentation = self.presentation.token(render);
        self
    }
    /// Open a reference after a completed, unconsumed token click.
    pub fn on_token_click(
        mut self,
        listener: impl Fn(&super::InlineTokenClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.presentation = self.presentation.on_token_click(listener);
        self
    }
}

impl RenderOnce for Textarea {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.state.update(cx, |state, _| {
            state.set_token_presentation(self.presentation)
        });
        self.state
    }
}
