/* What `src/lib.snru` calls, once for each system. All of it runs on the thread of the program. */
#include "saanru_port.h"
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* The numbers of `Key`. A command goes to the port as `-1 - key`, and a seek as its microseconds. */
enum { KEY_PLAY, KEY_PAUSE, KEY_TOGGLE, KEY_STOP, KEY_NEXT, KEY_PREVIOUS, KEY_SEEK, KEY_COUNT };

typedef struct media media;

/* NULL, and in `why` the reason. The others do nothing for NULL. */
media *krmedia_open(const char *id, const char *name, saanru_port *to, char *why, int64_t room);
void krmedia_close(media *m);
void krmedia_take(media *m, int32_t key, bool on);
/* False if the cover cannot be shown. */
bool krmedia_show(media *m, const char *title, const char *artist, const char *album, double length, const void *cover, int64_t size);
/* A `rate` of 0 is a pause. */
void krmedia_play(media *m, double position, double rate);
void krmedia_clear(media *m);
/* Lets the system hand over what it has for this thread. False if it does that without being asked. */
bool krmedia_turn(media *m);

/* Seconds that a player can mean: the rest counts as 0. A year is more than any track has. */
static inline double media_seconds(double x) { return x > 0 && x < 31536000 ? x : 0; }

static inline bool media_command(saanru_port *to, int key) { return saanru_port_send_i64(to, -1 - key); }
static inline bool media_seek(saanru_port *to, double seconds) { return saanru_port_send_i64(to, llround(media_seconds(seconds) * 1e6)); }

/* A copy that is UTF-8, which neither D-Bus nor NSString goes without: what is wrong becomes U+FFFD. */
static inline char *media_text(const char *text) {
    const unsigned char *s = (const unsigned char *)text;
    char *out = malloc(strlen(text) * 3 + 1), *to = out;
    if (!out) abort();
    while (*s) {
        int n = *s < 0x80 ? 1 : *s >= 0xC2 && *s < 0xE0 ? 2 : *s >= 0xE0 && *s < 0xF0 ? 3 : *s >= 0xF0 && *s < 0xF5 ? 4 : 0, i = 1;
        /* Not longer than it has to be, no half of a pair of UTF-16, and not beyond the last one. */
        if (n > 2 && ((*s == 0xE0 && s[1] < 0xA0) || (*s == 0xED && s[1] > 0x9F) || (*s == 0xF0 && s[1] < 0x90) || (*s == 0xF4 && s[1] > 0x8F))) n = 0;
        while (i < n && (s[i] & 0xC0) == 0x80) i++;
        if (n && i == n) { memcpy(to, s, (size_t)n); to += n; s += n; }
        else { memcpy(to, "\xEF\xBF\xBD", 3); to += 3; s++; }
    }
    *to = 0;
    return out;
}
