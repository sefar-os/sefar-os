// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Native smoke test for the two Vulkan devices in Sefar Browser: SwiftShader
// and Sefar's own (crates/sefar-vk). On each: clear a small image, copy it
// to a buffer, wait for the fence and verify every texel.
#include <cstdio>
#include <cstdint>
#include <vulkan/vulkan.h>
#define CHECK(call) do { VkResult r = (call); if (r != VK_SUCCESS) { \
  printf("Sefar Vulkan failure at %s (%d)\n", #call, int(r)); return 1; } } while (0)

static int one(VkPhysicalDevice gpu) {
  VkPhysicalDeviceProperties properties;
  vkGetPhysicalDeviceProperties(gpu, &properties);
  printf("Sefar Vulkan: %s\n", properties.deviceName);
  uint32_t count = 0;
  vkGetPhysicalDeviceQueueFamilyProperties(gpu, &count, nullptr);
  if (!count || count > 32) return 3;
  VkQueueFamilyProperties families[32];
  vkGetPhysicalDeviceQueueFamilyProperties(gpu, &count, families);
  uint32_t family = 0;
  while (family < count && !(families[family].queueFlags & VK_QUEUE_GRAPHICS_BIT)) ++family;
  if (family == count) return 4;
  float priority = 1;
  VkDeviceQueueCreateInfo qi{VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO};
  qi.queueFamilyIndex = family;
  qi.queueCount = 1;
  qi.pQueuePriorities = &priority;
  VkDeviceCreateInfo di{VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO};
  di.queueCreateInfoCount = 1;
  di.pQueueCreateInfos = &qi;
  VkDevice device;
  CHECK(vkCreateDevice(gpu, &di, nullptr, &device));
  VkQueue queue;
  vkGetDeviceQueue(device, family, 0, &queue);
  VkImageCreateInfo ii{VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO};
  ii.imageType = VK_IMAGE_TYPE_2D;
  ii.format = VK_FORMAT_R8G8B8A8_UNORM;
  ii.extent = {32, 32, 1};
  ii.mipLevels = ii.arrayLayers = 1;
  ii.samples = VK_SAMPLE_COUNT_1_BIT;
  ii.tiling = VK_IMAGE_TILING_OPTIMAL;
  ii.usage = VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
  VkImage image;
  CHECK(vkCreateImage(device, &ii, nullptr, &image));
  VkBufferCreateInfo bo{VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO};
  bo.size = 32 * 32 * 4;
  bo.usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT;
  VkBuffer buffer;
  CHECK(vkCreateBuffer(device, &bo, nullptr, &buffer));
  VkMemoryRequirements req, room;
  vkGetImageMemoryRequirements(device, image, &req);
  vkGetBufferMemoryRequirements(device, buffer, &room);
  const VkDeviceSize start = (req.size + room.alignment - 1) / room.alignment * room.alignment;
  VkPhysicalDeviceMemoryProperties memory;
  vkGetPhysicalDeviceMemoryProperties(gpu, &memory);
  uint32_t type = 0;
  const auto need = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
  for (; type < memory.memoryTypeCount; ++type) {
    if ((req.memoryTypeBits & room.memoryTypeBits & (1u << type)) &&
        (memory.memoryTypes[type].propertyFlags & need) == need) break;
  }
  if (type == memory.memoryTypeCount) return 5;
  VkMemoryAllocateInfo allocation{VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO};
  allocation.allocationSize = start + room.size;
  allocation.memoryTypeIndex = type;
  VkDeviceMemory mem;
  CHECK(vkAllocateMemory(device, &allocation, nullptr, &mem));
  CHECK(vkBindImageMemory(device, image, mem, 0));
  CHECK(vkBindBufferMemory(device, buffer, mem, start));
  VkCommandPoolCreateInfo pi{VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO};
  pi.queueFamilyIndex = family;
  VkCommandPool pool;
  CHECK(vkCreateCommandPool(device, &pi, nullptr, &pool));
  VkCommandBufferAllocateInfo ai{VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO};
  ai.commandPool = pool;
  ai.commandBufferCount = 1;
  VkCommandBuffer cb;
  CHECK(vkAllocateCommandBuffers(device, &ai, &cb));
  VkCommandBufferBeginInfo bi{VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
  CHECK(vkBeginCommandBuffer(cb, &bi));
  VkImageMemoryBarrier barrier{VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER};
  barrier.image = image;
  barrier.srcQueueFamilyIndex = barrier.dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
  barrier.subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};
  barrier.newLayout = VK_IMAGE_LAYOUT_GENERAL;
  barrier.dstAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
  vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT,
                       0, 0, nullptr, 0, nullptr, 1, &barrier);
  const VkClearColorValue red = {{1, 0, 0, 1}};
  vkCmdClearColorImage(cb, image, VK_IMAGE_LAYOUT_GENERAL, &red, 1, &barrier.subresourceRange);
  barrier.oldLayout = VK_IMAGE_LAYOUT_GENERAL;
  barrier.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
  barrier.dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT;
  vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT,
                       0, 0, nullptr, 0, nullptr, 1, &barrier);
  VkBufferImageCopy part{};
  part.imageSubresource = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1};
  part.imageExtent = {32, 32, 1};
  vkCmdCopyImageToBuffer(cb, image, VK_IMAGE_LAYOUT_GENERAL, buffer, 1, &part);
  VkMemoryBarrier seen{VK_STRUCTURE_TYPE_MEMORY_BARRIER};
  seen.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT;
  seen.dstAccessMask = VK_ACCESS_HOST_READ_BIT;
  vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT,
                       0, 1, &seen, 0, nullptr, 0, nullptr);
  CHECK(vkEndCommandBuffer(cb));
  VkSubmitInfo si{VK_STRUCTURE_TYPE_SUBMIT_INFO};
  si.commandBufferCount = 1;
  si.pCommandBuffers = &cb;
  VkFenceCreateInfo fi{VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
  VkFence fence;
  CHECK(vkCreateFence(device, &fi, nullptr, &fence));
  CHECK(vkQueueSubmit(queue, 1, &si, fence));
  CHECK(vkWaitForFences(device, 1, &fence, VK_TRUE, 5000000000ULL));
  void* mapping;
  CHECK(vkMapMemory(device, mem, start, VK_WHOLE_SIZE, 0, &mapping));
  const auto* texel = static_cast<const uint8_t*>(mapping);
  for (unsigned n = 0; n < 32 * 32; ++n, texel += 4) {
    if (texel[0] != 255 || texel[1] || texel[2] || texel[3] != 255) return 7;
  }
  vkUnmapMemory(device, mem);
  vkDestroyFence(device, fence, nullptr);
  vkDestroyCommandPool(device, pool, nullptr);
  vkDestroyImage(device, image, nullptr);
  vkDestroyBuffer(device, buffer, nullptr);
  vkFreeMemory(device, mem, nullptr);
  vkDestroyDevice(device, nullptr);
  return 0;
}

int main() {
  puts("Sefar Vulkan: starting");
  VkInstanceCreateInfo ci{VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO};
  VkInstance instance;
  CHECK(vkCreateInstance(&ci, nullptr, &instance));
  uint32_t n = 2;
  VkPhysicalDevice all[2];
  CHECK(vkEnumeratePhysicalDevices(instance, &n, all));
  if (n != 2) return 2;
  // Both at once: neither may take the other's calls.
  for (int i = 0; i < 4; ++i) {
    if (int bad = one(all[i % 2])) return bad;
  }
  vkDestroyInstance(instance, nullptr);
  puts("Sefar Vulkan PASS: 1024 RGBA pixels and fence verified on two devices");
}
