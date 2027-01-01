#ifndef OPT_CODEC_H
#define OPT_CODEC_H
#ifdef __cplusplus
extern "C" {
#endif
/* Synchronous. Arguments must be NUL-terminated UTF-8 strings.
   command = encode, decode, info or verify. Pass NULL dst for info/verify.
   Result is owned UTF-8 JSON {"ok":true,"value":...} or {"ok":false,"error":...}.
   Do not modify the string. Call opt_free exactly once. */
char *opt_run(const char *command, const char *src, const char *dst);
void opt_free(char *result);
#ifdef __cplusplus
}
#endif
#endif
