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
//! own see-through windows, going by how the window answers `WM_NCACTIVATE`.
//! A window that stays see-through answers it as active whatever the focus
//! (`keep_active`), so its Acrylic stays.
//!
//! Windows 10 and Windows 11 before 22H2 have no system backdrop: there the
//! window accent's plain blur stands in (its acrylic drags slowly on those
//! systems). Other systems have neither: `set` says so and the theme keeps
//! its panels opaque there.

use crate::features::GlassBlur;

/// Turns the see-through window on or off. `dark` picks a dark or light
/// tint, `unfocused` keeps the window see-through while another window is
/// active, and `blur` is what shows behind the panels. Returns whether the
/// window is now see-through.
#[cfg(windows)]
pub fn set(hwnd: isize, on: bool, dark: bool, unfocused: bool, blur: GlassBlur) -> bool {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmEnableBlurBehindWindow, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_AUTO, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW,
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
            // and get the accent's blur below instead. Acrylic blurs what's
            // behind; Mica, only the wallpaper; none leaves it as it is.
            let kind = match blur {
                GlassBlur::Strong => DWMSBT_TRANSIENTWINDOW,
                GlassBlur::Mica => DWMSBT_MAINWINDOW,
                GlassBlur::Off => DWMSBT_NONE,
            };
            let system = attribute(DWMWA_SYSTEMBACKDROP_TYPE, kind);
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
                set(hwnd as isize, false, dark, false, blur);
                return false;
            }
            if !system {
                // No system backdrop: the accent's blur, which also ignores
                // focus (Mica's stand-in too). None asked for: the picture's
                // alpha alone, the accent's blur off if it was on.
                if blur == GlassBlur::Off {
                    accent(hwnd, Accent::Off);
                    return true;
                }
                if accent(hwnd, Accent::Blur) {
                    return true;
                }
                set(hwnd as isize, false, dark, false, blur);
                return false;
            }
            keep_active(hwnd, unfocused);
            true
        } else {
            keep_active(hwnd, false);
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

/// Why Windows draws its backdrop solid though it accepted it: Transparency
/// effects off (Settings → Personalization → Colors) or Energy saver on.
/// Windows reports success either way, so `set` can't tell.
#[cfg(windows)]
pub fn windows_draws_solid() -> Option<&'static str> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), wide("EnableTransparency"));
    let (mut value, mut size) = (1u32, 4u32);
    // SAFETY: both strings are NUL-terminated and outlive the calls; `value`
    // holds the DWORD asked for and `power` the structure filled in.
    unsafe {
        let read = RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&raw mut value).cast(), &mut size) == 0;
        if read && value == 0 {
            return Some("Transparency effects are off in Windows (Settings → Personalization → Colors)");
        }
        let mut power: SYSTEM_POWER_STATUS = std::mem::zeroed();
        // SystemStatusFlag 1: Energy saver (Battery saver) is on.
        if GetSystemPowerStatus(&mut power) != 0 && power.SystemStatusFlag & 1 != 0 {
            return Some("Energy saver is on in Windows (Settings → System → Power)");
        }
    }
    None
}

#[cfg(not(windows))]
pub fn windows_draws_solid() -> Option<&'static str> {
    None
}

/// macOS: the window is made transparent at start (`main.rs`), so what
/// LiteCord paints less than opaque already shows the desktop; this blurs it,
/// the way winit's `set_blur`, kitty and Alacritty do. `view` is the window's
/// content view (its raw handle). The blur stays while the window is inactive.
#[cfg(target_os = "macos")]
pub fn set(view: isize, on: bool, _dark: bool, _unfocused: bool, blur: GlassBlur) -> bool {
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
        // (Strong is the blur macOS's own windows have; "Mica" a softer one.)
        let radius = match blur {
            _ if !on => 0,
            GlassBlur::Strong => 80,
            GlassBlur::Mica => 30,
            GlassBlur::Off => 0,
        };
        CGSSetWindowBackgroundBlurRadius(CGSMainConnectionID(), window.windowNumber(), radius) != 0
    };
    if failed {
        log::warn!("see-through window: macOS refused the blur");
    }
    on && !failed
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn set(_hwnd: isize, _on: bool, _dark: bool, _unfocused: bool, _blur: GlassBlur) -> bool {
    false
}

/// The window accent's effect.
#[cfg(windows)]
#[derive(Clone, Copy)]
enum Accent {
    Off,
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
    /// `ACCENT_DISABLED`, `ACCENT_ENABLE_BLURBEHIND`.
    const DISABLED: u32 = 0;
    const BLUR: u32 = 3;

    let state = match effect {
        Accent::Off => DISABLED,
        Accent::Blur => BLUR,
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
        let mut policy = AccentPolicy { state, flags: 0, tint: 0, animation: 0 };
        let mut data = CompositionData { attribute: ACCENT_POLICY, data: (&raw mut policy).cast(), size: size_of::<AccentPolicy>() };
        set_attribute(hwnd, &mut data) != 0
    }
}

/// Whether the window answers `WM_NCACTIVATE` as active whatever the focus,
/// which keeps its backdrop see-through while another window is active.
/// Focus itself is unchanged: winit takes it from `WM_SETFOCUS` and
/// `WM_KILLFOCUS`. Called on the window's own thread.
#[cfg(windows)]
unsafe fn keep_active(hwnd: windows_sys::Win32::Foundation::HWND, on: bool) {
    use windows_sys::Win32::UI::Shell::{RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SendMessageW, WM_NCACTIVATE};

    /// This subclass's id on the window.
    const KEEP_ACTIVE: usize = 0x4C43_4B41;
    unsafe extern "system" fn always_active(
        hwnd: windows_sys::Win32::Foundation::HWND,
        msg: u32,
        wparam: usize,
        lparam: isize,
        _id: usize,
        _data: usize,
    ) -> isize {
        use windows_sys::Win32::UI::Shell::DefSubclassProc;
        let wparam = if msg == windows_sys::Win32::UI::WindowsAndMessaging::WM_NCACTIVATE { 1 } else { wparam };
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    if on {
        SetWindowSubclass(hwnd, Some(always_active), KEEP_ACTIVE, 0);
    } else {
        RemoveWindowSubclass(hwnd, Some(always_active), KEEP_ACTIVE);
    }
    // Drawn as active or not now, not at the next focus change.
    SendMessageW(hwnd, WM_NCACTIVATE, (GetForegroundWindow() == hwnd) as usize, 0);
}
