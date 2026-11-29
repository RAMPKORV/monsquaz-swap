// Prevents an additional console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The renderer setting must be in place before the webview exists, and the
    // log must exist before anything can fail.
    monsquaz_swap_lib::start_logging();
    monsquaz_swap_lib::render::configure();
    if monsquaz_swap_lib::logging::enabled() {
        monsquaz_swap_lib::logging::info(&format!(
            "start version={} os={} {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            monsquaz_swap_lib::render::describe()
        ));
        monsquaz_swap_lib::logging::install_panic_hook();
    }
    monsquaz_swap_lib::run();
    monsquaz_swap_lib::logging::info("exit");
}
