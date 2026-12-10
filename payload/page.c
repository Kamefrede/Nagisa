/*
 * The Dangopedia page: Steam's Dangopedia screen, full screen over the scene.
 *
 * While a message shows, D-pad right opens the page on the message's first term, and touching a
 * coloured term opens it on that term. A message without a term opens the page where the player
 * left it. D-pad right opens nothing when the Config's "D-pad right" row gives the button another
 * job. The page opens once the message has typed out to its click wait, and it stops auto and
 * skip.
 *
 * The page lists the entries in Steam's fixed grid: 20 rows per page tab by entry number, with
 * locked entries left blank. The entries of the covered message's terms show too, since they
 * unlock when the message is left. Up and down move the cursor through the shown entries, L and
 * R turn the page tab, and left and right step through the covered message's terms. The entry
 * panel shows the cursor's entry. Its body scrolls by a line with the right stick when it holds
 * more lines than the panel. Triangle turns term colouring on and off, square the unlock notice,
 * and cross or EXIT closes the page. The page takes touches on its tabs, rows, checkboxes and
 * EXIT.
 *
 * The page takes the place of the message-wait input poll, so the message neither advances nor
 * reacts while the page shows. The page draws over the message window, which stays as it was.
 *
 * When an entry unlocks, the notice "Dangopedia term added:" and the entry's title show at the
 * top left for a few seconds, as on Steam, unless the player turned notices off.
 *
 * The art is two images the patch adds to imgsys (crates/images/src/dango.rs). The text is
 * engine text sprites of the page's own, one per line. The builder breaks the lines
 * (crates/builder/src/dango.rs). The page's sprites and state live on the engine's heap from the
 * first time they are needed.
 */

#include "dango.h"

extern void adv_input(void *sys);
extern void text_flush(void *renderer);
extern int input_pressed(void *input, int button, int consume, int owner);
extern int *name_variable(void *bank, int index);
extern int text_sprite(void *renderer, void *fill, void *shadow, int x, int y, int width,
                       const char *text, int a, int b, int c);
extern void *engine_new(unsigned size);
extern void sprite_init(void *sprite, void *image, int a, int b);
extern void sprite_rect(void *sprite, void *image, int left, int top, int right, int bottom,
                        int mode, int x, int y);
extern void sprite_origin(void *sprite, float x, float y, float z);
extern void sprite_position(void *sprite, float x, float y, float z);
extern void sprite_depth(void *sprite, float depth);
extern void sprite_show(void *sprite, int visible);
extern void text_sprite_base(void *sprite);
extern void text_sprite_colours(void *sprite, int on);
extern void loader_init(void *loader, const char *path, int flags);
extern int loader_poll(void *loader, int what);
extern const u8 text_sprite_class[] __attribute__((visibility("hidden")));

#define GLOBALS_INPUT 112

#define BUTTON_CROSS 1
#define BUTTON_TRIANGLE 2
#define BUTTON_SQUARE 3
#define BUTTON_UP 6
#define BUTTON_DOWN 7
#define BUTTON_LEFT 8
#define BUTTON_RIGHT 9
#define BUTTON_L 10
#define BUTTON_R 11
#define BUTTON_STICK_UP 16
#define BUTTON_STICK_DOWN 17
#define BUTTON_RIGHT_STICK_UP 20
#define BUTTON_RIGHT_STICK_DOWN 21
#define OPEN_BUTTON BUTTON_RIGHT

/*
 * The ADV flags: Select hides the window, and bits 2-5 hold the auto and skip modes. Bit 8 is
 * set in the frame the system menu, the backlog or a quick save takes over from the message.
 * This hook then isn't called until the message is back.
 */
#define SYS_ADV_FLAGS 0x3848
#define ADV_WINDOW_HIDDEN 0x40
#define ADV_AUTO_AND_SKIP 0x3c
#define ADV_HANDING_OVER 0x100

/*
 * The configs the ADV system reads its buttons from. Config item 14 picks the second one while
 * it is 0, as the ADV's action check does (0x81026e90).
 */
#define SYS_CONFIG 0x36c0
#define SYS_BASIC_CONFIG 0x36c8
#define CONFIG_CUSTOM_CONTROLS 14
/* Config methods by vtable slot: (config, item) and (config, button, &action, &slot). */
#define CONFIG_GET 15
#define CONFIG_FIND_BUTTON 22
/*
 * A config can pass its button bindings on to another config, the one the Config screen edits.
 * It does unless it keeps item 14 itself, a bit of its own-items mask (0x81001d50).
 */
#define CONFIG_PARENT 128
#define CONFIG_OWN_ITEMS 12
#define CONFIG_OWN_BINDINGS (1u << CONFIG_CUSTOM_CONTROLS)

#define WINDOW_CONTEXT 4
#define WINDOW_RENDERER 8
#define WINDOW_FLAGS 16
/* Set while the typewriter types a message out, clear once it waits for a click. */
#define WINDOW_TYPING 0x40

/*
 * The front touch event the ADV system takes each frame before its input poll: its kind, then
 * x and y as two u16s.
 */
#define SYS_TOUCH 0x36ec
#define TOUCH_EVENT 0
#define TOUCH_PRESS 1
#define TOUCH_RELEASE 3
#define TOUCH_POSITION 1
/* The text sprite's position on screen, which the glyph positions are relative to. */
#define SPRITE_ORIGIN_X 128
#define SPRITE_ORIGIN_Y 132

/* Sprite and text sprite objects, and their methods by vtable slot. */
#define SPRITE_BYTES 240
#define TEXT_SPRITE_BYTES 304
#define SPRITE_GLYPH_COLOUR 6
#define SPRITE_COLOUR 10
#define SPRITE_GLYPH_ALPHA 12
#define SPRITE_ALPHA 13
#define SPRITE_GLYPHS 60
#define SPRITE_GLYPHS_END 64
#define OPAQUE 255
/* Lower draws in front: the message window's frame sits at 0.82, text sprites at 0. */
#define PAGE_DEPTH 0.1f
#define PART_DEPTH 0.05f

/* The image loader: an object that is the image once loaded. */
#define LOADER_BYTES 440
#define LOADER_FLAGS 17
#define LOADER_DONE 4
static const char PAGE_PATH[] = "SYSCGVITA/dango_page.pt2";
static const char PARTS_PATH[] = "SYSCGVITA/dango_parts.pt2";

/* The parts image's cells, as crates/images/src/dango.rs lays them out. */
struct cell {
    u16 x, y, width, height;
};
static const struct cell TAB = { 0, 0, 32, 23 };
static const struct cell CURRENT_TAB = { 0, 25, 32, 23 };
#define TAB_STEP 34
static const struct cell HIGHLIGHT_TICK = { 0, 50, 28, 30 };
static const struct cell NOTICES_TICK = { 30, 50, 28, 30 };
static const struct cell NEW_BADGE = { 60, 50, 36, 14 };
static const struct cell MORE_BELOW = { 98, 50, 14, 9 };
static const struct cell UNDERLINE = { 0, 82, 281, 19 };

/* Where the page shows its parts, in screen pixels, as crates/images/src/dango.rs draws them. */
#define SHEETS 5
#define TABS_X 659
#define TABS_Y 57
#define TAB_PITCH 48
#define HIGHLIGHT_X 14
#define NOTICES_X 256
#define CHECKBOX_Y 506
#define CHECKBOX_WIDTH 250
#define CHECKBOX_HEIGHT 30
#define EXIT_X 870
#define EXIT_Y 506
#define EXIT_WIDTH 75
#define EXIT_HEIGHT 30

/* The list panel: Steam's grid of 20 rows per page tab. */
#define ROWS 20
#define ROW_X 104.0f
#define ROW_TOP 111.0f
#define ROW_PITCH 19.0f
#define ROW_LEFT 98
#define ROW_RIGHT 390
#define BADGE_X 58.0f
#define BADGE_DROP 3.0f
#define UNDERLINE_X 100.0f
#define UNDERLINE_DROP 2.0f
/* The entry panel. The builder breaks its lines to 460 px. */
#define TEXT_X 436.0f
#define TITLE_TOP 112
#define TITLE_PITCH 34
#define TITLE_LINES 2
#define BODY_GAP 8
#define BODY_PITCH 30
#define BODY_BOTTOM 484
#define BODY_LINES 11
#define MORE_X 884.0f
#define MORE_Y 476.0f
/* The unlock notice, at Steam's place scaled to the Vita. */
#define NOTICE_X 150.0f
#define NOTICE_Y 38.0f
#define NOTICE_TERM_Y 64.0f
#define NOTICE_FRAMES 240

/* Text sizes as \s percent of the 32 px default: 17, 28, 22 and 26 px. */
static const char ROW_SIZE[] = "\\s56";
static const char TITLE_SIZE[] = "\\s88";
static const char BODY_SIZE[] = "\\s70";
static const char NOTICE_SIZE[] = "\\s70";
static const char NOTICE_TERM_SIZE[] = "\\s84";
/* Steam's unlock notice, scene 9820. */
static const char NOTICE[] = "Dangopedia term added:";
/* A wrap width past any line, so the engine never breaks one. */
#define NO_WRAP 940
#define LINE_MAX 256
/* Steam's highlighted row colour, #COLOR_TABLE.156. */
#define CURSOR_RED 255
#define CURSOR_GREEN 255
#define CURSOR_BLUE 100
#define WHITE 255
#define NO_ENTRY -1

struct line {
    void *fill, *shadow;
};

struct page {
    /* The page is wanted on screen. It shows once its art has loaded. */
    int open;
    int built;
    void *page_art, *parts_art;
    void *background;
    void *tab[SHEETS], *current_tab[SHEETS];
    void *highlight_tick, *notices_tick;
    void *badge[ROWS], *underline[ROWS];
    void *more;
    struct line row[ROWS], title[TITLE_LINES], body[BODY_LINES];
    /* The page tab shown, the cursor's entry or NO_ENTRY, and the first body line shown. */
    int sheet, cursor, scroll;
    /* Unlocked entries, and the covered message's, one bit each. */
    unsigned shown[ENTRIES_MAX / 32];
    /* The covered message's entries, without repeats, and the one left and right are at. */
    int terms;
    u8 term[TERMS_MAX];
    int term_at;
    /* Set from a touch the page acted on until the touch ends. */
    int touch_taken;
    /*
     * The unlock notice: locked entries seen on screen, unlocked entries waiting for their
     * notice, and the frames the notice on screen has left.
     */
    int notice_built;
    struct line notice, notice_term;
    unsigned watched[ENTRIES_MAX / 32];
    unsigned waiting[ENTRIES_MAX / 32];
    int notice_frames;
};

typedef void glyph_alpha_fn(void *sprite, int glyph, int alpha);
typedef void glyph_colour_fn(void *sprite, int glyph, int r, int g, int b);
typedef void colour_fn(void *sprite, int a, int r, int g, int b);
typedef void alpha_fn(void *sprite, int alpha);
typedef int get_fn(void *config, int item);
typedef int find_button_fn(void *config, int button, int *action, int *slot);

static void *method(void *object, int slot)
{
    return (*(void ***)object)[slot];
}

static int has(const unsigned *bits, int id)
{
    return bits[id >> 5] >> (id & 31) & 1;
}

static void set_bit(unsigned *bits, int id, int on)
{
    if (on)
        bits[id >> 5] |= 1u << (id & 31);
    else
        bits[id >> 5] &= ~(1u << (id & 31));
}

static int append(char *to, int at, const char *text)
{
    while (*text && at < LINE_MAX - 1)
        to[at++] = *text++;
    to[at] = 0;
    return at;
}

static const struct entry *entry_of(int id)
{
    const struct dango_data *data = dango_data();
    return id >= 0 && (unsigned)id < data->count && id < ENTRIES_MAX ? &data->entry[id] : 0;
}

static const char *line_of(unsigned table, int index)
{
    return data_text(((const unsigned *)data_text(table))[index]);
}

static void *context_of(const struct state *s)
{
    return *(void **)((u8 *)s->message.window + WINDOW_CONTEXT);
}

static void *renderer_of(const struct state *s)
{
    return *(void **)((u8 *)s->message.window + WINDOW_RENDERER);
}

static int *variable(void *context, int index)
{
    return name_variable(*(void **)((u8 *)context + CONTEXT_BANK), index);
}

static int notices_on(void *context)
{
    return !*variable(context, NOTICES_OFF_VARIABLE);
}

static int looked_at(void *context, int id)
{
    return has((const unsigned *)variable(context, LOOKED_AT_VARIABLE), id);
}

static void look_at(void *context, int id)
{
    unsigned *bits = (unsigned *)variable(context, LOOKED_AT_VARIABLE);
    if (id < 32 * LOOKED_AT_VARIABLES)
        set_bit(bits, id, 1);
}

static int unlocked(void *context, int id)
{
    const struct entry *entry = entry_of(id);
    return entry
        && entry_unlocked(context, (const unsigned *)data_text(entry->flags), entry->flag_count);
}

static struct page *page_of(struct state *s)
{
    if (s->page)
        return s->page;
    u8 *bytes = engine_new(sizeof(struct page));
    for (unsigned i = 0; i < sizeof(struct page); i++)
        bytes[i] = 0;
    s->page = (struct page *)bytes;
    s->page->cursor = NO_ENTRY;
    return s->page;
}

/* A text sprite built as the message window builds its line sprites, at 0x8100525e. */
static void *new_text_sprite(int colours)
{
    u8 *sprite = engine_new(TEXT_SPRITE_BYTES);
    text_sprite_base(sprite);
    *(const void **)sprite = text_sprite_class;
    *(int *)(sprite + 236) = -1;
    *(u16 *)(sprite + 240) = 0;
    *(u16 *)(sprite + 242) = 0;
    *(int *)(sprite + 276) = 0;
    *(int *)(sprite + 280) = 15;
    sprite[260] = 0;
    *(int *)(sprite + 284) = 0;
    *(int *)(sprite + 292) = 0;
    *(int *)(sprite + 296) = 0;
    *(int *)(sprite + 300) = 0;
    if (colours)
        text_sprite_colours(sprite, 1);
    sprite_show(sprite, 0);
    return sprite;
}

static void new_line(struct line *line)
{
    line->shadow = new_text_sprite(0);
    line->fill = new_text_sprite(1);
}

static int glyph_count(u8 *sprite)
{
    return (*(u8 **)(sprite + SPRITE_GLYPHS_END) - *(u8 **)(sprite + SPRITE_GLYPHS)) / 4;
}

static void colour_line(const struct line *line, int r, int g, int b)
{
    glyph_colour_fn *colour = method(line->fill, SPRITE_GLYPH_COLOUR);
    int count = glyph_count(line->fill);
    for (int glyph = 0; glyph < count; glyph++)
        colour(line->fill, glyph, r, g, b);
}

static void show_line(const struct line *line, int visible)
{
    sprite_show(line->fill, visible);
    sprite_show(line->shadow, visible);
}

/* Lays `text` out at `size` on a line's sprites, at (x, y), and shows it. */
static void set_line(const struct state *s, const struct line *line, const char *size,
                     const char *text, float x, float y)
{
    char sized[LINE_MAX];
    int n = append(sized, 0, size);
    /* The size escape's digits would run into a digit that follows. */
    if (*text >= '0' && *text <= '9')
        n = append(sized, n, " ");
    append(sized, n, text);
    text_sprite(renderer_of(s), line->fill, line->shadow, 0, 0, NO_WRAP, sized, -1, -1, 0);
    for (int i = 0; i < 2; i++) {
        void *sprite = i ? line->shadow : line->fill;
        sprite_position(sprite, x, y, 0.0f);
        glyph_alpha_fn *alpha = method(sprite, SPRITE_GLYPH_ALPHA);
        int count = glyph_count(sprite);
        for (int glyph = 0; glyph < count; glyph++)
            alpha(sprite, glyph, OPAQUE);
    }
    show_line(line, 1);
}

static void *new_part(void *art, const struct cell *cell, int x_step, float depth)
{
    void *sprite = engine_new(SPRITE_BYTES);
    sprite_init(sprite, 0, 1, 0);
    int left = cell->x + x_step;
    sprite_rect(sprite, art, left, cell->y, left + cell->width, cell->y + cell->height, 0, 0, 0);
    sprite_origin(sprite, 0.0f, 0.0f, 0.0f);
    sprite_depth(sprite, depth);
    ((colour_fn *)method(sprite, SPRITE_COLOUR))(sprite, OPAQUE, OPAQUE, OPAQUE, OPAQUE);
    ((alpha_fn *)method(sprite, SPRITE_ALPHA))(sprite, OPAQUE);
    sprite_show(sprite, 0);
    return sprite;
}

static void *place(void *sprite, float x, float y)
{
    sprite_position(sprite, x, y, 0.0f);
    return sprite;
}

/* Builds the sprites once the art has loaded: a sprite takes its size from a loaded image. */
static void build(struct page *p)
{
    p->background = engine_new(SPRITE_BYTES);
    sprite_init(p->background, p->page_art, 1, 0);
    sprite_origin(p->background, 0.0f, 0.0f, 0.0f);
    sprite_depth(p->background, PAGE_DEPTH);
    ((colour_fn *)method(p->background, SPRITE_COLOUR))(p->background, OPAQUE, OPAQUE, OPAQUE,
                                                         OPAQUE);
    ((alpha_fn *)method(p->background, SPRITE_ALPHA))(p->background, OPAQUE);
    sprite_show(p->background, 0);
    for (int i = 0; i < SHEETS; i++) {
        float x = (float)(TABS_X + TAB_PITCH * i);
        p->tab[i] = place(new_part(p->parts_art, &TAB, TAB_STEP * i, PART_DEPTH), x, TABS_Y);
        p->current_tab[i] =
            place(new_part(p->parts_art, &CURRENT_TAB, TAB_STEP * i, PART_DEPTH), x, TABS_Y);
    }
    p->highlight_tick =
        place(new_part(p->parts_art, &HIGHLIGHT_TICK, 0, PART_DEPTH), HIGHLIGHT_X, CHECKBOX_Y);
    p->notices_tick =
        place(new_part(p->parts_art, &NOTICES_TICK, 0, PART_DEPTH), NOTICES_X, CHECKBOX_Y);
    p->more = place(new_part(p->parts_art, &MORE_BELOW, 0, PART_DEPTH), MORE_X, MORE_Y);
    for (int row = 0; row < ROWS; row++) {
        float y = ROW_TOP + ROW_PITCH * row;
        p->badge[row] = place(new_part(p->parts_art, &NEW_BADGE, 0, PART_DEPTH), BADGE_X,
                              y + BADGE_DROP);
        p->underline[row] = place(new_part(p->parts_art, &UNDERLINE, 0, PART_DEPTH),
                                  UNDERLINE_X, y + UNDERLINE_DROP);
        new_line(&p->row[row]);
    }
    for (int i = 0; i < TITLE_LINES; i++)
        new_line(&p->title[i]);
    for (int i = 0; i < BODY_LINES; i++)
        new_line(&p->body[i]);
    p->built = 1;
}

/* Loads the art on first use. The images arrive some frames after the request. */
static int art_ready(struct page *p)
{
    if (p->built)
        return 1;
    if (!p->page_art) {
        p->page_art = engine_new(LOADER_BYTES);
        loader_init(p->page_art, PAGE_PATH, LOADER_FLAGS);
        p->parts_art = engine_new(LOADER_BYTES);
        loader_init(p->parts_art, PARTS_PATH, LOADER_FLAGS);
    }
    if (!loader_poll(p->page_art, LOADER_DONE) || !loader_poll(p->parts_art, LOADER_DONE))
        return 0;
    build(p);
    return 1;
}

static int is_shown(const struct page *p, int id)
{
    return entry_of(id) && has(p->shown, id);
}

/* The entry panel: the cursor's title, then its body from the scrolled-to line. */
static void draw_entry(struct state *s, struct page *p)
{
    const struct entry *entry = entry_of(p->cursor);
    int titles = entry ? entry->title_lines : 0;
    for (int i = 0; i < TITLE_LINES; i++) {
        if (i < titles)
            set_line(s, &p->title[i], TITLE_SIZE, line_of(entry->title, i), TEXT_X,
                     (float)(TITLE_TOP + TITLE_PITCH * i));
        else
            show_line(&p->title[i], 0);
    }
    int top = TITLE_TOP + TITLE_PITCH * (titles ? titles : 1) + BODY_GAP;
    int room = (BODY_BOTTOM - top) / BODY_PITCH;
    if (room > BODY_LINES)
        room = BODY_LINES;
    int lines = entry ? entry->body_lines : 0;
    for (int i = 0; i < BODY_LINES; i++) {
        int index = p->scroll + i;
        if (i < room && index < lines)
            set_line(s, &p->body[i], BODY_SIZE, line_of(entry->body, index), TEXT_X,
                     (float)(top + BODY_PITCH * i));
        else
            show_line(&p->body[i], 0);
    }
    sprite_show(p->more, p->scroll + room < lines);
}

static int body_room(const struct page *p)
{
    const struct entry *entry = entry_of(p->cursor);
    int titles = entry && entry->title_lines ? entry->title_lines : 1;
    int room = (BODY_BOTTOM - TITLE_TOP - TITLE_PITCH * titles - BODY_GAP) / BODY_PITCH;
    return room > BODY_LINES ? BODY_LINES : room;
}

static void colour_row(struct page *p, int id, int r, int g, int b)
{
    int row = id - p->sheet * ROWS;
    if (row >= 0 && row < ROWS && is_shown(p, id))
        colour_line(&p->row[row], r, g, b);
}

/* The list panel: the page tab's 20 rows, blank where an entry is locked. */
static void draw_sheet(struct state *s, struct page *p)
{
    void *context = context_of(s);
    for (int i = 0; i < SHEETS; i++) {
        sprite_show(p->tab[i], i != p->sheet);
        sprite_show(p->current_tab[i], i == p->sheet);
    }
    for (int row = 0; row < ROWS; row++) {
        int id = p->sheet * ROWS + row;
        int shown = is_shown(p, id);
        if (shown)
            set_line(s, &p->row[row], ROW_SIZE, data_text(entry_of(id)->row), ROW_X,
                     ROW_TOP + ROW_PITCH * row);
        else
            show_line(&p->row[row], 0);
        sprite_show(p->underline[row], shown);
        sprite_show(p->badge[row], shown && !looked_at(context, id));
    }
    colour_row(p, p->cursor, CURSOR_RED, CURSOR_GREEN, CURSOR_BLUE);
}

static void draw_checkboxes(struct state *s, struct page *p)
{
    void *context = context_of(s);
    sprite_show(p->highlight_tick, highlighting(context));
    sprite_show(p->notices_tick, notices_on(context));
}

/* Moves the cursor to an entry, turning the page tab to it, and marks it looked at. */
static void select_entry(struct state *s, struct page *p, int id)
{
    int sheet = id >= 0 ? id / ROWS : p->sheet;
    int old = p->cursor;
    p->cursor = id;
    p->scroll = 0;
    if (id >= 0)
        look_at(context_of(s), id);
    if (sheet != p->sheet) {
        p->sheet = sheet;
        draw_sheet(s, p);
    } else {
        colour_row(p, old, WHITE, WHITE, WHITE);
        colour_row(p, id, CURSOR_RED, CURSOR_GREEN, CURSOR_BLUE);
        int row = id - p->sheet * ROWS;
        if (row >= 0 && row < ROWS)
            sprite_show(p->badge[row], 0);
    }
    draw_entry(s, p);
}

/* The next shown entry after `from` in `step`'s direction, or NO_ENTRY. */
static int next_shown(const struct page *p, int from, int step)
{
    int count = dango_data()->count;
    for (int id = from + step; id >= 0 && id < count; id += step)
        if (is_shown(p, id))
            return id;
    return NO_ENTRY;
}

/* `index` moved into 0 to `count` - 1, wrapping around at either end. */
static int wrap_around(int index, int count)
{
    return index < 0 ? count - 1 : index >= count ? 0 : index;
}

static void turn_sheet(struct state *s, struct page *p, int sheet)
{
    p->sheet = wrap_around(sheet, SHEETS);
    int first = next_shown(p, p->sheet * ROWS - 1, 1);
    p->cursor = first >= 0 && first < (p->sheet + 1) * ROWS ? first : NO_ENTRY;
    p->scroll = 0;
    if (p->cursor >= 0)
        look_at(context_of(s), p->cursor);
    draw_sheet(s, p);
    draw_entry(s, p);
}

static void show_page(struct page *p, int visible)
{
    sprite_show(p->background, visible);
    if (visible)
        return;
    for (int i = 0; i < SHEETS; i++) {
        sprite_show(p->tab[i], 0);
        sprite_show(p->current_tab[i], 0);
    }
    sprite_show(p->highlight_tick, 0);
    sprite_show(p->notices_tick, 0);
    sprite_show(p->more, 0);
    for (int row = 0; row < ROWS; row++) {
        sprite_show(p->badge[row], 0);
        sprite_show(p->underline[row], 0);
        show_line(&p->row[row], 0);
    }
    for (int i = 0; i < TITLE_LINES; i++)
        show_line(&p->title[i], 0);
    for (int i = 0; i < BODY_LINES; i++)
        show_line(&p->body[i], 0);
}

static void draw(struct state *s, struct page *p)
{
    show_page(p, 1);
    draw_sheet(s, p);
    draw_checkboxes(s, p);
    draw_entry(s, p);
    text_flush(renderer_of(s));
}

static void hide_notice(struct page *p)
{
    p->notice_frames = 0;
    if (p->notice_built) {
        show_line(&p->notice, 0);
        show_line(&p->notice_term, 0);
    }
}

/* Covers the message: notes its entries and stops auto and skip. */
static void open_page(struct state *s, struct page *p, void *sys, int entry)
{
    void *context = context_of(s);
    *(unsigned *)((u8 *)sys + SYS_ADV_FLAGS) &= ~ADV_AUTO_AND_SKIP;
    p->terms = 0;
    const struct shown *on_screen = &s->slots[s->message.slot];
    for (int i = 0; i < on_screen->count; i++) {
        int seen = 0;
        for (int j = 0; j < p->terms; j++)
            seen |= p->term[j] == on_screen->term[i].entry;
        if (!seen && entry_of(on_screen->term[i].entry))
            p->term[p->terms++] = on_screen->term[i].entry;
    }
    for (int id = 0; id < ENTRIES_MAX; id++)
        set_bit(p->shown, id, unlocked(context, id));
    for (int i = 0; i < p->terms; i++)
        set_bit(p->shown, p->term[i], 1);
    if (entry < 0 && p->terms)
        entry = p->term[0];
    if (entry < 0 && is_shown(p, p->cursor))
        entry = p->cursor;
    if (entry < 0)
        entry = next_shown(p, -1, 1);
    p->term_at = 0;
    for (int i = 0; i < p->terms; i++)
        if (p->term[i] == entry)
            p->term_at = i;
    if (entry != p->cursor)
        p->scroll = 0;
    p->cursor = entry;
    if (p->cursor >= 0) {
        p->sheet = p->cursor / ROWS;
        look_at(context, p->cursor);
    }
    hide_notice(p);
    p->open = 1;
    if (art_ready(p))
        draw(s, p);
}

static void close_page(struct page *p)
{
    p->open = 0;
    if (p->built)
        show_page(p, 0);
}

/* Shows term colouring's new state on the covered message too. */
static void toggle_highlighting(struct state *s, struct page *p)
{
    void *context = context_of(s);
    int on = !highlighting(context);
    set_highlighting(context, on);
    const struct shown *on_screen = &s->slots[s->message.slot];
    for (int i = 0; i < on_screen->count; i++)
        colour_glyphs(s->message.window, s->message.slot, on_screen->term[i].first,
                      on_screen->term[i].end, on ? TERM_RED : WHITE, on ? TERM_GREEN : WHITE,
                      on ? TERM_BLUE : WHITE);
    draw_checkboxes(s, p);
}

static void toggle_notices(struct state *s, struct page *p)
{
    int *off = variable(context_of(s), NOTICES_OFF_VARIABLE);
    *off = !*off;
    draw_checkboxes(s, p);
}

static int inside(int x, int y, int left, int top, int width, int height)
{
    return x >= left && x < left + width && y >= top && y < top + height;
}

/* Acts on a touch of the page. Returns whether it closed the page. */
static int page_touch(struct state *s, struct page *p, int x, int y)
{
    if (inside(x, y, EXIT_X, EXIT_Y, EXIT_WIDTH, EXIT_HEIGHT)) {
        close_page(p);
        return 1;
    }
    if (inside(x, y, HIGHLIGHT_X, CHECKBOX_Y, CHECKBOX_WIDTH, CHECKBOX_HEIGHT))
        toggle_highlighting(s, p);
    else if (inside(x, y, NOTICES_X, CHECKBOX_Y, CHECKBOX_WIDTH, CHECKBOX_HEIGHT))
        toggle_notices(s, p);
    for (int i = 0; i < SHEETS; i++)
        if (inside(x, y, TABS_X + TAB_PITCH * i, TABS_Y, TAB.width, TAB.height) && i != p->sheet)
            turn_sheet(s, p, i);
    if (x >= ROW_LEFT && x < ROW_RIGHT && y >= ROW_TOP) {
        int row = (int)((y - ROW_TOP) / ROW_PITCH);
        int id = p->sheet * ROWS + row;
        if (row < ROWS && is_shown(p, id) && id != p->cursor)
            select_entry(s, p, id);
    }
    return 0;
}

static void page_input(struct state *s, struct page *p, void *input, int touch, int x, int y)
{
    if (touch && page_touch(s, p, x, y))
        return;
    if (input_pressed(input, BUTTON_CROSS, 1, 0)) {
        close_page(p);
        return;
    }
    if (input_pressed(input, BUTTON_TRIANGLE, 1, 0))
        toggle_highlighting(s, p);
    if (input_pressed(input, BUTTON_SQUARE, 1, 0))
        toggle_notices(s, p);
    int sheet_step = input_pressed(input, BUTTON_R, 1, 0) - input_pressed(input, BUTTON_L, 1, 0);
    if (sheet_step)
        turn_sheet(s, p, p->sheet + sheet_step);
    int step = input_pressed(input, BUTTON_DOWN, 1, 0) - input_pressed(input, BUTTON_UP, 1, 0)
        + input_pressed(input, BUTTON_STICK_DOWN, 1, 0)
        - input_pressed(input, BUTTON_STICK_UP, 1, 0);
    if (step) {
        int from = p->cursor >= 0 ? p->cursor : p->sheet * ROWS - (step > 0);
        int id = next_shown(p, from, step > 0 ? 1 : -1);
        if (id >= 0)
            select_entry(s, p, id);
    }
    int term_step =
        input_pressed(input, BUTTON_RIGHT, 1, 0) - input_pressed(input, BUTTON_LEFT, 1, 0);
    if (term_step && p->terms > 1) {
        p->term_at = wrap_around(p->term_at + term_step, p->terms);
        select_entry(s, p, p->term[p->term_at]);
    }
    int scroll = input_pressed(input, BUTTON_RIGHT_STICK_DOWN, 1, 0)
        - input_pressed(input, BUTTON_RIGHT_STICK_UP, 1, 0);
    const struct entry *entry = entry_of(p->cursor);
    if (scroll && entry) {
        int last = entry->body_lines - body_room(p);
        int to = p->scroll + scroll;
        to = to > last ? last : to;
        to = to < 0 ? 0 : to;
        if (to != p->scroll) {
            p->scroll = to;
            draw_entry(s, p);
        }
    }
    text_flush(renderer_of(s));
}

/* The notice for an entry that just unlocked. */
static void notify(struct state *s, struct page *p, int id)
{
    const struct entry *entry = entry_of(id);
    if (!entry)
        return;
    if (!p->notice_built) {
        new_line(&p->notice);
        new_line(&p->notice_term);
        p->notice_built = 1;
    }
    char term[LINE_MAX];
    int n = append(term, 0, "\"");
    for (int i = 0; i < entry->title_lines; i++) {
        if (i)
            n = append(term, n, " ");
        n = append(term, n, line_of(entry->title, i));
    }
    append(term, n, "\"");
    set_line(s, &p->notice, NOTICE_SIZE, NOTICE, NOTICE_X, NOTICE_Y);
    set_line(s, &p->notice_term, NOTICE_TERM_SIZE, term, NOTICE_X, NOTICE_TERM_Y);
    colour_line(&p->notice_term, TERM_RED, TERM_GREEN, TERM_BLUE);
    text_flush(renderer_of(s));
    p->notice_frames = NOTICE_FRAMES;
}

/*
 * Watches the locked entries of the message on screen. An entry unlocks when its message is
 * left, so its notice shows as the next message comes up. Entries that unlock together get
 * their notices one after another. A notice hides with the window, and goes when a menu takes
 * over: menus draw under the notice's text.
 */
static void watch_unlocks(struct state *s, struct page *p, unsigned flags)
{
    void *context = context_of(s);
    const struct shown *on_screen = &s->slots[s->message.slot];
    for (int i = 0; i < on_screen->count; i++) {
        int id = on_screen->term[i].entry;
        if (entry_of(id) && !has(p->watched, id) && !unlocked(context, id))
            set_bit(p->watched, id, 1);
    }
    for (int id = 0; id < ENTRIES_MAX; id++) {
        if (!has(p->watched, id) || !unlocked(context, id))
            continue;
        set_bit(p->watched, id, 0);
        set_bit(p->waiting, id, notices_on(context));
    }
    if (flags & ADV_HANDING_OVER) {
        hide_notice(p);
        return;
    }
    if (p->notice_frames) {
        show_line(&p->notice, !(flags & ADV_WINDOW_HIDDEN));
        show_line(&p->notice_term, !(flags & ADV_WINDOW_HIDDEN));
    }
    if (p->notice_frames && --p->notice_frames)
        return;
    hide_notice(p);
    for (int id = 0; id < ENTRIES_MAX; id++) {
        if (has(p->waiting, id)) {
            set_bit(p->waiting, id, 0);
            notify(s, p, id);
            return;
        }
    }
}

/* Whether the Config's "D-pad right" row leaves the button to the Dangopedia (config.c). */
static int open_button_free(void *sys)
{
    void *config = *(void **)((u8 *)sys + SYS_CONFIG);
    if (!((get_fn *)method(config, CONFIG_GET))(config, CONFIG_CUSTOM_CONTROLS))
        config = *(void **)((u8 *)sys + SYS_BASIC_CONFIG);
    void *parent = *(void **)((u8 *)config + CONFIG_PARENT);
    unsigned own = *(unsigned *)((u8 *)config + CONFIG_OWN_ITEMS);
    if (parent && !(own & CONFIG_OWN_BINDINGS))
        config = parent;
    return !((find_button_fn *)method(config, CONFIG_FIND_BUTTON))(config, OPEN_BUTTON, 0, 0);
}

/* A message that is still typing out, or hidden by Select, does not open the page. */
static int can_open(const struct state *s, void *sys)
{
    unsigned flags = *(unsigned *)((u8 *)sys + SYS_ADV_FLAGS);
    const u8 *window = s->message.window;
    return !(flags & ADV_WINDOW_HIDDEN)
        && !(*(const unsigned *)(window + WINDOW_FLAGS) & WINDOW_TYPING);
}

/* Whether a touch began this frame, and where on screen. */
static int touched(void *sys, int *x, int *y)
{
    const int *touch = (const int *)((u8 *)sys + SYS_TOUCH);
    if (touch[TOUCH_EVENT] != TOUCH_PRESS)
        return 0;
    unsigned position = touch[TOUCH_POSITION];
    *x = (int)(position & 0xffff);
    *y = (int)(position >> 16);
    return 1;
}

/* The entry of the coloured term at a screen position, or NO_ENTRY. */
static int touched_term(const struct message *message, int x, int y)
{
    u8 *sprite = *(u8 **)((u8 *)message->window + WINDOW_TEXT_SPRITES + 4 * message->slot);
    if (!sprite)
        return NO_ENTRY;
    x -= (int)*(float *)(sprite + SPRITE_ORIGIN_X);
    y -= (int)*(float *)(sprite + SPRITE_ORIGIN_Y);
    const struct hits *hits = &message->hits;
    for (int i = 0; i < hits->count; i++) {
        const struct hit *hit = &hits->hit[i];
        if (x >= hit->left && x < hit->right && y >= hit->top && y < hit->bottom)
            return hit->entry;
    }
    return NO_ENTRY;
}

/*
 * The message's own input poll. A menu that takes over may snapshot the screen at once, so the
 * notice goes in the same frame.
 */
static void poll(struct page *p, void *sys)
{
    adv_input(sys);
    if (*(unsigned *)((u8 *)sys + SYS_ADV_FLAGS) & ADV_HANDING_OVER)
        hide_notice(p);
}

/* Replaces the ADV system's message-wait input poll, at 0x81029f7c. */
void hook_adv_input(void *sys)
{
    struct state *s = state();
    if (!s->message.window) {
        adv_input(sys);
        return;
    }
    struct page *p = page_of(s);
    void *input = *(void **)(engine_globals() + GLOBALS_INPUT);
    int x = 0;
    int y = 0;
    int touch = touched(sys, &x, &y);
    if (p->open) {
        if (touch)
            p->touch_taken = 1;
        if (!p->built) {
            if (art_ready(p))
                draw(s, p);
            return;
        }
        page_input(s, p, input, touch, x, y);
        return;
    }
    watch_unlocks(s, p, *(unsigned *)((u8 *)sys + SYS_ADV_FLAGS));
    if (p->touch_taken && !touch) {
        /* The rest of a touch the page took must not reach the message as a tap. */
        int event = *(const int *)((u8 *)sys + SYS_TOUCH + 4 * TOUCH_EVENT);
        if (event == TOUCH_RELEASE)
            p->touch_taken = 0;
        if (event)
            return;
    }
    if (touch)
        p->touch_taken = 0;
    if (!can_open(s, sys)) {
        poll(p, sys);
        return;
    }
    int entry = touch ? touched_term(&s->message, x, y) : NO_ENTRY;
    if (entry < 0
        && !(open_button_free(sys) && input_pressed(input, OPEN_BUTTON, 1, 0))) {
        poll(p, sys);
        return;
    }
    p->touch_taken = touch;
    open_page(s, p, sys, entry);
}
