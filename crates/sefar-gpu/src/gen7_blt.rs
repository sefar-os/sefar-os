// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Intel Ivy Bridge PRM vol. 1 part 4, §§1.9.8 and 1.9.14.
//! Encode linear XRGB8888 blits only. No MMIO and no command submission.
//! Addresses are offsets in a driver-owned graphics address space, never
//! CPU pointers. Submission still requires pinned objects and engine recovery.

#[derive(Clone, Copy)]
pub struct Surface {
    base: u32,
    end: u64,
    width: u32,
    height: u32,
    pitch: u32,
}

#[derive(Clone, Copy)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

const XY: u32 = (2 << 29) | (3 << 20);
const DEPTH_32: u32 = 3 << 24;

impl Surface {
    pub fn new(base: u32, width: u32, height: u32, pitch: u32, bytes: u64) -> Option<Self> {
        let len = u64::from(height) * u64::from(pitch);
        let end = u64::from(base).checked_add(len)?;
        if !base.is_multiple_of(4096)
            || !(1..=4096).contains(&width)
            || !(1..=4096).contains(&height)
            || pitch < width * 4
            || pitch > i16::MAX as u32
            || !pitch.is_multiple_of(4)
            || len > bytes
            || end > 1 << 32
        {
            return None;
        }
        Some(Self {
            base,
            end,
            width,
            height,
            pitch,
        })
    }

    fn corners(self, r: Rect) -> Option<(u32, u32)> {
        let right = r.x.checked_add(r.w)?;
        let bottom = r.y.checked_add(r.h)?;
        if r.w == 0 || r.h == 0 || right > self.width || bottom > self.height {
            return None;
        }
        Some(((r.y << 16) | r.x, (bottom << 16) | right))
    }

    pub fn fill(self, rect: Rect, rgb: u32) -> Option<[u32; 6]> {
        let (tl, br) = self.corners(rect)?;
        Some([
            XY | (0x50 << 22) | 4,
            DEPTH_32 | (0xf0 << 16) | self.pitch,
            tl,
            br,
            self.base,
            rgb & 0x00ff_ffff,
        ])
    }

    pub fn copy_from(self, src: Surface, area: Rect, x: u32, y: u32) -> Option<[u32; 8]> {
        // Distinct overlapping views may have different row layouts.
        if u64::from(self.base) < src.end
            && u64::from(src.base) < self.end
            && (self.base != src.base || self.pitch != src.pitch)
        {
            return None;
        }
        let (origin, _) = src.corners(area)?;
        let (tl, br) = self.corners(Rect { x, y, ..area })?;
        // This encoding copies forward. Never overwrite source pixels
        // before they have been read during a downward/rightward scroll.
        if self.base == src.base
            && x.abs_diff(area.x) < area.w
            && y.abs_diff(area.y) < area.h
            && (y > area.y || (y == area.y && x > area.x))
        {
            return None;
        }
        Some([
            XY | (0x53 << 22) | 6,
            DEPTH_32 | (0xcc << 16) | self.pitch,
            tl,
            br,
            self.base,
            origin,
            src.pitch,
            src.base,
        ])
    }

    /// Stage the changed regions of a separate back buffer. Return no
    /// packets on a malformed frame; the caller can fall back to the CPU.
    /// No registers or GPU mappings are touched here.
    pub fn stage_damage(
        self,
        src: Surface,
        areas: &[Rect],
        packets: &mut [[u32; 8]],
    ) -> Option<u64> {
        if areas.is_empty()
            || areas.len() > packets.len()
            || (u64::from(self.base) < src.end && u64::from(src.base) < self.end)
        {
            return None;
        }
        let mut bytes = 0u64;
        for &area in areas {
            self.corners(area)?;
            src.corners(area)?;
            bytes = bytes.checked_add(u64::from(area.w) * u64::from(area.h) * 4)?;
        }
        for (packet, &area) in packets.iter_mut().zip(areas) {
            *packet = self.copy_from(src, area, area.x, area.y)?;
        }
        Some(bytes)
    }
}

/// One 4 KiB BCS ring and one independent completion page, each at a
/// GGTT page boundary. Only one outstanding frame. The backend must own
/// both mappings, zero the completion page initially, publish the words
/// before writing TAIL, and retain all pages until completion or reset.
pub struct Queue {
    ring: u32,
    completion: u32,
    tail: usize,
    serial: u32,
    pending: Option<u64>,
    stopped: bool,
}

#[derive(Debug, PartialEq)]
pub enum Progress {
    Idle,
    Waiting,
    ResetRequired,
}

pub struct Submission {
    pub tail_bytes: u32,
    pub fence: u32,
    pub bytes: u64,
}

impl Queue {
    pub fn new(ring: u32, completion: u32) -> Option<Self> {
        if ring == completion || (ring | completion) & 4095 != 0 {
            return None;
        }
        Some(Self {
            ring,
            completion,
            tail: 0,
            serial: 0,
            pending: None,
            stopped: false,
        })
    }

    /// An expired fence is not proof of engine idle. Block reuse even
    /// if a late completion eventually arrives. Fall back on a *separate*
    /// CPU surface until the hardware backend has quiesced the old one.
    pub fn poll(&mut self, observed: u32, now_us: u64) -> Progress {
        if !self.stopped
            && let Some(deadline) = self.pending
        {
            if observed == self.serial {
                self.pending = None;
            } else if now_us >= deadline {
                self.stopped = true;
            }
        }
        if self.stopped {
            Progress::ResetRequired
        } else if self.pending.is_some() {
            Progress::Waiting
        } else {
            Progress::Idle
        }
    }

    /// Build a frame in a CPU shadow of the ring. Leave at least one
    /// cache line unused and keep every packet and tail QWord aligned.
    pub fn stage(
        &mut self,
        words: &mut [u32; 1024],
        dst: Surface,
        src: Surface,
        damage: &[Rect],
        deadline_us: u64,
    ) -> Option<Submission> {
        if self.pending.is_some() || self.stopped || deadline_us == 0 {
            return None;
        }
        for base in [self.ring, self.completion] {
            for surface in [src, dst] {
                if u64::from(base) < surface.end && u64::from(surface.base) < u64::from(base) + 4096
                {
                    return None;
                }
            }
        }
        let fence = self.serial.checked_add(1)?;
        let mut packets = [[0u32; 8]; 32];
        let bytes = dst.stage_damage(src, damage, &mut packets)?;
        let count = damage.len() * 8 + 4;
        // MI_NOOP through the end if the next frame would straddle wrap.
        if self.tail + count > words.len() {
            words[self.tail..].fill(0);
            self.tail = 0;
        }
        for packet in &packets[..damage.len()] {
            words[self.tail..self.tail + 8].copy_from_slice(packet);
            self.tail += 8;
        }
        // IVB PRM vol 1 part 4 §2.2.5: MI_FLUSH_DW, post-sync QWord
        // store into GGTT. Page alignment also satisfies the bit 5 erratum.
        words[self.tail..self.tail + 4].copy_from_slice(&[
            (0x26 << 23) | (1 << 14) | 2,
            self.completion | 4,
            fence,
            0,
        ]);
        self.tail = (self.tail + 4) % words.len();
        self.serial = fence;
        self.pending = Some(deadline_us);
        Some(Submission {
            tail_bytes: (self.tail * 4) as u32,
            fence,
            bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fenced_frames_wrap_and_expired_frames_block_reuse() {
        let a = Surface::new(0, 64, 16, 256, 4096).unwrap();
        let b = Surface::new(4096, 64, 16, 256, 4096).unwrap();
        let r = Rect {
            x: 1,
            y: 2,
            w: 5,
            h: 3,
        };
        let mut words = [0xdeadbeef; 1024];
        let mut queue = Queue::new(8192, 12288).unwrap();
        for n in 1..=86 {
            let frame = queue.stage(&mut words, a, b, &[r], 100).unwrap();
            let start = frame.tail_bytes as usize / 4 - 12;
            if n == 86 {
                assert_eq!(start, 0);
                assert_eq!(words[1020..], [0; 4]);
            }
            assert_eq!(&words[start..start + 8], &a.copy_from(b, r, 1, 2).unwrap());
            assert_eq!(&words[start + 8..start + 12], &[0x13004002, 0x3004, n, 0]);
            assert_eq!(frame.fence, n);
            assert_eq!(frame.bytes, 60);
            assert_eq!(queue.poll(n - 1, 99), Progress::Waiting);
            assert!(queue.stage(&mut words, a, b, &[r], 200).is_none());
            assert_eq!(queue.poll(n, 100), Progress::Idle);
        }
        queue.stage(&mut words, a, b, &[r], 200).unwrap();
        assert_eq!(queue.poll(86, 200), Progress::ResetRequired);
        assert_eq!(queue.poll(87, 201), Progress::ResetRequired);
        assert!(queue.stage(&mut words, a, b, &[r], 300).is_none());
    }

    #[test]
    fn refuses_command_or_fence_alias_and_invalid_regions_atomically() {
        let a = Surface::new(0, 64, 16, 256, 4096).unwrap();
        let b = Surface::new(4096, 64, 16, 256, 4096).unwrap();
        let r = Rect {
            x: 0,
            y: 0,
            w: 64,
            h: 16,
        };
        assert!(Queue::new(8192, 8192).is_none());
        assert!(Queue::new(8192, 12289).is_none());
        let mut words = [0xdeadbeef; 1024];
        for (ring, status) in [(0, 8192), (4096, 8192), (8192, 4096), (8192, 0)] {
            let mut q = Queue::new(ring, status).unwrap();
            assert!(q.stage(&mut words, a, b, &[r], 80).is_none());
        }
        let mut q = Queue::new(8192, 12288).unwrap();
        assert!(q.stage(&mut words, a, b, &[r; 33], 80).is_none());
        assert!(
            q.stage(&mut words, a, b, &[r, Rect { x: 1, ..r }], 80)
                .is_none()
        );
        assert_eq!(words, [0xdeadbeef; 1024]);
    }

    #[test]
    fn damage_is_atomic_and_uses_each_pitch() {
        let front = Surface::new(0, 64, 32, 256, 8192).unwrap();
        let back = Surface::new(8192, 64, 32, 320, 10240).unwrap();
        let r = Rect {
            x: 3,
            y: 4,
            w: 11,
            h: 6,
        };
        let mut out = [[0; 8]; 2];
        assert_eq!(
            front.stage_damage(back, &[r, Rect { x: 62, ..r }], &mut out),
            None
        );
        assert_eq!(front.stage_damage(back, &[r; 3], &mut out), None);
        assert_eq!(front.stage_damage(front, &[r], &mut out), None);
        assert_eq!(out, [[0; 8]; 2]);
        assert_eq!(
            front.stage_damage(back, &[r, Rect { x: 40, ..r }], &mut out),
            Some(528)
        );
        assert_eq!(out[0][2], out[0][5]);
        assert_eq!(out[1][2], 0x40028);
        assert_eq!(out[1][6], 320);
        assert_eq!(out[1][1] & 0xffff, 256);
        assert!(front.copy_from(front, r, 4, 4).is_none());
        assert!(front.copy_from(front, r, 3, 5).is_none());
        assert!(front.copy_from(front, r, 3, 3).is_some());
    }

    #[test]
    fn encodes_linear_fill_and_copy_with_padded_pitch() {
        let dst = Surface::new(0x8000, 50, 40, 256, 10240).unwrap();
        let src = Surface::new(0x1000, 32, 32, 128, 4096).unwrap();
        let r = Rect {
            x: 2,
            y: 4,
            w: 30,
            h: 10,
        };
        assert_eq!(
            dst.fill(r, 0xff010203),
            Some([0x54300004, 0x03f00100, 0x40002, 0xe0020, 0x8000, 0x010203])
        );
        assert_eq!(
            dst.copy_from(src, r, 20, 30),
            Some([
                0x54f00006, 0x03cc0100, 0x1e0014, 0x280032, 0x8000, 0x40002, 128, 0x1000
            ])
        );
        assert!(dst.copy_from(src, r, 21, 30).is_none());
        assert!(dst.copy_from(src, Rect { x: 3, ..r }, 0, 0).is_none());
        assert!(dst.fill(Rect { x: u32::MAX, ..r }, 0).is_none());
        assert!(dst.fill(Rect { h: 0, ..r }, 0).is_none());
    }

    #[test]
    fn rejects_invalid_surfaces_and_aliases() {
        assert!(Surface::new(0xfffff000, 100, 100, 400, 40000).is_none());
        assert!(Surface::new(0x1000, 100, 100, 400, 39999).is_none());
        assert!(Surface::new(0x1000, 100, 100, 399, 40000).is_none());
        let a = Surface::new(0x1000, 64, 64, 256, 16384).unwrap();
        let b = Surface::new(0x2000, 64, 64, 256, 16384).unwrap();
        let r = Rect {
            x: 0,
            y: 1,
            w: 64,
            h: 63,
        };
        assert!(a.copy_from(b, r, 0, 0).is_none());
        assert!(a.copy_from(a, r, 0, 0).is_some());
    }
}
