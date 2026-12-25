//! The OS's icons as GPUI images.

use std::sync::Arc;

use beals_platform::Icon;
use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};

/// `icon` as an image for `img`, without copying its pixels. `None` if it is empty, or its pixels don't fit its
/// size.
///
/// GPUI keeps an image it has drawn until `App::drop_image`, so keep and reuse what this gives, such as in an
/// [`IconCache`](crate::IconCache).
#[must_use]
pub fn icon_image(icon: Icon) -> Option<Arc<RenderImage>> {
    if icon.width == 0 || icon.height == 0 {
        return None;
    }
    // `RenderImage` holds BGRA in the RGBA type, as `Icon` does.
    let pixels = RgbaImage::from_raw(icon.width, icon.height, icon.bgra)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

#[cfg(test)]
mod tests {
    use beals_platform::Icon;
    use gpui_kit::size;

    use super::icon_image;

    #[test]
    fn an_image_has_the_icons_pixels() {
        let bgra = vec![0, 0, 255, 128, 0, 0, 0, 0];
        let icon = |width, height, bgra: &[u8]| Icon {
            width,
            height,
            bgra: bgra.to_vec(),
        };
        let image = icon_image(icon(2, 1, &bgra)).unwrap();
        assert_eq!(image.size(0), size(2.into(), 1.into()));
        assert_eq!(image.as_bytes(0), Some(&bgra[..]));
        assert!(icon_image(icon(0, 0, &[])).is_none());
        assert!(icon_image(icon(2, 2, &bgra)).is_none(), "too few pixels");
    }
}
