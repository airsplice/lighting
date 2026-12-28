//! Setting values: typed, by range buttons, the color picker and the pan and tilt pad.

use super::*;

#[gpui::test]
fn values_are_typed_into_the_programmer(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    click(cx, "tile 21", Modifiers::none());
    // Click the value: what is there is selected, so typing replaces it.
    click(cx, "field-Param(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("4 0 enter");
    assert_eq!(programmed(&view, cx, 21, Param::INTENSITY), Some(0.4));
    // A number typed with channels selected is their intensity.
    cx.simulate_keystrokes("7 5 enter");
    assert_eq!(programmed(&view, cx, 21, Param::INTENSITY), Some(0.75));
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.active()), None, "digits are not GO");
    // Tab moves on to the next value; pan takes a decimal.
    click(cx, "field-Param(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("tab");
    assert_eq!(view.read_with(cx, |c, _| c.editing.as_ref().map(|e| e.field)), Some(Field::Param(Param::PAN)));
    cx.simulate_keystrokes("3 3 . 5 tab");
    assert!(close(programmed(&view, cx, 21, Param::PAN), 0.335));
    assert_eq!(view.read_with(cx, |c, _| c.editing.as_ref().map(|e| e.field)), Some(Field::Param(Param::TILT)));
    // Out of range is refused and marked; leaving a value untouched sets nothing.
    cx.simulate_keystrokes("1 2 0 enter");
    assert_eq!(view.read_with(cx, |c, _| c.invalid), Some(Field::Param(Param::TILT)));
    assert_eq!(programmed(&view, cx, 21, Param::TILT), None);
    click(cx, "field-Param(Tilt)", Modifiers::none());
    cx.simulate_keystrokes("enter");
    assert_eq!(programmed(&view, cx, 21, Param::TILT), None, "Enter on what was there sets nothing");
    // Escape cancels typing.
    click(cx, "field-Param(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("1 escape");
    assert_eq!(programmed(&view, cx, 21, Param::INTENSITY), Some(0.75));
}

#[gpui::test]
fn the_player_control_channel_has_a_button_per_mode(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, cx| {
        let mut show = Show::demo();
        crate::show::add(&mut show, crate::show::library::PLAYER, 1, 30, 1, 1);
        c.load_show(show, cx);
        c.desk.as_mut(cx).selected = [30].into();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("slider-Control").is_none(), "buttons, not a slider");
    click(cx, "range Loop", Modifiers::none());
    assert_eq!(dmx(&view, cx, 2), 69, "the middle of Loop, 50 to 89");
    click(cx, "range Stop", Modifiers::none());
    assert_eq!(dmx(&view, cx, 2), 189);
    // Clip is a level: typed.
    click(cx, "field-Param(Clip)", Modifiers::none());
    cx.simulate_keystrokes("9 enter");
    assert_eq!(dmx(&view, cx, 1), 9);
}

#[gpui::test]
fn color_is_picked_by_hue_and_brightness_or_typed(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    click(cx, "tile 11", Modifiers::none());
    click(cx, "color mode HSV", Modifiers::none());
    // The square's top right corner: full saturation and brightness.
    let square = cx.debug_bounds("color square").unwrap();
    let corner = gpui::point(square.right() - px(1.), square.top() + px(1.));
    cx.simulate_mouse_move(corner, None, Modifiers::none());
    cx.simulate_mouse_down(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    // Hue 0 is red; white takes no part in a saturated color.
    let rgbw = [Param::RED, Param::GREEN, Param::BLUE, Param::WHITE].map(|p| programmed(&view, cx, 11, p).unwrap_or(-1.0));
    assert!(rgbw[0] > 0.97 && rgbw[1] < 0.02 && rgbw[2] < 0.02 && rgbw[3] < 0.02, "{rgbw:?}");
    // The hue strip's middle: cyan.
    let strip = cx.debug_bounds("hue strip").unwrap();
    cx.simulate_mouse_move(strip.center(), None, Modifiers::none());
    cx.simulate_mouse_down(strip.center(), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(strip.center(), gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let hue = view.read_with(cx, |c, cx| c.shown_hsv(cx)[0]);
    assert!((hue - 180.0).abs() < 3.0, "{hue}");
    // Typed hex: an RGBW fixture makes the shared part with white.
    click(cx, "field-Hex", Modifiers::none());
    cx.simulate_keystrokes("# f f 8 0 4 0 enter");
    let rgbw = [Param::RED, Param::GREEN, Param::BLUE, Param::WHITE].map(|p| programmed(&view, cx, 11, p).unwrap());
    assert!(close(Some(rgbw[0]), 0.749) && close(Some(rgbw[1]), 0.251) && close(Some(rgbw[2]), 0.0) && close(Some(rgbw[3]), 0.251), "{rgbw:?}");
    assert_eq!(view.read_with(cx, |c, cx| c.field_text(Field::Hex, cx)), "#FF8040");
    // Typed brightness keeps the hue.
    click(cx, "field-Brightness", Modifiers::none());
    cx.simulate_keystrokes("5 0 enter");
    assert_eq!(view.read_with(cx, |c, cx| c.field_text(Field::Hex, cx)), "#804020");
    // RGB: a slider and a typed value for each emitter.
    click(cx, "color mode RGB", Modifiers::none());
    click(cx, "field-Param(White)", Modifiers::none());
    cx.simulate_keystrokes("1 0 0 enter");
    assert_eq!(programmed(&view, cx, 11, Param::WHITE), Some(1.0));
}

#[gpui::test]
fn pan_and_tilt_are_dragged_on_a_pad(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    click(cx, "tile 21", Modifiers::none());
    let pad = cx.debug_bounds("pan tilt pad").unwrap();
    // A click away from the handle jumps there: bottom left is pan 0, tilt 0.
    let corner = gpui::point(pad.left() + px(1.), pad.bottom() - px(1.));
    cx.simulate_mouse_move(corner, None, Modifiers::none());
    cx.simulate_mouse_down(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(programmed(&view, cx, 21, Param::PAN).unwrap() < 0.02 && programmed(&view, cx, 21, Param::TILT).unwrap() < 0.02);
    view.update(cx, |c, cx| {
        c.set_param(Param::PAN, 0.5, cx);
        c.set_param(Param::TILT, 0.5, cx);
    });
    cx.run_until_parked();
    // Grabbing the handle moves it from where it is: a quarter of the
    // width right is pan +25%; with Shift, a tenth of that.
    let (start, quarter) = (pad.center(), pad.size.width / 4.);
    cx.simulate_mouse_move(start, None, Modifiers::none());
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(gpui::point(start.x + px(4.), start.y), Some(gpui::MouseButton::Left), Modifiers::none());
    assert!(near(programmed(&view, cx, 21, Param::PAN), 0.5 + 4.0 / f32::from(pad.size.width)), "no jump on grabbing the handle");
    cx.simulate_mouse_move(gpui::point(start.x + quarter, start.y), Some(gpui::MouseButton::Left), Modifiers::none());
    assert!(near(programmed(&view, cx, 21, Param::PAN), 0.75), "{:?}", programmed(&view, cx, 21, Param::PAN));
    cx.simulate_mouse_move(gpui::point(start.x + quarter, start.y), Some(gpui::MouseButton::Left), Modifiers::shift());
    cx.simulate_mouse_move(gpui::point(start.x + quarter * 2., start.y), Some(gpui::MouseButton::Left), Modifiers::shift());
    assert!(near(programmed(&view, cx, 21, Param::PAN), 0.775), "{:?}", programmed(&view, cx, 21, Param::PAN));
    cx.simulate_mouse_up(gpui::point(start.x + quarter * 2., start.y), gpui::MouseButton::Left, Modifiers::shift());
    assert!(view.read_with(cx, |c, _| c.pointer.drag.is_none()));
    // Up is more tilt; it is 16-bit on the wire (spot 1 at 141).
    assert!(close(programmed(&view, cx, 21, Param::TILT), 0.5));
    let pan = (programmed(&view, cx, 21, Param::PAN).unwrap() * 65535.0).round() as u16;
    assert_eq!((dmx(&view, cx, 141), dmx(&view, cx, 142), dmx(&view, cx, 143)), ((pan >> 8) as u8, pan as u8, 0x80));
}
