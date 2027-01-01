#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <dispatch/dispatch.h>
#include "../compute.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef SAANRU_COMPUTE_STRIDE
#define SAANRU_COMPUTE_STRIDE 1
#endif

enum { CacheSize = 16, MaxConcurrent = 4, MaxKeyBytes = 256 * 1024 };

static id<MTLDevice> device;
static id<MTLCommandQueue> queue;
static dispatch_semaphore_t slots;
static BOOL diagnostics;

static NSObject *cacheLock, *accountingLock;
static NSData *keys[CacheSize];
static id<MTLComputePipelineState> pipelines[CacheSize];
static unsigned victim;
static uint64_t liveBytes, peakBytes;

#ifdef SAANRU_COMPUTE_METAL_TEST
static unsigned failBuffer, compilations;
#endif

static int failure(char *error, size_t capacity, const char *stage, NSError *cause) {
    if (error && capacity) {
        const char *detail = cause.localizedDescription.UTF8String;
        snprintf(error, capacity, "Metal (%s): %s%s%s",
                 device.name.UTF8String ?: "no device", stage,
                 detail ? ": " : "", detail ?: "");
    }
    return 1;
}

static id<MTLComputePipelineState> pipelineFor(const char *source,
                                               char *error, size_t capacity) {
    NSData *key = [NSData dataWithBytes:source length:strlen(source)];
    @synchronized (cacheLock) {
        for (unsigned i = 0; i < CacheSize; ++i)
            if ([keys[i] isEqualToData:key]) return pipelines[i];

        NSString *text = [[NSString alloc] initWithData:key encoding:NSUTF8StringEncoding];
        if (!text) {
            failure(error, capacity, "invalid UTF-8 source", nil);
            return nil;
        }
        MTLCompileOptions *options = [MTLCompileOptions new];
        if (@available(macOS 15.0, *)) {
            options.mathMode = MTLMathModeSafe;
            options.mathFloatingPointFunctions = MTLMathFloatingPointFunctionsPrecise;
        }
#if __MAC_OS_X_VERSION_MIN_REQUIRED < 150000
        else {
            options.fastMathEnabled = NO;
        }
#endif
#ifdef SAANRU_COMPUTE_METAL_TEST
        ++compilations;
#endif
        NSError *cause = nil;
        id<MTLLibrary> library = [device newLibraryWithSource:text options:options error:&cause];
        if (!library) {
            failure(error, capacity, "source compilation failed", cause);
            return nil;
        }
        id<MTLFunction> function = [library newFunctionWithName:@"saanru_compute_map"];
        if (!function || function.functionType != MTLFunctionTypeKernel) {
            failure(error, capacity, "missing kernel saanru_compute_map", nil);
            return nil;
        }
        cause = nil;
        id<MTLComputePipelineState> state =
            [device newComputePipelineStateWithFunction:function error:&cause];
        if (!state) {
            failure(error, capacity, "saanru_compute_map pipeline creation failed", cause);
            return nil;
        }
        if (key.length <= MaxKeyBytes) {
            keys[victim] = key;
            pipelines[victim] = state;
            victim = (victim + 1) % CacheSize;
        }
        return state;
    }
}

static id<MTLBuffer> allocateBuffer(NSUInteger bytes, unsigned index) {
#ifdef SAANRU_COMPUTE_METAL_TEST
    if (failBuffer == index) return nil;
#else
    (void)index;
#endif
    return [device newBufferWithLength:bytes
                               options:MTLResourceStorageModeShared |
                                       MTLResourceHazardTrackingModeTracked];
}

#ifdef SAANRU_COMPUTE_PREFIX
#include "reduce.h"
#define SAANRU_COMPUTE_STRINGIFY_IMPL(x) #x
#define SAANRU_COMPUTE_STRINGIFY(x) SAANRU_COMPUTE_STRINGIFY_IMPL(x)
#define SAANRU_COMPUTE_PASS(input, offset) "#define SAANRU_COMPUTE_INPUT " input "\n#define SAANRU_COMPUTE_OFFSET " offset "\n#define SAANRU_COMPUTE_PREFIX " SAANRU_COMPUTE_STRINGIFY(SAANRU_COMPUTE_PREFIX) "\n" SAANRU_COMPUTE_SHADER

// Each level consumes 256 values per group. Even UINT32_MAX inputs
// need only four levels. Separate encoders order tracked buffer accesses.
static id<MTLBuffer> reduceLevel(id<MTLCommandBuffer> command, id<MTLBuffer> input,
                                  uint32_t n, BOOL first, char *error, size_t capacity) {
    uint32_t groups = 1 + (n - 1) / 256;
    const char *shader = first ? SAANRU_COMPUTE_PASS("uint", "0") : SAANRU_COMPUTE_PASS("ulong", "0");
    id<MTLComputePipelineState> state = pipelineFor(shader, error, capacity);
    if (!state) return nil;
    id<MTLBuffer> totals = allocateBuffer((NSUInteger)groups * 8, 3);
    id<MTLBuffer> prefix = SAANRU_COMPUTE_PREFIX ? allocateBuffer((NSUInteger)n * 8, 4) : nil;
    if (!totals || (SAANRU_COMPUTE_PREFIX && !prefix) || state.maxTotalThreadsPerThreadgroup < 256 ||
        device.maxThreadsPerThreadgroup.width < 256) {
        failure(error, capacity, "reduction buffer or threadgroup unavailable", nil);
        return nil;
    }
    id<MTLComputeCommandEncoder> enc = [command computeCommandEncoder];
    if (!enc) {
        failure(error, capacity, "reduction encoder unavailable", nil);
        return nil;
    }
    [enc setComputePipelineState:state];
    [enc setBuffer:input offset:0 atIndex:0];
    [enc setBuffer:totals offset:0 atIndex:1];
    [enc setBytes:&n length:sizeof(n) atIndex:2];
    if (SAANRU_COMPUTE_PREFIX) [enc setBuffer:prefix offset:0 atIndex:3];
    [enc dispatchThreadgroups:MTLSizeMake(groups, 1, 1) threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];
    [enc endEncoding];
    if (groups == 1) return SAANRU_COMPUTE_PREFIX ? prefix : totals;
    id<MTLBuffer> upper = reduceLevel(command, totals, groups, NO, error, capacity);
    if (!upper || !SAANRU_COMPUTE_PREFIX) return upper;
    state = pipelineFor(SAANRU_COMPUTE_PASS("ulong", "1"), error, capacity);
    if (!state) return nil;
    enc = [command computeCommandEncoder];
    if (!enc) {
        failure(error, capacity, "offset encoder unavailable", nil);
        return nil;
    }
    [enc setComputePipelineState:state];
    [enc setBuffer:prefix offset:0 atIndex:0];
    [enc setBuffer:upper offset:0 atIndex:1];
    [enc setBytes:&n length:sizeof(n) atIndex:2];
    [enc dispatchThreads:MTLSizeMake(n, 1, 1)
        threadsPerThreadgroup:MTLSizeMake(state.threadExecutionWidth, 1, 1)];
    [enc endEncoding];
    return prefix;
}
#endif

typedef struct { size_t width, limit, group; } MapSizing;

static int encodeMap(id<MTLCommandBuffer> command, id<MTLComputePipelineState> state,
                     id<MTLBuffer> src, id<MTLBuffer> dst, uint32_t count,
                     MapSizing *sizing, char *error, size_t capacity) {
    NSUInteger width = state.threadExecutionWidth;
    NSUInteger limit = MIN(state.maxTotalThreadsPerThreadgroup,
                           device.maxThreadsPerThreadgroup.width);
    if (!width || !limit)
        return failure(error, capacity, "invalid threadgroup limits", nil);
    NSUInteger group = MIN(limit, 256u);
    if (group >= width) group -= group % width;

    id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
    if (!encoder) return failure(error, capacity, "compute encoder unavailable", nil);
    [encoder setComputePipelineState:state];
    [encoder setBuffer:src offset:0 atIndex:0];
    [encoder setBuffer:dst offset:0 atIndex:1];
    [encoder setBytes:&count length:sizeof(count) atIndex:2];
#ifdef SAANRU_COMPUTE_TREE_GROUP
    if (limit < SAANRU_COMPUTE_TREE_GROUP) {
        [encoder endEncoding];
        return failure(error, capacity, "tree threadgroup unavailable", nil);
    }
    group = SAANRU_COMPUTE_TREE_GROUP;
    [encoder dispatchThreadgroups:MTLSizeMake(count, 1, 1)
            threadsPerThreadgroup:MTLSizeMake(group, 1, 1)];
#else
    [encoder dispatchThreads:MTLSizeMake(count, 1, 1)
       threadsPerThreadgroup:MTLSizeMake(group, 1, 1)];
#endif
    [encoder endEncoding];
    if (sizing) *sizing = (MapSizing){width, limit, group};
    return 0;
}

static int runMap(const char *source, const void *input, void *output,
                  uint32_t count, char *error, size_t capacity) {
    if (count > device.maxBufferLength / (4 * SAANRU_COMPUTE_STRIDE))
        return failure(error, capacity, "map exceeds maxBufferLength", nil);
    NSUInteger bytes = (NSUInteger)count * 4;
    // A strong local keeps an evicted pipeline alive through encoding.
    id<MTLComputePipelineState> state = pipelineFor(source, error, capacity);
    if (!state) return 1;
    id<MTLBuffer> src = allocateBuffer(bytes * SAANRU_COMPUTE_STRIDE, 1);
    if (!src.contents) return failure(error, capacity, "input allocation failed", nil);
    id<MTLBuffer> dst = allocateBuffer(bytes, 2);
    if (!dst.contents) return failure(error, capacity, "output allocation failed", nil);
    memcpy(src.contents, input, bytes * SAANRU_COMPUTE_STRIDE);

    id<MTLCommandBuffer> command = [queue commandBuffer];
    if (!command) return failure(error, capacity, "command buffer unavailable", nil);
    MapSizing sizing;
    if (encodeMap(command, state, src, dst, count, &sizing, error, capacity)) return 1;
#ifdef SAANRU_COMPUTE_PREFIX
    if (SAANRU_COMPUTE_PREFIX && count > device.maxBufferLength / 8)
        return failure(error, capacity, "scan exceeds maxBufferLength", nil);
    dst = reduceLevel(command, dst, count, YES, error, capacity);
    if (!dst) return 1;
    bytes = SAANRU_COMPUTE_PREFIX ? (NSUInteger)count * 8 : 8;
#endif
    [command commit];
    [command waitUntilCompleted];
    if (command.status != MTLCommandBufferStatusCompleted)
        return failure(error, capacity, "saanru_compute_map execution failed", command.error);
    memcpy(output, dst.contents, bytes);
    if (diagnostics)
        fprintf(stderr, "Metal saanru_compute_map width=%zu limit=%zu group=%zu copied=%zu\n",
                sizing.width, sizing.limit, sizing.group, (size_t)count * 4 * SAANRU_COMPUTE_STRIDE + bytes);
    return 0;
}

static int setupMetal(char *error, size_t capacity) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        cacheLock = [NSObject new];
        accountingLock = [NSObject new];
        device = MTLCreateSystemDefaultDevice();
        queue = [device newCommandQueueWithMaxCommandBufferCount:MaxConcurrent];
        slots = dispatch_semaphore_create(MaxConcurrent);
        diagnostics = getenv("SAANRU_METAL_DIAGNOSTICS") != NULL;
        if (diagnostics && device)
            fprintf(stderr, "Metal device=%s registryID=%llu maxBufferLength=%zu unified=%d\n",
                    device.name.UTF8String, (unsigned long long)device.registryID,
                    (size_t)device.maxBufferLength, device.hasUnifiedMemory);
    });
    if (!device) return failure(error, capacity, "no default Metal device", nil);
    if (!queue || !slots) return failure(error, capacity, "queue setup failed", nil);

    return 0;
}

int saanru_compute_metal(const char *source, const void *input, void *output,
             uint32_t count, char *error, size_t capacity) {
    if (error && capacity) error[0] = 0;
    if (!count) return 0;
    @autoreleasepool {
        if (setupMetal(error, capacity)) return 1;
        if (!source || !*source || !input || !output)
            return failure(error, capacity, "invalid map arguments", nil);
        dispatch_semaphore_wait(slots, DISPATCH_TIME_FOREVER);
        uint64_t requested = (uint64_t)count * 4 * (1 + SAANRU_COMPUTE_STRIDE);
#ifdef SAANRU_COMPUTE_PREFIX
        for (uint64_t level = count; ; ) {
            if (SAANRU_COMPUTE_PREFIX) requested += level * 8;
            level = (level + 255) / 256;
            requested += level * 8;
            if (level == 1) break;
        }
#endif
        @synchronized (accountingLock) {
            liveBytes += requested;
            peakBytes = MAX(peakBytes, liveBytes);
        }
        int result;
        @try {
            @autoreleasepool {
                result = runMap(source, input, output, count, error, capacity);
            }
        } @finally {
            @synchronized (accountingLock) {
                liveBytes -= requested;
                if (diagnostics)
                    fprintf(stderr, "Metal requested live=%llu peak=%llu\n",
                            (unsigned long long)liveBytes, (unsigned long long)peakBytes);
            }
            dispatch_semaphore_signal(slots);
        }
        return result;
    }
}

// Generated legacy hosts may ship with compute.h alone.
#if SAANRU_COMPUTE_STRIDE == 1 && !defined(SAANRU_COMPUTE_PREFIX) && !defined(SAANRU_COMPUTE_TREE_GROUP) && __has_include("../compute_resident.h")
#include "../compute_resident.h"

// Each loaded library owns its registry and uses it as its monitor.
// Avoid registering a process-wide Objective-C class for each generated host.
typedef NSMutableDictionary<NSString *, id> ResidentPair;
static NSMutableDictionary<NSNumber *, ResidentPair *> *resident;

static NSObject *residentMonitor(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{ resident = [NSMutableDictionary new]; });
    return resident;
}

static saanru_compute_metal_handle lastHandle;

// Serialize lookup through completion, including release. Never recycle IDs.
static int withResident(saanru_compute_metal_handle handle, char *error, size_t capacity,
                        int (^action)(ResidentPair *)) {
    if (error && capacity) error[0] = 0;
    @autoreleasepool {
        if (setupMetal(error, capacity)) return 1;
        @synchronized (residentMonitor()) {
            ResidentPair *pair = resident[@(handle)];
            if (!pair) return failure(error, capacity, "invalid resident handle", nil);
            return action(pair);
        }
    }
}

int saanru_compute_metal_create(uint32_t count, saanru_compute_metal_handle *out, char *error, size_t capacity) {
    if (error && capacity) error[0] = 0;
    @autoreleasepool {
        if (setupMetal(error, capacity)) return 1;
#ifdef SAANRU_COMPUTE_RESIDENT_LIMIT
        if (count > SAANRU_COMPUTE_RESIDENT_LIMIT)
            return failure(error, capacity, "count exceeds SAANRU_COMPUTE_RESIDENT_LIMIT", nil);
#endif
        if (!out || *out || !count || count > device.maxBufferLength / 4)
            return failure(error, capacity, "invalid resident size or output", nil);
        @synchronized (residentMonitor()) {
            if (lastHandle == UINT64_MAX)
                return failure(error, capacity, "resident handles exhausted", nil);
            if (!resident) return failure(error, capacity, "resident setup failed", nil);
            id<MTLBuffer> current = allocateBuffer((NSUInteger)count * 4, 1);
            id<MTLBuffer> scratch = allocateBuffer((NSUInteger)count * 4, 2);
            if (!current.contents || !scratch.contents)
                return failure(error, capacity, "resident allocation failed", nil);
            resident[@(++lastHandle)] = [@{@"count": @(count), @"ready": @NO,
                                          @"current": current, @"scratch": scratch} mutableCopy];
            *out = lastHandle;
            return 0;
        }
    }
}

int saanru_compute_metal_upload(saanru_compute_metal_handle handle, const void *input, uint32_t count,
                    char *error, size_t capacity) {
    return withResident(handle, error, capacity, ^int(ResidentPair *pair) {
        if (!input || count != [pair[@"count"] unsignedIntValue])
            return failure(error, capacity, "invalid resident upload", nil);
        memcpy([(id<MTLBuffer>)pair[@"current"] contents], input, (size_t)count * 4);
        pair[@"ready"] = @YES;
        return 0;
    });
}

int saanru_compute_metal_download(saanru_compute_metal_handle handle, void *output, uint32_t count,
                      char *error, size_t capacity) {
    return withResident(handle, error, capacity, ^int(ResidentPair *pair) {
        if (!output || count != [pair[@"count"] unsignedIntValue] || ![pair[@"ready"] boolValue])
            return failure(error, capacity, "invalid or uninitialized resident download", nil);
        memcpy(output, [(id<MTLBuffer>)pair[@"current"] contents], (size_t)count * 4);
        return 0;
    });
}

int saanru_compute_metal_maps(saanru_compute_metal_handle handle, const char *const *sources, size_t stages,
                  char *error, size_t capacity) {
    return withResident(handle, error, capacity, ^int(ResidentPair *pair) {
        if (![pair[@"ready"] boolValue] || !sources || !stages)
            return failure(error, capacity, "invalid or uninitialized resident map", nil);
        dispatch_semaphore_wait(slots, DISPATCH_TIME_FOREVER);
        @try {
            id<MTLCommandBuffer> command = [queue commandBuffer];
            if (!command) return failure(error, capacity, "command buffer unavailable", nil);
            id<MTLBuffer> src = pair[@"current"], dst = pair[@"scratch"];
            for (size_t i = 0; i < stages; ++i) {
                if (!sources[i] || !*sources[i])
                    return failure(error, capacity, "empty resident source", nil);
                id<MTLComputePipelineState> state = pipelineFor(sources[i], error, capacity);
                if (!state || encodeMap(command, state, src, dst, [pair[@"count"] unsignedIntValue], NULL, error, capacity))
                    return 1;
                id<MTLBuffer> tmp = src;
                src = dst;
                dst = tmp;
            }
            // Even stages can overwrite the original input once committed.
            pair[@"ready"] = @NO;
            [command commit];
            [command waitUntilCompleted];
            if (command.status != MTLCommandBufferStatusCompleted)
                return failure(error, capacity, "resident map execution failed", command.error);
            pair[@"current"] = src;
            pair[@"scratch"] = dst;
            pair[@"ready"] = @YES;
            if (diagnostics)
                fprintf(stderr, "Metal resident stages=%zu copied=0\n", stages);
            return 0;
        } @finally {
            dispatch_semaphore_signal(slots);
        }
    });
}

int saanru_compute_metal_release(saanru_compute_metal_handle handle, char *error, size_t capacity) {
    return withResident(handle, error, capacity, ^int(ResidentPair *pair) {
        (void)pair;
        [resident removeObjectForKey:@(handle)];
        return 0;
    });
}
#endif
