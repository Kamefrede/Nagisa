/* Engine text layout routine at 0x8103a25a: (ctx, sjis text, layout out or NULL). */
extern void *layout_text(void *ctx, const char *text, void *out, void *extra);

void *hook_layout_text(void *ctx, const char *text, void *out, void *extra)
{
    (void)text;
    return layout_text(ctx, "HELLO FROM C", out, extra);
}
