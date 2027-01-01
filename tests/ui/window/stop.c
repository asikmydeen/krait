/* The end of `stop.snru` takes a while after the libraries have cleaned up. So whoever still uses them by then has the time to notice. */
#include <time.h>
__attribute__((destructor)) static void slow_end(void) { nanosleep(&(struct timespec){ .tv_nsec = 300000000 }, NULL); }
