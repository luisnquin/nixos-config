#pragma once
#include "util.h"

enum { RAN_PGREP = 1, RAN_SEQ = 2 };

typedef struct {
  char *text;
  unsigned ran;
  bool dynamic, quoted;
} Word;

typedef struct {
  Word *v;
  size_t n, cap;
} Words;

typedef struct {
  char *tag;
  bool raw, tabs, script, remote;
} Heredoc;

typedef struct {
  char *cwd;
  int polls;
  bool remote;
} Scope;

typedef struct {
  const Word *w;
  size_t n;
  bool has_stdin, after_pgrep;
  const char *herestring;
  Heredoc *docs;
  size_t ndocs;
} Command;

unsigned shell_parse(const char *s, size_t n, Scope *scope);
unsigned shell_command(const Command *command, Scope *scope);
