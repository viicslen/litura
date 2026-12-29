//! The browser's icon. `icon.png` is drawn from `packaging/litura.svg`, because CEF can't read vector images.

use cef::*;

const PNG: &[u8] = include_bytes!("icon.png");

/// Desktops find the name and icon of a window by the name of its desktop entry. Others use the image.
pub fn set(window: &Window) {
    if let Some(mut image) = image_create() {
        image.add_png(1.0, Some(PNG));
        window.set_window_app_icon(Some(&mut image));
    }
}

pub fn name_window(properties: Option<&mut LinuxWindowProperties>) -> i32 {
    let Some(properties) = properties else { return 0 };
    for property in [&mut properties.wayland_app_id, &mut properties.wm_class_class, &mut properties.wm_class_name] {
        let name = CefString::from(env!("CARGO_PKG_NAME"));
        // The bindings only pass on borrowed text, which a clone is. CEF frees the original.
        *property = name.clone();
        std::mem::forget(name);
    }
    1
}
