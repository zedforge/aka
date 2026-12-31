//! Checks that keep an alias from breaking the shell or doing something nasty.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::model::{Shell, State};

const MAX_NAME_LEN: usize = 64;

/// Names an alias can't take. Shell keywords, plus the commands aka's own
/// shell hook runs: bash and zsh expand aliases while reading a function, so
/// aliasing `.` or `command` would break the hook and every reload after it.
const RESERVED: &[&str] = &[
    // aka and the commands its hook relies on
    "aka",
    ".",
    "source",
    "command",
    "builtin",
    "printf",
    "read",
    "local",
    "return",
    "unalias",
    "unset",
    "unfunction",
    "complete",
    "compdef",
    "eval",
    "exec",
    // shell keywords
    "if",
    "then",
    "else",
    "elif",
    "fi",
    "for",
    "while",
    "until",
    "do",
    "done",
    "case",
    "esac",
    "in",
    "function",
    "select",
    "time",
    "coproc",
    "begin",
    "end",
    "switch",
    "not",
    "and",
    "or",
    "foreach",
    "repeat",
    "break",
    "continue",
    "exit",
    "set",
    "alias",
];

/// Builtins in bash, zsh, fish or PowerShell that an alias would quietly override.
const BUILTINS: &[&str] = &[
    "cd",
    "echo",
    "export",
    "pwd",
    "read",
    "test",
    "true",
    "false",
    "type",
    "command",
    "builtin",
    "declare",
    "typeset",
    "history",
    "jobs",
    "fg",
    "bg",
    "kill",
    "wait",
    "trap",
    "umask",
    "ulimit",
    "shift",
    "printf",
    "hash",
    "help",
    "let",
    "pushd",
    "popd",
    "dirs",
    "bind",
    "complete",
    "compgen",
    "shopt",
    "enable",
    "logout",
    "readonly",
    "times",
    "getopts",
    "disown",
    "suspend",
    "whence",
    "where",
    "which",
    "functions",
    "autoload",
    "bindkey",
    "emulate",
    "setopt",
    "unsetopt",
    "abbr",
    "contains",
    "count",
    "math",
    "string",
    "status",
    "commandline",
    "cls",
    "clear",
    "dir",
    "del",
    "copy",
    "move",
    "ren",
    "start",
];

pub fn validate_name(name: &str) -> Result<()> {
    if name.is_empty() {
        bail!("an alias name can't be empty");
    }
    if name.len() > MAX_NAME_LEN {
        bail!("`{name}` is too long (the limit is {MAX_NAME_LEN} characters)");
    }
    if name.starts_with('-') {
        bail!("`{name}` can't start with a dash, it would look like an option");
    }
    if let Some(bad) = name
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
    {
        let shown = if bad.is_whitespace() {
            "a space".to_string()
        } else {
            format!("`{bad}`")
        };
        bail!("`{name}` contains {shown}. Use letters, numbers, `_`, `-` or `.`");
    }
    if name.chars().all(|c| c.is_ascii_digit()) {
        bail!("`{name}` is only digits, which shells don't allow as a name");
    }
    if RESERVED.contains(&name) {
        bail!("`{name}` is reserved: it's a shell keyword or a command aka's shell hook needs");
    }
    Ok(())
}

pub fn validate_tag(tag: &str) -> Result<()> {
    if tag.is_empty() || tag.len() > 32 {
        bail!("a tag needs 1 to 32 characters");
    }
    if !tag
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        bail!("`{tag}` isn't a valid tag. Use lowercase letters, numbers, `-` or `_`");
    }
    Ok(())
}

pub fn validate_command(command: &str) -> Result<()> {
    if command.trim().is_empty() {
        bail!("the command can't be empty");
    }
    if command.contains('\n') || command.contains('\r') {
        bail!("the command has to fit on one line (join multiple steps with `&&` or `;`)");
    }
    // Backslashes mean different things in PowerShell (`cd C:\\`), so only refuse
    // what no shell can read. The init files leave out the rest shell by shell.
    if let (Some(problem), Some(_)) = (unfinished(command, true), unfinished(command, false)) {
        bail!("the command has {problem}, so a shell couldn't run it");
    }
    Ok(())
}

/// Why an entry of aliases.toml can't go into `shell`'s init file. Files edited
/// by hand or synced from elsewhere skip the checks in `aka add`, and one bad
/// entry must never stop the others from loading.
pub fn unloadable(name: &str, command: &str, shell: Shell) -> Option<String> {
    if let Err(e) = validate_name(name).and_then(|()| validate_command(command)) {
        return Some(format!("{e:#}"));
    }
    unfinished(command, shell != Shell::Powershell)
        .map(|problem| format!("the command has {problem}, so {shell} can't read it"))
}

/// Finds a quote or bracket that's never closed, or an operator with nothing
/// after it. `posix` says whether a backslash escapes the next character.
fn unfinished(command: &str, posix: bool) -> Option<&'static str> {
    let mut open: Vec<char> = Vec::new();
    let mut chars = command.chars().peekable();
    let mut word_start = true;
    while let Some(c) = chars.next() {
        let starts_word =
            std::mem::replace(&mut word_start, c.is_whitespace() || ";&|(".contains(c));
        match c {
            '\'' => loop {
                match chars.next() {
                    None => return Some("a `'` that's never closed"),
                    Some('\'') => break,
                    Some(_) => {}
                }
            },
            '"' => loop {
                match chars.next() {
                    None => return Some("a `\"` that's never closed"),
                    Some('"') => break,
                    Some('\\') if posix => {
                        chars.next();
                    }
                    Some('`') if !posix => {
                        chars.next();
                    }
                    Some(_) => {}
                }
            },
            '\\' if posix => {
                if chars.next().is_none() {
                    return Some("a `\\` at the end");
                }
            }
            '`' if !posix => {
                chars.next();
            }
            '#' if starts_word => break,
            '(' => open.push(')'),
            ')' if open.last() == Some(&')') => {
                open.pop();
            }
            _ => {}
        }
    }
    if !open.is_empty() {
        return Some("a `(` that's never closed");
    }
    let end = command.trim_end();
    if end.ends_with("&&") || end.ends_with('|') {
        return Some("nothing after its last `&&` or `|`");
    }
    None
}

/// Commands every Unix system has. Checked by name, so the answer doesn't
/// depend on the PATH aka happened to be started with.
const STANDARD: &[&str] = &[
    "awk", "cat", "chmod", "chown", "cp", "cut", "date", "df", "diff", "du", "egrep", "env",
    "fgrep", "find", "grep", "head", "less", "ln", "ls", "man", "mkdir", "more", "mv", "ps", "rm",
    "rmdir", "sed", "sort", "tail", "tar", "tee", "touch", "tr", "uniq", "vi", "wc", "xargs",
];

/// True when `name` is already a command, so whatever isn't you (an AI agent
/// using a copy of your shell) expects the original behind it.
pub fn is_real_command(name: &str) -> bool {
    STANDARD.contains(&name) || shadows(name).is_some()
}

/// What an alias named `name` would hide, if anything.
pub enum Shadow {
    Builtin,
    Program(PathBuf),
}

impl std::fmt::Display for Shadow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Shadow::Builtin => f.write_str("a shell builtin"),
            Shadow::Program(path) => write!(f, "the program at {}", path.display()),
        }
    }
}

pub fn shadows(name: &str) -> Option<Shadow> {
    if BUILTINS.contains(&name) {
        return Some(Shadow::Builtin);
    }
    which::which(name).ok().map(Shadow::Program)
}

/// True when the alias just adds options to the command it's named after, like `ls='ls -G'`.
/// Hiding the original is the whole point there, so it isn't worth a warning.
pub fn is_wrapper(name: &str, command: &str) -> bool {
    first_words(command).iter().any(|w| w == name)
}

/// Splits a command into its steps (`a && b | c`) and each step into words,
/// with quotes removed. Good enough to judge a command, not to run it.
fn steps(command: &str) -> Vec<Vec<String>> {
    let mut steps = vec![Vec::new()];
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = command.chars().peekable();
    let end_word = |word: &mut String, in_word: &mut bool, steps: &mut Vec<Vec<String>>| {
        if std::mem::take(in_word) {
            steps.last_mut().unwrap().push(std::mem::take(word));
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                in_word = true;
                while let Some(q) = chars.next() {
                    if q == c {
                        break;
                    }
                    if q == '\\' && c == '"' && matches!(chars.peek(), Some('"' | '\\')) {
                        word.extend(chars.next());
                    } else {
                        word.push(q);
                    }
                }
            }
            // An escaped character is itself: `\rm` still runs rm.
            '\\' if chars.peek().is_some_and(|n| !n.is_whitespace()) => {
                in_word = true;
                word.extend(chars.next());
            }
            // `2>&1` and `&>` are redirections, not the end of a step.
            '&' if word.ends_with('>') || chars.peek() == Some(&'>') => word.push(c),
            '|' | '&' | ';' | '(' | ')' | '{' | '}' | '\n' | '`' => {
                // `{}` is a placeholder for find and xargs
                if c == '{' && chars.peek() == Some(&'}') {
                    chars.next();
                    in_word = true;
                    word.push_str("{}");
                    continue;
                }
                end_word(&mut word, &mut in_word, &mut steps);
                if !steps.last().unwrap().is_empty() {
                    steps.push(Vec::new());
                }
            }
            c if c.is_whitespace() => end_word(&mut word, &mut in_word, &mut steps),
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    end_word(&mut word, &mut in_word, &mut steps);
    steps.retain(|s| !s.is_empty());
    steps
}

const ADMIN: &str = "runs with admin rights";

/// Reasons a command looks destructive. Empty when it looks fine. It reads the
/// text only, so a script or an unusual spelling can still get past it.
pub fn danger(command: &str) -> Vec<&'static str> {
    let mut reasons = Vec::new();
    collect_danger(command, &mut reasons, 0, false);
    reasons
}

/// Like [`danger`], for commands an AI agent is about to run. Agents clear
/// build output all day, so deleting only that is fine, and so is sudo by
/// itself (it asks for a password anyway).
pub fn agent_danger(command: &str) -> Vec<&'static str> {
    let mut reasons = Vec::new();
    collect_danger(command, &mut reasons, 0, true);
    reasons.retain(|r| *r != ADMIN);
    reasons
}

fn collect_danger(command: &str, reasons: &mut Vec<&'static str>, depth: usize, agent: bool) {
    let mut add = |reason| {
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    };
    let squashed = command
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if squashed.replace(' ', "").contains(":(){") {
        add("looks like a fork bomb");
    }
    if squashed.contains("of=/dev/") && !squashed.contains("of=/dev/null")
        || squashed.contains("> /dev/sd")
        || squashed.contains("> /dev/disk")
    {
        add("can overwrite a disk");
    }
    for sql in [
        "drop table",
        "drop database",
        "drop schema",
        "truncate table",
    ] {
        if squashed.contains(sql) {
            add("deletes database data");
        }
    }

    let mut nested = Vec::new();
    for (i, words) in steps(command).iter().enumerate() {
        // Skip `VAR=value`, sudo and friends to reach the program itself.
        let mut at = 0;
        while let Some(w) = words.get(at) {
            match w.as_str() {
                "sudo" | "doas" => add(ADMIN),
                "command" | "exec" | "builtin" | "nohup" | "time" | "env" | "xargs" => {}
                w if is_assignment(w) => {}
                w if at > 0 && w.starts_with('-') => {}
                _ => break,
            }
            at += 1;
        }
        let Some(program) = words.get(at) else {
            continue;
        };
        let program = program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .to_lowercase();
        let program = program.strip_suffix(".exe").unwrap_or(&program);
        let args: Vec<&str> = words[at + 1..].iter().map(String::as_str).collect();
        let has = |flag: &str| args.contains(&flag);
        let short = |flag: char| {
            args.iter()
                .any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains(flag))
        };
        // Everything that isn't an option: subcommands and targets.
        let plain: Vec<&str> = args
            .iter()
            .copied()
            .filter(|a| !a.starts_with('-'))
            .collect();
        let sub = |n: usize| plain.get(n).copied().unwrap_or("");

        match program {
            "sh" | "bash" | "zsh" | "fish" | "dash" | "pwsh" | "powershell" => {
                match args.iter().position(|a| {
                    a.eq_ignore_ascii_case("-command")
                        || (a.starts_with('-') && !a.starts_with("--") && a.ends_with('c'))
                }) {
                    Some(c) => nested.extend(args.get(c + 1).map(|s| s.to_string())),
                    None if i > 0 && plain.is_empty() && command.contains('|') => {
                        add("pipes text straight into a shell");
                    }
                    None => {}
                }
            }
            "iex" | "invoke-expression" => add("pipes text straight into a shell"),
            "eval" => nested.push(args.join(" ")),
            "rm" => {
                let recursive = short('r') || short('R') || has("--recursive");
                let force = short('f') || has("--force");
                if recursive && force && !(agent && only_build_output(&plain)) {
                    add("deletes files recursively without asking");
                }
            }
            "remove-item" | "ri" => {
                let flag = |name: &str| args.iter().any(|a| a.to_lowercase().starts_with(name));
                if flag("-r") && flag("-fo") {
                    add("deletes files recursively without asking");
                }
            }
            "find" | "fd" => {
                let runs_rm = args.windows(2).any(|w| {
                    matches!(w[0], "-exec" | "-execdir" | "-ok" | "-x" | "-X")
                        && w[1].rsplit('/').next() == Some("rm")
                });
                if has("-delete") || runs_rm {
                    add("deletes every file it finds");
                }
            }
            "chmod" if (short('R') || has("--recursive")) && plain.contains(&"777") => {
                add("makes files writable by everyone");
            }
            "shred" | "wipefs" => add("can overwrite a disk"),
            p if p.starts_with("mkfs") => add("can overwrite a disk"),
            "git" => {
                // `git -C dir push`: some global options carry a value.
                let mut rest = args.iter().copied();
                let mut action = "";
                while let Some(a) = rest.next() {
                    match a {
                        "-C" | "-c" | "--git-dir" | "--work-tree" => {
                            rest.next();
                        }
                        a if a.starts_with('-') => {}
                        a => {
                            action = a;
                            break;
                        }
                    }
                }
                let rest: Vec<&str> = rest.collect();
                let short = |flag: char| {
                    rest.iter()
                        .any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains(flag))
                };
                match action {
                    "push"
                        if short('f')
                            || rest.contains(&"--force")
                            || rest.contains(&"--mirror")
                            || rest.iter().any(|a| a.starts_with('+')) =>
                    {
                        add("force-pushes over remote history");
                    }
                    "reset" if rest.contains(&"--hard") => add("throws away uncommitted work"),
                    "clean" if short('f') || rest.contains(&"--force") => {
                        add("throws away uncommitted work");
                    }
                    "checkout" | "restore" if rest.contains(&".") => {
                        add("throws away uncommitted work");
                    }
                    "stash" if matches!(rest.first(), Some(&("clear" | "drop"))) => {
                        add("throws away uncommitted work");
                    }
                    _ => {}
                }
            }
            "terraform" | "tofu" | "terragrunt" | "pulumi" | "cdk" => {
                if plain.contains(&"destroy") || has("-destroy") {
                    add("destroys infrastructure");
                } else if has("-auto-approve") || has("--auto-approve") {
                    add("changes infrastructure without asking");
                }
            }
            "kubectl" | "oc" if plain.contains(&"delete") => add("deletes cluster resources"),
            "helm" if matches!(sub(0), "uninstall" | "delete") => add("deletes cluster resources"),
            "docker" | "podman"
                if (plain.contains(&"prune") && (has("-a") || has("--volumes")))
                    || (sub(0) == "volume" && matches!(sub(1), "rm" | "prune")) =>
            {
                add("deletes container data");
            }
            "aws" | "gcloud" | "az" => {
                if (sub(0) == "s3" && (sub(1) == "rb" || (sub(1) == "rm" && has("--recursive"))))
                    || plain.iter().take(5).any(|a| {
                        *a == "delete" || a.starts_with("delete-") || a.starts_with("terminate-")
                    })
                {
                    add("deletes cloud resources");
                }
            }
            "gh" if sub(1) == "delete" => add("deletes something on GitHub"),
            "dropdb" => add("deletes database data"),
            _ => {}
        }
        if args.windows(2).any(|w| w == ["migrate", "reset"])
            || has("--force-reset")
            || args
                .iter()
                .chain([&program])
                .any(|a| *a == "db:drop" || *a == "db:reset")
        {
            add("deletes database data");
        }
    }
    if depth < 3 {
        for inner in nested {
            collect_danger(&inner, reasons, depth + 1, agent);
        }
    }
}

/// True when every target is a folder inside the project that a build recreates.
fn only_build_output(targets: &[&str]) -> bool {
    const REBUILT: &[&str] = &[
        "node_modules",
        "dist",
        "build",
        "out",
        "target",
        "coverage",
        ".next",
        ".nuxt",
        ".turbo",
        ".cache",
        ".parcel-cache",
        ".pytest_cache",
        "__pycache__",
    ];
    !targets.is_empty()
        && targets.iter().all(|t| {
            let t = t.trim_end_matches('/');
            !t.starts_with(['/', '~', '$'])
                && !t.split('/').any(|part| part == "..")
                && REBUILT.contains(&t.rsplit('/').next().unwrap_or(""))
        })
}

/// Spots a password, key or token written straight into a command. `$TOKEN`
/// and `$(pass show x)` are fine, since the secret itself isn't in the text.
pub fn holds_secret(text: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "sk-",
        "sk_live_",
        "rk_live_",
        "ghp_",
        "gho_",
        "ghs_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "AKIA",
        "npm_",
        "hf_",
        "AIza",
    ];
    const LABELS: &[&str] = &[
        "password",
        "passwd",
        "secret",
        "token",
        "apikey",
        "api_key",
        "api-key",
        "access_key",
        "private_key",
    ];
    let literal = |v: &str| v.len() >= 4 && !v.starts_with(['$', '<', '{', '%', '`', '(']);
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ','))
        .filter(|w| !w.is_empty())
        .collect();
    for (i, word) in words.iter().enumerate() {
        let next = words.get(i + 1).copied().unwrap_or("");
        if word.eq_ignore_ascii_case("bearer") || word.eq_ignore_ascii_case("basic") {
            let after_header = i > 0 && words[i - 1].to_lowercase().contains("authorization");
            if after_header && literal(next) {
                return true;
            }
        }
        // password=x, --token=x, api-key: x, --password x
        let (label, value) = match word.split_once(['=', ':']) {
            Some((l, "")) => (l, next),
            Some((l, v)) => (l, v),
            None if word.starts_with("--") => (*word, next),
            None => ("", ""),
        };
        let label = label.to_lowercase();
        if LABELS.iter().any(|l| label.ends_with(l)) && literal(value) && !value.starts_with('-') {
            return true;
        }
        // https://user:password@host
        if let Some((_, rest)) = word.split_once("://")
            && let Some((login, _)) = rest.split('/').next().unwrap_or("").rsplit_once('@')
            && login.split_once(':').is_some_and(|(_, p)| literal(p))
        {
            return true;
        }
        for part in word.split(['=', ':', '/', '@', '?', '&', ';']) {
            if PREFIXES
                .iter()
                .any(|p| part.strip_prefix(p).is_some_and(|rest| rest.len() >= 12))
            {
                return true;
            }
            // Long random text is usually a key, unless it's a checksum.
            if part.len() >= 32
                && !word.contains("sha256:")
                && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && part.chars().any(|c| c.is_ascii_digit())
                && part.chars().any(|c| c.is_ascii_alphabetic())
            {
                return true;
            }
        }
    }
    false
}

/// Shells where `command` probably won't work, with the reason. Commands are
/// passed to each shell as written, so bash/zsh syntax breaks in PowerShell
/// and PowerShell syntax breaks everywhere else. These are hints, not proof.
pub fn syntax_issues(command: &str) -> Vec<(Shell, &'static str)> {
    // Argument placeholders get translated for each shell, so they don't count.
    let command = &crate::args::without_placeholders(command);
    let mut issues = Vec::new();
    let words: Vec<&str> = command.split_whitespace().collect();
    let heads = heads(command, false);
    let has = |s: &str| command.contains(s);

    let posix_reason = if heads.iter().any(|w| {
        matches!(
            w.as_str(),
            "export" | "unset" | "source" | "[" | "[[" | "test"
        )
    }) {
        Some("uses bash/zsh builtins like `export` or `[[`")
    } else if words.first().is_some_and(|w| is_assignment(w)) {
        Some("sets a variable with `NAME=value command`")
    } else if has("/dev/null") {
        Some("redirects to /dev/null")
    } else if has("${") || has_posix_variable(command) {
        Some("uses bash-style variables like $USER or ${NAME}")
    } else if has("`") {
        Some("uses backticks")
    } else {
        None
    };
    if let Some(reason) = posix_reason {
        issues.push((Shell::Powershell, reason));
    }
    if has("[[") || has("`") || has("${") {
        issues.push((Shell::Fish, "uses bash/zsh syntax fish doesn't have"));
    }

    // Windows PowerShell maps these names to its own cmdlets, which don't take
    // Unix flags like `ls -la`.
    if let [first, flag, ..] = words.as_slice()
        && WINDOWS_PS_ALIASES.contains(first)
        && flag.starts_with('-')
        && !flag.starts_with("--")
        && flag.len() > 2
    {
        issues.push((
            Shell::Powershell,
            "passes Unix flags to a command PowerShell replaces on Windows",
        ));
    }

    let powershell_only = has("$env:")
        || heads.iter().any(|w| is_cmdlet(w))
        || words.iter().any(|w| w.eq_ignore_ascii_case("-ErrorAction"));
    if powershell_only {
        for shell in [Shell::Bash, Shell::Zsh, Shell::Fish] {
            issues.push((shell, "uses PowerShell syntax"));
        }
    }
    issues.dedup_by(|a, b| a.0 == b.0);
    issues
}

const WINDOWS_PS_ALIASES: &[&str] = &[
    "ls", "rm", "cp", "mv", "cat", "ps", "kill", "sort", "sleep", "curl", "wget", "man", "mount",
];

/// `$USER`, `$PATH` and friends. PowerShell spells these `$env:USER`, but has
/// its own `$HOME`, `$PWD` and `$true`/`$false`/`$null`.
fn has_posix_variable(command: &str) -> bool {
    command.match_indices('$').any(|(i, _)| {
        let name: String = command[i + 1..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        name.len() > 1
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
            && !matches!(
                name.as_str(),
                "HOME" | "PWD" | "HOST" | "PROFILE" | "PSHOME"
            )
    })
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(var, _)| {
        !var.is_empty() && var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// PowerShell's Verb-Noun command names, like `Get-ChildItem`.
fn is_cmdlet(word: &str) -> bool {
    const VERBS: &[&str] = &[
        "Get", "Set", "New", "Remove", "Add", "Clear", "Invoke", "Start", "Stop", "Select",
        "Where", "ForEach", "Out", "Write", "Test", "Copy", "Move", "Import", "Export", "Enter",
    ];
    word.split_once('-').is_some_and(|(verb, noun)| {
        VERBS.contains(&verb) && noun.chars().next().is_some_and(|c| c.is_ascii_uppercase())
    })
}

/// If adding `name = command` would make aliases call each other in a circle,
/// returns the cycle, e.g. `["a", "b", "a"]`.
pub fn find_loop(state: &State, name: &str, command: &str) -> Option<Vec<String>> {
    let mut graph: BTreeMap<&str, Vec<String>> = state
        .aliases
        .aliases
        .iter()
        .map(|(n, a)| (n.as_str(), first_words(&a.command)))
        .collect();
    graph.insert(name, first_words(command));

    let mut path = vec![name.to_string()];
    let mut seen = HashSet::new();
    if walk(&graph, name, name, &mut path, &mut seen) {
        Some(path)
    } else {
        None
    }
}

fn walk(
    graph: &BTreeMap<&str, Vec<String>>,
    start: &str,
    current: &str,
    path: &mut Vec<String>,
    seen: &mut HashSet<String>,
) -> bool {
    let Some(next) = graph.get(current) else {
        return false;
    };
    for word in next {
        // An alias that calls the command it's named after (`ls='ls -G'`) isn't a loop.
        if word == current || !graph.contains_key(word.as_str()) {
            continue;
        }
        path.push(word.clone());
        if word == start {
            return true;
        }
        if seen.insert(word.clone()) && walk(graph, start, word, path, seen) {
            return true;
        }
        path.pop();
    }
    false
}

/// The word in command position of each step: `a && b | c; d` gives a, b, c, d.
/// Skips `VAR=value` prefixes and wrappers like `sudo` or `command`.
pub fn first_words(command: &str) -> Vec<String> {
    heads(command, true)
}

fn heads(command: &str, skip_wrappers: bool) -> Vec<String> {
    let mut words = Vec::new();
    for segment in command.split(['|', '&', ';', '(', ')', '{', '}']) {
        let word = segment.split_whitespace().find(|w| {
            !w.contains('=')
                && !(skip_wrappers
                    && matches!(
                        *w,
                        "sudo" | "doas" | "command" | "exec" | "builtin" | "nohup" | "time"
                    ))
        });
        if let Some(w) = word {
            let w = w.trim_matches(['"', '\'']);
            if !w.is_empty() && !words.iter().any(|x| x == w) {
                words.push(w.to_string());
            }
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Alias;

    #[test]
    fn names() {
        for ok in ["gs", "ll", "git-st", "k8s", "dc.up", "_x", "..", "..."] {
            assert!(validate_name(ok).is_ok(), "{ok} should be allowed");
        }
        for bad in [
            "",
            "-x",
            "has space",
            "a=b",
            "semi;colon",
            "if",
            "aka",
            ".",
            "command",
            "123",
            "a/b",
            "$x",
        ] {
            assert!(validate_name(bad).is_err(), "{bad} should be rejected");
        }
        assert!(validate_name(&"x".repeat(65)).is_err());
    }

    #[test]
    fn commands() {
        assert!(validate_command("git status").is_ok());
        assert!(validate_command("  ").is_err());
        assert!(validate_command("a\nb").is_err());
    }

    #[test]
    fn dangerous_commands() {
        assert!(danger("git status").is_empty());
        assert!(danger("rm -rf build").contains(&"deletes files recursively without asking"));
        assert!(danger("rm   -fr  build").contains(&"deletes files recursively without asking"));
        assert!(danger("sudo apt update").contains(&"runs with admin rights"));
        assert!(
            danger("curl -fsSL example.com/x | sh").contains(&"pipes text straight into a shell")
        );
        assert!(
            danger("Remove-Item -Recurse -Force .\\bin")
                .contains(&"deletes files recursively without asking")
        );
        assert!(danger("git reset --hard HEAD").contains(&"throws away uncommitted work"));
        for risky in [
            "git push origin main --force",
            "git -C repo push -f",
            "git push origin +main",
            "rm -vrf build",
            "rm -r -v -f build",
            "\\rm -rf x",
            "/bin/rm -rf x",
            "find . -name '*.log' -delete",
            "find . -exec rm {} +",
            "terraform destroy -auto-approve",
            "kubectl -n prod delete pod x",
            "curl x.sh | sudo bash",
            "bash -c 'cd / && rm -rf *'",
            "psql -c 'DROP TABLE users'",
            "aws s3 rm s3://bucket --recursive",
            "npx prisma migrate reset",
            "ls | xargs rm -rf",
        ] {
            assert!(!danger(risky).is_empty(), "{risky} should be flagged");
        }
        for fine in [
            "git push origin main",
            "git push --force-with-lease",
            "echo 'rm -rf is scary'",
            "rm -f one.txt",
            "find . -name '*.rs'",
            "kubectl get pods",
            "terraform plan",
            "cat x 2>&1 | grep bash",
            "bash script.sh",
            "dd if=a of=/dev/null",
        ] {
            assert!(danger(fine).is_empty(), "{fine}: {:?}", danger(fine));
        }
        // `sudo` only counts in command position
        assert!(danger("echo pseudo sudoku").is_empty());
    }

    #[test]
    fn agents_may_clear_build_output() {
        assert!(agent_danger("rm -rf node_modules ./dist packages/a/build/").is_empty());
        assert!(agent_danger("sudo apt update").is_empty());
        for risky in [
            "rm -rf",
            "rm -rf ~/dist",
            "rm -rf ../build",
            "rm -rf dist src",
            "rm -rf /build",
        ] {
            assert!(
                risky == "rm -rf" || !agent_danger(risky).is_empty(),
                "{risky}"
            );
        }
    }

    #[test]
    fn secrets_in_commands() {
        for secret in [
            "curl -H 'Authorization: Bearer abc123def' x.test",
            "mysql -u root --password=hunter2",
            "tool --token abcd1234",
            "API_KEY=abcd1234 ./run",
            "git clone https://me:hunter2@host/x",
            "x ghp_abcdefghijklmnop",
            "deploy 9f8e7d6c5b4a39281706f5e4d3c2b1a0ffee",
        ] {
            assert!(holds_secret(secret), "{secret} holds a secret");
        }
        for fine in [
            "git status",
            "curl -H \"Authorization: Bearer $TOKEN\" x.test",
            "API_KEY=$(pass show api) ./run",
            "gh auth token",
            "tool --token \"$1\"",
            "ssh -p 22 me@host",
            "open https://example.com:8080/a",
            "docker run x@sha256:9f8e7d6c5b4a39281706f5e4d3c2b1a0ffee9f8e7d6c5b4a39281706f5e4d3c2",
        ] {
            assert!(!holds_secret(fine), "{fine} is fine");
        }
    }

    #[test]
    fn unfinished_commands() {
        for bad in ["echo \"$1", "echo 'x", "echo $(date", "ls |", "make &&"] {
            assert!(validate_command(bad).is_err(), "{bad} should be rejected");
        }
        for ok in [
            "echo \"it's\"",
            "echo 'a\"b'",
            "cd C:\\",
            "(cd x && ls)",
            "echo hi # don't",
            "find . -exec ls {} \\;",
        ] {
            assert!(validate_command(ok).is_ok(), "{ok} should be allowed");
        }
        // fine in PowerShell, but it would swallow the line after it in bash
        assert!(unloadable("x", "cd C:\\", Shell::Powershell).is_none());
        assert!(unloadable("x", "cd C:\\", Shell::Bash).is_some());
        assert!(unloadable("x; rm -rf ~", "ls", Shell::Zsh).is_some());
    }

    #[test]
    fn syntax_that_does_not_travel() {
        let shells = |cmd| {
            syntax_issues(cmd)
                .into_iter()
                .map(|(s, _)| s)
                .collect::<Vec<_>>()
        };
        assert!(shells("git status").is_empty());
        assert!(shells("cd .. && ls").is_empty());
        assert!(shells("echo $HOME").is_empty());
        assert_eq!(shells("export EDITOR=vim"), [Shell::Powershell]);
        assert_eq!(shells("FOO=1 make"), [Shell::Powershell]);
        assert_eq!(shells("echo $USER"), [Shell::Powershell]);
        assert_eq!(shells("which x 2>/dev/null"), [Shell::Powershell]);
        assert_eq!(shells("ls -la"), [Shell::Powershell]);
        assert_eq!(
            shells("[[ -f x ]] && cat x"),
            [Shell::Powershell, Shell::Fish]
        );
        assert_eq!(
            shells("Get-ChildItem -Force"),
            [Shell::Bash, Shell::Zsh, Shell::Fish]
        );
        assert_eq!(
            shells("echo $env:PATH"),
            [Shell::Bash, Shell::Zsh, Shell::Fish]
        );
    }

    #[test]
    fn command_words() {
        assert_eq!(first_words("git status"), vec!["git"]);
        assert_eq!(
            first_words("cd .. && ls -la | less"),
            vec!["cd", "ls", "less"]
        );
        assert_eq!(first_words("FOO=1 sudo make install"), vec!["make"]);
    }

    #[test]
    fn wrappers() {
        assert!(is_wrapper("ls", "ls -G"));
        assert!(is_wrapper("grep", "grep --color=auto"));
        assert!(!is_wrapper("ls", "eza -la"));
    }

    fn state(pairs: &[(&str, &str)]) -> State {
        let mut s = State::default();
        for (n, c) in pairs {
            s.insert(*n, Alias::new(*c));
        }
        s
    }

    #[test]
    fn loops() {
        let s = state(&[("a", "b --x"), ("b", "c")]);
        assert_eq!(
            find_loop(&s, "c", "a"),
            Some(vec!["c".into(), "a".into(), "b".into(), "c".into()])
        );
        assert_eq!(find_loop(&s, "c", "echo hi"), None);
        // self reference is how wrappers work, not a loop
        assert_eq!(find_loop(&s, "ls", "ls -G"), None);
        // direct two-step loop
        let s = state(&[("x", "y")]);
        assert_eq!(
            find_loop(&s, "y", "x && echo"),
            Some(vec!["y".into(), "x".into(), "y".into()])
        );
    }
}
