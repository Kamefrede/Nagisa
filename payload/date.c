/*
 * The save slot's time stamp. The save and load screens print it with
 * sprintf(dst, "%04d/%2d/%2d\\n  %02d:%02d:%02d", ...) at 0x8101afe4. That call comes here
 * instead, with the same arguments, and writes the builder's form of the date, as in
 * "Dec 9, 2026\\n  15:43:26". The text sprite reads the two characters \n as a line break.
 */

#include "payload.h"

/* The caller's stack buffer, from sp + 40 to the next one at sp + 168. */
#define STAMP_MAX 128
#define NUMBER_MAX 5

/* The parts of the date in texts.save_date. */
#define DATE_MONTH 1
#define DATE_DAY 2
#define DATE_YEAR 3

/*
 * Appends value, 0-9999, to the stamp in decimal with at least digits digits. Returns the new
 * end. Repeated subtraction, because the payload has no division routine.
 */
static int append_number(char *dst, int at, int value, int digits)
{
    char number[NUMBER_MAX];
    int n = 0;
    static const int POWERS[4] = {1000, 100, 10, 1};
    int started = 0;
    for (int i = 0; i < 4; i++) {
        char digit = '0';
        while (value >= POWERS[i]) {
            value -= POWERS[i];
            digit++;
        }
        started = started || digit != '0' || 4 - i <= digits;
        if (started)
            number[n++] = digit;
    }
    number[n] = 0;
    return append(dst, STAMP_MAX, at, number);
}

int format_save_date(char *dst, const char *format, int year, int month, int day, int hour,
                     int minute, int second)
{
    (void)format;
    const struct texts *t = texts();
    int n = 0;
    for (const char *date = text_of(t->save_date); *date; date++) {
        switch (*date) {
        case DATE_MONTH:
            n = append(dst, STAMP_MAX, n,
                       month >= 1 && month <= MONTHS ? text_of(t->short_months[month - 1]) : "???");
            break;
        case DATE_DAY:
            n = append_number(dst, n, day, 1);
            break;
        case DATE_YEAR:
            n = append_number(dst, n, year, 4);
            break;
        default:
            n = append(dst, STAMP_MAX, n, (const char[]){*date, 0});
        }
    }
    n = append(dst, STAMP_MAX, n, "\\n  ");
    n = append_number(dst, n, hour, 2);
    n = append(dst, STAMP_MAX, n, ":");
    n = append_number(dst, n, minute, 2);
    n = append(dst, STAMP_MAX, n, ":");
    n = append_number(dst, n, second, 2);
    dst[n] = 0;
    return n;
}
