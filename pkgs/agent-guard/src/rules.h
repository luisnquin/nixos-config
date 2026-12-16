#pragma once
#include "shell.h"

typedef struct {
  bool claude, background;
} Policy;

const char *check_command(const char *command, char *cwd, Policy policy);
const char *check_search(const char *path, char *cwd);
