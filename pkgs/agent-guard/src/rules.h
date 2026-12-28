#pragma once
#include "shell.h"

typedef struct {
  bool claude, background;
} Policy;

typedef struct {
  char **v;
  size_t n, cap;
} Paths;

const char *check_command(const char *command, char *cwd, Policy policy);
Paths check_discards(void);
const char *check_search(const char *path, char *cwd);
