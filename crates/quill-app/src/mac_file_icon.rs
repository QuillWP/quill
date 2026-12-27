//! The Finder's icon for a kind of file, as pixels Quill's canvas can draw.
//! The start window shows one beside each recent document.

use objc2::rc::autoreleasepool;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use quill_base::image::Decoded;

/// The icon the system shows for files ending in `extension` (the app that
/// opens them chooses it, so .docx shows Word's icon when Word is
/// installed), drawn `pixels` square. Asking by extension, not by file,
/// never touches the file, so a document on a disk that is gone costs
/// nothing to show.
pub fn icon_for_extension(extension: &str, pixels: u32) -> Option<Decoded> {
    let side = pixels.clamp(1, 512) as isize;
    autoreleasepool(|_| {
        let text = NSString::from_str(extension);
        let color_space = NSString::from_str("NSDeviceRGBColorSpace");
        // SAFETY: every object is checked for nil before use; the bitmap's
        // buffer is `side` x `side` RGBA bytes, which is what is read back.
        unsafe {
            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let image: *mut AnyObject = msg_send![workspace, iconForFileType: &*text];
            if image.is_null() {
                return None;
            }
            let rep: *mut AnyObject = msg_send![class!(NSBitmapImageRep), alloc];
            let rep: *mut AnyObject = msg_send![rep,
                initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>()
                pixelsWide: side
                pixelsHigh: side
                bitsPerSample: 8isize
                samplesPerPixel: 4isize
                hasAlpha: true
                isPlanar: false
                colorSpaceName: &*color_space
                bytesPerRow: side * 4
                bitsPerPixel: 32isize];
            if rep.is_null() {
                return None;
            }
            let context: *mut AnyObject = msg_send![
                class!(NSGraphicsContext),
                graphicsContextWithBitmapImageRep: rep
            ];
            if context.is_null() {
                let _: () = msg_send![rep, release];
                return None;
            }
            let _: () = msg_send![class!(NSGraphicsContext), saveGraphicsState];
            let _: () = msg_send![class!(NSGraphicsContext), setCurrentContext: context];
            let size = side as f64;
            let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(size, size));
            let zero = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
            // NSCompositingOperationSourceOver.
            let _: () = msg_send![image,
                drawInRect: rect
                fromRect: zero
                operation: 2usize
                fraction: 1.0f64];
            let _: () = msg_send![context, flushGraphics];
            let _: () = msg_send![class!(NSGraphicsContext), restoreGraphicsState];
            let data: *const u8 = msg_send![rep, bitmapData];
            let icon = (!data.is_null()).then(|| {
                let bytes = std::slice::from_raw_parts(data, (side * side * 4) as usize);
                // The bitmap holds premultiplied RGBA, as Decoded does.
                let px = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| {
                        (u32::from(p[3]) << 24)
                            | (u32::from(p[0]) << 16)
                            | (u32::from(p[1]) << 8)
                            | u32::from(p[2])
                    })
                    .collect();
                Decoded {
                    w: side as u32,
                    h: side as u32,
                    px,
                }
            });
            let _: () = msg_send![rep, release];
            icon
        }
    })
}
