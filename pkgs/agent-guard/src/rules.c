#include "rules.h"

#include <ctype.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

static const char RM[] =
    "rm target comes from $(...)/$var/backticks, which forces a blocking permission prompt. Retry with "
    "the literal path written out (e.g. rm -rf /tmp/foo-test).";
static const char CONVEX[] =
    "Do not call npx convex. Use the package.json scripts (npm run convex:dev, convex:deploy, "
    "convex:codegen); read package.json for the rest.";
static const char KILL[] =
    "Killing by name or pattern also hits the user's own processes (a pkill -f once killed their "
    "`just watch` pane). Kill only PIDs you started (keep $! or a pid file), or run pgrep -af "
    "<pattern>, read the list, then kill <pid>.";
static const char HUB[] =
    "This stops the user's herdr hub or tmux server and every agent pane in it. Ask the user to do it.";
static const char FLAKE[] =
    "A local path: flake ref, or builtins.getFlake on a bare path, ignores .gitignore and copies the "
    "whole directory, .env included, into the store on every call (three copies of one project took "
    "57G). Use the git ref: `.` or an absolute path on the command line, "
    "builtins.getFlake \"git+file://<dir>\" in an expression.";
static const char PROFILE[] =
    "nix profile installs packages the dotfiles do not declare and converts the user profile to a format "
    "that home-manager empties on every switch. Use nix run or nix shell for a one-off, or declare the "
    "package in the dotfiles.";
static const char MERGE[] =
    "git merge is banned. Use git rebase, git cherry-pick or git pull --rebase. Only git merge --abort is allowed.";
static const char POLL[] =
    "Foreground polling loop refused: it shows no progress until it ends, so the user kills it. Run it "
    "with run_in_background: true (you are notified when it exits) or use the Monitor tool. For devices, "
    "use `phone wait --timeout`.";

typedef struct {
  const char *name, *with_value;
  int operands;
} Wrapper;

static const Wrapper wrappers[] = {
    {"sudo", "CDghpRrTtUu", 0}, {"doas", "Cu", 0},   {"env", "uC", 0},       {"command", "", 0},
    {"builtin", "", 0},         {"exec", "a", 0},    {"time", "fo", 0},      {"nice", "n", 0},
    {"ionice", "cnpPu", 0},     {"nohup", "", 0},    {"setsid", "", 0},      {"stdbuf", "ioe", 0},
    {"timeout", "ks", 1},       {"watch", "nq", 0},  {"xargs", "adEILnPs", 0}, {"rtk", "", 0},      {"proxy", "", 0},
    {"flock", "wE", 1},         {"direnv", "", 2},
};

typedef struct {
  const char *name, *with_value;
  bool recursive;
} Searcher;

static const Searcher searchers[] = {
    {"rg", "efgtTABCmMjrEd", true}, {"ag", "ABCGmW", true},      {"ack", "ABCm", true},
    {"grep", "efmABCdD", false},    {"egrep", "efmABCdD", false}, {"fgrep", "efmABCdD", false},
    {"ugrep", "efgtABCmMJdD", false}, {"ug", "efgtABCmMJdD", false},
};

static const char *const shells[] = {"sh", "bash", "zsh", "dash", "ksh", NULL};

static Policy policy;
static const char *verdict;
static char *start;
static Paths discards;

static void deny(const char *reason) {
  if (!verdict) verdict = reason;
}

static const char *base(const char *path) {
  const char *slash = strrchr(path, '/');
  return slash ? slash + 1 : path;
}

static bool is_option(const Word *w) { return w->text[0] == '-' && w->text[1]; }

static bool is_assignment(const char *s) {
  if (!isalpha((unsigned char)*s) && *s != '_') return false;
  while (isalnum((unsigned char)*s) || *s == '_') s++;
  return *s == '=' || (s[0] == '+' && s[1] == '=');
}

static size_t option_width(const char *option, const char *with_value) {
  if (option[1] == '-') return 1;
  size_t at = strcspn(option + 1, with_value);
  return option[1 + at] && !option[2 + at] ? 2 : 1;
}

static size_t skip_options(const Word *w, size_t n, size_t i, const char *with_value) {
  while (i < n && is_option(&w[i])) {
    if (eq(w[i].text, "--")) return i + 1;
    i += option_width(w[i].text, with_value);
  }
  return i < n ? i : n;
}

static const Wrapper *wrapper(const char *name) {
  for (size_t i = 0; i < sizeof wrappers / sizeof *wrappers; i++)
    if (eq(name, wrappers[i].name)) return &wrappers[i];
  return NULL;
}

static size_t skip_assignments(const Word *w, size_t n, size_t i) {
  while (i < n && is_assignment(w[i].text)) i++;
  return i;
}

static size_t unwrap(const Word *w, size_t n, bool *xargs) {
  size_t i = skip_assignments(w, n, 0);
  const Wrapper *by;
  while (i < n && (by = wrapper(base(w[i].text)))) {
    bool lookup = eq(by->name, "command") && i + 1 < n && strspn(w[i + 1].text, "-vV") > 1;
    if (lookup) return n;
    *xargs |= eq(by->name, "xargs");
    i = skip_options(w, n, i + 1, by->with_value) + (size_t)by->operands;
    i = skip_assignments(w, n, i);
  }
  return i < n ? i : n;
}

static char *home(void) {
  const char *value = getenv("HOME");
  if (!value || *value != '/') return NULL;
  Buf b = {0};
  buf_add(&b, value, strlen(value));
  while (b.n > 1 && b.p[b.n - 1] == '/') b.p[--b.n] = 0;
  return b.p;
}

static void normalize(Buf *out, const char *path) {
  buf_str(out);
  while (*path) {
    path += strspn(path, "/");
    size_t n = strcspn(path, "/");
    if (n == 2 && memcmp(path, "..", 2) == 0) {
      while (out->n && out->p[--out->n] != '/') {}
      out->p[out->n] = 0;
    } else if (n && !(n == 1 && *path == '.')) {
      buf_put(out, '/');
      buf_add(out, path, n);
    }
    path += n;
  }
  if (!out->n) buf_put(out, '/');
}

static char *resolve(const char *path, const char *cwd) {
  static const char *const homes[] = {"~", "$HOME", "${HOME}", NULL};
  Buf full = {0}, out = {0};
  for (const char *const *h = homes; *h && !full.n; h++) {
    size_t n = strlen(*h);
    if (strncmp(path, *h, n) || (path[n] && path[n] != '/')) continue;
    char *dir = home();
    if (!dir) return NULL;
    buf_add(&full, dir, strlen(dir));
    path += n;
  }
  if (!full.n && *path != '/') {
    if (!cwd) return NULL;
    buf_add(&full, cwd, strlen(cwd));
    buf_put(&full, '/');
  }
  if (strpbrk(path, "$`")) return NULL;
  buf_add(&full, path, strlen(path));
  normalize(&out, full.p);
  return out.p;
}

static bool home_dotdir(const char *path) {
  char *h = home();
  size_t n = h ? strlen(h) : 0;
  if (!h || strncmp(path, h, n) || path[n] != '/' || path[n + 1] != '.' || strchr(path + n + 1, '/')) return false;
  Buf git = {0};
  struct stat st;
  buf_add(&git, path, strlen(path));
  buf_add(&git, "/.git", 5);
  return stat(git.p, &st) != 0;
}

static void search_root(const char *typed, const char *cwd) {
  char *path = resolve(typed, cwd);
  char *h = home();
  struct stat st;
  if (!path) return;
  bool broad = eq(path, "/") || eq(path, "/home") || (h && eq(path, h)) || home_dotdir(path);
  if (!broad || stat(path, &st) || !S_ISDIR(st.st_mode)) return;
  Buf b = {0};
  static const char before[] = "Unscoped recursive search over ";
  static const char after[] =
      " is refused. Name the exact subdirectory or file you need (e.g. ~/.config/nvim, not ~/.config).";
  const char *shown = eq(typed, ".") ? path : typed;
  buf_add(&b, before, sizeof before - 1);
  buf_add(&b, shown, strlen(shown));
  buf_add(&b, after, sizeof after - 1);
  deny(b.p);
}

static bool long_option_takes_value(const char *s) {
  static const char *const names[] = {
      "--after-context", "--before-context", "--color",       "--colors",       "--context",  "--encoding",
      "--engine",        "--exclude",        "--exclude-dir", "--file",         "--glob",     "--iglob",
      "--ignore-file",   "--include",        "--max-columns", "--max-count",    "--max-depth", "--max-filesize",
      "--pre",           "--regexp",         "--replace",     "--sort",         "--sortr",    "--threads",
      "--type",          "--type-add",       "--type-not",    NULL};
  return one_of(s, names);
}

typedef struct {
  bool recursive, pattern_given;
} SearchFlags;

static void long_search_flag(const char *s, SearchFlags *flags) {
  flags->recursive |= eq(s, "--recursive") || eq(s, "--dereference-recursive");
  flags->pattern_given |= eq(s, "--files") || !strncmp(s, "--regexp", 8) || eq(s, "--file") || !strncmp(s, "--file=", 7);
}

static void short_search_flags(const char *s, const Searcher *tool, SearchFlags *flags) {
  for (s++; *s; s++) {
    flags->pattern_given |= *s == 'e' || *s == 'f';
    if (strchr(tool->with_value, *s)) return;
    flags->recursive |= *s == 'r' || *s == 'R';
  }
}

static size_t search_option(const Word *w, const Searcher *tool, SearchFlags *flags) {
  if (w->text[1] == '-') {
    long_search_flag(w->text, flags);
    return long_option_takes_value(w->text) ? 2 : 1;
  }
  short_search_flags(w->text, tool, flags);
  return option_width(w->text, tool->with_value);
}

static void check_searcher(const Searcher *tool, const Word *w, size_t n, bool has_stdin, const char *cwd) {
  SearchFlags flags = {.recursive = tool->recursive};
  const char **operands = calloc(n + 1, sizeof *operands);
  size_t count = 0;
  bool options = true;
  if (!operands) return;
  for (size_t i = 1; i < n;) {
    if (options && eq(w[i].text, "--")) options = false, i++;
    else if (options && is_option(&w[i])) i += search_option(&w[i], tool, &flags);
    else operands[count++] = w[i++].text;
  }
  size_t first = flags.pattern_given ? 0 : 1;
  if (!flags.recursive) return;
  for (size_t i = first; i < count; i++) search_root(operands[i], cwd);
  if (count <= first && !has_stdin) search_root(".", cwd);
}

static bool is_exec(const char *s) {
  static const char *const names[] = {"-exec", "-execdir", "-ok", "-okdir", NULL};
  return one_of(s, names);
}

static void check_find(const Word *w, size_t n, Scope *scope) {
  size_t exec = 1;
  while (exec < n && !is_exec(w[exec].text)) exec++;
  if (exec == n) return;
  if (!scope->remote) {
    size_t i = 1;
    while (i < n && one_of(w[i].text, (const char *const[]){"-H", "-L", "-P", NULL})) i++;
    size_t roots = i;
    for (; i < n && !strchr("-(!", w[i].text[0]); i++) search_root(w[i].text, scope->cwd);
    if (i == roots) search_root(".", scope->cwd);
  }
  for (size_t i = exec; i < n; i++) {
    if (!is_exec(w[i].text)) continue;
    size_t from = ++i;
    while (i < n && !eq(w[i].text, ";") && !eq(w[i].text, "+")) i++;
    Command c = {.w = w + from, .n = i - from, .has_stdin = true};
    shell_command(&c, scope);
  }
}

static unsigned parse_words(const Word *w, size_t n, Scope *scope) {
  Buf b = {0};
  for (size_t i = 0; i < n; i++) {
    if (i) buf_put(&b, ' ');
    buf_add(&b, w[i].text, strlen(w[i].text));
  }
  return shell_parse(buf_str(&b), b.n, scope);
}

static void run_stdin(const Command *c, Scope scope) {
  for (size_t i = 0; i < c->ndocs; i++) {
    c->docs[i].script = true;
    c->docs[i].remote = scope.remote;
  }
  if (c->herestring) shell_parse(c->herestring, strlen(c->herestring), &scope);
}

static bool reads_stdin(const Word *w, size_t n, size_t *script) {
  bool inline_script = false;
  size_t i = 1;
  for (; i < n && (w[i].text[0] == '-' || w[i].text[0] == '+'); i++) {
    const char *s = w[i].text;
    if (eq(s, "--") || s[1] == '-') continue;
    inline_script |= strchr(s, 'c') != NULL;
    if (strchr(s, 's')) return true;
    if (s[strlen(s) - 1] == 'o') i++;
  }
  *script = inline_script && i < n ? i : 0;
  return i >= n;
}

static void check_shell(const Command *c, const Word *w, size_t n, Scope scope) {
  size_t script = 0;
  if (reads_stdin(w, n, &script)) run_stdin(c, scope);
  else if (script) shell_parse(w[script].text, strlen(w[script].text), &scope);
}

static void check_ssh(const Command *c, const Word *w, size_t n, Scope scope) {
  size_t i = skip_options(w, n, 1, "BbcDEeFIiJLlmOopPQRSWw") + 1;
  size_t ignored;
  scope.remote = true;
  scope.cwd = NULL;
  if (i >= n || (one_of(base(w[i].text), shells) && reads_stdin(w + i, n - i, &ignored))) run_stdin(c, scope);
  else parse_words(w + i, n - i, &scope);
}

static void change_directory(const Word *w, size_t n, Scope *scope) {
  size_t i = skip_options(w, n, 1, "");
  scope->cwd = i < n && eq(w[i].text, "-") ? NULL : resolve(i < n ? w[i].text : "~", scope->cwd);
}

static bool has_word(const Word *w, size_t n, const char *text) {
  for (size_t i = 1; i < n; i++)
    if (eq(w[i].text, text)) return true;
  return false;
}

static bool stops_hub(const char *name, const Word *w, size_t n) {
  if (eq(name, "tmux")) return has_word(w, n, "kill-server");
  if (eq(name, "herdr")) {
    for (size_t i = 1; i + 1 < n; i++)
      if (eq(w[i].text, "server") && eq(w[i + 1].text, "stop")) return true;
    return false;
  }
  if (!eq(name, "systemctl") || !has_word(w, n, "--user")) return false;
  if (!has_word(w, n, "stop") && !has_word(w, n, "restart") && !has_word(w, n, "kill")) return false;
  for (size_t i = 1; i < n; i++)
    if (strstr(w[i].text, "herdr-hub")) return true;
  return false;
}

static bool local_path_ref(const char *s) {
  for (const char *p = s; (p = strstr(p, "path:")); p += 5) {
    bool starts_ref = p == s || strchr(" \t\n\"'=", p[-1]);
    if (starts_ref && p[5] && strchr("./~$", p[5])) return true;
    if (p > s && p[-1] == '"' && strstr(s, "getFlake") && strstr(s, "getFlake") < p) return true;
  }
  return false;
}

static bool gets_bare_path(const char *s) {
  static const char *const paths[] = {"toString", "builtins.toString", "\"/", "\"$PWD", "\"${toString", NULL};
  static const char store[] = "\"/nix/store/";
  while ((s = strstr(s, "getFlake"))) {
    s += strlen("getFlake");
    s += strspn(s, " \t\n(");
    if (!strncmp(s, store, sizeof store - 1)) continue;
    for (const char *const *p = paths; *p; p++)
      if (!strncmp(s, *p, strlen(*p))) return true;
  }
  return false;
}

static bool changes_profile(const Word *w, size_t n) {
  static const char *const ends[] = {"--", "-c", "--command", NULL};
  static const char *const changes[] = {"add", "install", "remove", "rollback", "upgrade", NULL};
  for (size_t i = 1; i < n && !one_of(w[i].text, ends); i++) {
    if (!eq(w[i].text, "profile")) continue;
    size_t sub = skip_options(w, n, i + 1, "");
    return sub < n && one_of(w[sub].text, changes);
  }
  return false;
}

static void check_nix(const Word *w, size_t n, Scope *scope) {
  if (eq(base(w->text), "nix") && changes_profile(w, n)) deny(PROFILE);
  for (size_t i = 1; i < n; i++) {
    if (local_path_ref(w[i].text) || gets_bare_path(w[i].text)) deny(FLAKE);
    if (!eq(w[i].text, "-c") && !eq(w[i].text, "--command")) continue;
    if (!has_word(w, i, "develop") && !has_word(w, i, "shell")) continue;
    Command c = {.w = w + i + 1, .n = n - i - 1};
    shell_command(&c, scope);
    return;
  }
}

static bool kills_by_name(const Command *c, const char *name, const Word *w, size_t n, bool xargs) {
  if (eq(name, "pkill") || eq(name, "killall")) return true;
  if (!eq(name, "kill")) return false;
  for (size_t i = 1; i < n; i++)
    if (w[i].ran & RAN_PGREP) return true;
  return xargs && c->after_pgrep;
}

static bool runs_convex(const char *name, const Word *w, size_t n) {
  size_t i = skip_options(w, n, 1, "p");
  return eq(name, "npx") && i < n && eq(w[i].text, "convex");
}

static bool merges(const char *name, const Word *w, size_t n) {
  size_t i = skip_options(w, n, 1, "Cc");
  return eq(name, "git") && i < n && eq(w[i].text, "merge") && !has_word(w, n, "--abort");
}

static bool has_flag(const Word *w, size_t n, char letter, const char *name) {
  for (size_t i = 1; i < n && !eq(w[i].text, "--"); i++) {
    const char *s = w[i].text;
    if (eq(s, name)) return true;
    if (s[0] != '-' || s[1] == '-') continue;
    for (s++; *s; s++) {
      if (*s == letter) return true;
      if (strchr("sbB", *s)) break;
    }
  }
  return false;
}

static bool may_be_path(const char *s, const char *cwd) {
  struct stat st;
  char *path = resolve(s, cwd);
  return !path || strpbrk(s, "*?[") || stat(path, &st) == 0;
}

static bool checkout_discards(const Word *w, size_t n, const char *cwd) {
  const char *operand = NULL;
  if (has_flag(w, n, 'f', "--force")) return true;
  if (has_flag(w, n, 'b', "--orphan") || has_flag(w, n, 'B', "--detach")) return false;
  for (size_t i = 1; i < n; i++) {
    if (eq(w[i].text, "--")) return i + 1 < n;
    if (is_option(&w[i])) continue;
    if (operand) return true;
    operand = w[i].text;
  }
  return operand && may_be_path(operand, cwd);
}

static bool discards_changes(const Word *w, size_t n, const char *cwd) {
  if (eq(w->text, "checkout")) return checkout_discards(w, n, cwd);
  if (eq(w->text, "restore")) return has_flag(w, n, 'W', "--worktree") || !has_flag(w, n, 'S', "--staged");
  if (eq(w->text, "switch")) return has_flag(w, n, 'f', "--force") || has_flag(w, n, 'f', "--discard-changes");
  return eq(w->text, "reset") && has_word(w, n, "--hard");
}

static void check_git(const Word *w, size_t n, bool xargs, const Scope *scope) {
  char *dir = scope->cwd;
  size_t i = 1;
  if (scope->remote) return;
  for (; i < n && is_option(&w[i]); i += option_width(w[i].text, "Cc"))
    if (eq(w[i].text, "-C") && i + 1 < n) dir = resolve(w[i + 1].text, dir);
  if (!dir) dir = start;
  if (i >= n || !dir) return;
  if (!(xargs && eq(w[i].text, "checkout")) && !discards_changes(w + i, n - i, dir)) return;
  for (size_t k = 0; k < discards.n; k++)
    if (eq(discards.v[k], dir)) return;
  discards.v = grow(discards.v, &discards.cap, discards.n + 1, sizeof *discards.v);
  discards.v[discards.n++] = dir;
}

static bool removes_dynamic(const char *name, const Word *w, size_t n) {
  if (!eq(name, "rm")) return false;
  for (size_t i = 1; i < n; i++)
    if (w[i].dynamic) return true;
  return false;
}

static void check_claude_only(const Command *c, const char *name, const Word *w, size_t n, bool xargs, const Scope *scope) {
  if (removes_dynamic(name, w, n)) deny(RM);
  if (eq(name, "sleep") && scope->polls && !policy.background) deny(POLL);
  if (scope->remote) return;
  for (size_t i = 0; i < sizeof searchers / sizeof *searchers; i++)
    if (eq(name, searchers[i].name)) check_searcher(&searchers[i], w, n, c->has_stdin || xargs, scope->cwd);
}

static void descend(const Command *c, const char *name, const Word *w, size_t n, bool xargs, Scope *scope) {
  if (one_of(name, shells)) check_shell(c, w, n, *scope);
  else if (eq(name, "ssh")) check_ssh(c, w, n, *scope);
  else if (eq(name, "eval")) parse_words(w + 1, n - 1, scope);
  else if (eq(name, "find")) check_find(w, n, scope);
  else if (eq(name, "cd") || eq(name, "pushd")) change_directory(w, n, scope);
  else if (!strncmp(name, "nix", 3)) check_nix(w, n, scope);
  else if (eq(name, "git")) check_git(w, n, xargs, scope);
}

unsigned shell_command(const Command *c, Scope *scope) {
  bool xargs = false;
  size_t i = unwrap(c->w, c->n, &xargs);
  if (i == c->n) return 0;
  const Word *w = c->w + i;
  size_t n = c->n - i;
  const char *name = base(w->text);

  if (kills_by_name(c, name, w, n, xargs)) deny(KILL);
  if (stops_hub(name, w, n)) deny(HUB);
  if (runs_convex(name, w, n)) deny(CONVEX);
  if (merges(name, w, n)) deny(MERGE);
  if (policy.claude) check_claude_only(c, name, w, n, xargs, scope);
  descend(c, name, w, n, xargs, scope);

  if (eq(name, "pgrep") || eq(name, "pidof")) return RAN_PGREP;
  return eq(name, "seq") ? RAN_SEQ : 0;
}

const char *check_command(const char *command, char *cwd, Policy with) {
  Scope scope = {.cwd = cwd};
  policy = with;
  verdict = NULL;
  start = cwd;
  discards.n = 0;
  shell_parse(command, strlen(command), &scope);
  return verdict;
}

Paths check_discards(void) { return discards; }

const char *check_search(const char *path, char *cwd) {
  verdict = NULL;
  search_root(path && *path ? path : ".", cwd);
  return verdict;
}
