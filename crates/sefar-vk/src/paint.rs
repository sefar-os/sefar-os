// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! Pipelines, and carrying out what was recorded.
use crate::{
    card::{self, Goal},
    format::{Kind, Vertex},
    meter::{self, Refused},
    object::*,
    record::{Cmd, Mark},
    say,
    vk::*,
};
use sefar_3d::{
    Area, Attribute, Blend, Change, Compare, Cover, Cull, Depth, Draw, Factor, Finished, Format,
    Indices, Layout, Levels, Live, Look, Marks, Offset, PUSH, Pipeline as Shapes, Program,
    Reference, Renderer, Small, State, Stencil, Sum, Target, Texture, Topology, shader::Special,
    wire::Stored,
};
use std::{
    collections::BTreeMap,
    ffi::CStr,
    ops::Range,
    sync::{Arc, Mutex, atomic::Ordering},
};

/// Most a program can push.
pub const PUSHED: usize = 128;

/// One input of the vertex program: from which list of vertices, and how.
struct Input {
    location: u32,
    binding: u32,
    offset: usize,
    shape: Vertex,
}

/// What a picture that is drawn into, and those that are looked at, change
/// in the programs.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Kept {
    /// Red comes first in the picture; the renderer puts blue there.
    red_first: bool,
    has: [bool; 4],
    vertex: Vec<[u8; 4]>,
    pixel: Vec<[u8; 4]>,
}

pub struct Drawing {
    plain: Shapes,
    others: Mutex<BTreeMap<Kept, Arc<Shapes>>>,
    /// The graphics card did not take a draw with it.
    refused: Refused,
    inputs: Vec<Input>,
    /// By number: bytes from one to the next, and whether they are for
    /// instances.
    lists: BTreeMap<u32, (usize, bool)>,
    topology: Topology,
    /// It draws four samples a pixel, and which of them.
    four: Option<Cover>,
    /// The program asks for the vertex's own number.
    by_number: bool,
    /// Where they are not set by a command.
    viewport: Option<Viewport>,
    scissor: Option<Rect2D>,
    /// Depths are moved.
    moves: bool,
    /// Where they are not set by a command: how far, the colour given, and
    /// the three numbers for stencils.
    live: Live,
    changes: Changes,
}
/// What is set by commands.
struct Changes {
    offset: bool,
    mix: bool,
    read: bool,
    write: bool,
    value: bool,
}

/// `void main() {}` for pixels.
const NOTHING: [u32; 32] = [
    0x0723_0203,
    0x0001_0000,
    0,
    6,
    0,
    // Shader; logical addresses, GLSL's memory.
    2 << 16 | 17,
    1,
    3 << 16 | 14,
    0,
    1,
    // The program 4 is "main" for pixels, counted from above.
    5 << 16 | 15,
    4,
    4,
    u32::from_le_bytes(*b"main"),
    0,
    3 << 16 | 16,
    4,
    7,
    // 2 is void, 3 a function of nothing.
    2 << 16 | 19,
    2,
    3 << 16 | 33,
    3,
    2,
    5 << 16 | 54,
    2,
    4,
    0,
    3,
    2 << 16 | 248,
    5,
    // Back, and its end.
    1 << 16 | 253,
    1 << 16 | 56,
];

/// # Safety
/// As Vulkan says for a `VkGraphicsPipelineCreateInfo`.
pub unsafe fn drawing(c: &GraphicsPipelineCreateInfo) -> Result<Drawing, &'static str> {
    unsafe {
        let mut programs: [Option<&[u32]>; 2] = [None, None];
        for s in slice(c.p_stages, c.stage_count) {
            let n = match s.stage {
                SHADER_STAGE_VERTEX_BIT => 0,
                SHADER_STAGE_FRAGMENT_BIT => 1,
                _ => return Err("a program of another stage"),
            };
            if s.p_specialization_info
                .as_ref()
                .is_some_and(|s| s.map_entry_count > 0)
            {
                return Err("programs with numbers given later");
            }
            if CStr::from_ptr(s.p_name) != c"main" {
                return Err("a program whose start is not called main");
            }
            programs[n] = Some(&get::<Module>(s.module).words);
        }
        let vertex = programs[0].ok_or("a pipeline without a vertex program")?;
        // Without one only depths and stencils change.
        let pixel = programs[1].unwrap_or(&NOTHING);
        let changes = |what: i32| {
            (c.p_dynamic_state.as_ref())
                .is_some_and(|d| slice(d.p_dynamic_states, d.dynamic_state_count).contains(&what))
        };
        let form = c.p_input_assembly_state.as_ref().ok_or("no topology")?;
        let topology = match form.topology {
            PRIMITIVE_TOPOLOGY_TRIANGLE_LIST => Topology::Triangles,
            PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP => Topology::Strip,
            PRIMITIVE_TOPOLOGY_TRIANGLE_FAN => Topology::Fan,
            PRIMITIVE_TOPOLOGY_POINT_LIST => Topology::Points,
            PRIMITIVE_TOPOLOGY_LINE_LIST => Topology::Lines,
            PRIMITIVE_TOPOLOGY_LINE_STRIP => Topology::LineStrip,
            _ => return Err("a topology like this"),
        };
        if form.primitive_restart_enable != 0 {
            return Err("strips that start again");
        }
        let faces = c.p_rasterization_state.as_ref().ok_or("no faces")?;
        if faces.rasterizer_discard_enable != 0 {
            return Err("drawing without pixels");
        }
        if faces.polygon_mode != 0 {
            return Err("triangles that are not filled");
        }
        let mut state = State {
            cull: match faces.cull_mode {
                CULL_MODE_NONE => Cull::None,
                CULL_MODE_FRONT_BIT => Cull::Front,
                CULL_MODE_BACK_BIT => Cull::Back,
                _ => Cull::Both,
            },
            front_against_clock: faces.front_face == FRONT_FACE_COUNTER_CLOCKWISE,
            ..State::default()
        };
        let four = match c.p_multisample_state.as_ref() {
            Some(m) if m.rasterization_samples == SAMPLE_COUNT_4_BIT => Some(Cover {
                mask: m.p_sample_mask.as_ref().map_or(15, |v| *v as u8 & 15),
                by_opacity: m.alpha_to_coverage_enable != 0,
                opaque: m.alpha_to_one_enable != 0,
            }),
            Some(m) if m.rasterization_samples > SAMPLE_COUNT_1_BIT => {
                return Err("this many samples");
            }
            _ => None,
        };
        let mut live = Live::default();
        if faces.depth_bias_enable != 0 {
            live.offset.steps = faces.depth_bias_constant_factor;
            live.offset.slope = faces.depth_bias_slope_factor;
        }
        if let Some(d) = c.p_depth_stencil_state.as_ref() {
            if d.stencil_test_enable != 0 {
                state.stencil = Some([stencil(&d.front)?, stencil(&d.back)?]);
                live.marks = [&d.front, &d.back].map(|s| Marks {
                    read: s.compare_mask as u8,
                    write: s.write_mask as u8,
                    value: s.reference as u8,
                });
            }
            if d.depth_test_enable != 0 {
                state.depth = Some(Depth {
                    test: compare(d.depth_compare_op)?,
                    write: d.depth_write_enable != 0,
                });
            }
        }
        if let Some(b) = c.p_color_blend_state.as_ref() {
            live.mix = b.blend_constants;
            if b.logic_op_enable != 0 {
                return Err("colours put together bit by bit");
            }
            if let Some(b) = slice(b.p_attachments, b.attachment_count).first() {
                state.write = [0, 1, 2, 3].map(|n| b.color_write_mask >> n & 1 != 0);
                if b.blend_enable != 0 {
                    let all = |from, sum, to| {
                        Ok::<_, &'static str>((factor(from)?, add(sum)?, factor(to)?))
                    };
                    state.blend = Some(Blend {
                        color: all(
                            b.src_color_blend_factor,
                            b.color_blend_op,
                            b.dst_color_blend_factor,
                        )?,
                        alpha: all(
                            b.src_alpha_blend_factor,
                            b.alpha_blend_op,
                            b.dst_alpha_blend_factor,
                        )?,
                    });
                }
            }
        }
        if programs[1].is_none() {
            state.write = [false; 4];
        }
        // The vertices are put together here, in one shape.
        let mut plain = Shapes::new(vertex, pixel, 0, &[], state)?;
        let mut inputs = Vec::new();
        let mut lists = BTreeMap::new();
        if let Some(v) = c.p_vertex_input_state.as_ref() {
            for a in slice(
                v.p_vertex_attribute_descriptions,
                v.vertex_attribute_description_count,
            ) {
                if !plain.vertex.inputs.iter().any(|i| i.location == a.location) {
                    continue;
                }
                plain.attributes.push(Attribute {
                    location: a.location,
                    offset: inputs.len() as u32 * 16,
                    format: Format::Float(4),
                });
                inputs.push(Input {
                    location: a.location,
                    binding: a.binding,
                    offset: a.offset as usize,
                    shape: Vertex::new(a.format).ok_or("vertices of this format")?,
                });
            }
            for b in slice(
                v.p_vertex_binding_descriptions,
                v.vertex_binding_description_count,
            ) {
                let each = b.input_rate == VERTEX_INPUT_RATE_INSTANCE;
                lists.insert(b.binding, (b.stride as usize, each));
            }
        }
        plain.stride = inputs.len() as u32 * 16;
        let views = c.p_viewport_state.as_ref();
        let viewport = views.filter(|v| !changes(DYNAMIC_STATE_VIEWPORT) && v.viewport_count > 0);
        let scissor = views.filter(|v| !changes(DYNAMIC_STATE_SCISSOR) && v.scissor_count > 0);
        Ok(Drawing {
            by_number: (plain.vertex.special_in.iter()).any(|s| s.0 == Special::VertexIndex),
            plain,
            others: Mutex::default(),
            refused: Refused::default(),
            inputs,
            lists,
            topology,
            four,
            viewport: viewport.and_then(|v| v.p_viewports.as_ref()).copied(),
            scissor: scissor.and_then(|v| v.p_scissors.as_ref()).copied(),
            moves: faces.depth_bias_enable != 0,
            live,
            changes: Changes {
                offset: changes(DYNAMIC_STATE_DEPTH_BIAS),
                mix: changes(DYNAMIC_STATE_BLEND_CONSTANTS),
                read: changes(DYNAMIC_STATE_STENCIL_COMPARE_MASK),
                write: changes(DYNAMIC_STATE_STENCIL_WRITE_MASK),
                value: changes(DYNAMIC_STATE_STENCIL_REFERENCE),
            },
        })
    }
}

/// # Safety
/// `at` has `n` of them, or `n` is 0.
pub unsafe fn slice<'a, T>(at: *const T, n: u32) -> &'a [T] {
    if at.is_null() || n == 0 {
        return &[];
    }
    unsafe { core::slice::from_raw_parts(at, n as usize) }
}

fn compare(op: i32) -> Result<Compare, &'static str> {
    use Compare::*;
    let all = [
        Never,
        Less,
        Equal,
        LessEqual,
        Greater,
        NotEqual,
        GreaterEqual,
        Always,
    ];
    all.get(op as usize).copied().ok_or("a test like this")
}
fn factor(f: i32) -> Result<Factor, &'static str> {
    use Factor::*;
    let all = [
        Zero,
        One,
        Source,
        LessSource,
        Target,
        LessTarget,
        SourceAlpha,
        LessSourceAlpha,
        TargetAlpha,
        LessTargetAlpha,
        Given,
        LessGiven,
        GivenAlpha,
        LessGivenAlpha,
        Room,
    ];
    all.get(f as usize)
        .copied()
        .ok_or("mixing with a second colour")
}
fn stencil(s: &StencilOpState) -> Result<Stencil, &'static str> {
    use Change::*;
    let all = [Keep, Zero, Replace, Up, Down, Invert, UpAround, DownAround];
    let change = |op: i32| all.get(op as usize).copied().ok_or("a change like this");
    Ok(Stencil {
        test: compare(s.compare_op)?,
        fail: change(s.fail_op)?,
        behind: change(s.depth_fail_op)?,
        pass: change(s.pass_op)?,
    })
}
fn add(op: i32) -> Result<Sum, &'static str> {
    let all = [Sum::Add, Sum::Subtract, Sum::ReverseSubtract];
    all.get(op as usize)
        .copied()
        .ok_or("the larger of two colours")
}

impl Drawing {
    /// The numbers of a draw: the pipeline's own, or those of commands.
    fn live(&self, set: &Live, depths: (f32, f32), least: f32) -> Live {
        let mut live = self.live;
        live.depths = [depths.0, depths.1].map(|v| v.clamp(0.0, 1.0));
        if self.changes.offset {
            live.offset = set.offset;
        }
        live.offset.least = least;
        if !self.moves {
            live.offset = Offset::default();
        }
        if self.changes.mix {
            live.mix = set.mix;
        }
        for (m, set) in live.marks.iter_mut().zip(set.marks) {
            if self.changes.read {
                m.read = set.read;
            }
            if self.changes.write {
                m.write = set.write;
            }
            if self.changes.value {
                m.value = set.value;
            }
        }
        live
    }

    /// Its vertices are worked out here, also for the card: the program looks
    /// at pictures, or nothing is given to it.
    fn finished_here(&self) -> bool {
        !self.plain.vertex.textures.is_empty() || self.inputs.is_empty()
    }

    fn kept(&self, k: Kept) -> Arc<Shapes> {
        let mut others = self.others.lock().unwrap_or_else(|e| e.into_inner());
        let new = |k: &Kept| {
            let p = &self.plain;
            let mut pixel = p.pixel.swizzled(&k.pixel);
            let mut state = p.state;
            for (n, has) in k.has.into_iter().enumerate() {
                state.write[n] &= has;
            }
            if k.red_first {
                state.write.swap(0, 2);
                for o in &mut pixel.outputs {
                    if o.component != 3 {
                        o.component = 2 - o.component;
                    }
                }
            }
            Arc::new(Shapes {
                vertex: p.vertex.swizzled(&k.vertex),
                pixel,
                vertex_words: Vec::new(),
                pixel_words: Vec::new(),
                stride: p.stride,
                attributes: p.attributes.clone(),
                state,
                links: p.links.clone(),
            })
        };
        others.entry(k).or_insert_with_key(new).clone()
    }
}

/// A set that is bound, and what is added to its buffers.
type BoundSet = (u64, Vec<((u32, u32), u64)>);

/// What the commands so far have set.
pub struct Run {
    pass: Option<Current>,
    pipeline: u64,
    vertices: BTreeMap<u32, (u64, u64)>,
    indices: Option<(u64, u64, i32)>,
    sets: BTreeMap<u32, BoundSet>,
    pushed: [u8; PUSHED],
    viewport: Option<Viewport>,
    scissor: Option<Rect2D>,
    /// What the commands set of a pipeline's numbers.
    live: Live,
    /// Occlusion queries that count.
    counting: Vec<(u64, u32)>,
}
struct Current {
    pass: u64,
    frame: u64,
    subpass: usize,
    area: Rect2D,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            pass: None,
            pipeline: 0,
            vertices: BTreeMap::new(),
            indices: None,
            sets: BTreeMap::new(),
            pushed: [0; PUSHED],
            viewport: None,
            scissor: None,
            live: Live::default(),
            counting: Vec::new(),
        }
    }
}

/// Points, lines or triangles, as many as go to the card at once.
struct Mesh {
    topology: Topology,
    /// Numbers of vertices in their buffers.
    known: Vec<u32>,
    /// Without an order: the first of those that counts.
    first: u32,
    /// Which of `known`; for instances after the first, of all theirs.
    order: Option<Vec<u32>>,
    instances: Range<u32>,
}
impl Mesh {
    /// Corners, all instances together.
    fn count(&self) -> u32 {
        let all = self.known.len() * self.instances.len();
        self.order
            .as_ref()
            .map_or(all - self.first as usize, Vec::len) as u32
    }

    /// Parts of at most `most` words, a vertex `each` of them, in the order
    /// in which they are drawn.
    fn split(
        self,
        each: usize,
        most: usize,
        mut part: impl FnMut(&Mesh) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let words = |m: &Mesh| m.known.len() * each + m.order.as_ref().map_or(0, Vec::len);
        if self.instances.len() == 1 && words(&self) <= most {
            return part(&self);
        }
        // Without neighbours they can be put together and taken apart.
        let count = self.order.as_ref().map_or(self.known.len(), Vec::len);
        let (topology, places) = self.topology.alone(count);
        let plain = self.order.is_none() && topology == self.topology;
        let mut one = Mesh {
            topology,
            known: self.known,
            first: 0,
            order: match self.order {
                Some(list) => Some(places.iter().map(|n| list[*n as usize]).collect()),
                None if plain => None,
                None => Some(places),
            },
            instances: 0..0,
        };
        if plain {
            one.known.truncate(count - count % topology.corners());
        }
        if one.known.is_empty() {
            return Ok(());
        }
        let fits = most / words(&one).max(1);
        if fits > 0 {
            // Several instances at once.
            let list = one.order.take();
            let vertices = one.known.len() as u32;
            for from in self.instances.clone().step_by(fits) {
                let end = from.saturating_add(fits as u32).min(self.instances.end);
                one.instances = from..end;
                if one.order.as_ref().map(Vec::len)
                    != list.as_ref().map(|l| l.len() * (end - from) as usize)
                {
                    one.order = list.as_ref().map(|l| {
                        let turns = 0..end - from;
                        turns
                            .flat_map(|t| l.iter().map(move |n| n + t * vertices))
                            .collect()
                    });
                }
                part(&one)?;
            }
            return Ok(());
        }
        // Several parts of one instance, each with the vertices it uses.
        let order = one
            .order
            .unwrap_or_else(|| (0..one.known.len() as u32).collect());
        let mut place = vec![(usize::MAX, 0u32); one.known.len()];
        let mut parts = Vec::new();
        let mut now = (Vec::new(), Vec::new());
        for some in order.chunks_exact(topology.corners()) {
            if now.0.len() * each + now.1.len() + some.len() * (each + 1) > most {
                parts.push(core::mem::take(&mut now));
            }
            for &n in some {
                let known = &mut place[n as usize];
                if known.0 != parts.len() {
                    *known = (parts.len(), now.0.len() as u32);
                    now.0.push(one.known[n as usize]);
                }
                now.1.push(known.1);
            }
        }
        parts.push(now);
        let mut parts: Vec<Mesh> = parts
            .into_iter()
            .map(|(known, order)| Mesh {
                topology,
                known,
                first: 0,
                order: Some(order),
                instances: 0..0,
            })
            .collect();
        for i in self.instances {
            for m in &mut parts {
                m.instances = i..i + 1;
                part(m)?;
            }
        }
        Ok(())
    }
}

/// Which vertices a list names, each once and in rising order, and which of
/// those each of the list is.
fn numbers(list: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let (Some(&first), Some(&last)) = (list.iter().min(), list.iter().max()) else {
        return (Vec::new(), Vec::new());
    };
    let span = (last - first) as usize + 1;
    if span > list.len() * 8 + 1024 {
        // Far apart from each other.
        let mut known = list.to_vec();
        known.sort_unstable();
        known.dedup();
        let at = |v: &u32| known.partition_point(|k| k < v) as u32;
        let order = list.iter().map(at).collect();
        return (known, order);
    }
    let mut at = vec![u32::MAX; span];
    for v in list {
        at[(v - first) as usize] = 0;
    }
    let mut known = Vec::with_capacity(span);
    for (v, at) in (first..=last).zip(&mut at) {
        if *at == 0 {
            *at = known.len() as u32;
            known.push(v);
        }
    }
    let order = list.iter().map(|v| at[(v - first) as usize]).collect();
    (known, order)
}

/// Which vertices a draw is of.
enum Order<'a> {
    From(u32),
    List(&'a [u32]),
}

/// A picture in the way a program looks at it.
struct Seen {
    image: &'static Image,
    /// All of it, or this level of this side alone.
    whole: bool,
    side: u32,
    level: u32,
    width: u32,
    height: u32,
    look: Look,
    levels: u32,
    cube: bool,
}
impl Seen {
    /// Its texels, or a copy of them. `into`: what is drawn into, never at
    /// once looked at.
    unsafe fn texels(&self, into: &[*const Image]) -> (&'static [u32], Vec<u32>) {
        let (side, level) = if self.whole {
            (0, 0)
        } else {
            (self.side, self.level)
        };
        let (there, own) = unsafe { self.image.seen_from(side, level) };
        match own.is_empty() && into.contains(&(self.image as *const _)) {
            true => (&[], there.to_vec()),
            false => (there, own),
        }
    }
    /// For the graphics card.
    fn stored(&self) -> Option<Stored> {
        let at = card::place(self.image.span().0)?;
        if self.look.depth && !self.image.tiled() {
            return None;
        }
        self.whole.then_some(Stored {
            width: self.width,
            height: self.height,
            look: self.look,
            at,
            levels: self.levels,
            cube: self.cube,
            tiled: false,
        })
    }
}

impl Run {
    /// # Safety
    /// All that the command names is held, and in use by nobody else.
    pub unsafe fn go(&mut self, c: &Cmd) {
        if let Err(why) = unsafe { self.one(c) } {
            meter::count(meter::Kind::Never, why);
            say(why);
        }
    }

    unsafe fn one(&mut self, c: &Cmd) -> Result<(), &'static str> {
        unsafe {
            match c {
                Cmd::BeginPass {
                    pass,
                    frame,
                    area,
                    clear,
                } => {
                    let (p, f) = (get::<Pass>(*pass), get::<Frame>(*frame));
                    let all = p.attachments.iter().zip(clear).enumerate();
                    let all: Vec<_> = all
                        .map(|(n, (a, v))| (n as u32, *v, a.clear, a.clear_stencil))
                        .filter(|a| a.2 || a.3)
                        .collect();
                    clear_all(p.subpasses.first(), f, area, &all)?;
                    self.pass = Some(Current {
                        pass: *pass,
                        frame: *frame,
                        subpass: 0,
                        area: *area,
                    });
                }
                Cmd::NextSubpass => {
                    let pass = self.pass.as_mut().ok_or("no pass")?;
                    pass.subpass += 1;
                    let part = pass.subpass - 1;
                    pass.put_together(part)?;
                }
                Cmd::EndPass => {
                    if let Some(p) = self.pass.take() {
                        p.put_together(p.subpass)?;
                    }
                }
                Cmd::Pipeline(p) => self.pipeline = *p,
                Cmd::Vertices { first, all } => {
                    let all = (*first..).zip(all.iter().copied());
                    self.vertices.extend(all);
                }
                Cmd::Indices {
                    buffer,
                    offset,
                    kind,
                } => self.indices = Some((*buffer, *offset, *kind)),
                Cmd::Sets {
                    first,
                    sets,
                    offsets,
                } => {
                    let mut offsets = offsets.iter();
                    for (n, set) in (*first..).zip(sets) {
                        let mut more = Vec::new();
                        if *set != 0 {
                            for &(binding, kind, count) in &get::<Set>(*set).layout {
                                if !moves(kind) {
                                    continue;
                                }
                                for i in 0..count {
                                    let o = offsets.next().copied().unwrap_or(0);
                                    more.push(((binding, i), u64::from(o)));
                                }
                            }
                        }
                        self.sets.insert(n, (*set, more));
                    }
                }
                Cmd::Push { offset, bytes } => {
                    let from = *offset as usize;
                    let to = self.pushed.get_mut(from..from + bytes.len());
                    to.ok_or("too much pushed")?.copy_from_slice(bytes);
                }
                Cmd::Viewport(v) => self.viewport = Some(*v),
                Cmd::Scissor(s) => self.scissor = Some(*s),
                Cmd::Offset { constant, slope } => {
                    self.live.offset.steps = *constant;
                    self.live.offset.slope = *slope;
                }
                Cmd::Mix(color) => self.live.mix = *color,
                Cmd::Marks { faces, what, value } => {
                    for (n, m) in self.live.marks.iter_mut().enumerate() {
                        if faces >> n & 1 != 0 {
                            *match what {
                                Mark::Read => &mut m.read,
                                Mark::Write => &mut m.write,
                                Mark::Value => &mut m.value,
                            } = *value;
                        }
                    }
                }
                Cmd::Draw {
                    count,
                    instances,
                    first,
                    first_instance: i,
                } => {
                    self.draw(
                        Order::From(*first),
                        *count,
                        *i..i.saturating_add(*instances),
                    )?;
                }
                Cmd::DrawIndexed {
                    count,
                    instances,
                    first,
                    add,
                    first_instance: i,
                } => {
                    let list = self.list(*first, *count, *add)?;
                    self.draw(Order::List(&list), *count, *i..i.saturating_add(*instances))?;
                }
                Cmd::ClearAttachments { what, areas } => self.clear(what, areas)?,
                Cmd::ClearColor {
                    image,
                    color,
                    ranges,
                } => {
                    let i = get::<Image>(*image);
                    let c = i.color().ok_or("a picture without colours")?;
                    for (side, level) in ranges.iter().flat_map(|r| each(i, r)) {
                        let all = whole(i, level);
                        fill_colors(i, (side, level), &all, c.pack(*color));
                    }
                }
                Cmd::ClearDepth {
                    image,
                    value,
                    ranges,
                } => {
                    let i = get::<Image>(*image);
                    for r in ranges {
                        for (side, level) in each(i, r) {
                            let all = whole(i, level);
                            clear_depth(i, (side, level), &all, value, r.aspect_mask);
                        }
                    }
                }
                Cmd::CopyBuffer { from, to, parts } => {
                    let (from, to) = (get::<Buffer>(*from), get::<Buffer>(*to));
                    for p in parts {
                        let bytes = from
                            .at
                            .part(p.src_offset as usize, p.size as usize)
                            .to_vec();
                        let to = to.at.part(p.dst_offset as usize, bytes.len());
                        to.copy_from_slice(&bytes[..to.len()]);
                    }
                }
                Cmd::FillBuffer {
                    to,
                    offset,
                    size,
                    value,
                } => {
                    let to = get::<Buffer>(*to);
                    let size = (*size).min(to.size.saturating_sub(*offset)) as usize;
                    for b in to.at.part(*offset as usize, size).as_chunks_mut::<4>().0 {
                        b.copy_from_slice(&value.to_le_bytes());
                    }
                }
                Cmd::Upload { from, to, parts } => {
                    for p in parts {
                        copy(get(*from), get(*to), p, true)?;
                    }
                }
                Cmd::Download { from, to, parts } => {
                    card::copies("a picture read back");
                    for p in parts {
                        copy(get(*to), get(*from), p, false)?;
                    }
                }
                Cmd::CopyImage { from, to, parts } => {
                    let (from, to) = (get::<Image>(*from), get::<Image>(*to));
                    for p in parts {
                        let end = |o: Offset3D| Offset3D {
                            x: o.x.saturating_add_unsigned(p.extent.width),
                            y: o.y.saturating_add_unsigned(p.extent.height),
                            z: 1,
                        };
                        let as_blit = ImageBlit {
                            src_subresource: p.src_subresource,
                            src_offsets: [p.src_offset, end(p.src_offset)],
                            dst_subresource: p.dst_subresource,
                            dst_offsets: [p.dst_offset, end(p.dst_offset)],
                        };
                        // The bytes as they are, so no other format.
                        if from.color() == to.color() && put_over(from, to, &as_blit) {
                            continue;
                        }
                        card::copies("a picture copied into another");
                        copy_image(from, to, p)?;
                    }
                }
                Cmd::Blit {
                    from,
                    to,
                    parts,
                    linear,
                } => {
                    for p in parts {
                        if put_over(get(*from), get(*to), p) {
                            continue;
                        }
                        card::copies("a picture scaled into another");
                        blit(get(*from), get(*to), p, *linear)?;
                    }
                }
                Cmd::Resolve { from, to, parts } => {
                    for p in parts {
                        let (a, b) = (&p.src_subresource, &p.dst_subresource);
                        let to: (&Image, _, _) = (get(*to), b.base_array_layer, b.mip_level);
                        let (x, y) = (p.dst_offset.x, p.dst_offset.y);
                        let moved = (p.src_offset.x - x, p.src_offset.y - y);
                        if a.aspect_mask != IMAGE_ASPECT_COLOR_BIT {
                            return Err("samples of depths put together");
                        }
                        let r = (x, y, p.extent.width, p.extent.height);
                        resolve(get(*from), to, r, moved)?;
                    }
                }
                Cmd::Event(e, on) => get::<Flag>(*e).0.store(*on, Ordering::Release),
                Cmd::BeginQuery(q, n) => {
                    if let Some(a) = get::<Queries>(*q).all.get(*n as usize) {
                        a.0.store(0, Ordering::Release);
                    }
                    self.counting.push((*q, *n));
                }
                Cmd::EndQuery(q, n) => {
                    self.counting.retain(|c| *c != (*q, *n));
                    if let Some(a) = get::<Queries>(*q).all.get(*n as usize) {
                        a.1.store(true, Ordering::Release);
                    }
                }
                Cmd::ResetQueries(q, first, count) => {
                    let all = get::<Queries>(*q).all.iter();
                    for a in all.skip(*first as usize).take(*count as usize) {
                        a.0.store(0, Ordering::Release);
                        a.1.store(false, Ordering::Release);
                    }
                }
                Cmd::Timestamp(q, n) => {
                    if let Some(a) = get::<Queries>(*q).all.get(*n as usize) {
                        a.1.store(true, Ordering::Release);
                    }
                }
                Cmd::Missing(what) => return Err(what),
            }
            Ok(())
        }
    }

    unsafe fn list(&self, first: u32, count: u32, add: i32) -> Result<Vec<u32>, &'static str> {
        let (buffer, offset, kind) = self.indices.ok_or("no indices")?;
        let each = match kind {
            INDEX_TYPE_UINT16 => 2,
            INDEX_TYPE_UINT32 => 4,
            INDEX_TYPE_UINT8_EXT => 1,
            _ => return Err("indices like these"),
        };
        let from = offset as usize + first as usize * each;
        let bytes = unsafe { get::<Buffer>(buffer).at.part(from, count as usize * each) };
        if bytes.len() < count as usize * each {
            return Err("fewer indices than asked for");
        }
        let one = |b: &[u8]| match *b {
            [a] => a.into(),
            [a, b] => u16::from_le_bytes([a, b]).into(),
            [a, b, c, d] => u32::from_le_bytes([a, b, c, d]),
            _ => 0,
        };
        let all = bytes.chunks_exact(each);
        Ok(all.map(|b| one(b).wrapping_add_signed(add)).collect())
    }

    /// A draw, in parts that the card has room for.
    unsafe fn draw(
        &mut self,
        order: Order,
        count: u32,
        instances: Range<u32>,
    ) -> Result<(), &'static str> {
        const MOST: u32 = 1 << 24;
        if count == 0 || instances.is_empty() || self.pipeline == 0 {
            return Ok(());
        }
        if count > MOST {
            return Err("too many vertices at once");
        }
        let d = unsafe { get::<Pipeline>(self.pipeline) }.drawing.as_ref();
        let d = d.map_err(|why| *why)?;
        if d.by_number {
            // The program looks at the numbers: they stay as they are.
            let (first, last, order) = match order {
                Order::From(first) => (first, first.checked_add(count - 1), None),
                Order::List(list) => (0, list.iter().max().copied(), Some(list.to_vec())),
            };
            let last = last.filter(|n| *n < MOST).ok_or("a vertex out of range")?;
            let mut mesh = Mesh {
                topology: d.topology,
                known: (0..last + 1).collect(),
                first,
                order,
                instances: 0..0,
            };
            for i in instances {
                mesh.instances = i..i + 1;
                unsafe { self.part(d, &mesh)? };
            }
            return Ok(());
        }
        let (known, order) = match order {
            Order::From(first) => {
                let end = first.checked_add(count).ok_or("a vertex out of range")?;
                ((first..end).collect(), None)
            }
            Order::List(list) => {
                let (known, order) = numbers(list);
                (known, Some(order))
            }
        };
        let mesh = Mesh {
            topology: d.topology,
            known,
            first: 0,
            order,
            instances,
        };
        // As they come, or as the program leaves them: whichever is more.
        let each = d.inputs.len().max(match d.finished_here() {
            true => d.plain.links.len().div_ceil(4) + 2,
            false => 0,
        });
        mesh.split(each * 4, card::MOST_WORDS, |m| unsafe { self.part(d, m) })
    }

    /// One of its parts.
    unsafe fn part(&mut self, d: &Drawing, m: &Mesh) -> Result<(), &'static str> {
        unsafe {
            let now = self.pass.as_ref().ok_or("a draw outside a pass")?;
            let sub = get::<Pass>(now.pass).subpasses.get(now.subpass);
            let sub = sub.ok_or("a pass without this part")?;
            let frame = get::<Frame>(now.frame);
            let view = |n: Option<u32>| {
                let h = frame.views.get(n? as usize).filter(|h| **h != 0)?;
                Some(get::<View>(*h))
            };
            let (color, depth) = (view(sub.color), view(sub.depth));
            let to = color.or(depth).ok_or("nothing to draw into")?;
            let picture = get::<Image>(to.image);
            let (width, height) = picture.layout.size(to.level);
            if d.four.is_some() != picture.four {
                return Err("a picture of other samples than its pipeline");
            }
            let samples = picture.samples();

            // The vertices, one after the other in one shape, for each
            // instance again.
            let known = &m.known;
            let each = d.inputs.len() * 16;
            let whole = known.len() * each;
            let mut vertices = vec![0u8; whole * m.instances.len()];
            for (n, i) in d.inputs.iter().enumerate() {
                let (stride, by_instance) = d.lists.get(&i.binding).copied().unwrap_or((0, false));
                let list = self.vertices.get(&i.binding).filter(|l| l.0 != 0);
                let read = |v: u32| {
                    let nothing = [0, 0, 0, 1f32.to_bits()];
                    let Some(&(buffer, offset)) = list else {
                        return nothing;
                    };
                    let at = offset as usize + v as usize * stride + i.offset;
                    let bytes = get::<Buffer>(buffer).at.part(at, i.shape.bytes());
                    i.shape.read(bytes).unwrap_or(nothing)
                };
                let put = |vertices: &mut [u8], k: usize, four: [u32; 4]| {
                    let at = k * each + n * 16;
                    let to = vertices[at..at + 16].as_chunks_mut::<4>().0;
                    for (to, v) in to.iter_mut().zip(four) {
                        *to = v.to_le_bytes();
                    }
                };
                for (turn, instance) in m.instances.clone().enumerate() {
                    let before = turn * known.len();
                    if by_instance || stride == 0 {
                        let same = read(if by_instance { instance } else { 0 });
                        (0..known.len()).for_each(|k| put(&mut vertices, before + k, same));
                    } else if turn == 0 {
                        for (k, v) in known.iter().enumerate() {
                            put(&mut vertices, k, read(*v));
                        }
                    } else {
                        for k in 0..known.len() {
                            let at = k * each + n * 16;
                            vertices.copy_within(at..at + 16, turn * whole + at);
                        }
                    }
                }
            }
            debug_assert!(
                d.inputs
                    .iter()
                    .zip(&d.plain.attributes)
                    .all(|(i, a)| i.location == a.location)
            );

            // What the programs read.
            let [mut uniforms, mut textures] = [const { Vec::<u32>::new() }; 2];
            for p in [&d.plain.vertex, &d.plain.pixel] {
                uniforms.extend(&p.buffers);
                textures.extend(&p.textures);
            }
            for v in [&mut uniforms, &mut textures] {
                v.sort_unstable();
                v.dedup();
            }
            let uniforms: Vec<(u32, &[u8])> = (uniforms.into_iter())
                .map(|b| {
                    (
                        b,
                        if b == PUSH {
                            &self.pushed[..]
                        } else {
                            self.buffer(b)
                        },
                    )
                })
                .collect();
            let mut seen = Vec::new();
            for b in textures {
                let (view, sampler) = self.picture(b).ok_or("a texture that is not given")?;
                seen.push((b, view.swizzle, look(view, sampler)?));
            }
            let order_of = |p: &Program| {
                let one = |b: &u32| seen.iter().find(|s| s.0 == *b).map_or(PLAIN, |s| s.1);
                p.textures.iter().map(one).collect()
            };

            // Where it goes.
            let kind = color.and_then(|_| picture.color());
            if color.is_some() && kind.is_none_or(|k| to.format != k.format) {
                return Err("a picture drawn into as another format");
            }
            let mut least = 0.0;
            let state = &d.plain.state;
            let depth_used = depth.filter(|_| state.depth.is_some() || state.stencil.is_some());
            if let Some(v) = depth_used {
                let i = get::<Image>(v.image);
                let size = i.layout.size(v.level);
                if i.pitch() != width as usize || size.0 != width || size.1 < height {
                    return Err("a depth of another size than the colours");
                }
                if i.four != picture.four || i.four && size.1 != height {
                    return Err("a depth of other samples than the colours");
                }
                if let Kind::Depth { depth: 2, .. } = i.kind {
                    least = 1.0 / 65536.0;
                }
            }
            let v = d.viewport.or(self.viewport).ok_or("no viewport")?;
            let live = d.live(&self.live, (v.min_depth, v.max_depth), least);
            if v.height < 0.0 {
                return Err("a picture upside down");
            }
            let cut = d.scissor.or(self.scissor).ok_or("no scissor")?;
            let order = m.order.as_deref();
            let mut draw = Draw {
                topology: m.topology,
                vertices: &vertices,
                indices: match order {
                    Some(list) => Indices::U32(list),
                    None => Indices::None { first: m.first },
                },
                count: m.count(),
                uniforms: &uniforms,
                textures: &[],
                viewport: (
                    v.x.round() as i32,
                    v.y.round() as i32,
                    v.width.round() as u32,
                    v.height.round() as u32,
                ),
                scissor: Some(both(area(&cut), area(&now.area))),
                live,
            };
            let into = [to.image, depth.map_or(0, |d| d.image)].map(|i| i as *const Image);
            let kept = || {
                d.kept(Kept {
                    red_first: kind.is_some_and(|k| !k.blue_first),
                    has: kind.map_or([true; 4], |k| k.has()),
                    vertex: order_of(&d.plain.vertex),
                    pixel: order_of(&d.plain.pixel),
                })
            };
            let left = match kind {
                _ if !card::on() => Err(""),
                _ if !self.counting.is_empty() => Err("its pixels are counted"),
                _ if !d.finished_here() => {
                    let has = kind.map_or([false; 4], |k| k.has());
                    self.leave(d, &draw, has, goal(color, depth), &seen, None)
                }
                _ if d.refused.again() || card::gone() => Err(""),
                _ => {
                    // The program for corners looks at pictures, or is given
                    // nothing: it is run here, and the card does the rest.
                    let own = |s: &&(u32, [u8; 4], Seen)| d.plain.vertex.textures.contains(&s.0);
                    let texels = seen.iter().filter(own).map(|s| s.2.texels(&into));
                    let texels: Vec<_> = texels.collect();
                    let textures = looked_at(seen.iter().filter(own), &texels);
                    let given = Draw {
                        textures: &textures,
                        ..draw
                    };
                    let done = sefar_3d::finish(&kept(), &given)?;
                    let has = kind.map_or([false; 4], |k| k.has());
                    self.leave(d, &draw, has, goal(color, depth), &seen, Some(&done))
                }
            };
            let Err(why) = left else { return Ok(()) };

            // Here, then. First everything is given back.
            let texels: Vec<_> = seen.iter().map(|s| s.2.texels(&into)).collect();
            let textures = looked_at(seen.iter(), &texels);
            draw.textures = &textures;
            if kind.is_some_and(|k| !k.blue_first) {
                // As the program's own colours.
                draw.live.mix.swap(0, 2);
            }
            let shapes = kept();
            let mut nowhere = Vec::new();
            let mut sampled = picture.samples_from();
            let (pixels, pitch) = match (kind, &mut sampled) {
                (Some(_), Some(all)) => (&mut all[..], picture.pitch()),
                (Some(_), None) => (picture.texels_from(to.side, to.level), picture.pitch()),
                (None, _) => {
                    nowhere.resize((width * height * samples) as usize, 0);
                    (&mut nowhere[..], width as usize)
                }
            };
            let (mut deep, mut marks) = (None, None);
            if let Some(v) = depth_used {
                let i = get::<Image>(v.image);
                deep = i.depth_from(v.side, v.level);
                marks = i.stencil_from(v.side, v.level);
            }
            let mut target = Target {
                width,
                height,
                pitch: pitch as u32,
                color: pixels,
                depth: deep.as_deref_mut(),
                stencil: marks.as_deref_mut(),
            };
            let drawn = match d.four {
                Some(cover) => sefar_3d::four(&shapes, &draw, &mut target, cover),
                None => Reference.draw(&shapes, &draw, &mut target),
            }?;
            card::drawn_here(why);
            for &(q, n) in &self.counting {
                if let Some(a) = get::<Queries>(q).all.get(n as usize) {
                    a.0.fetch_add(drawn.pixels, Ordering::AcqRel);
                }
            }
            Ok(())
        }
    }

    /// Leave a draw to the graphics card, if it can be told of it. `done`:
    /// what the program for corners made of them already.
    fn leave(
        &self,
        d: &Drawing,
        draw: &Draw,
        has: [bool; 4],
        into: Option<Goal>,
        seen: &[(u32, [u8; 4], Seen)],
        done: Option<&Finished>,
    ) -> Result<(), &'static str> {
        let p = &d.plain;
        let into = into.ok_or("a part of a picture, or as another format")?;
        let mut textures = Vec::with_capacity(p.pixel.textures.len());
        for b in &p.pixel.textures {
            let one = seen.iter().find(|s| s.0 == *b);
            let (_, order, s) = one.ok_or("a texture that is not given")?;
            // Never at once looked at and drawn into.
            let own = |i: &Image| core::ptr::eq(i, s.image);
            if into.color.is_some_and(|c| own(c.0)) || into.depth.is_some_and(own) {
                return Err("a texture that is drawn into");
            }
            let stored = s
                .stored()
                .ok_or("a texture outside the shared memory, or a part")?;
            textures.push((s.image, stored, *order));
        }
        let mut state = p.state;
        for (write, has) in state.write.iter_mut().zip(has) {
            *write &= has;
        }
        if into.color.is_none() {
            state.blend = None;
        }
        let own: Vec<u32>;
        let order = match draw.indices {
            Indices::U32(list) => Some(list),
            Indices::None { first: 0 } => None,
            Indices::None { first } => {
                own = (first..first + draw.count).collect();
                Some(&own[..])
            }
            Indices::U16(_) => return Err("short numbers"),
        };
        let uniforms = [&p.pixel, &p.vertex].map(|p| {
            let given = |b: &u32| draw.uniforms.iter().find(|u| u.0 == *b);
            let words = |b: &[u8]| b.chunks(4).map(word).collect();
            let all = p.buffers.iter().map(given);
            all.map(|u| u.map_or(Vec::new(), |u| words(u.1))).collect()
        });
        let mut job = card::Job {
            into,
            programs: [&p.vertex_words, &p.pixel_words],
            links: &p.links,
            stride: p.stride,
            attributes: &p.attributes,
            state,
            cover: d.four.unwrap_or_default(),
            draw,
            vertices: draw.vertices,
            order,
            textures: &textures,
            uniforms,
            refused: &d.refused,
        };
        let bytes: Vec<u8>;
        if let Some(f) = done {
            bytes = f.vertices.iter().flat_map(|v| v.to_le_bytes()).collect();
            job.programs[0] = &f.program;
            job.links = &f.links;
            job.stride = f.stride;
            job.attributes = &f.attributes;
            job.vertices = &bytes;
            job.order = Some(&f.order);
            job.uniforms[1] = Vec::new();
        }
        card::draw(&job)
    }

    /// The bytes of the buffer bound at `set << 16 | binding`.
    unsafe fn buffer(&self, at: u32) -> &[u8] {
        let (binding, _) = place(at);
        let Some((set, more)) = self.sets.get(&(at >> 16)).filter(|s| s.0 != 0) else {
            return &[];
        };
        let given = unsafe { get::<Set>(*set) }.given.get(&binding);
        let Some(&Given::Buffer {
            buffer,
            offset,
            range,
            moves,
        }) = given
        else {
            return &[];
        };
        let more = more.iter().find(|m| moves && m.0 == binding);
        let from = offset + more.map_or(0, |m| m.1);
        let buffer = unsafe { get::<Buffer>(buffer) };
        let len = range.min(buffer.size.saturating_sub(from)) as usize;
        unsafe { buffer.at.part(from as usize, len) }
    }

    unsafe fn picture(&self, at: u32) -> Option<(&View, &Sampler)> {
        let (set, _) = self.sets.get(&(at >> 16)).filter(|s| s.0 != 0)?;
        let set = unsafe { get::<Set>(*set) };
        match *set.given.get(&place(at).0)? {
            Given::Picture { view, sampler } if view != 0 && sampler != 0 => {
                Some(unsafe { (get(view), get(sampler)) })
            }
            _ => None,
        }
    }

    unsafe fn clear(
        &mut self,
        what: &[ClearAttachment],
        areas: &[ClearRect],
    ) -> Result<(), &'static str> {
        unsafe {
            let now = self.pass.as_ref().ok_or("a clear outside a pass")?;
            let sub = get::<Pass>(now.pass).subpasses.get(now.subpass);
            let sub = sub.ok_or("a pass without this part")?;
            let mut all = Vec::with_capacity(what.len());
            for w in what {
                let color = w.aspect_mask & IMAGE_ASPECT_COLOR_BIT != 0;
                let n = match color {
                    true if w.color_attachment != 0 => continue,
                    true => sub.color,
                    false => sub.depth,
                };
                let Some(n) = n else { continue };
                let stencil = w.aspect_mask & IMAGE_ASPECT_STENCIL_BIT != 0;
                let first = w.aspect_mask & (IMAGE_ASPECT_COLOR_BIT | IMAGE_ASPECT_DEPTH_BIT);
                all.push((n, w.clear_value, first != 0, stencil));
            }
            for a in areas {
                clear_all(Some(sub), get(now.frame), &a.rect, &all)?;
            }
            Ok(())
        }
    }
}

/// Four bytes, or what there is of them.
fn word(b: &[u8]) -> u32 {
    b.iter().rev().fold(0, |v, b| v << 8 | u32::from(*b))
}

/// Set and binding, and the number in it, from a program's own number.
fn place(at: u32) -> ((u32, u32), u32) {
    ((at & 0xffff, 0), at >> 16)
}
pub fn moves(kind: i32) -> bool {
    matches!(
        kind,
        DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC | DESCRIPTOR_TYPE_STORAGE_BUFFER_DYNAMIC
    )
}

fn area(r: &Rect2D) -> Area {
    (r.offset.x, r.offset.y, r.extent.width, r.extent.height)
}
/// What lies in both.
fn both(a: Area, b: Area) -> Area {
    let end = |at: i32, n: u32| i64::from(at) + i64::from(n);
    let (x, y) = (a.0.max(b.0), a.1.max(b.1));
    let right = end(a.0, a.2).min(end(b.0, b.2)) - i64::from(x);
    let low = end(a.1, a.3).min(end(b.1, b.3)) - i64::from(y);
    (x, y, right.max(0) as u32, low.max(0) as u32)
}

unsafe fn look(v: &View, s: &Sampler) -> Result<Seen, &'static str> {
    unsafe {
        let i = get::<Image>(v.image);
        if v.odd {
            return Err("a view of this kind");
        }
        if i.four {
            return Err("looking at several samples");
        }
        let (rgba, depth) = match i.kind {
            Kind::Color(c) if v.format != c.format => {
                return Err("a picture looked at as another format");
            }
            Kind::Color(c) => (!c.blue_first, false),
            Kind::Depth { depth: 0, .. } => return Err("looking at a stencil"),
            Kind::Depth { .. } => (false, true),
        };
        let one = v.levels == 1 || s.most_level <= 0.25;
        let small = match one {
            true if s.min == s.mag => None,
            true => Some(Levels::First),
            false if s.linear_levels => Some(Levels::Linear),
            false => Some(Levels::Nearest),
        };
        let look = Look {
            rgba,
            depth,
            linear: s.mag,
            wrap: s.wrap,
            small: small.map(|levels| Small {
                linear: s.min,
                levels,
            }),
        };
        let l = &i.layout;
        let whole = v.cube && l.cube || v.level == 0 && v.side == 0;
        if v.level != 0 && (v.levels > 1 || v.cube) {
            say("a picture looked at from a smaller level on");
        }
        let (width, height) = if whole {
            (l.width, l.height)
        } else {
            l.size(v.level)
        };
        Ok(Seen {
            image: i,
            whole,
            side: v.side,
            level: v.level,
            width,
            height,
            look,
            levels: match whole {
                true if v.cube => l.levels,
                true => v.levels,
                false => 1,
            },
            cube: v.cube,
        })
    }
}

/// The part of a level that a rectangle covers.
fn inside(i: &Image, level: u32, r: Area) -> Area {
    let (w, h) = i.layout.size(level);
    both((0, 0, w, h), r)
}
fn whole(i: &Image, level: u32) -> Area {
    let (w, h) = i.layout.size(level);
    (0, 0, w, h)
}
/// The sides and levels of a range.
fn each(i: &Image, r: &ImageSubresourceRange) -> Vec<(u32, u32)> {
    let end = |first: u32, n: u32, most: u32| first.saturating_add(n).min(most);
    let sides = r.base_array_layer..end(r.base_array_layer, r.layer_count, i.layout.sides());
    let levels = r.base_mip_level..end(r.base_mip_level, r.level_count, i.layout.levels);
    sides
        .flat_map(|s| levels.clone().map(move |l| (s, l)))
        .collect()
}

fn fill<T>(all: &mut [T], pitch: usize, r: &Area, to: impl Fn(&mut T)) {
    let (x, y, w, h) = (r.0 as usize, r.1 as usize, r.2 as usize, r.3 as usize);
    for line in all.chunks_mut(pitch.max(1)).skip(y).take(h) {
        line.iter_mut().skip(x).take(w).for_each(&to);
    }
}

/// As [`fill`], in each of the pictures its samples are.
fn fill_each<T>(i: &Image, all: &mut [T], r: &Area, to: impl Fn(&mut T)) {
    let one = match i.four {
        true => i.pitch() * i.layout.height as usize,
        false => all.len(),
    };
    for all in all.chunks_mut(one.max(1)) {
        fill(all, i.pitch(), r, &to);
    }
}
unsafe fn fill_colors(i: &Image, (side, level): (u32, u32), r: &Area, texel: u32) {
    unsafe {
        match i.samples_from() {
            Some(mut all) => fill_each(i, &mut all, r, |t| *t = texel),
            None => fill(i.texels_from(side, level), i.pitch(), r, |t| *t = texel),
        }
    }
}

unsafe fn clear_depth(
    i: &Image,
    (side, level): (u32, u32),
    r: &Area,
    v: &ClearDepthStencilValue,
    aspects: u32,
) {
    unsafe {
        if aspects & IMAGE_ASPECT_DEPTH_BIT != 0
            && let Some(mut d) = i.depth_from(side, level)
        {
            fill_each(i, &mut d, r, |t| *t = v.depth);
        }
        if aspects & IMAGE_ASPECT_STENCIL_BIT != 0
            && let Some(mut s) = i.stencil_from(side, level)
        {
            fill_each(i, &mut s, r, |t| *t = v.stencil as u8);
        }
    }
}

/// Which picture of a frame, with what, and whether its colours or depths
/// and its stencils are cleared.
type ToClear = (u32, ClearValue, bool, bool);

/// Several at once, by the graphics card if it draws into them.
unsafe fn clear_all(
    sub: Option<&Subpass>,
    f: &Frame,
    r: &Rect2D,
    all: &[ToClear],
) -> Result<(), &'static str> {
    unsafe {
        let view = |n: Option<u32>| f.views.get(n? as usize).filter(|v| **v != 0);
        if card::on()
            && !all.is_empty()
            && let Some(sub) = sub
            && let [color, depth] = [sub.color, sub.depth].map(|n| view(n).map(|v| get::<View>(*v)))
            && let Some(into) = goal(color, depth)
        {
            let kind = into.color.and_then(|c| c.0.color());
            let mut c = card::Clear::default();
            let mut known = true;
            for &(n, v, first, stencil) in all {
                if Some(n) == sub.color
                    && let Some(kind) = kind
                {
                    let [a, g, b, o] = kind.pack(v.color.float32).to_le_bytes();
                    let own = if kind.blue_first {
                        [b, g, a, o]
                    } else {
                        [a, g, b, o]
                    };
                    c.color = first.then(|| own.map(|v| f32::from(v) / 255.0));
                } else if Some(n) == sub.depth && into.depth.is_some() {
                    let has = into.depth.map_or([None; 2], Image::places);
                    let v = v.depth_stencil;
                    c.depth = (first && has[0].is_some()).then_some(v.depth);
                    c.stencil = (stencil && has[1].is_some()).then_some(v.stencil as u8);
                } else {
                    known = false;
                }
            }
            if known && card::clear(into, area(r), &c) {
                return Ok(());
            }
        }
        for (n, value, first, stencil) in all {
            if let Some(v) = view(Some(*n)) {
                clear_view(*v, r, value, *first, *stencil)?;
            }
        }
        Ok(())
    }
}
/// What is drawn into, if it is laid out for the graphics card.
unsafe fn goal<'a>(color: Option<&View>, depth: Option<&View>) -> Option<Goal<'a>> {
    let color = match color {
        Some(to) => {
            let i = unsafe { get::<Image>(to.image) };
            if i.color()?.format != to.format || !i.has(to.side, to.level) {
                return None;
            }
            Some((i, to.side, to.level))
        }
        None => None,
    };
    let depth = match depth {
        Some(d) if d.side != 0 || d.level != 0 => return None,
        Some(d) => Some(unsafe { get::<Image>(d.image) }),
        None => None,
    };
    (color.is_some() || depth.is_some()).then_some(Goal { color, depth })
}

/// Pictures as programs look at them, `texels` those of each.
fn looked_at<'a>(
    seen: impl Iterator<Item = &'a (u32, [u8; 4], Seen)>,
    texels: &'a [(&'static [u32], Vec<u32>)],
) -> Vec<(u32, Texture<'a>)> {
    seen.zip(texels)
        .map(|((b, _, s), (there, own))| {
            let t = Texture {
                width: s.width,
                height: s.height,
                pitch: s.image.pitch() as u32,
                texels: if own.is_empty() { there } else { own },
                look: s.look,
                levels: s.levels,
                cube: s.cube,
            };
            (*b, t)
        })
        .collect()
}

unsafe fn clear_view(
    view: u64,
    r: &Rect2D,
    value: &ClearValue,
    first: bool,
    stencil: bool,
) -> Result<(), &'static str> {
    unsafe {
        if view == 0 {
            return Ok(());
        }
        let v = get::<View>(view);
        let i = get::<Image>(v.image);
        let r = inside(i, v.level, area(r));
        match i.kind {
            Kind::Color(c) if first => {
                let texel = c.pack(value.color.float32);
                fill_colors(i, (v.side, v.level), &r, texel);
            }
            Kind::Color(_) => {}
            Kind::Depth { .. } => {
                let what = if first { IMAGE_ASPECT_DEPTH_BIT } else { 0 }
                    | if stencil { IMAGE_ASPECT_STENCIL_BIT } else { 0 };
                clear_depth(i, (v.side, v.level), &r, &value.depth_stencil, what);
            }
        }
        Ok(())
    }
}

impl Current {
    /// The samples of one of its parts, where they are to become one.
    unsafe fn put_together(&self, part: usize) -> Result<(), &'static str> {
        unsafe {
            let Some(sub) = get::<Pass>(self.pass).subpasses.get(part) else {
                return Ok(());
            };
            let views = &get::<Frame>(self.frame).views;
            let view = |n: Option<u32>| {
                let h = views.get(n? as usize).filter(|h| **h != 0)?;
                Some(get::<View>(*h))
            };
            let (Some(from), Some(to)) = (view(sub.color), view(sub.resolve)) else {
                return Ok(());
            };
            let image = get::<Image>(to.image);
            let r = inside(image, to.level, area(&self.area));
            resolve(get(from.image), (image, to.side, to.level), r, (0, 0))
        }
    }
}

/// Four samples a pixel become one, in a part of a picture. `moved`: how far
/// on they are in the other.
unsafe fn resolve(
    from: &Image,
    (to, side, level): (&Image, u32, u32),
    r: Area,
    moved: (i32, i32),
) -> Result<(), &'static str> {
    unsafe {
        let there = (r.0 + moved.0, r.1 + moved.1, r.2, r.3);
        if !to.has(side, level) || inside(to, level, r) != r || inside(from, 0, there) != there {
            return Err("samples outside their picture");
        }
        if !from.four || to.four || from.color().is_none() || from.color() != to.color() {
            return Err("samples of another kind of picture");
        }
        if r.2 == 0 || r.3 == 0 || card::over((to, side, level), r, from, moved, PLAIN) {
            return Ok(());
        }
        card::copies("samples put together");
        let all = from.samples_from().ok_or("samples that are not there")?;
        let (wide, one) = (from.pitch(), from.pitch() * from.layout.height as usize);
        let (into, pitch) = (to.texels_from(side, level), to.pitch());
        for y in 0..r.3 as usize {
            let first = (there.1 as usize + y) * wide + there.0 as usize;
            let line = (r.1 as usize + y) * pitch + r.0 as usize;
            for (x, t) in into[line..][..r.2 as usize].iter_mut().enumerate() {
                let own = [0, 1, 2, 3].map(|n| all[n * one + first + x].to_le_bytes());
                let sum = |k: usize| own.iter().map(|v| u32::from(v[k])).sum::<u32>();
                // To the nearest, as cards do.
                *t = u32::from_le_bytes([0, 1, 2, 3].map(|k| ((sum(k) + 2) / 4) as u8));
            }
        }
        Ok(())
    }
}

/// Between a buffer and a picture.
unsafe fn copy(b: &Buffer, i: &Image, p: &BufferImageCopy, up: bool) -> Result<(), &'static str> {
    unsafe {
        if i.four {
            return Err("a copy of several samples");
        }
        let s = &p.image_subresource;
        let (w, h) = (
            p.image_extent.width as usize,
            p.image_extent.height as usize,
        );
        let level = s.mip_level;
        let (x, y) = (p.image_offset.x, p.image_offset.y);
        if inside(i, level, (x, y, w as u32, h as u32)) != (x, y, w as u32, h as u32)
            || !i.has(s.base_array_layer, level)
            || !i.has(
                (s.base_array_layer + s.layer_count).saturating_sub(1),
                level,
            )
        {
            return Err("a copy outside its picture");
        }
        let depth = s.aspect_mask & IMAGE_ASPECT_DEPTH_BIT != 0;
        let each = match i.kind {
            Kind::Color(c) => c.bytes,
            Kind::Depth { depth: each, .. } if depth => each,
            Kind::Depth { .. } => 1,
        };
        let line = if p.buffer_row_length == 0 {
            w
        } else {
            p.buffer_row_length as usize
        };
        let lines = if p.buffer_image_height == 0 {
            h
        } else {
            p.buffer_image_height as usize
        };
        let pitch = i.pitch();
        for n in 0..s.layer_count {
            let side = s.base_array_layer + n;
            let color = i.color().is_some();
            let (seen, to): (&[u32], &mut [u32]) = match up {
                _ if !color => (&[], &mut []),
                true => (&[], i.texels_from(side, level)),
                false => (i.texels_in(side, level), &mut []),
            };
            let mut deep = None;
            let mut marks = None;
            if !color && depth {
                deep = Some(i.depth_from(side, level).ok_or("no depth here")?);
            } else if !color {
                marks = Some(i.stencil_from(side, level).ok_or("no stencil here")?);
            }
            let start = p.buffer_offset as usize + n as usize * line * lines * each;
            let plain = i.color().is_some_and(|c| c.plain());
            let from_card =
                !up && color && w * h >= card::LARGE && card::place(i.span().0).is_some();
            let began = from_card.then(card::nanoseconds);
            for row in 0..h {
                let bytes = b.at.part(start + row * line * each, w * each);
                if bytes.len() < w * each {
                    return Err("a copy outside its buffer");
                }
                let first = (y as usize + row) * pitch + x as usize;
                if plain {
                    // The buffer may begin anywhere, so both sides are bytes.
                    match up {
                        true => bytes_of_mut(&mut to[first..first + w]).copy_from_slice(bytes),
                        false => bytes.copy_from_slice(bytes_of(&seen[first..first + w])),
                    }
                    continue;
                }
                let each_one = bytes.chunks_exact_mut(each);
                if let (Kind::Color(c), true) = (i.kind, up) {
                    for (t, b) in to[first..first + w].iter_mut().zip(each_one) {
                        *t = c.load(b);
                    }
                } else if let Kind::Color(c) = i.kind {
                    for (t, b) in seen[first..first + w].iter().zip(each_one) {
                        c.store(*t, b);
                    }
                } else if let (Some(all), true) = (&mut deep, up) {
                    for (t, b) in all[first..first + w].iter_mut().zip(each_one) {
                        match *b {
                            [a, b] => *t = f32::from(u16::from_le_bytes([a, b])) / 65535.0,
                            [a, b, c, d] => *t = f32::from_le_bytes([a, b, c, d]),
                            _ => {}
                        }
                    }
                } else if let Some(all) = &deep {
                    for (t, b) in all[first..first + w].iter().zip(each_one) {
                        match b {
                            [_, _] => {
                                let v = (t.clamp(0.0, 1.0) * 65535.0).round() as u16;
                                b.copy_from_slice(&v.to_le_bytes());
                            }
                            [_, _, _, _] => b.copy_from_slice(&t.to_le_bytes()),
                            _ => {}
                        }
                    }
                } else if let (Some(all), true) = (&mut marks, up) {
                    all[first..first + w].copy_from_slice(bytes);
                } else if let Some(all) = &marks {
                    bytes.copy_from_slice(&all[first..first + w]);
                }
            }
            if let Some(began) = began {
                card::copied(w * h, began);
            }
        }
        Ok(())
    }
}

fn bytes_of(all: &[u32]) -> &[u8] {
    // SAFETY: the same memory, and any byte is one.
    unsafe { core::slice::from_raw_parts(all.as_ptr().cast(), size_of_val(all)) }
}
fn bytes_of_mut(all: &mut [u32]) -> &mut [u8] {
    // SAFETY: as in `bytes_of`, and any four bytes are a word.
    unsafe { core::slice::from_raw_parts_mut(all.as_mut_ptr().cast(), size_of_val(all)) }
}

unsafe fn copy_image(from: &Image, to: &Image, p: &ImageCopy) -> Result<(), &'static str> {
    unsafe {
        if from.four || to.four {
            return Err("a copy of several samples");
        }
        let (w, h) = (p.extent.width, p.extent.height);
        let (a, b) = (&p.src_subresource, &p.dst_subresource);
        let (ax, ay) = (p.src_offset.x, p.src_offset.y);
        let (bx, by) = (p.dst_offset.x, p.dst_offset.y);
        for n in 0..a.layer_count.min(b.layer_count) {
            let one = (a.base_array_layer + n, a.mip_level);
            let two = (b.base_array_layer + n, b.mip_level);
            if !from.has(one.0, one.1)
                || !to.has(two.0, two.1)
                || inside(from, one.1, (ax, ay, w, h)) != (ax, ay, w, h)
                || inside(to, two.1, (bx, by, w, h)) != (bx, by, w, h)
            {
                return Err("a copy outside its picture");
            }
            let (w, h) = (w as usize, h as usize);
            let start = |x: i32, y: i32, i: &Image| y as usize * i.pitch() + x as usize;
            if let (Some(c), Some(d)) = (from.color(), to.color()) {
                if c.bytes != d.bytes {
                    return Err("a copy between formats of other sizes");
                }
                // As the bytes a program would see.
                let same = c == d || c.plain() && d.plain();
                let mut line = vec![0; w];
                let mut bytes = [0; 4];
                // Never in use both at once: they may be one picture.
                card::for_processor(from, false);
                card::for_processor(to, true);
                for row in 0..h {
                    let at = start(ax, ay, from) + row * from.pitch();
                    line.copy_from_slice(&from.texels_in(one.0, one.1)[at..at + w]);
                    let at = start(bx, by, to) + row * to.pitch();
                    let all = &mut to.texels_from(two.0, two.1)[at..at + w];
                    if same {
                        all.copy_from_slice(&line);
                        continue;
                    }
                    for (t, &v) in all.iter_mut().zip(&line) {
                        c.store(v, &mut bytes);
                        *t = d.load(&bytes);
                    }
                }
                continue;
            }
            let lines = |x, y, i: &Image| -> Vec<_> {
                let first = start(x, y, i);
                let all = (0..h).map(|row| first + row * i.pitch());
                all.map(|at| at..at + w).collect()
            };
            let (own, into) = (lines(ax, ay, from), lines(bx, by, to));
            if a.aspect_mask & IMAGE_ASPECT_DEPTH_BIT != 0
                && let Some(f) = from.depth_from(one.0, one.1).map(|f| f.to_vec())
                && let Some(mut t) = to.depth_from(two.0, two.1)
            {
                for (from, to) in own.iter().zip(&into) {
                    t[to.clone()].copy_from_slice(&f[from.clone()]);
                }
            }
            if a.aspect_mask & IMAGE_ASPECT_STENCIL_BIT != 0
                && let Some(f) = from.stencil_from(one.0, one.1).map(|f| f.to_vec())
                && let Some(mut t) = to.stencil_from(two.0, two.1)
            {
                for (from, to) in own.iter().zip(&into) {
                    t[to.clone()].copy_from_slice(&f[from.clone()]);
                }
            }
        }
        Ok(())
    }
}

/// The same by the graphics card, where neither size nor direction changes.
unsafe fn put_over(from: &Image, to: &Image, p: &ImageBlit) -> bool {
    let (a, b) = (&p.src_subresource, &p.dst_subresource);
    let whole = |s: &ImageSubresourceLayers| s.layer_count == 1 && s.base_array_layer == 0;
    let (Some(c), Some(d)) = (from.color(), to.color()) else {
        return false;
    };
    let size = |o: &[Offset3D; 2]| (o[1].x - o[0].x, o[1].y - o[0].y);
    let (w, h) = size(&p.src_offsets);
    if from.four || to.four || !whole(a) || !whole(b) || a.mip_level != 0 {
        return false;
    }
    if size(&p.dst_offsets) != (w, h) || w <= 0 || h <= 0 || (c.bytes, d.bytes) != (4, 4) {
        return false;
    }
    let (s, t) = (p.src_offsets[0], p.dst_offsets[0]);
    let (own, there) = (
        (s.x, s.y, w as u32, h as u32),
        (t.x, t.y, w as u32, h as u32),
    );
    if !to.has(0, b.mip_level)
        || inside(from, 0, own) != own
        || inside(to, b.mip_level, there) != there
    {
        return false;
    }
    let moved = (s.x - t.x, s.y - t.y);
    card::over((to, 0, b.mip_level), there, from, moved, PLAIN)
}

/// A copy at another size, or the other way round.
unsafe fn blit(from: &Image, to: &Image, p: &ImageBlit, linear: bool) -> Result<(), &'static str> {
    unsafe {
        let (a, b) = (&p.src_subresource, &p.dst_subresource);
        let c = from.color().ok_or("a depth at another size")?;
        let d = to.color().ok_or("a depth at another size")?;
        if from.four || to.four {
            return Err("a copy of several samples");
        }
        for n in 0..a.layer_count.min(b.layer_count) {
            let one = (a.base_array_layer + n, a.mip_level);
            let two = (b.base_array_layer + n, b.mip_level);
            if !from.has(one.0, one.1) || !to.has(two.0, two.1) {
                return Err("a copy outside its picture");
            }
            let (w, h) = from.layout.size(one.1);
            let plain = Layout {
                width: w,
                height: h,
                levels: 1,
                cube: false,
            };
            let texels = from.texels_in(one.0, one.1);
            let own: Vec<u32> = (0..h as usize)
                .flat_map(|y| texels[y * from.pitch()..][..w as usize].to_vec())
                .collect();
            let t = Texture {
                width: plain.width,
                height: plain.height,
                pitch: w,
                texels: &own,
                look: Look {
                    rgba: !c.blue_first,
                    depth: false,
                    linear,
                    wrap: [sefar_3d::Wrap::Clamp; 2],
                    small: None,
                },
                levels: 1,
                cube: false,
            };
            let ends = |o: [i32; 2]| (o[0].min(o[1]), o[0].abs_diff(o[1]));
            let across = [p.dst_offsets[0].x, p.dst_offsets[1].x];
            let down = [p.dst_offsets[0].y, p.dst_offsets[1].y];
            let ((x, wide), (y, high)) = (ends(across), ends(down));
            let r = inside(to, two.1, (x, y, wide, high));
            let way = |at: i32, d: [i32; 2], s: [i32; 2], size: u32| {
                let part = (at as f32 + 0.5 - d[0] as f32) / (d[1] - d[0]) as f32;
                (s[0] as f32 + part * (s[1] - s[0]) as f32) / size as f32
            };
            let source = |f: fn(&Offset3D) -> i32| [f(&p.src_offsets[0]), f(&p.src_offsets[1])];
            let pitch = to.pitch();
            let all = to.texels_from(two.0, two.1);
            for y in r.1..r.1 + r.3 as i32 {
                let v = way(y, down, source(|o| o.y), h);
                for x in r.0..r.0 + r.2 as i32 {
                    let u = way(x, across, source(|o| o.x), w);
                    let mut texel = t.at(u, v);
                    for (n, has) in c.has().into_iter().enumerate() {
                        if !has {
                            texel[n] = if n == 3 { 1.0 } else { 0.0 };
                        }
                    }
                    all[y as usize * pitch + x as usize] = d.pack(texel);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All that a mesh draws, corner after corner: which instance, which
    /// vertex.
    fn corners(m: &Mesh) -> Vec<(u32, u32)> {
        let named = |n: u32| {
            let n = n as usize;
            let turn = (n / m.known.len()) as u32;
            (m.instances.start + turn, m.known[n % m.known.len()])
        };
        let list: Vec<u32> = match &m.order {
            Some(list) => list.clone(),
            None => (m.first..m.first + m.count()).collect(),
        };
        let (_, places) = m.topology.alone(list.len());
        places.iter().map(|n| named(list[*n as usize])).collect()
    }

    #[test]
    fn parts_of_a_mesh_are_all_of_it_in_its_order() {
        let mut next = 3u32;
        let mut any = |n: u32| {
            next = next.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (next >> 8) % n
        };
        let all = [
            Topology::Points,
            Topology::Lines,
            Topology::LineStrip,
            Topology::Triangles,
            Topology::Strip,
            Topology::Fan,
        ];
        let mut several = 0;
        for round in 0..600 {
            let topology = all[round % 6];
            let count = 1 + any(80);
            let instances = 1 + any(6);
            let named = any(2) == 0;
            let list: Vec<u32> = (0..count).map(|_| 100 + any(50)).collect();
            let (known, order) = match named {
                true => {
                    let (known, order) = numbers(&list);
                    let back: Vec<u32> = order.iter().map(|n| known[*n as usize]).collect();
                    assert_eq!(back, list);
                    (known, Some(order))
                }
                false => ((7..7 + count).collect(), None),
            };
            let mesh = |instances| Mesh {
                topology,
                known: known.clone(),
                first: 0,
                order: order.clone(),
                instances,
            };
            let turns = 2..2 + instances;
            let want: Vec<_> = (turns.clone())
                .flat_map(|i| corners(&mesh(i..i + 1)))
                .collect();
            let (each, most) = (4 * any(4) as usize, 60 + any(600) as usize);
            let (mut got, mut parts) = (Vec::new(), 0);
            mesh(turns)
                .split(each, most, |m| {
                    let words = m.known.len() * each * m.instances.len();
                    assert!(words + m.order.as_ref().map_or(0, Vec::len) <= most);
                    got.extend(corners(m));
                    parts += 1;
                    Ok(())
                })
                .unwrap();
            assert_eq!(got, want, "{topology:?} {count} x {instances}, {most}");
            several += u32::from(parts > 1);
        }
        assert!(several > 200, "{several}");
        // Numbers far from each other.
        let list = [9_000_000, 4, 9_000_000, 77];
        assert_eq!(numbers(&list), (vec![4, 77, 9_000_000], vec![2, 0, 2, 1]));
    }
}
