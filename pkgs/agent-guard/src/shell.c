#include "shell.h"

#include <ctype.h>
#include <string.h>

enum { MAX_DEPTH = 200 };

typedef enum { PLAIN, FOR_HEAD, CASE_HEAD, FUNCTION_NAME } Mode;
typedef enum { PIPE, BREAK, NEWLINE } Ending;

typedef struct {
  const char *s;
  size_t n, i;
  Scope *scope;
  Mode mode;
  int cases;
  bool pattern;
  Buf loops;
  Words words;
  Heredoc *docs;
  size_t ndocs, docs_cap, docs_read, docs_mine;
  bool piped, has_stdin, after_pgrep;
  char *herestring;
  unsigned ran;
} Parser;

static int depth;

static void list(Parser *p, bool nested);
static bool word(Parser *p, Word *out, bool literal_operators);

static char at(const Parser *p, size_t ahead) {
  return p->i + ahead < p->n ? p->s[p->i + ahead] : 0;
}

static bool starts(const Parser *p, const char *s) {
  size_t n = strlen(s);
  return p->n - p->i >= n && memcmp(p->s + p->i, s, n) == 0;
}

static unsigned sublist(Parser *p) {
  Scope scope = *p->scope;
  Parser sub = {.s = p->s, .n = p->n, .i = p->i, .scope = &scope};
  list(&sub, true);
  p->i = sub.i;
  return sub.ran;
}

unsigned shell_parse(const char *s, size_t n, Scope *scope) {
  Parser p = {.s = s, .n = n, .scope = scope};
  list(&p, false);
  return p.ran;
}

static void skip_arithmetic(Parser *p) {
  int open = 0;
  while (p->i < p->n) {
    char c = p->s[p->i++];
    if (c == '(') open++;
    if (c == ')' && --open == 0) return;
  }
}

static void single_quoted(Parser *p, Buf *out) {
  for (p->i++; p->i < p->n && p->s[p->i] != '\''; p->i++) buf_put(out, p->s[p->i]);
  p->i++;
}

static void ansi_quoted(Parser *p, Buf *out) {
  for (p->i += 2; p->i < p->n && p->s[p->i] != '\''; p->i++) {
    char c = p->s[p->i];
    if (c == '\\' && p->i + 1 < p->n) {
      c = p->s[++p->i];
      c = c == 'n' ? '\n' : c == 't' ? '\t' : c;
    }
    buf_put(out, c);
  }
  p->i++;
}

static void backticks(Parser *p, Word *w) {
  Buf inner = {0};
  for (p->i++; p->i < p->n && p->s[p->i] != '`'; p->i++) {
    if (p->s[p->i] == '\\' && at(p, 1) && strchr("`$\\", at(p, 1))) p->i++;
    buf_put(&inner, p->s[p->i]);
  }
  p->i++;
  Scope scope = *p->scope;
  w->ran |= shell_parse(buf_str(&inner), inner.n, &scope);
}

static void expansion(Parser *p, Buf *out, Word *w, bool quoted);

static void double_quoted(Parser *p, Buf *out, Word *w) {
  for (p->i++; p->i < p->n && p->s[p->i] != '"';) {
    char c = p->s[p->i];
    if (c == '$' || c == '`') {
      expansion(p, out, w, true);
      continue;
    }
    if (c == '\\' && at(p, 1) == '\n') {
      p->i += 2;
      continue;
    }
    if (c == '\\' && at(p, 1) && strchr("$`\"\\", at(p, 1))) c = p->s[++p->i];
    buf_put(out, c);
    p->i++;
  }
  p->i++;
}

static void braces(Parser *p, Word *w, bool quoted) {
  Buf ignored = {0};
  for (p->i += 2; p->i < p->n && p->s[p->i] != '}';) {
    char c = p->s[p->i];
    if (c == '$' || c == '`') expansion(p, &ignored, w, quoted);
    else if (c == '"') double_quoted(p, &ignored, w);
    else if (c == '\'' && !quoted) single_quoted(p, &ignored);
    else p->i += c == '\\' ? 2 : 1;
  }
  p->i++;
}

static void variable(Parser *p) {
  p->i++;
  if (!isalpha((unsigned char)at(p, 0)) && at(p, 0) != '_') {
    p->i++;
    return;
  }
  while (isalnum((unsigned char)at(p, 0)) || at(p, 0) == '_') p->i++;
}

static bool expands(const Parser *p) {
  char c = at(p, 1);
  return c && (isalnum((unsigned char)c) || strchr("_{(@*#?!$-", c));
}

static void substitute(Parser *p, Word *w, bool quoted) {
  if (p->s[p->i] == '`') {
    backticks(p, w);
  } else if (starts(p, "$((")) {
    p->i++;
    skip_arithmetic(p);
  } else if (starts(p, "$(")) {
    p->i += 2;
    w->ran |= sublist(p);
  } else if (starts(p, "${")) {
    braces(p, w, quoted);
  } else {
    variable(p);
  }
}

static void expansion(Parser *p, Buf *out, Word *w, bool quoted) {
  if (p->s[p->i] == '$' && !expands(p)) {
    if (quoted || (at(p, 1) != '\'' && at(p, 1) != '"')) buf_put(out, '$');
    if (!quoted && at(p, 1) == '\'') ansi_quoted(p, out);
    else p->i++;
    return;
  }
  if (depth >= MAX_DEPTH) {
    p->i = p->n;
    return;
  }
  size_t from = p->i;
  depth++;
  substitute(p, w, quoted);
  depth--;
  if (p->i > p->n) p->i = p->n;
  buf_add(out, p->s + from, p->i - from);
  w->dynamic = true;
}

static void skip_comment(Parser *p) {
  while (p->i < p->n && p->s[p->i] != '\n') p->i++;
}

static void array(Parser *p, Word *w) {
  p->i++;
  while (p->i < p->n && p->s[p->i] != ')') {
    Word item;
    if (p->s[p->i] == '#') skip_comment(p);
    else if (!word(p, &item, false)) p->i++;
    else w->ran |= item.ran;
  }
  p->i++;
}

static bool ends_word(char c, bool literal_operators) {
  return strchr(literal_operators ? " \t\n" : " \t\n;&|<>()", c) != NULL;
}

static void word_part(Parser *p, Buf *out, Word *w) {
  char c = p->s[p->i];
  w->quoted |= c == '\'' || c == '"' || c == '\\';
  if (c == '\'') {
    single_quoted(p, out);
  } else if (c == '"') {
    double_quoted(p, out, w);
  } else if (c == '$' || c == '`') {
    expansion(p, out, w, false);
  } else if (c == '\\') {
    if (at(p, 1) && at(p, 1) != '\n') buf_put(out, at(p, 1));
    p->i += 2;
  } else {
    buf_put(out, c);
    p->i++;
  }
}

static bool word(Parser *p, Word *out, bool literal_operators) {
  Buf text = {0};
  size_t from = p->i;
  *out = (Word){0};
  while (p->i < p->n && depth < MAX_DEPTH) {
    char c = p->s[p->i];
    if (c == '(' && text.n && text.p[text.n - 1] == '=' && !out->quoted) {
      array(p, out);
    } else if (ends_word(c, literal_operators)) {
      break;
    } else {
      depth++;
      word_part(p, &text, out);
      depth--;
    }
  }
  if (p->i > p->n) p->i = p->n;
  out->text = buf_str(&text);
  return p->i > from;
}

static void skip_blanks(Parser *p) {
  for (;;) {
    if (at(p, 0) == ' ' || at(p, 0) == '\t') p->i++;
    else if (starts(p, "\\\n")) p->i += 2;
    else return;
  }
}

static void skip_condition(Parser *p) {
  while (p->i < p->n) {
    Word w;
    if (!word(p, &w, true)) p->i++;
    else if (eq(w.text, "]]")) return;
  }
}

static void open_loop(Parser *p, bool polls) {
  buf_put(&p->loops, polls);
  p->scope->polls += polls;
}

static void close_loop(Parser *p) {
  if (p->loops.n) p->scope->polls -= p->loops.p[--p->loops.n];
}

static bool keyword(Parser *p, const char *s) {
  static const char *const plain[] = {"if", "then", "elif", "else", "fi", "do", "!", "{", "}", "coproc", NULL};
  if (one_of(s, plain)) return true;
  if (eq(s, "while") || eq(s, "until")) open_loop(p, true);
  else if (eq(s, "done")) close_loop(p);
  else if (eq(s, "for") || eq(s, "select")) open_loop(p, false), p->mode = FOR_HEAD;
  else if (eq(s, "case")) p->mode = CASE_HEAD;
  else if (eq(s, "function")) p->mode = FUNCTION_NAME;
  else if (eq(s, "esac")) p->cases -= p->cases > 0;
  else if (eq(s, "[[")) skip_condition(p);
  else return false;
  return true;
}

static void head_word(Parser *p, const Word *w) {
  if (p->mode == FUNCTION_NAME) {
    p->mode = PLAIN;
  } else if (p->mode == CASE_HEAD && eq(w->text, "in")) {
    p->mode = PLAIN;
    p->cases++;
    p->pattern = true;
  } else if (p->mode == FOR_HEAD && w->ran & RAN_SEQ) {
    close_loop(p);
    open_loop(p, true);
  }
}

static void push(Parser *p, Word w) {
  p->words.v = grow(p->words.v, &p->words.cap, p->words.n + 1, sizeof w);
  p->words.v[p->words.n++] = w;
}

static void accept(Parser *p, Word w) {
  if (p->pattern && !p->words.n && eq(w.text, "esac")) {
    p->pattern = false;
    p->cases--;
  } else if (p->pattern) {
    push(p, w);
  } else if (p->mode != PLAIN) {
    head_word(p, &w);
  } else if (p->words.n || w.quoted || !keyword(p, w.text)) {
    push(p, w);
  }
}

static void finish(Parser *p, Ending ending) {
  bool empty = !p->words.n;
  p->mode = PLAIN;
  if (!empty) {
    Command c = {
        .w = p->words.v,
        .n = p->words.n,
        .has_stdin = p->piped || p->has_stdin,
        .after_pgrep = p->after_pgrep,
        .herestring = p->herestring,
        .docs = p->docs ? p->docs + p->docs_mine : NULL,
        .ndocs = p->ndocs - p->docs_mine,
    };
    unsigned ran = shell_command(&c, p->scope);
    p->ran |= ran;
    p->after_pgrep |= ran & RAN_PGREP;
  }
  if (ending == PIPE) p->piped = true;
  else if (ending == BREAK || !empty) p->piped = p->after_pgrep = false;
  p->words.n = 0;
  p->has_stdin = false;
  p->herestring = NULL;
  p->docs_mine = p->ndocs;
}

static void process_substitution(Parser *p, Word *w) {
  p->i += 2;
  *w = (Word){.text = "/dev/fd/63", .quoted = true};
  w->ran = sublist(p);
}

static void heredoc(Parser *p) {
  p->i += 2;
  Heredoc doc = {.tabs = at(p, 0) == '-'};
  p->i += doc.tabs;
  skip_blanks(p);
  Word w;
  if (!word(p, &w, false)) return;
  doc.tag = w.text;
  doc.raw = w.quoted;
  p->docs = grow(p->docs, &p->docs_cap, p->ndocs + 1, sizeof doc);
  p->docs[p->ndocs++] = doc;
}

static void redirect(Parser *p) {
  Word w;
  p->has_stdin |= at(p, 0) == '<';
  if (starts(p, "<<") && !starts(p, "<<<")) {
    heredoc(p);
    return;
  }
  bool herestring = starts(p, "<<<");
  while (at(p, 0) && strchr("<>&|", at(p, 0)) && at(p, 1) != '(') p->i++;
  skip_blanks(p);
  if (starts(p, "<(") || starts(p, ">(")) process_substitution(p, &w);
  else if (word(p, &w, false) && herestring) p->herestring = w.text;
}

static void heredoc_expansions(const char *s, size_t n, Scope *scope) {
  Parser p = {.s = s, .n = n, .scope = scope};
  while (p.i < p.n) {
    Buf ignored = {0};
    Word w = {0};
    char c = p.s[p.i];
    if (c == '$' || c == '`') expansion(&p, &ignored, &w, true);
    else p.i += c == '\\' ? 2 : 1;
  }
}

static bool closes(const Heredoc *doc, const char *line, size_t n) {
  for (; doc->tabs && n && *line == '\t'; n--) line++;
  return n == strlen(doc->tag) && memcmp(line, doc->tag, n) == 0;
}

static void read_heredoc(Parser *p, const Heredoc *doc) {
  const char *body = p->s + p->i;
  size_t n = 0;
  while (p->i < p->n) {
    const char *line = p->s + p->i;
    const char *end = memchr(line, '\n', p->n - p->i);
    size_t length = end ? (size_t)(end - line) : p->n - p->i;
    p->i += length + (end != NULL);
    if (closes(doc, line, length)) break;
    n = p->i - (size_t)(body - p->s);
  }
  Scope scope = *p->scope;
  scope.remote |= doc->remote;
  if (doc->script) shell_parse(body, n, &scope);
  else if (!doc->raw) heredoc_expansions(body, n, &scope);
}

static void newline(Parser *p) {
  p->i++;
  finish(p, NEWLINE);
  while (p->docs_read < p->ndocs) {
    Heredoc doc = p->docs[p->docs_read++];
    read_heredoc(p, &doc);
  }
}

static void semicolon(Parser *p) {
  bool arm = p->cases && (starts(p, ";;") || starts(p, ";&"));
  while (at(p, 0) == ';' || (arm && at(p, 0) == '&')) p->i++;
  finish(p, BREAK);
  p->pattern |= arm;
}

static void bar(Parser *p) {
  bool either = at(p, 1) == '|';
  p->i += either || at(p, 1) == '&' ? 2 : 1;
  if (p->pattern) p->words.n = 0;
  else finish(p, either ? BREAK : PIPE);
}

static void ampersand(Parser *p) {
  if (at(p, 1) == '>') {
    redirect(p);
    return;
  }
  p->i += at(p, 1) == '&' ? 2 : 1;
  finish(p, BREAK);
}

static void open_paren(Parser *p) {
  if (p->pattern) {
    p->i++;
  } else if (at(p, 1) == '(' && !p->words.n) {
    skip_arithmetic(p);
  } else if (p->words.n == 1 && at(p, 1) == ')') {
    p->i += 2;
    p->words.n = 0;
  } else {
    p->i++;
    p->ran |= sublist(p);
  }
}

static bool close_paren(Parser *p, bool nested) {
  p->i++;
  if (p->pattern) {
    p->words.n = 0;
    p->pattern = false;
    return false;
  }
  finish(p, BREAK);
  return nested;
}

static bool all_digits(const char *s) {
  return *s && s[strspn(s, "0123456789")] == 0;
}

static void plain_word(Parser *p) {
  Word w;
  if (!word(p, &w, false)) {
    p->i++;
    return;
  }
  bool descriptor = !w.quoted && all_digits(w.text) && (at(p, 0) == '<' || at(p, 0) == '>');
  if (!descriptor) accept(p, w);
}

static void angle(Parser *p) {
  if (at(p, 1) != '(') {
    redirect(p);
    return;
  }
  Word w;
  process_substitution(p, &w);
  accept(p, w);
}

static bool step(Parser *p, bool nested) {
  switch (at(p, 0)) {
  case '\n': newline(p); break;
  case '#': skip_comment(p); break;
  case ';': semicolon(p); break;
  case '&': ampersand(p); break;
  case '|': bar(p); break;
  case '(': open_paren(p); break;
  case ')': return close_paren(p, nested);
  case '<':
  case '>': angle(p); break;
  default: plain_word(p);
  }
  return false;
}

static void list(Parser *p, bool nested) {
  if (depth >= MAX_DEPTH) {
    p->i = p->n;
    return;
  }
  depth++;
  for (;;) {
    skip_blanks(p);
    if (p->i >= p->n) {
      finish(p, BREAK);
      break;
    }
    if (step(p, nested)) break;
  }
  while (p->loops.n) close_loop(p);
  depth--;
}
