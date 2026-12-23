#define _GNU_SOURCE
#include <ctype.h>
#include <errno.h>
#include <glob.h>
#include <limits.h>
#include <locale.h>
#include <signal.h>
#include <sqlite3.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

enum { MAX_RESUMES = 5, MAX_TITLE = 80, MAX_STATE = 300, TAIL = 65536 };

/* Nothing is freed: the process lives for one selection. */
typedef struct {
  char **v;
  size_t n;
} List;

static char *home;

static void die(const char *what) {
  fprintf(stderr, "agent-picker: %s: %s\n", what, strerror(errno));
  exit(2);
}

static void *grow(void *p, size_t size) {
  p = realloc(p, size);
  if (!p) die("realloc");
  return p;
}

__attribute__((format(printf, 1, 2))) static char *fmt(const char *f, ...) {
  char *s;
  va_list ap;
  va_start(ap, f);
  if (vasprintf(&s, f, ap) < 0) die("vasprintf");
  va_end(ap);
  return s;
}

static bool eq(const char *a, const char *b) { return strcmp(a, b) == 0; }

static void insert(List *l, size_t at, char *s) {
  l->v = grow(l->v, (l->n + 1) * sizeof *l->v);
  memmove(l->v + at + 1, l->v + at, (l->n - at) * sizeof *l->v);
  l->v[at] = s;
  l->n++;
}

static void push(List *l, char *s) { insert(l, l->n, s); }

static size_t find(const List *l, const char *s) {
  size_t i = 0;
  while (i < l->n && !eq(l->v[i], s)) i++;
  return i;
}

static bool has(const List *l, const char *s) { return find(l, s) < l->n; }

static void push_new(List *l, char *s) {
  if (!has(l, s)) push(l, s);
}

static List split(const char *s, const char *sep) {
  List l = {0};
  char *rest = fmt("%s", s), *part;
  while ((part = strsep(&rest, sep))) push(&l, part);
  return l;
}

static char *join(const List *l, size_t from, const char *sep) {
  char *s = "";
  for (size_t i = from; i < l->n; i++) s = fmt("%s%s%s", s, i > from ? sep : "", l->v[i]);
  return s;
}

static bool is_dir(const char *path) {
  struct stat st;
  return stat(path, &st) == 0 && S_ISDIR(st.st_mode);
}

static bool on_path(const char *cmd) {
  int len = (int)strcspn(cmd, " ");
  const char *path = getenv("PATH");
  List dirs = split(path ? path : "", ":");
  for (size_t i = 0; i < dirs.n; i++) {
    char *bin = fmt("%s/%.*s", dirs.v[i], len, cmd);
    if (access(bin, X_OK) == 0 && !is_dir(bin)) return true;
  }
  return false;
}

static char *slurp(FILE *f) {
  size_t n = 0, got;
  char *buf = grow(NULL, 4097);
  while ((got = fread(buf + n, 1, 4096, f)) > 0) {
    n += got;
    buf = grow(buf, n + 4097);
  }
  buf[n] = '\0';
  return buf;
}

static int run(List argv, const char *input, char **output) {
  int in[2], out[2], status;
  if (pipe(in) || pipe(out)) die("pipe");
  pid_t pid = fork();
  if (pid < 0) die("fork");
  if (pid == 0) {
    signal(SIGPIPE, SIG_DFL);
    dup2(in[0], STDIN_FILENO);
    dup2(out[1], STDOUT_FILENO);
    close(in[0]), close(in[1]), close(out[0]), close(out[1]);
    push(&argv, NULL);
    execvp(argv.v[0], argv.v);
    fprintf(stderr, "agent-picker: %s: %s\n", argv.v[0], strerror(errno));
    _exit(127);
  }
  close(in[0]), close(out[1]);
  FILE *to = fdopen(in[1], "w"), *from = fdopen(out[0], "r");
  if (!to || !from) die("fdopen");
  fputs(input, to);
  fclose(to);
  *output = slurp(from);
  fclose(from);
  while (waitpid(pid, &status, 0) < 0)
    if (errno != EINTR) die("waitpid");
  for (size_t n = strlen(*output); n && (*output)[n - 1] == '\n';) (*output)[--n] = '\0';
  return WIFEXITED(status) ? WEXITSTATUS(status) : 128;
}

static char *tilde(const char *path) {
  size_t n = strlen(home);
  if (n && strncmp(path, home, n) == 0 && (path[n] == '/' || !path[n])) return fmt("~%s", path + n);
  return fmt("%s", path);
}

static char *shorten(const char *path) {
  char *s = tilde(path), *p = s + strlen(s);
  for (int slashes = 0; p > s; p--)
    if (p[-1] == '/' && ++slashes == 2) break;
  return p == s + 1 && !*p ? s : p;
}

static const char *base(const char *path) {
  const char *slash = strrchr(path, '/');
  return slash && slash[1] ? slash + 1 : path;
}

static char *quote(const char *s) {
  bool plain = true;
  for (const char *p = s; *p; p++)
    if (!isalnum((unsigned char)*p) && !strchr("_./@%+,:-", *p) && !(*p & 0x80)) plain = false;
  if (plain) return fmt("%s", s);
  List parts = split(s, "'");
  return fmt("'%s'", join(&parts, 0, "'\\''"));
}

static char *env_dir(const char *var, const char *fallback) {
  const char *v = getenv(var);
  return v && *v ? fmt("%s", v) : fmt("%s/%s", home, fallback);
}

static char *state_path(void) {
  return fmt("%s/agent-picker/recent", env_dir("XDG_STATE_HOME", ".local/state"));
}

static bool state_lines(List *lines) {
  FILE *f = fopen(state_path(), "r");
  if (!f) return errno == ENOENT;
  List raw = split(slurp(f), "\n");
  bool ok = !ferror(f);
  fclose(f);
  for (size_t i = 0; i < raw.n; i++)
    if (*raw.v[i]) push(lines, raw.v[i]);
  return ok;
}

static void state_write(const List *lines) {
  char *path = state_path(), *tmp = fmt("%s.%d", path, (int)getpid());
  for (char *p = path + 1; (p = strchr(p, '/')); p++) {
    *p = '\0';
    mkdir(path, 0777);
    *p = '/';
  }
  FILE *f = fopen(tmp, "w");
  if (!f) return;
  for (size_t i = lines->n > MAX_STATE ? lines->n - MAX_STATE : 0; i < lines->n; i++) fprintf(f, "%s\n", lines->v[i]);
  bool ok = !ferror(f);
  if (fclose(f) || !ok || rename(tmp, path)) unlink(tmp);
}

typedef struct {
  int uses, color;
  List dirs;
} Combo;

typedef struct {
  Combo *v;
  size_t n;
} Combos;

static bool parse_combo(const char *line, const char *here, Combo *c) {
  List f = split(line, "\t");
  *c = (Combo){0};
  if (f.n < 2 || !eq(f.v[0], here)) return false;
  sscanf(f.v[1], "%d:%d", &c->uses, &c->color);
  for (size_t i = 2; i < f.n; i++) push(&c->dirs, f.v[i]);
  return true;
}

static char *format_combo(const char *here, const Combo *c) {
  return fmt("%s\t%d%s%s%s", here, c->uses, c->color ? fmt(":%d", c->color) : "", c->dirs.n ? "\t" : "",
             join(&c->dirs, 0, "\t"));
}

typedef enum { BUMP, TINT, DEL } Op;

static void record(const char *here, Op op, const List *dirs) {
  List lines = {0}, kept = {0};
  Combo c = {.dirs = *dirs}, saved;
  size_t at = SIZE_MAX;
  if (!state_lines(&lines)) return;
  for (size_t i = 0; i < lines.n; i++) {
    if (!is_dir(split(lines.v[i], "\t").v[0])) continue;
    if (parse_combo(lines.v[i], here, &saved) && eq(join(&saved.dirs, 0, "\t"), join(dirs, 0, "\t"))) {
      c = saved;
      at = kept.n;
    } else {
      push(&kept, lines.v[i]);
    }
  }
  if (op == BUMP) c.uses++;
  if (op == TINT) c.color = (c.color + 1) % 7;
  if (op == BUMP || at == SIZE_MAX) at = kept.n;
  if (op != DEL) insert(&kept, at, format_combo(here, &c));
  state_write(&kept);
}

static Combos combos(const char *here) {
  List lines = {0};
  Combos out = {0};
  state_lines(&lines);
  out.v = grow(NULL, (lines.n + 1) * sizeof *out.v);
  for (size_t i = lines.n; i-- > 0;) {
    Combo c;
    bool usable = parse_combo(lines.v[i], here, &c);
    for (size_t j = 0; usable && j < c.dirs.n; j++) usable = is_dir(c.dirs.v[j]);
    if (usable) out.v[out.n++] = c;
  }
  return out;
}

static char *clean_title(const char *s) {
  char *out = grow(NULL, strlen(s) + 1), *o = out;
  bool gap = false;
  for (int chars = 0; *s && chars < MAX_TITLE;) {
    bool c1 = (unsigned char)s[0] == 0xC2 && (unsigned char)s[1] >= 0x80 && (unsigned char)s[1] < 0xA0;
    if (c1 || iscntrl((unsigned char)*s)) {
      if (!gap) *o++ = ' ', chars++;
      gap = true;
      s += c1 ? 2 : 1;
      continue;
    }
    gap = false;
    do *o++ = *s++;
    while ((*s & 0xC0) == 0x80);
    chars++;
  }
  *o = '\0';
  return out;
}

static char *resume_row(const char *title, const char *id) { return fmt("↻ %s\t%s", clean_title(title), id); }

static const char *text(sqlite3_stmt *st, int col) {
  const char *s = (const char *)sqlite3_column_text(st, col);
  return s ? s : "";
}

static char *claude_title(sqlite3_stmt *st, const char *path) {
  FILE *f = fopen(path, "r");
  if (!f) return "";
  if (fseeko(f, -TAIL, SEEK_END)) rewind(f);
  List lines = split(slurp(f), "\n");
  fclose(f);
  char *titles[3] = {"", "", ""};
  for (size_t i = 0; i < lines.n; i++) {
    sqlite3_reset(st);
    sqlite3_bind_text(st, 1, lines.v[i], -1, SQLITE_STATIC);
    if (sqlite3_step(st) != SQLITE_ROW) continue;
    if (eq(text(st, 3), "sdk-cli")) return "";
    for (int k = 0; k < 3; k++)
      if (*text(st, k)) titles[k] = fmt("%s", text(st, k));
  }
  for (int k = 0; k < 3; k++)
    if (*titles[k]) return titles[k];
  return "";
}

typedef struct {
  char *path;
  time_t mtime;
} Session;

static int newest_first(const void *a, const void *b) {
  time_t x = ((const Session *)a)->mtime, y = ((const Session *)b)->mtime;
  return (x < y) - (x > y);
}

/* Claude names a project directory after its cwd, one '-' per UTF-16 unit outside [a-zA-Z0-9]. */
static char *claude_slug(const char *cwd) {
  char *out = grow(NULL, strlen(cwd) + 1), *o = out;
  for (const unsigned char *p = (const unsigned char *)cwd; *p; p++) {
    if ((*p & 0xC0) == 0x80) continue;
    *o++ = *p < 0x80 && isalnum(*p) ? (char)*p : '-';
    if (*p >= 0xF0) *o++ = '-';
  }
  *o = '\0';
  return out;
}

static List claude_resumes(const char *here) {
  List rows = {0};
  sqlite3 *db;
  sqlite3_stmt *st;
  glob_t g;
  char *pattern = fmt("%s/projects/%s/*.jsonl", env_dir("CLAUDE_CONFIG_DIR", ".claude"), claude_slug(here));
  if (glob(pattern, 0, NULL, &g)) return rows;
  Session *files = grow(NULL, g.gl_pathc * sizeof *files);
  for (size_t i = 0; i < g.gl_pathc; i++) {
    struct stat info;
    files[i] = (Session){g.gl_pathv[i], stat(g.gl_pathv[i], &info) ? 0 : info.st_mtime};
  }
  qsort(files, g.gl_pathc, sizeof *files, newest_first);
  if (sqlite3_open(":memory:", &db) ||
      sqlite3_prepare_v2(db,
                         "SELECT json_extract(?1, '$.customTitle'), json_extract(?1, '$.aiTitle'),"
                         " json_extract(?1, '$.lastPrompt'), json_extract(?1, '$.entrypoint') WHERE json_valid(?1)",
                         -1, &st, NULL))
    return rows;
  for (size_t i = 0; i < g.gl_pathc && rows.n < MAX_RESUMES; i++) {
    const char *title = claude_title(st, files[i].path), *name = base(files[i].path);
    if (*title) push(&rows, resume_row(title, fmt("%.*s", (int)(strlen(name) - strlen(".jsonl")), name)));
  }
  return rows;
}

static List codex_resumes(const char *here) {
  List rows = {0};
  sqlite3 *db;
  sqlite3_stmt *st;
  glob_t g;
  if (glob(fmt("%s/state_*.sqlite", env_dir("CODEX_HOME", ".codex")), 0, NULL, &g)) return rows;
  char *path = NULL;
  for (size_t i = 0, best = 0; i < g.gl_pathc; i++) {
    size_t version = strtoul(base(g.gl_pathv[i]) + strlen("state_"), NULL, 10);
    if (!path || version > best) path = g.gl_pathv[i], best = version;
  }
  if (sqlite3_open_v2(path, &db, SQLITE_OPEN_READONLY, NULL)) return rows;
  sqlite3_busy_timeout(db, 200);
  if (sqlite3_prepare_v2(db,
                         "SELECT COALESCE(NULLIF(name, ''), preview), id FROM threads"
                         " WHERE cwd = ?1 AND archived = 0 AND source = 'cli' AND preview <> ''"
                         " AND attached_thread_parent_id IS NULL ORDER BY recency_at_ms DESC LIMIT ?2",
                         -1, &st, NULL))
    return rows;
  sqlite3_bind_text(st, 1, here, -1, SQLITE_STATIC);
  sqlite3_bind_int(st, 2, MAX_RESUMES);
  while (sqlite3_step(st) == SQLITE_ROW) push(&rows, resume_row(text(st, 0), text(st, 1)));
  return rows;
}

typedef struct {
  const char *label, *cmd, *dir_flag, *resume;
  List (*resumes)(const char *here);
} Agent;

static const Agent agents[] = {
    {"claude", "claude", "--add-dir", "claude --resume", claude_resumes},
    {"claude (restricted)", "kennel claude", NULL, NULL, NULL},
    {"pi", "pi", NULL, NULL, NULL},
    {"codex", "codex", "--add-dir", "codex resume", codex_resumes},
    {"codex (restricted)", "kennel codex", NULL, NULL, NULL},
    {"freebuff", "freebuff", NULL, NULL, NULL},
    {"opencode", "opencode", NULL, NULL, NULL},
};

typedef struct {
  char *dir;
  int uses;
} Ranked;

static int most_used_first(const void *a, const void *b) {
  const Ranked *x = a, *y = b;
  return x->uses != y->uses ? (x->uses < y->uses) - (x->uses > y->uses) : strcoll(y->dir, x->dir);
}

static List ranked_dirs(const char *here) {
  Combos saved = combos(here);
  List dirs = {0};
  Ranked *r = NULL;
  for (size_t i = 0; i < saved.n; i++) {
    const Combo *c = &saved.v[i];
    for (size_t j = 0; j < c->dirs.n; j++) {
      size_t k = find(&dirs, c->dirs.v[j]);
      if (k == dirs.n) {
        push(&dirs, c->dirs.v[j]);
        r = grow(r, dirs.n * sizeof *r);
        r[k] = (Ranked){c->dirs.v[j], 0};
      }
      r[k].uses += c->uses;
    }
  }
  if (dirs.n) qsort(r, dirs.n, sizeof *r, most_used_first);
  for (size_t i = 0; i < dirs.n; i++) dirs.v[i] = r[i].dir;
  return dirs;
}

static char *combo_row(const char *here, const Combo *c) {
  List names = {0};
  for (size_t i = 0; i < c->dirs.n; i++) push(&names, (char *)base(c->dirs.v[i]));
  char *label = names.n ? fmt("+ %s", join(&names, 0, " + ")) : fmt("◎ %s", shorten(here));
  if (c->color) label = fmt("\033[3%dm%s\033[0m", c->color, label);
  return fmt("%s\t%s", label, join(&c->dirs, 0, "\t"));
}

static List recent_rows(const char *here) {
  Combos saved = combos(here);
  Combo alone = {0};
  List rows = {0};
  for (size_t i = 0; i < saved.n; i++) {
    if (saved.v[i].dirs.n)
      push(&rows, combo_row(here, &saved.v[i]));
    else
      alone = saved.v[i];
  }
  insert(&rows, 0, combo_row(here, &alone));
  return rows;
}

static List new_rows(const char *here, const List *sel, const List *ranked, char **checked) {
  List dirs = {0}, rows = {0}, marks = {0};
  for (size_t i = 0; i < sel->n; i++) push_new(&dirs, sel->v[i]);
  for (size_t i = 0; i < dirs.n; i++) push(&marks, fmt("%zu", i + 1));
  for (size_t i = 0; i < ranked->n; i++) push_new(&dirs, ranked->v[i]);
  if (on_path("zoxide")) {
    char *out;
    run(split("zoxide query -l", " "), "", &out);
    List known = split(out, "\n");
    for (size_t i = 0; i < known.n; i++)
      if (*known.v[i] && !eq(known.v[i], here) && access(fmt("%s/.git", known.v[i]), F_OK) == 0)
        push_new(&dirs, known.v[i]);
  }
  for (size_t i = 0; i < dirs.n; i++) push(&rows, fmt("%s\t%s", shorten(dirs.v[i]), dirs.v[i]));
  *checked = join(&marks, 0, ",");
  return rows;
}

static int by_name(const void *a, const void *b) { return strcoll(*(char *const *)a, *(char *const *)b); }

static char *launch(const Agent *agent, const char *here, const List *picked) {
  List dirs = {0};
  for (size_t i = 0; i < picked->n; i++)
    if (!eq(picked->v[i], here)) push_new(&dirs, picked->v[i]);
  if (dirs.n) qsort(dirs.v, dirs.n, sizeof *dirs.v, by_name);
  record(here, BUMP, &dirs);
  char *cmd = fmt("%s", agent->cmd);
  for (size_t i = 0; i < dirs.n; i++) {
    char *dir = tilde(dirs.v[i]);
    if (eq(dir, "~"))
      cmd = fmt("%s %s ~", cmd, agent->dir_flag);
    else if (strncmp(dir, "~/", 2) == 0)
      cmd = fmt("%s %s ~/%s", cmd, agent->dir_flag, quote(dir + 2));
    else
      cmd = fmt("%s %s %s", cmd, agent->dir_flag, quote(dir));
  }
  return cmd;
}

typedef struct {
  char *query, *key, *row;
  List dirs;
} Choice;

static bool ask(List args, const List *rows, Choice *c) {
  char *out;
  if (run(args, fmt("%s\n", join(rows, 0, "\n")), &out) > 1) return false;
  List lines = split(out, "\n");
  *c = (Choice){.query = lines.v[0], .key = lines.n > 1 ? lines.v[1] : "", .row = lines.n > 2 ? lines.v[2] : NULL};
  for (size_t i = 2; i < lines.n; i++) {
    List f = split(lines.v[i], "\t");
    for (size_t j = 1; j < f.n; j++)
      if (*f.v[j]) push(&c->dirs, f.v[j]);
  }
  return true;
}

static char *typed_dir(const char *query) {
  const char *path = *query == '~' ? fmt("%s%s", home, query + 1) : query;
  return *path == '/' && is_dir(path) && !strchr(path, '\t') ? realpath(path, NULL) : NULL;
}

static char *pick_workspace(const Agent *agent, const char *here) {
  char *checked;
  List ranked = ranked_dirs(here), sel = {0};
  bool recent = true;
  size_t pos = 1;

  for (;;) {
    List rows, args = split("winnow --print-query --delimiter=\t --with-nth=1 --height=20", " ");
    push(&args, fmt("--prompt=%s (%s) > ", agent->cmd, shorten(here)));
    if (recent) {
      rows = recent_rows(here);
      push(&args, "--ansi");
      push(&args, fmt("--cursor=%zu", pos));
      push(&args, "--expect=left,right,ctrl-d,ctrl-r");
      push(&args, "--header=[recent]  new →    ^r color · ^d delete");
    } else {
      rows = new_rows(here, &sel, &ranked, &checked);
      push(&args, "--multi");
      push(&args, fmt("--checked=%s", checked));
      push(&args, "--expect=left,right");
      push(&args, "--header=← recent  [new]    space pick · enter launch");
    }
    Choice c;
    if (!ask(args, &rows, &c)) return NULL;

    if (eq(c.key, "left") || eq(c.key, "right")) {
      if (!recent) sel = c.dirs;
      recent = !recent;
      pos = 1;
      continue;
    }
    if (eq(c.key, "ctrl-d") || eq(c.key, "ctrl-r")) {
      if (!c.row) continue;
      pos = find(&rows, c.row) + 1;
      record(here, eq(c.key, "ctrl-d") ? DEL : TINT, &c.dirs);
      continue;
    }

    char *typed = typed_dir(c.query);
    if (typed) {
      if (!recent) sel = c.dirs;
      push(&sel, typed);
      recent = false;
      continue;
    }
    if (c.row) return launch(agent, here, &c.dirs);
  }
}

static char *pick_conversation(const Agent *agent) {
  char *here = getcwd(NULL, 0), *row;
  if (!here) die("getcwd");
  List rows = agent->resumes(here);
  if (!rows.n) return pick_workspace(agent, here);
  insert(&rows, 0, "new");
  List args = split("winnow --delimiter=\t --with-nth=1 --height=10", " ");
  push(&args, fmt("--prompt=%s (%s) > ", agent->cmd, shorten(here)));
  if (run(args, fmt("%s\n", join(&rows, 0, "\n")), &row)) return NULL;
  char *id = strchr(row, '\t');
  return id ? fmt("%s %s", agent->resume, quote(id + 1)) : pick_workspace(agent, here);
}

int main(void) {
  const size_t count = sizeof agents / sizeof *agents;
  List labels = {0};
  char *label, *cmd = NULL;
  const char *h = getenv("HOME");

  setlocale(LC_COLLATE, "");
  signal(SIGPIPE, SIG_IGN);
  home = fmt("%s", h ? h : "");
  for (size_t n = strlen(home); n && home[n - 1] == '/';) home[--n] = '\0';

  for (size_t i = 0; i < count; i++)
    if (on_path(agents[i].label) && on_path(agents[i].cmd)) push(&labels, (char *)agents[i].label);
  List args = split("winnow", " ");
  push(&args, "--prompt=agent > ");
  if (run(args, fmt("%s\n", join(&labels, 0, "\n")), &label)) return 1;

  for (size_t i = 0; i < count; i++)
    if (eq(label, agents[i].label)) cmd = agents[i].dir_flag ? pick_conversation(&agents[i]) : fmt("%s", agents[i].cmd);
  if (!cmd) return 1;
  return puts(cmd) == EOF || fflush(stdout) ? 2 : 0;
}
