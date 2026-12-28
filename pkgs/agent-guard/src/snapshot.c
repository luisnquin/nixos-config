#include "snapshot.h"
#include "json.h"

#include <fcntl.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

extern char **environ;

static void add(Buf *b, const char *s) { buf_add(b, s, strlen(s)); }

static int stash_create(const char *dir, Buf *hash) {
  char *const argv[] = {"git", "-C", (char *)dir, "stash", "create", "agent-guard", NULL};
  posix_spawn_file_actions_t files;
  int out[2], status = -1;
  pid_t pid;
  buf_str(hash);
  if (pipe(out)) return -1;
  posix_spawn_file_actions_init(&files);
  posix_spawn_file_actions_adddup2(&files, out[1], STDOUT_FILENO);
  posix_spawn_file_actions_addclose(&files, out[0]);
  posix_spawn_file_actions_addclose(&files, out[1]);
  posix_spawn_file_actions_addopen(&files, STDERR_FILENO, "/dev/null", O_WRONLY, 0);
  int failed = posix_spawnp(&pid, "git", &files, NULL, argv, environ);
  posix_spawn_file_actions_destroy(&files);
  close(out[1]);
  bool read_ok = !failed && buf_read(hash, out[0]);
  close(out[0]);
  if (failed || waitpid(pid, &status, 0) != pid || !read_ok || !WIFEXITED(status)) return -1;
  while (hash->n && hash->p[hash->n - 1] == '\n') hash->p[--hash->n] = 0;
  return WEXITSTATUS(status);
}

static void record(const char *dir, const char *hash, const char *command) {
  const char *state = getenv("XDG_STATE_HOME"), *home = getenv("HOME");
  Buf path = {0}, line = {0};
  char when[32];
  time_t now = time(NULL);
  if (state && *state) add(&path, state);
  else if (home && *home) add(&path, home), add(&path, "/.local/state");
  else return;
  add(&path, "/agent-guard");
  mkdir(path.p, 0700);
  add(&path, "/snapshots.jsonl");
  strftime(when, sizeof when, "%Y-%m-%dT%H:%M:%SZ", gmtime(&now));
  add(&line, "{\"at\":\""), add(&line, when);
  add(&line, "\",\"snapshot\":\""), add(&line, hash);
  add(&line, "\",\"dir\":"), json_quote(&line, dir);
  add(&line, ",\"command\":"), json_quote(&line, command);
  add(&line, "}\n");
  int fd = open(path.p, O_WRONLY | O_APPEND | O_CREAT | O_CLOEXEC, 0600);
  if (fd < 0 || write(fd, line.p, line.n) != (ssize_t)line.n) perror("agent-guard: snapshots.jsonl");
  if (fd >= 0) close(fd);
}

static void snapshot(Buf *warning, const char *dir, const char *command) {
  Buf hash = {0};
  int status = stash_create(dir, &hash);
  if (status == 0 && !hash.n) return;
  if (warning->n) add(warning, "\n");
  if (status) {
    add(warning, "This command can discard uncommitted changes in "), add(warning, dir);
    add(warning, ", and git could not snapshot them first. Check git diff for edits that are now missing.");
    return;
  }
  record(dir, hash.p, command);
  add(warning, "This command can discard uncommitted changes in "), add(warning, dir);
  add(warning, ", so they were saved first as "), add(warning, hash.p);
  add(warning, ". If it removed edits you did not mean to lose, list them with git stash show "), add(warning, hash.p);
  add(warning, " and restore a file with git checkout "), add(warning, hash.p);
  add(warning, " -- <file>. Untracked files are not in the snapshot.");
}

void snapshot_all(Buf *warning, Paths dirs, const char *command) {
  for (size_t i = 0; i < dirs.n; i++) snapshot(warning, dirs.v[i], command);
}
