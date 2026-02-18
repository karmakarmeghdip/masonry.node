// UI Thread Module
// Handles the main window, widget tree, and rendering using masonry_winit

pub mod creation;
pub mod driver;
pub mod handler;
pub mod layout;
pub mod styles;
pub mod widget_manager;

use masonry::core::NewWidget;
use masonry::dpi::LogicalSize;
use masonry::theme::default_property_set;
use masonry_winit::app::{EventLoopProxy, NewWindow, WindowId};
use masonry_winit::winit::window::Window;

use self::driver::AppJsDriver;
use self::layout::create_initial_ui;
use self::widget_manager::ROOT_FLEX_TAG;
use crate::ipc::UiEventSender;

/// Holds the information needed to set up IPC before the event loop blocks.
pub struct UiSetup {
    pub window_id: WindowId,
    pub proxy: EventLoopProxy,
}

/// Prepare the UI: build the EventLoop and extract the EventLoopProxy.
/// Returns UiSetup so the caller can create IPC channels and spawn the JS thread
/// before calling `run_ui_blocking()`.
pub fn prepare_ui() -> (UiSetup, masonry_winit::app::EventLoop) {
    let window_id = WindowId::next();

    // Build the event loop and extract a proxy before it starts running.
    let mut event_loop_builder = masonry_winit::app::EventLoop::with_user_event();

    #[cfg(target_os = "linux")]
    {
        use masonry_winit::winit::platform::wayland::EventLoopBuilderExtWayland;
        use masonry_winit::winit::platform::x11::EventLoopBuilderExtX11;

        EventLoopBuilderExtWayland::with_any_thread(&mut event_loop_builder, true);
        EventLoopBuilderExtX11::with_any_thread(&mut event_loop_builder, true);
    }

    let event_loop = event_loop_builder
        .build()
        .expect("Failed to build event loop");

    let proxy = event_loop.create_proxy();

    let setup = UiSetup { window_id, proxy };
    (setup, event_loop)
}

/// Run the UI application on the main thread (blocks forever).
/// Must be called after the JS thread has been spawned with the EventLoopProxy.
pub fn run_ui_blocking(
    event_loop: masonry_winit::app::EventLoop,
    window_id: WindowId,
    event_sender: UiEventSender,
) {
    let window_size = LogicalSize::new(800.0, 600.0);

    let window_attributes = Window::default_attributes()
        .with_title("AppJS - JavaScript Desktop Runtime")
        .with_resizable(true)
        .with_min_inner_size(LogicalSize::new(400.0, 300.0))
        .with_inner_size(window_size);

    let driver = AppJsDriver::new(event_sender);
    let main_widget = create_initial_ui();

    masonry_winit::app::run_with(
        event_loop,
        vec![NewWindow::new_with_id(
            window_id,
            window_attributes,
            NewWidget::new_with_tag(main_widget, ROOT_FLEX_TAG).erased(),
        )],
        driver,
        default_property_set(),
    )
    .expect("Failed to run masonry application");
}
