/* The payload's own texts, which the builder appends to the eboot's text segment. */

#include "payload.h"

/* The builder writes the texts' offset from this word into it. */
extern const int texts_offset __attribute__((visibility("hidden")));

const struct texts *texts(void)
{
    return (const struct texts *)((const u8 *)&texts_offset + texts_offset);
}

const char *text_of(unsigned offset)
{
    return (const char *)texts() + offset;
}
