// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MPL-2.0

//! One Vulkan for two devices. Every function that is called on a device,
//! a queue or a list of commands looks at the first word of what it is
//! called on: [`TAG`] is ours, all else is SwiftShader's.
//! scripts/build-sefar-webgl.py gives SwiftShader's own functions the names
//! `sw_vk...` for this; it finds them in the two lists below.
use crate::{api::physical, object::TAG, vk::*};
use core::{
    arch::global_asm,
    ffi::{CStr, c_char, c_void},
};

type Function = unsafe extern "C" fn();

macro_rules! stubs {
    ($table:ident: $($name:ident)*) => {
        $(global_asm!(
            concat!(".globl ", stringify!($name)),
            concat!(".type ", stringify!($name), ",@function"),
            concat!(stringify!($name), ":"),
            "movabs r11, {tag}",
            "cmp [rdi], r11",
            concat!("jne sw_", stringify!($name)),
            concat!("jmp ", stubs!(@to $table $name)),
            tag = const TAG,
        );)*
        unsafe extern "C" { $(fn $name();)* }
        static $table: &[(&str, Function)] = &[$((stringify!($name), $name)),*];
    };
    (@to OURS $name:ident) => { concat!("sefar_", stringify!($name)) };
    (@to NONE $name:ident) => { "sefar_not_here" };
}

stubs! { OURS:
    vkAllocateCommandBuffers
    vkAllocateDescriptorSets
    vkAllocateMemory
    vkBeginCommandBuffer
    vkBindBufferMemory
    vkBindBufferMemory2
    vkBindImageMemory
    vkBindImageMemory2
    vkCmdBeginQuery
    vkCmdBeginRenderPass
    vkCmdBindDescriptorSets
    vkCmdBindIndexBuffer
    vkCmdBindPipeline
    vkCmdBindVertexBuffers
    vkCmdBlitImage
    vkCmdClearAttachments
    vkCmdClearColorImage
    vkCmdClearDepthStencilImage
    vkCmdCopyBuffer
    vkCmdCopyBufferToImage
    vkCmdCopyImage
    vkCmdCopyImageToBuffer
    vkCmdDispatch
    vkCmdDispatchIndirect
    vkCmdDraw
    vkCmdDrawIndexed
    vkCmdDrawIndexedIndirect
    vkCmdDrawIndirect
    vkCmdEndQuery
    vkCmdEndRenderPass
    vkCmdExecuteCommands
    vkCmdFillBuffer
    vkCmdNextSubpass
    vkCmdPipelineBarrier
    vkCmdPushConstants
    vkCmdResetEvent
    vkCmdResetQueryPool
    vkCmdResolveImage
    vkCmdSetBlendConstants
    vkCmdSetDepthBias
    vkCmdSetEvent
    vkCmdSetLineWidth
    vkCmdSetScissor
    vkCmdSetStencilCompareMask
    vkCmdSetStencilReference
    vkCmdSetStencilWriteMask
    vkCmdSetViewport
    vkCmdWaitEvents
    vkCmdWriteTimestamp
    vkCreateBuffer
    vkCreateBufferView
    vkCreateCommandPool
    vkCreateComputePipelines
    vkCreateDescriptorPool
    vkCreateDescriptorSetLayout
    vkCreateDevice
    vkCreateEvent
    vkCreateFence
    vkCreateFramebuffer
    vkCreateGraphicsPipelines
    vkCreateImage
    vkCreateImageView
    vkCreatePipelineCache
    vkCreatePipelineLayout
    vkCreateQueryPool
    vkCreateRenderPass
    vkCreateSampler
    vkCreateSamplerYcbcrConversion
    vkCreateSemaphore
    vkCreateShaderModule
    vkDestroyBuffer
    vkDestroyBufferView
    vkDestroyCommandPool
    vkDestroyDescriptorPool
    vkDestroyDescriptorSetLayout
    vkDestroyDevice
    vkDestroyEvent
    vkDestroyFence
    vkDestroyFramebuffer
    vkDestroyImage
    vkDestroyImageView
    vkDestroyPipeline
    vkDestroyPipelineCache
    vkDestroyPipelineLayout
    vkDestroyQueryPool
    vkDestroyRenderPass
    vkDestroySampler
    vkDestroySamplerYcbcrConversion
    vkDestroySemaphore
    vkDestroyShaderModule
    vkDeviceWaitIdle
    vkEndCommandBuffer
    vkEnumerateDeviceExtensionProperties
    vkEnumerateDeviceLayerProperties
    vkFlushMappedMemoryRanges
    vkFreeCommandBuffers
    vkFreeDescriptorSets
    vkFreeMemory
    vkGetBufferMemoryRequirements
    vkGetBufferMemoryRequirements2
    vkGetDeviceQueue
    vkGetDeviceQueue2
    vkGetEventStatus
    vkGetFenceStatus
    vkGetImageMemoryRequirements
    vkGetImageMemoryRequirements2
    vkGetImageSubresourceLayout
    vkGetPhysicalDeviceExternalFenceProperties
    vkGetPhysicalDeviceExternalSemaphoreProperties
    vkGetPhysicalDeviceFeatures
    vkGetPhysicalDeviceFeatures2
    vkGetPhysicalDeviceFormatProperties
    vkGetPhysicalDeviceFormatProperties2
    vkGetPhysicalDeviceImageFormatProperties
    vkGetPhysicalDeviceImageFormatProperties2
    vkGetPhysicalDeviceMemoryProperties
    vkGetPhysicalDeviceMemoryProperties2
    vkGetPhysicalDeviceProperties
    vkGetPhysicalDeviceProperties2
    vkGetPhysicalDeviceQueueFamilyProperties
    vkGetPhysicalDeviceQueueFamilyProperties2
    vkGetPipelineCacheData
    vkGetQueryPoolResults
    vkInvalidateMappedMemoryRanges
    vkMapMemory
    vkMergePipelineCaches
    vkQueueSubmit
    vkQueueWaitIdle
    vkResetCommandBuffer
    vkResetCommandPool
    vkResetEvent
    vkResetFences
    vkSetEvent
    vkUnmapMemory
    vkUpdateDescriptorSets
    vkWaitForFences
}
// All else that SwiftShader has for a device. ANGLE does not ask ours for
// these; if it ever does, it is told so, and SwiftShader never gets what is
// not its own.
stubs! { NONE:
    vkAcquireNextImage2KHR
    vkAcquireNextImageKHR
    vkBindBufferMemory2KHR
    vkBindImageMemory2KHR
    vkCmdBeginDebugUtilsLabelEXT
    vkCmdBeginRenderPass2
    vkCmdBeginRenderPass2KHR
    vkCmdBeginRendering
    vkCmdBeginRenderingKHR
    vkCmdBindVertexBuffers2
    vkCmdBindVertexBuffers2EXT
    vkCmdBlitImage2
    vkCmdBlitImage2KHR
    vkCmdCopyBuffer2
    vkCmdCopyBuffer2KHR
    vkCmdCopyBufferToImage2
    vkCmdCopyBufferToImage2KHR
    vkCmdCopyImage2
    vkCmdCopyImage2KHR
    vkCmdCopyImageToBuffer2
    vkCmdCopyImageToBuffer2KHR
    vkCmdCopyQueryPoolResults
    vkCmdDispatchBase
    vkCmdDispatchBaseKHR
    vkCmdDrawIndexedIndirectCount
    vkCmdDrawIndexedIndirectCountKHR
    vkCmdDrawIndirectCount
    vkCmdDrawIndirectCountKHR
    vkCmdEndDebugUtilsLabelEXT
    vkCmdEndRenderPass2
    vkCmdEndRenderPass2KHR
    vkCmdEndRendering
    vkCmdEndRenderingKHR
    vkCmdInsertDebugUtilsLabelEXT
    vkCmdNextSubpass2
    vkCmdNextSubpass2KHR
    vkCmdPipelineBarrier2
    vkCmdPipelineBarrier2KHR
    vkCmdResetEvent2
    vkCmdResetEvent2KHR
    vkCmdResolveImage2
    vkCmdResolveImage2KHR
    vkCmdSetAlphaToCoverageEnableEXT
    vkCmdSetAlphaToOneEnableEXT
    vkCmdSetColorBlendAdvancedEXT
    vkCmdSetColorBlendEnableEXT
    vkCmdSetColorBlendEquationEXT
    vkCmdSetColorWriteMaskEXT
    vkCmdSetCullMode
    vkCmdSetCullModeEXT
    vkCmdSetDepthBiasEnable
    vkCmdSetDepthBiasEnableEXT
    vkCmdSetDepthBounds
    vkCmdSetDepthBoundsTestEnable
    vkCmdSetDepthBoundsTestEnableEXT
    vkCmdSetDepthClampEnableEXT
    vkCmdSetDepthClipEnableEXT
    vkCmdSetDepthClipNegativeOneToOneEXT
    vkCmdSetDepthCompareOp
    vkCmdSetDepthCompareOpEXT
    vkCmdSetDepthTestEnable
    vkCmdSetDepthTestEnableEXT
    vkCmdSetDepthWriteEnable
    vkCmdSetDepthWriteEnableEXT
    vkCmdSetDeviceMask
    vkCmdSetDeviceMaskKHR
    vkCmdSetEvent2
    vkCmdSetEvent2KHR
    vkCmdSetFrontFace
    vkCmdSetFrontFaceEXT
    vkCmdSetLineRasterizationModeEXT
    vkCmdSetLineStippleEXT
    vkCmdSetLineStippleEnableEXT
    vkCmdSetLogicOpEXT
    vkCmdSetLogicOpEnableEXT
    vkCmdSetPatchControlPointsEXT
    vkCmdSetPolygonModeEXT
    vkCmdSetPrimitiveRestartEnable
    vkCmdSetPrimitiveRestartEnableEXT
    vkCmdSetPrimitiveTopology
    vkCmdSetPrimitiveTopologyEXT
    vkCmdSetProvokingVertexModeEXT
    vkCmdSetRasterizationSamplesEXT
    vkCmdSetRasterizerDiscardEnable
    vkCmdSetRasterizerDiscardEnableEXT
    vkCmdSetRenderingAttachmentLocationsKHR
    vkCmdSetRenderingInputAttachmentIndicesKHR
    vkCmdSetSampleMaskEXT
    vkCmdSetScissorWithCount
    vkCmdSetScissorWithCountEXT
    vkCmdSetStencilOp
    vkCmdSetStencilOpEXT
    vkCmdSetStencilTestEnable
    vkCmdSetStencilTestEnableEXT
    vkCmdSetTessellationDomainOriginEXT
    vkCmdSetVertexInputEXT
    vkCmdSetViewportWithCount
    vkCmdSetViewportWithCountEXT
    vkCmdUpdateBuffer
    vkCmdWaitEvents2
    vkCmdWaitEvents2KHR
    vkCmdWriteTimestamp2
    vkCmdWriteTimestamp2KHR
    vkCopyImageToImageEXT
    vkCopyImageToMemoryEXT
    vkCopyMemoryToImageEXT
    vkCreateDescriptorUpdateTemplate
    vkCreateDescriptorUpdateTemplateKHR
    vkCreatePrivateDataSlot
    vkCreatePrivateDataSlotEXT
    vkCreateRenderPass2
    vkCreateRenderPass2KHR
    vkCreateSamplerYcbcrConversionKHR
    vkCreateSwapchainKHR
    vkDestroyDescriptorUpdateTemplate
    vkDestroyDescriptorUpdateTemplateKHR
    vkDestroyPrivateDataSlot
    vkDestroyPrivateDataSlotEXT
    vkDestroySamplerYcbcrConversionKHR
    vkDestroySwapchainKHR
    vkGetBufferDeviceAddress
    vkGetBufferDeviceAddressKHR
    vkGetBufferMemoryRequirements2KHR
    vkGetBufferOpaqueCaptureAddress
    vkGetBufferOpaqueCaptureAddressKHR
    vkGetDescriptorSetLayoutSupport
    vkGetDescriptorSetLayoutSupportKHR
    vkGetDeviceBufferMemoryRequirements
    vkGetDeviceBufferMemoryRequirementsKHR
    vkGetDeviceGroupPeerMemoryFeatures
    vkGetDeviceGroupPeerMemoryFeaturesKHR
    vkGetDeviceGroupPresentCapabilitiesKHR
    vkGetDeviceGroupSurfacePresentModesKHR
    vkGetDeviceImageMemoryRequirements
    vkGetDeviceImageMemoryRequirementsKHR
    vkGetDeviceImageSparseMemoryRequirements
    vkGetDeviceImageSparseMemoryRequirementsKHR
    vkGetDeviceMemoryCommitment
    vkGetDeviceMemoryOpaqueCaptureAddress
    vkGetDeviceMemoryOpaqueCaptureAddressKHR
    vkGetImageMemoryRequirements2KHR
    vkGetImageSparseMemoryRequirements
    vkGetImageSparseMemoryRequirements2
    vkGetImageSparseMemoryRequirements2KHR
    vkGetImageSubresourceLayout2EXT
    vkGetMemoryHostPointerPropertiesEXT
    vkGetPhysicalDeviceExternalBufferProperties
    vkGetPhysicalDeviceExternalBufferPropertiesKHR
    vkGetPhysicalDeviceExternalFencePropertiesKHR
    vkGetPhysicalDeviceExternalSemaphorePropertiesKHR
    vkGetPhysicalDeviceFeatures2KHR
    vkGetPhysicalDeviceFormatProperties2KHR
    vkGetPhysicalDeviceImageFormatProperties2KHR
    vkGetPhysicalDeviceMemoryProperties2KHR
    vkGetPhysicalDevicePresentRectanglesKHR
    vkGetPhysicalDeviceProperties2KHR
    vkGetPhysicalDeviceQueueFamilyProperties2KHR
    vkGetPhysicalDeviceSparseImageFormatProperties
    vkGetPhysicalDeviceSparseImageFormatProperties2
    vkGetPhysicalDeviceSparseImageFormatProperties2KHR
    vkGetPhysicalDeviceSurfaceCapabilities2KHR
    vkGetPhysicalDeviceSurfaceCapabilitiesKHR
    vkGetPhysicalDeviceSurfaceFormats2KHR
    vkGetPhysicalDeviceSurfaceFormatsKHR
    vkGetPhysicalDeviceSurfacePresentModesKHR
    vkGetPhysicalDeviceSurfaceSupportKHR
    vkGetPhysicalDeviceToolProperties
    vkGetPhysicalDeviceToolPropertiesEXT
    vkGetPrivateData
    vkGetPrivateDataEXT
    vkGetRenderAreaGranularity
    vkGetSemaphoreCounterValue
    vkGetSemaphoreCounterValueKHR
    vkGetSwapchainImagesKHR
    vkQueueBeginDebugUtilsLabelEXT
    vkQueueBindSparse
    vkQueueEndDebugUtilsLabelEXT
    vkQueueInsertDebugUtilsLabelEXT
    vkQueuePresentKHR
    vkQueueSubmit2
    vkQueueSubmit2KHR
    vkReleaseSwapchainImagesEXT
    vkReleaseSwapchainImagesKHR
    vkResetDescriptorPool
    vkResetQueryPool
    vkResetQueryPoolEXT
    vkSetDebugUtilsObjectNameEXT
    vkSetDebugUtilsObjectTagEXT
    vkSetPrivateData
    vkSetPrivateDataEXT
    vkSignalSemaphore
    vkSignalSemaphoreKHR
    vkTransitionImageLayoutEXT
    vkTrimCommandPool
    vkTrimCommandPoolKHR
    vkUpdateDescriptorSetWithTemplate
    vkUpdateDescriptorSetWithTemplateKHR
    vkWaitSemaphores
    vkWaitSemaphoresKHR
}

#[unsafe(no_mangle)]
extern "C" fn sefar_not_here() -> Code {
    crate::say("a function it does not have");
    ERROR_EXTENSION_NOT_PRESENT
}

/// What the card drew, what not and why, as text that ends with a zero, cut
/// to `room` bytes. How long it is without the zero.
///
/// # Safety
/// `to` has so much room.
#[unsafe(no_mangle)]
unsafe extern "C" fn sefar_vk_meter(to: *mut u8, room: usize) -> usize {
    let text = crate::meter::report(crate::card::state());
    let mut len = text.len().min(room.saturating_sub(1));
    while !text.is_char_boundary(len) {
        len -= 1;
    }
    if room != 0 {
        unsafe {
            to.copy_from_nonoverlapping(text.as_ptr(), len);
            to.add(len).write(0);
        }
    }
    len
}

unsafe extern "C" {
    fn sw_vkEnumeratePhysicalDevices(
        i: InstanceHandle,
        n: *mut u32,
        to: *mut PhysicalDeviceHandle,
    ) -> Code;
    fn sw_vkGetInstanceProcAddr(i: InstanceHandle, name: *const c_char) -> *const c_void;
    fn sw_vkGetDeviceProcAddr(d: DeviceHandle, name: *const c_char) -> *const c_void;
}

/// Ours comes last, so that it is only taken by who asks for it by name.
///
/// # Safety
/// As Vulkan says.
#[unsafe(no_mangle)]
unsafe extern "C" fn vkEnumeratePhysicalDevices(
    i: InstanceHandle,
    count: *mut u32,
    to: *mut PhysicalDeviceHandle,
) -> Code {
    unsafe {
        let room = *count;
        let code = sw_vkEnumeratePhysicalDevices(i, count, to);
        if to.is_null() {
            *count += 1;
        } else if code == SUCCESS {
            if *count == room {
                return INCOMPLETE;
            }
            *to.add(*count as usize) = physical();
            *count += 1;
        }
        code
    }
}

/// The stub of a function that both devices have; names from before it was
/// part of Vulkan mean the same.
unsafe fn stub(name: *const c_char) -> Option<*const c_void> {
    let name = unsafe { CStr::from_ptr(name) }.to_str().ok()?;
    fn find(all: &[(&str, Function)], name: &str) -> Option<Function> {
        all.iter().find(|f| f.0 == name).map(|f| f.1)
    }
    let plain = name.strip_suffix("KHR").unwrap_or(name);
    let found = find(OURS, name).or_else(|| find(OURS, plain));
    let found = found.or_else(|| find(NONE, name));
    found.map(|f| f as *const c_void)
}

/// # Safety
/// As Vulkan says.
#[unsafe(no_mangle)]
unsafe extern "C" fn vkGetInstanceProcAddr(
    i: InstanceHandle,
    name: *const c_char,
) -> *const c_void {
    unsafe {
        let own = match CStr::from_ptr(name).to_bytes() {
            b"vkEnumeratePhysicalDevices" => vkEnumeratePhysicalDevices as *const c_void,
            b"vkGetInstanceProcAddr" => vkGetInstanceProcAddr as *const c_void,
            b"vkGetDeviceProcAddr" => vkGetDeviceProcAddr as *const c_void,
            _ => stub(name).unwrap_or(core::ptr::null()),
        };
        // It says which names mean something without an instance.
        let other = sw_vkGetInstanceProcAddr(i, name);
        if other.is_null() || own.is_null() {
            other
        } else {
            own
        }
    }
}

/// ANGLE keeps what this gives for all devices together: so it is a stub
/// for either.
///
/// # Safety
/// As Vulkan says.
#[unsafe(no_mangle)]
unsafe extern "C" fn vkGetDeviceProcAddr(d: DeviceHandle, name: *const c_char) -> *const c_void {
    unsafe {
        let own = stub(name).unwrap_or(core::ptr::null());
        if *(d as *const u64) == TAG {
            return own;
        }
        let other = sw_vkGetDeviceProcAddr(d, name);
        if other.is_null() || own.is_null() {
            other
        } else {
            own
        }
    }
}
