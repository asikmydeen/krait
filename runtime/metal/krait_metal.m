#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <dispatch/dispatch.h>
#include "../compute.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef KR_STRIDE
#define KR_STRIDE 1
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

#ifdef KR_METAL_TEST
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
#ifdef KR_METAL_TEST
        ++compilations;
#endif
        NSError *cause = nil;
        id<MTLLibrary> library = [device newLibraryWithSource:text options:options error:&cause];
        if (!library) {
            failure(error, capacity, "source compilation failed", cause);
            return nil;
        }
        id<MTLFunction> function = [library newFunctionWithName:@"kr_map"];
        if (!function || function.functionType != MTLFunctionTypeKernel) {
            failure(error, capacity, "missing kernel kr_map", nil);
            return nil;
        }
        cause = nil;
        id<MTLComputePipelineState> state =
            [device newComputePipelineStateWithFunction:function error:&cause];
        if (!state) {
            failure(error, capacity, "kr_map pipeline creation failed", cause);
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
#ifdef KR_METAL_TEST
    if (failBuffer == index) return nil;
#else
    (void)index;
#endif
    return [device newBufferWithLength:bytes
                               options:MTLResourceStorageModeShared |
                                       MTLResourceHazardTrackingModeTracked];
}

#ifdef KR_PREFIX
#include "reduce.h"
#define KR_STRINGIFY_IMPL(x) #x
#define KR_STRINGIFY(x) KR_STRINGIFY_IMPL(x)
#define KR_PASS(input, offset) "#define KR_INPUT " input "\n#define KR_OFFSET " offset "\n#define KR_PREFIX " KR_STRINGIFY(KR_PREFIX) "\n" KR_SHADER

// Each level consumes 256 values per group. Even UINT32_MAX inputs
// need only four levels. Separate encoders order tracked buffer accesses.
static id<MTLBuffer> reduceLevel(id<MTLCommandBuffer> command, id<MTLBuffer> input,
                                  uint32_t n, BOOL first, char *error, size_t capacity) {
    uint32_t groups = 1 + (n - 1) / 256;
    const char *shader = first ? KR_PASS("uint", "0") : KR_PASS("ulong", "0");
    id<MTLComputePipelineState> state = pipelineFor(shader, error, capacity);
    if (!state) return nil;
    id<MTLBuffer> totals = allocateBuffer((NSUInteger)groups * 8, 3);
    id<MTLBuffer> prefix = KR_PREFIX ? allocateBuffer((NSUInteger)n * 8, 4) : nil;
    if (!totals || (KR_PREFIX && !prefix) || state.maxTotalThreadsPerThreadgroup < 256 ||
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
    if (KR_PREFIX) [enc setBuffer:prefix offset:0 atIndex:3];
    [enc dispatchThreadgroups:MTLSizeMake(groups, 1, 1) threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];
    [enc endEncoding];
    if (groups == 1) return KR_PREFIX ? prefix : totals;
    id<MTLBuffer> upper = reduceLevel(command, totals, groups, NO, error, capacity);
    if (!upper || !KR_PREFIX) return upper;
    state = pipelineFor(KR_PASS("ulong", "1"), error, capacity);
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

static int runMap(const char *source, const void *input, void *output,
                  uint32_t count, char *error, size_t capacity) {
    if (count > device.maxBufferLength / (4 * KR_STRIDE))
        return failure(error, capacity, "map exceeds maxBufferLength", nil);
    NSUInteger bytes = (NSUInteger)count * 4;
    // A strong local keeps an evicted pipeline alive through encoding.
    id<MTLComputePipelineState> state = pipelineFor(source, error, capacity);
    if (!state) return 1;
    NSUInteger width = state.threadExecutionWidth;
    NSUInteger limit = MIN(state.maxTotalThreadsPerThreadgroup,
                           device.maxThreadsPerThreadgroup.width);
    if (!width || !limit)
        return failure(error, capacity, "invalid threadgroup limits", nil);
    NSUInteger group = MIN(limit, 256u);
    if (group >= width) group -= group % width;

    id<MTLBuffer> src = allocateBuffer(bytes * KR_STRIDE, 1);
    if (!src.contents) return failure(error, capacity, "input allocation failed", nil);
    id<MTLBuffer> dst = allocateBuffer(bytes, 2);
    if (!dst.contents) return failure(error, capacity, "output allocation failed", nil);
    memcpy(src.contents, input, bytes * KR_STRIDE);

    id<MTLCommandBuffer> command = [queue commandBuffer];
    if (!command) return failure(error, capacity, "command buffer unavailable", nil);
    id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
    if (!encoder) return failure(error, capacity, "compute encoder unavailable", nil);
    [encoder setComputePipelineState:state];
    [encoder setBuffer:src offset:0 atIndex:0];
    [encoder setBuffer:dst offset:0 atIndex:1];
    [encoder setBytes:&count length:sizeof(count) atIndex:2];
#ifdef KR_TREE_GROUP
    if (limit < KR_TREE_GROUP) {
        [encoder endEncoding];
        return failure(error, capacity, "tree threadgroup unavailable", nil);
    }
    group = KR_TREE_GROUP;
    [encoder dispatchThreadgroups:MTLSizeMake(count, 1, 1)
            threadsPerThreadgroup:MTLSizeMake(group, 1, 1)];
#else
    [encoder dispatchThreads:MTLSizeMake(count, 1, 1)
       threadsPerThreadgroup:MTLSizeMake(group, 1, 1)];
#endif
    [encoder endEncoding];
#ifdef KR_PREFIX
    if (KR_PREFIX && count > device.maxBufferLength / 8)
        return failure(error, capacity, "scan exceeds maxBufferLength", nil);
    dst = reduceLevel(command, dst, count, YES, error, capacity);
    if (!dst) return 1;
    bytes = KR_PREFIX ? (NSUInteger)count * 8 : 8;
#endif
    [command commit];
    [command waitUntilCompleted];
    if (command.status != MTLCommandBufferStatusCompleted)
        return failure(error, capacity, "kr_map execution failed", command.error);
    memcpy(output, dst.contents, bytes);
    if (diagnostics)
        fprintf(stderr, "Metal kr_map width=%zu limit=%zu group=%zu copied=%zu\n",
                (size_t)width, (size_t)limit, (size_t)group, (size_t)count * 4 * KR_STRIDE + bytes);
    return 0;
}

int kr_metal(const char *source, const void *input, void *output,
             uint32_t count, char *error, size_t capacity) {
    if (error && capacity) error[0] = 0;
    if (!count) return 0;
    @autoreleasepool {
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            cacheLock = [NSObject new];
            accountingLock = [NSObject new];
            device = MTLCreateSystemDefaultDevice();
            queue = [device newCommandQueueWithMaxCommandBufferCount:MaxConcurrent];
            slots = dispatch_semaphore_create(MaxConcurrent);
            diagnostics = getenv("KRAIT_METAL_DIAGNOSTICS") != NULL;
            if (diagnostics && device)
                fprintf(stderr, "Metal device=%s registryID=%llu maxBufferLength=%zu unified=%d\n",
                        device.name.UTF8String, (unsigned long long)device.registryID,
                        (size_t)device.maxBufferLength, device.hasUnifiedMemory);
        });
        if (!source || !*source || !input || !output)
            return failure(error, capacity, "invalid map arguments", nil);
        if (!device) return failure(error, capacity, "no default Metal device", nil);
        if (!queue || !slots) return failure(error, capacity, "queue setup failed", nil);

        dispatch_semaphore_wait(slots, DISPATCH_TIME_FOREVER);
        uint64_t requested = (uint64_t)count * 4 * (1 + KR_STRIDE);
#ifdef KR_PREFIX
        for (uint64_t level = count; ; ) {
            if (KR_PREFIX) requested += level * 8;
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
