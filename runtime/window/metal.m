/* What draws on the Mac: Metal, into a layer that the view of the window has. */
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#include <stdatomic.h>

/* What is a `kw_shape`, a `kw_stop_of` and a `kw_put` in shared.h has other names here. */
static NSString* const mt_shader = @"\n\
#include <metal_stdlib>\n\
using namespace metal;\n\
struct Shape { float4 box, radius, color, clip, clip_radius, widths, more, uv, from; float4 sides[4]; };\n\
struct Stop { float4 color, place; };\n\
struct Out { float4 at [[position]]; float2 p; float2 uv; uint i [[flat]]; };\n\
vertex Out kw_vertex(uint v [[vertex_id]], uint i [[instance_id]], constant Shape* shapes [[buffer(0)]], constant float4& view [[buffer(1)]]) {\n\
  constant Shape& s = shapes[i]; float2 c = float2(v & 1, v >> 1); float out = s.more.y;\n\
  float2 lo = s.box.xy - out, hi = s.box.xy + s.box.zw + out;\n\
  lo = max(lo, s.clip.xy); hi = max(min(hi, s.clip.zw), lo);\n\
  float2 p = mix(lo, hi, c); Out o; o.p = p; o.i = i;\n\
  o.uv = mix(s.uv.xy, s.uv.zw, (p - s.box.xy) / max(s.box.zw, 1e-4));\n\
  o.at = float4((p - view.xy) / view.zw * float2(2, -2) + float2(-1, 1), 0, 1); return o; }\n\
static float edge(float2 p, float2 half_size, float4 r) {\n\
  float2 q = p; float k = q.x < 0 ? (q.y < 0 ? r.x : r.w) : (q.y < 0 ? r.y : r.z);\n\
  float2 d = abs(q) - half_size + k; return min(max(d.x, d.y), 0.0) + length(max(d, 0.0)) - k; }\n\
static float cover(float d) { return saturate(0.5 - d); }\n\
static float4 above(float4 a, float4 b) { return a + b * (1 - a.a); }\n\
static float4 ready(float4 c) { return float4(c.rgb * c.a, c.a); }\n\
static float ramp(float x) { float t = 1 / (1 + 0.3275911 * abs(x)); float e = 1 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-x * x); return x < 0 ? -e : e; }\n\
static float blurred(float2 p, float2 h, float4 r, float sigma) {\n\
  if (sigma < 0.25) return cover(edge(p, h, r));\n\
  /* Along y only where the box is, so that no line begins or ends there with a step. */\n\
  float a = clamp(-3 * sigma, p.y - h.y, p.y + h.y), b = clamp(3 * sigma, p.y - h.y, p.y + h.y); const int N = 12; float each = (b - a) / N, sum = 0;\n\
  for (int k = 0; k < N; k++) {\n\
    float t = a + (k + 0.5) * each, y = p.y - t; float g = exp(-0.5 * t * t / (sigma * sigma)) * each / (sigma * 2.50662827);\n\
    float kl = y < 0 ? r.x : r.w, kr = y < 0 ? r.y : r.z;\n\
    float dl = max(abs(y) - (h.y - kl), 0.0), dr = max(abs(y) - (h.y - kr), 0.0);\n\
    float left = -h.x + (kl - sqrt(max(kl * kl - dl * dl, 0.0))), right = h.x - (kr - sqrt(max(kr * kr - dr * dr, 0.0)));\n\
    sum += g * 0.5 * (ramp((right - p.x) / (sigma * 1.41421356)) - ramp((left - p.x) / (sigma * 1.41421356)));\n\
  } return sum; }\n\
fragment float4 kw_fragment(Out in [[stage_in]], constant Shape* shapes [[buffer(0)]], constant Stop* stops [[buffer(1)]], texture2d<float> gray [[texture(0)]], texture2d<float> picture [[texture(1)]], texture2d<float> photo [[texture(2)]]) {\n\
  constant Shape& s = shapes[in.i]; constexpr sampler near(filter::nearest);\n\
  int kind = int(s.more.x); float2 p = in.p - s.box.xy - s.box.zw / 2, h = s.box.zw / 2;\n\
  float2 mid = (s.clip.xy + s.clip.zw) / 2; float shown = any(s.clip_radius > 0) ? cover(edge(in.p - mid, (s.clip.zw - s.clip.xy) / 2, s.clip_radius)) : 1;\n\
  float4 out = 0;\n\
  if (kind == 3) out = ready(s.color) * gray.sample(near, in.uv).r;\n\
  else if (kind == 7) { float2 a = s.uv.xy, b = s.uv.zw - a, q = in.p - a; out = ready(s.color) * cover(length(q - b * saturate(dot(q, b) / max(dot(b, b), 1e-4))) - s.more.z); }\n\
  else if (kind == 4) out = picture.sample(near, in.uv) * s.color.a;\n\
  else if (kind == 20) { constexpr sampler soft(filter::linear, mip_filter::linear); float4 b = s.sides[0]; out = photo.sample(soft, in.uv) * s.color.a * cover(edge(in.p - b.xy - b.zw / 2, b.zw / 2, s.radius)); }\n\
  else if (kind == 1) { float2 c = float2(s.uv.x, s.uv.y); out = ready(s.color) * blurred(p - c, h + s.uv.z, max(s.radius + (s.uv.z > 0 ? select(float4(0), float4(s.uv.z), s.radius > 0) : float4(s.uv.z)), 0.0), s.more.z) * (1 - cover(edge(p, h, s.radius))); }\n\
  else if (kind == 2) { float2 c = float2(s.uv.x, s.uv.y); out = ready(s.color) * (1 - blurred(p - c, max(h - s.uv.z, 0.0), max(s.radius - s.uv.z, 0.0), s.more.z)) * cover(edge(p, h, s.radius)); }\n\
  else {\n\
    float whole = cover(edge(p, h, s.radius)); float4 fill = ready(s.color);\n\
    if (kind >= 5) {\n\
      float a = s.more.z; float2 dir = float2(sin(a), -cos(a)); float len = abs(s.box.z * dir.x) + abs(s.box.w * dir.y); float t = kind == 6 ? length((p + h - s.uv.xy) / s.uv.zw) : dot(p, dir) / max(len, 1e-4) + 0.5;\n\
      int n = int(s.more.w); constant Stop* c = stops + int(s.from.x); float4 g = ready(c[0].color);\n\
      for (int k = 1; k < n; k++) { float a = c[k - 1].place.x, b = c[k].place.x; g = mix(g, ready(c[k].color), t >= b ? 1.0 : saturate((t - a) / max(b - a, 1e-5)) * step(a, t)); }\n\
      fill = above(g, fill); }\n\
    float4 w = s.widths;\n\
    if (any(w > 0)) {\n\
      float2 lo = -h + w.wx, hi = h - w.yz; float2 c = (lo + hi) / 2;\n\
      float4 r = max(s.radius - float4(max(w.x, w.w), max(w.x, w.y), max(w.z, w.y), max(w.z, w.w)), 0.0);\n\
      float inner = all(hi > lo) ? cover(edge(p - c, (hi - lo) / 2, r)) : 0;\n\
      float4 far = float4(p.y + h.y, h.x - p.x, h.y - p.y, p.x + h.x) / max(w, 1e-4); far = select(far, float4(1e9), w <= 0);\n\
      int side = 0; for (int k = 1; k < 4; k++) if (far[k] < far[side]) side = k;\n\
      fill = above(ready(s.sides[side]) * (1 - inner), fill); }\n\
    out = fill * whole; }\n\
  return out * shown; }\n\
struct Filter { float4 what, color; };\n\
struct Put { float4x4 matrix; float4 box, uv, view, clip, clip_radius, more, radius, last; Filter filters[8]; };\n\
struct PutOut { float4 at [[position]]; float2 q; float2 uv; };\n\
struct Mixed { float4 color [[color(0), index(0)]]; float4 cover [[color(0), index(1)]]; };\n\
static float4 filtered(float4 c, constant Filter* f, int n) {\n\
  if (n == 0) return c; float3 x = c.a > 0 ? c.rgb / c.a : float3(0); float a = c.a;\n\
  for (int k = 0; k < n; k++) {\n\
    float v = f[k].what.y; float gray = dot(x, float3(0.2126, 0.7152, 0.0722));\n\
    switch (int(f[k].what.x)) {\n\
    case 2: x *= v; break;\n\
    case 3: x = (x - 0.5) * v + 0.5; break;\n\
    case 4: x = mix(x, float3(gray), saturate(v)); break;\n\
    case 5: { float s = sin(v * M_PI_F / 180), o = cos(v * M_PI_F / 180);\n\
      x = float3(dot(x, float3(0.213 + o * 0.787 - s * 0.213, 0.715 - o * 0.715 - s * 0.715, 0.072 - o * 0.072 + s * 0.928)),\n\
        dot(x, float3(0.213 - o * 0.213 + s * 0.143, 0.715 + o * 0.285 + s * 0.140, 0.072 - o * 0.072 - s * 0.283)),\n\
        dot(x, float3(0.213 - o * 0.213 - s * 0.787, 0.715 - o * 0.715 + s * 0.715, 0.072 + o * 0.928 + s * 0.072))); break; }\n\
    case 6: x = mix(x, 1 - x, saturate(v)); break;\n\
    case 7: x = mix(float3(dot(x, float3(0.213, 0.715, 0.072))), x, v); break;\n\
    case 8: { float t = 1 - saturate(v);\n\
      x = float3(dot(x, float3(0.393 + 0.607 * t, 0.769 - 0.769 * t, 0.189 - 0.189 * t)), dot(x, float3(0.349 - 0.349 * t, 0.686 + 0.314 * t, 0.168 - 0.168 * t)), dot(x, float3(0.272 - 0.272 * t, 0.534 - 0.534 * t, 0.131 + 0.869 * t))); break; }\n\
    case 9: a *= saturate(v); break;\n\
    }\n\
    x = saturate(x); }\n\
  return float4(x * a, a); }\n\
vertex PutOut kw_put_vertex(uint v [[vertex_id]], constant Put& s [[buffer(0)]]) {\n\
  float2 c = float2(v & 1, v >> 1), q = mix(s.box.xy, s.box.zw, c); float4 r = s.matrix * float4(q, 0, 1);\n\
  PutOut o; o.q = q; o.uv = mix(s.uv.xy, s.uv.zw, c); float2 t = (r.xy - s.view.xy * r.w) / s.view.zw;\n\
  o.at = float4(t.x * 2 - r.w, r.w - t.y * 2, 0, r.w); return o; }\n\
static float clipped(constant Put& s, float2 p) {\n\
  float2 mid = (s.clip.xy + s.clip.zw) / 2, h = (s.clip.zw - s.clip.xy) / 2; if (any(s.clip_radius > 0)) return cover(edge(p - mid, h, s.clip_radius)); return all(abs(p - mid) <= h) ? 1 : 0; }\n\
/* A layer: `more` is its opacity and how many filters there are. */\n\
fragment float4 kw_put_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge);\n\
  return filtered(t.sample(soft, in.uv), s.filters, int(s.more.y)) * s.more.x * clipped(s, in.at.xy + s.view.xy); }\n\
/* Glass: what is behind it, bent at the edge as by a thick pane with a round rim, which also catches some light. */\n\
fragment Mixed kw_glass_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge);\n\
  float2 mid = (s.box.xy + s.box.zw) / 2, h = (s.box.zw - s.box.xy) / 2, p = in.q - mid; float d = edge(p, h, s.radius), whole = cover(d) * clipped(s, in.at.xy + s.view.xy);\n\
  float2 per = s.uv.zw, uv = (in.at.xy + s.view.xy - s.uv.xy) * per; float4 c; float bend = s.more.z;\n\
  if (bend > 0) {\n\
    float wide = min(bend, min(h.x, h.y)); float k = saturate(1 + d / wide);\n\
    float2 n = float2(edge(p + float2(0.5, 0), h, s.radius) - edge(p - float2(0.5, 0), h, s.radius), edge(p + float2(0, 0.5), h, s.radius) - edge(p - float2(0, 0.5), h, s.radius));\n\
    n = length(n) > 1e-4 ? normalize(n) : float2(0);\n\
    float far = (1 - sqrt(max(1 - k * k, 0.0))) * wide; float2 by = -n * far * per;\n\
    float4 g = t.sample(soft, min(uv + by, s.last.xy)); c = float4(t.sample(soft, min(uv + by * 0.94, s.last.xy)).r, g.g, t.sample(soft, min(uv + by * 1.06, s.last.xy)).b, g.a);\n\
    c = filtered(c, s.filters, int(s.more.y));\n\
    float rim = saturate(1 + d / (1.5 * s.more.w)); float light = dot(n, normalize(float2(-0.6, -0.8)));\n\
    float shine = rim * (0.12 + 0.55 * pow(max(light, 0.0), 1.5) + 0.3 * pow(max(-light, 0.0), 2.0)) + 0.05 * k * k;\n\
    c = c * (1 - shine) + float4(shine);\n\
  } else c = filtered(t.sample(soft, min(uv, s.last.xy)), s.filters, int(s.more.y));\n\
  Mixed o; o.color = c * whole; o.cover = float4(whole); return o; }\n\
/* One picture made from another: `more` is what to do, the direction of a blur in the picture and how wide it is. */\n\
fragment float4 kw_pass_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]], texture2d<float> shade [[texture(1)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge); int what = int(s.more.x); float2 lo = s.clip.xy, hi = s.clip.zw;\n\
  if (what == 0) return filtered(t.sample(soft, clamp(in.uv, lo, hi)), s.filters, int(s.radius.x));\n\
  if (what == 1) {\n\
    float2 by = s.more.yz; float w = s.more.w; float4 sum = t.sample(soft, clamp(in.uv, lo, hi)); float all = 1; int n = int(ceil(w * 3));\n\
    for (int k = 1; k <= n; k += 2) {\n\
      float a = exp(-0.5 * k * k / (w * w)), b = exp(-0.5 * (k + 1) * (k + 1) / (w * w)), g = a + b, o = k + b / g; all += 2 * g;\n\
      sum += g * (t.sample(soft, clamp(in.uv + by * o, lo, hi)) + t.sample(soft, clamp(in.uv - by * o, lo, hi))); }\n\
    return sum / all; }\n\
  float2 q = in.uv - s.more.yz; float a = all(q >= lo) && all(q <= hi) ? shade.sample(soft, s.radius.xy + (q - lo) / max(hi - lo, 1e-6) * s.radius.zw).a : 0; float4 c = s.filters[0].color;\n\
  return above(t.sample(soft, in.uv), float4(c.rgb * c.a, c.a) * a); }\n";

struct gpu_texture { id<MTLTexture> t; int w, h, format; uint64_t number; };

static id<MTLDevice> mt_device;
static id<MTLCommandQueue> mt_queue;
static CAMetalLayer* mt_layer;                  /* its size is of the main thread */
static id<CAMetalDrawable> mt_waiting;          /* with the lock: drawn for a window that is being resized */
/* Only for the program: */
static id<MTLRenderPipelineState> mt_shapes, mt_layers, mt_glass, mt_passes, mt_fine_passes;
static dispatch_semaphore_t mt_free;            /* how many frames can begin before one is done */
static id<MTLBuffer> mt_shape_buffers[3], mt_stop_buffers[3];
static int mt_turn;                             /* which of these the frame has */
static id<MTLCommandBuffer> mt_commands;
static id<MTLRenderCommandEncoder> mt_encoder;
static id<CAMetalDrawable> mt_drawable;
static gpu_texture mt_screen;                   /* what `gpu_begin` gives */
static bool mt_is_shot;
/* Of the pass: */
static int mt_format;
static bool mt_has_shapes;                      /* what shapes need is set, with this view and this texture for photos */
static kw_v4 mt_view;
static const gpu_texture* mt_photo;

/* ---- For window.m, on the main thread. */
static CAMetalLayer* mt_open(void) {
    mt_device = MTLCreateSystemDefaultDevice();
    if (!mt_device) { fprintf(stderr, "error: the window needs Metal, which this computer does not have\n"); exit(2); }
    mt_queue = [mt_device newCommandQueue];
    mt_layer = [CAMetalLayer layer];
    mt_layer.device = mt_device;
    mt_layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
    mt_layer.presentsWithTransaction = YES;
    mt_layer.contentsGravity = kCAGravityTopLeft;
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    mt_layer.colorspace = space;
    CGColorSpaceRelease(space);
    return mt_layer;
}
static void mt_resize(double w, double h, double scale) {
    mt_layer.contentsScale = scale;
    mt_layer.drawableSize = CGSizeMake(round(w * scale), round(h * scale));
}
/* Shows the frame that was made for a new size, if nobody did that yet. */
static void mt_show_waiting(void) {
    pthread_mutex_lock(&kw_lock);
    id<CAMetalDrawable> d = mt_waiting;
    mt_waiting = nil;
    pthread_mutex_unlock(&kw_lock);
    [d present];
}

/* On the thread of the program, before it draws. */
static void mt_prepare(void) {
    NSError* why = nil;
    id<MTLLibrary> lib = [mt_device newLibraryWithSource:mt_shader options:nil error:&why];
    if (!lib) { fprintf(stderr, "error: the window cannot draw: %s\n", why.localizedDescription.UTF8String); exit(2); }
    MTLRenderPipelineDescriptor* d = [MTLRenderPipelineDescriptor new];
    d.vertexFunction = [lib newFunctionWithName:@"kw_vertex"];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_fragment"];
    d.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm;
    d.colorAttachments[0].blendingEnabled = YES;
    d.colorAttachments[0].sourceRGBBlendFactor = MTLBlendFactorOne;
    d.colorAttachments[0].sourceAlphaBlendFactor = MTLBlendFactorOne;
    d.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    d.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    mt_shapes = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.vertexFunction = [lib newFunctionWithName:@"kw_put_vertex"];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_put_fragment"];
    if (mt_shapes) mt_layers = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_glass_fragment"];
    d.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSource1Color;
    d.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSource1Alpha;
    if (mt_layers) mt_glass = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_pass_fragment"];
    d.colorAttachments[0].blendingEnabled = NO;
    if (mt_glass) mt_passes = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA16Float;
    if (mt_passes) mt_fine_passes = [mt_device newRenderPipelineStateWithDescriptor:d error:&why];
    if (!mt_fine_passes) { fprintf(stderr, "error: the window cannot draw: %s\n", why.localizedDescription.UTF8String); exit(2); }
    mt_free = dispatch_semaphore_create(3);
}

/* ---- Textures. */
static gpu_texture* gpu_texture_new(int w, int h, int format, int use) {
    @autoreleasepool {
        MTLPixelFormat f = format == GPU_FINE ? MTLPixelFormatRGBA16Float : format == GPU_GRAY ? MTLPixelFormatR8Unorm : MTLPixelFormatBGRA8Unorm;
        MTLTextureDescriptor* d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:f width:(NSUInteger)w height:(NSUInteger)h mipmapped:(use & GPU_MIPS) != 0];
        if (use & GPU_TARGET) {
            d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
            d.storageMode = use & GPU_READ ? MTLStorageModeShared : MTLStorageModePrivate;
        }
        id<MTLTexture> t = [mt_device newTextureWithDescriptor:d];
        gpu_texture* g = t ? calloc(1, sizeof *g) : NULL;
        if (!g) return NULL;
        static _Atomic uint64_t number;
        g->t = t;
        g->w = w;
        g->h = h;
        g->format = format;
        g->number = ++number;
        return g;
    }
}
/* A frame that uses it holds it, too. */
static void gpu_texture_free(gpu_texture* t) { t->t = nil; free(t); }
static void gpu_texture_fill(gpu_texture* t, int x, int y, int w, int h, const void* pixels, size_t bytes_per_row) {
    @autoreleasepool {
        [t->t replaceRegion:MTLRegionMake2D((NSUInteger)x, (NSUInteger)y, (NSUInteger)w, (NSUInteger)h) mipmapLevel:0 withBytes:pixels bytesPerRow:bytes_per_row];
        if (t->t.mipmapLevelCount < 2) return;
        id<MTLCommandBuffer> commands = [mt_queue commandBuffer];
        id<MTLBlitCommandEncoder> e = [commands blitCommandEncoder];
        [e generateMipmapsForTexture:t->t];
        [e endEncoding];
        [commands commit];
        [commands waitUntilCompleted];
    }
}
static void gpu_texture_read(gpu_texture* t, void* pixels, size_t bytes_per_row) {
    [mt_commands waitUntilCompleted];
    [t->t getBytes:pixels bytesPerRow:bytes_per_row fromRegion:MTLRegionMake2D(0, 0, (NSUInteger)t->w, (NSUInteger)t->h) mipmapLevel:0];
}
static int gpu_texture_width(const gpu_texture* t) { return t->w; }
static int gpu_texture_height(const gpu_texture* t) { return t->h; }
static int gpu_texture_format(const gpu_texture* t) { return t->format; }
static size_t gpu_texture_bytes(const gpu_texture* t) { return t->t.allocatedSize; }
static uint64_t gpu_texture_number(const gpu_texture* t) { return t->number; }

/* ---- Frames. */
static void mt_copy(id<MTLBuffer> __strong* to, const void* from, size_t bytes) {
    if (!*to || (*to).length < bytes) *to = [mt_device newBufferWithLength:MAX(bytes, 256) * 2 options:MTLResourceStorageModeShared | MTLResourceCPUCacheModeWriteCombined];
    if (bytes) memcpy((*to).contents, from, bytes);
}
static gpu_texture* gpu_begin(const kw_shape* shapes, size_t shape_count, const kw_stop_of* stops, size_t stop_count, int w, int h, bool is_shot) {
    @autoreleasepool {
        dispatch_semaphore_wait(mt_free, DISPATCH_TIME_FOREVER);
        mt_turn = (mt_turn + 1) % 3;
        mt_copy(&mt_shape_buffers[mt_turn], shapes, shape_count * sizeof *shapes);
        mt_copy(&mt_stop_buffers[mt_turn], stops, stop_count * sizeof *stops);
        mt_is_shot = is_shot;
        mt_drawable = is_shot ? nil : [mt_layer nextDrawable];
        mt_screen.t = mt_drawable.texture;
        if (is_shot) {
            MTLTextureDescriptor* d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:(NSUInteger)w height:(NSUInteger)h mipmapped:NO];
            d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
            d.storageMode = MTLStorageModeShared;
            mt_screen.t = [mt_device newTextureWithDescriptor:d];
        }
        mt_commands = [mt_queue commandBuffer];
        dispatch_semaphore_t done = mt_free;
        [mt_commands addCompletedHandler:^(id<MTLCommandBuffer> c) {
            if (!is_shot) kw_gpu_took(c.GPUEndTime - c.GPUStartTime);
            dispatch_semaphore_signal(done);
        }];
        if (!mt_screen.t) return NULL;
        mt_screen.w = (int)mt_screen.t.width;
        mt_screen.h = (int)mt_screen.t.height;
        return &mt_screen;
    }
}
static void gpu_pass(gpu_texture* target, int w, int h, const kw_v4* clear) {
    @autoreleasepool {
        MTLRenderPassDescriptor* pass = [MTLRenderPassDescriptor renderPassDescriptor];
        pass.colorAttachments[0].texture = target->t;
        pass.colorAttachments[0].loadAction = clear ? MTLLoadActionClear : MTLLoadActionLoad;
        if (clear) pass.colorAttachments[0].clearColor = MTLClearColorMake(clear->x, clear->y, clear->z, clear->w);
        pass.colorAttachments[0].storeAction = MTLStoreActionStore;
        mt_encoder = [mt_commands renderCommandEncoderWithDescriptor:pass];
        [mt_encoder setViewport:(MTLViewport){ 0, 0, w, h, 0, 1 }];
        mt_format = target->format;
        mt_has_shapes = false;
    }
}
static void gpu_shapes(size_t first, size_t count, const kw_v4* view, gpu_texture* gray, gpu_texture* colors, gpu_texture* photo) {
    @autoreleasepool {
        if (!mt_has_shapes || memcmp(&mt_view, view, sizeof mt_view)) {
            [mt_encoder setRenderPipelineState:mt_shapes];
            [mt_encoder setVertexBuffer:mt_shape_buffers[mt_turn] offset:0 atIndex:0];
            [mt_encoder setVertexBytes:view length:sizeof *view atIndex:1];
            [mt_encoder setFragmentBuffer:mt_shape_buffers[mt_turn] offset:0 atIndex:0];
            [mt_encoder setFragmentBuffer:mt_stop_buffers[mt_turn] offset:0 atIndex:1];
            [mt_encoder setFragmentTexture:gray->t atIndex:0];
            [mt_encoder setFragmentTexture:colors->t atIndex:1];
            mt_has_shapes = true;
            mt_view = *view;
            mt_photo = NULL;
        }
        if (!photo) photo = colors;
        if (mt_photo != photo) [mt_encoder setFragmentTexture:photo->t atIndex:2];
        mt_photo = photo;
        [mt_encoder drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4 instanceCount:count baseInstance:first];
    }
}
static void gpu_put(int how, const kw_put* s, gpu_texture* from, gpu_texture* shade) {
    @autoreleasepool {
        [mt_encoder setRenderPipelineState:how == PUT_LAYER ? mt_layers : how == PUT_GLASS ? mt_glass : mt_format == GPU_FINE ? mt_fine_passes : mt_passes];
        [mt_encoder setVertexBytes:s length:sizeof *s atIndex:0];
        [mt_encoder setFragmentBytes:s length:sizeof *s atIndex:0];
        [mt_encoder setFragmentTexture:from->t atIndex:0];
        if (how == PUT_PASS) [mt_encoder setFragmentTexture:(shade ? shade : from)->t atIndex:1];
        [mt_encoder drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4];
        mt_has_shapes = false;
    }
}
static void gpu_pass_end(void) {
    @autoreleasepool {
        [mt_encoder endEncoding];
        mt_encoder = nil;
    }
}
static void gpu_end(int64_t size_number) {
    @autoreleasepool {
        [mt_commands commit];
        if (mt_is_shot) return;
        [mt_commands waitUntilScheduled];
        id<CAMetalDrawable> drawable = mt_drawable;
        mt_drawable = nil;
        mt_screen.t = nil;
        pthread_mutex_lock(&kw_lock);
        bool is_new = size_number > kw_shown_size;
        if (is_new) {
            kw_shown_size = size_number;
            mt_waiting = drawable;
            pthread_cond_broadcast(&kw_drawn);
        }
        pthread_mutex_unlock(&kw_lock);
        /* Metal shows it with the size of the window. If nobody waited for it, it is shown now. */
        if (is_new) dispatch_async(dispatch_get_main_queue(), ^{ mt_show_waiting(); });
        else if (mt_layer.presentsWithTransaction) dispatch_async(dispatch_get_main_queue(), ^{ [drawable present]; });
        else [drawable present];
    }
}
