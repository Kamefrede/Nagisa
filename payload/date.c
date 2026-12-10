/*
 * The save slot's time stamp in English. The save and load screens print it with
 * sprintf(dst, "%04d/%2d/%2d\\n  %02d:%02d:%02d", ...) at 0x8101afe4. That call comes here
 * instead, with the same arguments, and writes "Dec 9, 2026\\n  15:43:26". The text sprite
 * reads the two characters \n as a line break.
 */

#include "payload.h"

static const char MONTHS[12][4] = {
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
};

/*
 * Writes value, 0-9999, in decimal with at least digits digits. Returns the new end. Repeated
 * subtraction, because the payload has no division routine.
 */
static char *number(char *out, int value, int digits)
{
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
            *out++ = digit;
    }
    return out;
}

int format_save_date(char *dst, const char *format, int year, int month, int day, int hour,
                     int minute, int second)
{
    (void)format;
    char *out = dst;
    const char *name = month >= 1 && month <= 12 ? MONTHS[month - 1] : "???";
    while (*name)
        *out++ = *name++;
    *out++ = ' ';
    out = number(out, day, 1);
    *out++ = ',';
    *out++ = ' ';
    out = number(out, year, 4);
    *out++ = '\\';
    *out++ = 'n';
    *out++ = ' ';
    *out++ = ' ';
    out = number(out, hour, 2);
    *out++ = ':';
    out = number(out, minute, 2);
    *out++ = ':';
    out = number(out, second, 2);
    *out = 0;
    return (int)(out - dst);
}
