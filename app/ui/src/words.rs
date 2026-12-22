//! Text that can be selected with the mouse, over several messages too, and that can have links in it.

use gpui_kit::base::{TextSelectionHandle, TextSelectionRegistration, TextSelectionRun, Theme};
use gpui_kit::*;
use std::ops::Range;
use std::panic::Location;

pub struct Words {
    id: ElementId,
    text: SharedString,
    /// Shared with `inner`, which fills it in.
    layout: TextLayout,
    inner: InteractiveText,
}

/// Kept from one frame to the next, so that a selection lasts.
struct Selection {
    handle: TextSelectionHandle,
    _redraw: Subscription,
}

impl Words {
    /// `links` prepares the clicks and tooltips.
    pub fn new(id: impl Into<ElementId>, text: SharedString, styled: StyledText, links: impl FnOnce(InteractiveText) -> InteractiveText) -> Self {
        let id = id.into();
        Self { layout: styled.layout().clone(), inner: links(InteractiveText::new(id.clone(), styled)), id, text }
    }

    pub fn plain(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        Self::new(id, text.clone(), StyledText::new(text), |t| t)
    }
}

impl Element for Words {
    type RequestLayoutState = TextSelectionHandle;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<accesskit::Role> {
        self.inner.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.inner.write_a11y_info(node);
    }

    fn request_layout(&mut self, id: Option<&GlobalElementId>, inspector: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, TextSelectionHandle) {
        let handle = window.with_element_state(id.expect("it has a name"), |kept: Option<Selection>, window| {
            let kept = kept.unwrap_or_else(|| {
                let handle = TextSelectionHandle::new(self.text.clone(), cx);
                Selection { _redraw: handle.refresh_window_on_change(window, cx), handle }
            });
            (kept.handle.clone(), kept)
        });
        (self.inner.request_layout(id, inspector, window, cx).0, handle)
    }

    fn prepaint(&mut self, id: Option<&GlobalElementId>, inspector: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut TextSelectionHandle, window: &mut Window, cx: &mut App) -> Hitbox {
        self.inner.prepaint(id, inspector, bounds, &mut (), window, cx)
    }

    fn paint(&mut self, id: Option<&GlobalElementId>, inspector: Option<&InspectorElementId>, bounds: Bounds<Pixels>, handle: &mut TextSelectionHandle, hitbox: &mut Hitbox, window: &mut Window, cx: &mut App) {
        handle.register(TextSelectionRegistration::new(hitbox.clone(), bounds).with_text_bounds(vec![bounds]).with_rendered_element(handle, window, cx).in_paint_order(), window, cx);
        let chosen = handle.update_runs(&[TextSelectionRun::new(self.text.clone(), self.layout.clone(), bounds)], cx);
        let color = Theme::global(cx).tokens.colors.selection;
        for range in chosen.ranges().iter().flatten() {
            for part in parts(&self.layout, range) {
                window.paint_quad(fill(part, color));
            }
        }
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
        // Painted after the cursor is chosen, because links choose another one.
        self.inner.paint(id, inspector, bounds, &mut (), hitbox, window, cx);
    }
}

/// The boxes behind selected text: the rest of the first line, whole lines, and the beginning of the last one.
fn parts(layout: &TextLayout, range: &Range<usize>) -> Vec<Bounds<Pixels>> {
    let (Some(from), Some(to)) = (layout.position_for_index(range.start), layout.position_for_index(range.end)) else { return vec![] };
    let (all, line) = (layout.bounds(), layout.line_height());
    let part = |x0, y0, x1, y1| Bounds::from_corners(point(x0, y0), point(x1, y1));
    if from.y == to.y {
        return vec![part(from.x, from.y, to.x, to.y + line)];
    }
    let mut v = vec![part(from.x, from.y, all.right(), from.y + line)];
    if to.y > from.y + line {
        v.push(part(all.left(), from.y + line, all.right(), to.y));
    }
    v.push(part(all.left(), to.y, to.x, to.y + line));
    v
}
