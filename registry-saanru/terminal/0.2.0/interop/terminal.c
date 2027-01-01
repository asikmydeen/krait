/* One foreground tty per process. ncurses owns terminfo, the cell grid and the
   minimal update from the virtual screen to the physical screen. */
#define _XOPEN_SOURCE 700
#define _XOPEN_SOURCE_EXTENDED 1
#define _DARWIN_C_SOURCE 1
#include <curses.h>
#include <errno.h>
#include <limits.h>
#include <locale.h>
#include <pthread.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <unistd.h>
#include <wchar.h>
#include <wctype.h>

enum {
    KT_TEXT = 1, KT_UP, KT_DOWN, KT_BACK, KT_ACCEPT, KT_CANCEL, KT_RESIZE,
    KT_PAGE_UP, KT_PAGE_DOWN, KT_HOME, KT_END, KT_CLICK, KT_WHEEL, KT_PASTE,
    KT_OTHER, KT_CLEAR, KT_FOCUSED, KT_BLURRED
};
enum { BEGIN_PASTE = KEY_MAX + 20, END_PASTE, SGR_MOUSE, FOCUSED, BLURRED };
static const int stop_signals[] = { SIGINT, SIGTERM, SIGHUP, SIGQUIT };
#define STOP_COUNT (sizeof(stop_signals) / sizeof(stop_signals[0]))

typedef struct {
    FILE *in, *out;
    SCREEN *screen;
    struct termios saved;
    locale_t locale;
    char *text;
    size_t used, allocated;
    int x, y;
    bool pasting, resized;
    size_t paste_prefix;
    bool guard[STOP_COUNT];
    struct sigaction previous[STOP_COUNT];
} Tty;

static Tty *active;
static pthread_mutex_t ownership = PTHREAD_MUTEX_INITIALIZER;
static pthread_once_t install_once = PTHREAD_ONCE_INIT;
static volatile sig_atomic_t emergency_fd = -1;
static struct termios emergency_modes;

/* curses' termination handler does not know about modes set by the application.
   Use only async-signal-safe calls here. SA_RESETHAND reinstates the default
   action before the same signal is re-raised. Respect caller-installed handlers. */
static void interrupted(int sig) {
    const char leave[] = "\033[0m\033[?2004l\033[?1004l\033[?1000l\033[?1006l\033[?25h\033[?1049l\033[?1l\033>";
    int fd = emergency_fd;
    if (fd >= 0) {
        ssize_t ignored = write(fd, leave, sizeof(leave) - 1);
        (void)ignored;
        tcsetattr(fd, TCSANOW, &emergency_modes);
    }
    kill(getpid(), sig);
}

static void guard_signals(Tty *t) {
    emergency_modes = t->saved;
    emergency_fd = fileno(t->out);
    struct sigaction action;
    memset(&action, 0, sizeof(action));
    action.sa_handler = interrupted;
    action.sa_flags = SA_RESETHAND;
    sigfillset(&action.sa_mask);
    for (size_t i = 0; i < STOP_COUNT; ++i) {
        if (sigaction(stop_signals[i], NULL, &t->previous[i]) == 0 &&
            t->previous[i].sa_handler == SIG_DFL)
            t->guard[i] = sigaction(stop_signals[i], &action, NULL) == 0;
    }
}

static int dimension(Tty *t, bool width) {
    struct winsize size;
    if (ioctl(fileno(t->in), TIOCGWINSZ, &size) == 0 && size.ws_row && size.ws_col)
        return width ? size.ws_col : size.ws_row;
    return width ? getmaxx(stdscr) : getmaxy(stdscr);
}

static void restore(Tty *t) {
    if (t->screen) {
        fputs("\033[?2004l\033[?1004l\033[?1000l\033[?1006l", t->out);
        endwin();
        fflush(t->out);
        tcsetattr(fileno(t->in), TCSANOW, &t->saved);
    }
}

static void restore_at_exit(void) { if (active) restore(active); }
static void register_exit(void) { atexit(restore_at_exit); }

static void dispose(Tty *t) {
    if (active == t) {
        restore(t);
        active = NULL;
    }
    for (size_t i = 0; i < STOP_COUNT; ++i) {
        if (!t->guard[i]) continue;
        struct sigaction current;
        if (sigaction(stop_signals[i], NULL, &current) == 0 && current.sa_handler == interrupted)
            sigaction(stop_signals[i], &t->previous[i], NULL);
    }
    if (t->out && emergency_fd == fileno(t->out)) emergency_fd = -1;
    if (t->screen) delscreen(t->screen);
    if (t->in) fclose(t->in);
    if (t->out) fclose(t->out);
    if (t->locale) freelocale(t->locale);
    free(t->text);
    free(t);
}

void kt_close(void *value) {
    if (!value) return;
    pthread_mutex_lock(&ownership);
    dispose(value);
    pthread_mutex_unlock(&ownership);
}

void *kt_open(void *error_buffer) {
    char *why = error_buffer;
    Tty *t = calloc(1, sizeof(*t));
    if (!t) { snprintf(why, 256, "out of memory"); return NULL; }
    pthread_once(&install_once, register_exit);
    pthread_mutex_lock(&ownership);
    if (active) {
        snprintf(why, 256, "a terminal is already open");
    } else if (!(t->in = fopen("/dev/tty", "r")) || !(t->out = fopen("/dev/tty", "w")) ||
               tcgetattr(fileno(t->in), &t->saved) != 0) {
        snprintf(why, 256, "cannot open the controlling terminal: %s", strerror(errno));
    } else {
        guard_signals(t);
        t->locale = newlocale(LC_CTYPE_MASK, "C.UTF-8", NULL);
        if (!t->locale) t->locale = newlocale(LC_CTYPE_MASK, "en_US.UTF-8", NULL);
        if (!t->locale) t->locale = newlocale(LC_CTYPE_MASK, "", NULL);
        locale_t old = t->locale ? uselocale(t->locale) : (locale_t)0;
        char *term = getenv("TERM");
        if (term && strcmp(term, "dumb") != 0) t->screen = newterm(term, t->out, t->in);
        if (!t->screen) {
            snprintf(why, 256, "TERM must name an interactive terminal in the terminfo database");
        } else {
            active = t;
            if (raw() == ERR || noecho() == ERR || keypad(stdscr, TRUE) == ERR) {
                snprintf(why, 256, "cannot configure terminal input");
            } else {
                curs_set(0);
                set_escdelay(65);
                define_key("\033[A", KEY_UP);
                define_key("\033[B", KEY_DOWN);
                define_key("\033[H", KEY_HOME);
                define_key("\033[F", KEY_END);
                define_key("\033[5~", KEY_PPAGE);
                define_key("\033[6~", KEY_NPAGE);
                define_key("\033[200~", BEGIN_PASTE);
                define_key("\033[201~", END_PASTE);
                define_key("\033[<", SGR_MOUSE);
                define_key("\033[I", FOCUSED);
                define_key("\033[O", BLURRED);
                fputs("\033[?2004h\033[?1004h\033[?1000h\033[?1006h", t->out);
                fflush(t->out);
                if (old) uselocale(old);
                pthread_mutex_unlock(&ownership);
                return t;
            }
        }
        if (old) uselocale(old);
    }
    dispose(t);
    pthread_mutex_unlock(&ownership);
    return NULL;
}

bool kt_stdin_tty(void) { return isatty(STDIN_FILENO) != 0; }
void kt_diagnostic(const char *message) { fprintf(stderr, "%s\n", message); }
int64_t kt_width(void *p) { return dimension(p, true); }
int64_t kt_height(void *p) { return dimension(p, false); }
int64_t kt_x(void *p) { return ((Tty *)p)->x; }
int64_t kt_y(void *p) { return ((Tty *)p)->y; }
void *kt_text(void *p) { Tty *t = p; return t->used ? t->text : (void *)""; }

/* Display external text as printable cells. A partial UTF-8 or a control byte cannot
   become a terminal command. Wide characters never straddle the right boundary. */
void kt_line(void *p, int64_t row, const char *text, int64_t length, bool selected) {
    Tty *t = p;
    int width = getmaxx(stdscr);
    if (row < 0 || row >= getmaxy(stdscr) || length < 0 || width < 1) return;
    locale_t old = t->locale ? uselocale(t->locale) : (locale_t)0;
    wmove(stdscr, (int)row, 0);
    wattrset(stdscr, A_NORMAL);
    wclrtoeol(stdscr);
    wattrset(stdscr, selected ? A_REVERSE : A_NORMAL);
    mbstate_t state = {0};
    int col = 0;
    size_t left = (size_t)length;
    while (left) {
        wchar_t c;
        size_t n = mbrtowc(&c, text, left, &state);
        if (n == (size_t)-1 || n == (size_t)-2 || !n) {
            memset(&state, 0, sizeof(state));
            c = 0xfffd;
            n = 1;
        }
        text += n;
        left -= n;
        int cells = wcwidth(c);
        if (cells < 0 || iswcntrl(c)) { c = 0xfffd; cells = 1; }
        if (cells > width - col) break;
        if (cells || col) waddnwstr(stdscr, &c, 1);
        col += cells;
        if (col >= width) break;
    }
    wattrset(stdscr, A_NORMAL);
    if (old) uselocale(old);
}

bool kt_flush(void *p) {
    Tty *t = p;
    locale_t old = t->locale ? uselocale(t->locale) : (locale_t)0;
    bool ok = wnoutrefresh(stdscr) != ERR && doupdate() != ERR;
    if (old) uselocale(old);
    return ok;
}

static bool append(Tty *t, wint_t c) {
    char bytes[MB_LEN_MAX];
    mbstate_t state = {0};
    size_t n = wcrtomb(bytes, (wchar_t)c, &state);
    if (n == (size_t)-1 || c == 0) return true;
    if (t->used + n + 1 > t->allocated) {
        size_t cap = t->allocated ? t->allocated * 2 : 64;
        char *next = realloc(t->text, cap);
        if (!next) return false;
        t->text = next;
        t->allocated = cap;
    }
    memcpy(t->text + t->used, bytes, n);
    t->used += n;
    t->text[t->used] = 0;
    return true;
}

/* Bracketed paste is literal input; arrow sequences, newlines and control keys
   inside it must never be interpreted as commands. The sentinel may cross reads. */
static bool paste_char(Tty *t, wint_t c) {
    static const char end[] = "\033[201~";
    if (c != (unsigned char)end[t->paste_prefix]) {
        for (size_t i = 0; i < t->paste_prefix; ++i)
            if (!append(t, (unsigned char)end[i])) return false;
        t->paste_prefix = 0;
    }
    if (c != (unsigned char)end[t->paste_prefix]) return append(t, c);
    if (++t->paste_prefix == sizeof(end) - 1) {
        t->paste_prefix = 0;
        t->pasting = false;
        keypad(stdscr, TRUE);
    }
    return true;
}

/* Numeric SGR mouse reports follow the already consumed CSI < prefix. */
static int mouse_event(Tty *t) {
    int fields[3] = {0}, field = 0;
    wint_t c = 0;
    int kind = KT_OTHER;
    wtimeout(stdscr, 65);
    for (int i = 0; i < 32 && wget_wch(stdscr, &c) == OK; ++i) {
        if (c == ';' && field < 2) { ++field; continue; }
        if (c >= '0' && c <= '9') {
            if (fields[field] > 65535) break;
            fields[field] = fields[field] * 10 + (int)(c - '0');
            continue;
        }
        if (c == 'M' && field == 2 && fields[1] && fields[2]) {
            t->x = fields[1] - 1;
            t->y = fields[2] - 1;
            int button = fields[0] & ~(4 | 8 | 16);
            if (button == 0) kind = KT_CLICK;
            if (button == 64 || button == 65) { t->y = button == 64 ? -1 : 1; kind = KT_WHEEL; }
        }
        break;
    }
    wtimeout(stdscr, -1);
    return kind;
}

static int next(Tty *t) {
    t->used = 0;
    if (t->resized) { t->resized = false; return KT_RESIZE; }
    for (;;) {
        wint_t c = 0;
        int status = wget_wch(stdscr, &c);
        if (status == ERR) {
            if (errno == EINTR) { clearerr(t->in); continue; }
            return KT_CANCEL;
        }
        if (status == KEY_CODE_YES && c == KEY_RESIZE) {
            int rows = dimension(t, false), cols = dimension(t, true);
            if (is_term_resized(rows, cols)) resizeterm(rows, cols);
            werase(stdscr);
            clearok(stdscr, TRUE);
            if (t->used) { t->resized = true; return KT_PASTE; }
            return KT_RESIZE;
        }
        if (t->pasting) {
            if (status == OK && !paste_char(t, c)) return KT_CANCEL;
            if (!t->pasting || t->used >= 4096) return KT_PASTE;
            continue;
        }
        if (status == KEY_CODE_YES) {
            switch (c) {
                case BEGIN_PASTE: t->pasting = true; keypad(stdscr, FALSE); continue;
                case KEY_UP: return KT_UP;
                case KEY_DOWN: return KT_DOWN;
                case KEY_PPAGE: return KT_PAGE_UP;
                case KEY_NPAGE: return KT_PAGE_DOWN;
                case KEY_END: return KT_END;
                case KEY_HOME: return KT_HOME;
                case KEY_BACKSPACE: return KT_BACK;
                case KEY_ENTER: return KT_ACCEPT;
                case SGR_MOUSE: return mouse_event(t);
                case FOCUSED: return KT_FOCUSED;
                case BLURRED: return KT_BLURRED;
                default: return KT_OTHER;
            }
        }
        switch (c) {
            case 27: case 3: case 4: return KT_CANCEL;
            case 10: case 13: return KT_ACCEPT;
            case 8: case 127: return KT_BACK;
            case 16: return KT_UP;
            case 14: return KT_DOWN;
            case 21: return KT_CLEAR;
            default:
                if (iswcntrl(c)) return KT_OTHER;
                return append(t, c) ? KT_TEXT : KT_CANCEL;
        }
    }
}

int32_t kt_next(void *p) {
    Tty *t = p;
    locale_t old = t->locale ? uselocale(t->locale) : (locale_t)0;
    int kind = next(t);
    if (old) uselocale(old);
    return kind;
}
