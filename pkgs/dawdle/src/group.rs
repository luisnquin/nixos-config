use std::iter::Peekable;

const OPERATORS: &str = ";&|()";
const NOISE: &[&str] = &[
    "cd", "echo", "printf", "export", "set", "unset", "source", ".", "true", ":", "mkdir", "test",
    "[", "[[", "for", "case", "select", "done", "fi", "esac", "}", "exit", "wait",
];
const PREFIXES: &[&str] = &[
    "rtk", "sudo", "env", "timeout", "nohup", "command", "exec", "time", "do", "then", "else",
    "if", "elif", "while", "until", "!", "{",
];
const SUBCOMMANDS: &[&str] = &[
    "bun",
    "cargo",
    "docker",
    "encore",
    "gh",
    "git",
    "go",
    "herdr",
    "home-manager",
    "just",
    "nix",
    "npm",
    "pnpm",
    "systemctl",
    "uv",
    "yarn",
];
const SHOWN: usize = 3;

pub fn of(tool: &str, command: Option<&str>) -> String {
    let Some(command) = command.filter(|_| tool == "Bash") else {
        return tool.trim_start_matches("mcp__").to_owned();
    };
    let mut names: Vec<String> = Vec::new();
    for name in segments(command).iter().filter_map(|words| name(words)) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    match names.len() {
        0 => "shell".to_owned(),
        n if n > SHOWN => format!("{} +{}", names[..SHOWN].join(" + "), n - SHOWN),
        _ => names.join(" + "),
    }
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(key, _)| {
        !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn is_plain(word: &str) -> bool {
    word.len() <= 32
        && word.starts_with(|c: char| c.is_ascii_alphabetic())
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

fn name(words: &[String]) -> Option<String> {
    let mut words = words.iter().map(String::as_str);
    let mut prefixed = false;
    let program = loop {
        let word = words.next()?;
        if prefixed && word == "-u" {
            words.next();
        } else if PREFIXES.contains(&word) {
            prefixed = true;
        } else if !is_assignment(word)
            && !(prefixed && word.starts_with(|c: char| c == '-' || c.is_ascii_digit()))
        {
            break word;
        }
    };
    if NOISE.contains(&program) || program.starts_with(['<', '>']) {
        return None;
    }
    let program = program.rsplit('/').next().filter(|p| is_plain(p))?;
    let sub = words.find(|w| is_subcommand(w));
    match sub.filter(|_| SUBCOMMANDS.contains(&program)) {
        Some(sub) => Some(format!("{program} {sub}")),
        None => Some(program.to_owned()),
    }
}

fn is_subcommand(word: &str) -> bool {
    is_plain(word) && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
}

type Chars<'a> = Peekable<std::str::Chars<'a>>;

fn quoted(chars: &mut Chars, quote: char, word: &mut String) {
    while let Some(c) = chars.next() {
        word.push(c);
        if c == quote {
            return;
        }
        if c == '\\' && quote != '\'' {
            word.extend(chars.next());
        }
    }
}

fn enclosed(chars: &mut Chars, opener: char, word: &mut String) {
    if opener == '(' {
        nested(chars, word);
    } else if "'\"`".contains(opener) {
        quoted(chars, opener, word);
    } else if opener == '\\' {
        word.extend(chars.next());
    }
}

fn nested(chars: &mut Chars, word: &mut String) {
    while let Some(c) = chars.next() {
        word.push(c);
        if c == ')' {
            return;
        }
        enclosed(chars, c, word);
    }
}

fn read_word(chars: &mut Chars) -> String {
    let mut word = String::new();
    while let Some(&c) = chars.peek() {
        let redirects = c == '&' && word.ends_with('>');
        let opens = c == '(' && !word.is_empty();
        if c.is_whitespace() || (OPERATORS.contains(c) && !redirects && !opens) {
            break;
        }
        chars.next();
        if c == '\\' && chars.next_if_eq(&'\n').is_some() {
            continue;
        }
        word.push(c);
        enclosed(chars, c, &mut word);
    }
    word
}

fn skip_blanks(chars: &mut Chars) {
    while let Some(c) = chars.next_if(|&c| c == '#' || (c.is_whitespace() && c != '\n')) {
        if c == '#' {
            while chars.next_if(|&c| c != '\n').is_some() {}
        }
    }
}

/// Pipeline tails are dropped, as is everything from the first `<<`: a heredoc body is data.
fn segments(script: &str) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new()];
    let mut chars = script.chars().peekable();

    loop {
        skip_blanks(&mut chars);
        let Some(op) = chars.next_if(|&c| c == '\n' || OPERATORS.contains(c)) else {
            let word = read_word(&mut chars);
            if word.contains("<<") || (word.is_empty() && chars.peek().is_none()) {
                return out;
            }
            out.last_mut().expect("starts with one").push(word);
            continue;
        };
        let doubled = chars.next_if_eq(&op).is_some();
        if op == '|' && !doubled {
            skip_pipeline(&mut chars);
        }
        out.push(Vec::new());
    }
}

fn skip_pipeline(chars: &mut Chars) {
    loop {
        skip_blanks(chars);
        let Some(&c) = chars.peek() else { return };
        if c == '\n' || c == ';' || c == ')' {
            return;
        }
        if chars.next_if(|&c| OPERATORS.contains(c)).is_some() {
            if chars.next_if_eq(&c).is_some() {
                return;
            }
        } else if read_word(chars).contains("<<") {
            chars.by_ref().for_each(drop);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::of;

    #[test]
    fn commands_are_named_without_their_arguments() {
        for (command, want) in [
            ("git status --short", "git status"),
            ("cd /x && rtk git -C /repo log | head -3", "git log"),
            ("timeout 600 nix build .#phone 2>&1 | tail", "nix build"),
            ("nix eval .#x; cargo test -q", "nix eval + cargo test"),
            ("/run/current-system/sw/bin/rg -n foo", "rg"),
            ("for f in a b; do jq . $f; done", "jq"),
            ("rg a || rg b", "rg"),
            ("# note; rm\nls", "ls"),
            ("a; b; c; d; e", "a + b + c +2"),
            ("cat > f <<'EOF'\nhunter2 x\nEOF", "cat"),
            ("cat<<EOF\nhunter2\nEOF", "shell"),
            ("make &> /dev/null; make 2>&1", "make"),
            ("git \\\n  status", "git status"),
            ("(cd /x && ls)", "ls"),
            ("env -u TMUX -u X A=1 herdr pane list", "herdr pane"),
            ("a | b | c && d; e | f\ng", "a + d + e +1"),
            ("a | tee f <<X\nhunter2\nX", "a"),
            ("cd /x", "shell"),
        ] {
            assert_eq!(of("Bash", Some(command)), want, "{command}");
        }
    }

    #[test]
    fn secrets_never_reach_the_name() {
        for command in [
            "TOKEN=hunter2 curl https://x",
            "TOKEN=\"a hunter2 b; hunter2\" curl -H 'X: hunter2'",
            "T=$(printf 'x hunter2' | tr a b; hunter2) curl x",
            "curl \"a\\\" ; hunter2 \" x",
            "printf '%s\\n' hunter2 | curl x; curl y",
        ] {
            assert_eq!(of("Bash", Some(command)), "curl", "{command}");
        }
    }

    #[test]
    fn other_tools_keep_their_name() {
        assert_eq!(of("Read", None), "Read");
        assert_eq!(of("mcp__linear__get_issue", None), "linear__get_issue");
    }
}
