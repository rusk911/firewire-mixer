fn main() {
    let compatibility_mode = firemix::settings::startup_compatibility_mode().unwrap_or_else(|error| {
        eprintln!("Could not load application settings: {error}");
        false
    });
    #[cfg(target_os = "linux")]
    if compatibility_mode {
        // This is the process entry point, before Tauri or any threads are started.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    firemix::run(compatibility_mode);
}