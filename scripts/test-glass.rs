// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

// The glass of the desktop on the host (scripts/test-glass.sh): its own tests,
// and with arguments one pane drawn over a picture of raw 0x00RRGGBB pixels.
#[path = "../userspace/gui/src/glass.rs"]
pub mod glass;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let r = (self.x + self.w).min(o.x + o.w);
        let b = (self.y + self.h).min(o.y + o.h);
        Rect::new(x, y, (r - x).max(0), (b - y).max(0))
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

fn main() {
    use glass::{Behind, Pane, Rim, Sun, mix};
    let a: Vec<String> = std::env::args().collect();
    let read = |p: &str| -> Vec<u32> {
        let d = std::fs::read(p).unwrap();
        d.chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    };
    let (soft, body) = (read(&a[1]), read(&a[2]));
    let n: Vec<i32> = a[4..].iter().map(|v| v.parse().unwrap()).collect();
    let (w, h) = (n[0], n[1]);
    let rim = Rim::new(n[7], n[8]);
    let p = Pane {
        r: Rect::new(n[2], n[3], n[4], n[5]),
        radius: n[6],
        rim: &rim,
        tint: n[9] as u32,
        cover: n[10] as u32,
        edge_cover: n[11] as u32,
        sun: Sun::at(n[12]),
        calm: 256,
        light: n[13] != 0,
    };
    let b = Behind { soft: &soft, body: &body, w, h };
    let out = std::cell::RefCell::new(vec![0u32; (w * h) as usize]);
    let start = std::time::Instant::now();
    for _ in 0..50 {
        p.draw(
            &b,
            Rect::new(0, 0, w, h),
            |x, y, c, a| out.borrow_mut()[(y * w + x) as usize] = c | (a.min(255) << 24),
            |y, from, to| {
                let mut o = out.borrow_mut();
                for x in from..to {
                    let i = (y * w + x) as usize;
                    o[i] = mix(body[i], p.tint, p.cover) | 255 << 24;
                }
            },
        );
    }
    println!("{} us a pane", start.elapsed().as_micros() / 50);
    let bytes: Vec<u8> = out.borrow().iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(&a[3], bytes).unwrap();
}
