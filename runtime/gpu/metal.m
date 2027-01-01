// Runs the epochs of runtime/gpu on a Metal device, on memory that the host shares.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <stdint.h>
#include <stdio.h>

enum { Memories = 9, EpochsAtOnce = 8, Done = 8, Stop = 7, Asleep = 9, Stuck = 11, QueueHead = 0, QueueLimit = 1 };

static id<MTLDevice> device;
static id<MTLCommandQueue> queue;
static id<MTLComputePipelineState> run, next;
static id<MTLBuffer> buffers[Memories];

static int fail(char *error, size_t room, const char *what, NSError *cause) {
    const char *why = cause.localizedDescription.UTF8String;
    snprintf(error, room, "Metal: %s%s%s", what, why ? ": " : "", why ?: "");
    return 0;
}

static id<MTLComputePipelineState> pipeline(id<MTLLibrary> library, NSString *name, NSError **cause) {
    id<MTLFunction> f = [library newFunctionWithName:name];
    return f ? [device newComputePipelineStateWithFunction:f error:cause] : nil;
}

// Called by one thread at a time.
int saanru_gpu_metal(const char *source, void *const *memory, const size_t *bytes, const void *sizes, size_t size, uint32_t lanes, char *error, size_t room) {
    @autoreleasepool {
        NSError *cause = nil;
        if (!run) {
            device = MTLCreateSystemDefaultDevice();
            if (!device) return fail(error, room, "no device", nil);
            queue = [device newCommandQueue];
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
            id<MTLLibrary> library = [device newLibraryWithSource:@(source) options:options error:&cause];
            if (!library) return fail(error, room, "the program does not compile", cause);
            next = pipeline(library, @"saanru_gpu_next_epoch", &cause);
            run = next ? pipeline(library, @"saanru_gpu_run_lanes", &cause) : nil;
            if (!run) return fail(error, room, "no pipeline", cause);
        }
        for (int i = 0; i < Memories; ++i) {
            if (buffers[i].length == bytes[i]) continue;
            buffers[i] = [device newBufferWithBytesNoCopy:memory[i] length:bytes[i] options:MTLResourceStorageModeShared deallocator:nil];
            if (!buffers[i]) return fail(error, room, "no memory", nil);
        }
        const volatile uint32_t *ctl = memory[0];
        double thin = 0, all = 0;
        int few = 0;
        while (!ctl[Done] && !ctl[Stop]) {
            // Nothing is ready, but the call is not done: this cannot happen.
            if (ctl[QueueHead] == ctl[QueueLimit] && !ctl[Asleep]) return fail(error, room, "lost a task", nil);
            @autoreleasepool {
                id<MTLCommandBuffer> command = [queue commandBuffer];
                // Dispatches of one encoder run one after the other.
                id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
                if (!encoder) return fail(error, room, "no encoder", nil);
                for (int i = 0; i < Memories; ++i) [encoder setBuffer:buffers[i] offset:0 atIndex:i];
                [encoder setBytes:sizes length:size atIndex:9];
                for (int i = 0; i < EpochsAtOnce; ++i) {
                    [encoder setComputePipelineState:run];
                    [encoder dispatchThreads:MTLSizeMake(lanes, 1, 1) threadsPerThreadgroup:MTLSizeMake(run.threadExecutionWidth, 1, 1)];
                    [encoder setComputePipelineState:next];
                    [encoder dispatchThreads:MTLSizeMake(1, 1, 1) threadsPerThreadgroup:MTLSizeMake(1, 1, 1)];
                }
                [encoder endEncoding];
                [command commit];
                [command waitUntilCompleted];
                if (command.status != MTLCommandBufferStatusCompleted) return fail(error, room, "the GPU gave up", command.error);
                // One lane is far slower than a CPU. Without enough tasks for
                // many of them the normal version is done sooner.
                double took = command.GPUEndTime - command.GPUStartTime;
                all += took;
                if (ctl[Asleep] && ctl[Stuck] == ctl[Asleep] && (ctl[Asleep] == lanes || ctl[QueueHead] == ctl[QueueLimit]) && !ctl[Done])
                    return fail(error, room, "too many tasks at once", nil);
                few = ctl[QueueLimit] - ctl[QueueHead] + ctl[Asleep] < lanes / 64 ? few + 1 : 0;
                if (few > 1) thin += took;
                if (thin > 0.01 && thin > all / 2 && !ctl[Done]) return fail(error, room, "too few tasks at once", nil);
            }
        }
    }
    return 1;
}
