//! Icons as plain pixels (alt-tab `icons.rs`).
#![allow(unsafe_code)]

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::HPALETTE;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapUseAlpha, WICConvertBitmapSource,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHDefExtractIconW, SHGSI_ICONLOCATION,
    SHGetStockIconInfo, SHSTOCKICONINFO, SIID_APPLICATION, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, HICON, ICON_BIG, ICON_SMALL2, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_GETICON,
};
use windows::core::{HSTRING, Owned, PCWSTR, Result};

use super::com::Com;
use super::{raw, size_u32};
use crate::{Icon, Unsupported, WindowId};

/// How long to wait for one window to answer.
const CALL_LIMIT: Duration = Duration::from_millis(20);
/// Larger icons are left out, so a strange icon can't use lots of memory.
const MAX_SIDE: u32 = 1024;
/// The largest Windows 10 has: a 48 pixel picture in the middle of 66 clear ones.
const MAX_APP_SIDE: u16 = 48;
/// Alpha up to this can't be seen.
const FAINT: u8 = 16;

/// Asks the window, then its class.
pub(crate) fn window_icon(
    window: WindowId,
    budget: &mut Duration,
) -> std::result::Result<Option<Icon>, Unsupported> {
    for kind in [ICON_BIG, ICON_SMALL2] {
        if budget.is_zero() {
            break;
        }
        let limit = (*budget).min(CALL_LIMIT).as_millis();
        let (start, mut icon) = (Instant::now(), 0);
        // SAFETY: the result pointer is a live local. This gives up on a hung window.
        let answered = unsafe {
            SendMessageTimeoutW(
                raw(window),
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                u32::try_from(limit).unwrap_or(0),
                Some(&raw mut icon),
            )
        };
        *budget = budget.saturating_sub(start.elapsed());
        if answered.0 == 0 {
            break; // It's hung or slow, so don't wait for it again.
        }
        // The window owns the icon.
        if let Some(image) = to_icon(HICON(icon as _)) {
            return Ok(Some(image));
        }
    }
    Ok([GCLP_HICON, GCLP_HICONSM].into_iter().find_map(|index| {
        // SAFETY: a plain query; a closed window gives 0. The class owns the icon.
        let icon = unsafe { GetClassLongPtrW(raw(window), index) };
        to_icon(HICON(icon as _))
    }))
}

/// Only packaged apps' ids have a "!".
pub(crate) fn app_icon(id: &str, side: u16) -> std::result::Result<Option<Icon>, Unsupported> {
    Ok(id.contains('!').then(|| packaged_icon(id, side)).flatten())
}

fn packaged_icon(id: &str, side: u16) -> Option<Icon> {
    // First, so that it's dropped last.
    let _com = Com::any().ok()?;
    let side = side.min(MAX_APP_SIDE);
    let name = HSTRING::from(format!(r"shell:AppsFolder\{id}"));
    // SAFETY: `_com` keeps COM on this thread, and `name` is a live string.
    let item: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(&name, None) }.ok()?;
    // The clear margin is up to 3/11 of what the shell gives: ask for the largest that fits without it.
    (side..=side * 11 / 8).rev().find_map(|ask| {
        let size = SIZE {
            cx: ask.into(),
            cy: ask.into(),
        };
        // `SIIGBF_ICONONLY` would put the picture on a tile of the accent colour.
        // SAFETY: `item` is a live interface.
        let bitmap = unsafe { item.GetImage(size, SIIGBF_RESIZETOFIT) }.ok()?;
        // SAFETY: the call made the bitmap for us to delete, and nothing else does.
        let bitmap = unsafe { Owned::new(bitmap) };
        // The docs say premultiplied alpha, but without the tile it is straight.
        // SAFETY: the bitmap is live, and WIC copies it.
        let icon = pixels(|wic| unsafe {
            wic.CreateBitmapFromHBITMAP(*bitmap, HPALETTE::default(), WICBitmapUseAlpha)
        })?;
        without_margin(&icon).filter(|icon| icon.width.max(icon.height) <= side.into())
    })
}

/// Cuts the same clear margin off every side, so the picture stays centred. `None` if all is clear.
/// Scaling leaves faint pixels around the picture, which count as clear.
fn without_margin(icon: &Icon) -> Option<Icon> {
    let (width, height) = (icon.width as usize, icon.height as usize);
    let visible = icon.bgra.as_chunks::<4>().0.iter().enumerate();
    let margin = visible
        .filter(|(_, pixel)| pixel[3] > FAINT)
        .map(|(i, _)| {
            let (x, y) = (i % width, i / width);
            x.min(y).min(width - 1 - x).min(height - 1 - y)
        })
        .min()?;
    let rows = icon.bgra.chunks_exact(width * 4);
    Some(Icon {
        width: icon.width - 2 * margin as u32,
        height: icon.height - 2 * margin as u32,
        bgra: rows
            .skip(margin)
            .take(height - 2 * margin)
            .flat_map(|row| &row[margin * 4..(width - margin) * 4])
            .copied()
            .collect(),
    })
}

pub(crate) fn exe_icon(exe: &Path, side: u16) -> std::result::Result<Option<Icon>, Unsupported> {
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    Ok(extracted(&path, 0, side))
}

/// An icon inside the file at `path`, which must end in a NUL.
fn extracted(path: &[u16], index: i32, side: u16) -> Option<Icon> {
    if path.last() != Some(&0) {
        return None;
    }
    let mut icon = HICON::default();
    // SAFETY: `path` ends in a NUL and `icon` is a live local.
    let done = unsafe {
        SHDefExtractIconW(
            PCWSTR(path.as_ptr()),
            index,
            0,
            Some(&raw mut icon),
            None,
            u32::from(side),
        )
    };
    if done.is_err() || icon.is_invalid() {
        return None;
    }
    // SAFETY: the call made the icon for us to destroy, and nothing else does.
    let icon = unsafe { Owned::new(icon) };
    to_icon(*icon)
}

pub(crate) fn default_icon(side: u16) -> std::result::Result<Option<Icon>, Unsupported> {
    let mut info = SHSTOCKICONINFO {
        cbSize: size_u32::<SHSTOCKICONINFO>(),
        ..Default::default()
    };
    // SAFETY: `info` is a live local that says its size.
    let found = unsafe { SHGetStockIconInfo(SIID_APPLICATION, SHGSI_ICONLOCATION, &raw mut info) };
    Ok(found
        .ok()
        .and_then(|()| extracted(&info.szPath, info.iIcon, side)))
}

fn to_icon(icon: HICON) -> Option<Icon> {
    if icon.is_invalid() {
        return None;
    }
    // SAFETY: WIC copies the icon, and fails on one that is gone.
    pixels(|wic| unsafe { wic.CreateBitmapFromHICON(icon) })
}

/// The bitmap's pixels, which WIC gives as BGRA with straight alpha.
fn pixels(bitmap: impl FnOnce(&IWICImagingFactory) -> Result<IWICBitmap>) -> Option<Icon> {
    // First, so that it's dropped last.
    let _com = Com::any().ok()?;
    // SAFETY: `_com` keeps COM on this thread.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let bitmap = bitmap(&wic).ok()?;
    // SAFETY: `bitmap` is a live interface, and the format is a static the call only reads.
    let source = unsafe { WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &bitmap) }.ok()?;
    let (mut width, mut height) = (0, 0);
    // SAFETY: both pointers are live locals.
    unsafe { source.GetSize(&raw mut width, &raw mut height) }.ok()?;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return None;
    }
    let mut bgra = vec![0; (width * height * 4) as usize];
    // SAFETY: the buffer holds `height` rows of `width * 4` bytes; no rectangle means all of it.
    unsafe { source.CopyPixels(std::ptr::null(), width * 4, &mut bgra) }.ok()?;
    Some(Icon {
        width,
        height,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Gdi::CreateBitmap;
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};

    use super::*;

    #[test]
    fn margins_are_cut_evenly() {
        // 5x5, with pixels at (1, 2) and (2, 2), and one at (0, 0) too faint to count.
        let mut bgra = vec![0; 5 * 5 * 4];
        bgra[(2 * 5 + 1) * 4 + 3] = 255;
        bgra[(2 * 5 + 2) * 4 + 3] = FAINT + 1;
        bgra[3] = FAINT;
        let icon = |side, bgra| Icon {
            width: side,
            height: side,
            bgra,
        };
        let cut = without_margin(&icon(5, bgra)).unwrap();
        assert_eq!((cut.width, cut.height), (3, 3));
        let alphas: Vec<u8> = cut.bgra.iter().skip(3).step_by(4).copied().collect();
        assert_eq!(alphas, [0, 0, 0, 255, FAINT + 1, 0, 0, 0, 0]);
        assert_eq!(without_margin(&cut), Some(cut));
        assert_eq!(without_margin(&icon(2, vec![0; 16])), None);
    }

    /// A half-transparent red pixel and a clear one.
    #[test]
    fn icons_keep_colour_and_straight_alpha() {
        let pixels: [u8; 8] = [0, 0, 255, 128, 0, 0, 0, 0];
        // SAFETY: the buffer holds the 2x1 32-bit pixels asked for.
        let colour = unsafe { CreateBitmap(2, 1, 1, 32, Some(pixels.as_ptr().cast())) };
        // SAFETY: the buffer holds the 2x1 1-bit pixels asked for, in rows of 2 bytes.
        let mask = unsafe { CreateBitmap(2, 1, 1, 1, Some([0u8; 4].as_ptr().cast())) };
        // SAFETY: made above, and deleted only by this.
        let colour = unsafe { Owned::new(colour) };
        // SAFETY: made above, and deleted only by this.
        let mask = unsafe { Owned::new(mask) };
        let info = ICONINFO {
            fIcon: true.into(),
            hbmMask: *mask,
            hbmColor: *colour,
            ..Default::default()
        };
        // SAFETY: both bitmaps are live, and the icon copies them.
        let icon = unsafe { CreateIconIndirect(&raw const info) }.unwrap();
        // SAFETY: made above, and destroyed only by this.
        let icon = unsafe { Owned::new(icon) };
        let icon = to_icon(*icon).unwrap();
        assert_eq!((icon.width, icon.height), (2, 1));
        assert_eq!(icon.bgra, pixels);
    }
}
