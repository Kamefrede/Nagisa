/*
 * The payload's state, shared by the term colouring (dango.c), the page (page.c) and the split
 * messages (split.c).
 */

#include "payload.h"

#define WINDOW_SLOTS 16
#define WINDOW_TEXT_SPRITES 544
/* Steam's term colour: FontColour(1) in scene 9820, #COLOR_TABLE.001 in Gameexe.ini. */
#define TERM_RED 255
#define TERM_GREEN 100
#define TERM_BLUE 100
#define MESSAGE_MAX TEXT_MAX
/* Entry IDs are a byte in the term marks, and Steam has 95. */
#define ENTRIES_MAX 256
/* A term's glyphs span at most two lines on screen. */
#define HITS_MAX (2 * TERMS_MAX)

/* A term on screen: glyphs first to end of its window slot's text sprite. */
struct shown_term {
    u16 first, end;
    u8 entry;
};

struct shown {
    int count;
    struct shown_term term[TERMS_MAX];
};

/* Where a term's glyphs on one line sit, relative to the text sprite's origin, in pixels. */
struct hit {
    s16 left, top, right, bottom;
    u8 entry;
};

struct hits {
    int count;
    struct hit hit[HITS_MAX];
};

/* The message the window shows. */
struct message {
    void *window;
    int slot, flag, arg;
    char text[MESSAGE_MAX];
    /* The term glyphs, for touch. */
    struct hits hits;
};

/* The page's sprites and state, on the engine's heap (page.c). */
struct page;

struct split {
    /* Set when a box ends and a continuation follows, until the continuation's voice check. */
    int carrying;
    /* The window's 256-byte expansion buffer, whose message expands into message.text instead. */
    const char *window_buffer;
};

struct state {
    /* Set while the set-message hook lays a message out, so only its terms are kept. */
    int capturing;
    struct shown laid_out;
    struct hits laid_out_hits;
    /* The terms each window slot shows. */
    struct shown slots[WINDOW_SLOTS];
    struct message message;
    struct page *page;
    struct split split;
};

struct state *state(void);

/* The engine globals, which hold the input manager. */
u8 *engine_globals(void);

/* Whether the player has term colouring on, a global setting kept in variable 3008. */
int highlighting(void *context);
void set_highlighting(void *context, int on);

/* Colours glyphs first to end of a window slot's text. */
void colour_glyphs(void *window, int slot, int first, int end, int r, int g, int b);

/* Lays a message into a window slot as the engine would, colouring its terms. */
void hook_set_message(void *window, int slot, const char *text, int flag, int arg);

/*
 * The builder's Dangopedia data: entries by ID, with their title and body lines, list row and
 * read flags (crates/builder/src/dango.rs).
 */
struct entry {
    /* Offsets from the data's start: of tables of line offsets, a string and the flags. */
    unsigned title, row, body, flags;
    u16 title_lines, body_lines, flag_count;
    u16 unused;
};

struct dango_data {
    unsigned count;
    struct entry entry[];
};

const struct dango_data *dango_data(void);
const char *data_text(unsigned offset);
int entry_unlocked(void *context, const unsigned *read_flags, int count);
