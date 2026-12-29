/* What a window does with the GPU on Linux, by Vulkan 1.0: nothing here needs more, and so it also runs on what is
   old or small. `shaders/shaders.h` comes before this file. The library is opened with the window, so a program
   needs nothing of it to be built. What is used of its headers is written here, and check_vulkan.py compares it. */
#include <dlfcn.h>

#ifndef VULKAN_CORE_H_
#if UINTPTR_MAX > 0xffffffff
#define VK_OBJECT(name) typedef struct name##_T* name;
#else
#define VK_OBJECT(name) typedef uint64_t name;
#endif
#define VK_POINTER(name) typedef struct name##_T* name;
VK_POINTER(VkInstance) VK_POINTER(VkPhysicalDevice) VK_POINTER(VkDevice) VK_POINTER(VkQueue) VK_POINTER(VkCommandBuffer)
VK_OBJECT(VkSemaphore) VK_OBJECT(VkFence) VK_OBJECT(VkDeviceMemory) VK_OBJECT(VkBuffer) VK_OBJECT(VkImage) VK_OBJECT(VkQueryPool) VK_OBJECT(VkImageView)
VK_OBJECT(VkShaderModule) VK_OBJECT(VkPipelineCache) VK_OBJECT(VkPipelineLayout) VK_OBJECT(VkRenderPass) VK_OBJECT(VkPipeline) VK_OBJECT(VkDescriptorSetLayout)
VK_OBJECT(VkSampler) VK_OBJECT(VkDescriptorPool) VK_OBJECT(VkDescriptorSet) VK_OBJECT(VkFramebuffer) VK_OBJECT(VkCommandPool) VK_OBJECT(VkSurfaceKHR) VK_OBJECT(VkSwapchainKHR)
VK_OBJECT(VkBufferView)
typedef uint32_t VkFlags, VkBool32;
typedef uint64_t VkDeviceSize;
/* Enums of the headers, which have the size of an int. */
typedef int VkResult, VkStructureType, VkFormat, VkImageLayout, VkImageType, VkImageTiling, VkImageViewType, VkSharingMode, VkPhysicalDeviceType, VkComponentSwizzle, VkFilter, VkSamplerMipmapMode,
    VkSamplerAddressMode, VkBorderColor, VkCompareOp, VkDescriptorType, VkAttachmentLoadOp, VkAttachmentStoreOp, VkPipelineBindPoint, VkCommandBufferLevel, VkSubpassContents, VkQueryType,
    VkPrimitiveTopology, VkPolygonMode, VkFrontFace, VkBlendFactor, VkBlendOp, VkLogicOp, VkDynamicState, VkColorSpaceKHR, VkPresentModeKHR, VkSampleCountFlagBits, VkShaderStageFlagBits,
    VkPipelineStageFlagBits, VkSurfaceTransformFlagBitsKHR, VkCompositeAlphaFlagBitsKHR;
typedef void (*PFN_vkVoidFunction)(void);
typedef void VkAllocationCallbacks, VkCopyDescriptorSet;     /* never used, so always NULL */

enum {
    VK_SUCCESS = 0, VK_NOT_READY = 1, VK_TIMEOUT = 2, VK_ERROR_OUT_OF_HOST_MEMORY = -1, VK_ERROR_OUT_OF_DEVICE_MEMORY = -2, VK_ERROR_DEVICE_LOST = -4, VK_ERROR_EXTENSION_NOT_PRESENT = -7, VK_ERROR_INCOMPATIBLE_DRIVER = -9,
    VK_ERROR_SURFACE_LOST_KHR = -1000000000, VK_SUBOPTIMAL_KHR = 1000001003, VK_ERROR_OUT_OF_DATE_KHR = -1000001004,
    VK_STRUCTURE_TYPE_APPLICATION_INFO = 0, VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO = 1, VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO = 2, VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO = 3, VK_STRUCTURE_TYPE_SUBMIT_INFO = 4,
    VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO = 5, VK_STRUCTURE_TYPE_FENCE_CREATE_INFO = 8, VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO = 9, VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO = 11, VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO = 12,
    VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO = 14, VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO = 15, VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO = 16, VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO = 18,
    VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO = 19, VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO = 20, VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO = 22,
    VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO = 23, VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO = 24, VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO = 26,
    VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO = 27, VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO = 28, VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO = 30, VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO = 31,
    VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO = 32, VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO = 33, VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO = 34, VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET = 35,
    VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO = 37, VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO = 38, VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO = 39, VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO = 40,
    VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO = 42, VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO = 43, VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER = 44, VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER = 45,
    VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR = 1000001000, VK_STRUCTURE_TYPE_PRESENT_INFO_KHR = 1000001001, VK_STRUCTURE_TYPE_XLIB_SURFACE_CREATE_INFO_KHR = 1000004000, VK_STRUCTURE_TYPE_WAYLAND_SURFACE_CREATE_INFO_KHR = 1000006000,
    VK_FORMAT_UNDEFINED = 0, VK_FORMAT_R8_UNORM = 9, VK_FORMAT_B8G8R8A8_UNORM = 44, VK_FORMAT_R16G16B16A16_SFLOAT = 97, VK_COLOR_SPACE_SRGB_NONLINEAR_KHR = 0,
    VK_IMAGE_LAYOUT_UNDEFINED = 0, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL = 2, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL = 5, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL = 6, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL = 7, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR = 1000001002,
    VK_IMAGE_TYPE_2D = 1, VK_IMAGE_TILING_OPTIMAL = 0, VK_IMAGE_VIEW_TYPE_2D = 1, VK_IMAGE_ASPECT_COLOR_BIT = 1, VK_SAMPLE_COUNT_1_BIT = 1, VK_SHARING_MODE_EXCLUSIVE = 0,
    VK_IMAGE_USAGE_TRANSFER_SRC_BIT = 1, VK_IMAGE_USAGE_TRANSFER_DST_BIT = 2, VK_IMAGE_USAGE_SAMPLED_BIT = 4, VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT = 16,
    VK_BUFFER_USAGE_TRANSFER_SRC_BIT = 1, VK_BUFFER_USAGE_TRANSFER_DST_BIT = 2, VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT = 16, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT = 32,
    VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT = 1, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT = 2, VK_MEMORY_PROPERTY_HOST_COHERENT_BIT = 4, VK_MEMORY_PROPERTY_HOST_CACHED_BIT = 8,
    VK_QUEUE_GRAPHICS_BIT = 1, VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU = 1, VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU = 2, VK_PHYSICAL_DEVICE_TYPE_CPU = 4,
    VK_FILTER_NEAREST = 0, VK_FILTER_LINEAR = 1, VK_SAMPLER_MIPMAP_MODE_NEAREST = 0, VK_SAMPLER_MIPMAP_MODE_LINEAR = 1, VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE = 2,
    VK_DESCRIPTOR_TYPE_SAMPLER = 0, VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE = 2, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER = 7, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC = 8,
    VK_SHADER_STAGE_VERTEX_BIT = 1, VK_SHADER_STAGE_FRAGMENT_BIT = 16, VK_PIPELINE_BIND_POINT_GRAPHICS = 0, VK_SUBPASS_CONTENTS_INLINE = 0, VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP = 4,
    VK_ATTACHMENT_LOAD_OP_LOAD = 0, VK_ATTACHMENT_LOAD_OP_CLEAR = 1, VK_ATTACHMENT_LOAD_OP_DONT_CARE = 2, VK_ATTACHMENT_STORE_OP_STORE = 0, VK_ATTACHMENT_STORE_OP_DONT_CARE = 1,
    VK_BLEND_FACTOR_ZERO = 0, VK_BLEND_FACTOR_ONE = 1, VK_BLEND_FACTOR_ONE_MINUS_SRC_COLOR = 3, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA = 7, VK_BLEND_FACTOR_ONE_MINUS_SRC1_COLOR = 16, VK_BLEND_FACTOR_ONE_MINUS_SRC1_ALPHA = 18, VK_BLEND_OP_ADD = 0,
    VK_DYNAMIC_STATE_VIEWPORT = 0, VK_DYNAMIC_STATE_SCISSOR = 1, VK_COMMAND_BUFFER_LEVEL_PRIMARY = 0, VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT = 1, VK_COMMAND_POOL_CREATE_TRANSIENT_BIT = 1,
    VK_QUERY_TYPE_TIMESTAMP = 2, VK_QUERY_RESULT_64_BIT = 1,
    VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT = 1, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT = 0x80, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT = 0x400, VK_PIPELINE_STAGE_TRANSFER_BIT = 0x1000, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT = 0x2000, VK_PIPELINE_STAGE_HOST_BIT = 0x4000,
    VK_ACCESS_SHADER_READ_BIT = 0x20, VK_ACCESS_COLOR_ATTACHMENT_READ_BIT = 0x80, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT = 0x100, VK_ACCESS_TRANSFER_READ_BIT = 0x800, VK_ACCESS_TRANSFER_WRITE_BIT = 0x1000, VK_ACCESS_HOST_READ_BIT = 0x2000,
    VK_PRESENT_MODE_MAILBOX_KHR = 1, VK_PRESENT_MODE_FIFO_KHR = 2, VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR = 1, VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR = 2, VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR = 8
};
#define VK_SUBPASS_EXTERNAL (~0U)
#define VK_QUEUE_FAMILY_IGNORED (~0U)
#define VK_WHOLE_SIZE (~0ULL)

typedef struct { uint32_t width, height; } VkExtent2D;
typedef struct { uint32_t width, height, depth; } VkExtent3D;
typedef struct { int32_t x, y; } VkOffset2D;
typedef struct { int32_t x, y, z; } VkOffset3D;
typedef struct { VkOffset2D offset; VkExtent2D extent; } VkRect2D;
typedef struct { VkStructureType sType; const void* pNext; const char* pApplicationName; uint32_t applicationVersion; const char* pEngineName; uint32_t engineVersion, apiVersion; } VkApplicationInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; const VkApplicationInfo* pApplicationInfo; uint32_t enabledLayerCount; const char* const* ppEnabledLayerNames; uint32_t enabledExtensionCount; const char* const* ppEnabledExtensionNames; } VkInstanceCreateInfo;
typedef struct { char extensionName[256]; uint32_t specVersion; } VkExtensionProperties;
/* `unused` is for what the headers have there and nobody here looks at. */
typedef struct {
    uint32_t unused1, maxImageDimension2D, unused2[9];
    VkDeviceSize unused3[2];
    uint32_t unused4[59];
    size_t minMemoryMapAlignment;
    VkDeviceSize unused5, minUniformBufferOffsetAlignment, unused6;
    uint32_t unused7[22];
    float timestampPeriod;
    uint32_t unused8[12];
    VkDeviceSize unused9[3];
} VkPhysicalDeviceLimits;
typedef struct { uint32_t apiVersion, driverVersion, vendorID, deviceID; VkPhysicalDeviceType deviceType; char deviceName[256]; uint8_t pipelineCacheUUID[16]; VkPhysicalDeviceLimits limits; struct { VkBool32 unused[5]; } sparseProperties; } VkPhysicalDeviceProperties;
typedef struct { VkBool32 unused1[7], dualSrcBlend, unused2[47]; } VkPhysicalDeviceFeatures;
typedef struct { VkFlags queueFlags; uint32_t queueCount, timestampValidBits; VkExtent3D minImageTransferGranularity; } VkQueueFamilyProperties;
typedef struct { VkFlags propertyFlags; uint32_t heapIndex; } VkMemoryType;
typedef struct { VkDeviceSize size; VkFlags flags; } VkMemoryHeap;
typedef struct { uint32_t memoryTypeCount; VkMemoryType memoryTypes[32]; uint32_t memoryHeapCount; VkMemoryHeap memoryHeaps[16]; } VkPhysicalDeviceMemoryProperties;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; uint32_t queueFamilyIndex, queueCount; const float* pQueuePriorities; } VkDeviceQueueCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; uint32_t queueCreateInfoCount; const VkDeviceQueueCreateInfo* pQueueCreateInfos; uint32_t enabledLayerCount; const char* const* ppEnabledLayerNames; uint32_t enabledExtensionCount; const char* const* ppEnabledExtensionNames; const VkPhysicalDeviceFeatures* pEnabledFeatures; } VkDeviceCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; uint32_t waitSemaphoreCount; const VkSemaphore* pWaitSemaphores; const VkFlags* pWaitDstStageMask; uint32_t commandBufferCount; const VkCommandBuffer* pCommandBuffers; uint32_t signalSemaphoreCount; const VkSemaphore* pSignalSemaphores; } VkSubmitInfo;
typedef struct { VkStructureType sType; const void* pNext; VkDeviceSize allocationSize; uint32_t memoryTypeIndex; } VkMemoryAllocateInfo;
typedef struct { VkDeviceSize size, alignment; uint32_t memoryTypeBits; } VkMemoryRequirements;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; } VkFenceCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; } VkSemaphoreCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkQueryType queryType; uint32_t queryCount; VkFlags pipelineStatistics; } VkQueryPoolCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkDeviceSize size; VkFlags usage; VkSharingMode sharingMode; uint32_t queueFamilyIndexCount; const uint32_t* pQueueFamilyIndices; } VkBufferCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkImageType imageType; VkFormat format; VkExtent3D extent; uint32_t mipLevels, arrayLayers; VkSampleCountFlagBits samples; VkImageTiling tiling; VkFlags usage; VkSharingMode sharingMode; uint32_t queueFamilyIndexCount; const uint32_t* pQueueFamilyIndices; VkImageLayout initialLayout; } VkImageCreateInfo;
typedef struct { VkComponentSwizzle r, g, b, a; } VkComponentMapping;
typedef struct { VkFlags aspectMask; uint32_t baseMipLevel, levelCount, baseArrayLayer, layerCount; } VkImageSubresourceRange;
typedef struct { VkFlags aspectMask; uint32_t mipLevel, baseArrayLayer, layerCount; } VkImageSubresourceLayers;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkImage image; VkImageViewType viewType; VkFormat format; VkComponentMapping components; VkImageSubresourceRange subresourceRange; } VkImageViewCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; size_t codeSize; const uint32_t* pCode; } VkShaderModuleCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkShaderStageFlagBits stage; VkShaderModule module; const char* pName; const void* pSpecializationInfo; } VkPipelineShaderStageCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; uint32_t vertexBindingDescriptionCount; const void* pVertexBindingDescriptions; uint32_t vertexAttributeDescriptionCount; const void* pVertexAttributeDescriptions; } VkPipelineVertexInputStateCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkPrimitiveTopology topology; VkBool32 primitiveRestartEnable; } VkPipelineInputAssemblyStateCreateInfo;
typedef struct { float x, y, width, height, minDepth, maxDepth; } VkViewport;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; uint32_t viewportCount; const VkViewport* pViewports; uint32_t scissorCount; const VkRect2D* pScissors; } VkPipelineViewportStateCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkBool32 depthClampEnable, rasterizerDiscardEnable; VkPolygonMode polygonMode; VkFlags cullMode; VkFrontFace frontFace; VkBool32 depthBiasEnable; float depthBiasConstantFactor, depthBiasClamp, depthBiasSlopeFactor, lineWidth; } VkPipelineRasterizationStateCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkSampleCountFlagBits rasterizationSamples; VkBool32 sampleShadingEnable; float minSampleShading; const uint32_t* pSampleMask; VkBool32 alphaToCoverageEnable, alphaToOneEnable; } VkPipelineMultisampleStateCreateInfo;
typedef struct { VkBool32 blendEnable; VkBlendFactor srcColorBlendFactor, dstColorBlendFactor; VkBlendOp colorBlendOp; VkBlendFactor srcAlphaBlendFactor, dstAlphaBlendFactor; VkBlendOp alphaBlendOp; VkFlags colorWriteMask; } VkPipelineColorBlendAttachmentState;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkBool32 logicOpEnable; VkLogicOp logicOp; uint32_t attachmentCount; const VkPipelineColorBlendAttachmentState* pAttachments; float blendConstants[4]; } VkPipelineColorBlendStateCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; uint32_t dynamicStateCount; const VkDynamicState* pDynamicStates; } VkPipelineDynamicStateCreateInfo;
typedef struct {
    VkStructureType sType; const void* pNext; VkFlags flags; uint32_t stageCount; const VkPipelineShaderStageCreateInfo* pStages; const VkPipelineVertexInputStateCreateInfo* pVertexInputState;
    const VkPipelineInputAssemblyStateCreateInfo* pInputAssemblyState; const void* pTessellationState; const VkPipelineViewportStateCreateInfo* pViewportState; const VkPipelineRasterizationStateCreateInfo* pRasterizationState;
    const VkPipelineMultisampleStateCreateInfo* pMultisampleState; const void* pDepthStencilState; const VkPipelineColorBlendStateCreateInfo* pColorBlendState; const VkPipelineDynamicStateCreateInfo* pDynamicState;
    VkPipelineLayout layout; VkRenderPass renderPass; uint32_t subpass; VkPipeline basePipelineHandle; int32_t basePipelineIndex;
} VkGraphicsPipelineCreateInfo;
typedef struct { VkFlags stageFlags; uint32_t offset, size; } VkPushConstantRange;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; uint32_t setLayoutCount; const VkDescriptorSetLayout* pSetLayouts; uint32_t pushConstantRangeCount; const VkPushConstantRange* pPushConstantRanges; } VkPipelineLayoutCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkFilter magFilter, minFilter; VkSamplerMipmapMode mipmapMode; VkSamplerAddressMode addressModeU, addressModeV, addressModeW; float mipLodBias; VkBool32 anisotropyEnable; float maxAnisotropy; VkBool32 compareEnable; VkCompareOp compareOp; float minLod, maxLod; VkBorderColor borderColor; VkBool32 unnormalizedCoordinates; } VkSamplerCreateInfo;
typedef struct { uint32_t binding; VkDescriptorType descriptorType; uint32_t descriptorCount; VkFlags stageFlags; const VkSampler* pImmutableSamplers; } VkDescriptorSetLayoutBinding;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; uint32_t bindingCount; const VkDescriptorSetLayoutBinding* pBindings; } VkDescriptorSetLayoutCreateInfo;
typedef struct { VkDescriptorType type; uint32_t descriptorCount; } VkDescriptorPoolSize;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; uint32_t maxSets, poolSizeCount; const VkDescriptorPoolSize* pPoolSizes; } VkDescriptorPoolCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkDescriptorPool descriptorPool; uint32_t descriptorSetCount; const VkDescriptorSetLayout* pSetLayouts; } VkDescriptorSetAllocateInfo;
typedef struct { VkSampler sampler; VkImageView imageView; VkImageLayout imageLayout; } VkDescriptorImageInfo;
typedef struct { VkBuffer buffer; VkDeviceSize offset, range; } VkDescriptorBufferInfo;
typedef struct { VkStructureType sType; const void* pNext; VkDescriptorSet dstSet; uint32_t dstBinding, dstArrayElement, descriptorCount; VkDescriptorType descriptorType; const VkDescriptorImageInfo* pImageInfo; const VkDescriptorBufferInfo* pBufferInfo; const VkBufferView* pTexelBufferView; } VkWriteDescriptorSet;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkRenderPass renderPass; uint32_t attachmentCount; const VkImageView* pAttachments; uint32_t width, height, layers; } VkFramebufferCreateInfo;
typedef struct { VkFlags flags; VkFormat format; VkSampleCountFlagBits samples; VkAttachmentLoadOp loadOp; VkAttachmentStoreOp storeOp; VkAttachmentLoadOp stencilLoadOp; VkAttachmentStoreOp stencilStoreOp; VkImageLayout initialLayout, finalLayout; } VkAttachmentDescription;
typedef struct { uint32_t attachment; VkImageLayout layout; } VkAttachmentReference;
typedef struct { VkFlags flags; VkPipelineBindPoint pipelineBindPoint; uint32_t inputAttachmentCount; const VkAttachmentReference* pInputAttachments; uint32_t colorAttachmentCount; const VkAttachmentReference *pColorAttachments, *pResolveAttachments, *pDepthStencilAttachment; uint32_t preserveAttachmentCount; const uint32_t* pPreserveAttachments; } VkSubpassDescription;
typedef struct { uint32_t srcSubpass, dstSubpass; VkFlags srcStageMask, dstStageMask, srcAccessMask, dstAccessMask, dependencyFlags; } VkSubpassDependency;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; uint32_t attachmentCount; const VkAttachmentDescription* pAttachments; uint32_t subpassCount; const VkSubpassDescription* pSubpasses; uint32_t dependencyCount; const VkSubpassDependency* pDependencies; } VkRenderPassCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; uint32_t queueFamilyIndex; } VkCommandPoolCreateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkCommandPool commandPool; VkCommandBufferLevel level; uint32_t commandBufferCount; } VkCommandBufferAllocateInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; const void* pInheritanceInfo; } VkCommandBufferBeginInfo;
typedef union { float float32[4]; int32_t int32[4]; uint32_t uint32[4]; } VkClearColorValue;
typedef union { VkClearColorValue color; struct { float depth; uint32_t stencil; } depthStencil; } VkClearValue;
typedef struct { VkStructureType sType; const void* pNext; VkRenderPass renderPass; VkFramebuffer framebuffer; VkRect2D renderArea; uint32_t clearValueCount; const VkClearValue* pClearValues; } VkRenderPassBeginInfo;
typedef struct { VkStructureType sType; const void* pNext; VkFlags srcAccessMask, dstAccessMask; } VkMemoryBarrier;
typedef struct { VkStructureType sType; const void* pNext; VkFlags srcAccessMask, dstAccessMask; uint32_t srcQueueFamilyIndex, dstQueueFamilyIndex; VkBuffer buffer; VkDeviceSize offset, size; } VkBufferMemoryBarrier;
typedef struct { VkStructureType sType; const void* pNext; VkFlags srcAccessMask, dstAccessMask; VkImageLayout oldLayout, newLayout; uint32_t srcQueueFamilyIndex, dstQueueFamilyIndex; VkImage image; VkImageSubresourceRange subresourceRange; } VkImageMemoryBarrier;
typedef struct { VkDeviceSize bufferOffset; uint32_t bufferRowLength, bufferImageHeight; VkImageSubresourceLayers imageSubresource; VkOffset3D imageOffset; VkExtent3D imageExtent; } VkBufferImageCopy;
typedef struct { VkImageSubresourceLayers srcSubresource; VkOffset3D srcOffsets[2]; VkImageSubresourceLayers dstSubresource; VkOffset3D dstOffsets[2]; } VkImageBlit;
typedef struct { uint32_t minImageCount, maxImageCount; VkExtent2D currentExtent, minImageExtent, maxImageExtent; uint32_t maxImageArrayLayers; VkFlags supportedTransforms; VkSurfaceTransformFlagBitsKHR currentTransform; VkFlags supportedCompositeAlpha, supportedUsageFlags; } VkSurfaceCapabilitiesKHR;
typedef struct { VkFormat format; VkColorSpaceKHR colorSpace; } VkSurfaceFormatKHR;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; VkSurfaceKHR surface; uint32_t minImageCount; VkFormat imageFormat; VkColorSpaceKHR imageColorSpace; VkExtent2D imageExtent; uint32_t imageArrayLayers; VkFlags imageUsage; VkSharingMode imageSharingMode; uint32_t queueFamilyIndexCount; const uint32_t* pQueueFamilyIndices; VkSurfaceTransformFlagBitsKHR preTransform; VkCompositeAlphaFlagBitsKHR compositeAlpha; VkPresentModeKHR presentMode; VkBool32 clipped; VkSwapchainKHR oldSwapchain; } VkSwapchainCreateInfoKHR;
typedef struct { VkStructureType sType; const void* pNext; uint32_t waitSemaphoreCount; const VkSemaphore* pWaitSemaphores; uint32_t swapchainCount; const VkSwapchainKHR* pSwapchains; const uint32_t* pImageIndices; VkResult* pResults; } VkPresentInfoKHR;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; void *display, *surface; } VkWaylandSurfaceCreateInfoKHR;
typedef struct { VkStructureType sType; const void* pNext; VkFlags flags; void* dpy; unsigned long window; } VkXlibSurfaceCreateInfoKHR;
#endif

/* The functions. Their last argument but for results is memory of ours, which is always NULL. */
#define VK_FIRST(X) \
    X(VkResult, CreateInstance, (const VkInstanceCreateInfo*, const VkAllocationCallbacks*, VkInstance*))
#define VK_OF_INSTANCE(X) \
    X(void, DestroyInstance, (VkInstance, const VkAllocationCallbacks*)) \
    X(VkResult, EnumeratePhysicalDevices, (VkInstance, uint32_t*, VkPhysicalDevice*)) \
    X(void, GetPhysicalDeviceProperties, (VkPhysicalDevice, VkPhysicalDeviceProperties*)) \
    X(void, GetPhysicalDeviceFeatures, (VkPhysicalDevice, VkPhysicalDeviceFeatures*)) \
    X(void, GetPhysicalDeviceQueueFamilyProperties, (VkPhysicalDevice, uint32_t*, VkQueueFamilyProperties*)) \
    X(void, GetPhysicalDeviceMemoryProperties, (VkPhysicalDevice, VkPhysicalDeviceMemoryProperties*)) \
    X(VkResult, EnumerateDeviceExtensionProperties, (VkPhysicalDevice, const char*, uint32_t*, VkExtensionProperties*)) \
    X(VkResult, CreateDevice, (VkPhysicalDevice, const VkDeviceCreateInfo*, const VkAllocationCallbacks*, VkDevice*)) \
    X(PFN_vkVoidFunction, GetDeviceProcAddr, (VkDevice, const char*))
#define VK_OF_SURFACE(X) \
    X(void, DestroySurfaceKHR, (VkInstance, VkSurfaceKHR, const VkAllocationCallbacks*)) \
    X(VkResult, GetPhysicalDeviceSurfaceSupportKHR, (VkPhysicalDevice, uint32_t, VkSurfaceKHR, VkBool32*)) \
    X(VkResult, GetPhysicalDeviceSurfaceCapabilitiesKHR, (VkPhysicalDevice, VkSurfaceKHR, VkSurfaceCapabilitiesKHR*)) \
    X(VkResult, GetPhysicalDeviceSurfaceFormatsKHR, (VkPhysicalDevice, VkSurfaceKHR, uint32_t*, VkSurfaceFormatKHR*)) \
    X(VkResult, GetPhysicalDeviceSurfacePresentModesKHR, (VkPhysicalDevice, VkSurfaceKHR, uint32_t*, VkPresentModeKHR*))
#define VK_OF_WAYLAND(X) X(VkResult, CreateWaylandSurfaceKHR, (VkInstance, const VkWaylandSurfaceCreateInfoKHR*, const VkAllocationCallbacks*, VkSurfaceKHR*))
#define VK_OF_XLIB(X) X(VkResult, CreateXlibSurfaceKHR, (VkInstance, const VkXlibSurfaceCreateInfoKHR*, const VkAllocationCallbacks*, VkSurfaceKHR*))
#define VK_OF_SWAPCHAIN(X) \
    X(VkResult, CreateSwapchainKHR, (VkDevice, const VkSwapchainCreateInfoKHR*, const VkAllocationCallbacks*, VkSwapchainKHR*)) \
    X(void, DestroySwapchainKHR, (VkDevice, VkSwapchainKHR, const VkAllocationCallbacks*)) \
    X(VkResult, GetSwapchainImagesKHR, (VkDevice, VkSwapchainKHR, uint32_t*, VkImage*)) \
    X(VkResult, AcquireNextImageKHR, (VkDevice, VkSwapchainKHR, uint64_t, VkSemaphore, VkFence, uint32_t*)) \
    X(VkResult, QueuePresentKHR, (VkQueue, const VkPresentInfoKHR*))
#define VK_OF_DEVICE(X) \
    X(void, DestroyDevice, (VkDevice, const VkAllocationCallbacks*)) \
    X(void, GetDeviceQueue, (VkDevice, uint32_t, uint32_t, VkQueue*)) \
    X(VkResult, QueueSubmit, (VkQueue, uint32_t, const VkSubmitInfo*, VkFence)) \
    X(VkResult, DeviceWaitIdle, (VkDevice)) \
    X(VkResult, AllocateMemory, (VkDevice, const VkMemoryAllocateInfo*, const VkAllocationCallbacks*, VkDeviceMemory*)) \
    X(void, FreeMemory, (VkDevice, VkDeviceMemory, const VkAllocationCallbacks*)) \
    X(VkResult, MapMemory, (VkDevice, VkDeviceMemory, VkDeviceSize, VkDeviceSize, VkFlags, void**)) \
    X(VkResult, BindBufferMemory, (VkDevice, VkBuffer, VkDeviceMemory, VkDeviceSize)) \
    X(VkResult, BindImageMemory, (VkDevice, VkImage, VkDeviceMemory, VkDeviceSize)) \
    X(void, GetBufferMemoryRequirements, (VkDevice, VkBuffer, VkMemoryRequirements*)) \
    X(void, GetImageMemoryRequirements, (VkDevice, VkImage, VkMemoryRequirements*)) \
    X(VkResult, CreateFence, (VkDevice, const VkFenceCreateInfo*, const VkAllocationCallbacks*, VkFence*)) \
    X(void, DestroyFence, (VkDevice, VkFence, const VkAllocationCallbacks*)) \
    X(VkResult, ResetFences, (VkDevice, uint32_t, const VkFence*)) \
    X(VkResult, GetFenceStatus, (VkDevice, VkFence)) \
    X(VkResult, WaitForFences, (VkDevice, uint32_t, const VkFence*, VkBool32, uint64_t)) \
    X(VkResult, CreateSemaphore, (VkDevice, const VkSemaphoreCreateInfo*, const VkAllocationCallbacks*, VkSemaphore*)) \
    X(void, DestroySemaphore, (VkDevice, VkSemaphore, const VkAllocationCallbacks*)) \
    X(VkResult, CreateQueryPool, (VkDevice, const VkQueryPoolCreateInfo*, const VkAllocationCallbacks*, VkQueryPool*)) \
    X(void, DestroyQueryPool, (VkDevice, VkQueryPool, const VkAllocationCallbacks*)) \
    X(VkResult, GetQueryPoolResults, (VkDevice, VkQueryPool, uint32_t, uint32_t, size_t, void*, VkDeviceSize, VkFlags)) \
    X(VkResult, CreateBuffer, (VkDevice, const VkBufferCreateInfo*, const VkAllocationCallbacks*, VkBuffer*)) \
    X(void, DestroyBuffer, (VkDevice, VkBuffer, const VkAllocationCallbacks*)) \
    X(VkResult, CreateImage, (VkDevice, const VkImageCreateInfo*, const VkAllocationCallbacks*, VkImage*)) \
    X(void, DestroyImage, (VkDevice, VkImage, const VkAllocationCallbacks*)) \
    X(VkResult, CreateImageView, (VkDevice, const VkImageViewCreateInfo*, const VkAllocationCallbacks*, VkImageView*)) \
    X(void, DestroyImageView, (VkDevice, VkImageView, const VkAllocationCallbacks*)) \
    X(VkResult, CreateShaderModule, (VkDevice, const VkShaderModuleCreateInfo*, const VkAllocationCallbacks*, VkShaderModule*)) \
    X(void, DestroyShaderModule, (VkDevice, VkShaderModule, const VkAllocationCallbacks*)) \
    X(VkResult, CreateGraphicsPipelines, (VkDevice, VkPipelineCache, uint32_t, const VkGraphicsPipelineCreateInfo*, const VkAllocationCallbacks*, VkPipeline*)) \
    X(void, DestroyPipeline, (VkDevice, VkPipeline, const VkAllocationCallbacks*)) \
    X(VkResult, CreatePipelineLayout, (VkDevice, const VkPipelineLayoutCreateInfo*, const VkAllocationCallbacks*, VkPipelineLayout*)) \
    X(void, DestroyPipelineLayout, (VkDevice, VkPipelineLayout, const VkAllocationCallbacks*)) \
    X(VkResult, CreateSampler, (VkDevice, const VkSamplerCreateInfo*, const VkAllocationCallbacks*, VkSampler*)) \
    X(void, DestroySampler, (VkDevice, VkSampler, const VkAllocationCallbacks*)) \
    X(VkResult, CreateDescriptorSetLayout, (VkDevice, const VkDescriptorSetLayoutCreateInfo*, const VkAllocationCallbacks*, VkDescriptorSetLayout*)) \
    X(void, DestroyDescriptorSetLayout, (VkDevice, VkDescriptorSetLayout, const VkAllocationCallbacks*)) \
    X(VkResult, CreateDescriptorPool, (VkDevice, const VkDescriptorPoolCreateInfo*, const VkAllocationCallbacks*, VkDescriptorPool*)) \
    X(void, DestroyDescriptorPool, (VkDevice, VkDescriptorPool, const VkAllocationCallbacks*)) \
    X(VkResult, AllocateDescriptorSets, (VkDevice, const VkDescriptorSetAllocateInfo*, VkDescriptorSet*)) \
    X(void, UpdateDescriptorSets, (VkDevice, uint32_t, const VkWriteDescriptorSet*, uint32_t, const VkCopyDescriptorSet*)) \
    X(VkResult, CreateFramebuffer, (VkDevice, const VkFramebufferCreateInfo*, const VkAllocationCallbacks*, VkFramebuffer*)) \
    X(void, DestroyFramebuffer, (VkDevice, VkFramebuffer, const VkAllocationCallbacks*)) \
    X(VkResult, CreateRenderPass, (VkDevice, const VkRenderPassCreateInfo*, const VkAllocationCallbacks*, VkRenderPass*)) \
    X(void, DestroyRenderPass, (VkDevice, VkRenderPass, const VkAllocationCallbacks*)) \
    X(VkResult, CreateCommandPool, (VkDevice, const VkCommandPoolCreateInfo*, const VkAllocationCallbacks*, VkCommandPool*)) \
    X(void, DestroyCommandPool, (VkDevice, VkCommandPool, const VkAllocationCallbacks*)) \
    X(VkResult, ResetCommandPool, (VkDevice, VkCommandPool, VkFlags)) \
    X(VkResult, AllocateCommandBuffers, (VkDevice, const VkCommandBufferAllocateInfo*, VkCommandBuffer*)) \
    X(VkResult, BeginCommandBuffer, (VkCommandBuffer, const VkCommandBufferBeginInfo*)) \
    X(VkResult, EndCommandBuffer, (VkCommandBuffer)) \
    X(void, CmdBindPipeline, (VkCommandBuffer, VkPipelineBindPoint, VkPipeline)) \
    X(void, CmdSetViewport, (VkCommandBuffer, uint32_t, uint32_t, const VkViewport*)) \
    X(void, CmdSetScissor, (VkCommandBuffer, uint32_t, uint32_t, const VkRect2D*)) \
    X(void, CmdBindDescriptorSets, (VkCommandBuffer, VkPipelineBindPoint, VkPipelineLayout, uint32_t, uint32_t, const VkDescriptorSet*, uint32_t, const uint32_t*)) \
    X(void, CmdPushConstants, (VkCommandBuffer, VkPipelineLayout, VkFlags, uint32_t, uint32_t, const void*)) \
    X(void, CmdDraw, (VkCommandBuffer, uint32_t, uint32_t, uint32_t, uint32_t)) \
    X(void, CmdBeginRenderPass, (VkCommandBuffer, const VkRenderPassBeginInfo*, VkSubpassContents)) \
    X(void, CmdEndRenderPass, (VkCommandBuffer)) \
    X(void, CmdPipelineBarrier, (VkCommandBuffer, VkFlags, VkFlags, VkFlags, uint32_t, const VkMemoryBarrier*, uint32_t, const VkBufferMemoryBarrier*, uint32_t, const VkImageMemoryBarrier*)) \
    X(void, CmdCopyBufferToImage, (VkCommandBuffer, VkBuffer, VkImage, VkImageLayout, uint32_t, const VkBufferImageCopy*)) \
    X(void, CmdCopyImageToBuffer, (VkCommandBuffer, VkImage, VkImageLayout, VkBuffer, uint32_t, const VkBufferImageCopy*)) \
    X(void, CmdBlitImage, (VkCommandBuffer, VkImage, VkImageLayout, VkImage, VkImageLayout, uint32_t, const VkImageBlit*, VkFilter)) \
    X(void, CmdClearColorImage, (VkCommandBuffer, VkImage, VkImageLayout, const VkClearColorValue*, uint32_t, const VkImageSubresourceRange*)) \
    X(void, CmdResetQueryPool, (VkCommandBuffer, VkQueryPool, uint32_t, uint32_t)) \
    X(void, CmdWriteTimestamp, (VkCommandBuffer, VkPipelineStageFlagBits, VkQueryPool, uint32_t))
#define VK_ALL(X) VK_FIRST(X) VK_OF_INSTANCE(X) VK_OF_SURFACE(X) VK_OF_WAYLAND(X) VK_OF_XLIB(X) VK_OF_SWAPCHAIN(X) VK_OF_DEVICE(X)
#define VK_FIELD(ret, name, args) ret (*name) args;
static struct { VK_ALL(VK_FIELD) } vk;
#undef VK_FIELD

/* ---- What there is. Of what two threads use, a comment says so. */
enum { VK_FRAMES = 2 };     /* how many frames are on their way. A third one would only show input later */
enum { VK_BLOCK = 32 << 20, VK_PIECE = 4 << 20, VK_MOST_PIECES = 16, VK_PAGE = 128 };
enum { VK_SCREEN = GPU_FINE + 1, VK_TARGETS };         /* what can be drawn into: GPU_COLOR, GPU_FINE and the window */
enum { VK_SHAPES, VK_RARE, VK_LAYER, VK_GLASS, VK_GLASS_COVER, VK_GLASS_COLOR, VK_PASS, VK_BLEND, VK_BRIGHTEN, VK_ADD, VK_CUT, VK_KINDS };

typedef struct { VkDeviceSize at, size; } vk_span;
/* Memory for many textures, and where it is free. There may be only 4096 allocations in all. */
typedef struct { VkDeviceMemory memory; VkDeviceSize size; uint32_t type; vk_span* holes; size_t count, room; } vk_block;
typedef struct { VkBuffer buffer; VkDeviceMemory memory; uint8_t* at; VkDeviceSize size; } vk_memory;
struct gpu_texture {
    VkImage image;
    VkImageView view;
    VkFramebuffer frame;                /* of a target */
    VkDescriptorSet set;                /* to be read by a shader: every texture has one for itself, which never changes */
    vk_block* block;
    VkDeviceSize at, size;
    int w, h, format, levels;
    bool is_screen, is_new;             /* nothing was ever in it */
    uint64_t number;
    uint64_t filled;                    /* the last commands that filled it */
    int row, right, bottom;             /* where these did: see `vk_fill_begin` */
    uint64_t gone;                      /* after which commands it can go */
    gpu_texture *next, *before;
};
/* What is given to the GPU in one go, with a number that counts up. Before a frame are the textures that were filled for it. */
typedef struct { VkCommandPool pool; VkCommandBuffer commands; VkFence fence; uint64_t number; int waits; } vk_batch;
/* Memory on the way to textures. */
typedef struct { vk_memory memory; VkDeviceSize used; uint64_t number; int writers; } vk_piece;
typedef struct { vk_memory memory; VkDescriptorSet set; } vk_page;      /* for VK_PAGE rectangles */
typedef struct {
    VkCommandPool pool;
    VkCommandBuffer commands;
    vk_memory shapes, stops;
    vk_page* pages;
    size_t page_count, page_room, puts;
    uint64_t number;
    VkQueryPool times;
    bool is_timed;
} vk_frame;
typedef struct { VkSwapchainKHR chain; gpu_texture* images; VkSemaphore* drawn; uint32_t count; uint64_t gone; } vk_screen;

/* The same from `gpu_open` on: */
static VkInstance vk_instance;
static VkPhysicalDevice vk_card;
static VkPhysicalDeviceMemoryProperties vk_kinds;
static VkDevice vk_device;
static VkQueue vk_queue;                        /* used only with the lock */
static uint32_t vk_family;
static VkSurfaceKHR vk_surface;
static VkPresentModeKHR vk_mode;
static VkRenderPass vk_passes[VK_TARGETS][2];   /* the second keeps what was there */
static VkSampler vk_samplers[3];
static VkDescriptorSetLayout vk_data_layout, vk_texture_layout;
static VkPipelineLayout vk_layout;
static int vk_most_side;
static VkDeviceSize vk_put_size;
static bool vk_has_dual;
static double vk_tick;                          /* seconds for one step of the time of the GPU, or 0 */
static uint64_t vk_tick_mask;
/* With the lock: */
static pthread_mutex_t vk_lock = PTHREAD_MUTEX_INITIALIZER;
static uint64_t vk_sent, vk_done;               /* numbers of what was given to the GPU, and what it has done */
static vk_batch** vk_batches, *vk_now;          /* `vk_now` is what is written, or NULL */
static size_t vk_batch_count, vk_batch_room;
static gpu_texture** vk_filled;                 /* in `vk_now`: what can not be read before its end */
static size_t vk_filled_count, vk_filled_room;
static vk_piece* vk_pieces;
static size_t vk_piece_count, vk_piece_room;
static vk_block** vk_blocks;
static size_t vk_block_count, vk_block_room;
static gpu_texture *vk_alive, *vk_garbage;
static vk_screen* vk_old_screens;
static size_t vk_old_count, vk_old_room;
static VkDescriptorPool* vk_pools;
static size_t vk_pool_count, vk_pool_room;
static VkDescriptorSet* vk_free_sets;
static size_t vk_free_count, vk_free_room;
static int vk_set_left[2];                      /* in the last pool for data, and in that for textures */
static VkDescriptorPool vk_set_pool[2];
static bool vk_is_drawing;                      /* between `gpu_begin` and `gpu_end` */
/* For `gpu_texture_read`, with a lock of its own: */
static pthread_mutex_t vk_reading = PTHREAD_MUTEX_INITIALIZER;
static vk_memory vk_back;
/* Only for the thread of the program: */
static VkPipeline vk_pipelines[GPU_FINE + 1][VK_KINDS];
static vk_frame vk_frames[VK_FRAMES], *vk_f;
static int vk_turn;
static vk_screen vk_window;
static int vk_asked_w, vk_asked_h, vk_age;      /* what the images of the window were made for, and how many frames ago */
static bool vk_is_stale, vk_is_held, vk_is_shot;
static uint32_t vk_image;                       /* the one that is held: it will be shown next */
static struct { VkSemaphore semaphore; uint64_t number; } vk_got[VK_FRAMES + 1];    /* says when that can be drawn into */
static int vk_got_turn;
static gpu_texture *vk_own, *vk_target;         /* for shots and without a screen; and what this frame is drawn into */
static VkDescriptorSet vk_bound[4];
static VkPipeline vk_bound_pipeline;
static int vk_pass_format;

static _Noreturn void vk_fail(const char* what, VkResult r) {
    if (r == VK_ERROR_DEVICE_LOST) fprintf(stderr, "error: the window cannot draw: the driver of the graphics card has stopped (%s)\n", what);
    else if (r == VK_ERROR_OUT_OF_HOST_MEMORY || r == VK_ERROR_OUT_OF_DEVICE_MEMORY) fprintf(stderr, "error: the window has no memory left (%s)\n", what);
    else fprintf(stderr, "error: the window cannot draw: Vulkan error %d (%s)\n", (int)r, what);
    exit(2);
}
/* Calls a function that gives a result, and ends the program if it is bad. */
#define VK_MUST(name, args) do { VkResult vk_r = vk.name args; if (vk_r < 0) vk_fail("vk" #name, vk_r); } while (0)

/* ---- Memory. */
static int vk_type(uint32_t bits, VkFlags has, VkFlags has_not) {
    for (uint32_t i = 0; i < vk_kinds.memoryTypeCount; i++) if (bits >> i & 1 && (vk_kinds.memoryTypes[i].propertyFlags & has) == has && !(vk_kinds.memoryTypes[i].propertyFlags & has_not)) return (int)i;
    return -1;
}

/* A buffer that the program can always write to or read. `nice` is what its memory should be as well. */
static vk_memory vk_buffer(VkDeviceSize size, VkFlags usage, VkFlags nice) {
    vk_memory m = { .size = size };
    VK_MUST(CreateBuffer, (vk_device, &(VkBufferCreateInfo){ .sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = usage }, NULL, &m.buffer));
    VkMemoryRequirements needs;
    vk.GetBufferMemoryRequirements(vk_device, m.buffer, &needs);
    VkFlags must = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
    VkMemoryAllocateInfo how = { .sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = needs.size };
    int type = vk_type(needs.memoryTypeBits, must | nice, 0);
    how.memoryTypeIndex = (uint32_t)type;
    if (type < 0 || vk.AllocateMemory(vk_device, &how, NULL, &m.memory) < 0) {
        /* Every GPU has such memory. */
        how.memoryTypeIndex = (uint32_t)vk_type(needs.memoryTypeBits, must, 0);
        VK_MUST(AllocateMemory, (vk_device, &how, NULL, &m.memory));
    }
    VK_MUST(BindBufferMemory, (vk_device, m.buffer, m.memory, 0));
    void* at = NULL;
    VK_MUST(MapMemory, (vk_device, m.memory, 0, VK_WHOLE_SIZE, 0, &at));
    m.at = at;
    return m;
}
static void vk_buffer_free(vk_memory* m) {
    if (!m->size) return;
    vk.DestroyBuffer(vk_device, m->buffer, NULL);
    vk.FreeMemory(vk_device, m->memory, NULL);
    *m = (vk_memory){ 0 };
}

/* A hole more, before number `i`. */
static void vk_hole(vk_block* b, size_t i, vk_span s) {
    b->holes = kw_grown(b->holes, b->count, &b->room, sizeof *b->holes);
    memmove(b->holes + i + 1, b->holes + i, (b->count++ - i) * sizeof *b->holes);
    b->holes[i] = s;
}

/* Room for a texture, with the lock: in the memory of the GPU, or if that is full where it can also look. */
static bool vk_take(gpu_texture* t, const VkMemoryRequirements* needs) {
    for (int is_far = 0; is_far < 2; is_far++) {
        int type = vk_type(needs->memoryTypeBits, is_far ? 0 : VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT, is_far ? VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT : 0);
        if (type < 0) continue;
        for (size_t i = 0; i < vk_block_count; i++) {
            vk_block* b = vk_blocks[i];
            if (b->type != (uint32_t)type) continue;
            for (size_t k = 0; k < b->count; k++) {
                vk_span s = b->holes[k];
                VkDeviceSize at = (s.at + needs->alignment - 1) / needs->alignment * needs->alignment, end = at + needs->size;
                if (end > s.at + s.size) continue;
                vk_span before = { s.at, at - s.at }, after = { end, s.at + s.size - end };
                if (before.size && after.size) { b->holes[k] = before; vk_hole(b, k + 1, after); }
                else if (before.size || after.size) b->holes[k] = before.size ? before : after;
                else memmove(b->holes + k, b->holes + k + 1, (--b->count - k) * sizeof *b->holes);
                t->block = b;
                t->at = at;
                return true;
            }
        }
        /* A large one has its memory for itself. */
        VkMemoryAllocateInfo how = { .sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = needs->size > VK_BLOCK / 2 ? needs->size : VK_BLOCK, .memoryTypeIndex = (uint32_t)type };
        VkDeviceMemory memory;
        if (vk.AllocateMemory(vk_device, &how, NULL, &memory) < 0) continue;
        vk_blocks = kw_grown(vk_blocks, vk_block_count, &vk_block_room, sizeof *vk_blocks);
        vk_block* b = vk_blocks[vk_block_count++] = calloc(1, sizeof *b);
        if (!b) abort();
        *b = (vk_block){ .memory = memory, .size = how.allocationSize, .type = how.memoryTypeIndex };
        if (needs->size < b->size) vk_hole(b, 0, (vk_span){ needs->size, b->size - needs->size });
        t->block = b;
        return true;
    }
    return false;
}

static bool vk_is_empty(const vk_block* b) { return b->count == 1 && b->holes[0].size == b->size; }
static void vk_give(vk_block* b, VkDeviceSize at, VkDeviceSize size) {
    size_t i = 0;
    while (i < b->count && b->holes[i].at < at) i++;
    bool joins_last = i && b->holes[i - 1].at + b->holes[i - 1].size == at, joins_next = i < b->count && at + size == b->holes[i].at;
    if (joins_last) {
        b->holes[i - 1].size += size;
        if (joins_next) { b->holes[i - 1].size += b->holes[i].size; memmove(b->holes + i, b->holes + i + 1, (--b->count - i) * sizeof *b->holes); }
    } else if (joins_next) b->holes[i] = (vk_span){ at, size + b->holes[i].size };
    else vk_hole(b, i, (vk_span){ at, size });
    if (!vk_is_empty(b)) return;
    /* One that is empty stays for what comes next. */
    bool goes = b->size != VK_BLOCK;
    size_t own = 0;
    for (size_t k = 0; k < vk_block_count; k++) if (vk_blocks[k] == b) own = k; else goes |= vk_blocks[k]->type == b->type && vk_is_empty(vk_blocks[k]);
    if (!goes) return;
    vk.FreeMemory(vk_device, b->memory, NULL);
    free(b->holes);
    free(b);
    vk_blocks[own] = vk_blocks[--vk_block_count];
}

/* What a shader reads: `is_texture` is one texture, else a page and the shapes. With the lock. */
static VkDescriptorSet vk_new_set(bool is_texture) {
    if (is_texture && vk_free_count) return vk_free_sets[--vk_free_count];
    if (!vk_set_left[is_texture]) {
        int most = is_texture ? 256 : 8;
        VkDescriptorPoolSize sizes[] = { { is_texture ? VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE : VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, (uint32_t)(is_texture ? most : 2 * most) }, { VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC, (uint32_t)most }, { VK_DESCRIPTOR_TYPE_SAMPLER, (uint32_t)(3 * most) } };
        vk_pools = kw_grown(vk_pools, vk_pool_count, &vk_pool_room, sizeof *vk_pools);
        VK_MUST(CreateDescriptorPool, (vk_device, &(VkDescriptorPoolCreateInfo){ .sType = VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = (uint32_t)most, .poolSizeCount = is_texture ? 1 : 3, .pPoolSizes = sizes }, NULL, &vk_pools[vk_pool_count]));
        vk_set_pool[is_texture] = vk_pools[vk_pool_count++];
        vk_set_left[is_texture] = most;
    }
    vk_set_left[is_texture]--;
    VkDescriptorSet set;
    VK_MUST(AllocateDescriptorSets, (vk_device, &(VkDescriptorSetAllocateInfo){ .sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = vk_set_pool[is_texture], .descriptorSetCount = 1, .pSetLayouts = is_texture ? &vk_texture_layout : &vk_data_layout }, &set));
    return set;
}

/* ---- What is given to the GPU, and what is done when it has done that. All with the lock. */
static VkCommandPool vk_new_pool(VkCommandBuffer* commands) {
    VkCommandPool pool;
    VK_MUST(CreateCommandPool, (vk_device, &(VkCommandPoolCreateInfo){ .sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .flags = VK_COMMAND_POOL_CREATE_TRANSIENT_BIT, .queueFamilyIndex = vk_family }, NULL, &pool));
    VK_MUST(AllocateCommandBuffers, (vk_device, &(VkCommandBufferAllocateInfo){ .sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = pool, .level = VK_COMMAND_BUFFER_LEVEL_PRIMARY, .commandBufferCount = 1 }, commands));
    return pool;
}
static void vk_write(VkCommandPool pool, VkCommandBuffer commands) {
    VK_MUST(ResetCommandPool, (vk_device, pool, 0));
    VK_MUST(BeginCommandBuffer, (commands, &(VkCommandBufferBeginInfo){ .sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT }));
}

static void vk_texture_end(gpu_texture* t) {
    if (t->frame) vk.DestroyFramebuffer(vk_device, t->frame, NULL);
    vk.DestroyImageView(vk_device, t->view, NULL);
    if (t->is_screen) return;           /* the image is of the swapchain */
    vk.DestroyImage(vk_device, t->image, NULL);
    vk_give(t->block, t->at, t->size);
    vk_free_sets = kw_grown(vk_free_sets, vk_free_count, &vk_free_room, sizeof *vk_free_sets);
    vk_free_sets[vk_free_count++] = t->set;
    free(t);
}
static void vk_screen_end(vk_screen* s) {
    for (uint32_t i = 0; i < s->count; i++) { vk_texture_end(&s->images[i]); vk.DestroySemaphore(vk_device, s->drawn[i], NULL); }
    vk.DestroySwapchainKHR(vk_device, s->chain, NULL);
    free(s->images);
    free(s->drawn);
}

/* Everything up to `number` is done. */
static void vk_is_done(uint64_t number) {
    if (number <= vk_done) return;
    vk_done = number;
    for (gpu_texture** at = &vk_garbage; *at;) {
        gpu_texture* t = *at;
        if (t->gone > vk_done) { at = &t->next; continue; }
        *at = t->next;
        vk_texture_end(t);
    }
    for (size_t i = vk_old_count; i-- > 0;) if (vk_old_screens[i].gone <= vk_done) {
        vk_screen_end(&vk_old_screens[i]);
        vk_old_screens[i] = vk_old_screens[--vk_old_count];
    }
    /* Four pieces stay for the next pictures. */
    for (size_t i = vk_piece_count; i-- > 0;) if (!vk_pieces[i].writers && vk_pieces[i].number <= vk_done) {
        vk_pieces[i].used = 0;
        if (vk_piece_count <= 4) continue;
        vk_buffer_free(&vk_pieces[i].memory);
        vk_pieces[i] = vk_pieces[--vk_piece_count];
    }
}
static void vk_look(void) {
    uint64_t done = vk_done;
    for (size_t i = 0; i < vk_batch_count; i++) if (vk_batches[i]->number > done && vk.GetFenceStatus(vk_device, vk_batches[i]->fence) == VK_SUCCESS) done = vk_batches[i]->number;
    vk_is_done(done);
}
/* Waits without the lock, which others need. */
static void vk_wait(uint64_t number) {
    if (number > vk_done) vk_look();
    while (number > vk_done) {
        vk_batch* b = NULL;
        for (size_t i = 0; i < vk_batch_count; i++) if (vk_batches[i]->number == number) b = vk_batches[i];
        b->waits++;
        pthread_mutex_unlock(&vk_lock);
        VK_MUST(WaitForFences, (vk_device, 1, &b->fence, 1, UINT64_MAX));
        pthread_mutex_lock(&vk_lock);
        b->waits--;
        vk_is_done(number);
    }
}

static vk_batch* vk_new_batch(void) {
    vk_look();
    for (size_t i = 0; i < vk_batch_count; i++) if (vk_batches[i]->number <= vk_done && !vk_batches[i]->waits) return vk_batches[i];
    vk_batches = kw_grown(vk_batches, vk_batch_count, &vk_batch_room, sizeof *vk_batches);
    vk_batch* b = vk_batches[vk_batch_count++] = calloc(1, sizeof *b);
    if (!b) abort();
    b->pool = vk_new_pool(&b->commands);
    VK_MUST(CreateFence, (vk_device, &(VkFenceCreateInfo){ .sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO }, NULL, &b->fence));
    return b;
}
/* Where to write what has to be done before the next frame. It has the number `vk_sent + 1`. */
static VkCommandBuffer vk_before(void) {
    if (!vk_now) { vk_now = vk_new_batch(); vk_write(vk_now->pool, vk_now->commands); }
    return vk_now->commands;
}

static VkImageMemoryBarrier vk_change(const gpu_texture* t, int level, int levels, VkImageLayout from, VkImageLayout to, VkFlags was, VkFlags will) {
    return (VkImageMemoryBarrier){
        .sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = was, .dstAccessMask = will, .oldLayout = from, .newLayout = to, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
        .image = t->image, .subresourceRange = { VK_IMAGE_ASPECT_COLOR_BIT, (uint32_t)level, (uint32_t)levels, 0, 1 }
    };
}
static void vk_barrier(VkCommandBuffer c, VkFlags from, VkFlags to, uint32_t count, const VkImageMemoryBarrier* all) { if (count) vk.CmdPipelineBarrier(c, from, to, 0, 0, NULL, 0, NULL, count, all); }
/* Between commands, a texture is always ready to be read by a shader. */
#define VK_READABLE VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL
#define VK_READERS (VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT | VK_PIPELINE_STAGE_TRANSFER_BIT)

/* All textures that were filled can be read from here on. */
static void vk_fill_end(void) {
    VkImageMemoryBarrier some[32];
    for (size_t i = 0; i < vk_filled_count;) {
        uint32_t n = 0;
        while (n < 32 && i < vk_filled_count) some[n++] = vk_change(vk_filled[i++], 0, 1, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_READABLE, VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT);
        vk_barrier(vk_now->commands, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_READERS, n, some);
    }
    vk_filled_count = 0;
}

/* Gives the GPU what was written before, and then `commands`, if there are any. Returns their number. */
static uint64_t vk_send(VkCommandBuffer commands, VkSemaphore wait, VkSemaphore signal) {
    VkCommandBuffer all[2];
    uint32_t count = 0;
    vk_batch* b = vk_now;
    if (b) { vk_fill_end(); VK_MUST(EndCommandBuffer, (b->commands)); all[count++] = b->commands; }
    else b = vk_new_batch();
    vk_now = NULL;
    if (commands) all[count++] = commands;
    VkFlags stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
    VK_MUST(ResetFences, (vk_device, 1, &b->fence));
    VK_MUST(QueueSubmit, (vk_queue, 1, &(VkSubmitInfo){ .sType = VK_STRUCTURE_TYPE_SUBMIT_INFO, .waitSemaphoreCount = wait ? 1 : 0, .pWaitSemaphores = &wait, .pWaitDstStageMask = &stage, .commandBufferCount = count, .pCommandBuffers = all, .signalSemaphoreCount = signal ? 1 : 0, .pSignalSemaphores = &signal }, b->fence));
    return b->number = ++vk_sent;
}

/* ---- Textures. */
static const struct { VkFormat format; int bytes; } vk_formats[] = { { VK_FORMAT_B8G8R8A8_UNORM, 4 }, { VK_FORMAT_R16G16B16A16_SFLOAT, 8 }, { VK_FORMAT_R8_UNORM, 1 } };

static void vk_look_at(gpu_texture* t, VkFormat format, VkRenderPass pass) {
    VK_MUST(CreateImageView, (vk_device, &(VkImageViewCreateInfo){ .sType = VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = t->image, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = format, .subresourceRange = { VK_IMAGE_ASPECT_COLOR_BIT, 0, (uint32_t)t->levels, 0, 1 } }, NULL, &t->view));
    if (pass) VK_MUST(CreateFramebuffer, (vk_device, &(VkFramebufferCreateInfo){ .sType = VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO, .renderPass = pass, .attachmentCount = 1, .pAttachments = &t->view, .width = (uint32_t)t->w, .height = (uint32_t)t->h, .layers = 1 }, NULL, &t->frame));
}

/* A target has no smaller ones: nobody asks for both. */
static gpu_texture* gpu_texture_new(int w, int h, int format, int use) {
    static uint64_t numbers;
    if (w < 1 || h < 1 || w > vk_most_side || h > vk_most_side) return NULL;
    gpu_texture* t = calloc(1, sizeof *t);
    if (!t) return NULL;
    *t = (gpu_texture){ .w = w, .h = h, .format = format, .levels = 1, .is_new = true };
    if (use & GPU_MIPS && !(use & GPU_TARGET)) while ((w | h) >> t->levels) t->levels++;
    VkFlags usage = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT;
    if (use & GPU_TARGET) usage |= VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT;
    if (use & GPU_READ || t->levels > 1) usage |= VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
    VkImageCreateInfo how = {
        .sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = vk_formats[format].format, .extent = { (uint32_t)w, (uint32_t)h, 1 }, .mipLevels = (uint32_t)t->levels, .arrayLayers = 1,
        .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = VK_IMAGE_TILING_OPTIMAL, .usage = usage, .initialLayout = VK_IMAGE_LAYOUT_UNDEFINED
    };
    if (vk.CreateImage(vk_device, &how, NULL, &t->image) < 0) { free(t); return NULL; }
    VkMemoryRequirements needs;
    vk.GetImageMemoryRequirements(vk_device, t->image, &needs);
    t->size = needs.size;
    pthread_mutex_lock(&vk_lock);
    vk_look();
    bool is = vk_take(t, &needs);
    if (is) {
        t->set = vk_new_set(true);
        t->number = ++numbers;
        t->next = vk_alive;
        if (vk_alive) vk_alive->before = t;
        vk_alive = t;
    }
    pthread_mutex_unlock(&vk_lock);
    if (!is) { vk.DestroyImage(vk_device, t->image, NULL); free(t); return NULL; }
    VK_MUST(BindImageMemory, (vk_device, t->image, t->block->memory, t->at));
    vk_look_at(t, vk_formats[format].format, use & GPU_TARGET && format < VK_SCREEN ? vk_passes[format][0] : 0);
    vk.UpdateDescriptorSets(vk_device, 1, &(VkWriteDescriptorSet){ .sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = t->set, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, .pImageInfo = &(VkDescriptorImageInfo){ .imageView = t->view, .imageLayout = VK_READABLE } }, 0, NULL);
    return t;
}

static void gpu_texture_free(gpu_texture* t) {
    if (!t) return;
    pthread_mutex_lock(&vk_lock);
    if (t->next) t->next->before = t->before;
    if (t->before) t->before->next = t->next; else vk_alive = t->next;
    /* What is written now may use it. For a frame, only `gpu_end` knows the number. */
    t->gone = vk_is_drawing ? UINT64_MAX : vk_sent + (vk_now != NULL);
    vk_look();
    if (t->gone <= vk_done) vk_texture_end(t);
    else { t->next = vk_garbage; vk_garbage = t; }
    pthread_mutex_unlock(&vk_lock);
}

/* From here to `vk_fill_end` the texture can be written at this place. With the lock. */
static VkCommandBuffer vk_fill_begin(gpu_texture* t, int x, int y, int w, int h, bool is_all) {
    VkCommandBuffer c = vk_before();
    VkFlags write = VK_ACCESS_TRANSFER_WRITE_BIT;
    bool waits = false;
    if (t->filled != vk_sent + 1) {
        VkImageMemoryBarrier b = vk_change(t, 0, 1, t->is_new ? VK_IMAGE_LAYOUT_UNDEFINED : VK_READABLE, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 0, write);
        vk_barrier(c, VK_READERS, VK_PIPELINE_STAGE_TRANSFER_BIT, 1, &b);
        if (t->is_new && !is_all) {
            VkImageSubresourceRange level = { VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1 };
            vk.CmdClearColorImage(c, t->image, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, &(VkClearColorValue){ { 0, 0, 0, 0 } }, 1, &level);
            waits = true;
        }
        t->is_new = false;
        t->filled = vk_sent + 1;
        t->row = t->right = t->bottom = 0;
        vk_filled = kw_grown(vk_filled, vk_filled_count, &vk_filled_room, sizeof *vk_filled);
        vk_filled[vk_filled_count++] = t;
    }
    /* Letters come from left to right, in rows from top to bottom. As long as they do, no two are at the same place,
       and none has to wait for another. */
    if (y >= t->bottom) { t->row = y; t->right = x + w; t->bottom = y + h; }
    else if (y == t->row && x >= t->right) { t->right = x + w; if (y + h > t->bottom) t->bottom = y + h; }
    else { waits = true; t->row = y; t->right = x + w; t->bottom = y + h; }
    if (waits) {
        VkImageMemoryBarrier b = vk_change(t, 0, 1, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, write, write);
        vk_barrier(c, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 1, &b);
    }
    return c;
}

/* Each level from the one before. The first one was just filled. With the lock. */
static void vk_make_smaller(gpu_texture* t) {
    VkCommandBuffer c = vk_before();
    int w = t->w, h = t->h;
    for (int i = 1; i < t->levels; i++) {
        VkImageMemoryBarrier b[2] = {
            vk_change(t, i - 1, 1, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_TRANSFER_READ_BIT),
            vk_change(t, i, 1, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 0, VK_ACCESS_TRANSFER_WRITE_BIT)
        };
        vk_barrier(c, VK_READERS, VK_PIPELINE_STAGE_TRANSFER_BIT, 2, b);
        int less_w = w > 1 ? w / 2 : 1, less_h = h > 1 ? h / 2 : 1;
        VkImageBlit blit = { { VK_IMAGE_ASPECT_COLOR_BIT, (uint32_t)i - 1, 0, 1 }, { { 0, 0, 0 }, { w, h, 1 } }, { VK_IMAGE_ASPECT_COLOR_BIT, (uint32_t)i, 0, 1 }, { { 0, 0, 0 }, { less_w, less_h, 1 } } };
        vk.CmdBlitImage(c, t->image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, t->image, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &blit, VK_FILTER_LINEAR);
        w = less_w;
        h = less_h;
    }
    VkImageMemoryBarrier b[2] = {
        vk_change(t, 0, t->levels - 1, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_READABLE, 0, VK_ACCESS_SHADER_READ_BIT),
        vk_change(t, t->levels - 1, 1, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_READABLE, VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT)
    };
    vk_barrier(c, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_READERS, 2, b);
    /* So `vk_fill_end` has nothing to do for it. */
    for (size_t i = 0; i < vk_filled_count; i++) if (vk_filled[i] == t) vk_filled[i] = vk_filled[--vk_filled_count];
    t->filled = 0;
}

/* Room in a piece, for one more writer. If there is too much on the way, it waits for the GPU. With the lock. */
static size_t vk_piece_for(VkDeviceSize size) {
    for (;;) {
        for (size_t i = 0; i < vk_piece_count; i++) if (vk_pieces[i].memory.size - vk_pieces[i].used >= size) { vk_pieces[i].writers++; return i; }
        vk_look();
        uint64_t first = UINT64_MAX;
        bool has_room = false;
        for (size_t i = 0; i < vk_piece_count; i++) {
            has_room |= !vk_pieces[i].used;
            if (!vk_pieces[i].writers && vk_pieces[i].number < first) first = vk_pieces[i].number;
        }
        if (has_room) continue;
        if (vk_piece_count < VK_MOST_PIECES || first == UINT64_MAX) {
            vk_pieces = kw_grown(vk_pieces, vk_piece_count, &vk_piece_room, sizeof *vk_pieces);
            vk_pieces[vk_piece_count++] = (vk_piece){ .memory = vk_buffer(VK_PIECE, VK_BUFFER_USAGE_TRANSFER_SRC_BIT, 0) };
            continue;
        }
        if (first > vk_sent) vk_send(0, 0, 0);
        vk_wait(first);
    }
}

static void gpu_texture_fill(gpu_texture* t, int x, int y, int w, int h, const void* pixels, size_t bytes_per_row) {
    if (w < 1 || h < 1) return;
    size_t each = (size_t)vk_formats[t->format].bytes, row = (size_t)w * each;
    bool is_all = !x && !y && w == t->w && h == t->h;
    const uint8_t* from = pixels;
    for (int done = 0; done < h;) {
        int most = (int)(VK_PIECE / row), n = h - done < most ? h - done : most;
        size_t size = ((size_t)n * row + 15) / 16 * 16;
        pthread_mutex_lock(&vk_lock);
        size_t i = vk_piece_for(size);
        VkBuffer buffer = vk_pieces[i].memory.buffer;
        VkDeviceSize at = vk_pieces[i].used;
        uint8_t* to = vk_pieces[i].memory.at + at;
        vk_pieces[i].used += size;
        pthread_mutex_unlock(&vk_lock);
        if (row == bytes_per_row) memcpy(to, from, (size_t)n * row);
        else for (int k = 0; k < n; k++) memcpy(to + (size_t)k * row, from + (size_t)k * bytes_per_row, row);
        pthread_mutex_lock(&vk_lock);
        VkCommandBuffer c = vk_fill_begin(t, x, y + done, w, n, is_all);
        vk.CmdCopyBufferToImage(c, buffer, t->image, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &(VkBufferImageCopy){ .bufferOffset = at, .imageSubresource = { VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1 }, .imageOffset = { x, y + done, 0 }, .imageExtent = { (uint32_t)w, (uint32_t)n, 1 } });
        /* Pieces may have moved, but one that is written to stays. */
        for (i = 0; vk_pieces[i].memory.buffer != buffer;) i++;
        vk_pieces[i].writers--;
        vk_pieces[i].number = vk_sent + 1;
        done += n;
        from += (size_t)n * bytes_per_row;
        if (done == h && t->levels > 1) vk_make_smaller(t);
        pthread_mutex_unlock(&vk_lock);
    }
}

static void gpu_texture_read(gpu_texture* t, void* pixels, size_t bytes_per_row) {
    size_t row = (size_t)t->w * (size_t)vk_formats[t->format].bytes, size = row * (size_t)t->h;
    pthread_mutex_lock(&vk_reading);
    if (vk_back.size < size) { vk_buffer_free(&vk_back); vk_back = vk_buffer(size, VK_BUFFER_USAGE_TRANSFER_DST_BIT, VK_MEMORY_PROPERTY_HOST_CACHED_BIT); }
    pthread_mutex_lock(&vk_lock);
    VkCommandBuffer c = vk_before();
    vk_fill_end();
    VkImageMemoryBarrier b = vk_change(t, 0, 1, VK_READABLE, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, 0, VK_ACCESS_TRANSFER_READ_BIT);
    vk_barrier(c, VK_READERS, VK_PIPELINE_STAGE_TRANSFER_BIT, 1, &b);
    vk.CmdCopyImageToBuffer(c, t->image, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, vk_back.buffer, 1, &(VkBufferImageCopy){ .imageSubresource = { VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1 }, .imageExtent = { (uint32_t)t->w, (uint32_t)t->h, 1 } });
    b = vk_change(t, 0, 1, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_READABLE, 0, VK_ACCESS_SHADER_READ_BIT);
    vk_barrier(c, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_READERS, 1, &b);
    VkBufferMemoryBarrier seen = { .sType = VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .buffer = vk_back.buffer, .size = size };
    vk.CmdPipelineBarrier(c, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 0, NULL, 1, &seen, 0, NULL);
    vk_wait(vk_send(0, 0, 0));
    pthread_mutex_unlock(&vk_lock);
    for (int y = 0; y < t->h; y++) memcpy((uint8_t*)pixels + (size_t)y * bytes_per_row, vk_back.at + (size_t)y * row, row);
    pthread_mutex_unlock(&vk_reading);
}

static int gpu_texture_width(const gpu_texture* t) { return t->w; }
static int gpu_texture_height(const gpu_texture* t) { return t->h; }
static int gpu_texture_format(const gpu_texture* t) { return t->format; }
static size_t gpu_texture_bytes(const gpu_texture* t) { return (size_t)t->size; }
static uint64_t gpu_texture_number(const gpu_texture* t) { return t->number; }

/* ---- Pipelines and passes. */
static VkShaderModule vk_shader(const uint32_t* words, size_t size) {
    VkShaderModule m;
    VK_MUST(CreateShaderModule, (vk_device, &(VkShaderModuleCreateInfo){ .sType = VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = size, .pCode = words }, NULL, &m));
    return m;
}
static VkPipeline vk_pipeline(int kind, int format) {
#define VK_WORDS(name) kw_spv_##name, sizeof kw_spv_##name
    VkShaderModule vertex = kind == VK_SHAPES || kind == VK_RARE ? vk_shader(VK_WORDS(shapes_vert)) : vk_shader(VK_WORDS(put_vert));
    VkShaderModule fragment = kind == VK_SHAPES ? vk_shader(VK_WORDS(shapes_frag)) : kind == VK_RARE ? vk_shader(VK_WORDS(shapes_rare)) : kind == VK_LAYER || kind == VK_BRIGHTEN || kind == VK_ADD ? vk_shader(VK_WORDS(put_frag)) : kind == VK_BLEND ? vk_shader(VK_WORDS(blend)) : kind == VK_CUT ? vk_shader(VK_WORDS(put_cut)) : kind == VK_GLASS ? vk_shader(VK_WORDS(glass))
                            : kind == VK_GLASS_COVER ? vk_shader(VK_WORDS(glass_cover)) : kind == VK_GLASS_COLOR ? vk_shader(VK_WORDS(glass_color)) : vk_shader(VK_WORDS(pass));
#undef VK_WORDS
    VkPipelineShaderStageCreateInfo stages[2] = {
        { .sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_VERTEX_BIT, .module = vertex, .pName = "main" },
        { .sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_FRAGMENT_BIT, .module = fragment, .pName = "main" }
    };
    /* Colors are times their alpha. How much of what is behind stays: */
    VkBlendFactor from = kind == VK_GLASS_COVER ? VK_BLEND_FACTOR_ZERO : VK_BLEND_FACTOR_ONE;
    VkBlendFactor color = kind == VK_GLASS ? VK_BLEND_FACTOR_ONE_MINUS_SRC1_COLOR : kind == VK_GLASS_COLOR || kind == VK_ADD ? VK_BLEND_FACTOR_ONE : kind == VK_BRIGHTEN ? VK_BLEND_FACTOR_ONE_MINUS_SRC_COLOR : VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA;
    VkBlendFactor alpha = kind == VK_GLASS ? VK_BLEND_FACTOR_ONE_MINUS_SRC1_ALPHA : kind == VK_BRIGHTEN ? VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA : color;
    VkPipelineColorBlendAttachmentState blend = { kind != VK_PASS && kind != VK_BLEND, from, color, VK_BLEND_OP_ADD, from, alpha, VK_BLEND_OP_ADD, 15 };
    VkDynamicState moves[2] = { VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR };
    VkGraphicsPipelineCreateInfo how = {
        .sType = VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .stageCount = 2, .pStages = stages, .layout = vk_layout, .renderPass = vk_passes[format][0],
        .pVertexInputState = &(VkPipelineVertexInputStateCreateInfo){ .sType = VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO },
        .pInputAssemblyState = &(VkPipelineInputAssemblyStateCreateInfo){ .sType = VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP },
        .pViewportState = &(VkPipelineViewportStateCreateInfo){ .sType = VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .scissorCount = 1 },
        .pRasterizationState = &(VkPipelineRasterizationStateCreateInfo){ .sType = VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .lineWidth = 1 },
        .pMultisampleState = &(VkPipelineMultisampleStateCreateInfo){ .sType = VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = VK_SAMPLE_COUNT_1_BIT },
        .pColorBlendState = &(VkPipelineColorBlendStateCreateInfo){ .sType = VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = 1, .pAttachments = &blend },
        .pDynamicState = &(VkPipelineDynamicStateCreateInfo){ .sType = VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, .dynamicStateCount = 2, .pDynamicStates = moves }
    };
    VkPipeline p;
    VK_MUST(CreateGraphicsPipelines, (vk_device, 0, 1, &how, NULL, &p));
    vk.DestroyShaderModule(vk_device, vertex, NULL);
    vk.DestroyShaderModule(vk_device, fragment, NULL);
    return p;
}

/* One that clears what it draws into, or keeps that. */
static VkRenderPass vk_new_pass(VkFormat format, bool is_screen, bool keeps) {
    /* An image of the window stays as it is until `gpu_end`: nobody reads it before. */
    VkImageLayout between = is_screen ? VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL : VK_READABLE;
    VkAttachmentDescription of = {
        .format = format, .samples = VK_SAMPLE_COUNT_1_BIT, .loadOp = keeps ? VK_ATTACHMENT_LOAD_OP_LOAD : VK_ATTACHMENT_LOAD_OP_CLEAR, .storeOp = VK_ATTACHMENT_STORE_OP_STORE,
        .stencilLoadOp = VK_ATTACHMENT_LOAD_OP_DONT_CARE, .stencilStoreOp = VK_ATTACHMENT_STORE_OP_DONT_CARE, .initialLayout = keeps ? between : VK_IMAGE_LAYOUT_UNDEFINED, .finalLayout = between
    };
    VkFlags draw = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, both = VK_ACCESS_COLOR_ATTACHMENT_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
    VkSubpassDependency waits[2] = {
        { VK_SUBPASS_EXTERNAL, 0, VK_READERS | draw, draw, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, both, 0 },
        { 0, VK_SUBPASS_EXTERNAL, draw, VK_READERS | draw, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_TRANSFER_READ_BIT | both, 0 }
    };
    VkAttachmentReference color = { 0, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL };
    VkSubpassDescription one = { .pipelineBindPoint = VK_PIPELINE_BIND_POINT_GRAPHICS, .colorAttachmentCount = 1, .pColorAttachments = &color };
    VkRenderPass p;
    VK_MUST(CreateRenderPass, (vk_device, &(VkRenderPassCreateInfo){ .sType = VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO, .attachmentCount = 1, .pAttachments = &of, .subpassCount = 1, .pSubpasses = &one, .dependencyCount = 2, .pDependencies = waits }, NULL, &p));
    return p;
}

/* ---- Opening. */
static bool vk_has_in(const char* text, const char* part) {
    for (; *text; text++) {
        size_t i = 0;
        while (part[i] && text[i] && (text[i] | 32) == (part[i] | 32)) i++;
        if (!part[i]) return true;
    }
    return !*part;
}

/* The queue of this card that can draw, and show what it drew, or -1. */
static int vk_family_of(VkPhysicalDevice card, uint64_t* time_mask) {
    if (vk_surface) {
        uint32_t n = 0;
        bool has = false;
        VK_MUST(EnumerateDeviceExtensionProperties, (card, NULL, &n, NULL));
        VkExtensionProperties* all = calloc(n + 1, sizeof *all);
        if (!all) abort();
        VK_MUST(EnumerateDeviceExtensionProperties, (card, NULL, &n, all));
        for (uint32_t i = 0; i < n; i++) has |= !strcmp(all[i].extensionName, "VK_KHR_swapchain");
        free(all);
        if (!has) return -1;
    }
    VkQueueFamilyProperties f[16];
    uint32_t n = 16;
    vk.GetPhysicalDeviceQueueFamilyProperties(card, &n, f);
    for (uint32_t i = 0; i < n; i++) {
        VkBool32 shows = 1;
        if (vk_surface) VK_MUST(GetPhysicalDeviceSurfaceSupportKHR, (card, i, vk_surface, &shows));
        if (!(f[i].queueFlags & VK_QUEUE_GRAPHICS_BIT) || !f[i].queueCount || !shows) continue;
        *time_mask = f[i].timestampValidBits > 63 ? UINT64_MAX : (1ull << f[i].timestampValidBits) - 1;
        return (int)i;
    }
    return -1;
}

/* The first that is no CPU: the system puts the one that has the screen first. `KRAIT_VULKAN_DEVICE` is a part of the name of another one. */
static void vk_choose(void) {
    VkPhysicalDevice cards[16];
    uint32_t n = 16;
    VK_MUST(EnumeratePhysicalDevices, (vk_instance, &n, cards));
    const char* wish = getenv("KRAIT_VULKAN_DEVICE");
    int best = -1;
    VkPhysicalDeviceProperties p, chosen = { 0 };
    for (uint32_t i = 0; i < n; i++) {
        vk.GetPhysicalDeviceProperties(cards[i], &p);
        uint64_t mask = 0;
        int family = vk_family_of(cards[i], &mask);
        int worth = p.deviceType == VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU || p.deviceType == VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU ? 2 : p.deviceType != VK_PHYSICAL_DEVICE_TYPE_CPU;
        if (family < 0 || worth <= best || (wish && !vk_has_in(p.deviceName, wish))) continue;
        best = worth;
        chosen = p;
        vk_card = cards[i];
        vk_family = (uint32_t)family;
        vk_tick_mask = mask;
    }
    if (best >= 0) {
        vk_most_side = (int)chosen.limits.maxImageDimension2D;
        VkDeviceSize step = chosen.limits.minUniformBufferOffsetAlignment;
        vk_put_size = (sizeof(kw_put) + step - 1) / step * step;
        vk_tick = getenv("KRAIT_UI_TIMES") && vk_tick_mask ? (double)chosen.limits.timestampPeriod / 1e9 : 0;
        return;
    }
    if (wish && n) {
        fprintf(stderr, "error: KRAIT_VULKAN_DEVICE is `%s`, but the graphics cards that can show windows are:", wish);
        for (uint32_t i = 0; i < n; i++) { uint64_t mask; vk.GetPhysicalDeviceProperties(cards[i], &p); if (vk_family_of(cards[i], &mask) >= 0) fprintf(stderr, " `%s`", p.deviceName); }
        fprintf(stderr, "\n");
    } else fprintf(stderr, "error: a window needs a graphics card with Vulkan, and no driver for one can show windows here; install one with `apt install mesa-vulkan-drivers`, `dnf install mesa-vulkan-drivers` or that of the maker of the card\n");
    exit(2);
}

/* What the window can show, and how. */
static void vk_choose_screen(bool is_told) {
    VkSurfaceFormatKHR formats[64];
    uint32_t n = 64;
    VK_MUST(GetPhysicalDeviceSurfaceFormatsKHR, (vk_card, vk_surface, &n, formats));
    /* Never one with SRGB in its name: colors are blended as they are. */
    bool has = n == 1 && formats[0].format == VK_FORMAT_UNDEFINED;
    for (uint32_t i = 0; i < n; i++) has |= formats[i].format == VK_FORMAT_B8G8R8A8_UNORM && formats[i].colorSpace == VK_COLOR_SPACE_SRGB_NONLINEAR_KHR;
    if (!has) { fprintf(stderr, "error: the window cannot draw: the screen does not take colors as BGRA with 8 bits\n"); exit(2); }
    /* With FIFO, Mesa waits for the last frame to be seen, which for a hidden window can be for ever. If the system says when a
       frame is there, the window asks that when to draw, and so MAILBOX draws nothing in vain. If not, FIFO has to wait. */
    vk_mode = VK_PRESENT_MODE_FIFO_KHR;
    VkPresentModeKHR modes[16];
    n = 16;
    VK_MUST(GetPhysicalDeviceSurfacePresentModesKHR, (vk_card, vk_surface, &n, modes));
    for (uint32_t i = 0; i < n; i++) if (is_told && modes[i] == VK_PRESENT_MODE_MAILBOX_KHR) vk_mode = VK_PRESENT_MODE_MAILBOX_KHR;
}

static void vk_page_new(vk_frame* f);
static void vk_open(void* display, void* surface, unsigned long window, bool is_told) {
    bool is_wayland = surface != NULL, is_x11 = window != 0;
    void* lib = dlopen("libvulkan.so.1", RTLD_NOW | RTLD_LOCAL);
    PFN_vkVoidFunction (*get)(VkInstance, const char*) = NULL;
    if (lib) *(void**)(void*)&get = dlsym(lib, "vkGetInstanceProcAddr");
    if (!get) {
        fprintf(stderr, "error: a window needs Vulkan, but there is no libvulkan.so.1; install it with `apt install libvulkan1 mesa-vulkan-drivers` or `dnf install vulkan-loader mesa-vulkan-drivers`\n");
        exit(2);
    }
#define VK_LOAD(ret, name, args) vk.name = (ret (*) args)get(vk_instance, "vk" #name); if (!vk.name) vk_fail("vk" #name, 0);
    VK_FIRST(VK_LOAD)
    const char* names[2] = { "VK_KHR_surface", is_wayland ? "VK_KHR_wayland_surface" : "VK_KHR_xlib_surface" };
    VkApplicationInfo app = { .sType = VK_STRUCTURE_TYPE_APPLICATION_INFO, .pEngineName = "krait", .apiVersion = 1u << 22 };
    VkResult r = vk.CreateInstance(&(VkInstanceCreateInfo){ .sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &app, .enabledExtensionCount = is_wayland || is_x11 ? 2 : 0, .ppEnabledExtensionNames = names }, NULL, &vk_instance);
    if (r == VK_ERROR_INCOMPATIBLE_DRIVER || r == VK_ERROR_EXTENSION_NOT_PRESENT) {
        fprintf(stderr, "error: a window needs a graphics card with Vulkan, but there is no driver for one that can show windows; install one with `apt install mesa-vulkan-drivers`, `dnf install mesa-vulkan-drivers` or that of the maker of the card\n");
        exit(2);
    }
    if (r < 0) vk_fail("vkCreateInstance", r);
    VK_OF_INSTANCE(VK_LOAD)
    if (is_wayland || is_x11) { VK_OF_SURFACE(VK_LOAD) }
    if (is_wayland) {
        VK_OF_WAYLAND(VK_LOAD)
        VK_MUST(CreateWaylandSurfaceKHR, (vk_instance, &(VkWaylandSurfaceCreateInfoKHR){ .sType = VK_STRUCTURE_TYPE_WAYLAND_SURFACE_CREATE_INFO_KHR, .display = display, .surface = surface }, NULL, &vk_surface));
    } else if (is_x11) {
        VK_OF_XLIB(VK_LOAD)
        VK_MUST(CreateXlibSurfaceKHR, (vk_instance, &(VkXlibSurfaceCreateInfoKHR){ .sType = VK_STRUCTURE_TYPE_XLIB_SURFACE_CREATE_INFO_KHR, .dpy = display, .window = window }, NULL, &vk_surface));
    }
#undef VK_LOAD
    vk_choose();
    VkPhysicalDeviceFeatures can, wants = { 0 };
    vk.GetPhysicalDeviceFeatures(vk_card, &can);
    wants.dualSrcBlend = can.dualSrcBlend;
    vk_has_dual = can.dualSrcBlend;
    vk.GetPhysicalDeviceMemoryProperties(vk_card, &vk_kinds);
    const char* chain = "VK_KHR_swapchain";
    VkDeviceQueueCreateInfo queue = { .sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueFamilyIndex = vk_family, .queueCount = 1, .pQueuePriorities = &(float){ 1 } };
    VK_MUST(CreateDevice, (vk_card, &(VkDeviceCreateInfo){ .sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &queue, .enabledExtensionCount = vk_surface ? 1 : 0, .ppEnabledExtensionNames = &chain, .pEnabledFeatures = &wants }, NULL, &vk_device));
#define VK_LOAD(ret, name, args) vk.name = (ret (*) args)vk.GetDeviceProcAddr(vk_device, "vk" #name); if (!vk.name) vk_fail("vk" #name, 0);
    VK_OF_DEVICE(VK_LOAD)
    if (vk_surface) { VK_OF_SWAPCHAIN(VK_LOAD) vk_choose_screen(is_told); }
#undef VK_LOAD
    vk.GetDeviceQueue(vk_device, vk_family, 0, &vk_queue);

    for (int i = 0; i < 4; i++) {
        vk_passes[i / 2][i % 2] = vk_new_pass(vk_formats[i / 2].format, false, i % 2);
        if (vk_surface && i < 2) vk_passes[VK_SCREEN][i] = vk_new_pass(VK_FORMAT_B8G8R8A8_UNORM, true, i);
    }
    /* As in shapes.frag and put_frag.glsl: letters as they are, layers a bit between, photos also between two levels. */
    for (int i = 0; i < 3; i++) {
        VkFilter filter = i ? VK_FILTER_LINEAR : VK_FILTER_NEAREST;
        VkSamplerAddressMode edge = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
        VK_MUST(CreateSampler, (vk_device, &(VkSamplerCreateInfo){ .sType = VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .magFilter = filter, .minFilter = filter, .mipmapMode = i == 2 ? VK_SAMPLER_MIPMAP_MODE_LINEAR : VK_SAMPLER_MIPMAP_MODE_NEAREST, .addressModeU = edge, .addressModeV = edge, .addressModeW = edge, .maxLod = i == 2 ? 1000 : 0 }, NULL, &vk_samplers[i]));
    }
    VkFlags pixel = VK_SHADER_STAGE_FRAGMENT_BIT, both = VK_SHADER_STAGE_VERTEX_BIT | pixel;
    VkDescriptorSetLayoutBinding data[] = {
        { 0, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, both, NULL }, { 1, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, pixel, NULL }, { 2, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC, 1, both, NULL },
        { 3, VK_DESCRIPTOR_TYPE_SAMPLER, 1, pixel, &vk_samplers[0] }, { 4, VK_DESCRIPTOR_TYPE_SAMPLER, 1, pixel, &vk_samplers[1] }, { 5, VK_DESCRIPTOR_TYPE_SAMPLER, 1, pixel, &vk_samplers[2] }
    }, texture = { 0, VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, 1, pixel, NULL };
    VK_MUST(CreateDescriptorSetLayout, (vk_device, &(VkDescriptorSetLayoutCreateInfo){ .sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 6, .pBindings = data }, NULL, &vk_data_layout));
    VK_MUST(CreateDescriptorSetLayout, (vk_device, &(VkDescriptorSetLayoutCreateInfo){ .sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 1, .pBindings = &texture }, NULL, &vk_texture_layout));
    /* One layout for all pipelines, so that what is bound stays when they change. */
    VkDescriptorSetLayout sets[4] = { vk_data_layout, vk_texture_layout, vk_texture_layout, vk_texture_layout };
    VkPushConstantRange view = { VK_SHADER_STAGE_VERTEX_BIT, 0, sizeof(kw_v4) };
    VK_MUST(CreatePipelineLayout, (vk_device, &(VkPipelineLayoutCreateInfo){ .sType = VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 4, .pSetLayouts = sets, .pushConstantRangeCount = 1, .pPushConstantRanges = &view }, NULL, &vk_layout));
    for (int i = 0; i < VK_FRAMES; i++) {
        vk_frame* f = &vk_frames[i];
        f->pool = vk_new_pool(&f->commands);
        f->shapes = vk_buffer(256 * sizeof(kw_shape), VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
        f->stops = vk_buffer(64 * sizeof(kw_stop_of), VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
        vk_page_new(f);
        if (vk_tick > 0) VK_MUST(CreateQueryPool, (vk_device, &(VkQueryPoolCreateInfo){ .sType = VK_STRUCTURE_TYPE_QUERY_POOL_CREATE_INFO, .queryType = VK_QUERY_TYPE_TIMESTAMP, .queryCount = 2 }, NULL, &f->times));
    }
    for (int i = 0; i < VK_FRAMES + 1; i++) VK_MUST(CreateSemaphore, (vk_device, &(VkSemaphoreCreateInfo){ .sType = VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO }, NULL, &vk_got[i].semaphore));
}
/* The display and the surface of Wayland, or NULL for no screen: then only shots are seen. */
static void gpu_open(void* display, void* surface) { vk_open(display, surface, 0, true); }
/* `is_told`: the system says when a frame is on the screen. If that turns out to be otherwise, `gpu_is_told` says so. */
static void gpu_open_x11(void* display, unsigned long window, bool is_told) { vk_open(display, NULL, window, is_told); }
static void gpu_is_told(bool is_told) { vk_choose_screen(is_told); vk_is_stale = true; }

/* ---- Frames. */
/* Says to the shaders where this page and the shapes of the frame are. */
static void vk_page_say(vk_frame* f, vk_page* p) {
    VkDescriptorBufferInfo at[3] = { { f->shapes.buffer, 0, VK_WHOLE_SIZE }, { f->stops.buffer, 0, VK_WHOLE_SIZE }, { p->memory.buffer, 0, sizeof(kw_put) } };
    VkWriteDescriptorSet w[3];
    for (uint32_t i = 0; i < 3; i++) w[i] = (VkWriteDescriptorSet){ .sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = p->set, .dstBinding = i, .descriptorCount = 1, .descriptorType = i < 2 ? VK_DESCRIPTOR_TYPE_STORAGE_BUFFER : VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC, .pBufferInfo = &at[i] };
    vk.UpdateDescriptorSets(vk_device, 3, w, 0, NULL);
}
static void vk_page_new(vk_frame* f) {
    f->pages = kw_grown(f->pages, f->page_count, &f->page_room, sizeof *f->pages);
    vk_page* p = &f->pages[f->page_count++];
    p->memory = vk_buffer(VK_PAGE * vk_put_size, VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    pthread_mutex_lock(&vk_lock);
    p->set = vk_new_set(false);
    pthread_mutex_unlock(&vk_lock);
    vk_page_say(f, p);
}
/* Copies into memory of a frame. Returns whether that is another one now, since it was too small. */
static bool vk_copy(vk_memory* m, const void* from, size_t size) {
    bool grows = m->size < size;
    if (grows) { vk_buffer_free(m); *m = vk_buffer(size * 2, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT); }
    if (size) memcpy(m->at, from, size);
    return grows;
}

/* Waits for the frame that had this turn before, and says how long it took. */
static vk_frame* vk_turn_begin(void) {
    vk_frame* f = &vk_frames[vk_turn];
    pthread_mutex_lock(&vk_lock);
    vk_wait(f->number);
    pthread_mutex_unlock(&vk_lock);
    uint64_t at[2];
    if (f->is_timed && vk.GetQueryPoolResults(vk_device, f->times, 0, 2, sizeof at, at, sizeof *at, VK_QUERY_RESULT_64_BIT) == VK_SUCCESS) kw_gpu_took((double)((at[1] - at[0]) & vk_tick_mask) * vk_tick);
    f->is_timed = false;
    return f;
}

/* The image that is held will not be shown. Somebody still has to wait for it. */
static void vk_let_go(void) {
    if (!vk_is_held) return;
    pthread_mutex_lock(&vk_lock);
    vk_got[vk_got_turn].number = vk_send(0, vk_got[vk_got_turn].semaphore, 0);
    pthread_mutex_unlock(&vk_lock);
    vk_got_turn = (vk_got_turn + 1) % (VK_FRAMES + 1);
    vk_is_held = false;
}

/* New images for the window. False if it has no size now. */
static bool vk_new_screen(int w, int h) {
    vk_let_go();
    VkSurfaceCapabilitiesKHR can;
    VK_MUST(GetPhysicalDeviceSurfaceCapabilitiesKHR, (vk_card, vk_surface, &can));
    /* On Wayland the images say how large the window is, and on X11 the window does. */
    VkExtent2D size = can.currentExtent;
    if (size.width == UINT32_MAX) size = (VkExtent2D){ (uint32_t)(w < vk_most_side ? w : vk_most_side), (uint32_t)(h < vk_most_side ? h : vk_most_side) };
    if (!size.width || !size.height) return false;
    /* With MAILBOX one is on the screen, one is next, one waits and one is drawn, so that nobody ever waits. With FIFO
       each more than needed would show input a frame later. */
    uint32_t count = vk_mode == VK_PRESENT_MODE_MAILBOX_KHR ? 4 : 3;
    if (count < can.minImageCount) count = can.minImageCount;
    if (can.maxImageCount && count > can.maxImageCount) count = can.maxImageCount;
    VkCompositeAlphaFlagBitsKHR alpha = can.supportedCompositeAlpha & VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR ? VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR : can.supportedCompositeAlpha & VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR ? VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR : VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR;
    vk_screen old = vk_window;
    VkSwapchainCreateInfoKHR how = {
        .sType = VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR, .surface = vk_surface, .minImageCount = count, .imageFormat = VK_FORMAT_B8G8R8A8_UNORM, .imageColorSpace = VK_COLOR_SPACE_SRGB_NONLINEAR_KHR, .imageExtent = size, .imageArrayLayers = 1,
        .imageUsage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT, .preTransform = can.currentTransform, .compositeAlpha = alpha, .presentMode = vk_mode, .clipped = 1, .oldSwapchain = old.chain
    };
    vk_window = (vk_screen){ 0 };
    VK_MUST(CreateSwapchainKHR, (vk_device, &how, NULL, &vk_window.chain));
    VK_MUST(GetSwapchainImagesKHR, (vk_device, vk_window.chain, &count, NULL));
    VkImage* images = calloc(count, sizeof *images);
    vk_window.images = calloc(count, sizeof *vk_window.images);
    vk_window.drawn = calloc(count, sizeof *vk_window.drawn);
    if (!images || !vk_window.images || !vk_window.drawn) abort();
    VK_MUST(GetSwapchainImagesKHR, (vk_device, vk_window.chain, &count, images));
    vk_window.count = count;
    for (uint32_t i = 0; i < count; i++) {
        vk_window.images[i] = (gpu_texture){ .image = images[i], .w = (int)size.width, .h = (int)size.height, .format = GPU_COLOR, .levels = 1, .is_screen = true };
        vk_look_at(&vk_window.images[i], VK_FORMAT_B8G8R8A8_UNORM, vk_passes[VK_SCREEN][0]);
        VK_MUST(CreateSemaphore, (vk_device, &(VkSemaphoreCreateInfo){ .sType = VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO }, NULL, &vk_window.drawn[i]));
    }
    free(images);
    if (old.chain) {
        /* What shows its last image says nothing when it is done, but it is before the next frame. */
        pthread_mutex_lock(&vk_lock);
        old.gone = vk_sent + 1;
        vk_old_screens = kw_grown(vk_old_screens, vk_old_count, &vk_old_room, sizeof *vk_old_screens);
        vk_old_screens[vk_old_count++] = old;
        pthread_mutex_unlock(&vk_lock);
    }
    vk_asked_w = w;
    vk_asked_h = h;
    vk_age = 0;
    vk_is_stale = false;
    return true;
}

/* Gets the next image of the window, if it has none. */
static bool vk_hold(int w, int h) {
    for (int i = 0; i < 4; i++) {
        if ((!vk_window.chain || vk_is_stale || w != vk_asked_w || h != vk_asked_h) && !vk_new_screen(w, h)) return false;
        if (vk_is_held) return true;
        pthread_mutex_lock(&vk_lock);
        vk_wait(vk_got[vk_got_turn].number);
        pthread_mutex_unlock(&vk_lock);
        VkResult r = vk.AcquireNextImageKHR(vk_device, vk_window.chain, 1000000000, vk_got[vk_got_turn].semaphore, 0, &vk_image);
        if (r == VK_ERROR_OUT_OF_DATE_KHR) { vk_is_stale = true; continue; }
        if (r == VK_TIMEOUT || r == VK_NOT_READY) return false;
        if (r < 0) vk_fail("vkAcquireNextImageKHR", r);
        vk_window.images[vk_image].is_new = true;
        return vk_is_held = true;
    }
    return false;
}

static gpu_texture* gpu_begin(const kw_shape* shapes, size_t shape_count, const kw_stop_of* stops, size_t stop_count, int w, int h, bool is_shot) {
    vk_is_shot = is_shot;
    vk_target = NULL;
    if (w < 1 || h < 1) return NULL;
    vk_frame* f = vk_turn_begin();
    if (is_shot || !vk_surface) {
        if (!vk_own || vk_own->w != w || vk_own->h != h) {
            gpu_texture_free(vk_own);
            vk_own = gpu_texture_new(w, h, GPU_COLOR, GPU_TARGET | GPU_READ);
        }
        vk_target = vk_own;
    } else if (vk_hold(w, h)) vk_target = &vk_window.images[vk_image];
    if (!vk_target) return NULL;
    bool is_other = vk_copy(&f->shapes, shapes, shape_count * sizeof *shapes);
    is_other |= vk_copy(&f->stops, stops, stop_count * sizeof *stops);
    if (is_other) for (size_t i = 0; i < f->page_count; i++) vk_page_say(f, &f->pages[i]);
    f->puts = 0;
    vk_write(f->pool, f->commands);
    if (vk_tick > 0 && !is_shot) {
        vk.CmdResetQueryPool(f->commands, f->times, 0, 2);
        vk.CmdWriteTimestamp(f->commands, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, f->times, 0);
        f->is_timed = true;
    }
    memset(vk_bound, 0, sizeof vk_bound);
    vk_bound_pipeline = 0;
    vk_f = f;
    pthread_mutex_lock(&vk_lock);
    vk_is_drawing = true;
    pthread_mutex_unlock(&vk_lock);
    return vk_target;
}

static void gpu_pass(gpu_texture* t, int w, int h, const kw_v4* clear) {
    /* Around what is drawn is a clear pixel, since a layer that is turned mixes its edge with what is there. */
    bool clears = clear || t->is_new;
    int more = clears ? 1 : 0;
    VkExtent2D area = { (uint32_t)(t->is_screen || w + more > t->w ? t->w : w + more), (uint32_t)(t->is_screen || h + more > t->h ? t->h : h + more) };
    VkClearValue color = { .color = { { 0, 0, 0, 0 } } };
    if (clear) memcpy(&color, clear, sizeof *clear);
    t->is_new = false;
    vk.CmdBeginRenderPass(vk_f->commands, &(VkRenderPassBeginInfo){ .sType = VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, .renderPass = vk_passes[t->is_screen ? VK_SCREEN : t->format][!clears], .framebuffer = t->frame, .renderArea = { { 0, 0 }, area }, .clearValueCount = clears ? 1 : 0, .pClearValues = &color }, VK_SUBPASS_CONTENTS_INLINE);
    vk.CmdSetViewport(vk_f->commands, 0, 1, &(VkViewport){ 0, 0, (float)w, (float)h, 0, 1 });
    vk.CmdSetScissor(vk_f->commands, 0, 1, &(VkRect2D){ { 0, 0 }, { (uint32_t)w, (uint32_t)h } });
    vk_pass_format = t->format;
}
static void gpu_pass_end(void) { vk.CmdEndRenderPass(vk_f->commands); }

static void vk_use(int kind) {
    VkPipeline* p = &vk_pipelines[vk_pass_format][kind];
    if (!*p) *p = vk_pipeline(kind, vk_pass_format);
    if (*p != vk_bound_pipeline) vk.CmdBindPipeline(vk_f->commands, VK_PIPELINE_BIND_POINT_GRAPHICS, *p);
    vk_bound_pipeline = *p;
}
static void vk_use_texture(uint32_t at, gpu_texture* t) {
    if (t->set == vk_bound[at]) return;
    if (t->is_new) {
        /* A sheet with no letter yet, which has to be clear before it can be there. */
        pthread_mutex_lock(&vk_lock);
        vk_fill_begin(t, 0, 0, 0, 0, false);
        pthread_mutex_unlock(&vk_lock);
    }
    vk.CmdBindDescriptorSets(vk_f->commands, VK_PIPELINE_BIND_POINT_GRAPHICS, vk_layout, at, 1, &t->set, 0, NULL);
    vk_bound[at] = t->set;
}

static void gpu_shapes(size_t first, size_t count, const kw_v4* view, gpu_texture* gray, gpu_texture* colors, gpu_texture* photo) {
    if (!count) return;
    vk_use(kw_has_rare ? VK_RARE : VK_SHAPES);
    if (!vk_bound[0]) { vk_bound[0] = vk_f->pages[0].set; vk.CmdBindDescriptorSets(vk_f->commands, VK_PIPELINE_BIND_POINT_GRAPHICS, vk_layout, 0, 1, vk_bound, 1, &(uint32_t){ 0 }); }
    vk_use_texture(1, gray);
    vk_use_texture(2, colors);
    vk_use_texture(3, photo ? photo : colors);
    vk.CmdPushConstants(vk_f->commands, vk_layout, VK_SHADER_STAGE_VERTEX_BIT, 0, sizeof *view, view);
    vk.CmdDraw(vk_f->commands, 4, (uint32_t)count, 0, (uint32_t)first);
}

/* `screen` and `plus-lighter` are what the GPU does by itself. */
static bool gpu_sees_behind(int mode, bool is_cut) { return !is_cut && (mode == 2 || mode == 16); }
static void gpu_put(int how, const kw_put* s, gpu_texture* from, gpu_texture* shade) {
    size_t page = vk_f->puts / VK_PAGE;
    uint32_t at = (uint32_t)(vk_f->puts++ % VK_PAGE * vk_put_size);
    if (page == vk_f->page_count) vk_page_new(vk_f);
    memcpy(vk_f->pages[page].memory.at + at, s, sizeof *s);
    vk_bound[0] = vk_f->pages[page].set;
    vk.CmdBindDescriptorSets(vk_f->commands, VK_PIPELINE_BIND_POINT_GRAPHICS, vk_layout, 0, 1, vk_bound, 1, &at);
    vk_use_texture(1, from);
    if (how == PUT_PASS || shade) vk_use_texture(2, shade ? shade : from);
    int blend = how == PUT_LAYER ? (int)s->more.z : 0;
    bool is_twice = how == PUT_GLASS && !vk_has_dual;
    vk_use(shade && blend ? VK_BLEND : blend == 2 ? VK_BRIGHTEN : blend == 16 ? VK_ADD : how == PUT_LAYER ? (s->cuts[0].w != 0 ? VK_CUT : VK_LAYER) : how == PUT_PASS ? VK_PASS : is_twice ? VK_GLASS_COVER : VK_GLASS);
    vk.CmdDraw(vk_f->commands, 4, 1, 0, 0);
    if (!is_twice) return;
    vk_use(VK_GLASS_COLOR);
    vk.CmdDraw(vk_f->commands, 4, 1, 0, 0);
}

static void vk_present(void) {
    VkResult r;
    pthread_mutex_lock(&vk_lock);
    r = vk.QueuePresentKHR(vk_queue, &(VkPresentInfoKHR){ .sType = VK_STRUCTURE_TYPE_PRESENT_INFO_KHR, .waitSemaphoreCount = 1, .pWaitSemaphores = &vk_window.drawn[vk_image], .swapchainCount = 1, .pSwapchains = &vk_window.chain, .pImageIndices = &vk_image });
    pthread_mutex_unlock(&vk_lock);
    vk_is_held = false;
    vk_got_turn = (vk_got_turn + 1) % (VK_FRAMES + 1);
    /* Some are never quite right. These get no new images again and again. */
    if (r == VK_ERROR_OUT_OF_DATE_KHR || (r == VK_SUBOPTIMAL_KHR && vk_age > 60)) vk_is_stale = true;
    else if (r < 0) vk_fail("vkQueuePresentKHR", r);
    vk_age++;
}

static void gpu_end(int64_t size_number) {
    if (vk_target) {
        vk_frame* f = vk_f;
        if (vk_target->is_screen) {
            VkImageMemoryBarrier b = vk_change(vk_target, 0, 1, vk_target->is_new ? VK_IMAGE_LAYOUT_UNDEFINED : VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, 0);
            vk_barrier(f->commands, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, 1, &b);
        }
        if (f->is_timed) vk.CmdWriteTimestamp(f->commands, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, f->times, 1);
        VK_MUST(EndCommandBuffer, (f->commands));
        pthread_mutex_lock(&vk_lock);
        f->number = vk_send(f->commands, vk_target->is_screen ? vk_got[vk_got_turn].semaphore : 0, vk_target->is_screen ? vk_window.drawn[vk_image] : 0);
        for (gpu_texture* t = vk_garbage; t; t = t->next) if (t->gone == UINT64_MAX) t->gone = f->number;
        vk_is_drawing = false;
        if (vk_target->is_screen) vk_got[vk_got_turn].number = f->number;
        pthread_mutex_unlock(&vk_lock);
        vk_turn = (vk_turn + 1) % VK_FRAMES;
        if (vk_target->is_screen) {
            vk_present();
            /* What has to wait for the screen does it here: input that comes meanwhile is in the next frame. */
            if (vk_mode == VK_PRESENT_MODE_FIFO_KHR && !vk_is_stale) { vk_turn_begin(); vk_hold(vk_asked_w, vk_asked_h); }
        }
    }
    if (vk_is_shot) return;
    pthread_mutex_lock(&kw_lock);
    if (size_number > kw_shown_size) { kw_shown_size = size_number; pthread_cond_broadcast(&kw_drawn); }
    pthread_mutex_unlock(&kw_lock);
}

/* Nothing of `gpu_*` may be used after it, also no texture. */
static void gpu_close(void) {
    if (!vk_device) return;
    for (int i = 0; i < VK_FRAMES; i++) { vk_turn_begin(); vk_turn = (vk_turn + 1) % VK_FRAMES; }
    vk_let_go();
    pthread_mutex_lock(&vk_lock);
    if (vk_now) vk_send(0, 0, 0);
    VK_MUST(DeviceWaitIdle, (vk_device));
    for (gpu_texture* t = vk_alive; t;) { gpu_texture* next = t->next; t->next = vk_garbage; vk_garbage = t; t = next; }
    for (gpu_texture* t = vk_garbage; t; t = t->next) t->gone = 0;
    vk_is_done(UINT64_MAX);
    if (vk_window.chain) vk_screen_end(&vk_window);
    for (size_t i = 0; i < vk_batch_count; i++) { vk.DestroyCommandPool(vk_device, vk_batches[i]->pool, NULL); vk.DestroyFence(vk_device, vk_batches[i]->fence, NULL); free(vk_batches[i]); }
    for (size_t i = 0; i < vk_piece_count; i++) vk_buffer_free(&vk_pieces[i].memory);
    for (size_t i = 0; i < vk_block_count; i++) { vk.FreeMemory(vk_device, vk_blocks[i]->memory, NULL); free(vk_blocks[i]->holes); free(vk_blocks[i]); }
    for (int i = 0; i < VK_FRAMES; i++) {
        vk_frame* f = &vk_frames[i];
        for (size_t k = 0; k < f->page_count; k++) vk_buffer_free(&f->pages[k].memory);
        free(f->pages);
        vk_buffer_free(&f->shapes);
        vk_buffer_free(&f->stops);
        vk.DestroyCommandPool(vk_device, f->pool, NULL);
        if (f->times) vk.DestroyQueryPool(vk_device, f->times, NULL);
    }
    vk_buffer_free(&vk_back);
    for (int i = 0; i < VK_FRAMES + 1; i++) vk.DestroySemaphore(vk_device, vk_got[i].semaphore, NULL);
    for (int i = 0; i < (GPU_FINE + 1) * VK_KINDS; i++) if (vk_pipelines[i / VK_KINDS][i % VK_KINDS]) vk.DestroyPipeline(vk_device, vk_pipelines[i / VK_KINDS][i % VK_KINDS], NULL);
    for (int i = 0; i < VK_TARGETS * 2; i++) if (vk_passes[i / 2][i % 2]) vk.DestroyRenderPass(vk_device, vk_passes[i / 2][i % 2], NULL);
    for (size_t i = 0; i < vk_pool_count; i++) vk.DestroyDescriptorPool(vk_device, vk_pools[i], NULL);
    vk.DestroyPipelineLayout(vk_device, vk_layout, NULL);
    vk.DestroyDescriptorSetLayout(vk_device, vk_data_layout, NULL);
    vk.DestroyDescriptorSetLayout(vk_device, vk_texture_layout, NULL);
    for (int i = 0; i < 3; i++) vk.DestroySampler(vk_device, vk_samplers[i], NULL);
    vk.DestroyDevice(vk_device, NULL);
    if (vk_surface) vk.DestroySurfaceKHR(vk_instance, vk_surface, NULL);
    vk.DestroyInstance(vk_instance, NULL);
    free(vk_batches); free(vk_pieces); free(vk_blocks); free(vk_pools); free(vk_free_sets); free(vk_filled); free(vk_old_screens);
    vk_device = NULL;
    vk_alive = vk_own = NULL;
    pthread_mutex_unlock(&vk_lock);
}
