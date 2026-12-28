#include "json.h"
#include "rules.h"
#include "snapshot.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <unistd.h>

static int fail(const char *what) {
  fprintf(stderr, "agent-guard: %s; this call was not fully checked\n", what);
  return 1;
}

static int answer(const char *decision, const char *reason, const char *context) {
  Buf b = {0};
  if (!decision && !context) return 0;
  printf("{\"hookSpecificOutput\":{\"hookEventName\":\"PreToolUse\"");
  if (decision) {
    json_quote(&b, reason);
    printf(",\"permissionDecision\":\"%s\",\"permissionDecisionReason\":%s", decision, b.p);
  }
  if (context) {
    b.n = 0;
    json_quote(&b, context);
    printf(",\"additionalContext\":%s", b.p);
  }
  puts("}}");
  return 0;
}

static bool contains(const char *s, const char *needle) {
  size_t n = strlen(needle);
  for (; *s; s++)
    if (!strncasecmp(s, needle, n)) return true;
  return false;
}

static bool mentions(const Json *v, const char *needle) {
  if (v->key && contains(v->key, needle)) return true;
  if (v->text && contains(v->text, needle)) return true;
  for (const Json *c = v->child; c; c = c->next)
    if (mentions(c, needle)) return true;
  return false;
}

static const char *encoded(const char *email) {
  Buf b = {0};
  size_t n = strcspn(email, "@");
  buf_add(&b, email, n);
  if (email[n]) {
    buf_add(&b, "%40", 3);
    buf_add(&b, email + n + 1, strlen(email + n + 1));
  }
  return buf_str(&b);
}

static bool account_email(const char **email) {
  const char *dir = getenv("CLAUDE_CONFIG_DIR");
  if (!dir || !*dir) dir = getenv("HOME");
  if (!dir) return false;
  Buf path = {0}, text = {0};
  buf_add(&path, dir, strlen(dir));
  buf_add(&path, "/.claude.json", 13);
  int fd = open(path.p, O_RDONLY | O_CLOEXEC);
  if (fd < 0) return errno == ENOENT;
  bool ok = buf_read(&text, fd);
  close(fd);
  const Json *root = ok ? json_parse(text.p, text.n) : NULL;
  *email = json_string(json_get(root, "oauthAccount"), "emailAddress");
  return root != NULL;
}

static int check_email(const Json *input, const char *context) {
  const char *email = NULL;
  if (!account_email(&email)) {
    int status = fail("the account email could not be read from .claude.json");
    return context ? answer(NULL, NULL, context) : status;
  }
  bool leaks = email && *email && (mentions(input, email) || mentions(input, encoded(email)));
  return answer(leaks ? "ask" : NULL, "tool input contains the account email address", context);
}

static const char *check_tool(const char *tool, const Json *input, char *cwd, bool claude) {
  if (claude && eq(tool, "Grep")) return check_search(json_string(input, "path"), cwd);
  const char *command = json_string(input, "command");
  if (!eq(tool, "Bash") || !command) return NULL;
  const Json *background = json_get(input, "run_in_background");
  bool detached = background && background->text && eq(background->text, "true");
  return check_command(command, cwd, (Policy){.claude = claude, .background = detached});
}

int main(int argc, char **argv) {
  bool claude = argc == 2 && eq(argv[1], "claude");
  if (!claude && !(argc == 2 && eq(argv[1], "codex"))) {
    fputs("usage: agent-guard claude|codex < PreToolUse.json\n", stderr);
    return 1;
  }
  Buf raw = {0};
  if (!buf_read(&raw, STDIN_FILENO)) return fail("the hook input could not be read");
  const Json *event = json_parse(buf_str(&raw), raw.n);
  const Json *input = json_get(event, "tool_input");
  const char *tool = json_string(event, "tool_name");
  if (!tool || !input) return fail("the hook input is not a PreToolUse event");

  const char *cwd = json_string(event, "cwd");
  const char *reason = check_tool(tool, input, (char *)cwd, claude);
  if (reason) return answer("deny", reason, NULL);
  Buf warning = {0};
  snapshot_all(&warning, check_discards(), json_string(input, "command"));
  return claude ? check_email(input, warning.p) : answer(NULL, NULL, warning.p);
}
