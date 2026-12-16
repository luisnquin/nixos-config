#pragma once
#include "util.h"

typedef enum { JSON_ATOM, JSON_STRING, JSON_ARRAY, JSON_OBJECT } JsonType;

typedef struct Json {
  JsonType type;
  char *key;
  char *text;
  struct Json *child, *next;
} Json;

Json *json_parse(const char *s, size_t n);
const Json *json_get(const Json *object, const char *key);
const char *json_string(const Json *object, const char *key);
void json_quote(Buf *out, const char *s);
