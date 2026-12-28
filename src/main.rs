use gpui::{App, Application, Bounds, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions, point, prelude::*, px, size};
use airsplice_lighting::output::Output;
use airsplice_lighting::ui::console::{self, Console, NewShow, OpenDemo, OpenSettings, OpenShow, Quit, SaveShow, SaveShowAs};
use airsplice_lighting::ui::icons::Assets;

/// What people see the app called.
const TITLE: &str = "Airsplice Lighting";

/// The Dock icon when run outside an app bundle, as with `cargo run`; a
/// bundle has its own.
#[cfg(target_os = "macos")]
fn dock_icon() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    const ICON: &[u8] = include_bytes!("../assets/icon.png");
    // SAFETY: AppKit and Foundation calls on the main thread, with the
    // types they take; the image lives as long as the app.
    unsafe {
        let bundle: *mut AnyObject = msg_send![class!(NSBundle), mainBundle];
        let id: *mut AnyObject = msg_send![bundle, bundleIdentifier];
        if !id.is_null() {
            return;
        }
        let data: *mut AnyObject = msg_send![class!(NSData), dataWithBytes: ICON.as_ptr().cast::<std::ffi::c_void>(), length: ICON.len()];
        let image: *mut AnyObject = msg_send![class!(NSImage), alloc];
        let image: *mut AnyObject = msg_send![image, initWithData: data];
        if image.is_null() {
            return;
        }
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, setApplicationIconImage: image];
    }
}

fn main() {
    airsplice_memory::return_large_blocks();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    // The show being worked on is kept here between launches.
    let store = airsplice_file::store::config_dir(dirs::config_dir()).map(|d| d.join("airsplice-lighting").join("working.json"));

    let cid = airsplice_lighting::output::cid::path(store.as_deref());

    Application::new().with_assets(Assets).run(move |cx: &mut App| {
        #[cfg(target_os = "macos")]
        dock_icon();
        console::bind_keys(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus(vec![
            Menu {
                name: TITLE.into(),
                items: vec![MenuItem::action("Settings…", OpenSettings), MenuItem::separator(), MenuItem::action("Quit", Quit)],
            },
            Menu {
                name: "File".into(),
                items: vec![
                    MenuItem::action("New Show", NewShow),
                    MenuItem::action("Open Show…", OpenShow),
                    MenuItem::action("Open the Demo Show", OpenDemo),
                    MenuItem::separator(),
                    MenuItem::action("Save", SaveShow),
                    MenuItem::action("Save As…", SaveShowAs),
                ],
            },
        ]);

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(TITLE.into()),
                    // macOS draws the traffic lights over our own title bar,
                    // Elsewhere the system title bar is kept.
                    appears_transparent: cfg!(target_os = "macos"),
                    traffic_light_position: Some(point(px(12.), px(11.))),
                }),
                window_min_size: Some(size(px(960.), px(560.))),
                app_id: Some("airsplice-lighting".into()),
                focus: true,
                ..Default::default()
            },
            |window, cx| {
                let (cid, problem) = airsplice_lighting::output::cid::open(cid.as_deref());
                cx.new(|cx| {
                    let mut console = Console::new(store, Output::start_as(cid), window, cx);
                    // An id that could not be read was set aside.
                    console.report(problem, cx);
                    console
                })
            },
        )
        .expect("failed to open the main window");
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
