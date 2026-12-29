// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! What ANGLE calls: Vulkan 1.1's functions for this device. A queue
//! carries out what it is given before it returns, so fences are always
//! done and nothing has to wait.
//!
//! Safety, for all of them: Vulkan's own rules for its callers. What is
//! held is held until the program lets it go, and used by one thread at a
//! time where Vulkan asks for that.
use crate::{
    card,
    format::{Vertex, features, kind},
    object::*,
    paint::{self, PUSHED, Run, slice},
    record::{Cmd, Mark},
    say,
    vk::*,
};
use core::ffi::{CStr, c_char, c_void};
use sefar_3d::{MOST_SIDE, Wrap};
use std::{collections::BTreeMap, sync::Mutex, sync::atomic::Ordering};

/// The only one.
pub static PHYSICAL: Tagged<()> = Tagged { tag: TAG, own: () };
pub fn physical() -> PhysicalDeviceHandle {
    &raw const PHYSICAL as usize
}

/// By these ANGLE finds the device, and `--sefar-webgl-device` names it:
/// 0x5efa00000001.
pub const VENDOR: u32 = 0x5EFA;
pub const DEVICE: u32 = 1;
const EXTENSIONS: [&CStr; 3] = [
    c"VK_KHR_image_format_list",
    c"VK_EXT_index_type_uint8",
    c"VK_EXT_line_rasterization",
];
const VERSION: u32 = 1 << 22 | 1 << 12;

/// Memory for buffers and pictures begins on this.
const ALIGN: u64 = 256;
/// Most a computer of this kind gives to pictures.
const HEAP: u64 = 1 << 30;

macro_rules! answers {
    ($($(#[$m:meta])* fn $name:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)? $body:block)*) => {$(
        $(#[$m])*
        #[unsafe(no_mangle)]
        #[allow(unsafe_op_in_unsafe_fn, non_snake_case, clippy::missing_safety_doc, clippy::too_many_arguments)]
        pub unsafe extern "C" fn $name($($a: $t),*) $(-> $r)? $body
    )*};
}
type Asks = *const AllocationCallbacks;

/// Fill in a name.
fn write(to: &mut [c_char], name: &CStr) {
    for (to, from) in to.iter_mut().zip(name.to_bytes_with_nul()) {
        *to = *from as c_char;
    }
}

/// Vulkan's way to give a list: how many there are, or as many as fit.
unsafe fn list<T: Copy>(count: *mut u32, to: *mut T, all: &[T]) -> Code {
    unsafe {
        if to.is_null() {
            *count = all.len() as u32;
            return SUCCESS;
        }
        let n = all.len().min(*count as usize);
        core::ptr::copy_nonoverlapping(all.as_ptr(), to, n);
        *count = n as u32;
        if n < all.len() { INCOMPLETE } else { SUCCESS }
    }
}

/// Every structure of a chain that is asked to be filled in.
unsafe fn chain(mut at: *mut c_void, f: impl Fn(i32, *mut c_void)) {
    while let Some(s) = unsafe { at.cast::<BaseOutStructure>().as_ref() } {
        f(s.s_type, at);
        at = s.p_next.cast();
    }
}

fn limits() -> PhysicalDeviceLimits {
    // Counts and sizes: zero is a true answer for what is not here.
    let mut l: PhysicalDeviceLimits = unsafe { core::mem::zeroed() };
    let one = SAMPLE_COUNT_1_BIT;
    let drawn = samples();
    l.max_image_dimension1_d = MOST_SIDE;
    l.max_image_dimension2_d = MOST_SIDE;
    l.max_image_dimension3_d = 256;
    l.max_image_dimension_cube = MOST_SIDE;
    l.max_image_array_layers = 256;
    l.max_texel_buffer_elements = 65536;
    l.max_uniform_buffer_range = 65536;
    l.max_storage_buffer_range = 1 << 27;
    l.max_push_constants_size = PUSHED as u32;
    l.max_memory_allocation_count = 4096;
    l.max_sampler_allocation_count = 4000;
    l.buffer_image_granularity = 1;
    l.max_bound_descriptor_sets = 4;
    l.max_per_stage_descriptor_samplers = 16;
    l.max_per_stage_descriptor_uniform_buffers = 12;
    l.max_per_stage_descriptor_storage_buffers = 4;
    l.max_per_stage_descriptor_sampled_images = 16;
    l.max_per_stage_descriptor_storage_images = 4;
    l.max_per_stage_descriptor_input_attachments = 4;
    l.max_per_stage_resources = 128;
    l.max_descriptor_set_samplers = 96;
    l.max_descriptor_set_uniform_buffers = 72;
    l.max_descriptor_set_uniform_buffers_dynamic = 8;
    l.max_descriptor_set_storage_buffers = 24;
    l.max_descriptor_set_storage_buffers_dynamic = 4;
    l.max_descriptor_set_sampled_images = 96;
    l.max_descriptor_set_storage_images = 24;
    l.max_descriptor_set_input_attachments = 4;
    l.max_vertex_input_attributes = 16;
    l.max_vertex_input_bindings = 16;
    l.max_vertex_input_attribute_offset = 2047;
    l.max_vertex_input_binding_stride = 2048;
    l.max_vertex_output_components = 64;
    l.max_fragment_input_components = 64;
    // One picture at a time is drawn into.
    l.max_fragment_output_attachments = 1;
    l.max_fragment_combined_output_resources = 4;
    l.max_compute_shared_memory_size = 16384;
    l.max_compute_work_group_count = [65535; 3];
    l.max_compute_work_group_invocations = 128;
    l.max_compute_work_group_size = [128, 128, 64];
    l.sub_pixel_precision_bits = 8;
    l.sub_texel_precision_bits = 8;
    l.mipmap_precision_bits = 8;
    l.max_draw_indexed_index_value = 1 << 24;
    l.max_draw_indirect_count = 1;
    l.max_sampler_lod_bias = 2.0;
    l.max_sampler_anisotropy = 1.0;
    l.max_viewports = 1;
    l.max_viewport_dimensions = [MOST_SIDE; 2];
    l.viewport_bounds_range = [-2.0 * MOST_SIDE as f32, 2.0 * MOST_SIDE as f32 - 1.0];
    l.min_memory_map_alignment = 64;
    l.min_texel_buffer_offset_alignment = 16;
    l.min_uniform_buffer_offset_alignment = 16;
    l.min_storage_buffer_offset_alignment = 16;
    l.min_texel_offset = -8;
    l.max_texel_offset = 7;
    l.max_framebuffer_width = MOST_SIDE;
    l.max_framebuffer_height = MOST_SIDE;
    l.max_framebuffer_layers = 256;
    l.framebuffer_color_sample_counts = drawn;
    l.framebuffer_depth_sample_counts = drawn;
    l.framebuffer_stencil_sample_counts = drawn;
    l.framebuffer_no_attachments_sample_counts = drawn;
    // Those of `sefar_3d::FOUR`.
    l.standard_sample_locations = (drawn != one).into();
    l.max_color_attachments = 1;
    l.sampled_image_color_sample_counts = one;
    l.sampled_image_integer_sample_counts = one;
    l.sampled_image_depth_sample_counts = one;
    l.sampled_image_stencil_sample_counts = one;
    l.storage_image_sample_counts = one;
    l.max_sample_mask_words = 1;
    l.timestamp_period = 1.0;
    l.discrete_queue_priorities = 2;
    l.point_size_range = [1.0, sefar_3d::MOST_POINT];
    l.line_width_range = [1.0; 2];
    l.point_size_granularity = 1.0 / 128.0;
    l.optimal_buffer_copy_offset_alignment = 4;
    l.optimal_buffer_copy_row_pitch_alignment = 4;
    l.non_coherent_atom_size = 64;
    l
}

/// Several samples only where the graphics card has shown that it draws them.
fn samples() -> u32 {
    match card::four() {
        Some(_) => SAMPLE_COUNT_1_BIT | SAMPLE_COUNT_4_BIT,
        None => SAMPLE_COUNT_1_BIT,
    }
}

fn needs(size: u64) -> MemoryRequirements {
    MemoryRequirements {
        size: size.next_multiple_of(ALIGN),
        alignment: ALIGN,
        memory_type_bits: 1,
    }
}

/// What a picture like this may be, or none.
fn picture(
    format: i32,
    ty: i32,
    tiling: i32,
    usage: u32,
    flags: u32,
) -> Option<ImageFormatProperties> {
    let depth = matches!(kind(format)?, crate::format::Kind::Depth { .. });
    let wants = |bit| usage & bit != 0;
    if ty != IMAGE_TYPE_2D
        || tiling != IMAGE_TILING_OPTIMAL
        || wants(IMAGE_USAGE_STORAGE_BIT)
        || wants(IMAGE_USAGE_COLOR_ATTACHMENT_BIT) && depth
        || wants(IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT) && !depth
    {
        return None;
    }
    let cube = flags & IMAGE_CREATE_CUBE_COMPATIBLE_BIT != 0;
    Some(ImageFormatProperties {
        max_extent: Extent3D {
            width: MOST_SIDE,
            height: MOST_SIDE,
            depth: 1,
        },
        max_mip_levels: sefar_3d::Layout::most_levels(MOST_SIDE, MOST_SIDE),
        max_array_layers: if cube { 6 } else { 1 },
        sample_counts: match cube {
            true => SAMPLE_COUNT_1_BIT,
            false => samples(),
        },
        max_resource_size: HEAP,
    })
}

unsafe fn record(c: CommandBufferHandle, cmd: Cmd) {
    unsafe { &mut *(c as *mut Tagged<Commands>) }
        .own
        .list
        .push(cmd);
}

answers! {
    // The device, before it is made.
    fn sefar_vkGetPhysicalDeviceProperties(_d: PhysicalDeviceHandle, to: *mut PhysicalDeviceProperties) {
        let mut p: PhysicalDeviceProperties = core::mem::zeroed();
        p.api_version = VERSION;
        p.driver_version = 1;
        p.vendor_id = VENDOR;
        p.device_id = DEVICE;
        p.device_type = PHYSICAL_DEVICE_TYPE_CPU;
        write(&mut p.device_name, c"Sefar");
        p.pipeline_cache_uuid = *b"Sefar Vulkan 1  ";
        p.limits = limits();
        *to = p;
    }
    fn sefar_vkGetPhysicalDeviceProperties2(d: PhysicalDeviceHandle, to: *mut PhysicalDeviceProperties2) {
        sefar_vkGetPhysicalDeviceProperties(d, &raw mut (*to).properties);
        chain((*to).p_next, |ty, at| match ty {
            STRUCTURE_TYPE_PHYSICAL_DEVICE_ID_PROPERTIES => {
                let p = &mut *at.cast::<PhysicalDeviceIDProperties>();
                p.device_uuid = *b"Sefar Vulkan 1  ";
                p.driver_uuid = p.device_uuid;
                p.device_luidvalid = 0;
            }
            STRUCTURE_TYPE_PHYSICAL_DEVICE_DRIVER_PROPERTIES => {
                let p = &mut *at.cast::<PhysicalDeviceDriverProperties>();
                p.driver_id = 0;
                write(&mut p.driver_name, c"Sefar");
                write(&mut p.driver_info, c"sefar-vk 0.1");
            }
            STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_PROPERTIES => {
                let p = &mut *at.cast::<PhysicalDeviceSubgroupProperties>();
                p.subgroup_size = 1;
                p.supported_stages = 0;
                p.supported_operations = 0;
                p.quad_operations_in_all_stages = 0;
            }
            STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_3_PROPERTIES => {
                let p = &mut *at.cast::<PhysicalDeviceMaintenance3Properties>();
                p.max_per_set_descriptors = 1024;
                p.max_memory_allocation_size = HEAP;
            }
            STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_PROPERTIES_EXT => {
                let p = &mut *at.cast::<PhysicalDeviceLineRasterizationProperties>();
                p.line_sub_pixel_precision_bits = 8;
            }
            _ => {}
        });
    }
    fn sefar_vkGetPhysicalDeviceFeatures(_d: PhysicalDeviceHandle, to: *mut PhysicalDeviceFeatures) {
        *to = core::mem::zeroed();
        // Nothing here reads or writes outside a buffer.
        (*to).robust_buffer_access = 1;
        (*to).large_points = 1;
    }
    fn sefar_vkGetPhysicalDeviceFeatures2(d: PhysicalDeviceHandle, to: *mut PhysicalDeviceFeatures2) {
        sefar_vkGetPhysicalDeviceFeatures(d, &raw mut (*to).features);
        chain((*to).p_next, |ty, at| {
            if ty == STRUCTURE_TYPE_PHYSICAL_DEVICE_INDEX_TYPE_UINT8_FEATURES_EXT {
                (*at.cast::<PhysicalDeviceIndexTypeUint8Features>()).index_type_uint8 = 1;
            }
            if ty == STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_FEATURES_EXT {
                // The only lines there are: one pixel wide.
                let f = &mut *at.cast::<PhysicalDeviceLineRasterizationFeatures>();
                f.rectangular_lines = 0;
                f.bresenham_lines = 1;
                f.smooth_lines = 0;
                f.stippled_rectangular_lines = 0;
                f.stippled_bresenham_lines = 0;
                f.stippled_smooth_lines = 0;
            }
        });
    }
    fn sefar_vkGetPhysicalDeviceFormatProperties(_d: PhysicalDeviceHandle, format: i32, to: *mut FormatProperties) {
        *to = FormatProperties {
            linear_tiling_features: 0,
            optimal_tiling_features: features(format),
            buffer_features: match Vertex::new(format) {
                Some(_) => FORMAT_FEATURE_VERTEX_BUFFER_BIT,
                None => 0,
            },
        };
    }
    fn sefar_vkGetPhysicalDeviceImageFormatProperties2(
        _d: PhysicalDeviceHandle,
        info: *const PhysicalDeviceImageFormatInfo2,
        to: *mut ImageFormatProperties2,
    ) -> Code {
        let i = &*info;
        match picture(i.format, i.ty, i.tiling, i.usage, i.flags) {
            Some(p) => {
                (*to).image_format_properties = p;
                SUCCESS
            }
            None => ERROR_FORMAT_NOT_SUPPORTED,
        }
    }
    fn sefar_vkGetPhysicalDeviceFormatProperties2(d: PhysicalDeviceHandle, format: i32, to: *mut FormatProperties2) {
        sefar_vkGetPhysicalDeviceFormatProperties(d, format, &raw mut (*to).format_properties);
    }
    fn sefar_vkGetPhysicalDeviceImageFormatProperties(
        _d: PhysicalDeviceHandle,
        format: i32,
        ty: i32,
        tiling: i32,
        usage: u32,
        flags: u32,
        to: *mut ImageFormatProperties,
    ) -> Code {
        match picture(format, ty, tiling, usage, flags) {
            Some(p) => *to = p,
            None => return ERROR_FORMAT_NOT_SUPPORTED,
        }
        SUCCESS
    }
    fn sefar_vkGetPhysicalDeviceMemoryProperties(_d: PhysicalDeviceHandle, to: *mut PhysicalDeviceMemoryProperties) {
        *to = core::mem::zeroed();
        (*to).memory_type_count = 1;
        (*to).memory_types[0].property_flags = MEMORY_PROPERTY_DEVICE_LOCAL_BIT
            | MEMORY_PROPERTY_HOST_VISIBLE_BIT
            | MEMORY_PROPERTY_HOST_COHERENT_BIT
            | MEMORY_PROPERTY_HOST_CACHED_BIT;
        (*to).memory_heap_count = 1;
        (*to).memory_heaps[0] = MemoryHeap {
            size: HEAP,
            flags: MEMORY_HEAP_DEVICE_LOCAL_BIT,
        };
        if card::on() {
            // For pictures: what the graphics card reaches as well.
            (*to).memory_type_count = 2;
            (*to).memory_types[1] = (*to).memory_types[0];
            (*to).memory_types[1].heap_index = 1;
            (*to).memory_heap_count = 2;
            (*to).memory_heaps[1] = MemoryHeap {
                size: card::room(),
                flags: MEMORY_HEAP_DEVICE_LOCAL_BIT,
            };
        }
    }
    fn sefar_vkGetPhysicalDeviceMemoryProperties2(d: PhysicalDeviceHandle, to: *mut PhysicalDeviceMemoryProperties2) {
        sefar_vkGetPhysicalDeviceMemoryProperties(d, &raw mut (*to).memory_properties);
    }
    fn sefar_vkGetPhysicalDeviceQueueFamilyProperties(
        _d: PhysicalDeviceHandle,
        count: *mut u32,
        to: *mut QueueFamilyProperties,
    ) {
        let one = QueueFamilyProperties {
            queue_flags: QUEUE_GRAPHICS_BIT | QUEUE_COMPUTE_BIT | QUEUE_TRANSFER_BIT,
            queue_count: 1,
            timestamp_valid_bits: 0,
            min_image_transfer_granularity: Extent3D {
                width: 1,
                height: 1,
                depth: 1,
            },
        };
        list(count, to, &[one]);
    }
    fn sefar_vkGetPhysicalDeviceQueueFamilyProperties2(
        d: PhysicalDeviceHandle,
        count: *mut u32,
        to: *mut QueueFamilyProperties2,
    ) {
        if to.is_null() || *count == 0 {
            *count = u32::from(to.is_null());
        } else {
            *count = 1;
            sefar_vkGetPhysicalDeviceQueueFamilyProperties(d, count, &raw mut (*to).queue_family_properties);
        }
    }
    fn sefar_vkGetPhysicalDeviceExternalFenceProperties(
        _d: PhysicalDeviceHandle,
        _info: *const PhysicalDeviceExternalFenceInfo,
        to: *mut ExternalFenceProperties,
    ) {
        (*to).export_from_imported_handle_types = 0;
        (*to).compatible_handle_types = 0;
        (*to).external_fence_features = 0;
    }
    fn sefar_vkGetPhysicalDeviceExternalSemaphoreProperties(
        _d: PhysicalDeviceHandle,
        _info: *const PhysicalDeviceExternalSemaphoreInfo,
        to: *mut ExternalSemaphoreProperties,
    ) {
        (*to).export_from_imported_handle_types = 0;
        (*to).compatible_handle_types = 0;
        (*to).external_semaphore_features = 0;
    }
    fn sefar_vkEnumerateDeviceExtensionProperties(
        _d: PhysicalDeviceHandle,
        layer: *const c_char,
        count: *mut u32,
        to: *mut ExtensionProperties,
    ) -> Code {
        let all = EXTENSIONS.map(|name| {
            let mut e: ExtensionProperties = core::mem::zeroed();
            write(&mut e.extension_name, name);
            e.spec_version = 1;
            e
        });
        list(count, to, if layer.is_null() { &all } else { &[] })
    }
    fn sefar_vkEnumerateDeviceLayerProperties(
        _d: PhysicalDeviceHandle,
        count: *mut u32,
        to: *mut LayerProperties,
    ) -> Code {
        list(count, to, &[])
    }
    fn sefar_vkCreateDevice(
        _d: PhysicalDeviceHandle,
        info: *const DeviceCreateInfo,
        _a: Asks,
        to: *mut DeviceHandle,
    ) -> Code {
        for name in slice((*info).pp_enabled_extension_names, (*info).enabled_extension_count) {
            if !EXTENSIONS.contains(&CStr::from_ptr(*name)) {
                return ERROR_EXTENSION_NOT_PRESENT;
            }
        }
        let queue = Tagged { tag: TAG, own: () };
        *to = hold(Tagged { tag: TAG, own: Device { queue } }) as usize;
        SUCCESS
    }
    fn sefar_vkDestroyDevice(d: DeviceHandle, _a: Asks) {
        let_go::<Tagged<Device>>(d as u64);
    }
    fn sefar_vkGetDeviceQueue(d: DeviceHandle, _family: u32, _n: u32, to: *mut QueueHandle) {
        *to = &raw const get::<Tagged<Device>>(d as u64).own.queue as usize;
    }
    fn sefar_vkGetDeviceQueue2(d: DeviceHandle, _info: *const DeviceQueueInfo2, to: *mut QueueHandle) {
        sefar_vkGetDeviceQueue(d, 0, 0, to);
    }

    fn sefar_vkDeviceWaitIdle(_d: DeviceHandle) -> Code {
        SUCCESS
    }

    // Memory, buffers and pictures.
    fn sefar_vkAllocateMemory(
        _d: DeviceHandle,
        info: *const MemoryAllocateInfo,
        _a: Asks,
        to: *mut DeviceMemoryHandle,
    ) -> Code {
        if (*info).allocation_size > HEAP {
            return ERROR_OUT_OF_DEVICE_MEMORY;
        }
        match Memory::new((*info).allocation_size, (*info).memory_type_index == 1) {
            Some(m) => *to = hold(m),
            None => return ERROR_OUT_OF_DEVICE_MEMORY,
        }
        SUCCESS
    }
    fn sefar_vkFreeMemory(_d: DeviceHandle, m: DeviceMemoryHandle, _a: Asks) {
        let_go::<Memory>(m);
    }
    fn sefar_vkMapMemory(
        _d: DeviceHandle,
        m: DeviceMemoryHandle,
        offset: u64,
        _size: u64,
        _flags: u32,
        to: *mut *mut c_void,
    ) -> Code {
        let m = get::<Memory>(m);
        if offset > m.size as u64 {
            return ERROR_MEMORY_MAP_FAILED;
        }
        *to = m.at.add(offset as usize).cast();
        SUCCESS
    }
    fn sefar_vkUnmapMemory(_d: DeviceHandle, _m: DeviceMemoryHandle) {}
    fn sefar_vkFlushMappedMemoryRanges(_d: DeviceHandle, _n: u32, _all: *const MappedMemoryRange) -> Code {
        SUCCESS
    }
    fn sefar_vkInvalidateMappedMemoryRanges(_d: DeviceHandle, _n: u32, _all: *const MappedMemoryRange) -> Code {
        SUCCESS
    }
    fn sefar_vkCreateBuffer(
        _d: DeviceHandle,
        info: *const BufferCreateInfo,
        _a: Asks,
        to: *mut BufferHandle,
    ) -> Code {
        *to = hold(Buffer {
            size: (*info).size,
            at: Bound::NONE,
        });
        SUCCESS
    }
    fn sefar_vkDestroyBuffer(_d: DeviceHandle, b: BufferHandle, _a: Asks) {
        let_go::<Buffer>(b);
    }
    fn sefar_vkGetBufferMemoryRequirements(_d: DeviceHandle, b: BufferHandle, to: *mut MemoryRequirements) {
        *to = needs(get::<Buffer>(b).size);
    }
    fn sefar_vkGetBufferMemoryRequirements2(
        d: DeviceHandle,
        info: *const BufferMemoryRequirementsInfo2,
        to: *mut MemoryRequirements2,
    ) {
        sefar_vkGetBufferMemoryRequirements(d, (*info).buffer, &raw mut (*to).memory_requirements);
        alone((*to).p_next);
    }
    fn sefar_vkBindBufferMemory(_d: DeviceHandle, b: BufferHandle, m: DeviceMemoryHandle, offset: u64) -> Code {
        let b = get_mut::<Buffer>(b);
        match Bound::new(m, offset, b.size) {
            Some(at) => b.at = at,
            None => return ERROR_OUT_OF_DEVICE_MEMORY,
        }
        SUCCESS
    }
    fn sefar_vkBindBufferMemory2(d: DeviceHandle, n: u32, all: *const BindBufferMemoryInfo) -> Code {
        let all = slice(all, n).iter();
        all.map(|b| sefar_vkBindBufferMemory(d, b.buffer, b.memory, b.memory_offset)).min().unwrap_or(SUCCESS)
    }
    fn sefar_vkCreateImage(
        _d: DeviceHandle,
        info: *const ImageCreateInfo,
        _a: Asks,
        to: *mut ImageHandle,
    ) -> Code {
        match Image::new(&*info) {
            Ok(i) => *to = hold(i),
            Err(why) => {
                say(why);
                return ERROR_OUT_OF_DEVICE_MEMORY;
            }
        }
        SUCCESS
    }
    fn sefar_vkDestroyImage(_d: DeviceHandle, i: ImageHandle, _a: Asks) {
        let_go::<Image>(i);
    }
    fn sefar_vkGetImageMemoryRequirements(_d: DeviceHandle, i: ImageHandle, to: *mut MemoryRequirements) {
        *to = needs(get::<Image>(i).bytes());
        if card::on() {
            *to = MemoryRequirements {
                size: (*to).size.next_multiple_of(4096),
                alignment: 4096,
                memory_type_bits: 2,
            };
        }
    }
    fn sefar_vkGetImageMemoryRequirements2(
        d: DeviceHandle,
        info: *const ImageMemoryRequirementsInfo2,
        to: *mut MemoryRequirements2,
    ) {
        sefar_vkGetImageMemoryRequirements(d, (*info).image, &raw mut (*to).memory_requirements);
        alone((*to).p_next);
    }
    fn sefar_vkBindImageMemory(_d: DeviceHandle, i: ImageHandle, m: DeviceMemoryHandle, offset: u64) -> Code {
        let i = get_mut::<Image>(i);
        match Bound::new(m, offset, i.bytes()) {
            Some(at) => i.bind(at),
            None => return ERROR_OUT_OF_DEVICE_MEMORY,
        }
        SUCCESS
    }
    fn sefar_vkBindImageMemory2(d: DeviceHandle, n: u32, all: *const BindImageMemoryInfo) -> Code {
        let all = slice(all, n).iter();
        all.map(|b| sefar_vkBindImageMemory(d, b.image, b.memory, b.memory_offset)).min().unwrap_or(SUCCESS)
    }
    fn sefar_vkGetImageSubresourceLayout(
        _d: DeviceHandle,
        _i: ImageHandle,
        _which: *const ImageSubresource,
        to: *mut SubresourceLayout,
    ) {
        // Only for pictures whose bytes a program may touch: none here.
        *to = core::mem::zeroed();
    }
    fn sefar_vkCreateImageView(
        _d: DeviceHandle,
        info: *const ImageViewCreateInfo,
        _a: Asks,
        to: *mut ImageViewHandle,
    ) -> Code {
        match view(&*info) {
            Ok(v) => *to = hold(v),
            Err(why) => {
                say(why);
                return ERROR_OUT_OF_DEVICE_MEMORY;
            }
        }
        SUCCESS
    }
    fn sefar_vkDestroyImageView(_d: DeviceHandle, v: ImageViewHandle, _a: Asks) {
        let_go::<View>(v);
    }
    fn sefar_vkCreateBufferView(
        _d: DeviceHandle,
        _info: *const BufferViewCreateInfo,
        _a: Asks,
        to: *mut BufferViewHandle,
    ) -> Code {
        *to = hold(());
        SUCCESS
    }
    fn sefar_vkDestroyBufferView(_d: DeviceHandle, _v: BufferViewHandle, _a: Asks) {}
    fn sefar_vkCreateSampler(
        _d: DeviceHandle,
        info: *const SamplerCreateInfo,
        _a: Asks,
        to: *mut SamplerHandle,
    ) -> Code {
        let i = &*info;
        if i.compare_enable != 0 {
            say("a sampler that compares");
        }
        let wrap = |mode| match mode {
            SAMPLER_ADDRESS_MODE_REPEAT => Wrap::Repeat,
            SAMPLER_ADDRESS_MODE_MIRRORED_REPEAT => Wrap::Mirror,
            _ => Wrap::Clamp,
        };
        *to = hold(Sampler {
            mag: i.mag_filter == FILTER_LINEAR,
            min: i.min_filter == FILTER_LINEAR,
            linear_levels: i.mipmap_mode == SAMPLER_MIPMAP_MODE_LINEAR,
            wrap: [wrap(i.address_mode_u), wrap(i.address_mode_v)],
            most_level: i.max_lod,
        });
        SUCCESS
    }
    fn sefar_vkDestroySampler(_d: DeviceHandle, s: SamplerHandle, _a: Asks) {
        let_go::<Sampler>(s);
    }
    fn sefar_vkCreateSamplerYcbcrConversion(
        _d: DeviceHandle,
        _info: *const SamplerYcbcrConversionCreateInfo,
        _a: Asks,
        _to: *mut SamplerYcbcrConversionHandle,
    ) -> Code {
        ERROR_FEATURE_NOT_PRESENT
    }
    fn sefar_vkDestroySamplerYcbcrConversion(_d: DeviceHandle, _c: SamplerYcbcrConversionHandle, _a: Asks) {}

    // What programs are given.
    fn sefar_vkCreateDescriptorSetLayout(
        _d: DeviceHandle,
        info: *const DescriptorSetLayoutCreateInfo,
        _a: Asks,
        to: *mut DescriptorSetLayoutHandle,
    ) -> Code {
        let all = slice((*info).p_bindings, (*info).binding_count).iter();
        let mut bindings: Vec<_> = all.map(|b| (b.binding, b.descriptor_type, b.descriptor_count)).collect();
        bindings.sort_unstable();
        *to = hold(SetLayout { bindings });
        SUCCESS
    }
    fn sefar_vkDestroyDescriptorSetLayout(_d: DeviceHandle, l: DescriptorSetLayoutHandle, _a: Asks) {
        let_go::<SetLayout>(l);
    }
    fn sefar_vkCreatePipelineLayout(
        _d: DeviceHandle,
        _info: *const PipelineLayoutCreateInfo,
        _a: Asks,
        to: *mut PipelineLayoutHandle,
    ) -> Code {
        *to = hold(0u8);
        SUCCESS
    }
    fn sefar_vkDestroyPipelineLayout(_d: DeviceHandle, l: PipelineLayoutHandle, _a: Asks) {
        let_go::<u8>(l);
    }
    fn sefar_vkCreateDescriptorPool(
        _d: DeviceHandle,
        _info: *const DescriptorPoolCreateInfo,
        _a: Asks,
        to: *mut DescriptorPoolHandle,
    ) -> Code {
        *to = hold(Pool {
            sets: Mutex::default(),
        });
        SUCCESS
    }
    fn sefar_vkDestroyDescriptorPool(_d: DeviceHandle, p: DescriptorPoolHandle, _a: Asks) {
        if p == 0 {
            return;
        }
        for s in locked(&get::<Pool>(p).sets).drain(..) {
            let_go::<Set>(s);
        }
        let_go::<Pool>(p);
    }
    fn sefar_vkAllocateDescriptorSets(
        _d: DeviceHandle,
        info: *const DescriptorSetAllocateInfo,
        to: *mut DescriptorSetHandle,
    ) -> Code {
        let i = &*info;
        for (n, l) in slice(i.p_set_layouts, i.descriptor_set_count).iter().enumerate() {
            let set = hold(Set {
                layout: get::<SetLayout>(*l).bindings.clone(),
                given: BTreeMap::new(),
            });
            locked(&get::<Pool>(i.descriptor_pool).sets).push(set);
            *to.add(n) = set;
        }
        SUCCESS
    }
    fn sefar_vkFreeDescriptorSets(
        _d: DeviceHandle,
        p: DescriptorPoolHandle,
        n: u32,
        all: *const DescriptorSetHandle,
    ) -> Code {
        let all = slice(all, n);
        locked(&get::<Pool>(p).sets).retain(|s| !all.contains(s));
        for s in all {
            let_go::<Set>(*s);
        }
        SUCCESS
    }
    fn sefar_vkUpdateDescriptorSets(
        _d: DeviceHandle,
        count: u32,
        all: *const WriteDescriptorSet,
        copies: u32,
        from: *const CopyDescriptorSet,
    ) {
        for w in slice(all, count) {
            let set = get_mut::<Set>(w.dst_set);
            for n in 0..w.descriptor_count as usize {
                let given = match w.descriptor_type {
                    DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER
                    | DESCRIPTOR_TYPE_SAMPLED_IMAGE
                    | DESCRIPTOR_TYPE_SAMPLER
                    | DESCRIPTOR_TYPE_STORAGE_IMAGE
                    | DESCRIPTOR_TYPE_INPUT_ATTACHMENT => {
                        let i = &*w.p_image_info.add(n);
                        Given::Picture {
                            view: i.image_view,
                            sampler: i.sampler,
                        }
                    }
                    DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER | DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER => Given::Nothing,
                    ty => {
                        let b = &*w.p_buffer_info.add(n);
                        Given::Buffer {
                            buffer: b.buffer,
                            offset: b.offset,
                            range: b.range,
                            moves: paint::moves(ty),
                        }
                    }
                };
                let at = (w.dst_binding, w.dst_array_element + n as u32);
                set.given.insert(at, given);
            }
        }
        for c in slice(from, copies) {
            for n in 0..c.descriptor_count {
                let at = (c.src_binding, c.src_array_element + n);
                let one = get::<Set>(c.src_set).given.get(&at).copied();
                let at = (c.dst_binding, c.dst_array_element + n);
                get_mut::<Set>(c.dst_set).given.insert(at, one.unwrap_or(Given::Nothing));
            }
        }
    }

    // Programs and pipelines.
    fn sefar_vkCreateShaderModule(
        _d: DeviceHandle,
        info: *const ShaderModuleCreateInfo,
        _a: Asks,
        to: *mut ShaderModuleHandle,
    ) -> Code {
        let words = slice((*info).p_code, ((*info).code_size / 4) as u32).to_vec();
        *to = hold(Module { words });
        SUCCESS
    }
    fn sefar_vkDestroyShaderModule(_d: DeviceHandle, m: ShaderModuleHandle, _a: Asks) {
        let_go::<Module>(m);
    }
    fn sefar_vkCreatePipelineCache(
        _d: DeviceHandle,
        _info: *const PipelineCacheCreateInfo,
        _a: Asks,
        to: *mut PipelineCacheHandle,
    ) -> Code {
        *to = hold(0u8);
        SUCCESS
    }
    fn sefar_vkDestroyPipelineCache(_d: DeviceHandle, c: PipelineCacheHandle, _a: Asks) {
        let_go::<u8>(c);
    }
    fn sefar_vkGetPipelineCacheData(
        _d: DeviceHandle,
        _c: PipelineCacheHandle,
        size: *mut usize,
        to: *mut c_void,
    ) -> Code {
        // Nothing but the head Vulkan asks for.
        let mut head = [0u8; 32];
        let words = [32, 1, VENDOR, DEVICE];
        for (to, w) in head.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            to.copy_from_slice(&w.to_le_bytes());
        }
        head[16..].copy_from_slice(b"Sefar Vulkan 1  ");
        if to.is_null() {
            *size = head.len();
            return SUCCESS;
        }
        if *size < head.len() {
            *size = 0;
            return INCOMPLETE;
        }
        *size = head.len();
        core::ptr::copy_nonoverlapping(head.as_ptr(), to.cast(), head.len());
        SUCCESS
    }
    fn sefar_vkMergePipelineCaches(
        _d: DeviceHandle,
        _to: PipelineCacheHandle,
        _n: u32,
        _from: *const PipelineCacheHandle,
    ) -> Code {
        SUCCESS
    }
    fn sefar_vkCreateGraphicsPipelines(
        _d: DeviceHandle,
        _cache: PipelineCacheHandle,
        count: u32,
        all: *const GraphicsPipelineCreateInfo,
        _a: Asks,
        to: *mut PipelineHandle,
    ) -> Code {
        for (n, c) in slice(all, count).iter().enumerate() {
            // One that cannot draw says so where it is used, and only once.
            let drawing = paint::drawing(c);
            *to.add(n) = hold(Pipeline { drawing });
        }
        SUCCESS
    }
    fn sefar_vkCreateComputePipelines(
        _d: DeviceHandle,
        _cache: PipelineCacheHandle,
        count: u32,
        _all: *const ComputePipelineCreateInfo,
        _a: Asks,
        to: *mut PipelineHandle,
    ) -> Code {
        for n in 0..count as usize {
            let drawing = Err("a program that only computes");
            *to.add(n) = hold(Pipeline { drawing });
        }
        SUCCESS
    }
    fn sefar_vkDestroyPipeline(_d: DeviceHandle, p: PipelineHandle, _a: Asks) {
        let_go::<Pipeline>(p);
    }
    fn sefar_vkCreateRenderPass(
        _d: DeviceHandle,
        info: *const RenderPassCreateInfo,
        _a: Asks,
        to: *mut RenderPassHandle,
    ) -> Code {
        let i = &*info;
        let attachments = slice(i.p_attachments, i.attachment_count).iter().map(|a| Attachment {
            clear: a.load_op == ATTACHMENT_LOAD_OP_CLEAR,
            clear_stencil: a.stencil_load_op == ATTACHMENT_LOAD_OP_CLEAR,
        });
        let used = |r: Option<&AttachmentReference>| r.map(|r| r.attachment).filter(|n| *n != ATTACHMENT_UNUSED);
        let subpasses = slice(i.p_subpasses, i.subpass_count).iter().map(|s| Subpass {
            color: used(slice(s.p_color_attachments, s.color_attachment_count).first()),
            depth: used(s.p_depth_stencil_attachment.as_ref()),
            resolve: used(s.p_resolve_attachments.as_ref().filter(|_| s.color_attachment_count > 0)),
        });
        *to = hold(Pass {
            attachments: attachments.collect(),
            subpasses: subpasses.collect(),
        });
        SUCCESS
    }
    fn sefar_vkDestroyRenderPass(_d: DeviceHandle, p: RenderPassHandle, _a: Asks) {
        let_go::<Pass>(p);
    }
    fn sefar_vkCreateFramebuffer(
        _d: DeviceHandle,
        info: *const FramebufferCreateInfo,
        _a: Asks,
        to: *mut FramebufferHandle,
    ) -> Code {
        let i = &*info;
        *to = hold(Frame {
            views: slice(i.p_attachments, i.attachment_count).to_vec(),
        });
        SUCCESS
    }
    fn sefar_vkDestroyFramebuffer(_d: DeviceHandle, f: FramebufferHandle, _a: Asks) {
        let_go::<Frame>(f);
    }

    // Waiting.
    fn sefar_vkCreateFence(_d: DeviceHandle, info: *const FenceCreateInfo, _a: Asks, to: *mut FenceHandle) -> Code {
        let on = (*info).flags & FENCE_CREATE_SIGNALED_BIT != 0;
        *to = hold(Flag(on.into()));
        SUCCESS
    }
    fn sefar_vkDestroyFence(_d: DeviceHandle, f: FenceHandle, _a: Asks) {
        let_go::<Flag>(f);
    }
    fn sefar_vkGetFenceStatus(_d: DeviceHandle, f: FenceHandle) -> Code {
        if get::<Flag>(f).0.load(Ordering::Acquire) { SUCCESS } else { NOT_READY }
    }
    fn sefar_vkResetFences(_d: DeviceHandle, n: u32, all: *const FenceHandle) -> Code {
        for f in slice(all, n) {
            get::<Flag>(*f).0.store(false, Ordering::Release);
        }
        SUCCESS
    }
    fn sefar_vkWaitForFences(d: DeviceHandle, n: u32, all: *const FenceHandle, every: u32, _time: u64) -> Code {
        // What was given to the queue is done. One that is not on was not.
        let mut on = slice(all, n).iter().map(|f| sefar_vkGetFenceStatus(d, *f) == SUCCESS);
        let good = if every != 0 { on.all(|o| o) } else { on.any(|o| o) };
        if good { SUCCESS } else { TIMEOUT }
    }
    fn sefar_vkCreateSemaphore(
        _d: DeviceHandle,
        _info: *const SemaphoreCreateInfo,
        _a: Asks,
        to: *mut SemaphoreHandle,
    ) -> Code {
        *to = hold(Flag(false.into()));
        SUCCESS
    }
    fn sefar_vkDestroySemaphore(_d: DeviceHandle, s: SemaphoreHandle, _a: Asks) {
        let_go::<Flag>(s);
    }
    fn sefar_vkCreateEvent(_d: DeviceHandle, _info: *const EventCreateInfo, _a: Asks, to: *mut EventHandle) -> Code {
        *to = hold(Flag(false.into()));
        SUCCESS
    }
    fn sefar_vkDestroyEvent(_d: DeviceHandle, e: EventHandle, _a: Asks) {
        let_go::<Flag>(e);
    }
    fn sefar_vkGetEventStatus(_d: DeviceHandle, e: EventHandle) -> Code {
        if get::<Flag>(e).0.load(Ordering::Acquire) { EVENT_SET } else { EVENT_RESET }
    }
    fn sefar_vkSetEvent(_d: DeviceHandle, e: EventHandle) -> Code {
        get::<Flag>(e).0.store(true, Ordering::Release);
        SUCCESS
    }
    fn sefar_vkResetEvent(_d: DeviceHandle, e: EventHandle) -> Code {
        get::<Flag>(e).0.store(false, Ordering::Release);
        SUCCESS
    }
    fn sefar_vkCreateQueryPool(
        _d: DeviceHandle,
        info: *const QueryPoolCreateInfo,
        _a: Asks,
        to: *mut QueryPoolHandle,
    ) -> Code {
        *to = hold(Queries {
            all: (0..(*info).query_count).map(|_| Default::default()).collect(),
        });
        SUCCESS
    }
    fn sefar_vkDestroyQueryPool(_d: DeviceHandle, q: QueryPoolHandle, _a: Asks) {
        let_go::<Queries>(q);
    }
    fn sefar_vkGetQueryPoolResults(
        _d: DeviceHandle,
        q: QueryPoolHandle,
        first: u32,
        count: u32,
        size: usize,
        to: *mut c_void,
        stride: u64,
        flags: u32,
    ) -> Code {
        let each = if flags & QUERY_RESULT_64_BIT != 0 { 8 } else { 4 };
        let more = flags & QUERY_RESULT_WITH_AVAILABILITY_BIT != 0;
        let to = core::slice::from_raw_parts_mut(to.cast::<u8>(), size);
        let mut code = SUCCESS;
        let all = get::<Queries>(q).all.iter().skip(first as usize);
        for (n, a) in all.take(count as usize).enumerate() {
            let ready = a.1.load(Ordering::Acquire);
            let at = n * stride as usize;
            let mut put = |at: usize, v: u64| {
                if let Some(to) = to.get_mut(at..at + each) {
                    to.copy_from_slice(&v.to_le_bytes()[..each]);
                }
            };
            if ready {
                put(at, a.0.load(Ordering::Acquire));
            } else {
                code = NOT_READY;
            }
            if more {
                put(at + each, ready.into());
            }
        }
        code
    }

    // Recording.
    fn sefar_vkCreateCommandPool(
        _d: DeviceHandle,
        _info: *const CommandPoolCreateInfo,
        _a: Asks,
        to: *mut CommandPoolHandle,
    ) -> Code {
        *to = hold(CommandPool {
            buffers: Mutex::default(),
        });
        SUCCESS
    }
    fn sefar_vkDestroyCommandPool(_d: DeviceHandle, p: CommandPoolHandle, _a: Asks) {
        if p == 0 {
            return;
        }
        for c in locked(&get::<CommandPool>(p).buffers).drain(..) {
            let_go::<Tagged<Commands>>(c as u64);
        }
        let_go::<CommandPool>(p);
    }
    fn sefar_vkResetCommandPool(_d: DeviceHandle, p: CommandPoolHandle, _flags: u32) -> Code {
        for c in locked(&get::<CommandPool>(p).buffers).iter() {
            sefar_vkResetCommandBuffer(*c, 0);
        }
        SUCCESS
    }
    fn sefar_vkAllocateCommandBuffers(
        _d: DeviceHandle,
        info: *const CommandBufferAllocateInfo,
        to: *mut CommandBufferHandle,
    ) -> Code {
        let pool = (*info).command_pool;
        for n in 0..(*info).command_buffer_count as usize {
            let own = Commands { list: Vec::new() };
            let c = hold(Tagged { tag: TAG, own }) as usize;
            locked(&get::<CommandPool>(pool).buffers).push(c);
            *to.add(n) = c;
        }
        SUCCESS
    }
    fn sefar_vkFreeCommandBuffers(
        _d: DeviceHandle,
        pool: CommandPoolHandle,
        n: u32,
        all: *const CommandBufferHandle,
    ) {
        let all = slice(all, n);
        locked(&get::<CommandPool>(pool).buffers).retain(|c| !all.contains(c));
        for c in all {
            let_go::<Tagged<Commands>>(*c as u64);
        }
    }
    fn sefar_vkBeginCommandBuffer(c: CommandBufferHandle, _info: *const CommandBufferBeginInfo) -> Code {
        sefar_vkResetCommandBuffer(c, 0)
    }
    fn sefar_vkEndCommandBuffer(_c: CommandBufferHandle) -> Code {
        SUCCESS
    }
    fn sefar_vkResetCommandBuffer(c: CommandBufferHandle, _flags: u32) -> Code {
        get_mut::<Tagged<Commands>>(c as u64).own.list.clear();
        SUCCESS
    }
    fn sefar_vkCmdBeginRenderPass(c: CommandBufferHandle, info: *const RenderPassBeginInfo, _how: i32) {
        let i = &*info;
        record(c, Cmd::BeginPass {
            pass: i.render_pass,
            frame: i.framebuffer,
            area: i.render_area,
            clear: slice(i.p_clear_values, i.clear_value_count).to_vec(),
        });
    }
    fn sefar_vkCmdNextSubpass(c: CommandBufferHandle, _how: i32) {
        record(c, Cmd::NextSubpass);
    }
    fn sefar_vkCmdEndRenderPass(c: CommandBufferHandle) {
        record(c, Cmd::EndPass);
    }
    fn sefar_vkCmdBindPipeline(c: CommandBufferHandle, point: i32, p: PipelineHandle) {
        // Those that compute do nothing here, and say so where they would.
        if point == 0 {
            record(c, Cmd::Pipeline(p));
        }
    }
    fn sefar_vkCmdBindVertexBuffers(
        c: CommandBufferHandle,
        first: u32,
        n: u32,
        all: *const BufferHandle,
        offsets: *const u64,
    ) {
        let all = slice(all, n).iter().copied().zip(slice(offsets, n).iter().copied());
        record(c, Cmd::Vertices {
            first,
            all: all.collect(),
        });
    }
    fn sefar_vkCmdBindIndexBuffer(c: CommandBufferHandle, buffer: BufferHandle, offset: u64, kind: i32) {
        record(c, Cmd::Indices { buffer, offset, kind });
    }
    fn sefar_vkCmdBindDescriptorSets(
        c: CommandBufferHandle,
        point: i32,
        _layout: PipelineLayoutHandle,
        first: u32,
        n: u32,
        sets: *const DescriptorSetHandle,
        more: u32,
        offsets: *const u32,
    ) {
        if point == 0 {
            record(c, Cmd::Sets {
                first,
                sets: slice(sets, n).to_vec(),
                offsets: slice(offsets, more).to_vec(),
            });
        }
    }
    fn sefar_vkCmdPushConstants(
        c: CommandBufferHandle,
        _layout: PipelineLayoutHandle,
        _stages: u32,
        offset: u32,
        size: u32,
        from: *const c_void,
    ) {
        let bytes = slice(from.cast::<u8>(), size).to_vec();
        record(c, Cmd::Push { offset, bytes });
    }
    fn sefar_vkCmdSetViewport(c: CommandBufferHandle, first: u32, n: u32, all: *const Viewport) {
        if let (0, Some(v)) = (first, slice(all, n).first()) {
            record(c, Cmd::Viewport(*v));
        }
    }
    fn sefar_vkCmdSetScissor(c: CommandBufferHandle, first: u32, n: u32, all: *const Rect2D) {
        if let (0, Some(s)) = (first, slice(all, n).first()) {
            record(c, Cmd::Scissor(*s));
        }
    }
    // There is one width.
    fn sefar_vkCmdSetLineWidth(_c: CommandBufferHandle, _width: f32) {}
    // Nor may it be asked for a limit: `depthBiasClamp` is not a feature here.
    fn sefar_vkCmdSetDepthBias(c: CommandBufferHandle, constant: f32, _clamp: f32, slope: f32) {
        record(c, Cmd::Offset { constant, slope });
    }
    fn sefar_vkCmdSetBlendConstants(c: CommandBufferHandle, color: *const [f32; 4]) {
        record(c, Cmd::Mix(*color));
    }
    fn sefar_vkCmdSetStencilCompareMask(c: CommandBufferHandle, faces: u32, mask: u32) {
        record(c, Cmd::Marks { faces, what: Mark::Read, value: mask as u8 });
    }
    fn sefar_vkCmdSetStencilWriteMask(c: CommandBufferHandle, faces: u32, mask: u32) {
        record(c, Cmd::Marks { faces, what: Mark::Write, value: mask as u8 });
    }
    fn sefar_vkCmdSetStencilReference(c: CommandBufferHandle, faces: u32, value: u32) {
        record(c, Cmd::Marks { faces, what: Mark::Value, value: value as u8 });
    }
    fn sefar_vkCmdDraw(c: CommandBufferHandle, count: u32, instances: u32, first: u32, first_instance: u32) {
        record(c, Cmd::Draw { count, instances, first, first_instance });
    }
    fn sefar_vkCmdDrawIndexed(
        c: CommandBufferHandle,
        count: u32,
        instances: u32,
        first: u32,
        add: i32,
        first_instance: u32,
    ) {
        record(c, Cmd::DrawIndexed { count, instances, first, add, first_instance });
    }
    fn sefar_vkCmdDrawIndirect(c: CommandBufferHandle, _b: BufferHandle, _at: u64, _n: u32, _stride: u32) {
        record(c, Cmd::Missing("draws whose numbers are in a buffer"));
    }
    fn sefar_vkCmdDrawIndexedIndirect(c: CommandBufferHandle, _b: BufferHandle, _at: u64, _n: u32, _stride: u32) {
        record(c, Cmd::Missing("draws whose numbers are in a buffer"));
    }
    fn sefar_vkCmdDispatch(c: CommandBufferHandle, _x: u32, _y: u32, _z: u32) {
        record(c, Cmd::Missing("a program that only computes"));
    }
    fn sefar_vkCmdDispatchIndirect(c: CommandBufferHandle, _b: BufferHandle, _at: u64) {
        record(c, Cmd::Missing("a program that only computes"));
    }
    fn sefar_vkCmdExecuteCommands(c: CommandBufferHandle, _n: u32, _all: *const CommandBufferHandle) {
        record(c, Cmd::Missing("commands in commands"));
    }
    fn sefar_vkCmdClearAttachments(
        c: CommandBufferHandle,
        n: u32,
        what: *const ClearAttachment,
        m: u32,
        areas: *const ClearRect,
    ) {
        record(c, Cmd::ClearAttachments {
            what: slice(what, n).to_vec(),
            areas: slice(areas, m).to_vec(),
        });
    }
    fn sefar_vkCmdClearColorImage(
        c: CommandBufferHandle,
        image: ImageHandle,
        _layout: i32,
        color: *const ClearColorValue,
        n: u32,
        ranges: *const ImageSubresourceRange,
    ) {
        record(c, Cmd::ClearColor {
            image,
            color: (*color).float32,
            ranges: slice(ranges, n).to_vec(),
        });
    }
    fn sefar_vkCmdClearDepthStencilImage(
        c: CommandBufferHandle,
        image: ImageHandle,
        _layout: i32,
        value: *const ClearDepthStencilValue,
        n: u32,
        ranges: *const ImageSubresourceRange,
    ) {
        record(c, Cmd::ClearDepth {
            image,
            value: *value,
            ranges: slice(ranges, n).to_vec(),
        });
    }
    fn sefar_vkCmdCopyBuffer(c: CommandBufferHandle, from: BufferHandle, to: BufferHandle, n: u32, all: *const BufferCopy) {
        let parts = slice(all, n).to_vec();
        record(c, Cmd::CopyBuffer { from, to, parts });
    }
    fn sefar_vkCmdFillBuffer(c: CommandBufferHandle, to: BufferHandle, offset: u64, size: u64, value: u32) {
        record(c, Cmd::FillBuffer { to, offset, size, value });
    }
    fn sefar_vkCmdCopyBufferToImage(
        c: CommandBufferHandle,
        from: BufferHandle,
        to: ImageHandle,
        _layout: i32,
        n: u32,
        all: *const BufferImageCopy,
    ) {
        let parts = slice(all, n).to_vec();
        record(c, Cmd::Upload { from, to, parts });
    }
    fn sefar_vkCmdCopyImageToBuffer(
        c: CommandBufferHandle,
        from: ImageHandle,
        _layout: i32,
        to: BufferHandle,
        n: u32,
        all: *const BufferImageCopy,
    ) {
        let parts = slice(all, n).to_vec();
        record(c, Cmd::Download { from, to, parts });
    }
    fn sefar_vkCmdCopyImage(
        c: CommandBufferHandle,
        from: ImageHandle,
        _layout: i32,
        to: ImageHandle,
        _into: i32,
        n: u32,
        all: *const ImageCopy,
    ) {
        let parts = slice(all, n).to_vec();
        record(c, Cmd::CopyImage { from, to, parts });
    }
    fn sefar_vkCmdBlitImage(
        c: CommandBufferHandle,
        from: ImageHandle,
        _layout: i32,
        to: ImageHandle,
        _into: i32,
        n: u32,
        all: *const ImageBlit,
        filter: i32,
    ) {
        let parts = slice(all, n).to_vec();
        let linear = filter == FILTER_LINEAR;
        record(c, Cmd::Blit { from, to, parts, linear });
    }
    fn sefar_vkCmdResolveImage(
        c: CommandBufferHandle,
        from: ImageHandle,
        _layout: i32,
        to: ImageHandle,
        _into: i32,
        n: u32,
        all: *const ImageResolve,
    ) {
        let parts = slice(all, n).to_vec();
        record(c, Cmd::Resolve { from, to, parts });
    }
    fn sefar_vkCmdPipelineBarrier(
        _c: CommandBufferHandle,
        _from: u32,
        _to: u32,
        _flags: u32,
        _n: u32,
        _memory: *const MemoryBarrier,
        _m: u32,
        _buffers: *const BufferMemoryBarrier,
        _k: u32,
        _images: *const ImageMemoryBarrier,
    ) {
        // One command is done before the next begins.
    }
    fn sefar_vkCmdSetEvent(c: CommandBufferHandle, e: EventHandle, _stages: u32) {
        record(c, Cmd::Event(e, true));
    }
    fn sefar_vkCmdResetEvent(c: CommandBufferHandle, e: EventHandle, _stages: u32) {
        record(c, Cmd::Event(e, false));
    }
    fn sefar_vkCmdWaitEvents(
        _c: CommandBufferHandle,
        _n: u32,
        _events: *const EventHandle,
        _from: u32,
        _to: u32,
        _m: u32,
        _memory: *const MemoryBarrier,
        _k: u32,
        _buffers: *const BufferMemoryBarrier,
        _l: u32,
        _images: *const ImageMemoryBarrier,
    ) {
    }
    fn sefar_vkCmdBeginQuery(c: CommandBufferHandle, q: QueryPoolHandle, n: u32, _flags: u32) {
        record(c, Cmd::BeginQuery(q, n));
    }
    fn sefar_vkCmdEndQuery(c: CommandBufferHandle, q: QueryPoolHandle, n: u32) {
        record(c, Cmd::EndQuery(q, n));
    }
    fn sefar_vkCmdResetQueryPool(c: CommandBufferHandle, q: QueryPoolHandle, first: u32, n: u32) {
        record(c, Cmd::ResetQueries(q, first, n));
    }
    fn sefar_vkCmdWriteTimestamp(c: CommandBufferHandle, _stage: i32, q: QueryPoolHandle, n: u32) {
        record(c, Cmd::Timestamp(q, n));
    }

    // Carrying out.
    fn sefar_vkQueueSubmit(_q: QueueHandle, n: u32, all: *const SubmitInfo, fence: FenceHandle) -> Code {
        for s in slice(all, n) {
            for c in slice(s.p_command_buffers, s.command_buffer_count) {
                let mut run = Run::default();
                for cmd in &get::<Tagged<Commands>>(*c as u64).own.list {
                    run.go(cmd);
                }
                card::settle();
            }
        }
        if fence != 0 {
            get::<Flag>(fence).0.store(true, Ordering::Release);
        }
        SUCCESS
    }
    fn sefar_vkQueueWaitIdle(_q: QueueHandle) -> Code {
        SUCCESS
    }
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
/// No picture or buffer wants a memory of its own.
unsafe fn alone(at: *mut c_void) {
    unsafe {
        chain(at, |ty, at| {
            if ty == STRUCTURE_TYPE_MEMORY_DEDICATED_REQUIREMENTS {
                let r = &mut *at.cast::<MemoryDedicatedRequirements>();
                r.prefers_dedicated_allocation = 0;
                r.requires_dedicated_allocation = 0;
            }
        });
    }
}
