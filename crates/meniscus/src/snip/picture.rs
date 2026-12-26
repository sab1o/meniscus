//! What was cut out of the screen, on its way to the clipboard and into a file.

use std::path::PathBuf;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, FOLDERID_Screenshots, KF_FLAG_CREATE, SHGetKnownFolderPath};
use windows_core::Result;

pub struct Picture {
    pub px: Vec<u8>,
    pub w: u32,
    pub h: u32,
    /// When it was cut.
    pub since: std::time::Instant,
}

impl Picture {
    /// The box `r` of the screen, in its pixels; where there is a `path`, only what lies within it. `fetch`
    /// gives the pixels of a box that lies on the screen: left, top, width, height.
    pub fn cut((w, h): (u32, u32), r: (f32, f32, f32, f32), path: &[(f32, f32)], fetch: impl FnOnce((u32, u32, u32, u32)) -> Option<Vec<u8>>) -> Option<Self> {
        let since = std::time::Instant::now();
        let edge = |v: f32, most: u32| (v.round().max(0.0) as u32).min(most);
        let (x0, y0, x1, y1) = (edge(r.0, w), edge(r.1, h), edge(r.0 + r.2, w), edge(r.1 + r.3, h));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let mut cut = Self { px: fetch((x0, y0, x1 - x0, y1 - y0))?, w: x1 - x0, h: y1 - y0, since };
        if path.len() > 2 {
            cut.within(&path.iter().map(|p| (p.0 - x0 as f32, p.1 - y0 as f32)).collect::<Vec<_>>());
        }
        Some(cut)
    }

    /// Clears what lies outside an outline, with soft edges.
    fn within(&mut self, path: &[(f32, f32)]) {
        const FINE: usize = 4;
        let wide = self.w as usize;
        for (y, row) in self.px.chunks_exact_mut(wide * 4).enumerate() {
            let mut seen = vec![0.0f32; wide];
            for part in 0..FINE {
                let at = y as f32 + (part as f32 + 0.5) / FINE as f32;
                let mut cross: Vec<f32> = (0..path.len())
                    .filter_map(|i| {
                        let (a, b) = (path[i], path[(i + 1) % path.len()]);
                        ((a.1 <= at) != (b.1 <= at)).then(|| a.0 + (at - a.1) / (b.1 - a.1) * (b.0 - a.0))
                    })
                    .collect();
                cross.sort_by(f32::total_cmp);
                for pair in cross.chunks_exact(2) {
                    let (from, to) = (pair[0].clamp(0.0, wide as f32), pair[1].clamp(0.0, wide as f32));
                    for (x, s) in seen.iter_mut().enumerate().take(to.ceil() as usize).skip(from as usize) {
                        *s += (to.min(x as f32 + 1.0) - from.max(x as f32)).max(0.0) / FINE as f32;
                    }
                }
            }
            for (p, s) in row.chunks_exact_mut(4).zip(seen) {
                p[3] = (s.min(1.0) * 255.0).round() as u8;
            }
        }
    }

    /// As it is drawn. Most pictures have nothing clear, and are not copied for it.
    pub fn premultiplied(&self) -> std::borrow::Cow<'_, [u8]> {
        if self.px.chunks_exact(4).all(|p| p[3] == 255) {
            return (&self.px[..]).into();
        }
        let mut out = self.px.clone();
        for p in out.chunks_exact_mut(4).filter(|p| p[3] != 255) {
            let a = u32::from(p[3]);
            (0..3).for_each(|i| p[i] = (u32::from(p[i]) * a / 255) as u8);
        }
        out.into()
    }

    /// To the clipboard, and into a file for the picture in the corner. `keep`: where Windows keeps
    /// screenshots, else among what is thrown away some day.
    pub fn hand_out(&self, keep: bool) -> Option<String> {
        // SAFETY: COM of this thread, balanced below.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let out = (|| {
            let png = self.png().ok()?;
            crate::fileops::give_picture(&png, self.w, self.h, &self.px);
            super::lap(self.since, "copied after the cut");
            let to = place(keep)?;
            std::fs::write(&to, &png).ok()?;
            super::lap(self.since, &format!("kept {}", to.display()));
            Some(to.to_string_lossy().into_owned())
        })();
        if com {
            // SAFETY: as above.
            unsafe { CoUninitialize() };
        }
        out
    }

    pub fn png(&self) -> Result<Vec<u8>> {
        png(&self.px, self.w, self.h)
    }
}

/// A box out of the pixels of a picture `w` wide, for pictures and tests.
pub fn part_of(px: &[u8], w: u32, (x, y, cw, ch): (u32, u32, u32, u32)) -> Option<Vec<u8>> {
    let row = |r: u32| ((y + r) * w + x) as usize * 4;
    Some((0..ch).flat_map(|r| px[row(r)..row(r) + cw as usize * 4].iter().copied()).collect())
}

pub fn png(px: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    packed(px, w, h, false)
}

/// As a PNG, or as a JPEG, where what is clear is white.
pub fn packed(px: &[u8], w: u32, h: u32, jpeg: bool) -> Result<Vec<u8>> {
    // SAFETY: WIC calls on objects made here, with a buffer of the picture's size; the stream is read
    // back into one as long as it says it is.
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = StructuredStorage::CreateStreamOnHGlobal(Default::default(), true)?;
        let encoder = wic.CreateEncoder(if jpeg { &GUID_ContainerFormatJpeg } else { &GUID_ContainerFormatPng }, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows_core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        if jpeg {
            let mut format = GUID_WICPixelFormat24bppBGR;
            frame.SetPixelFormat(&mut format)?;
            let flat: Vec<u8> = px.chunks_exact(4).flat_map(|p| { let a = u32::from(p[3]); [0, 1, 2].map(|i| ((u32::from(p[i]) * a + 255 * (255 - a)) / 255) as u8) }).collect();
            frame.WritePixels(h, w * 3, &flat)?;
        } else {
            let mut format = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut format)?;
            frame.WritePixels(h, w * 4, px)?;
        }
        frame.Commit()?;
        encoder.Commit()?;
        let mut end = STATSTG::default();
        stream.Stat(&mut end, STATFLAG_NONAME)?;
        let mut out = vec![0u8; end.cbSize as usize];
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut got = 0;
        stream.Read(out.as_mut_ptr().cast(), out.len() as u32, Some(&mut got)).ok()?;
        out.truncate(got as usize);
        Ok(out)
    }
}

/// A name that is free, by the time.
fn place(keep: bool) -> Option<PathBuf> {
    // SAFETY: a string of the shell, freed after it was copied.
    let known = |id| unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s.map(PathBuf::from)
    };
    let folder = if keep { known(&FOLDERID_Screenshots).or_else(|| Some(known(&FOLDERID_Pictures)?.join("Screenshots")))? } else { std::env::temp_dir().join("Meniscus") };
    std::fs::create_dir_all(&folder).ok()?;
    // SAFETY: a plain query.
    let t = unsafe { GetLocalTime() };
    let name = format!("Screenshot {}-{:02}-{:02} {:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    std::iter::once(folder.join(format!("{name}.png"))).chain((2..99).map(|n| folder.join(format!("{name} ({n}).png")))).find(|p| !p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_cut_out() {
        let (w, h) = (40u32, 30u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % w) as u8, (i / w) as u8, 9, 255]).collect();
        let part = |b| part_of(&px, w, b);
        let c = Picture::cut((w, h), (10.0, 5.0, 8.0, 6.0), &[], part).unwrap();
        assert_eq!((c.w, c.h, &c.px[..4], &c.px[c.px.len() - 4..]), (8, 6, &[10, 5, 9, 255][..], &[17, 10, 9, 255][..]));
        // Beyond the edge there is nothing.
        assert_eq!(Picture::cut((w, h), (35.0, 25.0, 20.0, 20.0), &[], part).map(|c| (c.w, c.h)), Some((5, 5)));
        assert!(Picture::cut((w, h), (50.0, 5.0, 8.0, 6.0), &[], part).is_none());
        // Within a triangle: its middle is there, the corner opposite is clear.
        let c = Picture::cut((w, h), (0.0, 0.0, 20.0, 20.0), &[(0.0, 0.0), (20.0, 0.0), (0.0, 20.0)], part).unwrap();
        let alpha = |x: usize, y: usize| c.px[(y * 20 + x) * 4 + 3];
        assert_eq!((alpha(3, 3), alpha(18, 18)), (255, 0));
        assert!((60..200).contains(&alpha(10, 9)) || (60..200).contains(&alpha(9, 10)));
        assert_eq!(c.premultiplied()[(18 * 20 + 18) * 4], 0);
    }

    #[test]
    fn it_becomes_a_png() {
        // SAFETY: COM of this thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        let c = Picture { px: [1, 2, 3, 255].repeat(50 * 20), w: 50, h: 20, since: std::time::Instant::now() };
        let png = c.png().unwrap();
        assert_eq!(&png[1..4], b"PNG");
        assert_eq!(&png[16..24], &[0, 0, 0, 50, 0, 0, 0, 20]);
    }
}
