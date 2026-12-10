/*
 * Taller buttons for choice options laid out on more than one line.
 *
 * The eboot patch caps the choice text at 472 px, so the engine's buttons all keep the art's
 * 665 px width, and the word wrap (wrap.c) breaks a long option over 2 or 3 lines. The engine
 * still places every button 64 px tall and 72 px below the last, in its layout (0x8105dc16)
 * and in two copies inside its per-frame update (0x8105dfa0). This hook runs that update, then
 * moves each button down by the extra height of the buttons above it and draws a tall button
 * from the art's tall cells (crates/images/src/choice.rs). The stack keeps its centre in the
 * centre position and grows upwards in the bottom position.
 *
 * The update's touch hit test still sees one-line buttons, so the hook moves the touch point
 * from a tall button into the engine's button of the same option for the call.
 *
 * Choices without a wrapped option are left exactly as the engine lays them out.
 */

#include "payload.h"

extern int choice_update(void *choice);
extern void sprite_rect(void *sprite, void *image, int left, int top, int right, int bottom,
                        int unused, int x, int y);
extern void sprite_origin(void *sprite, float x, float y, float z);
extern void sprite_position(void *sprite, float x, float y, float z);
extern void sprite_scale(void *sprite, float x, float y, float z);
extern void sprite_depth(void *sprite, float depth);
extern void sprite_show(void *sprite, int visible);

/* The choice object. Each per-option field is an array of 8. */
#define CHOICE_CONTEXT 0x64
#define CHOICE_VISIBLE 0x68
#define CHOICE_COUNT 0x7c
#define CHOICE_SELECTED 0x84
#define CHOICE_ALPHA 0x8c
/* 0 for the story's choices, drawn with selframe2. */
#define CHOICE_STYLE 0x88
#define CHOICE_Y 0x90
#define CHOICE_ART 0xbc
#define CHOICE_FRAMES 0xc4
#define CHOICE_TEXT 0xe4
#define CHOICE_SHADOW 0x104
#define CHOICE_WIDTH 0x128
#define OPTIONS_MAX 8

/* The context's touch panel state, and its config, whose method 15 reads a setting. */
#define CONTEXT_TOUCH_Y 0x36f2
#define CONTEXT_CONFIG 0x36c0
#define CONFIG_READ 15
#define SETTING_CHOICE_POSITION 2
#define POSITION_BOTTOM 1

/* A sprite's position, as sprite_position sets it, a flag the engine sets on the choice's frames,
 * and its alpha method. */
#define SPRITE_X 0x80
#define SPRITE_Y 0x84
#define SPRITE_FLAG 16
#define SPRITE_ALPHA 13
/* The choice frames' sort key, from 0x810b44b8. Text sprites sort in front of it. */
#define FRAME_DEPTH 0.82f
/* A text sprite's laid-out text. */
#define TEXT_SPRITE_LAYOUT 0x11c

#define SCREEN_WIDTH 960
#define PITCH 72
#define STAGGER 30
/* The hit test's button height. */
#define HIT_HEIGHT 63
#define LINE_PITCH 41

/* The art: three pieces per button, and the tall buttons' cells below the original rows. */
#define CAP 128
#define MIDDLE 16
#define BUTTON_HEIGHT 64
#define CELL_WIDTH (2 * CAP + MIDDLE)
#define CELLS_PER_ROW 3
#define ATLAS_TOP (2 * BUTTON_HEIGHT)
#define LINES_MAX 3
#define CELL_HEIGHT (BUTTON_HEIGHT + LINE_PITCH * (LINES_MAX - 1))

struct frame {
    void *piece[3];
};

struct stack {
    int count;
    int lines[OPTIONS_MAX];
    /* How far each button sits below where the engine puts it. */
    int down[OPTIONS_MAX];
};

typedef int config_read_fn(void *config, int setting);
typedef void alpha_fn(void *sprite, int alpha);

static int field(void *object, int offset)
{
    return *(int *)((u8 *)object + offset);
}

static void *pointer(void *object, int offset)
{
    return *(void **)((u8 *)object + offset);
}

static float *position(void *sprite, int offset)
{
    return (float *)((u8 *)sprite + offset);
}

static int lines(void *text_sprite)
{
    struct layout *layout = pointer(text_sprite, TEXT_SPRITE_LAYOUT);
    return layout && layout->lines > 1 ? layout->lines : 1;
}

static int at_bottom(void *choice)
{
    void *config = *(void **)((u8 *)pointer(choice, CHOICE_CONTEXT) + CONTEXT_CONFIG);
    config_read_fn *read = (*(config_read_fn ***)config)[CONFIG_READ];
    return read(config, SETTING_CHOICE_POSITION) == POSITION_BOTTOM;
}

/* Measures the choice's options. Returns 0 when every option fits one line. */
static int measure(void *choice, struct stack *stack)
{
    stack->count = field(choice, CHOICE_COUNT);
    if (field(choice, CHOICE_STYLE) != 0 || stack->count < 1 || stack->count > OPTIONS_MAX)
        return 0;
    int extra = 0;
    for (int i = 0; i < stack->count; i++) {
        stack->lines[i] = lines(pointer(choice, CHOICE_TEXT + 4 * i));
        extra += LINE_PITCH * (stack->lines[i] - 1);
    }
    if (!extra)
        return 0;
    int down = at_bottom(choice) ? -extra : -(extra / 2);
    for (int i = 0; i < stack->count; i++) {
        stack->down[i] = down;
        down += LINE_PITCH * (stack->lines[i] - 1);
    }
    return 1;
}

/* Where the engine's hit test finds the option a touch at y hits on the tall buttons. */
static int engine_touch_y(void *choice, const struct stack *stack, int y)
{
    int top = field(choice, CHOICE_Y);
    for (int i = 0; i < stack->count; i++) {
        int engine_top = top + PITCH * i;
        int inside = y - (engine_top + stack->down[i]);
        int height = HIT_HEIGHT + LINE_PITCH * (stack->lines[i] - 1);
        if (inside >= 0 && inside < height)
            return engine_top + (inside < HIT_HEIGHT ? inside : HIT_HEIGHT - 1);
    }
    return top - 1;
}

/*
 * Draws a tall button from its cell of the art. A new rectangle resets the sprite, so this sets
 * again what the engine's layout sets on a frame piece after its rectangle, and the position
 * and scale its update set this frame.
 */
static void draw_tall(void *choice, struct frame *frame, int lines, int highlighted,
                      const float *origins, const float *scales, float y_origin)
{
    int cell = (lines - 2) * 2 + highlighted;
    int row = cell / CELLS_PER_ROW;
    int left = (cell - row * CELLS_PER_ROW) * CELL_WIDTH;
    int top = ATLAS_TOP + row * CELL_HEIGHT;
    int bottom = top + BUTTON_HEIGHT + LINE_PITCH * (lines - 1);
    int edges[4] = {left, left + CAP, left + CAP + MIDDLE, left + CELL_WIDTH};
    float x = *position(frame->piece[0], SPRITE_X);
    float y = *position(frame->piece[0], SPRITE_Y);
    for (int k = 0; k < 3; k++) {
        u8 *piece = frame->piece[k];
        sprite_rect(piece, pointer(choice, CHOICE_ART), edges[k], top, edges[k + 1], bottom, 0, 0,
                    0);
        sprite_origin(piece, origins[k] / scales[k], y_origin, 0);
        sprite_depth(piece, FRAME_DEPTH);
        sprite_show(piece, *((u8 *)choice + CHOICE_VISIBLE));
        piece[SPRITE_FLAG] = 1;
        alpha_fn *alpha = (*(alpha_fn ***)piece)[SPRITE_ALPHA];
        alpha(piece, field(choice, CHOICE_ALPHA));
        sprite_position(piece, x / scales[k], y, 0);
        sprite_scale(piece, scales[k], 1, 1);
    }
}

/* Moves the buttons the engine placed this frame down to their place in the stack. */
static void place(void *choice, const struct stack *stack)
{
    int count = stack->count;
    int width = field(choice, CHOICE_WIDTH);
    int left = (SCREEN_WIDTH - width) / 2 - STAGGER * (count / 2)
               + (count % 2 == 0 ? STAGGER / 2 : 0);
    float scales[3] = {1, (float)(width - 2 * CAP) / MIDDLE, 1};
    float origins[3] = {left, left + CAP, left + width - CAP};
    int selected = field(choice, CHOICE_SELECTED);
    for (int i = 0; i < count; i++) {
        struct frame *frame = pointer(choice, CHOICE_FRAMES + 4 * i);
        float y_origin = PITCH * i + stack->down[i];
        /* The engine moves an option's frame and text together, so the left cap shows where. */
        float y = *position(frame->piece[0], SPRITE_Y) + stack->down[i];
        if (stack->lines[i] > 1)
            draw_tall(choice, frame, stack->lines[i], i == selected, origins, scales, y_origin);
        else
            for (int k = 0; k < 3; k++)
                sprite_origin(frame->piece[k], origins[k] / scales[k], y_origin, 0);
        void *texts[2] = {pointer(choice, CHOICE_TEXT + 4 * i),
                          pointer(choice, CHOICE_SHADOW + 4 * i)};
        for (int k = 0; k < 2; k++)
            sprite_position(texts[k], *position(texts[k], SPRITE_X), y, 0);
    }
}

int hook_choice_update(void *choice)
{
    struct stack stack;
    if (!measure(choice, &stack))
        return choice_update(choice);
    s16 *touch_y = (s16 *)((u8 *)pointer(choice, CHOICE_CONTEXT) + CONTEXT_TOUCH_Y);
    s16 touched = *touch_y;
    *touch_y = engine_touch_y(choice, &stack, touched);
    int result = choice_update(choice);
    *touch_y = touched;
    place(choice, &stack);
    return result;
}
