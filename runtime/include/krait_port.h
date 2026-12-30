/* What C can do with a `std::task::Port` of a Krait program, from any thread. `krait build` and
   `krait run` find this file for the C, C++ and Objective-C that they compile with a program. */
#ifndef KRAIT_PORT_H
#define KRAIT_PORT_H
#include <stdbool.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

typedef struct krait_port krait_port;

/* An `extern fn` has a port for the time of the call. Who uses it after that keeps it first, and drops
   it once for each time that it was kept. */
krait_port *krait_port_keep(krait_port *port);
void krait_port_drop(krait_port *port);

/* These put a value at the end of the queue. They never wait for the program, and give false when the
   queue is full or closed, or the program has dropped its port. The first two allocate nothing. */
bool krait_port_send_i64(krait_port *port, int64_t value);  /* to a Port<i64> */
bool krait_port_send_f64(krait_port *port, double value);   /* to a Port<f64> */
/* To a Port<String>: a copy of `length` bytes, or of all before the first NUL if that is negative. */
bool krait_port_send_text(krait_port *port, const char *text, int64_t length);

/* Nothing more comes. What is in the queue still gets to the program. */
void krait_port_close(krait_port *port);
/* Whether nobody gets what is sent from now on: it is closed, or the program has dropped it. */
bool krait_port_is_closed(krait_port *port);

#ifdef __cplusplus
}
#endif
#endif
