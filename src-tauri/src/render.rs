//! Linux WebKitGTK needs one setting on some desktops.
//!
//! With the DMA-BUF renderer, WebKit on a machine with a recent NVIDIA driver
//! under X11 (and on some Wayland sessions) creates the window but paints
//! nothing, so the app looks like a blank white page. The renderer is an
//! optimisation for a UI this app does not need, so it is off unless the host
//! asks for it.
//!
//! Precedence: an explicit `WEBKIT_DISABLE_DMABUF_RENDERER` always wins (0 or
//! 1, the host's choice). Otherwise, on Linux, the app sets it to 1. Setting
//! `MONSQUAZ_WEBKIT=dmabuf` opts back in for a machine where the renderer
//! works and a host wants the faster path.

/// Apply the setting before the webview is created.
pub fn configure() {
    if !cfg!(target_os = "linux") {
        return;
    }
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_some() {
        return;
    }
    // Safety: called once at startup, before any thread reads the environment.
    // D-082: this process-wide environment write is the crate's only
    // unsafe block; the allow stays here instead of the whole crate.
    #[allow(unsafe_code)]
    unsafe {
        let wanted = if std::env::var("MONSQUAZ_WEBKIT").as_deref() == Ok("dmabuf") {
            "0"
        } else {
            "1"
        };
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", wanted);
    }
}

/// The value the app chose, for the log and for support.
pub fn describe() -> String {
    let wanted = std::env::var("MONSQUAZ_WEBKIT").unwrap_or_else(|_| "-".to_string());
    let applied =
        std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").unwrap_or_else(|_| "-".to_string());
    format!(
        "webkit dma-buf disabled={applied} (MONSQUAZ_WEBKIT={wanted}, session={}, display={})",
        std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "-".to_string()),
        std::env::var("WAYLAND_DISPLAY").is_ok()
    )
}

#[cfg(test)]
mod tests {
    use super::describe;

    #[test]
    fn describe_names_the_setting_without_a_token() {
        // The environment is process-wide, so only the shape is asserted.
        let text = describe();
        assert!(text.starts_with("webkit dma-buf disabled="));
        assert!(!text.contains("token"));
    }
}
