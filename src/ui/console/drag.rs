//! Mouse drags: sliders, the master, the color picker and the pan and tilt pad.

use super::*;

impl Console {
    pub(in crate::ui) fn start_drag(&mut self, drag: Drag, at: Point<Pixels>, fine: bool, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.pointer.drag = Some(drag);
        if drag == Drag::PanTilt {
            self.start_pad(at, fine, cx);
            cx.notify();
        } else {
            self.update_drag(at, fine, cx);
        }
    }

    /// Grab the pan and tilt pad.
    pub(super) fn start_pad(&mut self, at: Point<Pixels>, fine: bool, cx: &mut App) {
        let pan = self.desk.read(cx).shown_value(Param::PAN).unwrap_or(0.5);
        let tilt = self.desk.read(cx).shown_value(Param::TILT).unwrap_or(0.5);
        let Some(bounds) = self.pointer.bounds(Drag::PanTilt) else { return };
        let grab = PadGrab::press(bounds, at, pan, tilt, fine);
        self.program(Param::PAN, grab.pan, cx);
        self.program(Param::TILT, grab.tilt, cx);
        self.desk.as_mut(cx).push_frame();
        self.pointer.pad = Some(grab);
    }

    pub(in crate::ui) fn update_drag(&mut self, at: Point<Pixels>, fine: bool, cx: &mut Context<Self>) {
        let Some(drag) = self.pointer.drag else { return };
        let Some(bounds) = self.pointer.bounds(drag) else { return };
        match drag {
            Drag::PanTilt => {
                let Some(grab) = self.pointer.pad else { return };
                // Switching Shift mid-drag carries on from where the handle is.
                if grab.fine != fine {
                    let pan = self.desk.read(cx).shown_value(Param::PAN).unwrap_or(grab.pan);
                    let tilt = self.desk.read(cx).shown_value(Param::TILT).unwrap_or(grab.tilt);
                    self.pointer.pad = Some(PadGrab { at, pan, tilt, fine });
                    return;
                }
                let (pan, tilt) = grab.moved(bounds, at);
                self.program(Param::PAN, pan, cx);
                self.program(Param::TILT, tilt, cx);
                self.desk.as_mut(cx).push_frame();
            }
            Drag::SatVal => {
                let (s, v) = pointer::pad_values(bounds, at);
                let h = self.hue;
                self.set_hsv([h, s, v], cx);
            }
            Drag::Param(_) | Drag::Master | Drag::Hue => {
                let f = pointer::pad_values(bounds, at).0;
                match drag {
                    Drag::Param(p) => self.set_param(p, f, cx),
                    Drag::Master => self.set_master(f, cx),
                    _ => {
                        let [_, s, v] = self.shown_hsv(cx);
                        // A grey or black has no hue to change: show it at full.
                        let (s, v) = if s < 0.05 || v < 0.05 { (1.0, 1.0) } else { (s, v) };
                        self.set_hsv([f * 360.0, s, v], cx);
                    }
                }
            }
        }
    }

    pub(in crate::ui) fn end_drag(&mut self, cx: &mut Context<Self>) {
        self.pointer.end();
        cx.notify();
    }

    pub(in crate::ui) fn slider_bounds(&self, drag: Drag) -> BoundsCell {
        self.pointer.cell(drag)
    }
}
