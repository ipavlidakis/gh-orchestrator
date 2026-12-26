use gpui::{
    AnyElement, App, BorderStyle, Bounds, Pixels, Point, Rgba, Task, UniformListDecoration, Window,
    canvas, div, point, prelude::*, px, quad, size,
};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

const LINGER: Duration = Duration::from_millis(700);

#[derive(Default)]
struct Activity {
    offset: Pixels,
    moved_at: Option<Instant>,
    hide: Option<Task<()>>,
}

/// An overlay scroll indicator for GPUI uniform lists. Retain one per list.
/// It uses the platform's preferred scroller style and consumes no pointer events.
#[derive(Clone, Default)]
pub struct ScrollIndicator(Rc<RefCell<Activity>>);

impl ScrollIndicator {
    pub fn decoration(&self, color: Rgba) -> impl UniformListDecoration + 'static {
        IndicatorDecoration(self.clone(), color)
    }
}

struct IndicatorDecoration(ScrollIndicator, Rgba);

impl UniformListDecoration for IndicatorDecoration {
    fn compute(
        &self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        offset: Point<Pixels>,
        row_height: Pixels,
        count: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let viewport = bounds.size.height;
        let content = row_height * count as f32;
        let Some((top, height)) = thumb(viewport, content, -offset.y) else {
            return div().into_any_element();
        };
        let mut activity = self.0.0.borrow_mut();
        if activity.offset != offset.y {
            activity.offset = offset.y;
            activity.moved_at = Some(Instant::now());
            if cx.should_auto_hide_scrollbars() {
                activity.hide = Some(window.spawn(cx, async |cx| {
                    cx.background_executor().timer(LINGER).await;
                    let _ = cx.update(|window, _| window.refresh());
                }));
            }
        }
        if cx.should_auto_hide_scrollbars()
            && !activity
                .moved_at
                .is_some_and(|time| time.elapsed() < LINGER)
        {
            return div().into_any_element();
        }
        // GPUI anchors uniform-list decorations to the scrolled content origin.
        let origin = bounds.origin - offset;
        let thumb_bounds = Bounds::new(
            point(origin.x + bounds.size.width - px(8.), origin.y + top),
            size(px(5.), height),
        );
        let color = self.1;
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.paint_quad(quad(
                    thumb_bounds,
                    px(3.),
                    color,
                    px(0.),
                    color,
                    BorderStyle::Solid,
                ));
            },
        )
        .into_any_element()
    }
}

fn thumb(viewport: Pixels, content: Pixels, offset: Pixels) -> Option<(Pixels, Pixels)> {
    let track = viewport - px(6.);
    if track <= px(0.) || content <= viewport {
        return None;
    }
    let height = (track * (viewport / content)).max(px(20.)).min(track);
    let progress = (offset / (content - viewport)).clamp(0., 1.);
    Some((px(3.) + (track - height) * progress, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_stays_inside_track_and_is_absent_when_content_fits() {
        assert_eq!(thumb(px(100.), px(100.), px(0.)), None);
        assert_eq!(thumb(px(6.), px(100.), px(0.)), None);
        assert_eq!(thumb(px(100.), px(500.), px(-1.)), Some((px(3.), px(20.))));
        assert_eq!(
            thumb(px(100.), px(500.), px(401.)),
            Some((px(77.), px(20.)))
        );
    }
}
