//! The pill's glass: the screen under a rectangle (windows left out of capture are not in it), at a quarter of the
//! size, blurred and tinted. Made at quarter size: the same soft look for a sixteenth of the work. Reading the screen
//! waits for its next refresh (~17 ms at 60 Hz) but costs little CPU (~6 % of one core at 60 pictures a second).

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC,
    SRCCOPY, SelectObject,
};

/// Box blur radius at quarter size, run twice (≈ an 8 px soft blur at full size).
const BLUR: usize = 2;

/// RGBA pixels of a picture `w` × `h`.
pub struct Picture {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// The screen rectangle `r` (physical pixels), blurred, `tint` (0xRRGGBB) laid over it with `share` (0..1).
pub fn grab(r: RECT, tint: u32, share: f32) -> Option<Picture> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w < 4 || h < 4 {
        return None;
    }
    let mut px = vec![0u8; (w * h * 4) as usize];
    // SAFETY: plain GDI calls; every handle is released below.
    let ok = unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp.into());
        let blit = BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY).is_ok();
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let lines = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
        SelectObject(dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        blit && lines == h
    };
    ok.then(|| soften(&px, w as usize, h as usize, tint, share))
}

/// BGRA screen pixels → quarter size, blurred, tinted RGBA.
pub fn soften(bgra: &[u8], w: usize, h: usize, tint: u32, share: f32) -> Picture {
    let (qw, qh) = ((w / 4).max(1), (h / 4).max(1));
    let mut q = vec![[0f32; 3]; qw * qh];
    for y in 0..qh {
        for x in 0..qw {
            let mut s = [0f32; 3];
            let mut n = 0.0;
            for dy in 0..4 {
                for dx in 0..4 {
                    let (sx, sy) = (x * 4 + dx, y * 4 + dy);
                    if sx < w && sy < h {
                        let i = (sy * w + sx) * 4;
                        s[0] += bgra[i + 2] as f32;
                        s[1] += bgra[i + 1] as f32;
                        s[2] += bgra[i] as f32;
                        n += 1.0;
                    }
                }
            }
            q[y * qw + x] = [s[0] / n, s[1] / n, s[2] / n];
        }
    }
    for _ in 0..2 {
        let src = q.clone();
        for y in 0..qh {
            for x in 0..qw {
                let mut s = [0f32; 3];
                let mut n = 0.0;
                for yy in y.saturating_sub(BLUR)..(y + BLUR + 1).min(qh) {
                    for xx in x.saturating_sub(BLUR)..(x + BLUR + 1).min(qw) {
                        let p = src[yy * qw + xx];
                        s[0] += p[0];
                        s[1] += p[1];
                        s[2] += p[2];
                        n += 1.0;
                    }
                }
                q[y * qw + x] = [s[0] / n, s[1] / n, s[2] / n];
            }
        }
    }
    let t = [(tint >> 16 & 0xFF) as f32, (tint >> 8 & 0xFF) as f32, (tint & 0xFF) as f32];
    let mut rgba = Vec::with_capacity(qw * qh * 4);
    for p in &q {
        for k in 0..3 {
            rgba.push((p[k] * (1.0 - share) + t[k] * share).round() as u8);
        }
        rgba.push(255);
    }
    Picture { w: qw as u32, h: qh as u32, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_size_tinted() {
        // white screen, black tint at half: mid grey
        let px = vec![255u8; 16 * 8 * 4];
        let p = soften(&px, 16, 8, 0x000000, 0.5);
        assert_eq!((p.w, p.h), (4, 2));
        assert!(p.rgba.chunks(4).all(|c| c[0] == 128 && c[1] == 128 && c[2] == 128 && c[3] == 255), "{:?}", &p.rgba[..8]);
    }

    #[test]
    fn channels_come_out_as_rgb() {
        // a blue screen (BGRA 255,0,0) stays blue
        let px: Vec<u8> = (0..8 * 8).flat_map(|_| [255, 0, 0, 255]).collect();
        let p = soften(&px, 8, 8, 0, 0.0);
        assert_eq!(&p.rgba[..4], &[0, 0, 255, 255]);
    }
}
