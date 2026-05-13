//! Phase 3 / T3.1 — Win32 GDI capture port.
//!
//! Source's test ran inline GDI directly (didn't call the production fn).
//! Keep that pattern — it's a smoke test of GDI itself + a sanity check on
//! the production fn's return shape.

#![cfg(all(feature = "windows-only", target_os = "windows"))]

#[test]
fn capture_screen_returns_jpeg_bytes() {
    let result = anti_interview_lib::capture::capture_screen();
    let bytes = result.expect("capture_screen should succeed on Windows");

    // JPEG magic
    assert!(bytes.len() > 1000, "JPEG suspiciously small: {} bytes", bytes.len());
    assert_eq!(bytes[0], 0xFF, "JPEG SOI byte 0");
    assert_eq!(bytes[1], 0xD8, "JPEG SOI byte 1");
}

#[test]
fn raw_gdi_capture_smoke_test() {
    use std::fs;
    unsafe {
        use windows::Win32::Graphics::Gdi::*;
        use windows::Win32::UI::HiDpi::*;
        use windows::Win32::UI::WindowsAndMessaging::*;

        let prev = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE);

        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        assert!(w > 0 && h > 0, "Invalid screen size");

        let hwnd = GetDesktopWindow();
        let hdc = GetDC(hwnd);
        let hdc_mem = CreateCompatibleDC(hdc);
        let hbm = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(hdc_mem, hbm);
        let _ = BitBlt(hdc_mem, 0, 0, w, h, hdc, 0, 0, SRCCOPY);

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: (w * h * 4) as u32,
                ..Default::default()
            },
            ..Default::default()
        };

        let sz = (w as usize) * (h as usize) * 4;
        let mut pixels = vec![0u8; sz];
        let lines = GetDIBits(
            hdc_mem,
            hbm,
            0,
            h as u32,
            Some(pixels.as_mut_ptr() as _),
            &mut bmi,
            DIB_RGB_COLORS,
        );

        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(hwnd, hdc);
        SetThreadDpiAwarenessContext(prev);

        assert_eq!(lines, h, "GetDIBits line count mismatch");

        // Don't assert pixel diversity — automated test runs may capture a
        // locked/blank screen. Production capture_screen_returns_jpeg_bytes
        // covers the end-to-end path; here we only smoke-check the GDI calls.

        for chunk in pixels.chunks_exact_mut(4) {
            chunk.swap(0, 2);
        }

        let img = image::RgbaImage::from_raw(w as u32, h as u32, pixels).unwrap();

        use image::codecs::jpeg::JpegEncoder;
        use std::io::Cursor;
        let mut buf = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img.clone())
            .write_with_encoder(JpegEncoder::new_with_quality(&mut buf, 65))
            .unwrap();
        let jpeg = buf.into_inner();

        assert_eq!(jpeg[0], 0xFF);
        assert_eq!(jpeg[1], 0xD8);
        assert!(jpeg.len() > 10000, "JPEG suspiciously small: {} bytes", jpeg.len());

        let path = std::env::temp_dir().join("anti_interview_capture_test.jpg");
        let _ = fs::write(&path, &jpeg);
    }
}
