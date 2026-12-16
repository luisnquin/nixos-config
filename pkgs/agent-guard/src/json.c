#include "json.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { MAX_DEPTH = 256 };

typedef struct {
  const char *p, *end;
  int depth;
} In;

static void space(In *in) {
  while (in->p < in->end && strchr(" \t\r\n", *in->p) && *in->p) in->p++;
}

static bool take(In *in, char c) {
  space(in);
  if (in->p == in->end || *in->p != c) return false;
  in->p++;
  return true;
}

static int digit(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  c |= 32;
  return c >= 'a' && c <= 'f' ? c - 'a' + 10 : -1;
}

static bool hex4(In *in, unsigned *out) {
  if (in->end - in->p < 4) return false;
  *out = 0;
  for (int i = 0; i < 4; i++) {
    int d = digit(*in->p++);
    if (d < 0) return false;
    *out = *out << 4 | (unsigned)d;
  }
  return true;
}

static void utf8(Buf *b, unsigned c) {
  if (c == 0) return;
  if (c < 0x80) {
    buf_put(b, (char)c);
    return;
  }
  int tail = c < 0x800 ? 1 : c < 0x10000 ? 2 : 3;
  static const unsigned char lead[] = {0, 0xC0, 0xE0, 0xF0};
  buf_put(b, (char)(lead[tail] | c >> (6 * tail)));
  while (tail--) buf_put(b, (char)(0x80 | (c >> (6 * tail) & 0x3F)));
}

static bool unicode(In *in, Buf *b) {
  unsigned c, low;
  if (!hex4(in, &c)) return false;
  bool high = c >= 0xD800 && c < 0xDC00;
  if (high && in->end - in->p >= 6 && in->p[0] == '\\' && in->p[1] == 'u') {
    In ahead = *in;
    ahead.p += 2;
    if (!hex4(&ahead, &low)) return false;
    if (low >= 0xDC00 && low < 0xE000) {
      *in = ahead;
      c = 0x10000 + ((c - 0xD800) << 10) + (low - 0xDC00);
    }
  }
  utf8(b, c);
  return true;
}

static bool escape(In *in, Buf *b) {
  if (in->p == in->end) return false;
  char c = *in->p++;
  if (c == 'u') return unicode(in, b);
  static const char from[] = "\"\\/bfnrt", to[] = "\"\\/\b\f\n\r\t";
  const char *at = c ? strchr(from, c) : NULL;
  if (!at) return false;
  buf_put(b, to[at - from]);
  return true;
}

static char *string(In *in) {
  if (!take(in, '"')) return NULL;
  Buf b = {0};
  while (in->p < in->end) {
    char c = *in->p++;
    if (c == '"') return buf_str(&b);
    if (c == '\\') {
      if (!escape(in, &b)) return NULL;
    } else if (c) {
      buf_put(&b, c);
    }
  }
  return NULL;
}

static Json *value(In *in);

static bool members(In *in, Json *parent, char close) {
  if (take(in, close)) return true;
  Json **tail = &parent->child;
  do {
    char *key = NULL;
    if (close == '}' && (!(key = string(in)) || !take(in, ':'))) return false;
    if (!(*tail = value(in))) return false;
    (*tail)->key = key;
    tail = &(*tail)->next;
  } while (take(in, ','));
  return take(in, close);
}

static bool atom(In *in, Json *v) {
  Buf b = {0};
  while (in->p < in->end && *in->p && !strchr(" \t\r\n,]}:\"[{", *in->p)) buf_put(&b, *in->p++);
  v->text = buf_str(&b);
  return b.n > 0;
}

static bool fill(In *in, Json *v) {
  if (take(in, '{')) {
    v->type = JSON_OBJECT;
    return members(in, v, '}');
  }
  if (take(in, '[')) {
    v->type = JSON_ARRAY;
    return members(in, v, ']');
  }
  space(in);
  if (in->p < in->end && *in->p == '"') {
    v->type = JSON_STRING;
    return (v->text = string(in)) != NULL;
  }
  return atom(in, v);
}

static Json *value(In *in) {
  if (in->depth == MAX_DEPTH) return NULL;
  Json *v = calloc(1, sizeof *v);
  if (!v) return NULL;
  in->depth++;
  bool ok = fill(in, v);
  in->depth--;
  return ok ? v : NULL;
}

Json *json_parse(const char *s, size_t n) {
  In in = {s, s + n, 0};
  Json *v = value(&in);
  space(&in);
  return in.p == in.end ? v : NULL;
}

const Json *json_get(const Json *object, const char *key) {
  if (!object || object->type != JSON_OBJECT) return NULL;
  for (const Json *c = object->child; c; c = c->next)
    if (eq(c->key, key)) return c;
  return NULL;
}

const char *json_string(const Json *object, const char *key) {
  const Json *v = json_get(object, key);
  return v && v->type == JSON_STRING ? v->text : NULL;
}

void json_quote(Buf *out, const char *s) {
  buf_put(out, '"');
  for (; *s; s++) {
    unsigned char c = (unsigned char)*s;
    char code[8];
    if (c < 0x20) {
      buf_add(out, code, (size_t)snprintf(code, sizeof code, "\\u%04x", c));
      continue;
    }
    if (c == '"' || c == '\\') buf_put(out, '\\');
    buf_put(out, *s);
  }
  buf_put(out, '"');
}
