#include "../src/rules.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

typedef struct {
  const char *denied_for, *command;
} Case;

static const char RM[] = "rm target", KILL[] = "Killing by name", HUB[] = "herdr hub", CONVEX[] = "npx convex",
                  FLAKE[] = "flake ref", PROFILE[] = "nix profile installs", POLL[] = "polling loop", SEARCH[] = "Unscoped",
                  MERGE[] = "git merge is banned";

static const Case cases[] = {
    {RM, "rm -rf \"$X\""},
    {RM, "/bin/rm -rf \"$X\""},
    {RM, "env rm -rf $X"},
    {RM, "sudo -u bob rm -rf $X"},
    {RM, "A=1 rm $(cat list)"},
    {RM, "rm `cat list`"},
    {RM, "bash -c 'rm -rf $X'"},
    {RM, "bash -lc 'rm -rf $X'"},
    {RM, "ssh rose 'rm -rf $d'"},
    {RM, "ssh -p 22 rose bash <<'EOF'\nrm -rf $d\nEOF\n"},
    {RM, "echo \"$(rm $x)\""},
    {RM, "cat <<EOF\n$(rm $x)\nEOF\n"},
    {RM, "find . -name x -exec rm $d {} \\;"},
    {RM, "if true; then rm $x; fi"},
    {RM, "case $a in b) rm $x;; esac"},
    {RM, "f() { rm $x; }"},
    {NULL, "rm -rf /tmp/foo"},
    {NULL, "rm '$literal'"},
    {NULL, "echo 'done; rm $x by hand'"},
    {NULL, "cat <<'EOF'\nrm $x\nEOF\n"},
    {NULL, "echo hi # rm $x"},
    {NULL, "case rm in rm) echo $x;; esac"},
    {NULL, "git rm $x"},
    {KILL, "pkill foo"},
    {KILL, "/usr/bin/pkill foo"},
    {KILL, "true && killall foo"},
    {KILL, "ssh rose 'killall Simulator'"},
    {KILL, "kill -9 $(pgrep foo)"},
    {KILL, "pgrep foo | xargs kill"},
    {KILL, "pgrep foo | head -1 | xargs -r kill -9"},
    {NULL, "kill 1234"},
    {NULL, "pgrep foo; echo 1 | xargs kill"},
    {NULL, "git commit -m \"docs: explain why pkill is refused\""},
    {NULL, "rg -n pkill hooks/"},
    {NULL, "command -v pkill"},
    {HUB, "herdr server stop"},
    {HUB, "env -u HERDR_SESSION herdr --session x server stop"},
    {HUB, "systemctl --user restart herdr-hub.service"},
    {HUB, "tmux -L x kill-server"},
    {NULL, "systemctl --user status herdr-hub.service"},
    {CONVEX, "npx convex dev"},
    {CONVEX, "cd app && npx -y convex dev"},
    {NULL, "npx convexity"},
    {MERGE, "git merge feature"},
    {MERGE, "git merge --ff-only origin/main"},
    {MERGE, "git merge --continue"},
    {MERGE, "cd app && git -C sub -c merge.ff=false merge x"},
    {MERGE, "ssh rose 'git merge x'"},
    {MERGE, "direnv exec . git merge x"},
    {NULL, "direnv exec . git merge --abort"},
    {NULL, "direnv allow ."},
    {NULL, "git merge --abort"},
    {NULL, "git merge-base main HEAD"},
    {NULL, "git log --grep merge"},
    {NULL, "git commit -m 'git merge x'"},
    {FLAKE, "nix build path:.#foo"},
    {FLAKE, "nix eval --expr 'builtins.getFlake \"path:/x\"'"},
    {FLAKE, "nix build --impure --expr 'let f = builtins.getFlake (toString /x); in f'"},
    {FLAKE, "nix eval --impure --expr '(builtins.getFlake \"/x\").outPath'"},
    {FLAKE, "nix eval --impure --expr \"(builtins.getFlake \\\"$PWD\\\").outPath\""},
    {FLAKE, "nix eval --impure --expr 'builtins.getFlake \"${toString ./.}\"'"},
    {NULL, "nix eval --impure --expr 'builtins.getFlake \"git+file:///x\"'"},
    {NULL, "nix eval --impure --expr 'builtins.getFlake \"git+file://${toString ./.}\"'"},
    {NULL, "nix eval --expr 'builtins.getFlake \"/nix/store/x-source\"'"},
    {NULL, "nix eval --expr 'builtins.getFlake \"github:NixOS/nixpkgs\"'"},
    {NULL, "nix build .#foo"},
    {NULL, "echo 'nix build path:.'"},
    {PROFILE, "nix profile install nixpkgs#jq"},
    {PROFILE, "nix --extra-experimental-features 'nix-command flakes' profile add .#x"},
    {PROFILE, "sudo nix profile --verbose upgrade --all"},
    {PROFILE, "ssh rose 'nix profile remove chi'"},
    {PROFILE, "nix develop -c nix profile rollback"},
    {NULL, "nix profile list"},
    {NULL, "nix profile wipe-history --older-than 7d"},
    {NULL, "nix run nixpkgs#foo -- profile add x"},
    {NULL, "nix develop -c foo profile add x"},
    {NULL, "echo 'nix profile install x'"},
    {POLL, "until curl -s x; do sleep 1; done"},
    {POLL, "while true\ndo\n  sleep 5\ndone"},
    {POLL, "for i in $(seq 50); do test -f x || sleep 1; done"},
    {POLL, "bash -c 'while :; do sleep 1; done'"},
    {NULL, "jq . x | while read t; do echo $t; done; sleep 2"},
    {NULL, "for i in 1 2; do sleep 1; done"},
    {NULL, "echo \"wait while the build runs, then sleep 5\""},
    {NULL, "rg 'while true|sleep [0-9]' src"},
    {SEARCH, "rg foo ~/.config"},
    {SEARCH, "rg \"a|b\" ~/.config"},
    {SEARCH, "rg foo $HOME/.config/"},
    {SEARCH, "rg foo \"${HOME}\""},
    {SEARCH, "rg -e foo /"},
    {SEARCH, "grep -rn foo ~"},
    {SEARCH, "cd ~ && rg foo"},
    {SEARCH, "cd ~/.config/nvim/.. && rg foo"},
    {SEARCH, "find ~ -name x -exec cat {} +"},
    {NULL, "(cd ~); rg foo"},
    {NULL, "rg / src"},
    {NULL, "rg foo ~/.config/nvim"},
    {NULL, "rg foo ~/.repo"},
    {NULL, "cat /proc/mounts | grep ' /home '"},
    {NULL, "cd ~ && cat x | rg foo"},
    {NULL, "cd ~ && grep foo file"},
    {NULL, "find ~ -maxdepth 1 -name x"},
    {NULL, "ssh rose 'rg foo ~/.config'"},
    {NULL, "rg -n '\"/(login|signup' crates/x"},
    {NULL, "echo 'unterminated"},
    {NULL, "echo $(( 1 << 2 )) ${x:-$(date"},
};

static const Case discards[] = {
    {"/r", "git checkout HEAD -- src"},
    {"/r", "git checkout -- a.c 2>&1"},
    {"/r", "git checkout HEAD~1 a.c"},
    {"/r", "git checkout '*.c'"},
    {"/r", "git checkout -qf main"},
    {"/r", "git restore a.c"},
    {"/r", "git restore -SW a.c"},
    {"/r", "git restore --staged --worktree a.c"},
    {"/r", "git restore -sSTABLE a.c"},
    {"/r", "git reset -q --hard HEAD~1"},
    {"/r", "git switch --discard-changes main"},
    {"/r/sub", "git -c x.y=z -C sub checkout -- a.c"},
    {"/r/sub", "cd sub && rtk git checkout -- a.c"},
    {"/r", "cd \"$(git rev-parse --show-toplevel)\" && git checkout -- a.c"},
    {"/r", "bash -c 'git reset --hard'"},
    {"/r", "git diff --name-only | xargs git checkout --"},
    {"/r", "rtk proxy git checkout -- a.c"},
    {NULL, "git checkout main 2>/dev/null"},
    {NULL, "cd $d && git checkout -q v0.10.0"},
    {NULL, "git checkout -q --detach $rev"},
    {NULL, "git checkout -b fix origin/main"},
    {NULL, "git checkout -B fix origin/main"},
    {NULL, "git restore --staged a.c"},
    {NULL, "git restore -S a.c"},
    {NULL, "git reset HEAD a.c"},
    {NULL, "git reset --soft HEAD~1"},
    {NULL, "git switch main"},
    {NULL, "git commit -m 'git checkout -- a.c'"},
    {NULL, "ssh rose 'git reset --hard'"},
};

static int failures;

static void expect(const char *what, const char *got, const char *want) {
  if (want ? got && strstr(got, want) : !got) return;
  printf("FAIL %s\n  want %s\n  got  %s\n", what, want ? want : "pass", got ? got : "pass");
  failures++;
}

static void make(const char *dir) {
  if (mkdir(dir, 0700)) perror(dir), exit(1);
}

int main(void) {
  char home[] = "/tmp/agent-guard-XXXXXX", cwd[] = "/nonexistent/project", with_slash[sizeof home + 1];
  if (!mkdtemp(home) || chdir(home)) return 1;
  make(".config"), make(".config/nvim"), make(".repo"), make(".repo/.git");
  snprintf(with_slash, sizeof with_slash, "%s/", home);
  setenv("HOME", with_slash, 1);

  Policy claude = {.claude = true}, background = {.claude = true, .background = true}, codex = {0};
  for (size_t i = 0; i < sizeof cases / sizeof *cases; i++)
    expect(cases[i].command, check_command(cases[i].command, cwd, claude), cases[i].denied_for);
  expect("rg in home", check_command("rg foo", home, claude), SEARCH);
  expect("Grep in home", check_search(NULL, home), SEARCH);
  expect("Grep in a subdirectory", check_search("~/.config/nvim", home), NULL);
  expect("background loop", check_command("while :; do sleep 1; done", cwd, background), NULL);
  expect("codex rm", check_command("rm $x", cwd, codex), NULL);
  expect("codex pkill", check_command("pkill x", cwd, codex), KILL);

  char repo[] = "/r";
  for (size_t i = 0; i < sizeof discards / sizeof *discards; i++) {
    expect(discards[i].command, check_command(discards[i].command, repo, codex), NULL);
    Paths dirs = check_discards();
    const char *want = discards[i].denied_for, *got = dirs.n ? dirs.v[0] : NULL;
    if (dirs.n > 1 || (want ? !got || strcmp(got, want) : got != NULL)) {
      printf("FAIL %s\n  want snapshot of %s\n  got  %s\n", discards[i].command, want ? want : "nothing", got ? got : "nothing");
      failures++;
    }
  }
  check_command("git checkout .config", home, codex);
  if (check_discards().n != 1) puts("FAIL checkout of an existing path"), failures++;
  check_command("git checkout -- a; git restore b; cd sub && git restore c", repo, codex);
  if (check_discards().n != 2) puts("FAIL two directories in one command"), failures++;

  char *deep = calloc(1, 400001);
  for (int i = 0; deep && i < 200000; i++) memcpy(deep + 2 * i, "$(", 2);
  expect("deep nesting", deep ? check_command(deep, cwd, claude) : "no memory", NULL);

  rmdir(".repo/.git"), rmdir(".repo"), rmdir(".config/nvim"), rmdir(".config"), rmdir(home);
  if (!failures) puts("ok");
  return failures != 0;
}
