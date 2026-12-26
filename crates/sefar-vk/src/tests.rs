// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! The device as a program sees it: through Vulkan's functions only.
use crate::{api::*, vk::*};
use core::{ffi::c_void, mem::zeroed, ptr::null};

/// ANGLE's own, for the triangle of the test page: orange everywhere, and
/// one that gives its uniform.
const VERTEX: &[u8] = include_bytes!("../shaders/angle.vert.spv");
const ORANGE: &[u8] = include_bytes!("../shaders/angle.frag.spv");
const GIVEN: &[u8] = include_bytes!("../shaders/angle-clear.frag.spv");
/// sefar-3d's: places and texture coordinates; a texture.
const FLAT: &[u8] = include_bytes!("../../sefar-3d/shaders/flat.vert.O.spv");
const SMOOTH: &[u8] = include_bytes!("../../sefar-3d/shaders/smooth.frag.O.spv");
const PICTURE: [&[u8]; 2] = [
    include_bytes!("../shaders/picture.vert.O.spv"),
    include_bytes!("../shaders/picture.frag.O.spv"),
];

const COLOR: u32 = IMAGE_ASPECT_COLOR_BIT;

/// A program's side. Everything it makes stays until the test is over.
struct Gl {
    device: usize,
    queue: usize,
    pool: u64,
    layout: u64,
}
#[derive(Clone, Copy)]
struct Pic {
    image: u64,
    view: u64,
    format: i32,
    size: [u32; 2],
}
struct How<'a> {
    programs: [&'a [u8]; 2],
    /// location, format, offset, binding
    inputs: &'a [(u32, i32, u32, u32)],
    /// stride, by instance
    lists: &'a [(u32, bool)],
    /// Factors; 1 is "one".
    blend: Option<(i32, i32)>,
    write: u32,
    /// The test; 1 is "less".
    depth: Option<i32>,
    topology: i32,
    /// The test and what passes, for both faces.
    stencil: Option<(i32, i32)>,
}
const POINTS: &[(u32, i32, u32, u32)] = &[(0, FORMAT_R32G32_SFLOAT, 0, 0)];
impl Default for How<'_> {
    fn default() -> Self {
        Self {
            programs: [VERTEX, ORANGE],
            inputs: POINTS,
            lists: &[(8, false)],
            blend: None,
            write: 15,
            depth: None,
            topology: PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
            stencil: None,
        }
    }
}

fn ok(c: Code) {
    assert_eq!(c, SUCCESS);
}
/// Make one, given the function that does.
fn made<T: Default>(f: impl FnOnce(*mut T) -> Code) -> T {
    let mut t = T::default();
    ok(f(&mut t));
    t
}
fn bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}
fn layers(aspect: u32, level: u32, side: u32) -> ImageSubresourceLayers {
    ImageSubresourceLayers {
        aspect_mask: aspect,
        mip_level: level,
        base_array_layer: side,
        layer_count: 1,
    }
}
fn at(x: i32, y: i32) -> Offset3D {
    Offset3D { x, y, z: 0 }
}
fn extent(width: u32, height: u32) -> Extent3D {
    Extent3D {
        width,
        height,
        depth: 1,
    }
}
fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect2D {
    Rect2D {
        offset: Offset2D { x, y },
        extent: Extent2D { width, height },
    }
}

impl Gl {
    fn new() -> Self {
        unsafe {
            let device = made(|d| sefar_vkCreateDevice(physical(), &zeroed(), null(), d));
            let mut queue = 0;
            sefar_vkGetDeviceQueue(device, 0, 0, &mut queue);
            Self {
                device,
                queue,
                pool: made(|p| sefar_vkCreateCommandPool(device, &zeroed(), null(), p)),
                layout: made(|p| sefar_vkCreatePipelineLayout(device, &zeroed(), null(), p)),
            }
        }
    }
    fn memory(&self, size: u64, kinds: u32) -> u64 {
        unsafe {
            let mut i: MemoryAllocateInfo = zeroed();
            i.allocation_size = size;
            i.memory_type_index = kinds.trailing_zeros();
            made(|m| sefar_vkAllocateMemory(self.device, &i, null(), m))
        }
    }
    /// A buffer, and its bytes.
    #[allow(clippy::mut_from_ref)] // the memory is the device's, not the bench's
    fn buffer(&self, from: &[u8]) -> (u64, &mut [u8]) {
        unsafe {
            let mut i: BufferCreateInfo = zeroed();
            i.size = from.len() as u64;
            let b = made(|b| sefar_vkCreateBuffer(self.device, &i, null(), b));
            let mut r: MemoryRequirements = zeroed();
            sefar_vkGetBufferMemoryRequirements(self.device, b, &mut r);
            // Not at the start of its memory.
            let m = self.memory(r.size + r.alignment, r.memory_type_bits);
            ok(sefar_vkBindBufferMemory(self.device, b, m, r.alignment));
            let mut at: *mut c_void = core::ptr::null_mut();
            ok(sefar_vkMapMemory(
                self.device,
                m,
                r.alignment,
                u64::MAX,
                0,
                &mut at,
            ));
            let to = core::slice::from_raw_parts_mut(at.cast::<u8>(), from.len());
            to.copy_from_slice(from);
            (b, to)
        }
    }
    fn picture(&self, format: i32, size: [u32; 2]) -> Pic {
        self.picture_of(format, size, 1, 1)
    }
    fn picture_of(&self, format: i32, size: [u32; 2], levels: u32, sides: u32) -> Pic {
        unsafe {
            let mut i: ImageCreateInfo = zeroed();
            i.image_type = IMAGE_TYPE_2D;
            i.format = format;
            i.extent = extent(size[0], size[1]);
            i.mip_levels = levels;
            i.array_layers = sides;
            i.samples = SAMPLE_COUNT_1_BIT;
            let image = made(|p| sefar_vkCreateImage(self.device, &i, null(), p));
            let mut r: MemoryRequirements = zeroed();
            sefar_vkGetImageMemoryRequirements(self.device, image, &mut r);
            ok(sefar_vkBindImageMemory(
                self.device,
                image,
                self.memory(r.size, r.memory_type_bits),
                0,
            ));
            let mut p = Pic {
                image,
                view: 0,
                format,
                size,
            };
            p.view = self.view(p, [0; 4], 0);
            p
        }
    }
    fn view(&self, p: Pic, [r, g, b, a]: [i32; 4], level: u32) -> u64 {
        unsafe {
            let mut i: ImageViewCreateInfo = zeroed();
            i.image = p.image;
            i.view_type = IMAGE_VIEW_TYPE_2D;
            i.format = p.format;
            i.components = ComponentMapping { r, g, b, a };
            i.subresource_range.base_mip_level = level;
            i.subresource_range.level_count = 1;
            i.subresource_range.layer_count = 1;
            made(|v| sefar_vkCreateImageView(self.device, &i, null(), v))
        }
    }
    /// A pass over a colour and perhaps a depth, cleared or kept, and the
    /// pictures it is over.
    fn pass(&self, color: Pic, depth: Option<Pic>, clear: bool) -> (u64, u64) {
        unsafe {
            let mut all: [AttachmentDescription; 2] = zeroed();
            for a in &mut all {
                a.load_op = if clear { 1 } else { 0 };
                a.stencil_load_op = a.load_op;
            }
            let to = AttachmentReference {
                attachment: 0,
                layout: 0,
            };
            let deep = AttachmentReference {
                attachment: 1,
                layout: 0,
            };
            let mut s: SubpassDescription = zeroed();
            s.color_attachment_count = 1;
            s.p_color_attachments = &to;
            if depth.is_some() {
                s.p_depth_stencil_attachment = &deep;
            }
            let mut i: RenderPassCreateInfo = zeroed();
            i.attachment_count = 1 + u32::from(depth.is_some());
            i.p_attachments = all.as_ptr();
            i.subpass_count = 1;
            i.p_subpasses = &s;
            let pass = made(|p| sefar_vkCreateRenderPass(self.device, &i, null(), p));
            let views = [color.view, depth.map_or(0, |d| d.view)];
            let mut f: FramebufferCreateInfo = zeroed();
            f.attachment_count = i.attachment_count;
            f.p_attachments = views.as_ptr();
            let frame = made(|p| sefar_vkCreateFramebuffer(self.device, &f, null(), p));
            (pass, frame)
        }
    }
    fn pipeline(&self, h: &How) -> u64 {
        unsafe {
            let mut stages: [PipelineShaderStageCreateInfo; 2] = zeroed();
            let kinds = [SHADER_STAGE_VERTEX_BIT, SHADER_STAGE_FRAGMENT_BIT];
            let count = h.programs.iter().filter(|p| !p.is_empty()).count();
            for ((s, code), stage) in stages.iter_mut().take(count).zip(h.programs).zip(kinds) {
                let words = code.as_chunks::<4>().0.iter();
                let words: Vec<u32> = words.map(|w| u32::from_le_bytes(*w)).collect();
                let mut i: ShaderModuleCreateInfo = zeroed();
                i.code_size = code.len();
                i.p_code = words.as_ptr();
                s.module = made(|m| sefar_vkCreateShaderModule(self.device, &i, null(), m));
                s.stage = stage;
                s.p_name = c"main".as_ptr();
            }
            let inputs: Vec<_> = (h.inputs.iter())
                .map(
                    |&(location, format, offset, binding)| VertexInputAttributeDescription {
                        location,
                        binding,
                        format,
                        offset,
                    },
                )
                .collect();
            let lists: Vec<_> = (0..)
                .zip(h.lists)
                .map(|(binding, &(stride, each))| VertexInputBindingDescription {
                    binding,
                    stride,
                    input_rate: each.into(),
                })
                .collect();
            let mut v: PipelineVertexInputStateCreateInfo = zeroed();
            v.vertex_attribute_description_count = inputs.len() as u32;
            v.p_vertex_attribute_descriptions = inputs.as_ptr();
            v.vertex_binding_description_count = lists.len() as u32;
            v.p_vertex_binding_descriptions = lists.as_ptr();
            let mut form: PipelineInputAssemblyStateCreateInfo = zeroed();
            form.topology = h.topology;
            let mut faces: PipelineRasterizationStateCreateInfo = zeroed();
            faces.line_width = 1.0;
            let mut d: PipelineDepthStencilStateCreateInfo = zeroed();
            if let Some(op) = h.depth {
                d.depth_test_enable = 1;
                d.depth_write_enable = 1;
                d.depth_compare_op = op;
            }
            if let Some((test, pass)) = h.stencil {
                d.stencil_test_enable = 1;
                (d.front.compare_op, d.front.pass_op) = (test, pass);
                d.back = d.front;
            }
            // As ANGLE does: these come by commands.
            let set = [3, 4, 6, 7, 8];
            let mut changes: PipelineDynamicStateCreateInfo = zeroed();
            changes.dynamic_state_count = set.len() as u32;
            changes.p_dynamic_states = set.as_ptr();
            let mut a: PipelineColorBlendAttachmentState = zeroed();
            a.color_write_mask = h.write;
            if let Some((from, to)) = h.blend {
                a.blend_enable = 1;
                (a.src_color_blend_factor, a.dst_color_blend_factor) = (from, to);
                (a.src_alpha_blend_factor, a.dst_alpha_blend_factor) = (from, to);
            }
            let mut b: PipelineColorBlendStateCreateInfo = zeroed();
            b.attachment_count = 1;
            b.p_attachments = &a;
            let mut i: GraphicsPipelineCreateInfo = zeroed();
            i.stage_count = count as u32;
            i.p_stages = stages.as_ptr();
            i.p_vertex_input_state = &v;
            i.p_input_assembly_state = &form;
            i.p_rasterization_state = &faces;
            i.p_depth_stencil_state = &d;
            i.p_color_blend_state = &b;
            i.p_dynamic_state = &changes;
            made(|p| sefar_vkCreateGraphicsPipelines(self.device, 0, 1, &i, null(), p))
        }
    }
    /// A set with one thing in it, at binding 0 or 1.
    fn set(&self, binding: u32, kind: i32, given: (u64, u64)) -> u64 {
        unsafe {
            let mut b: DescriptorSetLayoutBinding = zeroed();
            b.binding = binding;
            b.descriptor_type = kind;
            b.descriptor_count = 1;
            let mut i: DescriptorSetLayoutCreateInfo = zeroed();
            i.binding_count = 1;
            i.p_bindings = &b;
            let layout = made(|l| sefar_vkCreateDescriptorSetLayout(self.device, &i, null(), l));
            let pool = made(|p| sefar_vkCreateDescriptorPool(self.device, &zeroed(), null(), p));
            let mut i: DescriptorSetAllocateInfo = zeroed();
            i.descriptor_pool = pool;
            i.descriptor_set_count = 1;
            i.p_set_layouts = &layout;
            let set = made(|s| sefar_vkAllocateDescriptorSets(self.device, &i, s));
            let picture = DescriptorImageInfo {
                sampler: given.1,
                image_view: given.0,
                image_layout: 0,
            };
            let buffer = DescriptorBufferInfo {
                buffer: given.0,
                offset: 0,
                range: 16,
            };
            let mut w: WriteDescriptorSet = zeroed();
            w.dst_set = set;
            w.dst_binding = binding;
            w.descriptor_count = 1;
            w.descriptor_type = kind;
            w.p_image_info = &picture;
            w.p_buffer_info = &buffer;
            sefar_vkUpdateDescriptorSets(self.device, 1, &w, 0, null());
            set
        }
    }
    fn sampler(&self, linear: bool) -> u64 {
        unsafe {
            let mut i: SamplerCreateInfo = zeroed();
            i.mag_filter = linear.into();
            i.min_filter = linear.into();
            i.address_mode_u = SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
            i.address_mode_v = SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
            made(|s| sefar_vkCreateSampler(self.device, &i, null(), s))
        }
    }
    /// Record, and carry out.
    fn run(&self, f: impl FnOnce(usize)) {
        unsafe {
            let mut i: CommandBufferAllocateInfo = zeroed();
            i.command_pool = self.pool;
            i.command_buffer_count = 1;
            let c = made(|c| sefar_vkAllocateCommandBuffers(self.device, &i, c));
            ok(sefar_vkBeginCommandBuffer(c, &zeroed()));
            f(c);
            ok(sefar_vkEndCommandBuffer(c));
            let fence = made(|f| sefar_vkCreateFence(self.device, &zeroed(), null(), f));
            assert_eq!(sefar_vkGetFenceStatus(self.device, fence), NOT_READY);
            let mut s: SubmitInfo = zeroed();
            s.command_buffer_count = 1;
            s.p_command_buffers = &c;
            ok(sefar_vkQueueSubmit(self.queue, 1, &s, fence));
            ok(sefar_vkWaitForFences(self.device, 1, &fence, 1, u64::MAX));
            sefar_vkDestroyFence(self.device, fence, null());
        }
    }
    /// Begin a pass over all of a picture, with a pipeline, vertices and
    /// what ANGLE pushes.
    fn begin(&self, c: usize, to: Pic, (pass, frame): (u64, u64), clear: [f32; 4]) {
        unsafe {
            let mut values: [ClearValue; 2] = zeroed();
            values[0].color.float32 = clear;
            values[1].depth_stencil = ClearDepthStencilValue {
                depth: 1.0,
                stencil: 7,
            };
            let mut i: RenderPassBeginInfo = zeroed();
            i.render_pass = pass;
            i.framebuffer = frame;
            i.render_area = rect(0, 0, to.size[0], to.size[1]);
            i.clear_value_count = 2;
            i.p_clear_values = values.as_ptr();
            sefar_vkCmdBeginRenderPass(c, &i, 0);
            let v = Viewport {
                x: 0.0,
                y: 0.0,
                width: to.size[0] as f32,
                height: to.size[1] as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            sefar_vkCmdSetViewport(c, 0, 1, &v);
            sefar_vkCmdSetScissor(c, 0, 1, &i.render_area);
            // Nothing turned, and depths of -1 to 1.
            let mut pushed = [0u32; 12];
            pushed[3] = 0x7f7f_7f7f;
            pushed[4] = 1 << 20;
            sefar_vkCmdPushConstants(c, self.layout, 0x31, 0, 48, pushed.as_ptr().cast());
        }
    }
    fn bind(&self, c: usize, pipeline: u64, lists: &[u64]) {
        unsafe {
            sefar_vkCmdBindPipeline(c, 0, pipeline);
            let none = vec![0u64; lists.len()];
            sefar_vkCmdBindVertexBuffers(c, 0, lists.len() as u32, lists.as_ptr(), none.as_ptr());
        }
    }
    /// The bytes of a picture's level.
    fn read(&self, p: Pic, level: u32, aspect: u32) -> Vec<u8> {
        let size = p.size.map(|s| (s >> level).max(1));
        let each = match p.format {
            FORMAT_R5G6B5_UNORM_PACK16 | FORMAT_R4G4B4A4_UNORM_PACK16 | FORMAT_D16_UNORM => 2,
            FORMAT_R8_UNORM => 1,
            _ if aspect == IMAGE_ASPECT_STENCIL_BIT => 1,
            _ => 4,
        };
        let (b, to) = self.buffer(&vec![0; (size[0] * size[1]) as usize * each]);
        let part = BufferImageCopy {
            buffer_offset: 0,
            buffer_row_length: 0,
            buffer_image_height: 0,
            image_subresource: layers(aspect, level, 0),
            image_offset: at(0, 0),
            image_extent: extent(size[0], size[1]),
        };
        self.run(|c| unsafe { sefar_vkCmdCopyImageToBuffer(c, p.image, 0, b, 1, &part) });
        to.to_vec()
    }
    fn fill(&self, p: Pic, level: u32, from: &[u8]) {
        let (b, _) = self.buffer(from);
        let part = BufferImageCopy {
            buffer_offset: 0,
            buffer_row_length: 0,
            buffer_image_height: 0,
            image_subresource: layers(COLOR, level, 0),
            image_offset: at(0, 0),
            image_extent: extent((p.size[0] >> level).max(1), (p.size[1] >> level).max(1)),
        };
        self.run(|c| unsafe { sefar_vkCmdCopyBufferToImage(c, b, p.image, 0, 1, &part) });
    }
    /// One draw of everything over a cleared picture.
    fn one(&self, to: Pic, clear: [f32; 4], h: &How, v: &[u8], count: u32) {
        let pass = self.pass(to, None, true);
        let (p, (v, _)) = (self.pipeline(h), self.buffer(v));
        self.run(|c| unsafe {
            self.begin(c, to, pass, clear);
            self.bind(c, p, &[v]);
            sefar_vkCmdDraw(c, count, 1, 0, 0);
            sefar_vkCmdEndRenderPass(c);
        });
    }
}
impl Drop for Gl {
    fn drop(&mut self) {
        unsafe {
            sefar_vkDestroyCommandPool(self.device, self.pool, null());
            sefar_vkDestroyDevice(self.device, null());
        }
    }
}

/// Over everything.
const ALL: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];
fn texel(all: &[u8], wide: usize, x: usize, y: usize) -> [u8; 4] {
    let at = (y * wide + x) * 4;
    [all[at], all[at + 1], all[at + 2], all[at + 3]]
}

#[test]
fn the_triangle_of_the_test_page() {
    let gl = Gl::new();
    // Its top is in the middle of the first line here: y goes down.
    let v = bytes(&[0.0, -0.9, -0.9, 0.9, 0.9, 0.9]);
    for (format, orange, blue) in [
        (FORMAT_R8G8B8A8_UNORM, [255, 128, 0, 255], [0, 0, 255, 255]),
        (FORMAT_B8G8R8A8_UNORM, [0, 128, 255, 255], [255, 0, 0, 255]),
    ] {
        let to = gl.picture(format, [64, 48]);
        gl.one(to, [0.0, 0.0, 1.0, 1.0], &How::default(), &v, 3);
        let all = gl.read(to, 0, COLOR);
        assert_eq!(texel(&all, 64, 32, 30), orange);
        assert_eq!(texel(&all, 64, 2, 2), blue);
        assert_eq!(texel(&all, 64, 61, 2), blue);
        assert_eq!(texel(&all, 64, 8, 44), orange);
    }
}

#[test]
fn formats_keep_what_they_have() {
    let gl = Gl::new();
    let to = gl.picture(FORMAT_R5G6B5_UNORM_PACK16, [4, 4]);
    gl.one(to, [0.0; 4], &How::default(), &bytes(&ALL), 3);
    // 31, 32 of 63, 0
    assert_eq!(
        gl.read(to, 0, COLOR)[..2],
        (31u16 << 11 | 32 << 5).to_le_bytes()
    );
    let to = gl.picture(FORMAT_R8_UNORM, [4, 4]);
    gl.one(to, [0.0; 4], &How::default(), &bytes(&ALL), 3);
    assert_eq!(gl.read(to, 0, COLOR), [255; 16]);
    let to = gl.picture(FORMAT_R4G4B4A4_UNORM_PACK16, [2, 1]);
    gl.fill(to, 0, &[0x34, 0x12, 0xcd, 0xab]);
    assert_eq!(gl.read(to, 0, COLOR), [0x34, 0x12, 0xcd, 0xab]);
}

#[test]
fn colours_written_and_mixed() {
    let gl = Gl::new();
    let to = gl.picture(FORMAT_R8G8B8A8_UNORM, [4, 4]);
    // Only red and opacity.
    let h = How {
        write: 1 | 8,
        ..How::default()
    };
    gl.one(to, [0.0, 0.0, 1.0, 0.0], &h, &bytes(&ALL), 3);
    assert_eq!(texel(&gl.read(to, 0, COLOR), 4, 1, 1), [255, 0, 255, 255]);
    // Both added.
    let h = How {
        blend: Some((1, 1)),
        ..How::default()
    };
    gl.one(to, [0.0, 0.25, 1.0, 0.0], &h, &bytes(&ALL), 3);
    assert_eq!(texel(&gl.read(to, 0, COLOR), 4, 1, 1), [255, 192, 255, 255]);
}

#[test]
fn uniforms_move_with_their_offsets() {
    let gl = Gl::new();
    let to = gl.picture(FORMAT_R8G8B8A8_UNORM, [4, 4]);
    let mut colors = vec![0; 256];
    colors[..16].copy_from_slice(&bytes(&[1.0, 0.0, 0.0, 1.0]));
    colors.extend(bytes(&[0.0, 1.0, 0.0, 1.0]));
    let (b, _) = gl.buffer(&colors);
    let set = gl.set(1, DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC, (b, 0));
    let h = How {
        programs: [VERTEX, GIVEN],
        ..How::default()
    };
    let (pass, p, (v, _)) = (
        gl.pass(to, None, true),
        gl.pipeline(&h),
        gl.buffer(&bytes(&ALL)),
    );
    // Beyond its buffer there is nothing: zeros.
    for (offset, want) in [
        (0, [255, 0, 0, 255]),
        (256, [0, 255, 0, 255]),
        (4096, [0; 4]),
    ] {
        gl.run(|c| unsafe {
            gl.begin(c, to, pass, [0.0, 0.0, 1.0, 1.0]);
            gl.bind(c, p, &[v]);
            sefar_vkCmdBindDescriptorSets(c, 0, gl.layout, 0, 1, &set, 1, &offset);
            sefar_vkCmdDraw(c, 3, 1, 0, 0);
            sefar_vkCmdEndRenderPass(c);
        });
        assert_eq!(texel(&gl.read(to, 0, COLOR), 4, 2, 2), want);
    }
}

#[test]
fn indices_instances_and_what_is_not_there() {
    let gl = Gl::new();
    let to = gl.picture(FORMAT_R8G8B8A8_UNORM, [8, 8]);
    let pass = gl.pass(to, None, true);
    // Two that are nowhere, then a square; four numbers are one vertex here.
    let v = [[9.0, 9.0]; 2]
        .into_iter()
        .chain([[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]]);
    let (v, _) = gl.buffer(&bytes(&v.flatten().collect::<Vec<_>>()));
    let p = gl.pipeline(&How::default());
    let order = [0, 0, 1, 2, 2, 1, 3u32];
    let small: Vec<u8> = order.iter().map(|n| *n as u8).collect();
    let half: Vec<u8> = order
        .iter()
        .flat_map(|n| (*n as u16).to_le_bytes())
        .collect();
    let full: Vec<u8> = order.iter().flat_map(|n| n.to_le_bytes()).collect();
    let orange = |all: Vec<u8>| all.chunks(4).filter(|t| **t == [255, 128, 0, 255]).count();
    for (list, kind) in [
        (small, INDEX_TYPE_UINT8_EXT),
        (half, INDEX_TYPE_UINT16),
        (full, INDEX_TYPE_UINT32),
    ] {
        let (list, _) = gl.buffer(&list);
        // The last one: indices that say what no vertex has.
        for (add, want) in [(2, 64), (1 << 30, 0)] {
            gl.run(|c| unsafe {
                gl.begin(c, to, pass, [0.0; 4]);
                gl.bind(c, p, &[v]);
                sefar_vkCmdBindIndexBuffer(c, list, 0, kind);
                sefar_vkCmdDrawIndexed(c, 6, 1, 1, add, 0);
                sefar_vkCmdEndRenderPass(c);
            });
            assert_eq!(orange(gl.read(to, 0, COLOR)), want);
        }
    }
    // More indices than there are: nothing, and nothing breaks.
    // By instance: the same place for all three, so no triangle.
    let h = How {
        lists: &[(8, true)],
        ..How::default()
    };
    let by_instance = gl.pipeline(&h);
    gl.run(|c| unsafe {
        gl.begin(c, to, pass, [0.0; 4]);
        gl.bind(c, by_instance, &[v]);
        sefar_vkCmdDraw(c, 3, 4, 0, 0);
        sefar_vkCmdDrawIndexed(c, 3, 1, 0, 0, 0);
        sefar_vkCmdEndRenderPass(c);
    });
    assert_eq!(orange(gl.read(to, 0, COLOR)), 0);
}

#[test]
fn textures_in_any_order_of_colours() {
    let gl = Gl::new();
    let look = |format, swizzle| {
        let from = gl.picture(format, [2, 2]);
        let four = [
            [10, 20, 30, 255],
            [40, 50, 60, 255],
            [70, 80, 90, 255],
            [100, 110, 120, 255],
        ];
        gl.fill(from, 0, four.as_flattened());
        let view = gl.view(from, swizzle, 0);
        let set = gl.set(
            0,
            DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER,
            (view, gl.sampler(false)),
        );
        let to = gl.picture(FORMAT_R8G8B8A8_UNORM, [4, 4]);
        let h = How {
            programs: PICTURE,
            inputs: &[
                (0, FORMAT_R32G32_SFLOAT, 0, 0),
                (1, FORMAT_R32G32_SFLOAT, 8, 0),
            ],
            lists: &[(16, false)],
            topology: PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP,
            ..How::default()
        };
        let v = [
            [-1.0, -1.0, 0.0, 0.0],
            [1.0, -1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0, 1.0],
            [1.0; 4],
        ];
        let (v, _) = gl.buffer(&bytes(v.as_flattened()));
        let (pass, p) = (gl.pass(to, None, true), gl.pipeline(&h));
        gl.run(|c| unsafe {
            gl.begin(c, to, pass, [0.0; 4]);
            gl.bind(c, p, &[v]);
            sefar_vkCmdBindDescriptorSets(c, 0, gl.layout, 0, 1, &set, 0, null());
            sefar_vkCmdDraw(c, 4, 1, 0, 0);
            sefar_vkCmdEndRenderPass(c);
        });
        let all = gl.read(to, 0, COLOR);
        [
            texel(&all, 4, 0, 0),
            texel(&all, 4, 3, 0),
            texel(&all, 4, 0, 3),
        ]
    };
    let plain = look(FORMAT_R8G8B8A8_UNORM, [0; 4]);
    assert_eq!(
        plain,
        [[10, 20, 30, 255], [40, 50, 60, 255], [70, 80, 90, 255]]
    );
    let blue = look(FORMAT_B8G8R8A8_UNORM, [0; 4]);
    assert_eq!(
        blue,
        [[30, 20, 10, 255], [60, 50, 40, 255], [90, 80, 70, 255]]
    );
    let (r, one, zero) = (
        COMPONENT_SWIZZLE_R,
        COMPONENT_SWIZZLE_ONE,
        COMPONENT_SWIZZLE_ZERO,
    );
    let gray = look(FORMAT_R8G8B8A8_UNORM, [r, r, r, one]);
    assert_eq!(
        gray,
        [[10, 10, 10, 255], [40, 40, 40, 255], [70, 70, 70, 255]]
    );
    let other = look(FORMAT_R8G8B8A8_UNORM, [zero, COMPONENT_SWIZZLE_B, one, one]);
    assert_eq!(
        other,
        [[0, 30, 255, 255], [0, 60, 255, 255], [0, 90, 255, 255]]
    );
}

#[test]
fn depths_and_stencils() {
    let gl = Gl::new();
    let to = gl.picture(FORMAT_R8G8B8A8_UNORM, [8, 8]);
    let deep = gl.picture(FORMAT_D32_SFLOAT_S8_UINT, [8, 8]);
    let h = How {
        programs: [FLAT, SMOOTH],
        inputs: &[
            (0, FORMAT_R32G32B32A32_SFLOAT, 0, 0),
            (1, FORMAT_R32G32B32A32_SFLOAT, 16, 0),
        ],
        lists: &[(32, false)],
        depth: Some(1),
        ..How::default()
    };
    let p = gl.pipeline(&h);
    let three = |z: f32, color: [f32; 4]| -> Vec<f32> {
        let corners = ALL.as_chunks::<2>().0.iter();
        corners
            .flat_map(|[x, y]| [[*x, *y, z, 1.0], color].concat())
            .collect()
    };
    let near = three(0.25, [0.0, 1.0, 0.0, 1.0]);
    let far = three(0.75, [1.0, 0.0, 0.0, 1.0]);
    let (v, _) = gl.buffer(&bytes(&[near, far].concat()));
    let pass = gl.pass(to, Some(deep), true);
    gl.run(|c| unsafe {
        gl.begin(c, to, pass, [0.0; 4]);
        gl.bind(c, p, &[v]);
        sefar_vkCmdDraw(c, 6, 1, 0, 0);
        // Forget the depth on the left: there the far one is seen.
        let mut a: ClearAttachment = zeroed();
        a.aspect_mask = IMAGE_ASPECT_DEPTH_BIT;
        a.clear_value.depth_stencil.depth = 1.0;
        let r = ClearRect {
            rect: rect(0, 0, 4, 8),
            base_array_layer: 0,
            layer_count: 1,
        };
        sefar_vkCmdClearAttachments(c, 1, &a, 1, &r);
        sefar_vkCmdDraw(c, 3, 1, 3, 0);
        sefar_vkCmdEndRenderPass(c);
    });
    let all = gl.read(to, 0, COLOR);
    assert_eq!(texel(&all, 8, 1, 4), [255, 0, 0, 255]);
    assert_eq!(texel(&all, 8, 6, 4), [0, 255, 0, 255]);
    let depth = gl.read(deep, 0, IMAGE_ASPECT_DEPTH_BIT);
    assert_eq!(texel(&depth, 8, 1, 4), 0.75f32.to_le_bytes());
    assert_eq!(texel(&depth, 8, 6, 4), 0.25f32.to_le_bytes());
    assert_eq!(gl.read(deep, 0, IMAGE_ASPECT_STENCIL_BIT), [7; 64]);
    // Two bytes each in a buffer.
    let half = gl.picture(FORMAT_D16_UNORM, [2, 1]);
    let (b, _) = gl.buffer(&[0xff, 0xff, 0x34, 0x12]);
    let part = BufferImageCopy {
        buffer_offset: 0,
        buffer_row_length: 0,
        buffer_image_height: 0,
        image_subresource: layers(IMAGE_ASPECT_DEPTH_BIT, 0, 0),
        image_offset: at(0, 0),
        image_extent: extent(2, 1),
    };
    gl.run(|c| unsafe { sefar_vkCmdCopyBufferToImage(c, b, half.image, 0, 1, &part) });
    assert_eq!(
        gl.read(half, 0, IMAGE_ASPECT_DEPTH_BIT),
        [0xff, 0xff, 0x34, 0x12]
    );
}

/// A part of a picture up and down again, from the middle of a buffer whose
/// lines are longer: nothing beside it changes, on either side.
#[test]
fn parts_of_pictures_are_copied_and_nothing_beside_them() {
    let gl = Gl::new();
    for (format, each) in [
        (FORMAT_R8G8B8A8_UNORM, 4),
        (FORMAT_B8G8R8A8_UNORM, 4),
        (FORMAT_R5G6B5_UNORM_PACK16, 2),
        (FORMAT_R8_UNORM, 1),
    ] {
        const WIDE: usize = 11;
        let old: Vec<u8> = (0..8 * 6 * each).map(|n| n as u8 ^ 0x5a).collect();
        let p = gl.picture(format, [8, 6]);
        gl.fill(p, 0, &old);
        let new: Vec<u8> = (0..5 + WIDE * 3 * each).map(|n| n as u8).collect();
        let part = BufferImageCopy {
            buffer_offset: 5,
            buffer_row_length: WIDE as u32,
            buffer_image_height: 0,
            image_subresource: layers(COLOR, 0, 0),
            image_offset: at(2, 1),
            image_extent: extent(5, 3),
        };
        let (b, _) = gl.buffer(&new);
        gl.run(|c| unsafe { sefar_vkCmdCopyBufferToImage(c, b, p.image, 0, 1, &part) });
        let line = |y: usize| 5 + y * WIDE * each;
        let mut want = old.clone();
        for y in 0..3 {
            let to = ((y + 1) * 8 + 2) * each;
            want[to..to + 5 * each].copy_from_slice(&new[line(y)..line(y) + 5 * each]);
        }
        assert_eq!(gl.read(p, 0, COLOR), want, "{format}");

        let (b, all) = gl.buffer(&vec![0xee; new.len()]);
        gl.run(|c| unsafe { sefar_vkCmdCopyImageToBuffer(c, p.image, 0, b, 1, &part) });
        let mut want = vec![0xee; new.len()];
        for y in 0..3 {
            let l = line(y);
            want[l..l + 5 * each].copy_from_slice(&new[l..l + 5 * each]);
        }
        assert_eq!(all, want, "{format}");

        // To another picture: the bytes stay, whatever they mean there.
        let other = match format {
            FORMAT_R8G8B8A8_UNORM => FORMAT_B8G8R8A8_UNORM,
            f => f,
        };
        let q = gl.picture(other, [8, 6]);
        gl.fill(q, 0, &old);
        let part = ImageCopy {
            src_subresource: layers(COLOR, 0, 0),
            src_offset: at(2, 1),
            dst_subresource: layers(COLOR, 0, 0),
            dst_offset: at(1, 2),
            extent: extent(5, 3),
        };
        gl.run(|c| unsafe { sefar_vkCmdCopyImage(c, p.image, 0, q.image, 0, 1, &part) });
        let mut want = old;
        for y in 0..3 {
            let (l, to) = (line(y), ((y + 2) * 8 + 1) * each);
            want[to..to + 5 * each].copy_from_slice(&new[l..l + 5 * each]);
        }
        assert_eq!(gl.read(q, 0, COLOR), want, "{format}");
    }
}

/// A place marked by a pipeline without a pixel program, then drawn into
/// where it is marked, and where it is not; then its depths are looked at.
#[test]
fn marks_and_draws_where_it_is_marked() {
    let gl = Gl::new();
    let to = gl.picture(FORMAT_R8G8B8A8_UNORM, [8, 8]);
    let deep = gl.picture(FORMAT_D32_SFLOAT_S8_UINT, [8, 8]);
    let four = (0, FORMAT_R32G32B32A32_SFLOAT, 0, 0);
    let color = (1, FORMAT_R32G32B32A32_SFLOAT, 16, 0);
    let whole = How {
        programs: [FLAT, SMOOTH],
        inputs: &[four, color],
        lists: &[(32, false)],
        ..How::default()
    };
    // Always, and put the number there; without a colour.
    let mark = gl.pipeline(&How {
        programs: [FLAT, &[]],
        stencil: Some((7, 2)),
        depth: Some(1),
        ..whole
    });
    // Equal, or not; and keep.
    let [equal, other] = [2, 5].map(|test| {
        gl.pipeline(&How {
            stencil: Some((test, 0)),
            blend: Some((10, 0)),
            ..whole
        })
    });
    // The left half, nearer than all.
    let half = [
        [-1.0, -1.0],
        [0.0, -1.0],
        [-1.0, 1.0],
        [-1.0, 1.0],
        [0.0, -1.0],
        [0.0, 1.0],
    ];
    let half = half.map(|[x, y]: [f32; 2]| [x, y, 0.25, 1.0, 0.0, 0.0, 0.0, 0.0]);
    let all = ALL.as_chunks::<2>().0.iter();
    let all: Vec<f32> = all
        .flat_map(|&[x, y]| [x, y, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0])
        .collect();
    let (v, _) = gl.buffer(&bytes(&[half.as_flattened(), &all].concat()));
    let pass = gl.pass(to, Some(deep), true);
    gl.run(|c| unsafe {
        gl.begin(c, to, pass, [0.0; 4]);
        gl.bind(c, mark, &[v]);
        for faces in [1, 2] {
            sefar_vkCmdSetStencilCompareMask(c, faces, 0xff);
            sefar_vkCmdSetStencilWriteMask(c, faces, 0x0f);
            sefar_vkCmdSetStencilReference(c, faces, 0xf9);
        }
        sefar_vkCmdDraw(c, 6, 1, 0, 0);
        sefar_vkCmdSetStencilReference(c, 3, 9);
        // The colour given is what is seen.
        gl.bind(c, equal, &[v]);
        sefar_vkCmdSetBlendConstants(c, &[1.0, 0.0, 0.0, 1.0]);
        sefar_vkCmdDraw(c, 3, 1, 6, 0);
        gl.bind(c, other, &[v]);
        sefar_vkCmdSetBlendConstants(c, &[0.0, 0.0, 1.0, 1.0]);
        sefar_vkCmdDraw(c, 3, 1, 6, 0);
        sefar_vkCmdEndRenderPass(c);
    });
    let seen = gl.read(to, 0, COLOR);
    assert_eq!(texel(&seen, 8, 1, 4), [255, 0, 0, 255]);
    assert_eq!(texel(&seen, 8, 1, 4), [255, 0, 0, 255]);
    assert_eq!(texel(&seen, 8, 6, 4), [0, 0, 255, 255]);
    // 7 was there: only the lower four bits may change.
    let marks = gl.read(deep, 0, IMAGE_ASPECT_STENCIL_BIT);
    assert_eq!((marks[1], marks[6]), (9, 7));

    let look = gl.pipeline(&How {
        programs: PICTURE,
        inputs: &[
            (0, FORMAT_R32G32_SFLOAT, 0, 0),
            (1, FORMAT_R32G32_SFLOAT, 8, 0),
        ],
        lists: &[(16, false)],
        ..How::default()
    });
    let set = gl.set(
        0,
        DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER,
        (deep.view, gl.sampler(false)),
    );
    let v = [
        [-1.0, -1.0, 0.0, 0.0],
        [3.0, -1.0, 2.0, 0.0],
        [-1.0, 3.0, 0.0, 2.0],
    ];
    let (v, _) = gl.buffer(&bytes(v.as_flattened()));
    let pass = gl.pass(to, None, true);
    gl.run(|c| unsafe {
        gl.begin(c, to, pass, [0.0; 4]);
        gl.bind(c, look, &[v]);
        sefar_vkCmdBindDescriptorSets(c, 0, gl.layout, 0, 1, &set, 0, null());
        sefar_vkCmdDraw(c, 3, 1, 0, 0);
        sefar_vkCmdEndRenderPass(c);
    });
    let seen = gl.read(to, 0, COLOR);
    assert_eq!(texel(&seen, 8, 1, 4), [64, 0, 0, 255]);
    assert_eq!(texel(&seen, 8, 6, 4), [255, 0, 0, 255]);
}

#[test]
fn copies_and_other_sizes() {
    let gl = Gl::new();
    let from = gl.picture_of(FORMAT_R8G8B8A8_UNORM, [4, 4], 3, 1);
    let four: Vec<u8> = (0..16).flat_map(|n| [n * 10, n, 200, 255]).collect();
    gl.fill(from, 0, &four);
    let part = |a: [Offset3D; 2], b: [Offset3D; 2], level| ImageBlit {
        src_subresource: layers(COLOR, 0, 0),
        src_offsets: a,
        dst_subresource: layers(COLOR, level, 0),
        dst_offsets: b,
    };
    let all = [at(0, 0), at(4, 4)];
    // Smaller, in the same picture; upside down, in another.
    let small = part(all, [at(0, 0), at(2, 2)], 1);
    let turned = part(all, [at(0, 4), at(4, 0)], 0);
    let to = gl.picture(FORMAT_B8G8R8A8_UNORM, [4, 4]);
    let same = gl.picture(FORMAT_R8G8B8A8_UNORM, [4, 4]);
    let corner = ImageCopy {
        src_subresource: layers(COLOR, 0, 0),
        src_offset: at(2, 2),
        dst_subresource: layers(COLOR, 0, 0),
        dst_offset: at(0, 1),
        extent: extent(2, 2),
    };
    // Where it does not fit nothing happens.
    let outside = ImageCopy {
        dst_offset: at(3, 3),
        ..corner
    };
    gl.run(|c| unsafe {
        sefar_vkCmdBlitImage(c, from.image, 0, from.image, 0, 1, &small, FILTER_LINEAR);
        sefar_vkCmdBlitImage(c, from.image, 0, to.image, 0, 1, &turned, FILTER_NEAREST);
        sefar_vkCmdCopyImage(c, from.image, 0, same.image, 0, 1, &corner);
        sefar_vkCmdCopyImage(c, from.image, 0, same.image, 0, 1, &outside);
    });
    // The middle of 0, 1, 4 and 5.
    assert_eq!(texel(&gl.read(from, 1, COLOR), 2, 0, 0)[0], 25);
    let turned = gl.read(to, 0, COLOR);
    assert_eq!(texel(&turned, 4, 1, 0), [200, 13, 130, 255]);
    assert_eq!(texel(&turned, 4, 0, 3), [200, 0, 0, 255]);
    let same = gl.read(same, 0, COLOR);
    assert_eq!(texel(&same, 4, 0, 1), [100, 10, 200, 255]);
    assert_eq!(texel(&same, 4, 1, 2), [150, 15, 200, 255]);
    assert_eq!(texel(&same, 4, 3, 3), [0; 4]);
    assert_eq!(gl.read(from, 0, COLOR), four);
}

#[test]
fn counts_what_is_seen() {
    let gl = Gl::new();
    let to = gl.picture(FORMAT_R8G8B8A8_UNORM, [8, 8]);
    let (pass, p, (v, _)) = (
        gl.pass(to, None, true),
        gl.pipeline(&How::default()),
        gl.buffer(&bytes(&ALL)),
    );
    unsafe {
        let mut i: QueryPoolCreateInfo = zeroed();
        i.query_count = 2;
        let q = made(|q| sefar_vkCreateQueryPool(gl.device, &i, null(), q));
        let mut got = [9u32; 4];
        let mut ask = || {
            let more = QUERY_RESULT_WITH_AVAILABILITY_BIT;
            let c = sefar_vkGetQueryPoolResults(
                gl.device,
                q,
                0,
                2,
                16,
                got.as_mut_ptr().cast(),
                8,
                more,
            );
            (c, got)
        };
        assert_eq!(ask(), (NOT_READY, [9, 0, 9, 0]));
        gl.run(|c| {
            sefar_vkCmdResetQueryPool(c, q, 0, 2);
            gl.begin(c, to, pass, [0.0; 4]);
            gl.bind(c, p, &[v]);
            sefar_vkCmdBeginQuery(c, q, 0, 0);
            sefar_vkCmdDraw(c, 3, 1, 0, 0);
            sefar_vkCmdEndQuery(c, q, 0);
            sefar_vkCmdBeginQuery(c, q, 1, 0);
            sefar_vkCmdEndQuery(c, q, 1);
            sefar_vkCmdEndRenderPass(c);
        });
        assert_eq!(ask(), (SUCCESS, [64, 1, 0, 1]));
        sefar_vkDestroyQueryPool(gl.device, q, null());
    }
}

#[test]
fn says_what_it_can() {
    unsafe {
        let mut n = 0;
        ok(sefar_vkEnumerateDeviceExtensionProperties(
            physical(),
            null(),
            &mut n,
            core::ptr::null_mut(),
        ));
        let mut all: [ExtensionProperties; 1] = zeroed();
        assert_eq!(n, 3);
        n = 1;
        let code = sefar_vkEnumerateDeviceExtensionProperties(
            physical(),
            null(),
            &mut n,
            all.as_mut_ptr(),
        );
        assert_eq!((code, n), (INCOMPLETE, 1));
        // What it does not have it refuses.
        let name = c"VK_KHR_swapchain".as_ptr();
        let mut i: DeviceCreateInfo = zeroed();
        i.enabled_extension_count = 1;
        i.pp_enabled_extension_names = &name;
        let mut d = 0;
        assert_eq!(
            sefar_vkCreateDevice(physical(), &i, null(), &mut d),
            ERROR_EXTENSION_NOT_PRESENT
        );
        // Every format that can be drawn into can be made.
        let mut i: PhysicalDeviceImageFormatInfo2 = zeroed();
        i.ty = IMAGE_TYPE_2D;
        i.usage = IMAGE_USAGE_COLOR_ATTACHMENT_BIT;
        let mut p: ImageFormatProperties2 = zeroed();
        let mut can = 0;
        for format in 0..200 {
            let mut f: FormatProperties = zeroed();
            sefar_vkGetPhysicalDeviceFormatProperties(physical(), format, &mut f);
            i.format = format;
            let code = sefar_vkGetPhysicalDeviceImageFormatProperties2(physical(), &i, &mut p);
            let draws = f.optimal_tiling_features & FORMAT_FEATURE_COLOR_ATTACHMENT_BIT != 0;
            assert_eq!(code == SUCCESS, draws, "{format}");
            can += u32::from(draws);
        }
        assert_eq!(can, 12);
        // Pictures of kinds it does not have are refused too.
        let gl = Gl::new();
        let mut i: ImageCreateInfo = zeroed();
        i.image_type = IMAGE_TYPE_2D;
        i.format = FORMAT_R8G8B8A8_UNORM;
        i.extent = extent(8, 8);
        i.mip_levels = 1;
        i.array_layers = 1;
        i.samples = 4;
        let mut to = 0;
        assert_ne!(sefar_vkCreateImage(gl.device, &i, null(), &mut to), SUCCESS);
        i.samples = 1;
        i.extent.width = 5000;
        assert_ne!(sefar_vkCreateImage(gl.device, &i, null(), &mut to), SUCCESS);
    }
}

/// Two pictures that look at each other, with depths and marks, over many
/// passes: the same with the graphics card (`SEFAR_VK_CARD`), whatever it
/// leaves out, as without one.
#[test]
fn a_long_scene_is_the_same_whoever_draws() {
    let before = crate::card::drawn();
    let gl = Gl::new();
    let mut next = 7u32;
    let mut any = |n: u32| {
        next = next.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (next >> 8) % n
    };
    let size = [40, 24];
    let formats = [FORMAT_R8G8B8A8_UNORM, FORMAT_B8G8R8A8_UNORM];
    let both = formats.map(|f| gl.picture(f, size));
    let deep = gl.picture(FORMAT_D32_SFLOAT_S8_UINT, size);
    let still = gl.picture_of(FORMAT_R8G8B8A8_UNORM, [16, 16], 5, 1);
    for level in 0..5 {
        let all: Vec<u8> = (0..4 * (16 >> level) * (16 >> level))
            .map(|_| any(256) as u8)
            .collect();
        gl.fill(still, level, &all);
    }
    let how = |looks: bool, blend, depth, stencil, topology| How {
        programs: if looks { PICTURE } else { [FLAT, SMOOTH] },
        inputs: if looks {
            &[
                (0, FORMAT_R32G32_SFLOAT, 0, 0),
                (1, FORMAT_R32G32_SFLOAT, 16, 0),
            ]
        } else {
            &[
                (0, FORMAT_R32G32B32A32_SFLOAT, 0, 0),
                (1, FORMAT_R32G32B32A32_SFLOAT, 16, 0),
            ]
        },
        lists: &[(32, false)],
        blend,
        depth,
        stencil,
        topology,
        ..How::default()
    };
    let mixes = [None, Some((6, 7)), Some((1, 1)), Some((10, 7))];
    let tests = [None, Some(1), Some(3), Some(7)];
    let marks = [None, Some((7, 2)), Some((2, 0)), Some((5, 3))];
    let pipelines: Vec<(bool, u64)> = (0..24)
        .map(|n| {
            let looks = n % 3 == 0;
            let h = how(
                looks,
                mixes[any(4) as usize],
                tests[any(4) as usize],
                marks[any(4) as usize],
                [
                    PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
                    PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP,
                ][any(2) as usize],
            );
            (looks, gl.pipeline(&h))
        })
        .collect();
    let corners: Vec<f32> = (0..90)
        .flat_map(|_| {
            let mut one = |low: f32, high: f32| low + (high - low) * any(1000) as f32 / 1000.0;
            let [x, y] = [one(-1.3, 1.3), one(-1.3, 1.3)];
            let z = one(0.0, 1.0);
            [
                x,
                y,
                z,
                1.0,
                one(0.0, 1.0),
                one(0.0, 1.0),
                one(0.0, 1.0),
                one(0.2, 1.0),
            ]
        })
        .collect();
    let (corners, _) = gl.buffer(&bytes(&corners));
    let order: Vec<u8> = (0..90u16)
        .flat_map(|_| (any(90) as u16).to_le_bytes())
        .collect();
    let (order, _) = gl.buffer(&order);
    let sampler = gl.sampler(true);
    let set = |p: Pic| {
        let kind = DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER;
        gl.set(0, kind, (p.view, sampler))
    };
    let sets = [set(both[0]), set(both[1]), set(still)];
    let passes = [true, false].map(|clear| both.map(|p| gl.pass(p, Some(deep), clear)));
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |all: &[u8]| {
        for b in all {
            sum = (sum ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3);
        }
    };
    for round in 0..60 {
        let n = any(2) as usize;
        let pass = passes[usize::from(round % 5 != 0)][n];
        gl.run(|c| unsafe {
            gl.begin(c, both[n], pass, [0.2, 0.4, 0.6, 0.5]);
            sefar_vkCmdSetBlendConstants(c, &[0.9, 0.5, 0.1, 0.7]);
            sefar_vkCmdSetStencilCompareMask(c, 3, 0xff);
            sefar_vkCmdSetStencilWriteMask(c, 3, 0x3f);
            for _ in 0..1 + any(9) {
                if any(6) == 0 {
                    let aspects = [
                        IMAGE_ASPECT_COLOR_BIT,
                        IMAGE_ASPECT_DEPTH_BIT,
                        IMAGE_ASPECT_STENCIL_BIT,
                    ];
                    let mut a: ClearAttachment = zeroed();
                    a.aspect_mask = aspects[any(3) as usize];
                    match a.aspect_mask {
                        IMAGE_ASPECT_COLOR_BIT => {
                            a.clear_value.color.float32 = [0.7, 0.3, 0.1, 1.0]
                        }
                        _ => {
                            a.clear_value.depth_stencil = ClearDepthStencilValue {
                                depth: 0.8,
                                stencil: 3,
                            }
                        }
                    }
                    let r = ClearRect {
                        rect: rect(any(20) as i32, any(12) as i32, 1 + any(20), 1 + any(12)),
                        base_array_layer: 0,
                        layer_count: 1,
                    };
                    sefar_vkCmdClearAttachments(c, 1, &a, 1, &r);
                    continue;
                }
                let (looks, p) = pipelines[any(24) as usize];
                gl.bind(c, p, &[corners]);
                sefar_vkCmdSetStencilReference(c, 3, any(8));
                if looks {
                    // Now and then the picture that is drawn into.
                    let set = &sets[[1 - n, 2, 2, 1 - n, n][any(5) as usize]];
                    sefar_vkCmdBindDescriptorSets(c, 0, gl.layout, 0, 1, set, 0, null());
                }
                let count = 3 + any(20);
                if any(2) == 0 {
                    sefar_vkCmdDraw(c, count, 1, any(60), 0);
                } else {
                    sefar_vkCmdBindIndexBuffer(c, order, 0, INDEX_TYPE_UINT16);
                    sefar_vkCmdDrawIndexed(c, count, 1, any(60), 0, 0);
                }
            }
            sefar_vkCmdEndRenderPass(c);
        });
        if any(4) == 0 {
            add(&gl.read(both[n], 0, COLOR));
        }
        if any(8) == 0 {
            // What comes from outside in between.
            let all: Vec<u8> = (0..40 * 24 * 4).map(|_| any(256) as u8).collect();
            gl.fill(both[1 - n], 0, &all);
        }
    }
    for p in both {
        add(&gl.read(p, 0, COLOR));
    }
    add(&gl.read(deep, 0, IMAGE_ASPECT_DEPTH_BIT));
    add(&gl.read(deep, 0, IMAGE_ASPECT_STENCIL_BIT));
    let after = crate::card::drawn();
    let [card, here] = [0, 1].map(|n| after[n] - before[n]);
    println!("a long scene: {card} draws by the card, {here} of its orders here, {sum:#x}");
    assert_eq!(sum, 0x4c10_e2d4_d02d_ece2);
}
