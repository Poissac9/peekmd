//! Copy of a window's current pixels (used for the blurred backdrop behind the drop overlay).

/// The client area of `hwnd` as top-down BGRA rows: (width, height, pixels). Uses
/// `PrintWindow(PW_RENDERFULLCONTENT)`, which also captures DirectComposition content.
/// Call from a worker thread: it waits for the window's own thread to answer.
#[cfg(windows)]
pub fn window_bgra(hwnd: isize) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    unsafe {
        let hwnd = HWND(hwnd as *mut _);
        let mut rc = RECT::default();
        GetClientRect(hwnd, &mut rc).ok()?;
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        // PW_CLIENTONLY | PW_RENDERFULLCONTENT
        let ok = PrintWindow(hwnd, mem, PRINT_WINDOW_FLAGS(1 | 2)).as_bool();
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let rows = if ok { GetDIBits(mem, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS) } else { 0 };
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if rows != h {
            return None;
        }
        for p in px.chunks_exact_mut(4) {
            p[3] = 255;
        }
        Some((w as u32, h as u32, px))
    }
}

#[cfg(not(windows))]
pub fn window_bgra(_hwnd: isize) -> Option<(u32, u32, Vec<u8>)> {
    None
}

/// Cheap strong blur for a backdrop: box-average down by `factor`, then three 3x3 box passes.
/// The small result is drawn stretched; linear sampling smooths it further.
pub fn blur_down(w: u32, h: u32, px: &[u8], factor: u32) -> (u32, u32, Vec<u8>) {
    let f = factor.max(1);
    let (sw, sh) = ((w / f).max(1), (h / f).max(1));
    let mut small = vec![0u8; (sw * sh * 4) as usize];
    for sy in 0..sh {
        for sx in 0..sw {
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for y in sy * f..((sy + 1) * f).min(h) {
                let row = (y * w) as usize * 4;
                for x in sx * f..((sx + 1) * f).min(w) {
                    let i = row + x as usize * 4;
                    for c in 0..4 {
                        acc[c] += px[i + c] as u32;
                    }
                    n += 1;
                }
            }
            let o = ((sy * sw + sx) * 4) as usize;
            for c in 0..4 {
                small[o + c] = (acc[c] / n.max(1)) as u8;
            }
        }
    }
    for _ in 0..3 {
        let src = small.clone();
        for y in 0..sh as i64 {
            for x in 0..sw as i64 {
                let mut acc = [0u32; 4];
                let mut n = 0;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (xx, yy) = (x + dx, y + dy);
                        if xx < 0 || yy < 0 || xx >= sw as i64 || yy >= sh as i64 {
                            continue;
                        }
                        let i = ((yy * sw as i64 + xx) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += src[i + c] as u32;
                        }
                        n += 1;
                    }
                }
                let o = ((y * sw as i64 + x) * 4) as usize;
                for c in 0..4 {
                    small[o + c] = (acc[c] / n) as u8;
                }
            }
        }
    }
    (sw, sh, small)
}

#[cfg(test)]
mod tests {
    #[test]
    fn blur_down_keeps_flat_color_and_shrinks() {
        let (w, h) = (64, 32);
        let px: Vec<u8> = std::iter::repeat([10u8, 20, 30, 255]).take((w * h) as usize).flatten().collect();
        let (sw, sh, out) = super::blur_down(w, h, &px, 8);
        assert_eq!((sw, sh), (8, 4));
        assert!(out.chunks_exact(4).all(|p| p == [10, 20, 30, 255]));
    }
}
