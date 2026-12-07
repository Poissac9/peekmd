//! One scrollbar for the editor, the Markdown preview and the sidebar.
//!
//! Ergonomics (sources and reasoning in STACK.md, "Scrollbars"):
//! * overlay thumb, 6 px when idle, 10 px while hovered or dragged, inside a fixed 16 px hit
//!   strip — the target doesn't move while the thumb grows (Fitts's law, WinUI overlay strip);
//! * thumb at least 32 px long, so a million-line file still has something to grab;
//! * hidden 1 s after the last scroll unless hovered or dragged, 300 ms fade; always visible
//!   when Windows' "Always show scrollbars" accessibility setting is on;
//! * clicking the track jumps the thumb's centre to the pointer and keeps dragging (VS Code,
//!   Zed); dragging keeps the grab offset so the thumb never jumps under the pointer;
//! * positions are fractions in f64, so mapping to lines stays exact for huge files.
//!
//! Cost: geometry is a few float ops, painting is one or two quads in the owner's paint
//! phase, and hover changes notify only when the hover state flips. The hide timer is a
//! single one-shot task per scroll burst; the fade asks for animation frames only while the
//! opacity is between 0 and 1.

use gpui::{
    App, Bounds, DispatchPhase, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Position, Rgba, ScrollWheelEvent, Style, Window, fill, point, px, size,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const HIT_W: f32 = 16.;
pub const IDLE_W: f32 = 6.;
pub const HOVER_W: f32 = 10.;
pub const MIN_THUMB: f32 = 32.;
/// Space from the strip's right edge to the thumb.
pub const EDGE: f32 = 3.;
pub const HIDE_AFTER: Duration = Duration::from_millis(1000);
pub const FADE: Duration = Duration::from_millis(300);
/// Pointer this far beside the strip while dragging snaps back to the drag start (Windows).
pub const SNAP_BACK: f32 = 140.;

#[derive(Clone, Debug)]
pub struct Scrollbar {
    pub hovered: bool,
    /// grab offset from the thumb's top while dragging, plus the position the drag started at
    pub drag: Option<(f32, f64)>,
    last_activity: Option<Instant>,
}

impl Default for Scrollbar {
    fn default() -> Self {
        Scrollbar { hovered: false, drag: None, last_activity: None }
    }
}

/// Where the thumb sits inside a track.
#[derive(Clone, Copy, Debug)]
pub struct Thumb {
    pub top: Pixels,
    pub height: Pixels,
}

impl Thumb {
    /// `pos` = scrolled fraction in 0..=1, `visible` = fraction of the content on screen.
    pub fn new(track: Bounds<Pixels>, pos: f64, visible: f64) -> Thumb {
        let th = track.size.height.max(px(1.));
        let height = (th * visible.clamp(0.0, 1.0) as f32).max(px(MIN_THUMB)).min(th);
        let top = track.top() + (th - height) * pos.clamp(0.0, 1.0) as f32;
        Thumb { top, height }
    }

    pub fn contains_y(&self, y: Pixels) -> bool {
        y >= self.top && y <= self.top + self.height
    }
}

/// Scrolled fraction for a thumb whose top would be at `y - grab`.
pub fn pos_for(track: Bounds<Pixels>, thumb_h: Pixels, y: Pixels, grab: f32) -> f64 {
    let free = (track.size.height - thumb_h).max(px(1.));
    (f32::from(y - px(grab) - track.top()) / f32::from(free)).clamp(0.0, 1.0) as f64
}

/// Windows "Always show scrollbars" (Settings → Accessibility → Visual effects).
pub fn always_visible() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(peekmd_win::sys::always_show_scrollbars)
}

impl Scrollbar {
    /// Note scrolling (wheel, keys, drag): show the bar and restart the hide timer.
    pub fn poke(&mut self) {
        self.last_activity = Some(Instant::now());
    }

    pub fn active(&self) -> bool {
        self.hovered || self.drag.is_some()
    }

    /// Opacity now and whether a fade is in progress (owner should request a frame).
    pub fn opacity(&self) -> (f32, bool) {
        if self.active() || always_visible() {
            return (1.0, false);
        }
        let Some(t) = self.last_activity else { return (0.0, false) };
        let e = t.elapsed();
        if e < HIDE_AFTER {
            (1.0, false)
        } else if e < HIDE_AFTER + FADE {
            (1.0 - (e - HIDE_AFTER).as_secs_f32() / FADE.as_secs_f32(), true)
        } else {
            (0.0, false)
        }
    }

    /// Update hover from a pointer position; true if it changed (owner notifies).
    pub fn set_hover(&mut self, strip: Bounds<Pixels>, p: gpui::Point<Pixels>) -> bool {
        let h = strip.contains(&p);
        if h != self.hovered {
            self.hovered = h;
            if !h {
                self.poke(); // fade out from now, not from the last scroll
            }
            return true;
        }
        false
    }

    /// Paint the thumb inside `strip` (the 16 px hit strip).
    pub fn paint(&self, window: &mut Window, strip: Bounds<Pixels>, thumb: Thumb, idle: Rgba, active: Rgba) {
        let (o, fading) = self.opacity();
        if fading {
            window.request_animation_frame();
        }
        if o <= 0.0 {
            return;
        }
        let w = if self.active() { HOVER_W } else { IDLE_W };
        let x = strip.right() - px(EDGE + w);
        let mut c = if self.active() { active } else { idle };
        c.a *= o;
        window.paint_quad(fill(Bounds::new(point(x, thumb.top), size(px(w), thumb.height)), c).corner_radii(px(w / 2.)));
    }
}

/// One-shot repaint after the hide delay (plus the fade) so the bar can disappear without
/// polling. Owners keep the returned task; replacing it cancels the previous one.
pub fn hide_timer<T: 'static>(cx: &mut gpui::Context<T>) -> gpui::Task<()> {
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(HIDE_AFTER).await;
        this.update(cx, |_, cx| cx.notify()).ok();
    })
}

// ------------------------------------------------------------------ overlay element

/// Height assumed for list items before any was laid out.
const LIST_FALLBACK_ITEM_H: f32 = 40.;

/// What an [`Overlay`] scrolls: a GPUI `list()` or an `overflow_y_scroll` div.
#[derive(Clone)]
pub enum Source {
    /// Virtual list. Position is in pixels: laid-out items count with their real height, items
    /// never laid out with the average height of those that were (gpui patch 8). An item-count
    /// estimate made the thumb crawl past tall images and jump over short paragraphs.
    List(gpui::ListState),
    /// Fully laid-out div with a scroll handle: exact pixel geometry.
    Handle(gpui::ScrollHandle),
}

impl Source {
    /// (scrolled fraction, visible fraction) or None when everything fits.
    fn fracs(&self) -> Option<(f64, f64)> {
        match self {
            Source::List(state) => {
                let view = f32::from(state.viewport_bounds().size.height);
                let (off, content, _) = state.estimated_scroll_extent(px(LIST_FALLBACK_ITEM_H));
                let (off, content) = (f32::from(off), f32::from(content));
                if view <= 0. || content <= view + 0.5 {
                    return None;
                }
                let max = content - view;
                Some(((off / max).clamp(0., 1.) as f64, (view / content) as f64))
            }
            Source::Handle(h) => {
                let max = f32::from(h.max_offset().height);
                if max <= 0.5 {
                    return None;
                }
                let view = f32::from(h.bounds().size.height).max(1.);
                let off = -f32::from(h.offset().y);
                Some(((off / max).clamp(0., 1.) as f64, (view / (view + max)) as f64))
            }
        }
    }

    fn set(&self, pos: f64) {
        match self {
            Source::List(state) => {
                let view = state.viewport_bounds().size.height;
                let (_, content, avg) = state.estimated_scroll_extent(px(LIST_FALLBACK_ITEM_H));
                let max = (content - view).max(px(0.));
                state.scroll_to_estimated_px(max * pos as f32, avg);
            }
            Source::Handle(h) => {
                let max = h.max_offset().height;
                let mut o = h.offset();
                o.y = -(max * pos as f32);
                h.set_offset(o);
            }
        }
    }
}

/// Per-view overlay state: the bar plus its pending hide repaint.
#[derive(Default)]
pub struct OverlayState {
    pub bar: Scrollbar,
    hide: Option<gpui::Task<()>>,
}

impl OverlayState {
    pub fn show(&mut self, view: gpui::EntityId, cx: &mut App) {
        self.bar.poke();
        self.hide = Some(cx.spawn(async move |cx| {
            cx.background_executor().timer(HIDE_AFTER).await;
            cx.update(|cx| cx.notify(view)).ok();
        }));
    }
}

/// Absolutely positioned layer over a scrolling area: paints the thumb in the area's right
/// 16 px and handles wheel (show), hover, thumb drag and track clicks. Content keeps the
/// wheel under the strip (`BlockMouseExceptScroll`).
pub struct Overlay {
    state: Rc<RefCell<OverlayState>>,
    source: Source,
    view: gpui::EntityId,
    idle: Rgba,
    active: Rgba,
    /// called after the bar moved the content (e.g. to sync the editor)
    on_scroll: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

pub fn overlay(state: Rc<RefCell<OverlayState>>, source: Source, view: gpui::EntityId, color: Rgba) -> Overlay {
    let mut active = color;
    active.a = (active.a * 2.4).min(1.0);
    Overlay { state, source, view, idle: color, active, on_scroll: None }
}

impl Overlay {
    pub fn on_scroll(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_scroll = Some(Rc::new(f));
        self
    }
}

impl IntoElement for Overlay {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Overlay {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.inset.top = px(0.).into();
        style.inset.bottom = px(0.).into();
        style.inset.left = px(0.).into();
        style.inset.right = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, _: &mut App) -> Option<Hitbox> {
        self.source.fracs()?;
        Some(window.insert_hitbox(strip_of(bounds), HitboxBehavior::BlockMouseExceptScroll))
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), hitbox: &mut Option<Hitbox>, window: &mut Window, _: &mut App) {
        crate::trace::event("frame", 0.);
        let strip = strip_of(bounds);
        let fracs = self.source.fracs();
        if let (Some((pos, vis)), Some(_)) = (fracs, hitbox.as_ref()) {
            crate::trace::event("thumb", f32::from(Thumb::new(strip, pos, vis).top - strip.top()) as f64);
            let thumb = Thumb::new(strip, pos, vis);
            self.state.borrow().bar.paint(window, strip, thumb, self.idle, self.active);
        }

        // wheel anywhere over the area shows the bar (content does the scrolling)
        let (st, view) = (self.state.clone(), self.view);
        window.on_mouse_event(move |ev: &ScrollWheelEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && bounds.contains(&ev.position) {
                crate::trace::event("wheel", 0.);
                st.borrow_mut().show(view, cx);
                cx.notify(view);
            }
        });
        let Some(hitbox) = hitbox.clone() else { return };

        let (st, src, view) = (self.state.clone(), self.source.clone(), self.view);
        let on_scroll = self.on_scroll.clone();
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || ev.button != MouseButton::Left || !hitbox.is_hovered(window) {
                return;
            }
            let Some((pos, vis)) = src.fracs() else { return };
            let thumb = Thumb::new(strip, pos, vis);
            let grab = if thumb.contains_y(ev.position.y) { f32::from(ev.position.y - thumb.top) } else { f32::from(thumb.height) / 2. };
            if let Source::List(state) = &src {
                state.scrollbar_drag_started();
            }
            st.borrow_mut().bar.drag = Some((grab, pos));
            src.set(pos_for(strip, thumb.height, ev.position.y, grab));
            st.borrow_mut().show(view, cx);
            if let Some(f) = &on_scroll {
                f(window, cx);
            }
            cx.notify(view);
            cx.stop_propagation();
        });

        let (st, src, view) = (self.state.clone(), self.source.clone(), self.view);
        let on_scroll = self.on_scroll.clone();
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let drag = st.borrow().bar.drag;
            if let Some((grab, start)) = drag {
                if ev.pressed_button != Some(MouseButton::Left) {
                    st.borrow_mut().bar.drag = None;
                    cx.notify(view);
                    return;
                }
                let Some((pos, vis)) = src.fracs() else { return };
                let thumb = Thumb::new(strip, pos, vis);
                let to = if (ev.position.x - strip.center().x).abs() > px(SNAP_BACK) { start } else { pos_for(strip, thumb.height, ev.position.y, grab) };
                src.set(to);
                st.borrow_mut().show(view, cx);
                if let Some(f) = &on_scroll {
                    f(window, cx);
                }
                cx.notify(view);
                cx.stop_propagation();
            } else if ev.pressed_button.is_none() {
                let changed = st.borrow_mut().bar.set_hover(strip, ev.position);
                if changed {
                    let unhovered = !st.borrow().bar.hovered;
                    if unhovered {
                        st.borrow_mut().show(view, cx);
                    }
                    cx.notify(view);
                }
            }
        });

        let (st, src, view) = (self.state.clone(), self.source.clone(), self.view);
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && st.borrow().bar.drag.is_some() {
                st.borrow_mut().bar.drag = None;
                if let Source::List(state) = &src {
                    state.scrollbar_drag_ended();
                }
                st.borrow_mut().show(view, cx);
                cx.notify(view);
            }
        });
    }
}

fn strip_of(b: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(point(b.right() - px(HIT_W), b.top()), size(px(HIT_W), b.size.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(100.)), size(px(16.), px(500.)))
    }

    #[test]
    fn thumb_has_minimum_length_and_stays_in_track() {
        let t = Thumb::new(track(), 1.0, 1e-7);
        assert_eq!(t.height, px(MIN_THUMB));
        assert_eq!(t.top + t.height, px(600.));
        let t = Thumb::new(track(), 0.0, 0.5);
        assert_eq!((t.top, t.height), (px(100.), px(250.)));
    }

    #[test]
    fn drag_round_trips_position() {
        let tr = track();
        for pos in [0.0, 0.25, 0.5, 0.9, 1.0] {
            let t = Thumb::new(tr, pos, 0.1);
            let grab = 7.0;
            let back = pos_for(tr, t.height, t.top + px(grab), grab);
            assert!((back - pos).abs() < 1e-4, "{pos} -> {back}");
        }
    }
}
