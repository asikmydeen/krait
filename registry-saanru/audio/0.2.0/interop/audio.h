/* What the player (`player.c`) needs of a system, and what a system calls of the player. `macos.m` and `linux.c`
   have the first part. Samples are floats from -1 to 1, and a frame is one for the left ear and one for the right. */
#ifndef SAANRU_AUDIO_H
#define SAANRU_AUDIO_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* Why something failed goes to `why`, which has this much room. */
enum { AU_WHY = 400 };

typedef struct au_player au_player;

/* ---- A sound file. Only one thread at a time uses it. */
typedef struct au_source au_source;
/* `frames` is 0 if the file does not tell. */
au_source *au_source_open(const char *path, int64_t *rate, int64_t *frames, char *why);
/* Puts up to `frames` frames to `to`, left and right in turns. 0 at the end, and -1 if it fails. */
int64_t au_source_read(au_source *s, float *to, int64_t frames, char *why);
bool au_source_seek(au_source *s, int64_t frame);
void au_source_close(au_source *s);
/* So many frames of silence come out of the decoder for MP3 before the first one that the encoder made. */
extern const int au_mp3_delay;

/* ---- What plays. One on the `device` of the user calls `au_render` from its own thread, and another one only in
   `au_output_pull`. All but that belongs to one thread. */
typedef struct au_output au_output;
/* The frames in a second of the device, or 0 if there is none. This does not open it. */
int64_t au_device_rate(void);
/* The system brings the sound to another device itself. Otherwise the output has to be made again for that. */
extern const bool au_device_moves;

/* ---- The devices that sound can come out of. */
enum { AU_BUILTIN = 0, AU_USB = 1, AU_BLUETOOTH = 2, AU_AIRPLAY = 3, AU_DISPLAY = 4, AU_VIRTUAL = 5, AU_OTHER = 6 };
typedef struct { char uid[256]; char name[200]; int64_t kind; bool is_default, chosen; } au_device_info;
/* The devices that can play now: the one that `chosen` names first, then the one of the system, then the others, and at
   most `room`. Gives how many there are, which is 0 when the system has none. This opens nothing. */
int64_t au_devices_list(au_device_info *to, int64_t room, int64_t chosen);
/* Whether there is a device with this number now. */
bool au_device_alive(int64_t id);
/* The number of the device whose `uid` this is, or 0 when there is none. */
int64_t au_device_of(const char *uid);
/* The number of the device with this number, or of the one of the system for 0, and what it is called. */
int64_t au_device_name(int64_t id, char *to, size_t room);

/* `chosen` is the device the program wants the sound on, or 0 for the one of the system. */
au_output *au_output_new(au_player *p, bool device, int64_t rate, int64_t chosen, char *why);
bool au_output_start(au_output *o, char *why);
void au_output_stop(au_output *o);
/* False if it was stopped, also by the system. */
bool au_output_runs(au_output *o);
void au_output_free(au_output *o);
/* The device that this output plays on: the one the program chose, or the one of the system; and what it is called. */
int64_t au_output_device(au_output *o, char *name, size_t room);
/* So many frames later the user hears what `au_render` gives now. */
int64_t au_output_delay(au_output *o);
bool au_output_pull(au_output *o, float *to, int64_t frames, char *why);

/* ---- What a system calls. */
/* The next frames, of which each is `step` floats behind the one before. It never waits, and allocates nothing. */
void au_render(au_player *p, float *left, float *right, int step, int64_t frames);
/* The user may have another device now, or the system has stopped the output. From any thread. */
void au_device_changed(au_player *p);

#endif
