//! The mouse: what a drag is moving, where each draggable control was laid
//! out, and the geometry of the two-dimensional pads (pan and tilt, and the
//! color picker's square).

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{Bounds, Pixels, Point};

use crate::show::Param;
use crate::ui::widgets::BoundsCell;

/// What a mouse drag is moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Drag {
    Param(Param),
    Master,
    /// The color picker's hue strip, and its saturation and brightness
    /// square.
    Hue,
    SatVal,
    /// The pan and tilt pad.
    PanTilt,
}

/// How near the pan and tilt handle a press grabs it, in pixels.
const HANDLE_REACH: f32 = 14.0;

/// Where a pan and tilt drag started: the pointer, and pan and tilt then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadGrab {
    pub at: Point<Pixels>,
    pub pan: f32,
    pub tilt: f32,
    /// Shift was held: the handle moves a tenth as far as the pointer.
    pub fine: bool,
}

impl PadGrab {
    /// A press at `at` on a pad laid out at `bounds`, with the handle at
    /// `pan` and `tilt`: on the handle it moves from where it is; elsewhere
    /// it jumps to the pointer first.
    pub fn press(bounds: Bounds<Pixels>, at: Point<Pixels>, pan: f32, tilt: f32, fine: bool) -> PadGrab {
        let handle = pad_point(bounds, pan, tilt);
        let near = f32::from(handle.x - at.x).abs() <= HANDLE_REACH && f32::from(handle.y - at.y).abs() <= HANDLE_REACH;
        let (pan, tilt) = if near { (pan, tilt) } else { pad_values(bounds, at) };
        PadGrab { at, pan, tilt, fine }
    }

    /// Pan and tilt with the pointer at `at`: moved as far across the pad
    /// as the pointer has (a tenth as far when fine), up for more tilt.
    pub fn moved(&self, bounds: Bounds<Pixels>, at: Point<Pixels>) -> (f32, f32) {
        let scale = if self.fine { 0.1 } else { 1.0 };
        let dx = f32::from(at.x - self.at.x) / f32::from(bounds.size.width).max(1.0) * scale;
        let dy = f32::from(at.y - self.at.y) / f32::from(bounds.size.height).max(1.0) * scale;
        ((self.pan + dx).clamp(0.0, 1.0), (self.tilt - dy).clamp(0.0, 1.0))
    }
}

/// Where values `x` and `y` (0 to 1, `y` up) sit in a pad's `bounds`.
pub fn pad_point(bounds: Bounds<Pixels>, x: f32, y: f32) -> Point<Pixels> {
    gpui::point(bounds.origin.x + bounds.size.width * x.clamp(0.0, 1.0), bounds.origin.y + bounds.size.height * (1.0 - y.clamp(0.0, 1.0)))
}

/// The values (0 to 1, `y` up) at `at` in a pad's `bounds`.
pub fn pad_values(bounds: Bounds<Pixels>, at: Point<Pixels>) -> (f32, f32) {
    let w = f32::from(bounds.size.width).max(1.0);
    let h = f32::from(bounds.size.height).max(1.0);
    ((f32::from(at.x - bounds.origin.x) / w).clamp(0.0, 1.0), (1.0 - f32::from(at.y - bounds.origin.y) / h).clamp(0.0, 1.0))
}

/// The mouse's state: the drag under way, and where each draggable control
/// was last laid out (recorded while drawing, read when the mouse moves).
#[derive(Default)]
pub struct Pointer {
    pub drag: Option<Drag>,
    pub pad: Option<PadGrab>,
    bounds: RefCell<HashMap<Drag, BoundsCell>>,
}

impl Pointer {
    /// The cell a control records its layout in while drawing.
    pub fn cell(&self, drag: Drag) -> BoundsCell {
        self.bounds.borrow_mut().entry(drag).or_default().clone()
    }

    /// Where a control was last laid out.
    pub fn bounds(&self, drag: Drag) -> Option<Bounds<Pixels>> {
        self.bounds.borrow().get(&drag).and_then(|b| b.get())
    }

    pub fn end(&mut self) {
        self.drag = None;
        self.pad = None;
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px, size};

    use super::*;

    fn pad() -> Bounds<Pixels> {
        Bounds { origin: point(px(100.), px(50.)), size: size(px(200.), px(100.)) }
    }

    #[test]
    fn a_press_on_the_handle_keeps_it_and_elsewhere_jumps() {
        let centre = point(px(200.), px(100.));
        assert_eq!(PadGrab::press(pad(), point(px(210.), px(95.)), 0.5, 0.5, false), PadGrab { at: point(px(210.), px(95.)), pan: 0.5, tilt: 0.5, fine: false });
        let corner = PadGrab::press(pad(), point(px(100.), px(150.)), 0.5, 0.5, false);
        assert_eq!((corner.pan, corner.tilt), (0.0, 0.0), "bottom left is pan 0, tilt 0");
        assert_eq!(pad_point(pad(), 0.5, 0.5), centre);
        assert_eq!(pad_values(pad(), centre), (0.5, 0.5));
    }

    #[test]
    fn a_drag_moves_as_far_as_the_pointer_and_a_tenth_with_shift() {
        let start = point(px(200.), px(100.));
        let grab = PadGrab { at: start, pan: 0.5, tilt: 0.5, fine: false };
        assert_eq!(grab.moved(pad(), point(px(250.), px(75.))), (0.75, 0.75), "a quarter right and up");
        let fine = PadGrab { fine: true, ..grab };
        let (pan, tilt) = fine.moved(pad(), point(px(250.), px(100.)));
        assert!((pan - 0.525).abs() < 1e-6 && tilt == 0.5);
        assert_eq!(grab.moved(pad(), point(px(900.), px(-900.))), (1.0, 1.0), "held to the pad's edges");
    }

    #[test]
    fn controls_record_where_they_were_drawn() {
        let mut p = Pointer::default();
        assert_eq!(p.bounds(Drag::Master), None);
        p.cell(Drag::Master).set(Some(pad()));
        assert_eq!(p.bounds(Drag::Master), Some(pad()));
        p.drag = Some(Drag::PanTilt);
        p.end();
        assert_eq!((p.drag, p.pad), (None, None));
    }
}
