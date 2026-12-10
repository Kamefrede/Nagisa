/*
 * Word wrap for the engine's text layout routine, layout_text (0x8103a25a).
 *
 * The routine breaks a line at whichever character crosses the box edge, so English splits
 * mid-word. The hook lets the routine lay the text out, reads where it broke lines, and moves
 * each break that falls inside a word to the last space before it, replacing that space with
 * \N. It then lays the text out again. The widths are therefore the engine's own, from
 * whichever font is loaded, after the names are already substituted.
 *
 * The speaker name plate and the name entry screen's two name boxes go through the same
 * routine. Their hooks tag the text, and the layout hook shrinks tagged text with \s until it
 * fits.
 *
 * Dangopedia term marks are stripped here, before every layout, so they take no width. The
 * message window's terms go on to dango.c.
 *
 * The save and load screens' preview of a slot's message shows 3 lines. A longer message ends
 * on its 3rd line with an ellipsis, and the speaker row above it shrinks to fit.
 *
 * The layout state is on the stack.
 */

#include "payload.h"

/* Set on a glyph followed by an explicit \N, \n or \r. Breaks the routine makes itself lack it. */
#define FLAG_NEWLINE_AFTER 0x04
#define SJIS_IDEOGRAPHIC_SPACE 0x8140
#define SJIS_RUBY_START 0x8162

#define BREAKS_MAX 32
#define BOX_LINES 3
/* The layout parameters' default text size, which \s<pct> scales. */
#define PARAMS_SIZE 0x08
/* The layout parameters' maximum line width. The text sprite sets it for every layout. */
#define PARAMS_WIDTH 0x10
/* The message window's line width. */
#define MESSAGE_WIDTH 848
/*
 * The message window's click-wait icon circles at its bottom right, from about 820 px past the
 * text origin. The window's last line stops short of it.
 */
#define LAST_LINE_WIDTH 816
/* Where the text sprite (0x8104e0f8) returns from its call to layout_text. */
#define TEXT_SPRITE_RETURN 0x8104e16c
/*
 * The save and load screens draw a slot's speaker and message this wide (0x810b3120), clipped
 * below their 3rd line. Nothing else lays text out at this width.
 */
#define PREVIEW_WIDTH 701
#define PREVIEW_LINES 3
/*
 * The preview's speaker row, 【speaker】, shrinks to fit before the slot's route label, which is
 * right-aligned to x = 914 on the same line. The row starts at x = 227, and the widest label is
 * 213 px (builder/src/wrap/plate.rs).
 */
#define SJIS_ROW_OPEN 0x8179
#define ROW_WIDTH 456
#define ROW_PERCENT_MIN 50
#define ELLIPSIS "..."
#define ELLIPSIS_LEN 3

/*
 * Tags render as nothing if they ever leak elsewhere: "\b\b" turns bold on and off again, and
 * "\i\i" toggles the indent twice.
 */
#define PLATE_TAG "\\b\\b"
#define NAME_BOX_TAG "\\i\\i"
#define TAG_LEN 4
#define FIT_TEXT_MAX 128
/* The plate tab is 284 px wide. This keeps a few pixels of margin on each side. */
#define PLATE_WIDTH 270
/* The widest plate, three speakers with a 16-letter name, fits at 36 %. */
#define PLATE_PERCENT_MIN 36
/* A name box is 160 px wide, and its text starts 16 px in. This keeps 8 px on the right. */
#define NAME_BOX_WIDTH 136
#define NAME_BOX_PERCENT_MIN 25
#define FIT_PERCENT_STEP 2
/* The plate object's pointer to the context the names live in. */
#define PLATE_CONTEXT 4

extern struct layout *layout_text(void *params, const char *text, struct layout *out);
extern void set_speaker(void *plate, int index, const char *name, int flag);
extern int text_sprite(void *sprite, void *a, void *b, int x, int y, int width, const char *text,
                       int c, int d, int e);
extern int sce_clib_printf(const char *format, ...);

static int is_digit(u8 byte)
{
    return byte >= '0' && byte <= '9';
}

/*
 * Mirrors layout_text's escape parser. Ruby pairs glyphs differently and never occurs in English,
 * so it returns -1.
 */
int glyph_offsets(const u8 *text, u16 *offsets, int max)
{
    int count = 0;
    int i = 0;
    while (text[i]) {
        int at = i;
        if (text[i] == '\\') {
            u8 letter = text[i + 1];
            i += 2;
            switch (letter) {
            case 'E':
                while (is_digit(text[i]))
                    i++;
                break;
            case 'e':
                break;
            case 's':
            case 'S':
                while (is_digit(text[i]))
                    i++;
                continue;
            case 'N':
            case 'n':
            case 'r':
            case 'b':
            case 'c':
            case 'f':
            case 'i':
                continue;
            default:
                if (is_lead_byte(letter))
                    i++;
                break;
            }
        } else if (is_lead_byte(text[i])) {
            if ((text[i] << 8 | text[i + 1]) == SJIS_RUBY_START)
                return -1;
            i += 2;
        } else {
            i++;
        }
        if (count == max)
            return -1;
        offsets[count++] = at;
    }
    return count;
}

static int is_space_at(const u8 *text, int offset)
{
    return text[offset] == ' '
        || (text[offset] << 8 | text[offset + 1]) == SJIS_IDEOGRAPHIC_SPACE;
}

/* The first glyph after `from` that layout_text moved to a new line on its own, or 0. */
static int next_forced_break(const struct layout *out, int from)
{
    int count = out->end - out->begin;
    for (int i = from + 1; i < count; i++) {
        const struct glyph *previous = &out->begin[i - 1];
        if (out->begin[i].line != previous->line && !(previous->flags & FLAG_NEWLINE_AFTER))
            return i;
    }
    return 0;
}

/*
 * The space to break at instead of the forced break before glyph `at`: `at` itself when it is
 * a space, otherwise the last space on the line before it. -1 when the line has no space past
 * its first glyph, as for a word wider than the box.
 */
static int space_before(const u8 *text, const u16 *offsets, const struct layout *out, int at)
{
    if (is_space_at(text, offsets[at]))
        return at;
    u8 line = out->begin[at - 1].line;
    for (int i = at - 1; i > 0 && out->begin[i - 1].line == line; i--)
        if (is_space_at(text, offsets[i]))
            return i;
    return -1;
}

/*
 * Replaces the space at `offset` with \N. An ASCII space grows the text by one byte, which moves
 * the terms after it.
 */
static void break_at(u8 *text, int offset, struct terms *terms)
{
    if (text[offset] == ' ') {
        for (int i = length((const char *)text); i > offset; i--)
            text[i + 1] = text[i];
        for (int i = 0; i < terms->count; i++) {
            struct term *term = &terms->term[i];
            term->start += term->start > offset;
            term->end += term->end > offset;
        }
    }
    text[offset] = '\\';
    text[offset + 1] = 'N';
}

/* Moves each break layout_text made inside a word in text to the last space before it. */
static struct layout *wrap(void *params, u8 *text, u16 *offsets, struct layout *out,
                           struct terms *terms)
{
    int checked = 0;
    for (int breaks = 0; breaks < BREAKS_MAX; breaks++) {
        int count = glyph_offsets(text, offsets, GLYPHS_MAX);
        if (count != out->end - out->begin)
            return out;
        int at = next_forced_break(out, checked);
        if (!at)
            return out;
        int space = space_before(text, offsets, out, at);
        if (space < 0) {
            checked = at;
            continue;
        }
        break_at(text, offsets[space], terms);
        checked = space > 0 ? space - 1 : 0;
        out = layout_text(params, (const char *)text, out);
    }
    return out;
}

static int format_percent(char *to, int percent)
{
    int tens = percent / 10;
    int n = 0;
    if (percent >= 100)
        to[n++] = '1';
    if (percent >= 10)
        to[n++] = '0' + tens - tens / 10 * 10;
    to[n++] = '0' + percent - tens * 10;
    return n;
}

/*
 * Ends the window's last line before the click-wait icon. The line is laid out alone in a box
 * LAST_LINE_WIDTH wide. When the engine breaks it there, the line breaks at the last space
 * before that point instead, and the rest moves to the next line. A \s before the line is not
 * part of it, so the line starts with its first glyph's size.
 */
static struct layout *clear_icon(void *params, u8 *text, u16 *offsets, struct layout *out,
                                 struct terms *terms)
{
    int count = glyph_offsets(text, offsets, GLYPHS_MAX);
    if (out->lines < BOX_LINES || count != out->end - out->begin)
        return out;
    int first = 0;
    while (first < count && out->begin[first].line < BOX_LINES - 1)
        first++;
    int end = first;
    while (end < count && out->begin[end].line == BOX_LINES - 1)
        end++;
    if (first == end)
        return out;
    int stop = end < count ? offsets[end] : length((const char *)text);
    u8 line[TEXT_MAX];
    int n = 0;
    int full_size = *(int *)((u8 *)params + PARAMS_SIZE);
    int size = out->begin[first].size;
    if (size != full_size) {
        line[n++] = '\\';
        line[n++] = 's';
        /* Rounded up, since the engine truncates full_size * percent / 100. */
        n += format_percent((char *)line + n, (size * 100 + full_size - 1) / full_size);
    }
    for (int i = offsets[first]; i < stop; i++)
        line[n++] = text[i];
    line[n] = 0;

    int *width = (int *)((u8 *)params + PARAMS_WIDTH);
    *width = LAST_LINE_WIDTH;
    out = layout_text(params, (const char *)line, out);
    *width = MESSAGE_WIDTH;
    int at = next_forced_break(out, 0);
    out = layout_text(params, (const char *)text, out);
    if (!at)
        return out;
    int space = space_before(text, offsets, out, first + at);
    if (space <= first)
        return out;
    break_at(text, offsets[space], terms);
    return layout_text(params, (const char *)text, out);
}

/* Whether text[0..end) ends in something an ellipsis replaces: a space, a \N, or , ; or :. */
static int trailing(const u8 *text, int end)
{
    if (end >= 2 && text[end - 2] == '\\' && text[end - 1] == 'N')
        return 2;
    u8 last = text[end - 1];
    return last == ' ' || last == ',' || last == ';' || last == ':';
}

/*
 * Ends a preview longer than PREVIEW_LINES on its last line with an ellipsis. It cuts at the end
 * of that line, or else at the latest space on it, where the text and the ellipsis still fit.
 */
static struct layout *end_preview(void *params, u8 *text, u16 *offsets, struct layout *out,
                                  struct terms *terms)
{
    int count = glyph_offsets(text, offsets, GLYPHS_MAX);
    if (out->lines <= PREVIEW_LINES || count != out->end - out->begin)
        return out;
    int first = 0;
    while (first < count && out->begin[first].line < PREVIEW_LINES - 1)
        first++;
    int end = first;
    while (end < count && out->begin[end].line < PREVIEW_LINES)
        end++;
    if (first == end || end == count)
        return out;
    int start = offsets[first];
    int stop = offsets[end];
    u8 cut[TEXT_MAX];
    for (int at = stop; at > start; at--) {
        if (at != stop && text[at] != ' ')
            continue;
        int n = at;
        while (n > start && trailing(text, n))
            n -= trailing(text, n);
        if (n == start)
            continue;
        for (int i = 0; i < n; i++)
            cut[i] = text[i];
        for (int i = 0; i <= ELLIPSIS_LEN; i++)
            cut[n + i] = ELLIPSIS[i];
        out = layout_text(params, (const char *)cut, out);
        out = wrap(params, cut, offsets, out, terms);
        if (out->lines <= PREVIEW_LINES)
            return out;
    }
    return layout_text(params, (const char *)text, out);
}

/* Text laid out smaller keeps its top, so it rides high. This centres it on a full-size line. */
static void centre_vertically(void *params, struct layout *out)
{
    int full_size = *(int *)((u8 *)params + PARAMS_SIZE);
    for (struct glyph *glyph = out->begin; glyph != out->end; glyph++)
        glyph->y += (full_size - glyph->size) / 2;
}

/* Lays text out and shrinks it with \s until it is at most `width` pixels wide. */
static struct layout *fit(void *params, const char *text, struct layout *out, int width,
                          int percent_min)
{
    out = layout_text(params, text, out);
    if (out->width <= width)
        return out;
    int text_length = length(text);
    if (text_length >= FIT_TEXT_MAX)
        return out;
    char scaled[FIT_TEXT_MAX + 8];
    int percent = width * 100 / out->width;
    if (percent < percent_min)
        percent = percent_min;
    while (out->width > width && percent >= percent_min) {
        int n = 0;
        scaled[n++] = '\\';
        scaled[n++] = 's';
        n += format_percent(scaled + n, percent);
        for (int i = 0; i <= text_length; i++)
            scaled[n + i] = text[i];
        out = layout_text(params, scaled, out);
        percent -= FIT_PERCENT_STEP;
    }
    centre_vertically(params, out);
    return out;
}

static int has_tag(const char *text, const char *tag)
{
    for (int i = 0; i < TAG_LEN; i++)
        if (text[i] != tag[i])
            return 0;
    return 1;
}

/* Writes tag and then text into tagged, which holds TAG_LEN + FIT_TEXT_MAX bytes. */
static void tag_text(char *tagged, const char *tag, const char *text)
{
    for (int i = 0; i < TAG_LEN; i++)
        tagged[i] = tag[i];
    int n = 0;
    while (text[n] && n < FIT_TEXT_MAX - 1) {
        tagged[TAG_LEN + n] = text[n];
        n++;
    }
    tagged[TAG_LEN + n] = 0;
}

struct layout *hook_layout_text(void *params, const char *text, struct layout *out)
{
    int sprite = (unsigned)__builtin_return_address(0) == (TEXT_SPRITE_RETURN | 1);
    int width = *(int *)((u8 *)params + PARAMS_WIDTH);
    int preview = sprite && width == PREVIEW_WIDTH;
    if (preview && ((u8)text[0] << 8 | (u8)text[1]) == SJIS_ROW_OPEN)
        return fit(params, text, out, ROW_WIDTH, ROW_PERCENT_MIN);
    if (has_tag(text, PLATE_TAG))
        return fit(params, text + TAG_LEN, out, PLATE_WIDTH, PLATE_PERCENT_MIN);
    if (has_tag(text, NAME_BOX_TAG))
        return fit(params, text + TAG_LEN, out, NAME_BOX_WIDTH, NAME_BOX_PERCENT_MIN);
    u8 copy[TEXT_MAX];
    struct terms terms;
    int text_length = strip_terms(text, copy, TEXT_MAX, &terms);
    if (text_length < 0)
        return layout_text(params, text, out);
    out = layout_text(params, (const char *)copy, out);
    int message = sprite && width == MESSAGE_WIDTH;
    u16 offsets[GLYPHS_MAX];
    if ((next_forced_break(out, 0) || (message && out->lines >= BOX_LINES))
        && text_length + BREAKS_MAX + 1 < TEXT_MAX) {
        out = wrap(params, copy, offsets, out, &terms);
        if (message)
            out = clear_icon(params, copy, offsets, out, &terms);
    }
    if (preview && text_length + BREAKS_MAX + ELLIPSIS_LEN + 1 < TEXT_MAX)
        out = end_preview(params, copy, offsets, out, &terms);
    if (message)
        terms_laid_out(copy, &terms, out->begin, out->end - out->begin);
    if (out->lines > BOX_LINES)
        sce_clib_printf("clannadvita: %d lines from caller %p\n", out->lines,
                        __builtin_return_address(0));
    return out;
}

/*
 * Takes over the middle of the engine's speaker setter (0x8105d018), which expanded the names
 * into a 32-byte buffer and cut two long names short. The names expand into a buffer that holds
 * two 16-letter names and more, and the plate text is tagged so the layout hook fits it.
 */
void hook_plate(void *plate, int index, const char *speaker, int flag)
{
    char name[FIT_TEXT_MAX];
    void *context = *(void **)((u8 *)plate + PLATE_CONTEXT);
    substitute(name, sizeof name, speaker, 1, context);
    if (!name[0]) {
        set_speaker(plate, index, name, flag);
        return;
    }
    char tagged[TAG_LEN + FIT_TEXT_MAX];
    tag_text(tagged, PLATE_TAG, name);
    set_speaker(plate, index, tagged, flag);
}

/* Draws a name on the name entry screen (0x81066c02), tagged so the layout hook fits its box. */
int hook_name_box(void *sprite, void *a, void *b, int x, int y, int width, const char *name, int c,
                  int d, int e)
{
    char tagged[TAG_LEN + FIT_TEXT_MAX];
    tag_text(tagged, NAME_BOX_TAG, name);
    return text_sprite(sprite, a, b, x, y, width, tagged, c, d, e);
}
