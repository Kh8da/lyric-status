//! Plain pictures.

/// Pixels are 0xAARRGGBB, top row first, colours already multiplied by alpha.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Image {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Image {
    pub fn new(w: i32, h: i32) -> Self {
        Self { w, h, px: vec![0; w.max(0) as usize * h.max(0) as usize] }
    }

    /// A smaller version that fills `w` by `h`, cutting off whatever does not fit.
    pub fn fitted(&self, w: i32, h: i32) -> Image {
        if self.w <= 0 || self.h <= 0 {
            return Image::default();
        }
        let k = (self.w as f32 / w as f32).min(self.h as f32 / h as f32);
        let (ox, oy) = ((self.w as f32 - w as f32 * k) / 2., (self.h as f32 - h as f32 * k) / 2.);
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let mut s = [0u32; 3];
                for i in 0..36 {
                    let sx = ox + (x as f32 + (i % 6) as f32 / 6. + 0.08) * k;
                    let sy = oy + (y as f32 + (i / 6) as f32 / 6. + 0.08) * k;
                    let p = self.px[(sy as i32).min(self.h - 1) as usize * self.w as usize + (sx as i32).min(self.w - 1) as usize];
                    s[0] += p >> 16 & 255;
                    s[1] += p >> 8 & 255;
                    s[2] += p & 255;
                }
                px.push(0xFF00_0000 | s[0] / 36 << 16 | s[1] / 36 << 8 | s[2] / 36);
            }
        }
        Image { w, h, px }
    }
}

/// Keeps a picture in `target/look` for a person to look at.
#[cfg(test)]
pub fn look(img: &Image, name: &str) {
    let mut raw = vec![];
    for row in img.px.chunks_exact(img.w as usize) {
        raw.push(0);
        row.iter().for_each(|p| raw.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
    }
    // Uncompressed blocks, which every reader takes.
    let mut z = vec![0x78, 1];
    let mut parts = raw.chunks(65535).peekable();
    while let Some(c) = parts.next() {
        z.push(parts.peek().is_none() as u8);
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(c);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), x| ((a + *x as u32) % 65521, (b + a + *x as u32) % 65521));
    z.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let head = [&(img.w as u32).to_be_bytes()[..], &(img.h as u32).to_be_bytes()[..], &[8, 2, 0, 0, 0]].concat();
    for (kind, data) in [(b"IHDR", head), (b"IDAT", z), (b"IEND", vec![])] {
        out.extend((data.len() as u32).to_be_bytes());
        let body = [&kind[..], &data[..]].concat();
        let crc = body.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
        out.extend(body);
        out.extend((!crc).to_be_bytes());
    }
    let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/look");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(format!("{name}.png")), out).unwrap();
}

/// Lays a floating panel on a made-up desktop, for `look`.
#[cfg(test)]
pub fn on_desk(s: &crate::ui::Sprite) -> Image {
    let (w, h) = (s.img.w, s.img.h);
    let desk = |i: i32| 0xFF00_0000 | (44 + (i % w) as u32 / 9) << 16 | (62 + (i / w) as u32 / 12) << 8 | (110 - (i % w) as u32 / 16);
    let px = s.img.px.iter().zip(0..).map(|(p, i)| crate::ui::over(desk(i), *p, 256)).collect();
    Image { w, h, px }
}
