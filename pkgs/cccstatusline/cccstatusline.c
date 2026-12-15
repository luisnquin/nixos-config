#define _GNU_SOURCE
#include <cjson/cJSON.h>
#include <fcntl.h>
#include <locale.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <wchar.h>

#ifndef GIT
#define GIT "git"
#endif
#ifndef CURL
#define CURL "curl"
#endif

#define GIT_ARGS GIT, "-c", "core.fsmonitor=", "-c", "safe.bareRepository=explicit"
#define SEPARATOR "\033[90m | \033[39m"
#define RESERVED_COLUMNS 5
#define PAYLOAD_TRUSTED 180
#define CACHE_MAX_AGE 180
#define LOCK_MAX_AGE 30
#define LOCK_HORIZON 86400
#define RATE_LIMIT_BACKOFF 300
#define MAX_FILTER_ARGS 128

#define J cJSON_GetObjectItemCaseSensitive

enum { SESSION, WEEKLY, WINDOWS };
enum error { NONE, NO_CREDENTIALS, TIMEOUT, RATE_LIMITED, API_ERROR, PARSE_ERROR };

static const char *const error_text[] = {
    "", "[No credentials]", "[Timeout]", "[Rate limited]", "[API Error]", "[Parse Error]"};

static const char *const buckets[] = {"five_hour", "seven_day"};

struct usage {
    double percent[WINDOWS], reset[WINDOWS], fetched_at;
    enum error error;
};

struct proc {
    pid_t pid;
    int fd;
};

static double num(const cJSON *item) {
    return cJSON_IsNumber(item) && isfinite(item->valuedouble) ? item->valuedouble : NAN;
}

static double positive(double n) { return n < 0 ? 0 : n; }

static double clamp(double n) { return n < 0 ? 0 : n > 100 ? 100 : n; }

static double or_zero(double n) { return isnan(n) ? 0 : positive(n); }

static const char *str(const cJSON *item) {
    const char *s = cJSON_GetStringValue(item);
    return s && *s ? s : NULL;
}

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    return t.tv_sec + t.tv_nsec / 1e9;
}

static double iso_time(const char *s) {
    struct tm t = {0};
    double seconds;
    int hours = 0, minutes = 0;
    if (!s || sscanf(s, "%d-%d-%dT%d:%d:%lf%3d:%2d", &t.tm_year, &t.tm_mon, &t.tm_mday,
                     &t.tm_hour, &t.tm_min, &seconds, &hours, &minutes) < 6)
        return NAN;
    t.tm_year -= 1900;
    t.tm_mon -= 1;
    return timegm(&t) + seconds - hours * 3600 - (hours < 0 ? -minutes : minutes) * 60;
}

static char *slurp(FILE *f) {
    char *data = NULL;
    size_t size = 0;
    if (!f) return NULL;
    if (getdelim(&data, &size, 0, f) < 0) {
        free(data);
        data = NULL;
    }
    fclose(f);
    return data;
}

static struct proc start(char *const argv[], const char *dir, const char *input) {
    struct proc p = {-1, -1};
    int in[2], out[2];
    if (pipe2(in, O_CLOEXEC)) return p;
    if (pipe2(out, O_CLOEXEC)) {
        close(in[0]);
        close(in[1]);
        return p;
    }
    if (input) dprintf(in[1], "%s", input);
    close(in[1]);
    p.pid = fork();
    if (p.pid == 0) {
        int null = open("/dev/null", O_WRONLY | O_CLOEXEC);
        dup2(in[0], 0);
        dup2(out[1], 1);
        dup2(null, 2);
        if (!dir || !chdir(dir)) execvp(argv[0], argv);
        _exit(127);
    }
    close(in[0]);
    close(out[1]);
    p.fd = out[0];
    return p;
}

static int finish(struct proc p, char *out, size_t size) {
    size_t used = 0;
    ssize_t n;
    char sink[4096];
    int status;
    out[0] = 0;
    if (p.pid < 0) {
        if (p.fd >= 0) close(p.fd);
        return -1;
    }
    while ((n = used < size - 1 ? read(p.fd, out + used, size - 1 - used)
                                : read(p.fd, sink, sizeof sink)) > 0)
        if (used < size - 1) used += n;
    close(p.fd);
    out[used] = 0;
    if (waitpid(p.pid, &status, 0) < 0 || !WIFEXITED(status) || WEXITSTATUS(status)) return -1;
    return used;
}

static int finish_line(struct proc p, char *out, size_t size) {
    int n = finish(p, out, size);
    while (n > 0 && strchr(" \t\r\n", out[n - 1])) out[--n] = 0;
    return n;
}

static size_t next_char(const char *s, int *width) {
    wchar_t c;
    mbstate_t state = {0};
    size_t n = mbrtowc(&c, s, MB_CUR_MAX, &state);
    if (n == 0 || n > MB_CUR_MAX) {
        *width = -1;
        return 1;
    }
    *width = wcwidth(c);
    return n;
}

static char *sanitize(const char *s) {
    char *out = malloc(strlen(s) + 1), *o = out;
    int width;
    if (!out) exit(1);
    for (size_t n; *s; s += n) {
        n = next_char(s, &width);
        if (*s == '\t') *o++ = ' ';
        else if (width >= 0) o = mempcpy(o, s, n);
    }
    *o = 0;
    return out;
}

static int visible_width(const char *s) {
    int total = 0, width;
    while (*s) {
        if (*s == '\033') {
            s += strcspn(s, "m") + 1;
            continue;
        }
        s += next_char(s, &width);
        if (width > 0) total += width;
    }
    return total;
}

static void truncate_to(char **text, int max) {
    char *s = *text;
    int used = 0, width;
    if (visible_width(s) <= max) return;
    if (max <= 3) {
        snprintf(s, max + 1, "...");
        return;
    }
    while (*s) {
        if (*s == '\033') {
            s += strcspn(s, "m") + 1;
            continue;
        }
        size_t n = next_char(s, &width);
        if (width > 0 && (used += width) > max - 3) break;
        s += n;
    }
    char *cut;
    if (asprintf(&cut, "%.*s...", (int)(s - *text), *text) < 0) exit(1);
    free(*text);
    *text = cut;
}

static void print_line(char *line, int columns) {
    if (columns >= 0) truncate_to(&line, columns);
    if (line[strspn(line, " ")]) {
        fputs("\033[0m", stdout);
        for (char *c = line; *c; c++)
            if (*c == ' ') fputs("\302\240", stdout);
            else putchar(*c);
        putchar('\n');
    }
    free(line);
}

static int terminal_width(void) {
    const char *columns = getenv("COLUMNS");
    int width = columns ? atoi(columns) : 0;
    if (width > 0) return width;
    int pid = getpid();
    for (int depth = 0; depth < 8; depth++) {
        char path[64], target[64];
        snprintf(path, sizeof path, "/proc/%d/stat", pid);
        char *stat = slurp(fopen(path, "re")), *end = stat ? strrchr(stat, ')') : NULL;
        if (!end || sscanf(end + 1, " %*c %d", &pid) != 1) pid = 0;
        free(stat);
        if (pid <= 1) return 0;
        for (int fd = 0; fd < 3; fd++) {
            snprintf(path, sizeof path, "/proc/%d/fd/%d", pid, fd);
            ssize_t n = readlink(path, target, sizeof target - 1);
            if (n < 0) continue;
            target[n] = 0;
            if (strncmp(target, "/dev/pts/", 9) && strncmp(target, "/dev/tty", 8)) continue;
            struct winsize size = {0};
            int tty = open(target, O_RDONLY | O_NOCTTY | O_CLOEXEC);
            if (tty >= 0) {
                ioctl(tty, TIOCGWINSZ, &size);
                close(tty);
            }
            if (size.ws_col) return size.ws_col;
            break;
        }
    }
    return 0;
}

static void scan_transcript(const char *path, double *responded_at, double *context) {
    struct stat st;
    int fd = open(path, O_RDONLY | O_CLOEXEC), last_usage = 1;
    *responded_at = NAN;
    *context = 0;
    if (fd < 0) return;
    char *data = MAP_FAILED;
    if (!fstat(fd, &st) && st.st_size) data = mmap(NULL, st.st_size, PROT_READ, MAP_PRIVATE, fd, 0);
    close(fd);
    if (data == MAP_FAILED) return;
    int context_found = 0;
    for (char *end = data + st.st_size; end > data && (!context_found || isnan(*responded_at));) {
        char *newline = memrchr(data, '\n', end - data), *line = newline ? newline + 1 : data;
        size_t size = end - line;
        end = newline ? newline : data;
        if (!memmem(line, size, "assistant", 9) && !memmem(line, size, "compact_boundary", 16)) continue;
        cJSON *entry = cJSON_ParseWithLength(line, size);
        const cJSON *message = J(entry, "message"), *usage = J(message, "usage");
        const char *type = str(J(entry, "type")), *subtype = str(J(entry, "subtype"));
        const char *model = str(J(message, "model"));
        int sidechain = cJSON_IsTrue(J(entry, "isSidechain"));
        int api_error = cJSON_IsTrue(J(entry, "isApiErrorMessage"));
        if (isnan(*responded_at) && type && !strcmp(type, "assistant") && !api_error &&
            !(model && !strcmp(model, "<synthetic>")))
            *responded_at = iso_time(str(J(entry, "timestamp")));
        if (!context_found && cJSON_IsObject(usage)) {
            if (!sidechain && !api_error && (last_usage || str(J(message, "stop_reason")))) {
                *context = or_zero(num(J(usage, "input_tokens"))) +
                           or_zero(num(J(usage, "cache_creation_input_tokens"))) +
                           or_zero(num(J(usage, "cache_read_input_tokens")));
                context_found = 1;
            }
            last_usage = 0;
        }
        if (!context_found && !sidechain && type && subtype && !strcmp(type, "system") &&
            !strcmp(subtype, "compact_boundary")) {
            *context = or_zero(num(J(J(entry, "compactMetadata"), "postTokens")));
            context_found = 1;
        }
        cJSON_Delete(entry);
    }
    munmap(data, st.st_size);
}

static const char *cache_path(const char *name) {
    static char path[4096];
    const char *cache = getenv("XDG_CACHE_HOME"), *home = getenv("HOME");
    if (cache && *cache) snprintf(path, sizeof path, "%s", cache);
    else snprintf(path, sizeof path, "%s/.cache", home ? home : "");
    mkdir(path, 0700);
    size_t n = strlen(path);
    snprintf(path + n, sizeof path - n, "/cccstatusline");
    mkdir(path, 0700);
    n = strlen(path);
    snprintf(path + n, sizeof path - n, "/%s", name);
    return path;
}

static void lock_usage(double until, enum error error) {
    FILE *f = fopen(cache_path("usage.lock"), "we");
    if (!f) return;
    fprintf(f, "%.0f %d\n", until, error);
    fclose(f);
}

static enum error usage_lock(void) {
    FILE *f = fopen(cache_path("usage.lock"), "re");
    double until = 0;
    int error = NONE;
    if (!f) return NONE;
    if (fscanf(f, "%lf %d", &until, &error) != 2 || error < NONE || error > PARSE_ERROR) error = TIMEOUT;
    fclose(f);
    return until > now() && until <= now() + LOCK_HORIZON ? error : NONE;
}

static uint64_t fingerprint(const char *s) {
    uint64_t hash = 0xcbf29ce484222325;
    while (*s) hash = (hash ^ (unsigned char)*s++) * 0x100000001b3;
    return hash;
}

static int read_usage_cache(uint64_t account, struct usage *u) {
    FILE *f = fopen(cache_path("usage"), "re");
    unsigned long long owner;
    int fields = 0;
    if (!f) return 0;
    fields = fscanf(f, "%llx %lf %lf %lf %lf %lf", &owner, &u->fetched_at, &u->percent[SESSION],
                    &u->reset[SESSION], &u->percent[WEEKLY], &u->reset[WEEKLY]);
    fclose(f);
    u->error = NONE;
    return fields == 6 && owner == account;
}

static void write_usage_cache(uint64_t account, const struct usage *u) {
    FILE *f = fopen(cache_path("usage"), "we");
    if (!f) return;
    fprintf(f, "%llx %.3f %.17g %.17g %.17g %.17g\n", (unsigned long long)account, u->fetched_at,
            u->percent[SESSION], u->reset[SESSION], u->percent[WEEKLY], u->reset[WEEKLY]);
    fclose(f);
}

static int has_required(const struct usage *u, const int required[WINDOWS]) {
    return !(required[SESSION] && isnan(u->percent[SESSION])) &&
           !(required[WEEKLY] && isnan(u->percent[WEEKLY]));
}

static struct usage stale_or_error(uint64_t account, const int required[WINDOWS], enum error error) {
    struct usage u;
    if (read_usage_cache(account, &u)) {
        for (int i = 0; i < WINDOWS; i++)
            if (u.reset[i] <= now()) u.percent[i] = u.reset[i] = NAN;
        if (!has_required(&u, required)) u.error = error;
        return u;
    }
    return (struct usage){{NAN, NAN}, {NAN, NAN}, NAN, error};
}

static int parse_usage(const char *body, struct usage *u) {
    static const char *const kinds[] = {"session", "weekly_all"};
    cJSON *root = cJSON_Parse(body);
    if (!cJSON_IsObject(root)) {
        cJSON_Delete(root);
        return 0;
    }
    for (int i = 0; i < WINDOWS; i++) {
        const cJSON *bucket = J(root, buckets[i]), *limit;
        u->percent[i] = cJSON_IsNull(bucket) ? 0 : num(J(bucket, "utilization"));
        u->reset[i] = iso_time(str(J(bucket, "resets_at")));
        cJSON_ArrayForEach(limit, J(root, "limits")) {
            const char *kind = str(J(limit, "kind")), *reset = str(J(limit, "resets_at"));
            if (!kind || strcmp(kind, kinds[i])) continue;
            double percent = num(J(limit, "percent"));
            if (or_zero(percent) || reset || str(J(J(J(limit, "scope"), "model"), "display_name"))) {
                if (isnan(u->percent[i])) u->percent[i] = percent;
                if (isnan(u->reset[i])) u->reset[i] = iso_time(reset);
            }
            break;
        }
    }
    u->fetched_at = now();
    u->error = NONE;
    cJSON_Delete(root);
    return !isnan(u->percent[SESSION]) || !isnan(u->percent[WEEKLY]);
}

static struct usage fetch_usage(const int required[WINDOWS]) {
    char path[4096], config[16384], body[65536];
    const char *dir = getenv("CLAUDE_CONFIG_DIR"), *home = getenv("HOME");
    if (dir && *dir) snprintf(path, sizeof path, "%s/.credentials.json", dir);
    else snprintf(path, sizeof path, "%s/.claude/.credentials.json", home ? home : "");
    char *raw = slurp(fopen(path, "re"));
    cJSON *credentials = raw ? cJSON_Parse(raw) : NULL;
    const cJSON *oauth = J(credentials, "claudeAiOauth");
    const char *token = str(J(oauth, "accessToken")), *refresh = str(J(oauth, "refreshToken"));
    uint64_t account = token ? fingerprint(refresh ? refresh : token) : 0;
    int config_size = 0;
    if (token && !strpbrk(token, "\"\\\r\n"))
        config_size = snprintf(config, sizeof config, "header = \"Authorization: Bearer %s\"\n", token);
    free(raw);
    cJSON_Delete(credentials);

    struct usage u;
    if (read_usage_cache(account, &u) && fabs(now() - u.fetched_at) < CACHE_MAX_AGE && has_required(&u, required))
        return u;
    if (config_size <= 0 || config_size >= (int)sizeof config)
        return stale_or_error(account, required, NO_CREDENTIALS);
    enum error locked = usage_lock();
    if (locked) return stale_or_error(account, required, locked);

    lock_usage(now() + LOCK_MAX_AGE, TIMEOUT);
    char *argv[] = {CURL, "-q", "-s", "-m", "5", "-K", "-", "-H", "anthropic-beta: oauth-2025-04-20",
                    "-w", "\n%{http_code} %header{retry-after}",
                    "https://api.anthropic.com/api/oauth/usage", NULL};
    int size = finish(start(argv, NULL, config), body, sizeof body);
    char *trailer = size > 0 ? strrchr(body, '\n') : NULL;
    int status = 0, retry = 0;
    if (trailer) {
        sscanf(trailer, "%d %d", &status, &retry);
        *trailer = 0;
    }
    if (status == 429) {
        lock_usage(now() + (retry > 0 ? retry : RATE_LIMIT_BACKOFF), RATE_LIMITED);
        return stale_or_error(account, required, RATE_LIMITED);
    }
    if (status != 200 || !*body) return stale_or_error(account, required, API_ERROR);
    if (!parse_usage(body, &u)) {
        lock_usage(now() + LOCK_MAX_AGE, PARSE_ERROR);
        return stale_or_error(account, required, PARSE_ERROR);
    }
    write_usage_cache(account, &u);
    if (has_required(&u, required)) unlink(cache_path("usage.lock"));
    return u;
}

static struct usage get_usage(const cJSON *limits, double responded_at) {
    struct usage u = {.fetched_at = NAN};
    int idle = now() - responded_at > PAYLOAD_TRUSTED, required[WINDOWS], missing = 0;
    for (int i = 0; i < WINDOWS; i++) {
        u.percent[i] = num(J(J(limits, buckets[i]), "used_percentage"));
        u.reset[i] = num(J(J(limits, buckets[i]), "resets_at"));
        missing |= isnan(u.percent[i]);
        required[i] = isnan(u.percent[i]) || idle;
    }
    if (!required[SESSION] && !required[WEEKLY]) return u;
    struct usage api = fetch_usage(required);
    if (missing) u.error = api.error;
    for (int i = 0; i < WINDOWS; i++) {
        int same = fabs(u.reset[i] - api.reset[i]) <= 60;
        int over = u.reset[i] <= now() && !(api.reset[i] <= now());
        int fresher = idle && !api.error && api.fetched_at > responded_at &&
                      (same ? api.percent[i] >= u.percent[i] : over);
        if (isnan(u.percent[i]) || (fresher && !isnan(api.percent[i]))) u.percent[i] = api.percent[i];
    }
    return u;
}

static int filter_overrides(char *config, int size, char **args) {
    static const char *const known[][2] = {{"clean", "git-lfs clean -- %f"},
                                           {"smudge", "git-lfs smudge -- %f"},
                                           {"process", "git-lfs filter-process"}};
    int count = 0;
    for (char *scope = config, *end = config + size; scope < end;) {
        char *key = scope + strlen(scope) + 1;
        if (key >= end) break;
        char *next = key + strlen(key) + 1, *value = strchr(key, '\n');
        if (value) *value++ = 0;
        char *variable = strrchr(key, '.');
        int local = !strcmp(scope, "local") || !strcmp(scope, "worktree");
        scope = next;
        if (!local || variable <= key + strlen("filter.")) continue;
        *variable++ = 0;
        for (int i = 0; i < 3; i++) {
            if (strcmp(variable, known[i][0]) || (value && !strcmp(value, known[i][1]))) continue;
            if (strchr(key, '=') || count == MAX_FILTER_ARGS) return -1;
            args[count++] = "-c";
            if (asprintf(&args[count++], "%s.%s=", key, variable) < 0) exit(1);
            args[count++] = "-c";
            if (asprintf(&args[count++], "%s.required=false", key) < 0) exit(1);
        }
    }
    return count;
}

static void diff_counts(struct proc p, int *insertions, int *deletions) {
    char out[256], *comma;
    finish(p, out, sizeof out);
    for (char *part = out; (comma = strchr(part, ',')); part = comma + 1) {
        int n = atoi(comma + 1);
        char *word = comma + 1 + strspn(comma + 1, " 0123456789");
        if (!strncmp(word, "insertion", 9)) *insertions += n;
        if (!strncmp(word, "deletion", 8)) *deletions += n;
    }
}

static void git_status(const char *dir, char **branch, char **changes) {
    char inside[16], ref[4096], config[65536];
    char *filters[MAX_FILTER_ARGS];
    setenv("GIT_OPTIONAL_LOCKS", "0", 1);
    struct proc work_tree = start((char *[]){GIT_ARGS, "rev-parse", "--is-inside-work-tree", NULL}, dir, NULL);
    struct proc head = start((char *[]){GIT_ARGS, "symbolic-ref", "HEAD", NULL}, dir, NULL);
    struct proc filter = start((char *[]){GIT_ARGS, "config", "--includes", "--show-scope", "-z",
                                          "--get-regexp", "^filter\\.", NULL}, dir, NULL);
    finish_line(work_tree, inside, sizeof inside);
    int named = finish_line(head, ref, sizeof ref) > 0;
    int config_size = finish(filter, config, sizeof config);
    if (strcmp(inside, "true")) {
        *branch = strdup("no git");
        *changes = strdup("(no git)");
        return;
    }
    if (named) {
        *branch = sanitize(strncmp(ref, "refs/heads/", 11) ? ref : ref + 11);
    } else if (finish_line(start((char *[]){GIT_ARGS, "rev-parse", "--short", "HEAD", NULL}, dir, NULL),
                           ref, sizeof ref) > 0) {
        if (asprintf(branch, "(%s)", ref) < 0) exit(1);
    } else {
        *branch = strdup("no git");
    }
    int insertions = 0, deletions = 0;
    int count = config_size == sizeof config - 1 ? -1 : filter_overrides(config, config_size, filters);
    if (count >= 0) {
        struct proc diffs[2];
        for (int cached = 0; cached < 2; cached++) {
            char *argv[MAX_FILTER_ARGS + 16] = {GIT_ARGS};
            int n = 5;
            for (int i = 0; i < count; i++) argv[n++] = filters[i];
            argv[n++] = "diff";
            argv[n++] = "--no-ext-diff";
            argv[n++] = "--no-textconv";
            argv[n++] = "--ignore-submodules=dirty";
            if (cached) argv[n++] = "--cached";
            argv[n++] = "--shortstat";
            diffs[cached] = start(argv, dir, NULL);
        }
        diff_counts(diffs[0], &insertions, &deletions);
        diff_counts(diffs[1], &insertions, &deletions);
    }
    if (asprintf(changes, "(+%d,-%d)", insertions, deletions) < 0) exit(1);
}

static void put_fixed(FILE *f, double value, int decimals) {
    fprintf(f, "%.*Lf", decimals, nextafterl(value, INFINITY));
}

static void put_tokens(FILE *f, double count) {
    if (count >= 1e6 - 500) {
        put_fixed(f, count / 1e6, 1);
        putc('M', f);
    } else if (count >= 1000) {
        put_fixed(f, count / 1000, 0);
        putc('k', f);
    } else {
        fprintf(f, "%.15g", count);
    }
}

static void put_context_bar(FILE *f, double used, double total) {
    double percent = clamp(used / total * 100);
    int filled = round(percent / 100 * 16);
    fputs("\033[94mContext: [", f);
    for (int i = 0; i < 16; i++) fputs(i < filled ? "█" : "░", f);
    fputs("] ", f);
    put_tokens(f, used);
    putc('/', f);
    put_tokens(f, total);
    fputs(" (", f);
    put_fixed(f, percent, 0);
    fputs("%)\033[39m", f);
}

static int put_usage(FILE *f, const struct usage *u, int window, const char *separator) {
    static const char *const labels[] = {"\033[96m5h: ", "\033[95mWeekly: "};
    if (isnan(u->percent[window])) {
        if (!u->error) return 0;
        fprintf(f, "%s%.5s%s", separator, labels[window], error_text[u->error]);
    } else {
        fprintf(f, "%s%s", separator, labels[window]);
        put_fixed(f, clamp(u->percent[window]), 1);
        putc('%', f);
    }
    fputs("\033[39m", f);
    return 1;
}

static char *model_name(const cJSON *model) {
    const char *name = str(model);
    if (!name) name = str(J(model, "display_name"));
    if (!name) name = str(J(model, "id"));
    char *clean = sanitize(name ? name : ""), *paren = strchr(clean, '(');
    if (paren && clean[strlen(clean) - 1] == ')') {
        while (paren > clean && paren[-1] == ' ') paren--;
        *paren = 0;
    }
    return clean;
}

int main(void) {
    setlocale(LC_CTYPE, "C.UTF-8");
    char *input = slurp(stdin);
    if (!input || !input[strspn(input, " \t\r\n")]) {
        fputs("No input received\n", stderr);
        return 1;
    }
    cJSON *data = cJSON_Parse(input);
    if (!cJSON_IsObject(data)) {
        fputs("Invalid status JSON\n", stderr);
        return 1;
    }

    const cJSON *window = J(data, "context_window"), *current = J(window, "current_usage");
    const cJSON *limits = J(data, "rate_limits"), *workspace = J(data, "workspace");
    double total = num(J(window, "context_window_size"));
    double percent = positive(num(J(window, "used_percentage")));
    double used = positive(num(current));
    if (cJSON_IsObject(current))
        used = or_zero(num(J(current, "input_tokens"))) +
               or_zero(num(J(current, "cache_creation_input_tokens"))) +
               or_zero(num(J(current, "cache_read_input_tokens")));
    else if (isnan(used) && total > 0)
        used = percent / 100 * total;

    double responded_at = NAN, transcript_context = NAN;
    const char *transcript = str(J(data, "transcript_path"));
    if (transcript) scan_transcript(transcript, &responded_at, &transcript_context);
    if (isnan(used)) used = transcript_context;
    if (!(total > 0)) total = 200000;
    if (isnan(percent)) percent = used / total * 100;

    const char *dirs[] = {str(J(data, "cwd")), str(J(workspace, "current_dir")), str(J(workspace, "project_dir"))};
    const char *dir = NULL;
    for (int i = 0; i < 3 && !dir; i++)
        if (dirs[i] && dirs[i][strspn(dirs[i], " \t\r\n")]) dir = dirs[i];
    char *branch, *changes;
    git_status(dir, &branch, &changes);
    struct usage usage = get_usage(limits, responded_at);

    int width = terminal_width(), narrow = width > 0 && width <= 95;
    int columns = width <= 0 ? -1 : width > RESERVED_COLUMNS ? width - RESERVED_COLUMNS : 0;
    char *line, *right, *model = model_name(J(data, "model"));
    size_t size;

    const char *symbol = narrow && strcmp(branch, "no git") ? "" : "⎇ ";
    if (narrow) truncate_to(&branch, 14);
    if (asprintf(&right, "\033[93m%s%s\033[39m" SEPARATOR "%s", symbol, branch, changes) < 0)
        return 1;

    FILE *f = open_memstream(&line, &size);
    if (!f) return 1;
    if (*model) fprintf(f, "%s%s" SEPARATOR, narrow ? "" : "Model: ", model);
    if (narrow && !isnan(percent)) {
        fputs("\033[94m", f);
        put_fixed(f, clamp(percent), 1);
        fputs("%\033[39m", f);
    } else if (!narrow && !isnan(used)) {
        put_context_bar(f, used, total);
    }
    fflush(f);
    if (columns < 0) {
        fputs(SEPARATOR, f);
    } else {
        int gap = columns - visible_width(line) - visible_width(right);
        fprintf(f, "%*s", gap > 0 ? gap : 0, "");
    }
    fputs(right, f);
    fclose(f);
    print_line(line, columns);

    f = open_memstream(&line, &size);
    if (!f) return 1;
    int session = put_usage(f, &usage, SESSION, "");
    put_usage(f, &usage, WEEKLY, session ? SEPARATOR : "");
    fclose(f);
    print_line(line, columns);
    return 0;
}
