//! Picture actions using Windows Imaging Component (WIC):
//! - EXIF-aware rotate left/right (fast metadata-only for JPEGs with EXIF; lossless
//!   pixel format preservation for PNG/BMP/TIFF; refuses multi-frame & unsupported kinds)
//! - Convert to PNG / JPG (applies EXIF orientation; composites alpha onto white for JPG)
//! - Resize (Half, 1920 wide, 1080 wide) to a brand-new file created with `create_new`
//! - Keeps metadata blocks, ICC colour contexts, and DPI resolution; never leaves `.tmp` files.

use crate::files::folder::{Got, Post};
use crate::job::Job;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{E_FAIL, GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};
use windows::Win32::System::Com::StructuredStorage::{PROPBAG2, PROPVARIANT, PropVariantClear};
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::{VARIANT, VT_R4};
use windows_core::{GUID, HSTRING, Interface, PWSTR, Result, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    RotateLeft,
    RotateRight,
    ToPng,
    ToJpg,
    Half,
    Width(u32),
}

impl Action {
    fn label(self, count: usize) -> String {
        let what = match self {
            Self::RotateLeft | Self::RotateRight => "Rotating",
            Self::ToPng | Self::ToJpg => "Converting",
            Self::Half | Self::Width(_) => "Resizing",
        };
        if count == 1 { format!("{what} picture") } else { format!("{what} {count} pictures") }
    }

    pub fn inverse(self) -> Option<Self> {
        match self {
            Self::RotateLeft => Some(Self::RotateRight),
            Self::RotateRight => Some(Self::RotateLeft),
            _ => None,
        }
    }
}

/// What was done by one batch, for Undo (Ctrl+Z).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    Rotated(Action, Vec<String>),
    Created(Vec<String>),
}

/// Extensions that support picture actions (convert/resize).
pub fn is_picture(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "bmp" | "webp" | "tif" | "tiff" | "gif")
}

/// Extensions that may be offered Rotate in the menu (GIF/WebP are excluded).
pub fn can_rotate_ext(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "bmp" | "tif" | "tiff")
}

fn can_rotate_container(c: GUID) -> bool {
    c == GUID_ContainerFormatJpeg || c == GUID_ContainerFormatPng || c == GUID_ContainerFormatBmp || c == GUID_ContainerFormatTiff
}

fn ext_for_container(c: GUID) -> Option<&'static str> {
    if c == GUID_ContainerFormatJpeg {
        Some("jpg")
    } else if c == GUID_ContainerFormatPng {
        Some("png")
    } else if c == GUID_ContainerFormatBmp {
        Some("bmp")
    } else if c == GUID_ContainerFormatTiff {
        Some("tif")
    } else {
        None
    }
}

/// RAII guard that removes a temporary or half-written file unless disarmed on success.
struct TempGuard(Option<PathBuf>);

impl TempGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or_else(|| Path::new(""))
    }

    fn disarm(&mut self) -> PathBuf {
        self.0.take().unwrap_or_default()
    }
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Maps EXIF Orientation `1..=8` to `(rot90_cw_mod_4, flip_h_after_rot)` in D4.
/// Verification: `display = R^rot * F^flip (stored)`.
fn orientation_to_d4(o: u16) -> (u8, bool) {
    match o {
        2 => (0, true),
        3 => (2, false),
        4 => (2, true),
        5 => (3, true),
        6 => (1, false),
        7 => (1, true),
        8 => (3, false),
        _ => (0, false),
    }
}

fn d4_to_orientation(rot: u8, flip: bool) -> u16 {
    match (rot % 4, flip) {
        (0, true) => 2,
        (2, false) => 3,
        (2, true) => 4,
        (3, true) => 5,
        (1, false) => 6,
        (1, true) => 7,
        (3, false) => 8,
        _ => 1,
    }
}

/// Computes the new EXIF Orientation tag after applying a quarter turn to an image
/// whose current EXIF Orientation is `current` (`1..=8`).
pub fn combine_orientation(current: u16, rotate_right: bool) -> u16 {
    let (rot, flip) = orientation_to_d4(current);
    let delta = if rotate_right { 1 } else { 3 };
    d4_to_orientation((rot + delta) % 4, flip)
}

/// Maps EXIF Orientation `1..=8` to the WIC transform that turns raw pixels upright.
/// Note: in WIC, `Flip` is applied BEFORE `Rotate`.
/// - `display = R^3 * F (stored)` (5) = `FlipHorizontal | Rotate270`
/// - `display = R * F (stored)`   (7) = `FlipHorizontal | Rotate90`
pub fn wic_transform_for(orientation: u16) -> WICBitmapTransformOptions {
    match orientation {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => WICBitmapTransformOptions(WICBitmapTransformFlipHorizontal.0 | WICBitmapTransformRotate270.0),
        6 => WICBitmapTransformRotate90,
        7 => WICBitmapTransformOptions(WICBitmapTransformFlipHorizontal.0 | WICBitmapTransformRotate90.0),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

/// Dimensions of the image as the viewer sees it (after applying EXIF orientation).
pub fn seen_size(raw_w: u32, raw_h: u32, orientation: u16) -> (u32, u32) {
    if (5..=8).contains(&orientation) { (raw_h, raw_w) } else { (raw_w, raw_h) }
}

/// Target dimensions for an action given the *seen* dimensions `(w, h)`.
pub fn target_size(w: u32, h: u32, action: Action) -> (u32, u32) {
    match action {
        Action::Half => ((w / 2).max(1), (h / 2).max(1)),
        Action::Width(max_w) if w > max_w => {
            let new_h = ((u64::from(h) * u64::from(max_w) + u64::from(w) / 2) / u64::from(w)).max(1) as u32;
            (max_w, new_h)
        }
        Action::RotateLeft | Action::RotateRight => (h, w),
        _ => (w, h),
    }
}

/// Atomically reserves a new file path beside `path` using `create_new` so nothing is
/// ever overwritten. Errors after 1000 attempts instead of risking a collision.
pub fn fresh_beside(path: &Path, suffix: &str, ext: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let dot = if ext.is_empty() { "" } else { "." };
    for n in 1..=1000u32 {
        let name = if suffix.is_empty() {
            if n == 1 { format!("{stem}{dot}{ext}") } else { format!("{stem} ({n}){dot}{ext}") }
        } else if n == 1 {
            format!("{stem} ({suffix}){dot}{ext}")
        } else {
            format!("{stem} ({suffix} {n}){dot}{ext}")
        };
        let candidate = dir.join(name);
        match std::fs::File::create_new(&candidate) {
            Ok(f) => return Ok((candidate, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "Too many files with that name already exist."))
}

fn plain_err(msg: impl Into<String>) -> windows_core::Error {
    windows_core::Error::new(E_FAIL, msg.into())
}

fn io_err(action: &str, e: &std::io::Error) -> windows_core::Error {
    let why = match e.kind() {
        std::io::ErrorKind::NotFound => "It is not there anymore.",
        std::io::ErrorKind::PermissionDenied => "Windows does not allow changing it.",
        std::io::ErrorKind::AlreadyExists => "Too many files with that name already exist.",
        std::io::ErrorKind::StorageFull => "The disk is full. Free some space and try again.",
        _ => "Check that it is not open in another app and try again.",
    };
    plain_err(format!("{action}. {why}"))
}

fn check_file_safe(path: &Path, writes_back: bool) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    let meta = std::fs::metadata(path).map_err(|e| io_err("Could not read this picture", &e))?;
    // Offline / OneDrive cloud-only placeholder flags.
    if meta.file_attributes() & 0x0044_1000 != 0 {
        return Err(plain_err("This picture is only online. Download it first."));
    }
    if writes_back && meta.permissions().readonly() {
        return Err(plain_err("This file is read-only."));
    }
    Ok(())
}

fn unique_temp(path: &Path) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    dir.join(format!(".{stem}.meniscus-rot-{}-{n}.tmp", std::process::id()))
}

fn read_orientation(frame: &IWICBitmapFrameDecode) -> u16 {
    // SAFETY: reads EXIF Orientation tag (274) and clears the PROPVARIANT before returning.
    unsafe {
        let Ok(reader) = frame.GetMetadataQueryReader() else { return 1 };
        for query in [w!("/app1/ifd/{ushort=274}"), w!("/ifd/{ushort=274}")] {
            let mut val = PROPVARIANT::default();
            if reader.GetMetadataByName(query, &mut val).is_ok() {
                let raw = val.Anonymous.Anonymous.Anonymous.uiVal;
                let vt = val.Anonymous.Anonymous.vt.0;
                let _ = PropVariantClear(&mut val);
                let o = if vt == 18 { raw } else if vt == 19 { raw } else { 1 };
                if (1..=8).contains(&o) {
                    return o;
                }
            }
        }
        1
    }
}

fn is_alpha_format(fmt: GUID) -> bool {
    fmt == GUID_WICPixelFormat32bppBGRA
        || fmt == GUID_WICPixelFormat32bppPBGRA
        || fmt == GUID_WICPixelFormat32bppRGBA
        || fmt == GUID_WICPixelFormat32bppPRGBA
        || fmt == GUID_WICPixelFormat64bppRGBA
        || fmt == GUID_WICPixelFormat64bppPRGBA
        || fmt == GUID_WICPixelFormat64bppBGRA
        || fmt == GUID_WICPixelFormat64bppPBGRA
        || fmt == GUID_WICPixelFormat8bppIndexed
        || fmt == GUID_WICPixelFormat4bppIndexed
        || fmt == GUID_WICPixelFormat1bppIndexed
}

fn is_indexed_format(fmt: GUID) -> bool {
    fmt == GUID_WICPixelFormat8bppIndexed
        || fmt == GUID_WICPixelFormat4bppIndexed
        || fmt == GUID_WICPixelFormat2bppIndexed
        || fmt == GUID_WICPixelFormat1bppIndexed
}

/// Composites a transparent source over solid white and returns 24bppBGR for JPEG encoding.
fn flatten_on_white(wic: &IWICImagingFactory, source: &IWICBitmapSource) -> Result<IWICBitmapSource> {
    // SAFETY: WIC conversion into owned buffers composited over white.
    unsafe {
        let conv = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, source)?;
        let (mut w, mut h) = (0, 0);
        conv.GetSize(&mut w, &mut h)?;
        let stride_in = w * 4;
        let mut px = vec![0u8; (stride_in as usize) * (h as usize)];
        conv.CopyPixels(std::ptr::null(), stride_in, &mut px)?;
        let stride_out = w * 3;
        let mut out = vec![0u8; (stride_out as usize) * (h as usize)];
        for (src, dst) in px.chunks_exact(4).zip(out.chunks_exact_mut(3)) {
            let a = u32::from(src[3]);
            let bg = 255 * (255 - a);
            dst[0] = ((u32::from(src[0]) * a + bg + 127) / 255) as u8;
            dst[1] = ((u32::from(src[1]) * a + bg + 127) / 255) as u8;
            dst[2] = ((u32::from(src[2]) * a + bg + 127) / 255) as u8;
        }
        let bmp = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat24bppBGR, stride_out, &out)?;
        bmp.cast()
    }
}

/// Attempts fast metadata-only JPEG rotation by updating only EXIF Orientation tag (274)
/// on a full copy of the original file, preserving every pixel and metadata block untouched.
fn fast_jpeg_rotate(wic: &IWICImagingFactory, path: &Path, new_orientation: u16) -> Result<bool> {
    let tmp_path = unique_temp(path);
    std::fs::copy(path, &tmp_path).map_err(|e| io_err("Could not prepare a copy of this picture", &e))?;
    let mut guard = TempGuard::new(tmp_path);

    // SAFETY: COM objects scoped to inner block so stream closes before ReplaceFileW.
    let updated = unsafe {
        let res: Result<bool> = (|| {
            let stream = wic.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(guard.path()), (GENERIC_READ | GENERIC_WRITE).0)?;
            let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            let frame = decoder.GetFrame(0)?;
            // Only take the fast path when an EXIF orientation tag already exists or can be written cleanly.
            let reader = frame.GetMetadataQueryReader()?;
            let mut probe = PROPVARIANT::default();
            let has_tag = reader.GetMetadataByName(w!("/app1/ifd/{ushort=274}"), &mut probe).is_ok();
            let _ = PropVariantClear(&mut probe);
            if !has_tag {
                return Ok(false);
            }
            let fast = wic.CreateFastMetadataEncoderFromFrameDecode(&frame)?;
            let writer = fast.GetMetadataQueryWriter()?;
            let val = PROPVARIANT::from(new_orientation);
            writer.SetMetadataByName(w!("/app1/ifd/{ushort=274}"), &val)?;
            fast.Commit()?;
            drop(writer);
            drop(fast);
            drop(reader);
            drop(frame);
            drop(decoder);
            drop(stream);
            Ok(true)
        })();
        res
    };

    if !matches!(updated, Ok(true)) {
        return Ok(false);
    }
    // Atomically swap original with updated copy.
    // SAFETY: all handles closed above.
    unsafe {
        ReplaceFileW(
            &HSTRING::from(path),
            &HSTRING::from(guard.path()),
            None,
            REPLACEFILE_IGNORE_MERGE_ERRORS,
            None,
            None,
        )?;
    }
    guard.disarm();
    Ok(true)
}

fn copy_color_contexts(wic: &IWICImagingFactory, src: &IWICBitmapFrameDecode, dst: &IWICBitmapFrameEncode) {
    // SAFETY: queries and copies ICC colour profile contexts when present.
    unsafe {
        let mut count = 0u32;
        if src.GetColorContexts(&mut [], &mut count).is_err() || count == 0 {
            return;
        }
        let mut contexts: Vec<Option<IWICColorContext>> = Vec::with_capacity(count as usize);
        for _ in 0..count {
            if let Ok(ctx) = wic.CreateColorContext() {
                contexts.push(Some(ctx));
            }
        }
        if contexts.is_empty() {
            return;
        }
        let mut actual = 0u32;
        if src.GetColorContexts(&mut contexts, &mut actual).is_ok() && actual > 0 {
            // Only forward real ICC profiles (type 1) or same-container contexts;
            // EXIF colour space tags can leave PNG encoders uninitialized.
            let mut valid = Vec::new();
            for ctx in contexts.into_iter().take(actual as usize).flatten() {
                if ctx.GetType() == Ok(WICColorContextProfile) {
                    valid.push(Some(ctx));
                }
            }
            if !valid.is_empty() {
                let _ = dst.SetColorContexts(&valid);
            }
        }
    }
}

fn copy_metadata_blocks(src: &IWICBitmapFrameDecode, dst: &IWICBitmapFrameEncode, set_orientation_1: bool) {
    // SAFETY: copies all metadata blocks (EXIF, GPS, camera, XMP, IPTC) when supported.
    unsafe {
        if let (Ok(reader), Ok(writer)) = (
            src.cast::<IWICMetadataBlockReader>(),
            dst.cast::<IWICMetadataBlockWriter>(),
        ) {
            let _ = writer.InitializeFromBlockReader(&reader);
        }
        if set_orientation_1 {
            if let Ok(qwriter) = dst.GetMetadataQueryWriter() {
                let one = PROPVARIANT::from(1u16);
                let _ = qwriter.SetMetadataByName(w!("/app1/ifd/{ushort=274}"), &one);
                let _ = qwriter.SetMetadataByName(w!("/ifd/{ushort=274}"), &one);
            }
        }
    }
}

fn write_encoded(
    wic: &IWICImagingFactory,
    out_path: &Path,
    src_container: GUID,
    container: GUID,
    orig_frame: &IWICBitmapFrameDecode,
    source: &IWICBitmapSource,
    w: u32,
    h: u32,
    keep_pixel_format: bool,
) -> Result<()> {
    // SAFETY: all WIC objects created and released within this call.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(out_path), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&container, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut props) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut props)?;
        let frame = frame.ok_or_else(|| plain_err("Could not create output picture frame."))?;
        let is_jpg = container == GUID_ContainerFormatJpeg;
        if is_jpg && let Some(ref p) = props {
            let mut q_name = "ImageQuality\0".encode_utf16().collect::<Vec<u16>>();
            let bag = PROPBAG2 { dwType: 1, vt: VT_R4, pstrName: PWSTR(q_name.as_mut_ptr()), ..Default::default() };
            let val = VARIANT::from(0.95f32);
            let _ = p.Write(1, &bag, &val);
        }
        frame.Initialize(props.as_ref())?;
        frame.SetSize(w, h)?;

        let (mut rx, mut ry) = (0.0, 0.0);
        if orig_frame.GetResolution(&mut rx, &mut ry).is_ok() && rx > 0.0 && ry > 0.0 {
            let _ = frame.SetResolution(rx, ry);
        }

        // Preserve palette / 16-bit / alpha pixel format when rotating PNG/BMP/TIFF.
        let src_fmt = source.GetPixelFormat()?;
        let write_src: IWICBitmapSource = if is_jpg && is_alpha_format(src_fmt) {
            flatten_on_white(wic, source)?
        } else {
            source.clone()
        };

        if is_jpg {
            let mut dst_fmt = GUID_WICPixelFormat24bppBGR;
            let _ = frame.SetPixelFormat(&mut dst_fmt);
        } else if keep_pixel_format {
            let mut dst_fmt = src_fmt;
            let _ = frame.SetPixelFormat(&mut dst_fmt);
            if is_indexed_format(src_fmt) && is_indexed_format(dst_fmt) {
                if let Ok(pal) = wic.CreatePalette() {
                    if source.CopyPalette(&pal).is_ok() {
                        let _ = frame.SetPalette(&pal);
                    }
                }
            }
        }

        // Copy all metadata blocks when keeping the same container; always preserve ICC colour profile.
        let same_kind = src_container == container;
        let reset_ori = container == GUID_ContainerFormatJpeg || container == GUID_ContainerFormatTiff;
        if same_kind {
            copy_metadata_blocks(orig_frame, &frame, reset_ori);
        } else if reset_ori {
            if let Ok(qwriter) = frame.GetMetadataQueryWriter() {
                let one = PROPVARIANT::from(1u16);
                let _ = qwriter.SetMetadataByName(w!("/app1/ifd/{ushort=274}"), &one);
            }
        }
        copy_color_contexts(wic, orig_frame, &frame);

        let ws_res = frame.WriteSource(&write_src, std::ptr::null());
        if ws_res.is_err() {
            // Materialize lazy transforms/decoders once if the encoder rejects streaming directly.
            let bmp = wic.CreateBitmapFromSource(&write_src, WICBitmapCacheOnLoad)?;
            frame.WriteSource(&bmp, std::ptr::null())?;
        }
        frame.Commit()?;
        encoder.Commit()?;
        Ok(())
    }
}

/// Applies one picture action to `path`.
/// - Rotations preserve the real container format and replace atomically via a guarded temp file.
/// - Conversions and resizes reserve a brand-new file with `create_new`, never overwriting.
pub fn apply_one(path: &Path, action: Action) -> Result<PathBuf> {
    let is_rotate = matches!(action, Action::RotateLeft | Action::RotateRight);
    check_file_safe(path, is_rotate)?;

    // SAFETY: WIC objects scoped and released before ReplaceFileW.
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let in_stream = wic.CreateStream()?;
        in_stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_READ.0)?;
        let decoder = wic.CreateDecoderFromStream(&in_stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let container = decoder.GetContainerFormat()?;
        let frame_count = decoder.GetFrameCount()?;

        if is_rotate {
            if frame_count > 1 {
                return Err(plain_err("Pictures with more than one frame cannot be rotated."));
            }
            if !can_rotate_container(container) {
                return Err(plain_err("This kind of picture cannot be rotated."));
            }
        }

        let frame = decoder.GetFrame(0)?;
        let (raw_w, raw_h) = {
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            (w, h)
        };
        let orientation = read_orientation(&frame);
        let (seen_w, seen_h) = seen_size(raw_w, raw_h, orientation);

        match action {
            Action::RotateLeft | Action::RotateRight => {
                let right = action == Action::RotateRight;
                let new_ori = combine_orientation(orientation, right);

                // Fast path for JPEG with existing EXIF Orientation tag: zero pixels touched!
                if container == GUID_ContainerFormatJpeg {
                    drop(frame);
                    drop(decoder);
                    drop(in_stream);
                    if fast_jpeg_rotate(&wic, path, new_ori)? {
                        return Ok(path.to_path_buf());
                    }
                    // Reopen for pixel fallback when no EXIF tag exists.
                    let in_stream = wic.CreateStream()?;
                    in_stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_READ.0)?;
                    let decoder = wic.CreateDecoderFromStream(&in_stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
                    let frame = decoder.GetFrame(0)?;
                    let full_tf = wic_transform_for(new_ori);
                    let rotator = wic.CreateBitmapFlipRotator()?;
                    rotator.Initialize(&frame, full_tf)?;
                    let (rw, rh) = seen_size(raw_w, raw_h, new_ori);
                    let mut guard = TempGuard::new(unique_temp(path));
                    write_encoded(&wic, guard.path(), container, container, &frame, &rotator, rw, rh, false)?;
                    drop(rotator);
                    drop(frame);
                    drop(decoder);
                    drop(in_stream);
                    ReplaceFileW(&HSTRING::from(path), &HSTRING::from(guard.path()), None, REPLACEFILE_IGNORE_MERGE_ERRORS, None, None)?;
                    guard.disarm();
                    return Ok(path.to_path_buf());
                }

                // PNG / BMP / single-page TIFF: apply full (orientation + requested turn), write orientation 1.
                let full_tf = wic_transform_for(new_ori);
                let rotator = wic.CreateBitmapFlipRotator()?;
                rotator.Initialize(&frame, full_tf)?;
                let (rw, rh) = seen_size(raw_w, raw_h, new_ori);
                let mut guard = TempGuard::new(unique_temp(path));
                write_encoded(&wic, guard.path(), container, container, &frame, &rotator, rw, rh, true)?;
                drop(rotator);
                drop(frame);
                drop(decoder);
                drop(in_stream);
                ReplaceFileW(&HSTRING::from(path), &HSTRING::from(guard.path()), None, REPLACEFILE_IGNORE_MERGE_ERRORS, None, None)?;
                guard.disarm();
                Ok(path.to_path_buf())
            }
            Action::ToPng | Action::ToJpg => {
                let (ext, dst_container) = if action == Action::ToPng { ("png", GUID_ContainerFormatPng) } else { ("jpg", GUID_ContainerFormatJpeg) };
                let (out_path, file) = fresh_beside(path, "", ext).map_err(|e| io_err("Could not save the new picture", &e))?;
                drop(file);
                let mut guard = TempGuard::new(out_path);
                let upright = wic_transform_for(orientation);
                let source: IWICBitmapSource = if upright != WICBitmapTransformRotate0 {
                    let rotator = wic.CreateBitmapFlipRotator()?;
                    rotator.Initialize(&frame, upright)?;
                    rotator.cast()?
                } else {
                    frame.cast()?
                };
                write_encoded(&wic, guard.path(), container, dst_container, &frame, &source, seen_w, seen_h, true)?;
                Ok(guard.disarm())
            }
            Action::Half | Action::Width(_) => {
                let (nw, nh) = target_size(seen_w, seen_h, action);
                let (out_ext, dst_container) = match ext_for_container(container) {
                    Some(e) => (e, container),
                    None => ("png", GUID_ContainerFormatPng),
                };
                let (out_path, file) = fresh_beside(path, "small", out_ext).map_err(|e| io_err("Could not save the smaller picture", &e))?;
                drop(file);
                let mut guard = TempGuard::new(out_path);
                let upright = wic_transform_for(orientation);
                let oriented: IWICBitmapSource = if upright != WICBitmapTransformRotate0 {
                    let rotator = wic.CreateBitmapFlipRotator()?;
                    rotator.Initialize(&frame, upright)?;
                    rotator.cast()?
                } else {
                    frame.cast()?
                };
                let scaled_src: IWICBitmapSource = if is_indexed_format(oriented.GetPixelFormat()?) {
                    WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &oriented)?.cast()?
                } else {
                    oriented
                };
                let scaler = wic.CreateBitmapScaler()?;
                scaler.Initialize(&scaled_src, nw, nh, WICBitmapInterpolationModeFant)?;
                write_encoded(&wic, guard.path(), container, dst_container, &frame, &scaler, nw, nh, false)?;
                Ok(guard.disarm())
            }
        }
    }
}

/// Runs `action` on all `paths` on a background thread with a progress card when it lasts.
/// Sends `Got::PictureDone` so Files can record a single Undo entry.
pub fn run(paths: Vec<String>, action: Action, post: Post) {
    if paths.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new().name("pictures".into()).spawn(move || {
        // SAFETY: COM apartment of this worker thread, uninitialized below.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let total = paths.len() as u64;
        let running = Job::start(action.label(paths.len()), &post);
        running.0.plain.store(false, std::sync::atomic::Ordering::Relaxed);
        let mut succeeded = Vec::new();
        let mut failed = Vec::new();
        for (i, path) in paths.iter().enumerate() {
            if running.0.ended() {
                break;
            }
            match apply_one(Path::new(path), action) {
                Ok(out) => succeeded.push(out.to_string_lossy().into_owned()),
                Err(e) => {
                    let name = Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
                    failed.push(format!("{name}: {}", e.message()));
                }
            }
            running.0.set(i as u64 + 1, total);
        }
        drop(running);
        if !succeeded.is_empty() {
            let record = match action {
                Action::RotateLeft | Action::RotateRight => Done::Rotated(action, succeeded),
                _ => Done::Created(succeeded),
            };
            post.give(Got::PictureDone(record));
        }
        if !failed.is_empty() {
            let msg = if failed.len() == 1 {
                format!("Could not change {}", failed[0])
            } else {
                format!("Could not change {} pictures ({})", failed.len(), failed[0])
            };
            post.give(Got::Failed(msg));
        }
        post.again();
        if com {
            // SAFETY: balanced with CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    fn corner_colors(path: &Path) -> [[u8; 4]; 4] {
        // SAFETY: reads corner pixels of our test image via WIC.
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let s = wic.CreateStream().unwrap();
            s.InitializeFromFilename(&HSTRING::from(path), GENERIC_READ.0).unwrap();
            let d = wic.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).unwrap();
            let f = d.GetFrame(0).unwrap();
            let conv = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &f).unwrap();
            let (mut w, mut h) = (0, 0);
            conv.GetSize(&mut w, &mut h).unwrap();
            let mut px = vec![0u8; (w * h * 4) as usize];
            conv.CopyPixels(std::ptr::null(), w * 4, &mut px).unwrap();
            let at = |x: u32, y: u32| -> [u8; 4] {
                let i = ((y * w + x) * 4) as usize;
                [px[i], px[i + 1], px[i + 2], px[i + 3]]
            };
            [at(0, 0), at(w - 1, 0), at(0, h - 1), at(w - 1, h - 1)]
        }
    }

    fn size_of_image(path: &Path) -> (u32, u32) {
        // SAFETY: WIC query on our temp file.
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let s = wic.CreateStream().unwrap();
            s.InitializeFromFilename(&HSTRING::from(path), GENERIC_READ.0).unwrap();
            let d = wic.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).unwrap();
            let f = d.GetFrame(0).unwrap();
            let (mut w, mut h) = (0, 0);
            f.GetSize(&mut w, &mut h).unwrap();
            (w, h)
        }
    }

    fn make_corner_png(path: &Path, w: u32, h: u32, top_left_alpha: u8) {
        // BGRA corners: TL=Red, TR=Green, BL=Blue, BR=Yellow
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let (b, g, r, a) = match (x >= w / 2, y >= h / 2) {
                    (false, false) => (0, 0, 255, top_left_alpha),
                    (true, false) => (0, 255, 0, 255),
                    (false, true) => (255, 0, 0, 255),
                    (true, true) => (0, 255, 255, 255),
                };
                px[i..i + 4].copy_from_slice(&[b, g, r, a]);
            }
        }
        let bytes = crate::snip::picture::png(&px, w, h).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn make_jpeg_with_meta(path: &Path, w: u32, h: u32, orientation: u16, gps_lat_ref: &str) {
        // SAFETY: builds a small JPEG with EXIF Orientation and GPS tag via WIC.
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let mut px = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let i = ((y * w + x) * 4) as usize;
                    let (b, g, r) = match (x >= w / 2, y >= h / 2) {
                        (false, false) => (0, 0, 255),
                        (true, false) => (0, 255, 0),
                        (false, true) => (255, 0, 0),
                        (true, true) => (0, 255, 255),
                    };
                    px[i..i + 4].copy_from_slice(&[b, g, r, 255]);
                }
            }
            let bmp = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, &px).unwrap();
            let stream = wic.CreateStream().unwrap();
            stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0).unwrap();
            let enc = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null()).unwrap();
            enc.Initialize(&stream, WICBitmapEncoderNoCache).unwrap();
            let (mut frame, mut props) = (None, None);
            enc.CreateNewFrame(&mut frame, &mut props).unwrap();
            let frame = frame.unwrap();
            frame.Initialize(props.as_ref()).unwrap();
            frame.SetSize(w, h).unwrap();
            let qw = frame.GetMetadataQueryWriter().unwrap();
            let ori = PROPVARIANT::from(orientation);
            qw.SetMetadataByName(w!("/app1/ifd/{ushort=274}"), &ori).unwrap();
            // EXIF GPSLatitudeRef (tag 1) is ASCII (VT_LPSTR).
            let mut lat_bytes = format!("{gps_lat_ref}\0").into_bytes();
            let mut gps = PROPVARIANT::default();
            let inner = &mut *gps.Anonymous.Anonymous;
            inner.vt = windows::Win32::System::Variant::VT_LPSTR;
            inner.Anonymous.pszVal = windows_core::PSTR(lat_bytes.as_mut_ptr());
            qw.SetMetadataByName(w!("/app1/ifd/gps/{ushort=1}"), &gps).unwrap();
            // Attach an sRGB ICC colour context as well.
            if let Ok(ctx) = wic.CreateColorContext() {
                if ctx.InitializeFromExifColorSpace(1).is_ok() {
                    let _ = frame.SetColorContexts(&[Some(ctx)]);
                }
            }
            frame.WriteSource(&bmp, std::ptr::null()).unwrap();
            frame.Commit().unwrap();
            enc.Commit().unwrap();
            // Do not PropVariantClear `gps` because `lat_bytes` is Rust-owned stack memory.
            std::mem::forget(gps);
        }
    }

    fn read_jpeg_meta(path: &Path) -> (u16, Option<String>) {
        // SAFETY: reads orientation and GPS tag via WIC.
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let s = wic.CreateStream().unwrap();
            s.InitializeFromFilename(&HSTRING::from(path), GENERIC_READ.0).unwrap();
            let d = wic.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).unwrap();
            let f = d.GetFrame(0).unwrap();
            let o = read_orientation(&f);
            let gps = f.GetMetadataQueryReader().ok().and_then(|r| {
                let mut v = PROPVARIANT::default();
                r.GetMetadataByName(w!("/app1/ifd/gps/{ushort=1}"), &mut v).ok()?;
                let s = if v.Anonymous.Anonymous.vt == windows::Win32::System::Variant::VT_LPSTR {
                    v.Anonymous.Anonymous.Anonymous.pszVal.to_string().ok()
                } else {
                    Some(v.to_string())
                };
                let _ = PropVariantClear(&mut v);
                s
            });
            (o, gps)
        }
    }

    fn make_two_frame_gif(path: &Path) {
        // Minimal valid GIF89a with two 1x1 frames and Netscape loop extension.
        let gif: &[u8] = &[
            b'G', b'I', b'F', b'8', b'9', b'a', 1, 0, 1, 0, 0x80, 0, 0,
            255, 0, 0, 0, 0, 0,
            0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 0x01, 0,
            0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x4C, 0x01, 0,
            0x3B,
        ];
        std::fs::write(path, gif).unwrap();
    }

    #[test]
    fn orientation_group_math_matches_exif() {
        // Rotate right 4 times returns to original for every orientation 1..=8.
        for o in 1..=8u16 {
            let r4 = (0..4).fold(o, |acc, _| combine_orientation(acc, true));
            assert_eq!(r4, o, "R^4 != id for {o}");
            let lr = combine_orientation(combine_orientation(o, true), false);
            assert_eq!(lr, o, "L(R(o)) != o for {o}");
        }
        // Phone photo (orientation 6 = 90 CW): right -> 3 (180), left -> 1 (upright).
        assert_eq!(combine_orientation(6, true), 3);
        assert_eq!(combine_orientation(6, false), 1);
        assert_eq!(seen_size(100, 50, 6), (50, 100));
        assert_eq!(seen_size(100, 50, 3), (100, 50));
    }

    #[test]
    fn wic_transform_matches_all_eight_orientations_on_corners() {
        // SAFETY: COM apartment of test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let dir = std::env::temp_dir().join(format!("meniscus-ori8-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("base.png");
        // TL=Red(0,0,255), TR=Green(0,255,0), BL=Blue(255,0,0), BR=Yellow(0,255,255)
        make_corner_png(&src, 16, 8, 255);
        let [r, g, b, y] = corner_colors(&src);

        // Expected displayed [TL, TR, BL, BR] for each EXIF orientation 1..=8:
        let expected: [(u16, [[u8; 4]; 4]); 8] = [
            (1, [r, g, b, y]),
            (2, [g, r, y, b]),
            (3, [y, b, g, r]),
            (4, [b, y, r, g]),
            (5, [r, b, g, y]),
            (6, [b, r, y, g]),
            (7, [y, g, b, r]),
            (8, [g, y, r, b]),
        ];
        // SAFETY: applies each WIC transform to `src` and verifies all 4 corners.
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            let s = wic.CreateStream().unwrap();
            s.InitializeFromFilename(&HSTRING::from(src.as_path()), GENERIC_READ.0).unwrap();
            let d = wic.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).unwrap();
            let f = d.GetFrame(0).unwrap();
            for (o, want) in expected {
                let rot = wic.CreateBitmapFlipRotator().unwrap();
                rot.Initialize(&f, wic_transform_for(o)).unwrap();
                let (mut w, mut h) = (0, 0);
                rot.GetSize(&mut w, &mut h).unwrap();
                assert_eq!((w, h), seen_size(16, 8, o), "orientation {o} size");
                let mut px = vec![0u8; (w * h * 4) as usize];
                rot.CopyPixels(std::ptr::null(), w * 4, &mut px).unwrap();
                let at = |x: u32, y: u32| -> [u8; 4] {
                    let i = ((y * w + x) * 4) as usize;
                    [px[i], px[i + 1], px[i + 2], px[i + 3]]
                };
                assert_eq!([at(0, 0), at(w - 1, 0), at(0, h - 1), at(w - 1, h - 1)], want, "orientation {o} corners");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fast_jpeg_preserves_gps_alpha_png_turns_white_and_gif_refused() {
        // SAFETY: COM apartment of test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let dir = std::env::temp_dir().join(format!("meniscus-picsafe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 1. JPEG with Orientation 6 and GPS tag: fast rotate updates only the tag, GPS kept!
        let jpg = dir.join("phone.jpg");
        make_jpeg_with_meta(&jpg, 32, 16, 6, "N");
        assert_eq!(read_jpeg_meta(&jpg), (6, Some("N".into())), "fixture must have orientation 6 and GPS N");
        apply_one(&jpg, Action::RotateRight).unwrap();
        let (o, gps) = read_jpeg_meta(&jpg);
        assert_eq!(o, 3);
        assert_eq!(gps.as_deref(), Some("N"));
        apply_one(&jpg, Action::RotateLeft).unwrap();
        assert_eq!(read_jpeg_meta(&jpg).0, 6);

        // 2. Converting Orientation-6 JPEG to PNG applies orientation upright (16x32)
        let upright_png = apply_one(&jpg, Action::ToPng).unwrap();
        assert_eq!(size_of_image(&upright_png), (16, 32));

        // 3. Resizing Orientation-6 JPEG Half counts seen size (16x32 -> 8x16)
        let small = apply_one(&jpg, Action::Half).unwrap();
        assert_eq!(size_of_image(&small), (8, 16));

        // 4. Transparent PNG -> JPG turns transparent pixels WHITE (not black)
        let alpha_png = dir.join("alpha.png");
        make_corner_png(&alpha_png, 16, 16, 0); // top-left fully transparent
        let jpg_out = apply_one(&alpha_png, Action::ToJpg).unwrap();
        let tl = corner_colors(&jpg_out)[0];
        assert!(tl[0] > 240 && tl[1] > 240 && tl[2] > 240, "expected white for transparent pixel, got {tl:?}");

        // 5. Two-frame GIF is refused for rotation and bytes remain unchanged
        let gif = dir.join("anim.gif");
        make_two_frame_gif(&gif);
        let before = std::fs::read(&gif).unwrap();
        assert!(apply_one(&gif, Action::RotateRight).is_err());
        assert_eq!(std::fs::read(&gif).unwrap(), before);

        // 6. PNG misnamed as .jpg stays a real PNG after rotation
        let misnamed = dir.join("secret.jpg");
        make_corner_png(&misnamed, 16, 8, 255);
        apply_one(&misnamed, Action::RotateRight).unwrap();
        let head = std::fs::read(&misnamed).unwrap();
        assert_eq!(&head[1..4], b"PNG", "misnamed PNG must remain a PNG");

        // 7. Held-open target never leaves a .tmp file behind
        let locked = dir.join("locked.png");
        make_corner_png(&locked, 16, 8, 255);
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&locked).unwrap();
        assert!(apply_one(&locked, Action::RotateRight).is_err());
        drop(held);
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let n = entry.file_name().to_string_lossy().into_owned();
            assert!(!n.ends_with(".tmp"), "leftover tmp file: {n}");
        }

        // 8. fresh_beside creates non-overwriting files atomically
        let (f1, h1) = fresh_beside(&alpha_png, "small", "png").unwrap();
        drop(h1);
        let (f2, h2) = fresh_beside(&alpha_png, "small", "png").unwrap();
        drop(h2);
        assert_ne!(f1, f2);
        assert!(f1.file_name().unwrap() == "alpha (small).png");
        assert!(f2.file_name().unwrap() == "alpha (small 2).png");

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
