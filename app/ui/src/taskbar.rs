//! The unread count on the taskbar button. Drawn by hand, because Windows only takes a small picture.

use raw_window_handle::RawWindowHandle;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, HWND_BOTTOM, ICONINFO, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
use windows::core::{HSTRING, Result};

const SIZE: usize = 32;

/// 3 by 5 dots each, one number per row of dots. The last one is a plus sign, for "9+".
const DIGITS: [[u8; 5]; 11] = [
    [7, 5, 5, 5, 7], [2, 6, 2, 2, 7], [7, 1, 7, 4, 7], [7, 1, 7, 1, 7], [5, 5, 7, 1, 1], [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7], [7, 1, 2, 2, 2], [7, 5, 7, 5, 7], [7, 5, 7, 1, 7], [0, 2, 7, 2, 0],
];

/// A red disc with the count, as blue, green, red and alpha bytes.
fn picture(count: i64) -> Vec<u8> {
    let signs: &[usize] = if count > 9 { &[9, 10] } else { &[count.max(0) as usize] };
    let dot = if signs.len() == 1 { 4 } else { 3 };
    let (wide, high) = (dot * (signs.len() * 4 - 1), dot * 5);
    let (left, top) = ((SIZE - wide) / 2, (SIZE - high) / 2);
    let mut out = vec![0; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let middle = SIZE as f32 / 2.;
            let away = ((x as f32 + 0.5 - middle).powi(2) + (y as f32 + 0.5 - middle).powi(2)).sqrt();
            let inside = (middle - away).clamp(0., 1.);
            let lit = x >= left && x < left + wide && y >= top && y < top + high && {
                let (column, row) = ((x - left) / dot, (y - top) / dot);
                column % 4 < 3 && DIGITS[signs[column / 4]][row] >> (2 - column % 4) & 1 == 1
            };
            let color = if lit { [255., 255., 255.] } else { [44., 44., 214.] };
            for (i, c) in color.into_iter().enumerate() {
                out[(y * SIZE + x) * 4 + i] = (c * inside) as u8;
            }
            out[(y * SIZE + x) * 4 + 3] = (255. * inside) as u8;
        }
    }
    out
}

fn icon(count: i64) -> Result<HICON> {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: SIZE as i32, biHeight: -(SIZE as i32), // top row first
        biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default()
    };
    let picture = picture(count);
    // SAFETY: the bitmap holds exactly SIZE * SIZE * 4 bytes, and both bitmaps are deleted after Windows copied them.
    unsafe {
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0)?;
        std::ptr::copy_nonoverlapping(picture.as_ptr(), bits.cast(), picture.len());
        let mask = CreateBitmap(SIZE as i32, SIZE as i32, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: color, ..Default::default() });
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

/// Behind every other window, for tests.
pub fn to_the_back(window: &gpui_kit::Window) {
    if let Ok(RawWindowHandle::Win32(h)) = raw_window_handle::HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        // SAFETY: a plain call. Asynchronous, so that Windows doesn't call back into an update.
        let _ = unsafe { SetWindowPos(HWND(h.hwnd.get() as *mut _), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
    }
}

/// Call this outside of any app update: Windows may handle other window messages meanwhile.
pub fn show_count(window: isize, count: i64) -> Result<()> {
    // SAFETY: plain calls on the window's own thread. A window that is gone only makes them fail.
    unsafe {
        let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
        list.HrInit()?;
        let window = HWND(window as *mut _);
        if count <= 0 {
            return list.SetOverlayIcon(window, HICON::default(), None);
        }
        let icon = icon(count)?;
        let shown = list.SetOverlayIcon(window, icon, &HSTRING::from(format!("{count} unread")));
        let _ = DestroyIcon(icon);
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_the_number_in_a_disc() {
        let one = picture(1);
        let at = |p: &[u8], x: usize, y: usize| <[u8; 4]>::try_from(&p[(y * SIZE + x) * 4..][..4]).unwrap();
        assert_eq!(at(&one, 0, 0), [0, 0, 0, 0], "corners are clear");
        assert_eq!(at(&one, 16, 16), [255, 255, 255, 255], "the stem of the 1");
        assert_eq!(at(&one, 3, 16), [44, 44, 214, 255]);
        assert!(picture(10) == picture(250) && picture(9) != picture(10));
        assert!(icon(7).is_ok());
    }
}
