// The logo of the README, the icon of the app drawn large and with crisp edges. In Git Bash:
//   rustc -O dev/logo.rs -o target/dev/logo.exe && target/dev/logo.exe | ffmpeg -y -f rawvideo -pix_fmt rgba -s 768x768 -i - media/logo.png
#![allow(dead_code)]
use std::{fs, io::Write};

include!("../crates/meniscus/icon.rs");

fn main() {
    const SIZE: u32 = 768;
    const FINE: u32 = 3;
    let mut all = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut sum = [0f32; 4];
            for i in 0..FINE * FINE {
                let at = |p: u32, s: u32| (p as f32 + (s as f32 + 0.5) / FINE as f32) / SIZE as f32 * 2.0 - 1.0;
                let p = shade(at(x, i % FINE), at(y, i / FINE), 0.1);
                for (s, c) in sum.iter_mut().zip([p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]]) {
                    *s += c;
                }
            }
            let a = sum[3].max(1e-6);
            all.extend([sum[0] / a, sum[1] / a, sum[2] / a, sum[3] / (FINE * FINE) as f32].map(|c| (c * 255.0).round() as u8));
        }
    }
    std::io::stdout().write_all(&all).expect("write the logo");
}
