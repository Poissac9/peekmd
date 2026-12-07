//! Put a picture on the Windows clipboard in the two forms apps read: `CF_DIB` (Paint, Word,
//! Office) and the registered "PNG" format (browsers, chat apps; keeps transparency).

/// `rgba`: top-down RGBA rows of a `w`×`h` image; `png`: the same picture encoded as PNG.
#[cfg(windows)]
pub fn set_image(w: u32, h: u32, rgba: &[u8], png: &[u8]) -> Result<(), String> {
    use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW};
    use windows::Win32::System::Ole::CF_DIB;
    if rgba.len() < (w as usize) * (h as usize) * 4 {
        return Err("image buffer too small".into());
    }
    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w as i32,
        biHeight: h as i32, // bottom-up
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: w * h * 4,
        ..Default::default()
    };
    let mut dib = Vec::with_capacity(std::mem::size_of::<BITMAPINFOHEADER>() + rgba.len());
    // SAFETY: BITMAPINFOHEADER is plain old data
    dib.extend_from_slice(unsafe { std::slice::from_raw_parts(&header as *const _ as *const u8, std::mem::size_of::<BITMAPINFOHEADER>()) });
    let row = w as usize * 4;
    for y in (0..h as usize).rev() {
        for p in rgba[y * row..(y + 1) * row].chunks_exact(4) {
            // most DIB readers ignore alpha: composite onto white so transparent parts stay light
            let a = p[3] as u32;
            let over = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
            dib.extend_from_slice(&[over(p[2]), over(p[1]), over(p[0]), 255]);
        }
    }
    unsafe {
        OpenClipboard(None).map_err(|e| e.to_string())?;
        let r = (|| {
            EmptyClipboard().map_err(|e| e.to_string())?;
            put(CF_DIB.0 as u32, &dib)?;
            let fmt = RegisterClipboardFormatW(windows::core::w!("PNG"));
            if fmt != 0 && !png.is_empty() {
                put(fmt, png)?;
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        r
    }
}

#[cfg(windows)]
unsafe fn put(format: u32, data: &[u8]) -> Result<(), String> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::SetClipboardData;
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    unsafe {
        let hg = GlobalAlloc(GMEM_MOVEABLE, data.len()).map_err(|e| e.to_string())?;
        let p = GlobalLock(hg) as *mut u8;
        if p.is_null() {
            return Err("GlobalLock failed".into());
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        let _ = GlobalUnlock(hg);
        // the clipboard owns the memory from here on
        SetClipboardData(format, Some(HANDLE(hg.0))).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_image(_: u32, _: u32, _: &[u8], _: &[u8]) -> Result<(), String> {
    Err("only supported on Windows".into())
}
