//! Where the first window goes. eframe only knows monitor sizes, so the usable
//! area (without taskbar and panels) is asked from the system. It is set on the
//! builder, before the window exists, so nothing is seen to move.

use egui::{Pos2, Rect, Vec2, ViewportBuilder};

/// Room the decorations take around the content.
struct Frame {
    left_top: Vec2,
    right_bottom: Vec2,
}

/// Keeps the size and place asked for where the whole window, frame included,
/// fits into `area`; shrinks and moves it where it does not.
fn fit(wanted: Rect, frame: &Frame, area: Rect) -> (Pos2, Vec2) {
    let around = frame.left_top + frame.right_bottom;
    let size = wanted.size().min((area.size() - around).floor());
    let outer = size + around;
    let position = (wanted.center() - outer / 2.0)
        .min(area.max - outer)
        .max(area.min)
        .floor();
    (position, size)
}

/// Leaves the builder alone if the system cannot say what the usable area is.
pub fn fit_to_screen(builder: ViewportBuilder) -> ViewportBuilder {
    let Some(size) = builder.inner_size else {
        return builder;
    };
    let Some((area, frame)) = usable() else {
        return builder;
    };
    // Where eframe's centring put it, or the middle of the area.
    let wanted = match builder.position {
        Some(position) => Rect::from_min_size(position, size),
        None => Rect::from_center_size(area.center(), size),
    };
    let (position, size) = fit(wanted, &frame, area);
    builder.with_position(position).with_inner_size(size)
}

/// The work area of the primary screen and our frame, in logical pixels.
#[cfg(windows)]
fn usable() -> Option<(Rect, Frame)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem};
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
    };

    let (mut work, mut around) = (RECT::default(), RECT::default());
    // SAFETY: SPI_GETWORKAREA writes one RECT; the other calls take no pointers
    // but the RECT. winit has made the process DPI aware by now.
    let dpi = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
        let dpi = GetDpiForSystem();
        AdjustWindowRectExForDpi(
            &mut around,
            WS_OVERLAPPEDWINDOW,
            false,
            WINDOW_EX_STYLE(0),
            dpi,
        )
        .ok()?;
        dpi
    };
    let scale = dpi as f32 / 96.0;
    let at = |x: i32, y: i32| egui::pos2(x as f32 / scale, y as f32 / scale);
    let frame = Frame {
        left_top: -at(around.left, around.top).to_vec2(),
        right_bottom: at(around.right, around.bottom).to_vec2(),
    };
    Some((
        Rect::from_min_max(at(work.left, work.top), at(work.right, work.bottom)),
        frame,
    ))
}

/// From the X server, which under Wayland is XWayland. Decorations are not
/// known before the window exists, so room for a usual title bar is kept.
#[cfg(target_os = "linux")]
fn usable() -> Option<(Rect, Frame)> {
    let frame = Frame {
        left_top: egui::vec2(8.0, 40.0),
        right_bottom: egui::vec2(8.0, 8.0),
    };
    Some((x11::work_area()?, frame))
}

#[cfg(target_os = "linux")]
mod x11 {
    use std::ffi::{CStr, c_char, c_int, c_long, c_ulong, c_void};
    use std::ptr::{null, null_mut};

    use egui::{Rect, pos2, vec2};
    use libloading::Library;

    type Display = *mut c_void;
    const CARDINAL: c_ulong = 6;

    /// `XRRMonitorInfo` from Xrandr.h.
    #[repr(C)]
    struct Monitor {
        name: c_ulong,
        primary: c_int,
        automatic: c_int,
        outputs_len: c_int,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        mm_width: c_int,
        mm_height: c_int,
        outputs: *mut c_ulong,
    }

    /// Position and size in pixels, and size in millimetres, of the primary
    /// monitor.
    unsafe fn primary(
        xrandr: &Library,
        display: Display,
        root: c_ulong,
    ) -> Option<(Rect, egui::Vec2)> {
        // SAFETY: libXrandr with the types of Xrandr.h; the list is read while
        // it lives and freed once.
        unsafe {
            let list: unsafe extern "C" fn(Display, c_ulong, c_int, *mut c_int) -> *mut Monitor =
                *xrandr.get(b"XRRGetMonitors\0").ok()?;
            let free: unsafe extern "C" fn(*mut Monitor) =
                *xrandr.get(b"XRRFreeMonitors\0").ok()?;
            let mut count = 0;
            let monitors = list(display, root, 1, &mut count);
            if monitors.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(monitors, count.max(0) as usize);
            let found = all
                .iter()
                .find(|m| m.primary != 0)
                .or(all.first())
                .map(|m| {
                    let rect = Rect::from_min_size(
                        pos2(m.x as f32, m.y as f32),
                        vec2(m.width as f32, m.height as f32),
                    );
                    (rect, vec2(m.mm_width as f32, m.mm_height as f32))
                });
            free(monitors);
            found
        }
    }

    pub fn work_area() -> Option<Rect> {
        // SAFETY: the system's libX11; each symbol has the type given in Xlib.h,
        // and every pointer passed to it is live for the call.
        unsafe {
            let x = Library::new("libX11.so.6").ok()?;
            let open: unsafe extern "C" fn(*const c_char) -> Display =
                *x.get(b"XOpenDisplay\0").ok()?;
            let close: unsafe extern "C" fn(Display) -> c_int = *x.get(b"XCloseDisplay\0").ok()?;
            // Must outlive the display: it leaves a hook there for the close.
            let xrandr = Library::new("libXrandr.so.2").ok()?;
            let display = open(null());
            if display.is_null() {
                return None;
            }
            let area = read(&x, &xrandr, display);
            close(display);
            area
        }
    }

    unsafe fn read(x: &Library, xrandr: &Library, display: Display) -> Option<Rect> {
        // SAFETY: as in `work_area`; `display` is open.
        unsafe {
            let atom: unsafe extern "C" fn(Display, *const c_char, c_int) -> c_ulong =
                *x.get(b"XInternAtom\0").ok()?;
            let root: unsafe extern "C" fn(Display) -> c_ulong =
                *x.get(b"XDefaultRootWindow\0").ok()?;
            #[allow(clippy::type_complexity)]
            let property: unsafe extern "C" fn(
                Display,
                c_ulong,
                c_ulong,
                c_long,
                c_long,
                c_int,
                c_ulong,
                *mut c_ulong,
                *mut c_int,
                *mut c_ulong,
                *mut c_ulong,
                *mut *mut u8,
            ) -> c_int = *x.get(b"XGetWindowProperty\0").ok()?;
            let free: unsafe extern "C" fn(*mut c_void) -> c_int = *x.get(b"XFree\0").ok()?;

            let root = root(display);
            let (monitor, mm) = primary(xrandr, display, root)?;

            let (mut kind, mut format, mut count, mut left) = (0, 0, 0, 0);
            let mut data: *mut u8 = null_mut();
            // The first four numbers: the area on the first desktop.
            property(
                display,
                root,
                atom(display, c"_NET_WORKAREA".as_ptr(), 0),
                0,
                4,
                0,
                CARDINAL,
                &mut kind,
                &mut format,
                &mut count,
                &mut left,
                &mut data,
            );
            // No window manager that says: the whole monitor.
            let mut area = monitor;
            if !data.is_null() {
                if format == 32 && count == 4 {
                    // Xlib hands out 32-bit items as longs.
                    let v = std::slice::from_raw_parts(data.cast::<c_long>(), 4);
                    // It spans all monitors; keep to the primary one.
                    area = monitor.intersect(Rect::from_min_size(
                        pos2(v[0] as f32, v[1] as f32),
                        vec2(v[2] as f32, v[3] as f32),
                    ));
                }
                free(data.cast());
            }

            let resources: unsafe extern "C" fn(Display) -> *const c_char =
                *x.get(b"XResourceManagerString\0").ok()?;
            let resources = resources(display);
            let resources = if resources.is_null() {
                String::new()
            } else {
                CStr::from_ptr(resources).to_string_lossy().into_owned()
            };
            let scale = scale(
                std::env::var("WAYLAND_DISPLAY").is_ok_and(|v| !v.is_empty()),
                std::env::var("WINIT_X11_SCALE_FACTOR").ok().as_deref(),
                &resources,
                monitor.size(),
                mm,
            );
            Some(Rect::from_min_max(
                (area.min.to_vec2() / scale).to_pos2(),
                (area.max.to_vec2() / scale).to_pos2(),
            ))
        }
    }

    // ponytail: winit 0.30 reads XSETTINGS before Xft.dpi; desktops set both to
    // the same value. Read XSETTINGS too if one proves not to.
    /// The factor winit will use.
    pub(super) fn scale(
        wayland: bool,
        forced: Option<&str>,
        resources: &str,
        pixels: egui::Vec2,
        mm: egui::Vec2,
    ) -> f32 {
        // Under Wayland, XWayland already counts in logical pixels.
        if wayland {
            return 1.0;
        }
        let xft = resources
            .lines()
            .find_map(|line| line.strip_prefix("Xft.dpi:"));
        let factor = forced
            .and_then(|v| v.parse().ok())
            .or_else(|| Some(xft?.trim().parse::<f32>().ok()? / 96.0))
            .unwrap_or_else(|| {
                // Virtual screens report no size.
                if mm.x <= 0.0 || mm.y <= 0.0 {
                    return 1.0;
                }
                let per_mm = (pixels.x * pixels.y / (mm.x * mm.y)).sqrt();
                ((per_mm * 12.0 * 25.4 / 96.0).round() / 12.0).max(1.0)
            });
        if factor.is_finite() && factor > 0.0 && factor <= 20.0 {
            factor
        } else {
            1.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    fn frame() -> Frame {
        Frame {
            left_top: vec2(8.0, 31.0),
            right_bottom: vec2(8.0, 8.0),
        }
    }

    fn placed(screen: Vec2, taskbar: f32) -> (Pos2, Vec2) {
        let area = Rect::from_min_size(Pos2::ZERO, screen - vec2(0.0, taskbar));
        let size = vec2(920.0, 900.0);
        let centred = Rect::from_min_size(((screen - size) / 2.0).to_pos2(), size);
        let (position, size) = fit(centred, &frame(), area);
        let outer = Rect::from_min_max(
            position,
            position + size + frame().left_top + vec2(8.0, 8.0),
        );
        assert!(area.contains_rect(outer), "{outer:?} outside {area:?}");
        (position, size)
    }

    #[test]
    fn start_window() {
        // Room enough: the size is kept.
        assert_eq!(placed(vec2(1920.0, 1080.0), 48.0).1, vec2(920.0, 900.0));
        assert_eq!(placed(vec2(1366.0, 768.0), 48.0).1, vec2(920.0, 681.0));
        assert_eq!(placed(vec2(1024.0, 768.0), 48.0).1, vec2(920.0, 681.0));
        // 1920 x 1080 at 200 %.
        assert_eq!(placed(vec2(960.0, 540.0), 48.0).1, vec2(920.0, 453.0));
        assert_eq!(placed(vec2(800.0, 600.0), 40.0).1, vec2(784.0, 521.0));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn x11_scale() {
        let (px, mm) = (vec2(1366.0, 768.0), vec2(309.0, 174.0));
        assert_eq!(x11::scale(true, Some("2"), "", px, mm), 1.0);
        assert_eq!(x11::scale(false, Some("2"), "Xft.dpi:\t120", px, mm), 2.0);
        assert_eq!(
            x11::scale(false, None, "a: 1\nXft.dpi:\t120\n", px, mm),
            1.25
        );
        assert!((x11::scale(false, None, "", px, mm) - 14.0 / 12.0).abs() < 1e-6);
    }
}
