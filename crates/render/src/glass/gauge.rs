//! How bright what lies behind the glass is, place by place: a few rows of it, read back a frame later.

use super::gpu::{Canvas, made};
use crate::Device;
use super::geometry::Rect;
use windows::Win32::Graphics::Direct3D11::*;
use windows::core::Result;

const ROWS: u32 = 48;
const COLS: usize = 48;
/// One pixel in so many of a row says enough.
const STEP: usize = 6;

/// Which picture, in which state.
type Key = (usize, u64);

#[derive(Default)]
pub struct Gauge {
    near: Option<(ID3D11Texture2D, u32)>,
    asked: Option<(Key, [u32; 3])>,
    of: Option<(Key, [u32; 3])>,
    cells: Vec<u8>,
}

impl Gauge {
    /// Looks at `under` where `state` says that it is another one than the last time. `now`: the answer is needed
    /// for this frame. True while one is on its way.
    pub fn look(&mut self, dev: &Device, under: &Canvas, state: u64, now: bool) -> bool {
        self.look_at(dev, (under.id(), state), now, || Ok((under.texture()?, under.size(), under.top())))
    }

    /// The same of any picture: itself, its size, and the row of the screen it begins at.
    pub(super) fn look_at(&mut self, dev: &Device, key: Key, now: bool, under: impl FnOnce() -> Result<(ID3D11Texture2D, (u32, u32), u32)>) -> bool {
        if self.asked.is_some() && self.answer(dev, now).is_err() {
            self.asked = None;
        }
        if self.asked.is_none() && self.of.is_none_or(|o| o.0 != key) {
            if under().and_then(|under| self.ask(dev, under, key)).is_err() {
                self.of = Some((key, [0; 3]));
                return false;
            }
            if now && self.answer(dev, true).is_err() {
                self.asked = None;
            }
        }
        self.asked.is_some()
    }

    fn ask(&mut self, dev: &Device, (from, (w, h), top): (ID3D11Texture2D, (u32, u32), u32), key: Key) -> Result<()> {
        if self.near.as_ref().is_none_or(|n| n.1 != w) {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: a plain query.
            unsafe { from.GetDesc(&mut desc) };
            let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: ROWS, MipLevels: 1, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..desc };
            let mut near = None;
            // SAFETY: `near` lives through the call.
            unsafe { dev.d3d().CreateTexture2D(&desc, None, Some(&mut near))? };
            self.near = Some((made(near)?, w));
        }
        let Some((near, _)) = &self.near else { return Ok(()) };
        dev.with_dxgi(|| {
            // SAFETY: under the device's lock; every row lies in the picture and in what it goes into.
            unsafe {
                let ctx = dev.d3d().GetImmediateContext()?;
                for row in 0..ROWS {
                    let y = (row * 2 + 1) * h / (ROWS * 2);
                    let part = D3D11_BOX { left: 0, top: y, front: 0, right: w, bottom: y + 1, back: 1 };
                    ctx.CopySubresourceRegion(near, 0, 0, row, 0, &from, 0, Some(&part));
                }
            }
            Ok(())
        })?;
        self.asked = Some((key, [top, w, h]));
        Ok(())
    }

    /// Takes the answer where it is there. `wait`: for it.
    fn answer(&mut self, dev: &Device, wait: bool) -> Result<()> {
        let Some((near, w)) = &self.near else { return Ok(()) };
        let (w, cells) = (*w as usize, &mut self.cells);
        let there = dev.with_dxgi(|| {
            // SAFETY: under the device's lock; the rows are read while the texture made here is mapped.
            unsafe {
                let ctx = dev.d3d().GetImmediateContext()?;
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                let flags = if wait { 0 } else { D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32 };
                match ctx.Map(near, 0, D3D11_MAP_READ, flags, Some(&mut map)) {
                    Err(e) if e.code() == windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING => return Ok(false),
                    other => other?,
                }
                cells.clear();
                for row in 0..ROWS as usize {
                    let line = std::slice::from_raw_parts(map.pData.cast::<u8>().add(row * map.RowPitch as usize), w * 4);
                    cells.extend((0..COLS).map(|c| {
                        let (mut sum, mut n) = (0, 0);
                        for px in line[c * w / COLS * 4..((c + 1) * w / COLS).max(c * w / COLS + 1).min(w) * 4].chunks_exact(4).step_by(STEP) {
                            sum += 18 * u32::from(px[0]) + 183 * u32::from(px[1]) + 54 * u32::from(px[2]);
                            n += 1;
                        }
                        (sum / (n * 255).max(1)) as u8
                    }));
                }
                ctx.Unmap(near, 0);
            }
            Ok(true)
        })?;
        if there {
            self.of = self.asked.take();
        }
        Ok(())
    }

    /// From black, 0, to white, 1, behind `r`, in pixels of the screen. None where nothing is known.
    pub fn over(&self, r: Rect) -> Option<f32> {
        let (_, [top, w, h]) = self.of.filter(|o| o.1[2] > 0 && !self.cells.is_empty())?;
        let (cw, ch) = (w as f32 / COLS as f32, h as f32 / ROWS as f32);
        let y = r.y - top as f32;
        let cells = |from: f32, to: f32, each: f32, n: usize| {
            let first = ((from / each).floor().max(0.0) as usize).min(n - 1);
            first..((to / each).ceil().max(0.0) as usize).clamp(first + 1, n)
        };
        if y + r.h <= 0.0 || y >= h as f32 || r.right() <= 0.0 || r.x >= w as f32 {
            return None;
        }
        let (cols, rows) = (cells(r.x, r.right(), cw, COLS), cells(y, y + r.h, ch, ROWS as usize));
        let n = (cols.len() * rows.len()) as f32;
        let sum: u32 = rows.flat_map(|y| cols.clone().map(move |x| (x, y))).map(|(x, y)| u32::from(self.cells[y * COLS + x])).sum();
        Some(sum as f32 / n / 255.0)
    }

    /// Nothing is drawn for a while: what was seen stays known.
    pub fn rest(&mut self) {
        if self.asked.is_none() {
            self.near = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_tells_the_dark_half_from_the_bright_one() {
        let dev = Device::new().unwrap();
        let (w, h) = (640u32, 360u32);
        let px: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [20, 20, 20, 255] } else { [240, 240, 240, 255] }).collect();
        let c = Canvas::of_pixels(&dev, w, h, &px).unwrap();
        let mut g = Gauge::default();
        assert!(g.over(Rect::new(0.0, 0.0, 10.0, 10.0)).is_none());
        assert!(!g.look(&dev, &c, 0, true));
        let of = |x: f32| g.over(Rect::new(x, 100.0, 200.0, 40.0)).unwrap();
        assert!((of(20.0) - 20.0 / 255.0).abs() < 0.01 && (of(400.0) - 240.0 / 255.0).abs() < 0.01, "{} {}", of(20.0), of(400.0));
        assert!((of(220.0) - 130.0 / 255.0).abs() < 0.1);
        // Without waiting the answer comes a little later.
        assert!(g.over(Rect::new(0.0, 400.0, 10.0, 10.0)).is_none());
        let mut tries = 0;
        while g.look(&dev, &c, 1, false) {
            tries += 1;
            assert!(tries < 1000);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}
