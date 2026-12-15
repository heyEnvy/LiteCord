//! The macOS UI theme's see-through window: Windows 11's own Acrylic
//! material (what is behind the window, blurred and tinted) under LiteCord's
//! translucent panels.
//!
//! LiteCord's OpenGL picture always has an alpha channel, but Windows only
//! uses it once blur-behind is switched on for the window (that is how
//! winit's transparent windows work). With it on, the system backdrop shows
//! wherever LiteCord paints less than opaque. Both can be switched while the
//! window is open, so changing themes needs no restart, and Classic's window
//! stays exactly as it always was.
//!
//! Windows turns its Acrylic solid while another window is active, as on its
//! own see-through windows, and nothing asks it not to. A window that stays
//! see-through then takes the window accent's acrylic instead, the older
//! blur the taskbar uses, which ignores focus.
//!
//! Windows 10 and Windows 11 before 22H2 have no system backdrop: there the
//! window accent's plain blur stands in (its acrylic drags slowly on those
//! systems). Other systems have neither: `set` says so and the theme keeps
//! its panels opaque there.

/// Turns the see-through window on or off. `dark` picks a dark or light
/// tint, and `unfocused` keeps the window see-through while another window
/// is active. Returns whether the window is now see-through.
#[cfg(windows)]
pub fn set(hwnd: isize, on: bool, dark: bool, unfocused: bool) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmEnableBlurBehindWindow, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_AUTO, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND,
    };
    use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject};
    use windows_sys::Win32::UI::Controls::MARGINS;

    if hwnd == 0 {
        return false;
    }
    let hwnd = hwnd as HWND;
    let attribute = |which: i32, value: i32| unsafe { DwmSetWindowAttribute(hwnd, which as u32, &value as *const i32 as *const core::ffi::c_void, 4) >= 0 };
    unsafe {
        if on {
            // Windows 11 22H2 and later; earlier versions refuse the attribute
            // and get the accent's blur below instead.
            let system = attribute(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW);
            attribute(DWMWA_USE_IMMERSIVE_DARK_MODE, dark as i32);
            // The backdrop is drawn in the window's frame; this makes the
            // whole window frame as far as it is concerned. Extended up from
            // the bottom edge, not as a whole "sheet of glass" (-1): that also
            // brought Windows' own caption into the window, its colour and
            // buttons showing through the title bar behind LiteCord's.
            let all = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: 32000 };
            DwmExtendFrameIntoClientArea(hwnd, &all);
            // An empty blur region: no blur of Windows 7's kind, only the
            // picture's alpha honoured.
            let region = CreateRectRgn(0, 0, -1, -1);
            let behind = DWM_BLURBEHIND { dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION, fEnable: 1, hRgnBlur: region, fTransitionOnMaximized: 0 };
            let ok = DwmEnableBlurBehindWindow(hwnd, &behind) >= 0;
            DeleteObject(region);
            if !ok {
                set(hwnd as isize, false, dark, false);
                return false;
            }
            if !system {
                // No system backdrop: the accent's blur, which also ignores focus.
                if accent(hwnd, Accent::Blur) {
                    return true;
                }
                set(hwnd as isize, false, dark, false);
                return false;
            }
            // Staying see-through: the accent's acrylic in place of the
            // system backdrop (one of them at a time). Where the accent
            // fails, the system backdrop stays.
            if unfocused && accent(hwnd, Accent::Acrylic { dark }) {
                attribute(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE);
            } else {
                accent(hwnd, Accent::Off);
            }
            true
        } else {
            accent(hwnd, Accent::Off);
            let behind = DWM_BLURBEHIND { dwFlags: DWM_BB_ENABLE, fEnable: 0, hRgnBlur: std::ptr::null_mut(), fTransitionOnMaximized: 0 };
            DwmEnableBlurBehindWindow(hwnd, &behind);
            let none = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: 0 };
            DwmExtendFrameIntoClientArea(hwnd, &none);
            attribute(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_AUTO);
            false
        }
    }
}

/// macOS: the window is made transparent at start (`main.rs`), so what
/// LiteCord paints less than opaque already shows the desktop; this blurs it,
/// the way winit's `set_blur`, kitty and Alacritty do. `view` is the window's
/// content view (its raw handle). The blur stays while the window is inactive.
#[cfg(target_os = "macos")]
pub fn set(view: isize, on: bool, _dark: bool, _unfocused: bool) -> bool {
    use objc2_app_kit::NSView;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGSMainConnectionID() -> *mut core::ffi::c_void;
        fn CGSSetWindowBackgroundBlurRadius(connection_id: *mut core::ffi::c_void, window_id: isize, radius: i64) -> i32;
    }

    if view == 0 || objc2::MainThreadMarker::new().is_none() {
        return false;
    }
    // SAFETY: the content view of LiteCord's window, which lives as long as
    // the app; only read here, on the main thread.
    let view = unsafe { &*(view as *const NSView) };
    // SAFETY: AppKit getters on the main thread; a window number from AppKit
    // and the main connection. (Some of these are safe in objc2-app-kit.)
    #[allow(unused_unsafe)]
    let failed = unsafe {
        let Some(window) = view.window() else { return false };
        CGSSetWindowBackgroundBlurRadius(CGSMainConnectionID(), window.windowNumber(), if on { 80 } else { 0 }) != 0
    };
    if failed {
        log::warn!("see-through window: macOS refused the blur");
    }
    on && !failed
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn set(_hwnd: isize, _on: bool, _dark: bool, _unfocused: bool) -> bool {
    false
}

/// The window accent's effect.
#[cfg(windows)]
#[derive(Clone, Copy)]
enum Accent {
    Off,
    /// Blurred, with LiteCord's tint over it.
    Acrylic { dark: bool },
    /// Blurred only (Windows 10's, which keeps up while the window moves).
    Blur,
}

/// Sets the window accent through `SetWindowCompositionAttribute`: user32
/// exports it by name since Windows 10 without documenting it, so it is
/// looked up at run time. Returns whether Windows took it.
#[cfg(windows)]
fn accent(hwnd: windows_sys::Win32::Foundation::HWND, effect: Accent) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

    #[repr(C)]
    struct AccentPolicy {
        state: u32,
        flags: u32,
        /// 0xAABBGGRR.
        tint: u32,
        animation: u32,
    }
    #[repr(C)]
    struct CompositionData {
        attribute: u32,
        data: *mut core::ffi::c_void,
        size: usize,
    }
    /// `WCA_ACCENT_POLICY`.
    const ACCENT_POLICY: u32 = 19;
    /// `ACCENT_DISABLED`, `ACCENT_ENABLE_BLURBEHIND`, `ACCENT_ENABLE_ACRYLICBLURBEHIND`.
    const DISABLED: u32 = 0;
    const BLUR: u32 = 3;
    const ACRYLIC: u32 = 4;
    /// About as much tint as Windows' own Acrylic puts over what is behind
    /// (its dark or light grey at 60 %); LiteCord's panels add their own.
    const DARK_TINT: u32 = 0x9920_2020;
    const LIGHT_TINT: u32 = 0x99F3_F3F3;

    let (state, tint) = match effect {
        Accent::Off => (DISABLED, 0),
        Accent::Acrylic { dark } => (ACRYLIC, if dark { DARK_TINT } else { LIGHT_TINT }),
        Accent::Blur => (BLUR, 0),
    };
    let user32: Vec<u16> = "user32.dll\0".encode_utf16().collect();
    // SAFETY: user32 is loaded in every process with a window, and the
    // function has this signature on every Windows that exports it. Both
    // structures outlive the call.
    unsafe {
        let module = GetModuleHandleW(user32.as_ptr());
        if module.is_null() {
            return false;
        }
        let Some(f) = GetProcAddress(module, c"SetWindowCompositionAttribute".as_ptr().cast()) else {
            return false;
        };
        let set_attribute: unsafe extern "system" fn(HWND, *mut CompositionData) -> i32 = std::mem::transmute(f);
        let mut policy = AccentPolicy { state, flags: 0, tint, animation: 0 };
        let mut data = CompositionData { attribute: ACCENT_POLICY, data: (&raw mut policy).cast(), size: size_of::<AccentPolicy>() };
        set_attribute(hwnd, &mut data) != 0
    }
}
