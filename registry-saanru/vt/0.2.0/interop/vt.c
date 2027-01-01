#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <vterm.h>

typedef struct { VTermScreenCell *cells; int cols; } History;
typedef struct {
    VTerm *vt;
    VTermScreen *screen;
    History *history;
    int capacity, size, first;
    bool cursor_visible;
} Grid;

static bool fits(int64_t rows,int64_t cols) {
    return rows > 0 && cols > 0 && rows <= 1024 && cols <= 1024;
}
static int push_line(int cols,const VTermScreenCell *cells,void *user) {
    Grid *g=user;
    if (!g->capacity) return 0;
    VTermScreenCell *copy=malloc((size_t)cols * sizeof(*copy));
    if (!copy) return 0;
    memcpy(copy,cells,(size_t)cols*sizeof(*copy));
    int slot=(g->first+g->size) % g->capacity;
    free(g->history[slot].cells);
    g->history[slot]=(History){copy,cols};
    if (g->size < g->capacity) ++g->size;
    else g->first=(g->first+1) % g->capacity;
    return 1;
}
static int pop_line(int cols,VTermScreenCell *cells,void *user) {
    Grid *g=user;
    if (!g->size) return 0;
    History *last=&g->history[(g->first+ --g->size)%g->capacity];
    memset(cells,0,(size_t)cols*sizeof(*cells));
    memcpy(cells,last->cells,(size_t)(cols<last->cols?cols:last->cols)*sizeof(*cells));
    for (int col=last->cols;col<cols;++col) cells[col].width=1;
    free(last->cells);
    last->cells=NULL;
    return 1;
}
static int clear_history(void *user) {
    Grid *g=user;
    for (int i=0;i<g->capacity;++i) { free(g->history[i].cells); g->history[i].cells=NULL; }
    g->first=g->size=0;
    return 1;
}
static int termprop(VTermProp prop,VTermValue *value,void *user) {
    Grid *g=user;
    if (prop == VTERM_PROP_CURSORVISIBLE) g->cursor_visible=value->boolean != 0;
    return 1;
}
static const VTermScreenCallbacks callbacks={
    .settermprop=termprop,
    .sb_pushline=push_line,.sb_popline=pop_line,.sb_clear=clear_history
};
void *kv_open(int64_t rows,int64_t cols,int64_t max_lines) {
    if (!fits(rows,cols) || max_lines < 0 || max_lines > 10000) return NULL;
    Grid *g=calloc(1,sizeof(*g));
    if (!g) return NULL;
    g->capacity=(int)max_lines;
    if (g->capacity && !(g->history=calloc((size_t)max_lines,sizeof(History)))) { free(g); return NULL; }
    g->vt=vterm_new((int)rows,(int)cols);
    if (!g->vt) { free(g->history); free(g); return NULL; }
    vterm_set_utf8(g->vt,1);
    g->screen=vterm_obtain_screen(g->vt);
    VTermColor fg,bg;
    vterm_color_rgb(&fg,216,238,230);
    vterm_color_rgb(&bg,17,32,34);
    vterm_screen_set_default_colors(g->screen,&fg,&bg);
    g->cursor_visible=true;
    vterm_screen_enable_altscreen(g->screen,1);
    vterm_screen_set_callbacks(g->screen,&callbacks,g);
    vterm_screen_reset(g->screen,1);
    return g;
}
void kv_close(void *value) {
    Grid *g=value;
    if (!g) return;
    vterm_free(g->vt);
    clear_history(g);
    free(g->history);
    free(g);
}
bool kv_feed(void *p,const char *text,int64_t len) {
    Grid *g=p;
    if (len < 0) return false;
    size_t count=vterm_input_write(g->vt,text,(size_t)len);
    vterm_screen_flush_damage(g->screen);
    return count==(size_t)len;
}
bool kv_resize(void *p,int64_t rows,int64_t cols) {
    Grid *g=p;
    if (!fits(rows,cols)) return false;
    vterm_set_size(g->vt,(int)rows,(int)cols);
    return true;
}
int64_t kv_history(void *p) { return ((Grid *)p)->size; }
int64_t kv_columns(void *p,int64_t row) {
    Grid *g=p;
    if (row < -g->size) return 0;
    if (row < 0) return g->history[(g->first+g->size+(int)row)%g->capacity].cols;
    int rows,cols;
    vterm_get_size(g->vt,&rows,&cols);
    return row < rows ? cols : 0;
}
static int utf8(uint32_t c,char *b) {
    if (c > 0x10ffff || (c>=0xd800 && c<=0xdfff)) c=0xfffd;
    if (c < 0x80) { b[0]=(char)c; return 1; }
    int n=c<0x800?2:(c<0x10000?3:4);
    for (int i=n-1;i>0;--i) { b[i]=(char)(0x80|(c&63)); c>>=6; }
    b[0]=(char)((n==2?0xc0:(n==3?0xe0:0xf0))|c);
    return n;
}
int64_t kv_line(void *p,int64_t row,void *dest,int64_t cap) {
    Grid *g=p;
    int cols=(int)kv_columns(g,row);
    if (!cols || cap<=0) return 0;
    if (row>=0) {
        VTermRect rect={ (int)row,(int)row+1,0,cols };
        return (int64_t)vterm_screen_get_text(g->screen,dest,(size_t)cap,rect);
    }
    History *h=&g->history[(g->first+g->size+(int)row)%g->capacity];
    size_t at=0, last=0;
    char *text=dest;
    for (int i=0;i<h->cols;++i) {
        const VTermScreenCell *c=&h->cells[i];
        if (!c->width || c->chars[0]==(uint32_t)-1) continue;
        if (!c->chars[0]) { if (at<(size_t)cap) text[at++]=' '; continue; }
        for (int j=0;j<VTERM_MAX_CHARS_PER_CELL && c->chars[j];++j) {
            char bytes[4];
            int n=utf8(c->chars[j],bytes);
            if (at+(size_t)n>(size_t)cap) return (int64_t)at;
            memcpy(text+at,bytes,(size_t)n);
            at+=(size_t)n;
        }
        last=at;
    }
    return (int64_t)last;
}
int64_t kv_output(void *p,void *dest,int64_t cap) {
    return (int64_t)vterm_output_read(((Grid*)p)->vt,dest,(size_t)cap);
}
void kv_key(void *p,int64_t key,int64_t mod) {
    if (key>0 && key<VTERM_KEY_MAX) vterm_keyboard_key(((Grid*)p)->vt,(VTermKey)key,(VTermModifier)(mod & 7));
}

int64_t kv_cursor(void *p,bool column) {
    Grid *g=p;
    if (!g->cursor_visible) return -1;
    VTermPos pos;
    vterm_state_get_cursorpos(vterm_obtain_state(g->vt),&pos);
    return column ? pos.col : pos.row;
}
static int rgb(Grid *g,VTermColor c) {
    vterm_screen_convert_color_to_rgb(g->screen,&c);
    return (c.rgb.red<<16)|(c.rgb.green<<8)|c.rgb.blue;
}
static bool cell_at(Grid *g,int row,int col,VTermScreenCell *cell) {
    if (row<0) {
        *cell=g->history[(g->first+g->size+row)%g->capacity].cells[col];
        return true;
    }
    return vterm_screen_get_cell(g->screen,(VTermPos){row,col},cell)!=0;
}
/* Return a span of equally painted cells. Split the cursor cell into a run
   of its own so drawing the cursor preserves the glyph at that position. */
int64_t kv_run(void *p,int64_t row,int64_t col,int64_t cursor,void *result,void *dest,int64_t cap) {
    Grid *g=p;
    int cols=(int)kv_columns(g,row);
    int64_t *info=result;
    memset(info,0,4*sizeof(*info));
    if (col<0 || col>=cols || cap<=0) return 0;
    char *text=dest;
    int fg=0,bg=0;
    size_t at=0, used=0;
    for (int i=(int)col;i<cols;) {
        VTermScreenCell c;
        if (!cell_at(g,(int)row,i,&c)) break;
        int width=c.width==2 && i+1<cols ? 2 : 1;
        bool marked=cursor>=i && cursor<i+width;
        bool reverse=(c.attrs.reverse!=0) != marked;
        int fore=rgb(g,reverse?c.bg:c.fg);
        int back=rgb(g,reverse?c.fg:c.bg);
        if (i!=(int)col && (fore!=fg || back!=bg || info[3]!=(int64_t)marked)) break;
        fg=fore; bg=back; info[3]=marked;
        if (c.chars[0] && !c.attrs.conceal && c.chars[0]!=(uint32_t)-1) {
            for (int j=0;j<VTERM_MAX_CHARS_PER_CELL && c.chars[j];++j) {
                char bytes[4];
                int n=utf8(c.chars[j],bytes);
                if (at+(size_t)n>(size_t)cap) return 0;
                memcpy(text+at,bytes,(size_t)n);
                at+=(size_t)n;
            }
            used=at;
        } else {
            if (at+(size_t)width>(size_t)cap) return 0;
            memset(text+at,' ',(size_t)width);
            at+=(size_t)width;
        }
        info[0]+=width;
        i+=width;
    }
    info[1]=fg;
    info[2]=bg;
    return (int64_t)used;
}
