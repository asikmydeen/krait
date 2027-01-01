#ifndef SAANRU_CPU_FORK_H
#define SAANRU_CPU_FORK_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct saanru_cpu_scope saanru_cpu_scope;
typedef void (*saanru_cpu_task)(saanru_cpu_scope *, void *);
int saanru_cpu_fork_join(uint32_t workers, saanru_cpu_task root, void *ctx);
void saanru_cpu_fork(saanru_cpu_scope *scope, saanru_cpu_task left, void *a, saanru_cpu_task right, void *b);
void saanru_cpu_settle(void);
#ifdef __cplusplus
}
#endif
#endif
