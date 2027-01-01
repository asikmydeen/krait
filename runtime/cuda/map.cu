// Compiled only on explicit request by nvcc. saanru_compute_scalar is supplied by Saanru.
#include <cuda_runtime.h>
#include <stdint.h>
#include <stdio.h>

__global__ void saanru_compute_map(const uint32_t *in, uint32_t *out, uint32_t n) {
    size_t i = (size_t)blockIdx.x * blockDim.x + threadIdx.x;
#if SAANRU_COMPUTE_STRIDE == 2
    if (i < n) out[i] = saanru_compute_scalar(in[2*i], in[2*i+1]);
#else
    if (i < n) out[i] = saanru_compute_scalar(in[i]);
#endif
}

extern "C" int saanru_compute_cuda(const void *input, void *output, uint32_t n, char *error, size_t capacity) {
    if (!n) return 0;
    size_t bytes = (size_t)n * sizeof(uint32_t);
    uint32_t *in = nullptr, *out = nullptr;
    cudaStream_t stream = nullptr;
    cudaError_t rc = cudaStreamCreateWithFlags(&stream, cudaStreamNonBlocking);
    if (!rc) rc = cudaMalloc(&in, bytes * SAANRU_COMPUTE_STRIDE);
    if (!rc) rc = cudaMalloc(&out, bytes);
    if (!rc) rc = cudaMemcpyAsync(in, input, bytes * SAANRU_COMPUTE_STRIDE, cudaMemcpyHostToDevice, stream);
    if (!rc) {
        saanru_compute_map<<<1 + (n - 1) / 256, 256, 0, stream>>>(in, out, n);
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
