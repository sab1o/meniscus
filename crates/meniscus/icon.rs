// The icon of Meniscus, drawn while the program and its setup are built. Taken in by both build scripts.

const SIZES: [u32; 7] = [16, 20, 24, 32, 48, 64, 256];

fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = clamp01((x - edge0) / (edge1 - edge0));
    t * t * (3.0 - 2.0 * t)
}

/// The same step in the same place, `soft` times as wide: 1 is as the small sizes need it, less is crisper.
fn edge(soft: f32, edge0: f32, edge1: f32, x: f32) -> f32 {
    let (mid, half) = ((edge0 + edge1) / 2.0, (edge1 - edge0) / 2.0 * soft);
    smoothstep(mid - half, mid + half, x)
}

/// Signed distance to a rounded square centered at (0, 0) with half-size `h` and corner radius `r`.
fn sd_super_round_rect(x: f32, y: f32, h: f32, r: f32) -> f32 {
    let qx = x.abs() - (h - r);
    let qy = y.abs() - (h - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    // Superellipse-like corner smoothing matching iOS/macOS tiles.
    let corner = (ox.powf(2.4) + oy.powf(2.4)).powf(1.0 / 2.4);
    corner + qx.max(qy).min(0.0) - r
}

/// Renders one pixel (straight RGBA, 0..1) of Meniscus' icon at normalized coords (-1..1).
fn shade(nx: f32, ny: f32, soft: f32) -> [f32; 4] {
    let tile_d = sd_super_round_rect(nx, ny, 0.90, 0.34);
    if tile_d > 0.04 {
        return [0.0; 4];
    }
    // What fades out on both sides is a finer line where it is crisp.
    let thin = 0.45 + 0.55 * soft;
    let tile_a = 1.0 - edge(soft, -0.015, 0.015, tile_d);

    // Soft blue-to-violet gradient background with subtle top glow.
    let g = clamp01((nx * 0.45 + ny * 0.72 + 0.58) / 1.35);
    let mut r = 0.06 + (0.48 - 0.06) * g;
    let mut gr = 0.56 + (0.28 - 0.56) * g;
    let mut b = 1.00 + (0.94 - 1.00) * g;

    // Gentle radial cyan highlight in the upper-left corner.
    let glow = (1.0 - ((nx + 0.35).hypot(ny + 0.42) / 1.15)).max(0.0).powi(2);
    r += 0.16 * glow;
    gr += 0.24 * glow;
    b += 0.05 * glow;

    // Subtle bright inner rim along the rounded square border.
    let rim = (1.0 - edge(soft, 0.0, 0.045 * thin, (tile_d + 0.045 * thin - 0.02).abs())) * 0.24;
    r += rim;
    gr += rim;
    b += rim;

    // Clear glass lens / drop centered slightly low for balance.
    let lx = nx;
    let ly = ny - 0.02;
    let rad = 0.56;
    let d_lens = lx.hypot(ly) - rad;
    if d_lens < 0.05 {
        let lens_a = 1.0 - edge(soft, -0.012, 0.012, d_lens);
        // Dark translucent glass depth inside the lens so the bright meniscus pops clearly at 16 px.
        let inner = clamp01(1.0 - (lx.hypot(ly) / rad).powi(2));
        let lr = r * 0.76 + 0.16 * inner;
        let lg = gr * 0.78 + 0.20 * inner;
        let lb = b * 0.88 + 0.22 * inner;
        r = r + (lr - r) * lens_a * 0.52;
        gr = gr + (lg - gr) * lens_a * 0.52;
        b = b + (lb - b) * lens_a * 0.52;

        // Curved liquid meniscus surface filling the lower half of the lens.
        let tx = clamp01(lx / rad * 0.5 + 0.5) * 2.0 - 1.0;
        let surf_y = 0.07 + 0.15 * (1.0 - tx * tx).max(0.0).powf(0.85);
        let below = edge(soft, -0.015, 0.015, ly - surf_y) * lens_a;
        let depth = clamp01((ly - surf_y) / (rad - 0.05));
        let wr = 0.28 + 0.52 * (1.0 - depth);
        let wg = 0.74 + 0.24 * (1.0 - depth);
        let wb = 1.00;
        r = r + (wr - r) * below * 0.62;
        gr = gr + (wg - gr) * below * 0.62;
        b = b + (wb - b) * below * 0.62;

        // Bright curved meniscus line right along the liquid surface.
        let line_d = (ly - surf_y).abs();
        let men = (1.0 - edge(soft, 0.016, 0.055, line_d)) * lens_a * 0.92;
        r = r + (1.0 - r) * men;
        gr = gr + (1.0 - gr) * men;
        b = b + (1.0 - b) * men;

        // Upper-left specular highlight crescent inside the lens.
        let spec_c = ((nx + 0.20).hypot(ny + 0.24) - 0.14).abs();
        let spec = (1.0 - edge(soft, 0.0, 0.09 * thin, spec_c)) * lens_a * smoothstep(0.12, -0.22, nx + ny) * 0.45;
        r = r + (1.0 - r) * spec;
        gr = gr + (1.0 - gr) * spec;
        b = b + (1.0 - b) * spec;

        // Crisp white outer rim around the glass lens.
        let ring = (1.0 - edge(soft, 0.022, 0.068, d_lens.abs())) * 0.88;
        r = r + (1.0 - r) * ring;
        gr = gr + (1.0 - gr) * ring;
        b = b + (1.0 - b) * ring;
    }

    [clamp01(r), clamp01(gr), clamp01(b), tile_a]
}

/// Renders top-down straight RGBA pixels (`size * size * 4` bytes) with premultiplied-safe supersampling.
fn render_rgba(size: u32) -> Vec<u8> {
    let ss = if size <= 64 { 3u32 } else { 2u32 };
    let inv = 1.0 / (ss * ss) as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let mut sum = [0.0f32; 4];
            for sy in 0..ss {
                for sx in 0..ss {
                    let nx = ((px as f32 + (sx as f32 + 0.5) / ss as f32) / size as f32) * 2.0 - 1.0;
                    let ny = ((py as f32 + (sy as f32 + 0.5) / ss as f32) / size as f32) * 2.0 - 1.0;
                    let p = shade(nx, ny, 1.0);
                    let a = p[3];
                    sum[0] += p[0] * a;
                    sum[1] += p[1] * a;
                    sum[2] += p[2] * a;
                    sum[3] += a;
                }
            }
            let a = (sum[3] * inv).clamp(0.0, 1.0);
            let ch = |c: f32| if a > 0.0 { (c * inv / a * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
            out.extend([ch(sum[0]), ch(sum[1]), ch(sum[2]), (a * 255.0).round() as u8]);
        }
    }
    out
}

/// Renders a single uncompressed 32-bit BGRA DIB icon frame (for legacy small .ico sizes).
fn render_dib(size: u32) -> Vec<u8> {
    let rgba = render_rgba(size);
    let stride = (size * 4) as usize;
    let mask_stride = (size.div_ceil(32) * 4) as usize;
    let mut dib = Vec::with_capacity(40 + rgba.len() + mask_stride * size as usize);
    dib.extend(40u32.to_le_bytes());
    dib.extend(size.to_le_bytes());
    dib.extend((size * 2).to_le_bytes()); // color + mask height
    dib.extend(1u16.to_le_bytes()); // planes
    dib.extend(32u16.to_le_bytes()); // bpp
    dib.extend(0u32.to_le_bytes()); // BI_RGB
    dib.extend((size * size * 4).to_le_bytes());
    dib.extend([0u8; 16]);
    for py in (0..size as usize).rev() {
        for px in rgba[py * stride..(py + 1) * stride].chunks_exact(4) {
            dib.extend([px[2], px[1], px[0], px[3]]);
        }
    }
    dib.resize(dib.len() + mask_stride * size as usize, 0);
    dib
}

/// The larger ones as PNG: a tenth of the size, and Windows reads them as well.
fn render_png(size: u32) -> Vec<u8> {
    use std::io::Write;
    let rgba = render_rgba(size);
    let row = (size * 4) as usize;
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    for y in 0..size as usize {
        // Each dot told by what it differs from the one above it.
        let told: Vec<u8> = (y * row..(y + 1) * row).map(|i| rgba[i].wrapping_sub(if y > 0 { rgba[i - row] } else { 0 })).collect();
        packed.write_all(&[2]).and_then(|()| packed.write_all(&told)).expect("pack the icon");
    }
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    // Eight bits for each of four colours.
    let head = [&size.to_be_bytes()[..], &size.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    for (kind, data) in [(b"IHDR", head), (b"IDAT", packed.finish().expect("pack the icon")), (b"IEND", Vec::new())] {
        let part = [&kind[..], &data].concat();
        let mut sum = flate2::Crc::new();
        sum.update(&part);
        png.extend((data.len() as u32).to_be_bytes());
        png.extend(part);
        png.extend(sum.sum().to_be_bytes());
    }
    png
}

fn write_ico(path: &std::path::Path) {
    let frames: Vec<(u32, Vec<u8>)> = SIZES.iter().map(|&s| (s, if s >= 48 { render_png(s) } else { render_dib(s) })).collect();
    let mut ico = Vec::new();
    ico.extend(0u16.to_le_bytes()); // reserved
    ico.extend(1u16.to_le_bytes()); // ICO type
    ico.extend((frames.len() as u16).to_le_bytes());
    let mut offset = 6u32 + 16 * frames.len() as u32;
    for (s, data) in &frames {
        let dim = if *s >= 256 { 0u8 } else { *s as u8 };
        ico.extend([dim, dim, 0, 0]);
        ico.extend(1u16.to_le_bytes()); // planes
        ico.extend(32u16.to_le_bytes()); // bpp
        ico.extend((data.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in frames {
        ico.extend(data);
    }
    fs::write(path, ico).expect("write meniscus.ico");
}
