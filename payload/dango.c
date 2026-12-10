/*
 * Dangopedia terms in the message window.
 *
 * The builder wraps each term in marks, \D<entry>; before it and \D; after it. The layout hook
 * strips them before every layout (strip_terms), so they take no width anywhere, the backlog
 * included. For the message window it also hands over the terms' places in the final text.
 * The set-message hook then colours those glyphs in Steam's term colour and records which
 * entries each window slot shows, for the page that opens them (page.c).
 *
 * An entry is unlocked once a message carrying its term has been read. The engine keeps read
 * flags in the global save, so unlocks need no save field of their own (entry_unlocked).
 *
 * The payload lives in read-only text, so its state lives in BSS the builder appends to the data
 * segment. Its address follows from the engine globals' address, which the loader writes into a
 * movw/movt pair in text, so nothing depends on where data loads.
 */

#include "dango.h"

/* The window's set-message routine after the names are expanded: (window, slot, text, ...). */
extern void window_set_text(void *window, int slot, const char *text, int flag, int arg);
/* (context, read flag): whether the message with that read flag has been read. */
extern int is_read(void *context, int read_flag);
extern int *name_variable(void *bank, int index);
/* movw/movt of the engine globals' address, relocated by the loader. */
extern const u16 globals_site[] __attribute__((visibility("hidden")));
/* The builder writes the Dangopedia data's offset from this word into it. */
extern const int dango_data_offset __attribute__((visibility("hidden")));

/* Where the globals sit in the data segment, and where the payload's state does. */
#define GLOBALS_DATA_OFFSET 0x3f30u
/* The retail data size, 0x1e0c4, rounded up to 16. builder/src/eboot.rs appends the same. */
#define STATE_DATA_OFFSET 0x1e0d0u
#define STATE_BYTES 4096

#define TERM_MARK 'D'
#define TERM_MARK_END ';'

#define WINDOW_CONTEXT 4
/* The sprite method (sprite, glyph, r, g, b), at vtable +24. */
#define SPRITE_GLYPH_COLOUR 6

_Static_assert(sizeof(struct state) <= STATE_BYTES, "the state outgrew its BSS");

typedef void glyph_colour_fn(void *sprite, int glyph, int r, int g, int b);

static unsigned thumb_imm16(const u16 *instruction)
{
    unsigned high = instruction[0];
    unsigned low = instruction[1];
    return (high & 0xf) << 12 | ((high >> 10) & 1) << 11 | ((low >> 12) & 7) << 8 | (low & 0xff);
}

u8 *engine_globals(void)
{
    return (u8 *)(thumb_imm16(globals_site) | thumb_imm16(globals_site + 2) << 16);
}

struct state *state(void)
{
    return (struct state *)(engine_globals() - GLOBALS_DATA_OFFSET + STATE_DATA_OFFSET);
}

const struct dango_data *dango_data(void)
{
    return (const struct dango_data *)((const u8 *)&dango_data_offset + dango_data_offset);
}

const char *data_text(unsigned offset)
{
    return (const char *)dango_data() + offset;
}

static int *highlight_off(void *context)
{
    return name_variable(*(void **)((u8 *)context + CONTEXT_BANK), HIGHLIGHT_OFF_VARIABLE);
}

int highlighting(void *context)
{
    return !*highlight_off(context);
}

void set_highlighting(void *context, int on)
{
    *highlight_off(context) = !on;
}

/* The length of the term mark at text, or 0 when text holds none. *entry is -1 for a closing mark. */
static int term_mark(const u8 *text, int *entry)
{
    if (text[0] != '\\' || text[1] != TERM_MARK)
        return 0;
    int i = 2;
    int value = 0;
    while (text[i] >= '0' && text[i] <= '9')
        value = value * 10 + text[i++] - '0';
    if (text[i] != TERM_MARK_END)
        return 0;
    *entry = i > 2 ? value : -1;
    return i + 1;
}

int strip_terms(const char *text, u8 *out, int size, struct terms *terms)
{
    const u8 *in = (const u8 *)text;
    int n = 0;
    int open = 0;
    terms->count = 0;
    while (*in) {
        int entry;
        int mark = term_mark(in, &entry);
        if (mark && entry >= 0 && terms->count < TERMS_MAX) {
            struct term *term = &terms->term[terms->count];
            term->start = n;
            term->entry = entry;
            open = 1;
        } else if (mark && entry < 0 && open) {
            terms->term[terms->count++].end = n;
            open = 0;
        }
        if (mark) {
            in += mark;
            continue;
        }
        int bytes = 1;
        if (in[0] == '\\' && in[1])
            bytes = is_lead_byte(in[1]) && in[2] ? 3 : 2;
        else if (is_lead_byte(in[0]) && in[1])
            bytes = 2;
        if (n + bytes >= size)
            return -1;
        for (int i = 0; i < bytes; i++)
            out[n++] = *in++;
    }
    out[n] = 0;
    return n;
}

/* The glyph at or after byte `offset`, given the glyphs' offsets. */
static int glyph_at(const u16 *offsets, int glyphs, int offset)
{
    int glyph = 0;
    while (glyph < glyphs && offsets[glyph] < offset)
        glyph++;
    return glyph;
}

/* A glyph's right edge: where the next glyph on its line starts, or half its size past it. */
static int glyph_right(const struct glyph *glyphs, int count, int i)
{
    if (i + 1 < count && glyphs[i + 1].line == glyphs[i].line)
        return glyphs[i + 1].x;
    return glyphs[i].x + glyphs[i].size / 2;
}

/* Records a box per line of each shown term, for touch. */
static void record_hits(const struct shown *shown, const struct glyph *glyphs, int count,
                        struct hits *hits)
{
    hits->count = 0;
    for (int i = 0; i < shown->count; i++) {
        const struct shown_term *term = &shown->term[i];
        struct hit *hit = 0;
        for (int glyph = term->first; glyph < term->end && glyph < count; glyph++) {
            const struct glyph *g = &glyphs[glyph];
            if (!hit || glyphs[glyph - 1].line != g->line) {
                if (hits->count == HITS_MAX)
                    return;
                hit = &hits->hit[hits->count++];
                hit->left = g->x;
                hit->top = g->y;
                hit->bottom = g->y + g->size;
                hit->entry = term->entry;
            }
            hit->right = glyph_right(glyphs, count, glyph);
            if (g->y + g->size > hit->bottom)
                hit->bottom = g->y + g->size;
        }
    }
}

void terms_laid_out(const u8 *text, const struct terms *terms, const struct glyph *glyphs,
                    int glyph_count)
{
    struct state *s = state();
    if (!s->capturing)
        return;
    s->laid_out.count = 0;
    s->laid_out_hits.count = 0;
    u16 offsets[GLYPHS_MAX];
    int glyphs_found = glyph_offsets(text, offsets, GLYPHS_MAX);
    if (glyphs_found < 0)
        return;
    for (int i = 0; i < terms->count; i++) {
        struct shown_term *shown = &s->laid_out.term[i];
        shown->first = glyph_at(offsets, glyphs_found, terms->term[i].start);
        shown->end = glyph_at(offsets, glyphs_found, terms->term[i].end);
        shown->entry = terms->term[i].entry;
    }
    s->laid_out.count = terms->count;
    if (glyphs_found == glyph_count)
        record_hits(&s->laid_out, glyphs, glyph_count, &s->laid_out_hits);
}

void colour_glyphs(void *window, int slot, int first, int end, int r, int g, int b)
{
    void *sprite = *(void **)((u8 *)window + WINDOW_TEXT_SPRITES + 4 * slot);
    if (!sprite)
        return;
    glyph_colour_fn *set_colour = (*(glyph_colour_fn ***)sprite)[SPRITE_GLYPH_COLOUR];
    for (int glyph = first; glyph < end; glyph++)
        set_colour(sprite, glyph, r, g, b);
}

static void copy_text(char *to, const char *text, int size)
{
    int n = 0;
    while (text[n] && n < size - 1) {
        to[n] = text[n];
        n++;
    }
    to[n] = 0;
}

/*
 * Replaces the name expansion in the window's set-message method (0x8105cf14), whose 256-byte
 * buffer cuts a long message short. The message expands into message.text as well, and the
 * set-message hook lays that out in place of the short copy.
 */
int expand_window_message(char *dst, int size, const char *src, int expand, void *context)
{
    struct state *s = state();
    substitute(s->message.text, MESSAGE_MAX, src, expand, context);
    s->split.window_buffer = dst;
    return substitute(dst, size, src, expand, context);
}

/* Replaces the window's call to window_set_text in its set-message method (0x8105cf14). */
void hook_set_message(void *window, int slot, const char *text, int flag, int arg)
{
    struct state *s = state();
    if (text == s->split.window_buffer)
        text = s->message.text;
    s->split.window_buffer = 0;
    s->laid_out.count = 0;
    s->laid_out_hits.count = 0;
    s->capturing = 1;
    window_set_text(window, slot, text, flag, arg);
    s->capturing = 0;
    if (slot < 0 || slot >= WINDOW_SLOTS)
        return;
    struct message *message = &s->message;
    if (text != message->text)
        copy_text(message->text, text, MESSAGE_MAX);
    message->window = window;
    message->slot = slot;
    message->flag = flag;
    message->arg = arg;
    message->hits = s->laid_out_hits;
    s->slots[slot] = s->laid_out;
    void *context = *(void **)((u8 *)window + WINDOW_CONTEXT);
    if (!highlighting(context))
        return;
    const struct shown *shown = &s->slots[slot];
    for (int i = 0; i < shown->count; i++)
        colour_glyphs(window, slot, shown->term[i].first, shown->term[i].end, TERM_RED,
                      TERM_GREEN, TERM_BLUE);
}

/*
 * Whether an entry is unlocked: whether any message carrying its term has been read. The builder
 * lists each entry's read flags (text::insert::Report::unlocks).
 */
int entry_unlocked(void *context, const unsigned *read_flags, int count)
{
    for (int i = 0; i < count; i++)
        if (is_read(context, read_flags[i]))
            return 1;
    return 0;
}
