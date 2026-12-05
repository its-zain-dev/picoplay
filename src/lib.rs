pub mod android;
pub mod audio;
pub mod library;
pub mod ui;

use ui::PicoPlayApp;

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );

    let options = eframe::NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        "PicoPlay",
        options,
        Box::new(|cc| Ok(Box::new(PicoPlayApp::new(cc)))),
    ) {
        log::error!("eframe failed to start: {err}");
    }
}

#[cfg(not(target_os = "android"))]
pub fn run_desktop() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([400.0, 760.0]),
        ..Default::default()
    };
    eframe::run_native(
        "PicoPlay",
        options,
        Box::new(|cc| Ok(Box::new(PicoPlayApp::new(cc)))),
    )
}
