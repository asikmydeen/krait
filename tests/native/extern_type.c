/* Handles for extern_type.snru, which say when they come and go. */
#include <stdio.h>
#include <stdlib.h>

typedef struct { int owners, id; } thing;
static int next_id, alive;

static void *made(void) {
    thing *t = malloc(sizeof *t);
    t->owners = 1;
    t->id = ++next_id;
    alive++;
    return t;
}
static void freed(thing *t) { alive--; free(t); }

/* With one owner, which has to free it. */
void *box_new(void) { return made(); }
void *box_none(void) { return NULL; }
int box_open(void **out, int ok) { *out = ok ? made() : NULL; return ok; }
void box_free(void *p) { thing *t = p; if (t->owners-- != 1) abort(); printf("free %d\n", t->id); fflush(stdout); freed(t); }
long long box_id(void *p) { return p ? ((thing *)p)->id : -1; }
void box_swap(void **a, void **b) { void *t = *a; *a = *b; *b = t; }

/* Which counts its owners itself. */
void *shared_new(void) { return made(); }
void shared_add(void *p) { ((thing *)p)->owners++; }
void shared_drop(void *p) { thing *t = p; if (--t->owners == 0) { printf("last owner of %d\n", t->id); fflush(stdout); freed(t); } }
long long shared_owners(void *p) { return ((thing *)p)->owners; }

long long things_alive(void) { return alive; }
