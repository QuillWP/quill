//! Image I/O decodes JPEGs and makes bounded previews from the original bytes.

use objc2_core_foundation::{
    CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect,
};
use objc2_core_graphics::{
    CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use std::ffi::c_void;
use std::ptr::NonNull;

use super::MAX_DECODED_PICTURE_PIXELS;

type Dictionary = CFDictionary<CFString, CFType>;

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C-unwind" {
    static kCGImagePropertyPixelWidth: &'static CFString;
    static kCGImagePropertyPixelHeight: &'static CFString;
    static kCGImageSourceCreateThumbnailFromImageAlways: &'static CFString;
    static kCGImageSourceThumbnailMaxPixelSize: &'static CFString;

    fn CGImageSourceCreateWithData(
        data: &CFData,
        options: Option<&Dictionary>,
    ) -> Option<NonNull<CFType>>;
    fn CGImageSourceGetType(source: &CFType) -> Option<NonNull<CFString>>;
    fn CGImageSourceCopyPropertiesAtIndex(
        source: &CFType,
        index: usize,
        options: Option<&Dictionary>,
    ) -> Option<NonNull<Dictionary>>;
    fn CGImageSourceCreateImageAtIndex(
        source: &CFType,
        index: usize,
        options: Option<&Dictionary>,
    ) -> Option<NonNull<CGImage>>;
    fn CGImageSourceCreateThumbnailAtIndex(
        source: &CFType,
        index: usize,
        options: Option<&Dictionary>,
    ) -> Option<NonNull<CGImage>>;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C-unwind" {
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        color_space: &CGColorSpace,
        bitmap_info: u32,
    ) -> Option<NonNull<CGContext>>;
}

const MAX_JPEG_EDGE: u32 = 32_000;

pub(super) fn decode(data: &[u8], max_edge: Option<u32>) -> Option<(u32, u32, Vec<u8>)> {
    if !data.starts_with(b"\xff\xd8") {
        return None;
    }

    let data = CFData::from_bytes(data);
    // SAFETY: The Image I/O Create and Copy functions return retained
    // objects. GetType's result is borrowed from the live image source.
    let image = unsafe {
        let source = CFRetained::from_raw(CGImageSourceCreateWithData(&data, None)?);
        if CGImageSourceGetType(&source)?.as_ref() != &*CFString::from_str("public.jpeg") {
            return None;
        }
        let properties =
            CFRetained::from_raw(CGImageSourceCopyPropertiesAtIndex(&source, 0, None)?);
        let dimension = |key| {
            let value = properties.get(key)?.downcast::<CFNumber>().ok()?;
            u32::try_from(value.as_i64()?).ok()
        };
        let w = dimension(kCGImagePropertyPixelWidth)?;
        let h = dimension(kCGImagePropertyPixelHeight)?;
        checked_pixel_count(w, h)?;

        let image = if let Some(edge) = max_edge.filter(|&edge| w.max(h) > edge) {
            let size = CFNumber::new_i64(i64::from(edge));
            let options = Dictionary::from_slices(
                &[
                    kCGImageSourceCreateThumbnailFromImageAlways,
                    kCGImageSourceThumbnailMaxPixelSize,
                ],
                &[CFBoolean::new(true).as_ref(), size.as_ref()],
            );
            // Keep the JPEG's stored orientation, which also governs layout
            // and direct embedding in PDFs.
            CGImageSourceCreateThumbnailAtIndex(&source, 0, Some(&options))?
        } else {
            CGImageSourceCreateImageAtIndex(&source, 0, None)?
        };
        CFRetained::from_raw(image)
    };

    let w = u32::try_from(CGImage::width(Some(&image))).ok()?;
    let h = u32::try_from(CGImage::height(Some(&image))).ok()?;
    let pixels = checked_pixel_count(w, h)?;
    if max_edge.is_some_and(|edge| w.max(h) > edge) {
        return None;
    }
    let mut rgba = vec![0; pixels * 4];
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let bitmap_info = CGImageByteOrderInfo::Order32Big.0 | CGImageAlphaInfo::PremultipliedLast.0;
    // SAFETY: The buffer has height * bytes_per_row bytes and remains owned
    // by this function. Release the context before returning the buffer.
    let context = unsafe {
        CFRetained::from_raw(CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            w as usize,
            h as usize,
            8,
            w as usize * 4,
            &space,
            bitmap_info,
        )?)
    };
    CGContext::draw_image(
        Some(&context),
        CGRect::new(
            objc2_core_foundation::CGPoint::ZERO,
            objc2_core_foundation::CGSize::new(f64::from(w), f64::from(h)),
        ),
        Some(&image),
    );
    drop(context);
    // JPEG is opaque, so premultiplied RGBA is also straight RGBA.
    Some((w, h, rgba))
}

fn checked_pixel_count(w: u32, h: u32) -> Option<usize> {
    let pixels = u64::from(w) * u64::from(h);
    (w.max(h) <= MAX_JPEG_EDGE && (1..=MAX_DECODED_PICTURE_PIXELS).contains(&pixels))
        .then_some(pixels as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JPEG: &[u8] = include_bytes!("../../../../assets/quill-about.jpg");

    #[test]
    fn jpeg_decodes_to_opaque_rgba_in_stored_row_order() {
        let (w, h, rgba) = decode(JPEG, None).unwrap();
        assert_eq!((w, h), (640, 640));
        let pixel = |x: usize, y: usize| {
            let offset = (y * w as usize + x) * 4;
            &rgba[offset..offset + 4]
        };
        for (y, expected) in [(100, [104, 63, 45, 255]), (540, [252, 188, 98, 255])] {
            let actual = pixel(200, y);
            assert_eq!(actual[3], 255);
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(&a, b)| a.abs_diff(b) <= 5),
                "{actual:?}"
            );
        }
    }

    #[test]
    fn thumbnails_obey_the_size_limit_and_reject_oversized_originals() {
        let (w, h, rgba) = decode(JPEG, Some(160)).unwrap();
        assert_eq!((w, h, rgba.len()), (160, 160, 160 * 160 * 4));
        assert!(rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
        assert!(decode(b"\xff\xd8invalid jpeg", None).is_none());

        let mut huge = JPEG.to_vec();
        let frame = huge
            .windows(2)
            .position(|bytes| bytes == [0xff, 0xc0])
            .unwrap();
        // Leave a valid frame header but advertise more than the pixel budget.
        huge[frame + 5..frame + 9].copy_from_slice(&[0x20, 0x00, 0x20, 0x00]);
        assert!(decode(&huge, None).is_none());
        assert!(decode(&huge, Some(160)).is_none());
    }
}
