#ifndef KR_FORK_H
#define KR_FORK_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct kr_scope kr_scope;
typedef void (*kr_task)(kr_scope *, void *);
int kr_fork_join(uint32_t workers, kr_task root, void *ctx);
void kr_fork(kr_scope *scope, kr_task left, void *a, kr_task right, void *b);
void kr_settle(void);
#ifdef __cplusplus
}
#endif
#endif
