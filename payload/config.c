/*
 * The Config's "D-pad right" row: Dangopedia, Next line or Same as R.
 *
 * The retail row reads Next line, Same as R and None, with None the default. The engine keeps
 * no setting for it: the buttons tab reads the row's value from the button bindings, D-pad right
 * bound to advancing or to R's job or to nothing, and writes the bindings back when the row
 * changes. These hooks put the row's first place to the binding to nothing, which leaves the
 * button to the Dangopedia (page.c), and move the retail choices one place right. The default
 * binding binds nothing, so Dangopedia is the default. crates/images/src/render.tsv draws the
 * row's labels in the same order.
 */

#include "payload.h"

/* The buttons tab's methods that read the row values from the bindings and write them back. */
extern void buttons_read(void *tab);
extern void buttons_write(void *tab);

/* The D-pad right row's value in the buttons tab. */
#define TAB_DPAD_RIGHT 184

enum engine_choice { ENGINE_NEXT_LINE, ENGINE_SAME_AS_R, ENGINE_NONE };
enum row_choice { ROW_DANGOPEDIA, ROW_NEXT_LINE, ROW_SAME_AS_R };

static int *dpad_right(void *tab)
{
    return (int *)((u8 *)tab + TAB_DPAD_RIGHT);
}

/* Replaces the tab's calls to buttons_read, at 0x81012300 and 0x810a19fe. */
void hook_buttons_read(void *tab)
{
    buttons_read(tab);
    int engine = *dpad_right(tab);
    *dpad_right(tab) = engine == ENGINE_NONE ? ROW_DANGOPEDIA : engine + 1;
}

/* Replaces the tab's calls to buttons_write, at 0x81012e34 and 0x81012e9a. */
void hook_buttons_write(void *tab)
{
    int row = *dpad_right(tab);
    *dpad_right(tab) = row == ROW_DANGOPEDIA ? ENGINE_NONE : row - 1;
    buttons_write(tab);
    *dpad_right(tab) = row;
}
