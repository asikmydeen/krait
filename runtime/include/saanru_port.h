/* What C can do with a `std::task::Port` of a Saanru program, from any thread. `saanru build` and
   `saanru run` find this file for the C, C++ and Objective-C that they compile with a program. */
#ifndef SAANRU_PORT_H
#define SAANRU_PORT_H
#include <stdbool.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

typedef struct saanru_port saanru_port;

/* An `extern fn` has a port for the time of the call. Who uses it after that keeps it first, and drops
   it once for each time that it was kept. */
saanru_port *saanru_port_keep(saanru_port *port);
void saanru_port_drop(saanru_port *port);

/* These put a value at the end of the queue. They never wait for the program, and give false when the
   queue is full or closed, or the program has dropped its port. The first two allocate nothing. */
bool saanru_port_send_i64(saanru_port *port, int64_t value);  /* to a Port<i64> */
bool saanru_port_send_f64(saanru_port *port, double value);   /* to a Port<f64> */
/* To a Port<String>: a copy of `length` bytes, or of all before the first NUL if that is negative. */
bool saanru_port_send_text(saanru_port *port, const char *text, int64_t length);

/* Nothing more comes. What is in the queue still gets to the program. */
void saanru_port_close(saanru_port *port);
/* Whether nobody gets what is sent from now on: it is closed, or the program has dropped it. */
bool saanru_port_is_closed(saanru_port *port);

#ifdef __cplusplus
}
#endif
#endif
