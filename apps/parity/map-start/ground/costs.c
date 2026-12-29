// kc WGSL together|alone ENTRY[*] ..: what the driver takes for each compute entry of the map's ground. ENTRY* takes the two pictures as well.
#include "wgpu.h"
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static double now(void) { LARGE_INTEGER f, t; QueryPerformanceFrequency(&f); QueryPerformanceCounter(&t); return 1000.0 * t.QuadPart / f.QuadPart; }
static WGPUStringView sv(const char *s) { WGPUStringView v = { s, strlen(s) }; return v; }
static WGPUAdapter adapter; static WGPUDevice device; static WGPUShaderModule module; static WGPUPipelineLayout plain, painting; static double t0; static double from[64], to[64]; static unsigned long long cyc[64];
static void got(WGPURequestAdapterStatus s, WGPUAdapter a, WGPUStringView m, void *x, void *y) { adapter = a; }
static void gotd(WGPURequestDeviceStatus s, WGPUDevice d, WGPUStringView m, void *x, void *y) { device = d; if (!d) printf("no device: %.*s\n", (int)m.length, m.data); }
static void bad(WGPUDevice const *d, WGPUErrorType t, WGPUStringView m, void *x, void *y) { printf("ERROR %.*s\n", (int)(m.length > 1500 ? 1500 : m.length), m.data); fflush(stdout); }
static char **names; 
static DWORD WINAPI make(void *p) {
    int k = (int)(size_t)p; char name[100]; strcpy(name, names[k]); int pictures = name[strlen(name) - 1] == '*'; if (pictures) name[strlen(name) - 1] = 0;
    ULONG64 c0, c1; QueryThreadCycleTime(GetCurrentThread(), &c0); from[k] = now() - t0;
    WGPUComputePipelineDescriptor d = { 0 }; d.layout = pictures ? painting : plain; d.compute.module = module; d.compute.entryPoint = sv(name);
    wgpuDeviceCreateComputePipeline(device, &d); to[k] = now() - t0; QueryThreadCycleTime(GetCurrentThread(), &c1); cyc[k] = c1 - c0; return 0;
}
int main(int n, char **a) {
    double b = now(); WGPUInstanceExtras ex = { 0 }; ex.chain.sType = (WGPUSType)WGPUSType_InstanceExtras; ex.backends = WGPUInstanceBackend_Vulkan; WGPUInstanceDescriptor id = { 0 }; id.nextInChain = &ex.chain;
    WGPUInstance in = wgpuCreateInstance(&id); WGPURequestAdapterOptions o = { 0 }; o.powerPreference = WGPUPowerPreference_HighPerformance;
    WGPURequestAdapterCallbackInfo ci = { 0 }; ci.mode = WGPUCallbackMode_AllowSpontaneous; ci.callback = got; wgpuInstanceRequestAdapter(in, &o, ci);
    WGPULimits lim = { 0 }; wgpuAdapterGetLimits(adapter, &lim); WGPUDeviceDescriptor dd = { 0 }; dd.requiredLimits = &lim; dd.uncapturedErrorCallbackInfo.callback = bad;
    WGPURequestDeviceCallbackInfo cd = { 0 }; cd.mode = WGPUCallbackMode_AllowSpontaneous; cd.callback = gotd; wgpuAdapterRequestDevice(adapter, &dd, cd); if (!device) return 1;
    printf("card %.0f ms\n", now() - b); fflush(stdout);
    FILE *f = fopen(a[1], "rb"); static char text[400000]; text[fread(text, 1, sizeof text - 1, f)] = 0; fclose(f);
    b = now(); WGPUShaderSourceWGSL src = { 0 }; src.chain.sType = WGPUSType_ShaderSourceWGSL; src.code = sv(text); WGPUShaderModuleDescriptor md = { 0 }; md.nextInChain = &src.chain; module = wgpuDeviceCreateShaderModule(device, &md); printf("module %.1f ms\n", now() - b);
    WGPUBindGroupLayoutEntry e[9]; memset(e, 0, sizeof e); int reads[9] = { 0, 1, 1, 1, 1, 2, 2, 2, 1 };
    for (int i = 0; i < 9; i++) { e[i].binding = i; e[i].visibility = WGPUShaderStage_Compute; e[i].buffer.type = reads[i] == 0 ? WGPUBufferBindingType_Uniform : reads[i] == 1 ? WGPUBufferBindingType_ReadOnlyStorage : WGPUBufferBindingType_Storage; }
    WGPUBindGroupLayoutDescriptor bd = { 0 }; bd.entryCount = 9; bd.entries = e; WGPUBindGroupLayout g[2]; g[0] = wgpuDeviceCreateBindGroupLayout(device, &bd);
    WGPUBindGroupLayoutEntry q[2]; memset(q, 0, sizeof q); for (int i = 0; i < 2; i++) { q[i].binding = i; q[i].visibility = WGPUShaderStage_Compute; q[i].storageTexture.access = WGPUStorageTextureAccess_WriteOnly; q[i].storageTexture.format = WGPUTextureFormat_RGBA8Unorm; q[i].storageTexture.viewDimension = WGPUTextureViewDimension_2D; }
    bd.entryCount = 2; bd.entries = q; g[1] = wgpuDeviceCreateBindGroupLayout(device, &bd);
    WGPUPipelineLayoutDescriptor ld = { 0 }; ld.bindGroupLayouts = g; ld.bindGroupLayoutCount = 1; plain = wgpuDeviceCreatePipelineLayout(device, &ld); ld.bindGroupLayoutCount = 2; painting = wgpuDeviceCreatePipelineLayout(device, &ld);
    names = a + 3; int many = n - 3; HANDLE h[64]; t0 = now();
    if (!strcmp(a[2], "together")) { for (int i = 0; i < many; i++) h[i] = CreateThread(0, 1 << 24, make, (void *)(size_t)i, 0, 0); WaitForMultipleObjects(many, h, TRUE, INFINITE); }
    else for (int i = 0; i < many; i++) { h[i] = CreateThread(0, 1 << 24, make, (void *)(size_t)i, 0, 0); WaitForSingleObject(h[i], INFINITE); }
    for (int i = 0; i < many; i++) printf("%-24s %6.0f to %6.0f  %6.0f ms, %5.2f Gcycles\n", names[i], from[i], to[i], to[i] - from[i], cyc[i] / 1e9);
    printf("all %.0f ms\n", now() - t0); fflush(stdout); _exit(0);
}
