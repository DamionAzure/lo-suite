//! A see-through window on Windows, without the graphics card: a "layered window" whose picture, alpha and all,
//! is handed to the system with `UpdateLayeredWindow`. Pixels with no alpha also let clicks through to whatever
//! is behind.
//!
//! This works whatever the graphics driver can do, which a see-through swapchain does not (some drivers say they
//! can and Windows then shows a white box).

use std::{io, ptr};

use windows_sys::Win32::{
    Foundation::{HWND, POINT, SIZE},
    Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
        CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject,
    },
    UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongW, SetWindowLongW, ULW_ALPHA, UpdateLayeredWindow, WS_EX_LAYERED,
    },
};

/// A bitmap in memory the size of the window, selected into its own device context.
struct Bitmap {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u32,
    size: (u32, u32),
}

impl Bitmap {
    fn new(width: u32, height: u32) -> Result<Bitmap, String> {
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32), // top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB as u32,
            ..unsafe { std::mem::zeroed() }
        };
        // SAFETY: plain GDI calls; every handle is checked and freed in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(0);
            if dc == 0 {
                return Err(format!("no drawing context: {}", io::Error::last_os_error()));
            }
            let mut bits = ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, 0, 0);
            if bitmap == 0 || bits.is_null() {
                DeleteDC(dc);
                return Err(format!("no bitmap of {width}x{height}: {}", io::Error::last_os_error()));
            }
            let previous = SelectObject(dc, bitmap);
            Ok(Bitmap { dc, bitmap, previous, bits: bits.cast(), size: (width, height) })
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: the handles came from `new` and are freed once.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

pub(super) struct Layered {
    hwnd: HWND,
    bitmap: Option<Bitmap>,
}

impl Layered {
    pub fn new(hwnd: HWND) -> Layered {
        Layered { hwnd, bitmap: None }
    }

    /// Make sure the window is still a layered one (changing other window styles can clear it). `true` if it had
    /// to be set again, in which case the picture has to be sent again.
    pub fn ensure(&self) -> bool {
        // SAFETY: reading and writing the style of our own window.
        unsafe {
            let style = GetWindowLongW(self.hwnd, GWL_EXSTYLE);
            if style as u32 & WS_EX_LAYERED != 0 {
                return false;
            }
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED as i32);
            true
        }
    }

    /// Show `pixels` (premultiplied 0xAARRGGBB, top row first) as the whole window.
    pub fn show(&mut self, width: u32, height: u32, pixels: &[u32]) -> Result<(), String> {
        if pixels.len() != width as usize * height as usize {
            return Err("the picture does not match its size".into());
        }
        if self.bitmap.as_ref().is_none_or(|b| b.size != (width, height)) {
            self.bitmap = None;
            self.bitmap = Some(Bitmap::new(width, height)?);
        }
        let Some(b) = &self.bitmap else { return Ok(()) };
        // SAFETY: the bitmap holds exactly `pixels.len()` 32-bit pixels, and the pointers passed live for the call.
        unsafe {
            ptr::copy_nonoverlapping(pixels.as_ptr(), b.bits, pixels.len());
            let size = SIZE { cx: width as i32, cy: height as i32 };
            let from = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            if UpdateLayeredWindow(self.hwnd, 0, ptr::null(), &size, b.dc, &from, 0, &blend, ULW_ALPHA) == 0 {
                return Err(format!("UpdateLayeredWindow failed: {}", io::Error::last_os_error()));
            }
        }
        Ok(())
    }
}
