/*
 * The protagonist's names in English: Steam's rules for the name entry screen, 16-character
 * storage, and the placeholder expansion with English names.
 *
 * The engine stores each name in two integer variables, so it keeps 8 bytes. These setters and
 * getters keep bytes 8-15 in variables 3004-3007 as well, which neither the engine nor any
 * script uses. The engine's other name routines (reset, defaults, the default comparison) still
 * touch only the first 8 bytes. That stays correct because the defaults, Okazaki and Tomoya,
 * end inside those 8 bytes.
 */

#include "payload.h"

#define NAME_MAX 16
#define NAME_WORDS (NAME_MAX / 4)

#define SJIS_ASTERISK_LEAD 0x81
#define SJIS_ASTERISK_TRAIL 0x96
#define SJIS_PERCENT_TRAIL 0x93
#define SJIS_FULL_WIDTH_LEAD 0x82
#define SJIS_FULL_WIDTH_A 0x60
#define SJIS_FULL_WIDTH_F 0x65

/* ％Ａ–％Ｆ pick their text by variables 900-905, which the scripts set. */
#define SELECTOR_FIRST 900
#define SELECTORS 6

extern int *name_variable(void *bank, int index);
extern int *script_variable(void *bank, int index);
extern const char default_surname[] __attribute__((visibility("hidden")));
extern const char default_given[] __attribute__((visibility("hidden")));

static const short SURNAME_VARIABLES[NAME_WORDS] = {3000, 3001, 3004, 3005};
static const short GIVEN_VARIABLES[NAME_WORDS] = {3002, 3003, 3006, 3007};
_Static_assert(NAME_VARIABLES_FIRST == 3000 && NAME_VARIABLES == 8, "the names keep 3000-3007");

static void *bank(void *context)
{
    return *(void **)((u8 *)context + CONTEXT_BANK);
}

static void store(const short *variables, const char *name, void *context)
{
    int ended = 0;
    for (int word = 0; word < NAME_WORDS; word++) {
        u8 *bytes = (u8 *)name_variable(bank(context), variables[word]);
        for (int i = 0; i < 4; i++) {
            u8 byte = ended ? 0 : name[word * 4 + i];
            ended = !byte;
            bytes[i] = byte;
        }
    }
}

/* Copies text into dst from `at` on, keeping room for the NUL. Returns the new end. */
static int append(char *dst, int size, int at, const char *text)
{
    while (*text && at < size - 1)
        dst[at++] = *text++;
    return at;
}

/* Reads a name into dst, NUL-terminated within size, or the default when it is empty. */
static void load(const short *variables, const char *fallback, char *dst, int size, void *context)
{
    char name[NAME_MAX + 1];
    for (int word = 0; word < NAME_WORDS; word++) {
        const u8 *bytes = (const u8 *)name_variable(bank(context), variables[word]);
        for (int i = 0; i < 4; i++)
            name[word * 4 + i] = bytes[i];
    }
    name[NAME_MAX] = 0;
    dst[append(dst, size, 0, name[0] ? name : fallback)] = 0;
}

void set_surname(const char *name, int size, void *context)
{
    (void)size;
    store(SURNAME_VARIABLES, name, context);
}

void set_given_name(const char *name, int size, void *context)
{
    (void)size;
    store(GIVEN_VARIABLES, name, context);
}

void get_surname(char *dst, int size, void *context)
{
    load(SURNAME_VARIABLES, default_surname, dst, size, context);
}

void get_given_name(char *dst, int size, void *context)
{
    load(GIVEN_VARIABLES, default_given, dst, size, context);
}

/* Steam's rule: ASCII letters and digits only. Returns 1 when valid, -1 otherwise. An empty
 * name passes, and the name screen then uses the default. */
int check_name(void *task, const char *name)
{
    (void)task;
    for (const u8 *c = (const u8 *)name; *c; c++) {
        int letter = (*c >= 'A' && *c <= 'Z') || (*c >= 'a' && *c <= 'z');
        int digit = *c >= '0' && *c <= '9';
        if (!letter && !digit)
            return -1;
    }
    return 1;
}

/* ％Ａ–％Ｄ: the names Steam sets with SetLocalName at the same story points. */
static const char *fixed_name(int token, int selector)
{
    switch (token) {
    case 0:
        return selector == 0 ? "Girl" : selector == 1 ? "Furukawa" : selector == 2 ? "Nagisa" : "";
    case 1:
        return selector == 0 ? "Man" : selector == 1 ? "Akio" : "";
    case 2:
        return selector == 0 ? "Furukawa" : selector == 1 ? "Nagisa" : "";
    case 3:
        return selector == 0 ? "Ibuki-san" : selector == 1 ? "Ibuki-sensei" : "";
    default:
        return "";
    }
}

/*
 * Replaces the engine's expansion routine, which grew its write offset by each name's full
 * length even when the bounded copy cut it, and so overflowed its buffer with long names.
 * Returns 0 for a NULL source and 1 otherwise, as the engine does.
 */
int substitute(char *dst, int size, const char *src, int expand, void *context)
{
    if (!src) {
        dst[0] = 0;
        return 0;
    }
    char surname[NAME_MAX + 1];
    char given[NAME_MAX + 1];
    get_surname(surname, sizeof surname, context);
    get_given_name(given, sizeof given, context);
    int selectors[SELECTORS];
    for (int i = 0; i < SELECTORS; i++)
        selectors[i] = *script_variable(bank(context), SELECTOR_FIRST + i);

    const u8 *in = (const u8 *)src;
    int out = 0;
    while (*in) {
        int token = -1;
        if (in[0] == SJIS_ASTERISK_LEAD && (in[1] == SJIS_ASTERISK_TRAIL || in[1] == SJIS_PERCENT_TRAIL)
            && in[2] == SJIS_FULL_WIDTH_LEAD && in[3] >= SJIS_FULL_WIDTH_A && in[3] <= SJIS_FULL_WIDTH_F)
            token = in[3] - SJIS_FULL_WIDTH_A;

        if (in[1] == SJIS_ASTERISK_TRAIL && expand && token == 0) {
            out = append(dst, size, out, surname);
        } else if (in[1] == SJIS_ASTERISK_TRAIL && expand && token == 1) {
            out = append(dst, size, out, given);
        } else if (in[1] == SJIS_PERCENT_TRAIL && token >= 0 && token <= 3) {
            out = append(dst, size, out, fixed_name(token, selectors[token]));
        } else if (in[1] == SJIS_PERCENT_TRAIL && token >= 4) {
            /* ％Ｅ: Nagisa's form of address for the protagonist, ％Ｆ: Sanae's. */
            int by_given = selectors[token] == 1;
            out = append(dst, size, out, by_given ? given : surname);
            out = append(dst, size, out, by_given && token == 4 ? "-kun" : "-san");
        } else {
            int bytes = is_lead_byte(in[0]) && in[1] ? 2 : 1;
            if (out + bytes >= size)
                break;
            for (int i = 0; i < bytes; i++)
                dst[out++] = *in++;
            continue;
        }
        in += 4;
    }
    dst[out] = 0;
    return 1;
}
