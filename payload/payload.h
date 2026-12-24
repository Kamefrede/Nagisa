/* Types and engine functions shared by the payload's C files. */

typedef unsigned char u8;
typedef unsigned short u16;
typedef short s16;

/* The context object every name routine takes. Its pointer at +0x325c is the variable bank. */
#define CONTEXT_BANK 0x325c

/*
 * The global variables the payload keeps its settings in, which no script or engine code touches
 * (docs/technical.md#payload-state). Being global, they hold across save slots. Each starts where
 * the one before ends, so none overlap.
 */
#define NAME_VARIABLES_FIRST 3000
#define NAME_VARIABLES 8
/* Term colouring, off when set (dango.c). */
#define HIGHLIGHT_OFF_VARIABLE (NAME_VARIABLES_FIRST + NAME_VARIABLES)
/* The Dangopedia page's notices, off when set, and a bit per entry looked at (page.c). */
#define NOTICES_OFF_VARIABLE (HIGHLIGHT_OFF_VARIABLE + 1)
#define LOOKED_AT_VARIABLE (NOTICES_OFF_VARIABLE + 1)
#define LOOKED_AT_VARIABLES 3

/* Expands ＊Ａ/＊Ｂ and ％Ａ–％Ｆ in src into dst, in place of the engine's 0x8108fd24. */
int substitute(char *dst, int size, const char *src, int expand, void *context);

static inline int length(const char *text)
{
    int n = 0;
    while (text[n])
        n++;
    return n;
}

/* Copies text into dst from `at` on, keeping room for the NUL. Returns the new end. */
static inline int append(char *dst, int size, int at, const char *text)
{
    while (*text && at < size - 1)
        dst[at++] = *text++;
    return at;
}

#define MONTHS 12
/* The names ％Ａ–％Ｄ, and the most values one takes. */
#define FIXED_NAMES 4
#define FIXED_NAME_VALUES 3

/*
 * The texts the payload shows by itself. The builder writes them, so that a translation can
 * change them (crates/builder/src/payload.rs). Each is an offset from the start of the texts,
 * for text_of.
 */
struct texts {
    /* The save slot's date, with the bytes DATE_MONTH, DATE_DAY and DATE_YEAR for its parts. */
    unsigned save_date;
    unsigned short_months[MONTHS];
    /* The Dangopedia's unlock notice. */
    unsigned notice;
    /* By name, then by the value of its variable. */
    unsigned fixed_names[FIXED_NAMES][FIXED_NAME_VALUES];
    unsigned san, kun;
};

const struct texts *texts(void);
const char *text_of(unsigned offset);

#define TEXT_MAX 1024
#define GLYPHS_MAX 512

/* A Dangopedia term in a text: the bytes of its text, from start to end, and its entry. */
struct term {
    u16 start, end;
    u8 entry;
};

#define TERMS_MAX 8

struct terms {
    int count;
    struct term term[TERMS_MAX];
};

/*
 * Copies text into out without its term marks, \D<entry>; before a term and \D; after it, and
 * records where each term lands. Returns the length, or -1 when the text does not fit in size.
 */
int strip_terms(const char *text, u8 *out, int size, struct terms *terms);

/* One laid-out glyph: the first 10 bytes of layout_text's 20-byte working record. */
struct glyph {
    u16 code;
    s16 x, y;
    u8 size;
    u8 flags;
    u8 line;
    u8 unused;
};

/* The layout routine (layout_text)'s output object. Only the fields read here are named. */
struct layout {
    u8 unknown_0[8];
    struct glyph *begin, *end;
    u8 unknown_10[0x40];
    s16 lines;
    s16 ruby_lines;
    u16 width;
    u16 height;
};

static inline int is_lead_byte(u8 byte)
{
    return (byte >= 0x81 && byte <= 0x9f) || byte >= 0xe0;
}

/* Called with the message window's final text, its terms and its glyphs, once laid out. */
void terms_laid_out(const u8 *text, const struct terms *terms, const struct glyph *glyphs,
                    int glyph_count);

/*
 * Records the byte offset of every glyph layout_text emits for text. Returns the glyph count, or
 * -1 for ruby or more than max glyphs.
 */
int glyph_offsets(const u8 *text, u16 *offsets, int max);
