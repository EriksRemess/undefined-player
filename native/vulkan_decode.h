#pragma once

#include <libavcodec/avcodec.h>
#include <libavutil/hwcontext_vulkan.h>
#include <stdbool.h>
#include <string.h>

// The renderer owns both. A decoder retains its own reference to the FFmpeg
// device. The player joins the decoder and crop workers before renderer teardown.
typedef struct UpVulkanDevice {
    AVBufferRef *ref;
    struct UpVulkanSampler *sampler;
} UpVulkanDevice;

static inline bool vulkan_has_extension(const AVVulkanDeviceContext *vk, const char *name)
{
    for (int i = 0; i < vk->nb_enabled_dev_extensions; ++i)
        if (!strcmp(vk->enabled_dev_extensions[i], name))
            return true;
    return false;
}

static inline bool vulkan_decode_queue(const AVVulkanDeviceContext *vk,
                                       VkVideoCodecOperationFlagBitsKHR codec)
{
    for (int i = 0; i < vk->nb_qf; ++i) {
        const AVVulkanDeviceQueueFamily *q = &vk->qf[i];
        if (q->num && (q->flags & VK_QUEUE_VIDEO_DECODE_BIT_KHR) &&
            (q->video_caps & codec))
            return true;
    }
    return false;
}

// Only skip a decoder on a definite rejection. Stream discovery can leave
// profile, pixel format or field order unknown until the first packet.
static inline bool vulkan_profile_supported(const AVVulkanDeviceContext *vk,
                                            const AVCodecParameters *par,
                                            const char *extension,
                                            VkVideoCodecOperationFlagBitsKHR codec,
                                            bool known, const void *input, void *output)
{
    VkVideoProfileInfoKHR profile = {
        .sType = VK_STRUCTURE_TYPE_VIDEO_PROFILE_INFO_KHR,
        .pNext = input, .videoCodecOperation = codec,
        .chromaSubsampling = VK_VIDEO_CHROMA_SUBSAMPLING_420_BIT_KHR,
    };
    VkVideoDecodeCapabilitiesKHR decode = {
        .sType = VK_STRUCTURE_TYPE_VIDEO_DECODE_CAPABILITIES_KHR, .pNext = output,
    };
    VkVideoCapabilitiesKHR caps = {
        .sType = VK_STRUCTURE_TYPE_VIDEO_CAPABILITIES_KHR, .pNext = &decode,
    };
    if (!vulkan_has_extension(vk, extension) || !vulkan_decode_queue(vk, profile.videoCodecOperation))
        return false;
    if (!known || !vk->get_proc_addr)
        return true;
    switch (par->format) {
    case AV_PIX_FMT_YUV420P:
    case AV_PIX_FMT_YUVJ420P:
        profile.lumaBitDepth = VK_VIDEO_COMPONENT_BIT_DEPTH_8_BIT_KHR;
        break;
    case AV_PIX_FMT_YUV420P10:
        profile.lumaBitDepth = VK_VIDEO_COMPONENT_BIT_DEPTH_10_BIT_KHR;
        break;
    default:
        return true;
    }
    profile.chromaBitDepth = profile.lumaBitDepth;
    PFN_vkGetPhysicalDeviceVideoCapabilitiesKHR query =
        (PFN_vkGetPhysicalDeviceVideoCapabilitiesKHR)
        vk->get_proc_addr(vk->inst, "vkGetPhysicalDeviceVideoCapabilitiesKHR");
    if (!query)
        return true;
    VkResult result = query(vk->phys_dev, &profile, &caps);
    if (result == VK_SUCCESS)
        return (par->width <= 0 || (uint32_t) par->width <= caps.maxCodedExtent.width) &&
               (par->height <= 0 || (uint32_t) par->height <= caps.maxCodedExtent.height);
    return result != VK_ERROR_VIDEO_PROFILE_FORMAT_NOT_SUPPORTED_KHR &&
           result != VK_ERROR_VIDEO_PROFILE_CODEC_NOT_SUPPORTED_KHR &&
           result != VK_ERROR_VIDEO_PROFILE_OPERATION_NOT_SUPPORTED_KHR;
}

static inline bool vulkan_can_decode(const AVVulkanDeviceContext *vk,
                                     const AVCodecParameters *par)
{
    switch (par->codec_id) {
    case AV_CODEC_ID_H264: {
        int id = par->profile & ~(AV_PROFILE_H264_INTRA | AV_PROFILE_H264_CONSTRAINED);
        bool known = id == AV_PROFILE_H264_BASELINE || id == AV_PROFILE_H264_MAIN ||
                     id == AV_PROFILE_H264_HIGH;
#if VK_HEADER_VERSION >= 357
        known |= id == STD_VIDEO_H264_PROFILE_IDC_HIGH_10;
#endif
        return vulkan_profile_supported(vk, par, VK_KHR_VIDEO_DECODE_H264_EXTENSION_NAME,
            VK_VIDEO_CODEC_OPERATION_DECODE_H264_BIT_KHR,
            known && par->field_order == AV_FIELD_PROGRESSIVE,
            &(VkVideoDecodeH264ProfileInfoKHR) {
                .sType = VK_STRUCTURE_TYPE_VIDEO_DECODE_H264_PROFILE_INFO_KHR,
                .stdProfileIdc = id,
                .pictureLayout = VK_VIDEO_DECODE_H264_PICTURE_LAYOUT_PROGRESSIVE_KHR,
            },
            &(VkVideoDecodeH264CapabilitiesKHR) {
                .sType = VK_STRUCTURE_TYPE_VIDEO_DECODE_H264_CAPABILITIES_KHR,
            });
    }
    case AV_CODEC_ID_HEVC:
        return vulkan_profile_supported(vk, par, VK_KHR_VIDEO_DECODE_H265_EXTENSION_NAME,
            VK_VIDEO_CODEC_OPERATION_DECODE_H265_BIT_KHR,
            par->profile == AV_PROFILE_HEVC_MAIN || par->profile == AV_PROFILE_HEVC_MAIN_10,
            &(VkVideoDecodeH265ProfileInfoKHR) {
                .sType = VK_STRUCTURE_TYPE_VIDEO_DECODE_H265_PROFILE_INFO_KHR,
                .stdProfileIdc = par->profile,
            },
            &(VkVideoDecodeH265CapabilitiesKHR) {
                .sType = VK_STRUCTURE_TYPE_VIDEO_DECODE_H265_CAPABILITIES_KHR,
            });
#ifdef VK_KHR_video_decode_av1
    case AV_CODEC_ID_AV1:
        return vulkan_profile_supported(vk, par, VK_KHR_VIDEO_DECODE_AV1_EXTENSION_NAME,
            VK_VIDEO_CODEC_OPERATION_DECODE_AV1_BIT_KHR,
            par->profile == AV_PROFILE_AV1_MAIN,
            &(VkVideoDecodeAV1ProfileInfoKHR) {
                .sType = VK_STRUCTURE_TYPE_VIDEO_DECODE_AV1_PROFILE_INFO_KHR,
                .stdProfile = STD_VIDEO_AV1_PROFILE_MAIN,
            },
            &(VkVideoDecodeAV1CapabilitiesKHR) {
                .sType = VK_STRUCTURE_TYPE_VIDEO_DECODE_AV1_CAPABILITIES_KHR,
            });
#endif
#ifdef VK_KHR_video_decode_vp9
    case AV_CODEC_ID_VP9:
        return vulkan_profile_supported(vk, par, VK_KHR_VIDEO_DECODE_VP9_EXTENSION_NAME,
            VK_VIDEO_CODEC_OPERATION_DECODE_VP9_BIT_KHR,
            par->profile == AV_PROFILE_VP9_0 || par->profile == AV_PROFILE_VP9_2,
            &(VkVideoDecodeVP9ProfileInfoKHR) {
                .sType = VK_STRUCTURE_TYPE_VIDEO_DECODE_VP9_PROFILE_INFO_KHR,
                .stdProfile = par->profile,
            },
            &(VkVideoDecodeVP9CapabilitiesKHR) {
                .sType = VK_STRUCTURE_TYPE_VIDEO_DECODE_VP9_CAPABILITIES_KHR,
            });
#endif
    default:
        return true; // Other Vulkan decoders may use compute alone.
    }
}
