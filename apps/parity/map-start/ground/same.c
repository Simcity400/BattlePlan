// same OLD.wgsl NEW.wgsl ROUNDS: made-up maps through both shaders, first unseeded, then seeded over it; the four pictures of each have to be equal to the bit.
#include "wgpu.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static WGPUAdapter adapter; static WGPUDevice dev; static WGPUQueue queue;
static WGPUStringView sv(const char *s) { WGPUStringView v = { s, strlen(s) }; return v; }
static void got(WGPURequestAdapterStatus s, WGPUAdapter a, WGPUStringView m, void *x, void *y) { adapter = a; }
static void gotd(WGPURequestDeviceStatus s, WGPUDevice d, WGPUStringView m, void *x, void *y) { dev = d; }
static void bad(WGPUDevice const *d, WGPUErrorType t, WGPUStringView m, void *x, void *y) { printf("ERROR %.*s\n", (int)(m.length > 1500 ? 1500 : m.length), m.data); exit(3); }
static void mapped(WGPUMapAsyncStatus s, WGPUStringView m, void *x, void *y) { *(int *)x = 1; }
typedef struct { WGPUComputePipeline p[8]; } Set;
static WGPUBindGroupLayout gl[2]; static WGPUPipelineLayout plain, painting;
static WGPUShaderModule load(const char *path) {
    static char text[400000]; FILE *f = fopen(path, "rb"); text[fread(text, 1, sizeof text - 1, f)] = 0; fclose(f);
    WGPUShaderSourceWGSL src = { 0 }; src.chain.sType = WGPUSType_ShaderSourceWGSL; src.code = sv(text); WGPUShaderModuleDescriptor md = { 0 }; md.nextInChain = &src.chain;
    return wgpuDeviceCreateShaderModule(dev, &md);
}
static WGPUComputePipeline pipe(WGPUShaderModule m, const char *e, int pictures) {
    WGPUComputePipelineDescriptor d = { 0 }; d.layout = pictures ? painting : plain; d.compute.module = m; d.compute.entryPoint = sv(e); return wgpuDeviceCreateComputePipeline(dev, &d);
}
static WGPUBuffer buf(const void *data, size_t size, WGPUBufferUsage usage) {
    WGPUBufferDescriptor d = { 0 }; d.size = (size + 3) & ~3ull; d.usage = usage | WGPUBufferUsage_CopyDst | WGPUBufferUsage_CopySrc; WGPUBuffer b = wgpuDeviceCreateBuffer(dev, &d);
    if (data) wgpuQueueWriteBuffer(queue, b, 0, data, d.size); return b;
}
static unsigned long long seed = 88172645463325252ull;
static unsigned rnd(unsigned n) { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; return (unsigned)(seed >> 11) % n; }
typedef struct { unsigned w, h, columns, rows, regions, packed, cap, halves, count, no_color, opacity; unsigned *ids, *region_of, *region, *alpha; size_t nids, nalpha, provinces; } Made;
static void run(Set *s, Made *m, unsigned *out) {
    unsigned stride = (m->w / 2 * 4 + 255) / 256 * 256 / 4, params[16] = { m->w, m->h, m->columns, m->rows, stride, m->packed, m->count, 65535, m->opacity, m->no_color, m->cap, (m->cap - 1) % 2, m->halves };
    size_t cells = m->columns * m->rows; unsigned *dirty = malloc(cells * 4); for (size_t i = 0; i < cells; i++) dirty[i] = (unsigned)i;
    WGPUBuffer b[9]; b[0] = buf(params, 64, WGPUBufferUsage_Uniform); b[1] = buf(m->ids, m->nids * 4, WGPUBufferUsage_Storage); b[2] = buf(m->region_of, m->provinces * 4, WGPUBufferUsage_Storage); b[3] = buf(m->region, (m->regions + 1) * 28, WGPUBufferUsage_Storage);
    b[4] = buf(m->alpha, m->nalpha * 4, WGPUBufferUsage_Storage); void *zero = calloc(cells, 36); b[5] = buf(zero, cells * 36, WGPUBufferUsage_Storage); b[6] = buf(zero, cells * 4, WGPUBufferUsage_Storage);
    b[7] = buf(0, (m->w / 2 + 3) / 4 * (m->h / 2) * 4, WGPUBufferUsage_Storage); b[8] = buf(dirty, cells * 4, WGPUBufferUsage_Storage);
    WGPUBindGroupEntry e[9]; memset(e, 0, sizeof e); for (int i = 0; i < 9; i++) { e[i].binding = i; e[i].buffer = b[i]; e[i].size = WGPU_WHOLE_SIZE; }
    WGPUBindGroupDescriptor bd = { 0 }; bd.layout = gl[0]; bd.entryCount = 9; bd.entries = e; WGPUBindGroup g0 = wgpuDeviceCreateBindGroup(dev, &bd);
    WGPUTexture t[2]; WGPUTextureDescriptor td = { 0 }; td.size.width = m->w / 2; td.size.height = m->h; td.size.depthOrArrayLayers = 1; td.format = WGPUTextureFormat_RGBA8Unorm; td.mipLevelCount = td.sampleCount = 1; td.dimension = WGPUTextureDimension_2D; td.usage = WGPUTextureUsage_StorageBinding | WGPUTextureUsage_CopySrc;
    WGPUBindGroupEntry q[2]; memset(q, 0, sizeof q); for (int i = 0; i < 2; i++) { t[i] = wgpuDeviceCreateTexture(dev, &td); q[i].binding = i; q[i].textureView = wgpuTextureCreateView(t[i], 0); }
    bd.layout = gl[1]; bd.entryCount = 2; bd.entries = q; WGPUBindGroup g1 = wgpuDeviceCreateBindGroup(dev, &bd);
    size_t row = (m->w / 2 * 4 + 255) / 256 * 256, size = row * m->h; WGPUBuffer back[4]; unsigned dx = m->count, cx = (m->columns + 7) / 8, cy = (m->rows + 7) / 8;
    WGPUCommandEncoder c = wgpuDeviceCreateCommandEncoder(dev, 0);
    for (int turn = 0; turn < 2; turn++) {
        WGPUComputePassEncoder p = wgpuCommandEncoderBeginComputePass(c, 0); wgpuComputePassEncoderSetBindGroup(p, 0, g0, 0, 0);
        if (!turn) {
            wgpuComputePassEncoderSetPipeline(p, s->p[0]); wgpuComputePassEncoderDispatchWorkgroups(p, dx, 1, 1); wgpuComputePassEncoderSetPipeline(p, s->p[1]); wgpuComputePassEncoderDispatchWorkgroups(p, cx, cy, 1);
            for (unsigned k = 0; k + 1 < m->cap; k++) { wgpuComputePassEncoderSetPipeline(p, s->p[k % 2 ? 3 : 2]); wgpuComputePassEncoderDispatchWorkgroups(p, cx, cy, 1); }
            wgpuComputePassEncoderSetPipeline(p, s->p[4]); wgpuComputePassEncoderDispatchWorkgroups(p, dx, 1, 1);
        }
        wgpuComputePassEncoderSetBindGroup(p, 1, g1, 0, 0); wgpuComputePassEncoderSetPipeline(p, s->p[5 + turn]); wgpuComputePassEncoderDispatchWorkgroups(p, dx, 1, 1); wgpuComputePassEncoderEnd(p);
        for (int i = 0; i < 2; i++) {
            WGPUBufferDescriptor d = { 0 }; d.size = size; d.usage = WGPUBufferUsage_CopyDst | WGPUBufferUsage_MapRead; back[turn * 2 + i] = wgpuDeviceCreateBuffer(dev, &d);
            WGPUTexelCopyTextureInfo from = { 0 }; from.texture = t[i]; from.aspect = WGPUTextureAspect_All; WGPUTexelCopyBufferInfo to = { 0 }; to.buffer = back[turn * 2 + i]; to.layout.bytesPerRow = (unsigned)row; to.layout.rowsPerImage = m->h;
            wgpuCommandEncoderCopyTextureToBuffer(c, &from, &to, &td.size);
        }
    }
    WGPUCommandBuffer cb = wgpuCommandEncoderFinish(c, 0); wgpuQueueSubmit(queue, 1, &cb);
    for (int i = 0; i < 4; i++) {
        int done = 0; WGPUBufferMapCallbackInfo ci = { 0 }; ci.mode = WGPUCallbackMode_AllowSpontaneous; ci.callback = mapped; ci.userdata1 = &done; wgpuBufferMapAsync(back[i], WGPUMapMode_Read, 0, size, ci); while (!done) wgpuDevicePoll(dev, 1, 0);
        const char *r = wgpuBufferGetConstMappedRange(back[i], 0, size); for (unsigned y = 0; y < m->h; y++) memcpy(out + (i * (size_t)m->h + y) * (m->w / 2), r + y * row, m->w / 2 * 4); wgpuBufferDestroy(back[i]);
    }
    for (int i = 0; i < 9; i++) wgpuBufferDestroy(b[i]); for (int i = 0; i < 2; i++) wgpuTextureDestroy(t[i]); free(dirty); free(zero);
}
int main(int n, char **a) {
    WGPUInstanceExtras ex = { 0 }; ex.chain.sType = (WGPUSType)WGPUSType_InstanceExtras; ex.backends = WGPUInstanceBackend_Vulkan; WGPUInstanceDescriptor id = { 0 }; id.nextInChain = &ex.chain; WGPUInstance in = wgpuCreateInstance(&id);
    WGPURequestAdapterOptions o = { 0 }; o.powerPreference = WGPUPowerPreference_HighPerformance; WGPURequestAdapterCallbackInfo ci = { 0 }; ci.mode = WGPUCallbackMode_AllowSpontaneous; ci.callback = got; wgpuInstanceRequestAdapter(in, &o, ci);
    WGPULimits lim = { 0 }; wgpuAdapterGetLimits(adapter, &lim); WGPUDeviceDescriptor dd = { 0 }; dd.requiredLimits = &lim; dd.uncapturedErrorCallbackInfo.callback = bad;
    WGPURequestDeviceCallbackInfo cd = { 0 }; cd.mode = WGPUCallbackMode_AllowSpontaneous; cd.callback = gotd; wgpuAdapterRequestDevice(adapter, &dd, cd); queue = wgpuDeviceGetQueue(dev);
    WGPUBindGroupLayoutEntry e[9]; memset(e, 0, sizeof e); int reads[9] = { 0, 1, 1, 1, 1, 2, 2, 2, 1 };
    for (int i = 0; i < 9; i++) { e[i].binding = i; e[i].visibility = WGPUShaderStage_Compute; e[i].buffer.type = reads[i] == 0 ? WGPUBufferBindingType_Uniform : reads[i] == 1 ? WGPUBufferBindingType_ReadOnlyStorage : WGPUBufferBindingType_Storage; }
    WGPUBindGroupLayoutDescriptor bd = { 0 }; bd.entryCount = 9; bd.entries = e; gl[0] = wgpuDeviceCreateBindGroupLayout(dev, &bd);
    WGPUBindGroupLayoutEntry q[2]; memset(q, 0, sizeof q); for (int i = 0; i < 2; i++) { q[i].binding = i; q[i].visibility = WGPUShaderStage_Compute; q[i].storageTexture.access = WGPUStorageTextureAccess_WriteOnly; q[i].storageTexture.format = WGPUTextureFormat_RGBA8Unorm; q[i].storageTexture.viewDimension = WGPUTextureViewDimension_2D; }
    bd.entryCount = 2; bd.entries = q; gl[1] = wgpuDeviceCreateBindGroupLayout(dev, &bd);
    WGPUPipelineLayoutDescriptor ld = { 0 }; ld.bindGroupLayouts = gl; ld.bindGroupLayoutCount = 1; plain = wgpuDeviceCreatePipelineLayout(dev, &ld); ld.bindGroupLayoutCount = 2; painting = wgpuDeviceCreatePipelineLayout(dev, &ld);
    WGPUShaderModule om = load(a[1]), nm = load(a[2]);
    const char *common[5] = { "boundaries", "distance_init", "distance_to_b", "distance_to_a", "field_seed" }, *half[3] = { "field_top", "field_bottom", "field_both" }, *seeded[3] = { "field_top_seeded", "field_bottom_seeded", "field_both_seeded" };
    Set olds[3], fresh;
    for (int h = 0; h < 3; h++) { for (int i = 0; i < 5; i++) olds[h].p[i] = h ? olds[0].p[i] : pipe(om, common[i], 0); olds[h].p[5] = pipe(om, half[h], 1); olds[h].p[6] = pipe(om, seeded[h], 1); }
    for (int i = 0; i < 5; i++) fresh.p[i] = pipe(nm, common[i], 0); fresh.p[5] = pipe(nm, "field", 1); fresh.p[6] = pipe(nm, "field_seeded", 1);
    int rounds = atoi(a[3]); unsigned long long texels = 0, painted = 0, grads = 0, wrong = 0;
    for (int r = 0; r < rounds; r++) {
        Made m = { 0 }; m.w = 16 * (8 + rnd(40)) + (rnd(3) ? 0 : 2 * rnd(8)); m.h = 16 * (6 + rnd(20)) - (rnd(3) ? 0 : 2 * rnd(8)); m.columns = (m.w + 15) / 16; m.rows = (m.h + 15) / 16;
        m.packed = rnd(2); m.provinces = 40 + rnd(200); m.regions = 3 + rnd(40); m.cap = 2 + rnd(6); m.halves = 1 + rnd(3); m.count = m.columns * m.rows; m.no_color = rnd(1 << 24); m.opacity = rnd(256);
        unsigned *px = malloc(4 * (m.provinces + 1)), *py = malloc(4 * (m.provinces + 1)); for (unsigned i = 1; i < m.provinces; i++) { px[i] = rnd(m.w); py[i] = rnd(m.h); }
        size_t pixels = (size_t)m.w * m.h; m.nids = m.packed ? (pixels + 1) / 2 : pixels; m.ids = calloc(m.nids + 1, 4);
        for (unsigned y = 0; y < m.h; y++) for (unsigned x = 0; x < m.w; x++) {
            unsigned best = ~0u, who = 1;
            for (unsigned i = 1; i < m.provinces; i++) { int dx = abs((int)x - (int)px[i]); if (dx > (int)m.w - dx) dx = m.w - dx; int dy = (int)y - (int)py[i]; unsigned d = dx * dx + dy * dy; if (d < best) { best = d; who = i; } }
            size_t at = (size_t)y * m.w + x; if (m.packed) m.ids[at / 2] |= who << (at % 2 * 16); else m.ids[at] = who;
        }
        m.region_of = calloc(m.provinces, 4); for (unsigned i = 1; i < m.provinces; i++) m.region_of[i] = rnd(4) ? 1 + rnd(m.regions) : 0;
        m.nalpha = 4096; m.alpha = malloc(m.nalpha * 4); for (size_t i = 0; i < m.nalpha; i++) m.alpha[i] = rnd(1u << 31) ^ rnd(1u << 31) << 1;
        m.region = calloc(m.regions + 1, 28); int mode = rnd(3);
        for (unsigned i = 1; i <= m.regions; i++) {
            unsigned *w = m.region + i * 7, most = m.cap * m.cap * 256 < 4000 ? m.cap * m.cap * 256 : 4000; float fill = rnd(2) ? 1.0f : rnd(1000) / 1000.0f;
            w[0] = rnd(1 << 24); w[2] = rnd(5) ? 1 + rnd(most) : 0; w[1] = rnd((unsigned)(m.nalpha - w[2] / 4 - 2)); w[3] = rnd(m.cap); w[4] = rnd(1 << 24) | ((mode == 2 || (mode == 1 && rnd(2))) ? 1u << 24 : 0); if (w[4] >> 24) grads++; w[5] = rnd(512); memcpy(&w[6], &fill, 4);
        }
        size_t all = 4 * (size_t)m.h * (m.w / 2); unsigned *x = malloc(all * 4), *y = malloc(all * 4); run(&olds[m.halves - 1], &m, x); run(&fresh, &m, y);
        for (size_t i = 0; i < all; i++) { if (x[i]) painted++; if (x[i] != y[i]) wrong++; } texels += all;
        free(px); free(py); free(m.ids); free(m.region_of); free(m.alpha); free(m.region); free(x); free(y);
    }
    printf("%d maps, %llu texels, %llu of them painted, %llu areas of one strength: %llu differ\n", rounds, texels, painted, grads, wrong); fflush(stdout); _exit(wrong != 0);
}
