//! Narrow C ABI for synchronous VoxelSplat scene rendering.
//!
//! Buffers returned in [`VsImage`] and [`VsBytes`] are allocated by Rust and
//! must be released with their matching `vs_image_free` or `vs_bytes_free`
//! function. Do not copy the structs, free them with the C allocator, retain
//! their buffers after freeing, or modify their pointer/length fields. Free
//! functions accept null pointers
//! and zero the struct after releasing its buffer, so repeated frees are safe.
//! Output structs must be valid writable pointers and should be zero-initialized
//! before first use. Callers must keep input JSON readable for the duration of
//! each call. Every entry point catches Rust panics before returning to C.

use std::{
    cell::RefCell,
    ffi::c_char,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr, slice,
};

use voxelsplat_contract::Scene;
use voxelsplat_core::{
    png_io,
    render::{DepthRange, Image, depth_range, render_frame, render_passes_with_depth},
    scene::build_voxel_scene,
};

pub const VS_OK: i32 = 0;
pub const VS_INVALID_ARGUMENT: i32 = 1;
pub const VS_JSON_ERROR: i32 = 2;
pub const VS_VALIDATION_ERROR: i32 = 3;
pub const VS_BUILD_ERROR: i32 = 4;
pub const VS_RENDER_ERROR: i32 = 5;
pub const VS_INTERNAL_PANIC: i32 = 99;
pub const VS_ABI_VERSION: u32 = 4;
/// Number of images `vs_render_scene_passes` writes: colour, normal, depth, part ID,
/// emission and specular, in that order.
pub const VS_PASS_COUNT: usize = 6;

#[repr(C)]
#[derive(Debug, Default)]
pub struct VsImage {
    pub width: u32,
    pub height: u32,
    pub rgba: *mut u8,
    pub len: usize,
    /// Pixel position of the scene origin, measured from the top-left corner; it may
    /// lie outside the image. Align animation frames on it.
    pub origin_x: i32,
    pub origin_y: i32,
}

#[repr(C)]
#[derive(Debug, Default)]
pub struct VsBytes {
    pub ptr: *mut u8,
    pub len: usize,
}

thread_local! {
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn clear_error() {
    LAST_ERROR.with(|message| message.borrow_mut().clear());
}

fn set_error(message: String) {
    LAST_ERROR.with(|last| *last.borrow_mut() = message);
}

fn complete<T>(operation: impl FnOnce() -> Result<T, (i32, String)>) -> Result<T, i32> {
    match catch_unwind(AssertUnwindSafe(operation)) {
        Ok(Ok(value)) => {
            clear_error();
            Ok(value)
        }
        Ok(Err((status, message))) => {
            set_error(message);
            Err(status)
        }
        Err(_) => {
            set_error("internal panic in voxelsplat_ffi".to_owned());
            Err(VS_INTERNAL_PANIC)
        }
    }
}

fn json_slice<'a>(json: *const u8, json_len: usize) -> Result<&'a [u8], (i32, String)> {
    if json.is_null() || json_len > isize::MAX as usize {
        return Err((
            VS_INVALID_ARGUMENT,
            "json pointer or length is invalid".to_owned(),
        ));
    }
    // SAFETY: the C caller guarantees a readable range of json_len bytes; null
    // pointers and lengths that cannot fit a Rust slice were rejected above.
    Ok(unsafe { slice::from_raw_parts(json, json_len) })
}

fn parse_scene(json: *const u8, json_len: usize) -> Result<Scene, (i32, String)> {
    let input = json_slice(json, json_len)?;
    serde_json::from_slice(input).map_err(|error| (VS_JSON_ERROR, error.to_string()))
}

fn validate_scene(scene: &Scene) -> Result<(), (i32, String)> {
    scene
        .validate()
        .map_err(|error| (VS_VALIDATION_ERROR, error.to_string()))
}

fn built_scene(scene: &Scene) -> Result<voxelsplat_core::scene::VoxelScene, (i32, String)> {
    build_voxel_scene(scene).map_err(|error| (VS_BUILD_ERROR, error.to_string()))
}

fn vs_image(image: Image, origin: [i32; 2]) -> VsImage {
    let (width, height) = (image.width, image.height);
    let rgba = image.rgba.into_boxed_slice();
    let len = rgba.len();
    VsImage {
        width,
        height,
        rgba: Box::into_raw(rgba).cast::<u8>(),
        len,
        origin_x: origin[0],
        origin_y: origin[1],
    }
}

/// Returns the ABI version, currently 3.
#[unsafe(no_mangle)]
pub extern "C" fn vs_abi_version() -> u32 {
    match catch_unwind(|| VS_ABI_VERSION) {
        Ok(version) => {
            clear_error();
            version
        }
        Err(_) => {
            set_error("internal panic in voxelsplat_ffi".to_owned());
            0
        }
    }
}

/// Returns a static, NUL-terminated crate version string.
#[unsafe(no_mangle)]
pub extern "C" fn vs_version() -> *const c_char {
    static VERSION: &[u8] = concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes();
    match catch_unwind(|| VERSION.as_ptr().cast::<c_char>()) {
        Ok(version) => {
            clear_error();
            version
        }
        Err(_) => {
            set_error("internal panic in voxelsplat_ffi".to_owned());
            ptr::null()
        }
    }
}

/// Parses and validates a scene JSON document.
///
/// # Safety
/// `json` must point to `json_len` readable bytes unless it is null, in which
/// case the function returns `VS_INVALID_ARGUMENT`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vs_validate_scene_json(json: *const u8, json_len: usize) -> i32 {
    complete(|| {
        let scene = parse_scene(json, json_len)?;
        validate_scene(&scene)
    })
    .map_or_else(|status| status, |_| VS_OK)
}

/// Renders a scene to a Rust-owned RGBA buffer.
///
/// # Safety
/// `json` must point to `json_len` readable bytes, and non-null `out` must point
/// to writable `VsImage` storage. Any existing buffer in `out` must be freed
/// before reuse.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vs_render_scene_json(
    json: *const u8,
    json_len: usize,
    out: *mut VsImage,
) -> i32 {
    complete(|| {
        if out.is_null() {
            return Err((
                VS_INVALID_ARGUMENT,
                "output image pointer is null".to_owned(),
            ));
        }
        // SAFETY: the C caller promises writable VsImage storage when out is non-null.
        unsafe { out.write(VsImage::default()) };
        let scene = parse_scene(json, json_len)?;
        validate_scene(&scene)?;
        let voxel_scene = built_scene(&scene)?;
        let frame = render_frame(&voxel_scene, &scene.render_settings())
            .map_err(|error| (VS_RENDER_ERROR, error.to_string()))?;
        // SAFETY: out was checked non-null and is writable for this call.
        unsafe { out.write(vs_image(frame.image, frame.origin)) };
        Ok(())
    })
    .map_or_else(|status| status, |_| VS_OK)
}

/// Renders a scene to a Rust-owned PNG buffer; scale must be in 1..=64.
///
/// # Safety
/// `json` must point to `json_len` readable bytes, and non-null `out` must point
/// to writable `VsBytes` storage. Any existing buffer in `out` must be freed
/// before reuse.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vs_render_scene_png(
    json: *const u8,
    json_len: usize,
    scale: u32,
    out: *mut VsBytes,
) -> i32 {
    complete(|| {
        if out.is_null() {
            return Err((
                VS_INVALID_ARGUMENT,
                "output bytes pointer is null".to_owned(),
            ));
        }
        // SAFETY: the C caller promises writable VsBytes storage when out is non-null.
        unsafe { out.write(VsBytes::default()) };
        if !(1..=64).contains(&scale) {
            return Err((VS_INVALID_ARGUMENT, "scale must be in 1..=64".to_owned()));
        }
        let scene = parse_scene(json, json_len)?;
        validate_scene(&scene)?;
        let voxel_scene = built_scene(&scene)?;
        let image = render_frame(&voxel_scene, &scene.render_settings())
            .and_then(|frame| frame.image.scaled(scale))
            .map_err(|error| (VS_RENDER_ERROR, error.to_string()))?;
        let bytes = png_io::encode(&image)
            .map_err(|error| (VS_RENDER_ERROR, error.to_string()))?
            .into_boxed_slice();
        let len = bytes.len();
        let buffer = Box::into_raw(bytes).cast::<u8>();
        // SAFETY: out was checked non-null and is writable for this call.
        unsafe { out.write(VsBytes { ptr: buffer, len }) };
        Ok(())
    })
    .map_or_else(|status| status, |_| VS_OK)
}

/// Writes the camera depth range of the splats a render of the scene would draw.
///
/// `*out_found` is 1 and `*out_far`/`*out_near` hold the range when the render
/// draws anything; otherwise `*out_found` is 0 and both depths are 0. Pass the
/// union of every frame's range to `vs_render_scene_passes` so an animation shares
/// one depth scale.
///
/// # Safety
/// `json` must point to `json_len` readable bytes, and the three output pointers
/// must be non-null and writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vs_scene_depth_range(
    json: *const u8,
    json_len: usize,
    out_far: *mut f64,
    out_near: *mut f64,
    out_found: *mut i32,
) -> i32 {
    complete(|| {
        if out_far.is_null() || out_near.is_null() || out_found.is_null() {
            return Err((VS_INVALID_ARGUMENT, "output pointer is null".to_owned()));
        }
        // SAFETY: the C caller promises writable storage for all three non-null pointers.
        unsafe {
            out_far.write(0.0);
            out_near.write(0.0);
            out_found.write(0);
        }
        let scene = parse_scene(json, json_len)?;
        validate_scene(&scene)?;
        let voxel_scene = built_scene(&scene)?;
        let range = depth_range(&voxel_scene, &scene.render_settings())
            .map_err(|error| (VS_RENDER_ERROR, error.to_string()))?;
        if let Some(range) = range {
            // SAFETY: as above.
            unsafe {
                out_far.write(range.far);
                out_near.write(range.near);
                out_found.write(1);
            }
        }
        Ok(())
    })
    .map_or_else(|status| status, |_| VS_OK)
}

/// Renders every pass of a scene into `VS_PASS_COUNT` Rust-owned images: colour,
/// normal, depth, part ID, emission and specular, in that order, all of one size and origin.
///
/// `depth_range` is null, so depth is normalized over this render's own splats, or
/// points to two finite doubles `{far, near}` from `vs_scene_depth_range`; depths
/// outside it clamp to grey 1 or 255. Free each image with `vs_image_free`. On
/// failure every image is zeroed.
///
/// # Safety
/// `json` must point to `json_len` readable bytes, a non-null `depth_range` to two
/// readable doubles, and non-null `out` to `VS_PASS_COUNT` writable `VsImage`s
/// holding no buffers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vs_render_scene_passes(
    json: *const u8,
    json_len: usize,
    depth_range: *const f64,
    out: *mut VsImage,
) -> i32 {
    complete(|| {
        if out.is_null() {
            return Err((
                VS_INVALID_ARGUMENT,
                "output image pointer is null".to_owned(),
            ));
        }
        for index in 0..VS_PASS_COUNT {
            // SAFETY: the C caller promises VS_PASS_COUNT writable images at out.
            unsafe { out.add(index).write(VsImage::default()) };
        }
        let range = if depth_range.is_null() {
            None
        } else {
            // SAFETY: the C caller promises two readable doubles when non-null.
            let [far, near] = unsafe { [*depth_range, *depth_range.add(1)] };
            if !far.is_finite() || !near.is_finite() {
                return Err((VS_INVALID_ARGUMENT, "depth range must be finite".to_owned()));
            }
            Some(DepthRange { far, near })
        };
        let scene = parse_scene(json, json_len)?;
        validate_scene(&scene)?;
        let voxel_scene = built_scene(&scene)?;
        let passes = render_passes_with_depth(&voxel_scene, &scene.render_settings(), range)
            .map_err(|error| (VS_RENDER_ERROR, error.to_string()))?;
        let images = [
            passes.color,
            passes.normal,
            passes.depth,
            passes.part_id,
            passes.emission,
            passes.specular,
        ];
        for (index, image) in images.into_iter().enumerate() {
            // SAFETY: as above.
            unsafe { out.add(index).write(vs_image(image, passes.origin)) };
        }
        Ok(())
    })
    .map_or_else(|status| status, |_| VS_OK)
}

/// Frees an image buffer returned by `vs_render_scene_json` or `vs_render_scene_passes`
/// and zeroes it.
///
/// # Safety
/// `image` must be null or point to writable storage containing either a
/// returned image value that has not been freed, or a zeroed `VsImage`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vs_image_free(image: *mut VsImage) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if image.is_null() {
            return;
        }
        // SAFETY: the caller promises writable storage. Its pointer and length
        // must be the unchanged fields returned by this library or zeros.
        let (rgba, len) = unsafe {
            let fields = &mut *image;
            let values = (fields.rgba, fields.len);
            *fields = VsImage::default();
            values
        };
        if !rgba.is_null() {
            // SAFETY: this exact pointer/length pair originated from
            // Box<[u8]>::into_raw in vs_image and is freed once here.
            unsafe { drop(Box::from_raw(ptr::slice_from_raw_parts_mut(rgba, len))) };
        }
    }));
    match result {
        Ok(()) => clear_error(),
        Err(_) => set_error("internal panic in voxelsplat_ffi".to_owned()),
    }
}

/// Frees a PNG buffer returned by `vs_render_scene_png` and zeroes it.
///
/// # Safety
/// `bytes` must be null or point to writable storage containing either a
/// returned byte value that has not been freed, or a zeroed `VsBytes`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vs_bytes_free(bytes: *mut VsBytes) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        if bytes.is_null() {
            return;
        }
        // SAFETY: the caller promises writable storage. Its pointer and length
        // must be the unchanged fields returned by this library or zeros.
        let (buffer, len) = unsafe {
            let fields = &mut *bytes;
            let values = (fields.ptr, fields.len);
            *fields = VsBytes::default();
            values
        };
        if !buffer.is_null() {
            // SAFETY: this pointer/length pair originated from Box<[u8]>::into_raw
            // in vs_render_scene_png and is freed once here.
            unsafe { drop(Box::from_raw(ptr::slice_from_raw_parts_mut(buffer, len))) };
        }
    }));
    match result {
        Ok(()) => clear_error(),
        Err(_) => set_error("internal panic in voxelsplat_ffi".to_owned()),
    }
}

/// Copies the current thread's error message into caller storage.
///
/// Returns the full message length excluding NUL. If `cap` is nonzero and
/// `buf` is non-null, the copied text is UTF-8-boundary-truncated and NUL-ended.
///
/// # Safety
/// If `cap` is nonzero and `buf` is non-null, it must point to at least `cap`
/// writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vs_last_error_message(buf: *mut u8, cap: usize) -> usize {
    match catch_unwind(AssertUnwindSafe(|| {
        LAST_ERROR.with(|last| {
            let message = last.borrow();
            let source = message.as_bytes();
            if cap > 0 && !buf.is_null() {
                let mut copied = source.len().min(cap - 1);
                while !message.is_char_boundary(copied) {
                    copied -= 1;
                }
                // SAFETY: caller promised cap writable bytes; copied is at most
                // cap - 1, leaving room for the NUL terminator.
                unsafe {
                    ptr::copy_nonoverlapping(source.as_ptr(), buf, copied);
                    *buf.add(copied) = 0;
                }
            }
            source.len()
        })
    })) {
        Ok(length) => length,
        Err(_) => {
            set_error("internal panic in voxelsplat_ffi".to_owned());
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exported_function_names_are_declared_in_the_c_header() {
        let header = include_str!("../include/voxelsplat.h");
        for name in [
            "vs_abi_version",
            "vs_version",
            "vs_validate_scene_json",
            "vs_render_scene_json",
            "vs_render_scene_png",
            "vs_scene_depth_range",
            "vs_render_scene_passes",
            "vs_image_free",
            "vs_bytes_free",
            "vs_last_error_message",
        ] {
            assert!(header.contains(name), "missing {name} in C header");
        }
    }

    #[test]
    fn invalid_pointer_and_scale_return_status_without_panicking() {
        unsafe {
            assert_eq!(vs_validate_scene_json(ptr::null(), 0), VS_INVALID_ARGUMENT);
            let mut bytes = VsBytes::default();
            assert_eq!(
                vs_render_scene_png(ptr::null(), 0, 0, &mut bytes),
                VS_INVALID_ARGUMENT
            );
            assert_eq!(bytes.len, 0);
            vs_bytes_free(&mut bytes);
            vs_bytes_free(ptr::null_mut());
            vs_image_free(ptr::null_mut());
        }
    }

    #[test]
    fn oversized_output_is_an_error_status_not_an_abort() {
        let mut scene: serde_json::Value =
            serde_json::from_str(include_str!("../../../fixtures/cube.scene.json")).unwrap();
        let mut far = scene["parts"][0].clone();
        far["id"] = "far".into();
        far["transform"][3] = 1.0e5.into();
        scene["parts"].as_array_mut().unwrap().push(far);
        let json = serde_json::to_vec(&scene).unwrap();
        unsafe {
            let mut image = VsImage::default();
            assert_eq!(
                vs_render_scene_json(json.as_ptr(), json.len(), &mut image),
                VS_RENDER_ERROR
            );
            assert!(image.rgba.is_null());
            let mut bytes = VsBytes::default();
            let cube = include_bytes!("../../../fixtures/cube.scene.json");
            assert_eq!(
                vs_render_scene_png(cube.as_ptr(), cube.len(), 64, &mut bytes),
                VS_OK
            );
            vs_bytes_free(&mut bytes);
        }
    }

    #[test]
    fn rendered_image_reports_the_scene_origin() {
        let cube = include_bytes!("../../../fixtures/cube.scene.json");
        unsafe {
            let mut image = VsImage::default();
            assert_eq!(
                vs_render_scene_json(cube.as_ptr(), cube.len(), &mut image),
                VS_OK
            );
            let scene: Scene = serde_json::from_slice(cube).unwrap();
            let frame = render_frame(
                &build_voxel_scene(&scene).unwrap(),
                &scene.render_settings(),
            )
            .unwrap();
            assert_eq!([image.origin_x, image.origin_y], frame.origin);
            vs_image_free(&mut image);
            assert_eq!((image.origin_x, image.origin_y), (0, 0));
        }
    }

    #[test]
    fn passes_match_the_core_renderer_and_honour_a_depth_range() {
        use voxelsplat_core::render::render_passes;
        let trap = include_bytes!("../../../fixtures/trap.scene.json");
        let scene: Scene = serde_json::from_slice(trap).unwrap();
        let built = build_voxel_scene(&scene).unwrap();
        let settings = scene.render_settings();
        let expected = render_passes(&built, &settings).unwrap();
        unsafe {
            let (mut far, mut near, mut found) = (0.0, 0.0, 0);
            assert_eq!(
                vs_scene_depth_range(trap.as_ptr(), trap.len(), &mut far, &mut near, &mut found),
                VS_OK
            );
            let range = depth_range(&built, &settings).unwrap().unwrap();
            assert_eq!((found, far, near), (1, range.far, range.near));

            let mut images: [VsImage; VS_PASS_COUNT] = Default::default();
            assert_eq!(
                vs_render_scene_passes(trap.as_ptr(), trap.len(), ptr::null(), images.as_mut_ptr()),
                VS_OK
            );
            let wanted = [
                &expected.color,
                &expected.normal,
                &expected.depth,
                &expected.part_id,
                &expected.emission,
                &expected.specular,
            ];
            for (image, want) in images.iter_mut().zip(wanted) {
                assert_eq!((image.width, image.height), (want.width, want.height));
                assert_eq!(slice::from_raw_parts(image.rgba, image.len), &want.rgba[..]);
                assert_eq!([image.origin_x, image.origin_y], expected.origin);
                vs_image_free(image);
            }

            // A range twice as deep, centred the same, squeezes the greys towards the middle.
            let span = near - far;
            let wide = [far - span / 2.0, near + span / 2.0];
            assert_eq!(
                vs_render_scene_passes(
                    trap.as_ptr(),
                    trap.len(),
                    wide.as_ptr(),
                    images.as_mut_ptr()
                ),
                VS_OK
            );
            let depth = slice::from_raw_parts(images[2].rgba, images[2].len);
            let greys: Vec<u8> = depth
                .chunks(4)
                .filter(|p| p[3] == 255)
                .map(|p| p[0])
                .collect();
            assert!(!greys.is_empty());
            assert!(greys.iter().all(|&g| (64..=192).contains(&g)), "{greys:?}");
            for image in &mut images {
                vs_image_free(image);
            }

            let bad = [f64::NAN, 1.0];
            assert_eq!(
                vs_render_scene_passes(
                    trap.as_ptr(),
                    trap.len(),
                    bad.as_ptr(),
                    images.as_mut_ptr()
                ),
                VS_INVALID_ARGUMENT
            );
            assert!(images.iter().all(|image| image.rgba.is_null()));
            assert_eq!(
                vs_render_scene_passes(trap.as_ptr(), trap.len(), ptr::null(), ptr::null_mut()),
                VS_INVALID_ARGUMENT
            );
            assert_eq!(
                vs_scene_depth_range(
                    trap.as_ptr(),
                    trap.len(),
                    ptr::null_mut(),
                    &mut near,
                    &mut found
                ),
                VS_INVALID_ARGUMENT
            );
        }
    }
}
