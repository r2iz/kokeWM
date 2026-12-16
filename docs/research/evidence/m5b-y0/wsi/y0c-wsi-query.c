// SPDX-License-Identifier: GPL-3.0-or-later
// Y0c (m5b-plan 4.7, throwaway): a Vulkan WSI client that only asks. It connects to
// WAYLAND_DISPLAY, lists the globals, makes one wl_surface (no role, no buffer), makes a
// VkSurfaceKHR of it and prints, for every physical device, what
// vkGetPhysicalDeviceSurfaceFormatsKHR and vkGetPhysicalDeviceSurfaceFormats2KHR give
// (format, color space), the present modes, and whether the device offers VK_EXT_hdr_metadata.
// It makes no swapchain (E1 does). `--no-colorspace-ext` leaves VK_EXT_swapchain_colorspace
// out of the instance.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wayland-client.h>
#define VK_USE_PLATFORM_WAYLAND_KHR
#include <vulkan/vulkan.h>

static struct wl_compositor *compositor;

static void global(void *data, struct wl_registry *registry, uint32_t name,
                   const char *interface, uint32_t version) {
  (void)data;
  printf("global %u %s v%u\n", name, interface, version);
  if (strcmp(interface, "wl_compositor") == 0)
    compositor = wl_registry_bind(registry, name, &wl_compositor_interface, 4);
}

static void global_remove(void *data, struct wl_registry *registry, uint32_t name) {
  (void)data; (void)registry; (void)name;
}

static const struct wl_registry_listener listener = {global, global_remove};

static const char *color_space(VkColorSpaceKHR c) {
  switch ((int)c) {
  case 0: return "SRGB_NONLINEAR";
  case 1000104001: return "DISPLAY_P3_NONLINEAR";
  case 1000104002: return "EXTENDED_SRGB_LINEAR";
  case 1000104003: return "DISPLAY_P3_LINEAR";
  case 1000104004: return "DCI_P3_NONLINEAR";
  case 1000104005: return "BT709_LINEAR";
  case 1000104006: return "BT709_NONLINEAR";
  case 1000104007: return "BT2020_LINEAR";
  case 1000104008: return "HDR10_ST2084";
  case 1000104009: return "DOLBYVISION";
  case 1000104010: return "HDR10_HLG";
  case 1000104011: return "ADOBERGB_LINEAR";
  case 1000104012: return "ADOBERGB_NONLINEAR";
  case 1000104013: return "PASS_THROUGH";
  case 1000104014: return "EXTENDED_SRGB_NONLINEAR";
  case 1000213000: return "DISPLAY_NATIVE_AMD";
  default: return "?";
  }
}

static const char *format(VkFormat f) {
  switch ((int)f) {
  case 4: return "R5G6B5_UNORM_PACK16";
  case 5: return "B5G6R5_UNORM_PACK16";
  case 8: return "A1R5G5B5_UNORM_PACK16";
  case 37: return "R8G8B8A8_UNORM";
  case 43: return "R8G8B8A8_SRGB";
  case 44: return "B8G8R8A8_UNORM";
  case 50: return "B8G8R8A8_SRGB";
  case 23: return "R8G8B8_UNORM";
  case 29: return "R8G8B8_SRGB";
  case 30: return "B8G8R8_UNORM";
  case 36: return "B8G8R8_SRGB";
  case 58: return "A2R10G10B10_UNORM_PACK32";
  case 64: return "A2B10G10R10_UNORM_PACK32";
  case 91: return "R16G16B16A16_UNORM";
  case 97: return "R16G16B16A16_SFLOAT";
  case 1000340000: return "A4R4G4B4_UNORM_PACK16";
  case 1000340001: return "A4B4G4R4_UNORM_PACK16";
  case 2: return "R4G4B4A4_UNORM_PACK16";
  case 3: return "B4G4R4A4_UNORM_PACK16";
  case 6: return "R5G5B5A1_UNORM_PACK16";
  case 7: return "B5G5R5A1_UNORM_PACK16";
  default: return "?";
  }
}

static int has_ext(const VkExtensionProperties *e, uint32_t n, const char *name) {
  for (uint32_t i = 0; i < n; i++)
    if (strcmp(e[i].extensionName, name) == 0) return 1;
  return 0;
}

#define CHECK(x) do { VkResult r_ = (x); if (r_ != VK_SUCCESS) { \
  fprintf(stderr, "%s: %d\n", #x, r_); return 1; } } while (0)

int main(int argc, char **argv) {
  int colorspace_ext = !(argc > 1 && strcmp(argv[1], "--no-colorspace-ext") == 0);
  struct wl_display *display = wl_display_connect(NULL);
  if (!display) { fprintf(stderr, "no wayland display\n"); return 1; }
  struct wl_registry *registry = wl_display_get_registry(display);
  wl_registry_add_listener(registry, &listener, NULL);
  wl_display_roundtrip(display);
  if (!compositor) { fprintf(stderr, "no wl_compositor\n"); return 1; }
  struct wl_surface *surface = wl_compositor_create_surface(compositor);

  uint32_t n_iext = 0;
  vkEnumerateInstanceExtensionProperties(NULL, &n_iext, NULL);
  VkExtensionProperties *iext = calloc(n_iext, sizeof *iext);
  vkEnumerateInstanceExtensionProperties(NULL, &n_iext, iext);
  const char *want[] = {"VK_KHR_surface", "VK_KHR_wayland_surface",
                        "VK_KHR_get_surface_capabilities2",
                        "VK_KHR_get_physical_device_properties2",
                        "VK_EXT_swapchain_colorspace"};
  const char *enabled[5];
  uint32_t n_enabled = 0;
  for (unsigned i = 0; i < 5; i++) {
    if (i == 4 && !colorspace_ext) continue;
    if (has_ext(iext, n_iext, want[i])) enabled[n_enabled++] = want[i];
    printf("instance-ext %s %s\n", want[i],
           has_ext(iext, n_iext, want[i]) ? ((i == 4 && !colorspace_ext) ? "left-out" : "enabled") : "missing");
  }
  VkApplicationInfo app = {.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO,
                           .pApplicationName = "y0c-wsi-query",
                           .apiVersion = VK_API_VERSION_1_3};
  VkInstanceCreateInfo ici = {.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,
                              .pApplicationInfo = &app,
                              .enabledExtensionCount = n_enabled,
                              .ppEnabledExtensionNames = enabled};
  VkInstance instance;
  CHECK(vkCreateInstance(&ici, NULL, &instance));
  VkWaylandSurfaceCreateInfoKHR sci = {.sType = VK_STRUCTURE_TYPE_WAYLAND_SURFACE_CREATE_INFO_KHR,
                                       .display = display, .surface = surface};
  VkSurfaceKHR vk_surface;
  CHECK(vkCreateWaylandSurfaceKHR(instance, &sci, NULL, &vk_surface));
  PFN_vkGetPhysicalDeviceSurfaceFormats2KHR formats2 =
      (PFN_vkGetPhysicalDeviceSurfaceFormats2KHR)vkGetInstanceProcAddr(
          instance, "vkGetPhysicalDeviceSurfaceFormats2KHR");

  uint32_t n_dev = 0;
  vkEnumeratePhysicalDevices(instance, &n_dev, NULL);
  VkPhysicalDevice *devs = calloc(n_dev, sizeof *devs);
  vkEnumeratePhysicalDevices(instance, &n_dev, devs);
  for (uint32_t d = 0; d < n_dev; d++) {
    VkPhysicalDeviceProperties props;
    vkGetPhysicalDeviceProperties(devs[d], &props);
    printf("device %u %s driver-version 0x%x\n", d, props.deviceName, props.driverVersion);
    uint32_t n_dext = 0;
    vkEnumerateDeviceExtensionProperties(devs[d], NULL, &n_dext, NULL);
    VkExtensionProperties *dext = calloc(n_dext, sizeof *dext);
    vkEnumerateDeviceExtensionProperties(devs[d], NULL, &n_dext, dext);
    printf("device-ext VK_EXT_hdr_metadata %s\n",
           has_ext(dext, n_dext, "VK_EXT_hdr_metadata") ? "yes" : "no");
    printf("device-ext VK_KHR_present_wait %s\n",
           has_ext(dext, n_dext, "VK_KHR_present_wait") ? "yes" : "no");
    free(dext);
    VkBool32 supported = VK_FALSE;
    vkGetPhysicalDeviceSurfaceSupportKHR(devs[d], 0, vk_surface, &supported);
    printf("surface-support queue-family-0 %s\n", supported ? "yes" : "no");

    uint32_t n = 0;
    CHECK(vkGetPhysicalDeviceSurfaceFormatsKHR(devs[d], vk_surface, &n, NULL));
    VkSurfaceFormatKHR *f = calloc(n, sizeof *f);
    CHECK(vkGetPhysicalDeviceSurfaceFormatsKHR(devs[d], vk_surface, &n, f));
    printf("formats1 count %u\n", n);
    for (uint32_t i = 0; i < n; i++)
      printf("formats1 %s(%d) %s(%d)\n", format(f[i].format), f[i].format,
             color_space(f[i].colorSpace), f[i].colorSpace);
    free(f);

    if (formats2) {
      VkPhysicalDeviceSurfaceInfo2KHR info = {
          .sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SURFACE_INFO_2_KHR, .surface = vk_surface};
      uint32_t n2 = 0;
      CHECK(formats2(devs[d], &info, &n2, NULL));
      VkSurfaceFormat2KHR *f2 = calloc(n2, sizeof *f2);
      for (uint32_t i = 0; i < n2; i++) f2[i].sType = VK_STRUCTURE_TYPE_SURFACE_FORMAT_2_KHR;
      CHECK(formats2(devs[d], &info, &n2, f2));
      printf("formats2 count %u\n", n2);
      for (uint32_t i = 0; i < n2; i++)
        printf("formats2 %s(%d) %s(%d)\n", format(f2[i].surfaceFormat.format),
               f2[i].surfaceFormat.format, color_space(f2[i].surfaceFormat.colorSpace),
               f2[i].surfaceFormat.colorSpace);
      free(f2);
    } else {
      printf("formats2 unavailable\n");
    }

    uint32_t n_modes = 0;
    vkGetPhysicalDeviceSurfacePresentModesKHR(devs[d], vk_surface, &n_modes, NULL);
    VkPresentModeKHR *modes = calloc(n_modes, sizeof *modes);
    vkGetPhysicalDeviceSurfacePresentModesKHR(devs[d], vk_surface, &n_modes, modes);
    printf("present-modes");
    for (uint32_t i = 0; i < n_modes; i++) printf(" %d", modes[i]);
    printf("\n");
    free(modes);
  }
  free(devs);
  vkDestroySurfaceKHR(instance, vk_surface, NULL);
  vkDestroyInstance(instance, NULL);
  wl_surface_destroy(surface);
  wl_display_roundtrip(display);
  wl_display_disconnect(display);
  free(iext);
  return 0;
}
