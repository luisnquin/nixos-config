#pragma once
#include <stdbool.h>
#include <stddef.h>

typedef struct {
  char *p;
  size_t n, cap;
} Buf;

void *grow(void *p, size_t *cap, size_t need, size_t size);
void buf_put(Buf *b, char c);
void buf_add(Buf *b, const char *s, size_t n);
char *buf_str(Buf *b);
bool buf_read(Buf *b, int fd);
bool eq(const char *a, const char *b);
bool one_of(const char *s, const char *const *list);
