#include "util.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

void *grow(void *p, size_t *cap, size_t need, size_t size) {
  if (need <= *cap) return p;
  size_t next = *cap ? *cap * 2 : 16;
  while (next < need) next *= 2;
  p = realloc(p, next * size);
  if (!p) {
    fputs("agent-guard: out of memory\n", stderr);
    exit(1);
  }
  *cap = next;
  return p;
}

void buf_add(Buf *b, const char *s, size_t n) {
  b->p = grow(b->p, &b->cap, b->n + n + 1, 1);
  if (n) memcpy(b->p + b->n, s, n);
  b->n += n;
  b->p[b->n] = 0;
}

void buf_put(Buf *b, char c) { buf_add(b, &c, 1); }

char *buf_str(Buf *b) {
  buf_add(b, "", 0);
  return b->p;
}

bool buf_read(Buf *b, int fd) {
  char chunk[65536];
  for (;;) {
    ssize_t got = read(fd, chunk, sizeof chunk);
    if (got == 0) return true;
    if (got > 0) buf_add(b, chunk, (size_t)got);
    else if (errno != EINTR) return false;
  }
}

bool eq(const char *a, const char *b) { return strcmp(a, b) == 0; }

bool one_of(const char *s, const char *const *list) {
  for (; *list; list++)
    if (eq(s, *list)) return true;
  return false;
}
