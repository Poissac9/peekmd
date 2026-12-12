//! Middle-button autoscroll, the way Windows apps (Edge, Word, Explorer) do it:
//!
//! - click the wheel and let go: a round marker appears where you clicked; move the mouse
//!   above or below it and the page scrolls, faster the further away you are. Any click,
//!   the wheel or a key stops it.
//! - press the wheel and drag: the page scrolls while the button is held; letting go stops.
//!
//! The editor and the viewer each keep an `Option<AutoScroll>` and implement
//! [`AutoScrollHost`]; this module does the timing, the speed curve and the marker.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Context, CursorStyle, DispatchPhase, Entity, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, ScrollWheelEvent,
    Styled, Task, Window, anchored, canvas, deferred, div, point, px, svg,
};

use crate::theme::Theme;

/// Distance from the marker (px) inside which nothing scrolls.
const DEAD_ZONE: f32 = 12.;
/// A press held longer than this, or dragged further than `DRAG_PX`, is a drag (scrolls only
/// while held); a quick click toggles autoscroll on until the next click.
const HOLD: Duration = Duration::from_millis(350);
const DRAG_PX: f32 = 8.;

pub struct AutoScroll {
    origin: Point<Pixels>,
    mouse: Point<Pixels>,
    started: Instant,
    dragged: bool,
    released: bool,
    last: Instant,
    _ticker: Task<()>,
}

pub trait AutoScrollHost: Sized + 'static {
    fn autoscroll(&mut self) -> &mut Option<AutoScroll>;
    /// Scroll the content down by `dy` pixels (negative: up).
    fn autoscroll_by(&mut self, dy: f32, cx: &mut Context<Self>);
}

/// Speed in px/s for a pointer `d` px below (negative: above) the marker.
pub fn speed(d: f32) -> f32 {
    let ex = (d.abs() - DEAD_ZONE).max(0.);
    if ex == 0. {
        return 0.;
    }
    // gentle near the marker, fast far away (like Edge): 40 px out ≈ 600 px/s, 200 px ≈ 6000
    d.signum() * (ex.powf(1.45) * 2.0 + ex * 6.0).min(20_000.)
}

/// Middle button pressed in the host: start autoscroll, or stop it if it's running.
pub fn middle_down<V: AutoScrollHost>(v: &mut V, ev: &MouseDownEvent, cx: &mut Context<V>) {
    if v.autoscroll().take().is_some() {
        cx.notify();
        return;
    }
    let ticker = cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(8)).await;
            match this.update(cx, |v, cx| tick(v, cx)) {
                Ok(true) => {}
                _ => break,
            }
        }
    });
    let now = Instant::now();
    *v.autoscroll() = Some(AutoScroll {
        origin: ev.position,
        mouse: ev.position,
        started: now,
        dragged: false,
        released: false,
        last: now,
        _ticker: ticker,
    });
    cx.notify();
}

fn tick<V: AutoScrollHost>(v: &mut V, cx: &mut Context<V>) -> bool {
    let Some(a) = v.autoscroll().as_mut() else { return false };
    let now = Instant::now();
    let dt = (now - a.last).as_secs_f32().min(0.05);
    a.last = now;
    let dy = speed(f32::from(a.mouse.y - a.origin.y)) * dt;
    if dy != 0. {
        v.autoscroll_by(dy, cx);
    }
    true
}

fn stop<V: AutoScrollHost>(v: &mut V, cx: &mut Context<V>) {
    if v.autoscroll().take().is_some() {
        cx.notify();
    }
}

fn moved<V: AutoScrollHost>(v: &mut V, pos: Point<Pixels>, cx: &mut Context<V>) {
    let Some(a) = v.autoscroll().as_mut() else { return };
    let before = direction(a);
    a.mouse = pos;
    let d = pos - a.origin;
    if !a.released && (f32::from(d.x).abs() > DRAG_PX || f32::from(d.y).abs() > DRAG_PX) {
        a.dragged = true;
    }
    if direction(a) != before {
        cx.notify(); // cursor changes
    }
}

fn released<V: AutoScrollHost>(v: &mut V, cx: &mut Context<V>) {
    let Some(a) = v.autoscroll().as_mut() else { return };
    if a.released {
        return;
    }
    if a.dragged || a.started.elapsed() > HOLD {
        stop(v, cx);
    } else {
        a.released = true;
    }
}

fn direction(a: &AutoScroll) -> i8 {
    let s = speed(f32::from(a.mouse.y - a.origin.y));
    if s > 0. {
        1
    } else if s < 0. {
        -1
    } else {
        0
    }
}

/// The marker and the window-wide listeners, while autoscroll runs. Add it as a child of
/// the host's root element.
pub fn overlay<V: AutoScrollHost>(v: &mut V, entity: Entity<V>, theme: &Theme) -> Option<AnyElement> {
    let a = v.autoscroll().as_ref()?;
    let origin = a.origin;
    let cursor = match direction(a) {
        1 => CursorStyle::ResizeDown,
        -1 => CursorStyle::ResizeUp,
        _ => CursorStyle::ResizeUpDown,
    };
    let listeners = canvas(
        |_, _, _| (),
        move |_, _, window: &mut Window, _cx: &mut App| {
            window.set_window_cursor_style(cursor);
            let e = entity.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    e.update(cx, |v, cx| moved(v, ev.position, cx));
                }
            });
            let e = entity.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && ev.button == MouseButton::Middle {
                    e.update(cx, |v, cx| released(v, cx));
                    cx.stop_propagation();
                }
            });
            let e = entity.clone();
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                // any click ends autoscroll and does nothing else (no caret move, no link)
                if phase == DispatchPhase::Capture {
                    e.update(cx, |v, cx| stop(v, cx));
                    cx.stop_propagation();
                }
            });
            let e = entity.clone();
            window.on_mouse_event(move |_: &ScrollWheelEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    e.update(cx, |v, cx| stop(v, cx));
                }
            });
            let e = entity.clone();
            window.on_key_event(move |_: &KeyDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    e.update(cx, |v, cx| stop(v, cx));
                }
            });
        },
    )
    .absolute()
    .size_full();

    let r = px(15.);
    let arrow = |name: &'static str| svg().path(crate::icons::icon_path(name)).size(px(11.)).text_color(theme.text);
    let marker = div()
        .size(r * 2.)
        .rounded_full()
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.card_border)
        .shadow_md()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(1.))
        .child(arrow("chevron-up"))
        .child(div().size(px(3.)).rounded_full().bg(theme.text_muted))
        .child(arrow("chevron-down"));
    let marker = deferred(anchored().position(point(origin.x - r, origin.y - r)).child(marker)).with_priority(20);

    Some(div().absolute().size_full().child(listeners).child(marker).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::speed;

    #[test]
    fn speed_curve() {
        assert_eq!(speed(0.), 0.);
        assert_eq!(speed(10.), 0.);
        assert_eq!(speed(-12.), 0.);
        assert!(speed(40.) > 0. && speed(-40.) < 0.);
        assert!(speed(200.) > speed(60.) * 4.);
        assert_eq!(speed(50.), -speed(-50.));
    }
}
