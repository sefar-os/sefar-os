#ifndef SEFAR_UCHAR_H
#define SEFAR_UCHAR_H

#include <stddef.h>
#include <stdint.h>

/* UTF code unit types for C clients such as ICU. */
#ifndef __cplusplus
#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 202311L
typedef unsigned char char8_t;
#endif
typedef uint_least16_t char16_t;
typedef uint_least32_t char32_t;
#endif

#endif
