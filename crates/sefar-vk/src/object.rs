// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What a program makes and holds by a number: the address of a box here.
//! As Vulkan has it, the program says when each goes away, and never uses
//! one after that. Whatever it says about sizes and places is checked.
use crate::{
    card,
    format::{Color, Kind, kind},
    paint::Drawing,
    record::Cmd,
    vk::*,
};
use sefar_3d::{Layout, shared::Canvas};
use std::{
    alloc::Layout as Room,
    collections::BTreeMap,
    sync::Mutex,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

/// The first word of what functions are called on, by which `front.rs`
/// tells ours from the other device's.
pub const TAG: u64 = 0x5EFA_0001_5EFA_0001;

#[repr(C)]
pub struct Tagged<T> {
    pub tag: u64,
    pub own: T,
}
pub struct Device {
    pub queue: Tagged<()>,
}
pub struct Commands {
    pub list: Vec<Cmd>,
}

pub fn hold<T>(v: T) -> u64 {
    Box::into_raw(Box::new(v)) as u64
}
/// # Safety
/// `h` is one that `hold::<T>` gave and that was not let go.
pub unsafe fn get<'a, T>(h: u64) -> &'a T {
    unsafe { &*(h as *const T) }
}
/// # Safety
/// As `get`; and nobody else looks at it.
pub unsafe fn get_mut<'a, T>(h: u64) -> &'a mut T {
    unsafe { &mut *(h as *mut T) }
}
/// # Safety
/// As `get`, or 0.
pub unsafe fn let_go<T>(h: u64) {
    if h != 0 {
        drop(unsafe { Box::from_raw(h as *mut T) });
    }
}

/// Always cleared first: nothing of another page is ever in it.
pub struct Memory {
    pub at: *mut u8,
    pub size: usize,
    /// In what is shared with the graphics card.
    shared: bool,
}
const EACH: usize = 4096;
impl Memory {
    /// `shared`: where the graphics card finds it, if there is room.
    pub fn new(size: u64, shared: bool) -> Option<Self> {
        let size = usize::try_from(size).ok().filter(|s| *s > 0)?;
        if shared && let Some(at) = card::take(size) {
            return Some(Self {
                at,
                size,
                shared: true,
            });
        }
        let room = Room::from_size_align(size, EACH).ok()?;
        let at = unsafe { std::alloc::alloc_zeroed(room) };
        (!at.is_null()).then_some(Self {
            at,
            size,
            shared: false,
        })
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        if self.shared {
            return card::give_back(self.at, self.size);
        }
        if let Ok(room) = Room::from_size_align(self.size, EACH) {
            unsafe { std::alloc::dealloc(self.at, room) };
        }
    }
}

/// A part of a memory, checked to lie in it.
#[derive(Clone, Copy)]
pub struct Bound {
    at: *mut u8,
    len: usize,
}
impl Bound {
    pub const NONE: Self = Self {
        at: core::ptr::null_mut(),
        len: 0,
    };
    /// # Safety
    /// `memory` is held.
    pub unsafe fn new(memory: u64, offset: u64, size: u64) -> Option<Self> {
        let m = unsafe { get::<Memory>(memory) };
        let (from, len) = (usize::try_from(offset).ok()?, usize::try_from(size).ok()?);
        let end = from.checked_add(len)?;
        (end <= m.size).then(|| Self {
            at: unsafe { m.at.add(from) },
            len,
        })
    }
    /// The bytes `from..from + len`, or fewer where it ends before.
    ///
    /// # Safety
    /// The memory is held, and no other slice of these bytes is in use.
    pub unsafe fn part<'a>(&self, from: usize, len: usize) -> &'a mut [u8] {
        let from = from.min(self.len);
        let len = len.min(self.len - from);
        if len == 0 {
            return &mut [];
        }
        unsafe { core::slice::from_raw_parts_mut(self.at.add(from), len) }
    }
    /// The same in words, from a word on.
    ///
    /// # Safety
    /// As `part`.
    pub unsafe fn words<'a, T: Word>(&self, from: usize, len: usize) -> &'a mut [T] {
        let bytes = unsafe { self.part(from * size_of::<T>(), len * size_of::<T>()) };
        if !(bytes.as_ptr() as usize).is_multiple_of(align_of::<T>()) {
            return &mut [];
        }
        let n = bytes.len() / size_of::<T>();
        unsafe { core::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast(), n) }
    }
}
/// Any bits are one of these.
pub trait Word {}
impl Word for u8 {}
impl Word for u32 {}
impl Word for f32 {}

pub struct Buffer {
    pub size: u64,
    pub at: Bound,
}

pub struct Image {
    pub kind: Kind,
    pub layout: Layout,
    pub at: Bound,
    pub turn: card::Turn,
    /// Four samples a pixel: four pictures, all changed by a draw at once.
    pub four: bool,
    /// In lines after all: the graphics card draws no more, or never did
    /// here.
    flat: AtomicBool,
}

/// Depths or stencils line by line, or colours of four samples, which lie
/// one picture after the other. Out of tiles these are a copy, which goes
/// back if it was changed.
pub struct Lines<'a, T: Copy> {
    own: Vec<T>,
    there: &'a mut [T],
    back: Option<(&'a Image, bool)>,
}
impl<T: Copy> core::ops::Deref for Lines<'_, T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        match self.back {
            Some(_) => &self.own,
            None => self.there,
        }
    }
}
impl<T: Copy> core::ops::DerefMut for Lines<'_, T> {
    fn deref_mut(&mut self) -> &mut [T] {
        match &mut self.back {
            Some((_, changed)) => {
                *changed = true;
                &mut self.own
            }
            None => self.there,
        }
    }
}
impl<T: Copy> Drop for Lines<'_, T> {
    fn drop(&mut self) {
        if let Some((i, true)) = self.back {
            for (n, v) in self.own.iter().enumerate() {
                let (x, y) = (n % i.pitch(), (n / i.pitch()) as u32);
                let high = i.layout.height;
                let at = i.tile::<T>(x as u32, y % high, y / high);
                if let Some(to) = self.there.get_mut(at) {
                    *to = *v;
                }
            }
        }
    }
}

impl Image {
    pub fn new(c: &ImageCreateInfo) -> Result<Self, &'static str> {
        let kind = kind(c.format).ok_or("a picture of this format")?;
        let cube = c.array_layers == 6 && c.extent.width == c.extent.height;
        if c.image_type != IMAGE_TYPE_2D || c.extent.depth != 1 {
            return Err("a picture with a depth");
        }
        if !cube && c.array_layers != 1 {
            return Err("a list of pictures");
        }
        let layout = Layout {
            width: c.extent.width,
            height: c.extent.height,
            levels: c.mip_levels,
            cube,
        };
        if !layout.fits() {
            return Err("a picture of this size");
        }
        let four = match c.samples {
            SAMPLE_COUNT_1_BIT => false,
            SAMPLE_COUNT_4_BIT if card::four().is_some() && layout.plain() => true,
            _ => return Err("a picture of several samples"),
        };
        Ok(Self {
            four,
            kind,
            layout,
            at: Bound::NONE,
            turn: card::Turn::default(),
            flat: AtomicBool::new(false),
        })
    }
    /// Its memory is known, and cleared.
    pub fn bind(&mut self, at: Bound) {
        self.at = at;
        // Where no card looks, tiles only cost time.
        *self.flat.get_mut() = card::place(at.at).is_none();
    }
    /// Depths and stencils lie as the graphics card wants them, and so does
    /// all that has several samples.
    pub fn tiled(&self) -> bool {
        (self.color().is_none() || self.four)
            && self.layout.plain()
            && card::on()
            && !self.flat.load(Ordering::Acquire)
    }
    /// Lines out of tiles; `before`: where its part begins, in bytes.
    unsafe fn copied<T: Word + Copy>(&self, before: usize) -> Option<Vec<T>> {
        let there: &mut [T] = unsafe { self.at.words(before / size_of::<T>(), usize::MAX / 8) };
        let (w, h) = (self.layout.width, self.layout.height);
        let all = (0..self.samples()).flat_map(|s| (0..h).map(move |y| (y, s)));
        all.flat_map(|(y, s)| (0..w).map(move |x| (x, y, s)))
            .map(|(x, y, s)| there.get(self.tile::<T>(x, y, s)).copied())
            .collect()
    }
    pub fn samples(&self) -> u32 {
        if self.four { 4 } else { 1 }
    }
    /// The processor's turn; and once the graphics card draws no more,
    /// tiles only cost time.
    unsafe fn mine(&self) {
        card::for_processor(self, true);
        if !self.tiled() || !card::gone() {
            return;
        }
        if self.color().is_some() {
            let own = unsafe { self.copied::<u32>(0) };
            self.flat.store(true, Ordering::Release);
            if let Some(own) = own {
                unsafe { self.at.words(0, own.len()) }.copy_from_slice(&own);
            }
            return;
        }
        let [deep, marks] = self.places();
        let deep = deep.and_then(|n| unsafe { self.copied::<f32>(n) });
        let marks = marks.and_then(|n| unsafe { self.copied::<u8>(n) });
        self.flat.store(true, Ordering::Release);
        let after = deep.as_ref().map_or(0, |d| d.len() * 4);
        if let Some(own) = deep {
            unsafe { self.at.words(0, own.len()) }.copy_from_slice(&own);
        }
        if let Some(own) = marks {
            unsafe { self.at.words(after, own.len()) }.copy_from_slice(&own);
        }
    }
    /// Texels of all together.
    fn texels(&self) -> usize {
        match self.color() {
            _ if self.four => self.pitch() * self.layout.height as usize * 4,
            // With what cards read further than anybody asks.
            Some(_) if card::on() => self.layout.words(),
            _ => self.pitch() * self.layout.lines() as usize,
        }
    }
    /// In tiles: where the depths and the stencils begin, and the end.
    fn parts(&self) -> [usize; 3] {
        let bytes = |(pitch, lines): (u32, u32)| (pitch * lines) as usize;
        let lies = self.lies();
        let Kind::Depth { depth, stencil } = self.kind else {
            return [0, 0, lies.color_words() * 4];
        };
        let deep = usize::from(depth > 0) * bytes(lies.depths());
        let deep = deep.next_multiple_of(EACH);
        let all = deep + usize::from(stencil) * bytes(lies.stencils());
        [0, deep, all.next_multiple_of(EACH)]
    }
    /// The byte where the depths are, and the stencils.
    pub fn places(&self) -> [Option<usize>; 2] {
        let Kind::Depth { depth, stencil } = self.kind else {
            return [None; 2];
        };
        let [first, second, _] = self.parts();
        [(depth > 0).then_some(first), stencil.then_some(second)]
    }
    /// How its tiles lie.
    fn lies(&self) -> Canvas {
        Canvas {
            width: self.layout.width,
            height: self.layout.height,
            color: 0,
            pitch: 0,
            rgba: true,
            depth: None,
            stencil: None,
            turned: card::turned(),
            four: self.four.then(|| card::four().unwrap_or(0)),
        }
    }
    /// Which number of its part one is.
    fn tile<T>(&self, x: u32, y: u32, sample: u32) -> usize {
        let lies = self.lies();
        match size_of::<T>() {
            4 if self.color().is_some() => lies.color_at(x, y, sample),
            4 => lies.depth_at(x, y, sample),
            _ => lies.stencil_at(x, y, sample),
        }
    }
    pub fn bytes(&self) -> u64 {
        if self.tiled() {
            return self.parts()[2] as u64;
        }
        let each = match self.kind {
            Kind::Color(_) => 4,
            Kind::Depth { depth, stencil } => usize::from(depth > 0) * 4 + usize::from(stencil),
        };
        (self.texels() * each) as u64
    }
    /// Where it is, and how many bytes.
    pub fn span(&self) -> (*mut u8, usize) {
        (self.at.at, self.at.len)
    }
    pub fn color(&self) -> Option<Color> {
        match self.kind {
            Kind::Color(c) => Some(c),
            _ => None,
        }
    }
    /// The first texel of a level of a side, among all.
    pub fn first(&self, side: u32, level: u32) -> usize {
        let (x, y) = self.layout.place(side, level);
        y as usize * self.pitch() + x as usize
    }
    /// Texels from line to line, also of [`Lines`].
    pub fn pitch(&self) -> usize {
        match self.color() {
            _ if self.four => self.layout.width as usize,
            Some(_) if card::on() => self.layout.width.next_multiple_of(16) as usize,
            _ => self.layout.wide() as usize,
        }
    }
    pub fn has(&self, side: u32, level: u32) -> bool {
        side < self.layout.sides() && level < self.layout.levels
    }
    /// Colours of a picture with four samples.
    ///
    /// # Safety
    /// As [`Bound::part`].
    pub unsafe fn samples_from(&self) -> Option<Lines<'_, u32>> {
        if self.color().is_none() || !self.four {
            return None;
        }
        unsafe {
            self.mine();
            self.lines(0, 0, 0)
        }
    }
    /// From a level's first texel on. Nothing of a picture with samples.
    ///
    /// # Safety
    /// As [`Bound::part`].
    pub unsafe fn texels_from<'a>(&self, side: u32, level: u32) -> &'a mut [u32] {
        if self.color().is_none() || self.four || !self.has(side, level) {
            return &mut [];
        }
        card::for_processor(self, true);
        let first = self.first(side, level);
        unsafe { self.at.words(first, self.texels() - first) }
    }
    /// Only to look at.
    ///
    /// # Safety
    /// As [`Bound::part`].
    pub unsafe fn texels_in<'a>(&self, side: u32, level: u32) -> &'a [u32] {
        if self.color().is_none() || self.four || !self.has(side, level) {
            return &[];
        }
        card::for_processor(self, false);
        let first = self.first(side, level);
        unsafe { self.at.words(first, self.texels() - first) }
    }
    /// # Safety
    /// As [`Bound::part`].
    pub unsafe fn depth_from(&self, side: u32, level: u32) -> Option<Lines<'_, f32>> {
        let Kind::Depth { depth: 1.., .. } = self.kind else {
            return None;
        };
        unsafe {
            self.mine();
            self.lines(side, level, 0)
        }
    }
    /// # Safety
    /// As [`Bound::part`].
    pub unsafe fn stencil_from(&self, side: u32, level: u32) -> Option<Lines<'_, u8>> {
        let Kind::Depth {
            depth,
            stencil: true,
        } = self.kind
        else {
            return None;
        };
        unsafe { self.mine() };
        let before = match self.tiled() {
            true => self.parts()[1],
            false if depth > 0 => self.texels() * 4,
            false => 0,
        };
        unsafe { self.lines(side, level, before) }
    }
    unsafe fn lines<T: Word + Copy>(
        &self,
        side: u32,
        level: u32,
        before: usize,
    ) -> Option<Lines<'_, T>> {
        if !self.has(side, level) {
            return None;
        }
        if !self.tiled() {
            let before = before / size_of::<T>();
            let first = self.first(side, level);
            return Some(Lines {
                own: Vec::new(),
                there: unsafe { self.at.words(before + first, self.texels() - first) },
                back: None,
            });
        }
        Some(Lines {
            own: unsafe { self.copied(before) }?,
            there: unsafe { self.at.words(before / size_of::<T>(), usize::MAX / 8) },
            back: Some((self, false)),
        })
    }
    /// Colours or depths, as a program looks at them; depths in tiles only
    /// as a copy.
    ///
    /// # Safety
    /// As [`Bound::part`].
    pub unsafe fn seen_from(&self, side: u32, level: u32) -> (&[u32], Vec<u32>) {
        if self.color().is_some() {
            return (unsafe { self.texels_in(side, level) }, Vec::new());
        }
        match unsafe { self.depth_from(side, level) } {
            Some(d) if self.tiled() => (&[], d.iter().map(|v| v.to_bits()).collect()),
            Some(_) => {
                let first = self.first(side, level);
                let all = unsafe { self.at.words(first, self.texels() - first) };
                (all, Vec::new())
            }
            None => (&[], Vec::new()),
        }
    }
}

pub struct View {
    pub image: u64,
    /// Of a kind no program here looks at: only an error if it is used.
    pub odd: bool,
    pub cube: bool,
    /// The format it is looked at in.
    pub format: i32,
    /// For red, green, blue and opacity: 0 to 3 of the texel, or `ZERO`,
    /// or `ONE`.
    pub swizzle: [u8; 4],
    pub level: u32,
    pub levels: u32,
    pub side: u32,
}
pub const ZERO: u8 = 4;
pub const ONE: u8 = 5;
pub const PLAIN: [u8; 4] = [0, 1, 2, 3];

pub struct Sampler {
    pub mag: bool,
    pub min: bool,
    pub linear_levels: bool,
    pub wrap: [sefar_3d::Wrap; 2],
    pub most_level: f32,
}

#[derive(Clone, Copy)]
pub enum Given {
    Nothing,
    Buffer {
        buffer: u64,
        offset: u64,
        range: u64,
        /// Its place among the offsets given when it is bound.
        moves: bool,
    },
    Picture {
        view: u64,
        sampler: u64,
    },
}
pub struct SetLayout {
    /// binding, type, count
    pub bindings: Vec<(u32, i32, u32)>,
}
pub struct Set {
    pub layout: Vec<(u32, i32, u32)>,
    /// By binding and number in it.
    pub given: BTreeMap<(u32, u32), Given>,
}
pub struct Pool {
    pub sets: Mutex<Vec<u64>>,
}
pub struct CommandPool {
    pub buffers: Mutex<Vec<usize>>,
}

pub struct Module {
    pub words: Vec<u32>,
}
pub struct Pipeline {
    /// Or why it cannot draw.
    pub drawing: Result<Drawing, &'static str>,
}

#[derive(Clone, Copy)]
pub struct Attachment {
    pub clear: bool,
    pub clear_stencil: bool,
}
#[derive(Clone, Default)]
pub struct Subpass {
    /// Numbers of attachments.
    pub color: Option<u32>,
    pub depth: Option<u32>,
    /// Where the colours' samples are put together in the end.
    pub resolve: Option<u32>,
}
pub struct Pass {
    pub attachments: Vec<Attachment>,
    pub subpasses: Vec<Subpass>,
}
pub struct Frame {
    pub views: Vec<u64>,
}
/// A fence, a semaphore or an event.
pub struct Flag(pub AtomicBool);
pub struct Queries {
    /// The value, and whether it is there.
    pub all: Vec<(AtomicU64, AtomicBool)>,
}

pub fn view(c: &ImageViewCreateInfo) -> Result<View, &'static str> {
    let image = unsafe { get::<Image>(c.image) };
    let r = &c.subresource_range;
    let (level, side) = (r.base_mip_level, r.base_array_layer);
    if !image.has(side, level) {
        return Err("a view outside its picture");
    }
    let whole = image.layout.levels - level;
    let levels = match r.level_count {
        REMAINING_MIP_LEVELS => whole,
        n => n.min(whole),
    };
    let cube = c.view_type == IMAGE_VIEW_TYPE_CUBE;
    let odd = !cube && c.view_type != IMAGE_VIEW_TYPE_2D || cube && !image.layout.cube;
    let has = image.color().map_or([true; 4], |c| c.has());
    let one = |n: usize, s: i32| -> u8 {
        let from = match s {
            COMPONENT_SWIZZLE_ZERO => return ZERO,
            COMPONENT_SWIZZLE_ONE => return ONE,
            COMPONENT_SWIZZLE_R => 0,
            COMPONENT_SWIZZLE_G => 1,
            COMPONENT_SWIZZLE_B => 2,
            COMPONENT_SWIZZLE_A => 3,
            _ => n,
        };
        match has[from] {
            true => from as u8,
            false if from == 3 => ONE,
            false => ZERO,
        }
    };
    let s = &c.components;
    Ok(View {
        image: c.image,
        odd,
        cube,
        format: c.format,
        swizzle: [one(0, s.r), one(1, s.g), one(2, s.b), one(3, s.a)],
        level,
        levels: levels.max(1),
        side,
    })
}
