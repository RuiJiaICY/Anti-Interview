//! Cross-platform screenshot. Returns JPEG bytes (no base64 wrap; caller
//! does it if needed).
//!
//! Windows: Win32 GDI. HiDPI thread-marked DPI-unaware so SM_CXSCREEN returns
//! logical resolution, then StretchBlt resizes to ≤800px wide.
//!
//! macOS: CoreGraphics CGDisplay capture. Image::resize for downscale to
//! ≤800px. **Requires Screen Recording permission** (System Settings →
//! Privacy & Security → Screen Recording). First call returns desktop-only
//! and the OS prompts the user; app must be restarted after granting.

#[cfg(target_os = "windows")]
pub fn capture_screen() -> Result<Vec<u8>, String> {
    use image::codecs::jpeg::JpegEncoder;
    use image::RgbaImage;
    use std::io::Cursor;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
        ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
    };
    use windows::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetDesktopWindow, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
    };

    unsafe {
        let prev_ctx = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let src_w = GetSystemMetrics(SM_CXSCREEN);
        let src_h = GetSystemMetrics(SM_CYSCREEN);

        if src_w <= 0 || src_h <= 0 {
            SetThreadDpiAwarenessContext(prev_ctx);
            return Err("Failed to get screen dimensions".into());
        }

        let max_w = 1920;
        let (dst_w, dst_h) = if src_w > max_w {
            let ratio = max_w as f64 / src_w as f64;
            (max_w, (src_h as f64 * ratio) as i32)
        } else {
            (src_w, src_h)
        };

        let hwnd = GetDesktopWindow();
        let hdc_screen = GetDC(hwnd);
        if hdc_screen.is_invalid() {
            SetThreadDpiAwarenessContext(prev_ctx);
            return Err("GetDC returned null HDC".into());
        }

        let hdc_mem = CreateCompatibleDC(hdc_screen);
        if hdc_mem.is_invalid() {
            ReleaseDC(hwnd, hdc_screen);
            SetThreadDpiAwarenessContext(prev_ctx);
            return Err("CreateCompatibleDC returned null HDC".into());
        }
        let hbm = CreateCompatibleBitmap(hdc_screen, dst_w, dst_h);
        if hbm.is_invalid() {
            let _ = DeleteDC(hdc_mem);
            ReleaseDC(hwnd, hdc_screen);
            SetThreadDpiAwarenessContext(prev_ctx);
            return Err("CreateCompatibleBitmap returned null HBITMAP".into());
        }
        let old = SelectObject(hdc_mem, hbm);

        SetStretchBltMode(hdc_mem, HALFTONE);

        let _ = StretchBlt(
            hdc_mem, 0, 0, dst_w, dst_h, hdc_screen, 0, 0, src_w, src_h, SRCCOPY,
        );

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: dst_w,
                biHeight: -dst_h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: (dst_w * dst_h * 4) as u32,
                ..Default::default()
            },
            ..Default::default()
        };

        let buf_size = (dst_w as usize) * (dst_h as usize) * 4;
        let mut pixels = vec![0u8; buf_size];
        let lines = GetDIBits(
            hdc_mem,
            hbm,
            0,
            dst_h as u32,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(hwnd, hdc_screen);
        SetThreadDpiAwarenessContext(prev_ctx);

        if lines == 0 {
            return Err("GetDIBits returned 0 lines".into());
        }

        // BGRA → RGBA
        for chunk in pixels.chunks_exact_mut(4) {
            chunk.swap(0, 2);
        }

        let img = RgbaImage::from_raw(dst_w as u32, dst_h as u32, pixels)
            .ok_or("Failed to create image")?;

        let mut buf = Cursor::new(Vec::new());
        let encoder = JpegEncoder::new_with_quality(&mut buf, 85);
        image::DynamicImage::ImageRgba8(img)
            .write_with_encoder(encoder)
            .map_err(|e| format!("JPEG encode error: {}", e))?;

        Ok(buf.into_inner())
    }
}

#[cfg(target_os = "macos")]
pub fn capture_screen() -> Result<Vec<u8>, String> {
    use core_graphics::display::CGDisplay;
    use image::codecs::jpeg::JpegEncoder;
    use image::RgbaImage;
    use std::io::Cursor;

    let display = CGDisplay::main();
    let cg_image = display
        .image()
        .ok_or_else(|| {
            "Failed to capture display (Screen Recording permission required — \
             grant in System Settings → Privacy & Security → Screen Recording, \
             then restart the app)"
                .to_string()
        })?;

    let width = cg_image.width();
    let height = cg_image.height();
    let bytes_per_row = cg_image.bytes_per_row();
    let data = cg_image.data();
    let raw_bytes = data.bytes();

    // BGRA → RGBA, packed without row stride.
    let mut rgba = vec![0u8; width * height * 4];
    for y in 0..height {
        let row_in = y * bytes_per_row;
        let row_out = y * width * 4;
        for x in 0..width {
            let src = row_in + x * 4;
            let dst = row_out + x * 4;
            if src + 3 < raw_bytes.len() {
                rgba[dst] = raw_bytes[src + 2];
                rgba[dst + 1] = raw_bytes[src + 1];
                rgba[dst + 2] = raw_bytes[src];
                rgba[dst + 3] = 255;
            }
        }
    }

    let img = RgbaImage::from_raw(width as u32, height as u32, rgba)
        .ok_or_else(|| "Failed to create image from pixel data".to_string())?;

    let max_w: u32 = 800;
    let img = if (width as u32) > max_w {
        let ratio = max_w as f64 / width as f64;
        let dst_h = (height as f64 * ratio) as u32;
        image::imageops::resize(&img, max_w, dst_h, image::imageops::FilterType::Triangle)
    } else {
        img
    };

    eprintln!(
        "[capture] {}x{} → {}x{} (CGDisplay)",
        width,
        height,
        img.width(),
        img.height()
    );

    let mut buf = Cursor::new(Vec::new());
    let encoder = JpegEncoder::new_with_quality(&mut buf, 60);
    image::DynamicImage::ImageRgba8(img)
        .write_with_encoder(encoder)
        .map_err(|e| format!("JPEG encode error: {}", e))?;

    let bytes = buf.into_inner();
    eprintln!("[capture] JPEG: {} KB", bytes.len() / 1024);
    Ok(bytes)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn capture_screen() -> Result<Vec<u8>, String> {
    Err("Screenshot not supported on this platform".into())
}
