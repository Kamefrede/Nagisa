/*
 * Split messages: a message too long for the window's 3 lines shows over several boxes.
 *
 * The builder cuts such a message's text and shows each later part as a message of its own,
 * right after it (builder/src/split.rs). A later box's message marker is one byte longer than a
 * plain one, which tells it apart:
 *
 *   F1 00 04 <id> 'box 1' ... 10 11 12 #0 14
 *   F1 00 05 <id> A4 'box 2' ... 10 11 12 #0 14
 *
 * The voice of a message plays from its first box. Opcode 14 fades it and clears the voice name
 * when a box ends, so its hook keeps both when a continuation follows. A save on a continuation
 * then holds the voice name, and loading it plays the voice. Opcode 11 also plays a stored voice
 * name when the channel is idle and the box is unread or auto mode is on, so a continuation
 * reached live would start a finished voice again. Its voice check reports a busy channel for a
 * continuation that follows its box live.
 */

#include "dango.h"

/* The ADV system: the next instruction's code offset, the code reader, the message state. */
#define SYS_PC 8
#define SYS_READER 20
#define SYS_MESSAGE_STATE 0x3750
/* The message state's voice name, which the voice opcode 38 sets and opcode 14 clears. */
#define MESSAGE_VOICE 0x8c
#define VOICE_BYTES 32

/* A continuation's marker: F1, its 5-byte length, then the ID and this byte. */
#define MESSAGE_MARKER 0xf1
#define CONTINUATION_LENGTH 5
#define CONTINUATION_BYTE 0xa4

extern int code_byte(void *reader, int offset);
extern int voice_idle(void *channel);
extern int end_message_original(u8 *sys, int arg);

/* Whether the code at the VM's next instruction is a continuation's marker. */
static int continuation_follows(u8 *sys)
{
    void *reader = sys + SYS_READER;
    int pc = *(int *)(sys + SYS_PC);
    return code_byte(reader, pc) == MESSAGE_MARKER && code_byte(reader, pc + 1) == 0
        && code_byte(reader, pc + 2) == CONTINUATION_LENGTH
        && code_byte(reader, pc + 3 + CONTINUATION_LENGTH - 1) == CONTINUATION_BYTE;
}

/*
 * Takes the place of opcode 14's method (0x8102df42), which ends a box. With the voice name
 * blanked, it neither fades the voice nor clears the name, so both carry into the continuation.
 */
int hook_end_message(u8 *sys, int arg)
{
    struct split *s = &state()->split;
    s->carrying = continuation_follows(sys);
    u8 *voice = *(u8 **)(sys + SYS_MESSAGE_STATE) + MESSAGE_VOICE;
    if (!s->carrying || !voice[0])
        return end_message_original(sys, arg);
    u8 kept[VOICE_BYTES];
    for (int i = 0; i < VOICE_BYTES; i++)
        kept[i] = voice[i];
    voice[0] = 0;
    int result = end_message_original(sys, arg);
    for (int i = 0; i < VOICE_BYTES; i++)
        voice[i] = kept[i];
    return result;
}

/*
 * Replaces opcode 11's voice check (0x8102cf84), which plays the message's voice when the channel
 * is idle. A continuation reached by a click reports a busy channel, so a voice that already
 * finished does not start again.
 */
int hook_voice_idle(void *channel)
{
    struct split *s = &state()->split;
    if (s->carrying) {
        s->carrying = 0;
        return 0;
    }
    return voice_idle(channel);
}
