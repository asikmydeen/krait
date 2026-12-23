// Compiled only on explicit request by nvcc. kr_scalar is supplied by Krait.
#include <cuda_runtime.h>
#include <stdint.h>
#include <stdio.h>

__global__ void kr_map(const uint32_t *in, uint32_t *out, uint32_t n) {
    size_t i = (size_t)blockIdx.x * blockDim.x + threadIdx.x;
#if KR_STRIDE == 2
    if (i < n) out[i] = kr_scalar(in[2*i], in[2*i+1]);
#else
    if (i < n) out[i] = kr_scalar(in[i]);
#endif
}

extern "C" int kr_cuda(const void *input, void *output, uint32_t n, char *error, size_t capacity) {
    if (!n) return 0;
    size_t bytes = (size_t)n * sizeof(uint32_t);
    uint32_t *in = nullptr, *out = nullptr;
    cudaStream_t stream = nullptr;
    cudaError_t rc = cudaStreamCreateWithFlags(&stream, cudaStreamNonBlocking);
    if (!rc) rc = cudaMalloc(&in, bytes * KR_STRIDE);
    if (!rc) rc = cudaMalloc(&out, bytes);
    if (!rc) rc = cudaMemcpyAsync(in, input, bytes * KR_STRIDE, cudaMemcpyHostToDevice, stream);
    if (!rc) {
        kr_map<<<1 + (n - 1) / 256, 256, 0, stream>>>(in, out, n);
        rc = cudaGetLastError();
    }
    if (!rc) rc = cudaMemcpyAsync(output, out, bytes, cudaMemcpyDeviceToHost, stream);
    if (stream) {
        cudaError_t sync = cudaStreamSynchronize(stream);
        if (!rc) rc = sync;
        cudaStreamDestroy(stream);
    }
    if (out) cudaFree(out);
    if (in) cudaFree(in);
    if (rc && error && capacity) snprintf(error, capacity, "CUDA: %s", cudaGetErrorString(rc));
    return rc != cudaSuccess;
}
