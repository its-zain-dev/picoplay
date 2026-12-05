#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result {
    picoplay::run_desktop()
}

#[cfg(target_os = "android")]
fn main() {}
