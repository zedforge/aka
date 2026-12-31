//! `aka sync`: the same aliases on every machine, through a git repository you
//! own. This is the only part of aka that uses the network, and only when you
//! run it.
//!
//! Aliases are code, so changes from the repository are shown and need a yes.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::context::Ctx;
use crate::model::{Alias, AliasFile, FORMAT_VERSION};
use crate::paths::Paths;
use crate::project::print_alias;
use crate::{prompt, safety, store, ui};

/// aka's own branch, so the repository can hold other things too.
const BRANCH: &str = "aka";
const REMOTE_REF: &str = "refs/remotes/origin/aka";

struct Repo {
    dir: PathBuf,
}

impl Repo {
    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new("git");
        cmd.arg("-C")
            .arg(&self.dir)
            // Commits don't carry your name or email, and skip your git hooks.
            .args(["-c", "user.name=aka", "-c", "user.email=aka@localhost"])
            .args(["-c", "commit.gpgsign=false"])
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args);
        for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            cmd.env_remove(var);
        }
        for var in [
            "GIT_AUTHOR_NAME",
            "GIT_AUTHOR_EMAIL",
            "GIT_COMMITTER_NAME",
            "GIT_COMMITTER_EMAIL",
        ] {
            cmd.env_remove(var);
        }
        cmd
    }

    fn run(&self, args: &[&str]) -> Result<String> {
        self.run_with(args, "")
    }

    fn run_with(&self, args: &[&str], input: &str) -> Result<String> {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("couldn't run git. `aka sync` needs it installed")?;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .or_else(|e| match e.kind() {
                std::io::ErrorKind::BrokenPipe => Ok(()),
                _ => Err(e),
            })?;
        let out = child.wait_with_output()?;
        if !out.status.success() {
            bail!(
                "git {} failed: {}",
                args[0],
                ui::visible(
                    String::from_utf8_lossy(&out.stderr)
                        .trim()
                        .replace('\n', " ")
                )
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Fetches, and returns the commit the remote is at, if it has any.
    fn fetch(&self) -> Result<Option<String>> {
        if self
            .run(&[
                "ls-remote",
                "--heads",
                "origin",
                &format!("refs/heads/{BRANCH}"),
            ])?
            .trim()
            .is_empty()
        {
            return Ok(None);
        }
        self.run(&[
            "fetch",
            "--quiet",
            "origin",
            &format!("+refs/heads/{BRANCH}:{REMOTE_REF}"),
        ])?;
        Ok(Some(
            self.run(&["rev-parse", REMOTE_REF])?.trim().to_string(),
        ))
    }

    /// Commits `text` as aliases.toml on top of `parent` and pushes it. Git
    /// refuses the push if another machine got there first.
    fn publish(&self, text: &str, parent: Option<&str>) -> Result<()> {
        let blob = self.run_with(&["hash-object", "-w", "--no-filters", "--stdin"], text)?;
        let tree = self.run_with(
            &["mktree"],
            &format!("100644 blob {}\taliases.toml\n", blob.trim()),
        )?;
        let mut args = vec!["commit-tree", tree.trim(), "-m", "Update aliases"];
        if let Some(p) = parent {
            args.extend(["-p", p]);
        }
        let commit = self.run(&args)?;
        self.run(&[
            "push",
            "--quiet",
            "origin",
            &format!("{}:refs/heads/{BRANCH}", commit.trim()),
        ])
        .context("couldn't upload. If another machine just synced, run `aka sync` again")?;
        Ok(())
    }
}

fn repo(paths: &Paths) -> Result<Repo> {
    let dir = paths.sync_dir();
    if !dir.is_dir() {
        bail!(
            "sync isn't set up. Create an empty private repository, then run `aka sync setup <url>`"
        );
    }
    Ok(Repo { dir })
}

pub fn setup(ctx: &Ctx, url: &str) -> Result<()> {
    if url.starts_with('-') || url.trim().is_empty() {
        bail!("`{url}` doesn't look like a repository address");
    }
    if safety::holds_secret(url) {
        bail!(
            "that address has a password or token in it, which git would store as plain text. Use SSH or a credential helper instead"
        );
    }
    // A folder on this machine: git runs somewhere else, so it needs the full
    // path. Not canonicalize, whose `\\?\C:\` form on Windows git takes for a server.
    let local = Path::new(url)
        .exists()
        .then(|| std::path::absolute(url).ok())
        .flatten()
        .map(|p| p.display().to_string());
    let url = local.as_deref().unwrap_or(url);
    let dir = ctx.paths.sync_dir();
    if dir.is_dir() {
        bail!("sync is already set up. Run `aka sync off` first to use another repository");
    }
    if ctx.dry_run {
        ui::hint(format!("Dry run: would sync through {url}."));
        return Ok(());
    }
    fs::create_dir_all(&dir)?;
    let repo = Repo { dir: dir.clone() };
    let ready = repo
        .run(&["init", "--quiet", "--bare"])
        .and_then(|_| repo.run(&["remote", "add", "origin", url]))
        .and_then(|_| repo.fetch());
    if let Err(e) = ready {
        fs::remove_dir_all(&dir)?;
        return Err(e.context("couldn't reach that repository"));
    }
    store::remove_if_exists(&ctx.paths.sync_base_file())?;
    ui::ok(format!(
        "Sync goes through {url}, on a branch called `{BRANCH}`."
    ));
    ui::hint(
        "Keep that repository private. Run `aka sync` whenever you want to send and receive changes.",
    );
    Ok(())
}

pub fn off(ctx: &Ctx) -> Result<()> {
    let repo = repo(&ctx.paths)?;
    if ctx.dry_run {
        ui::hint("Dry run: would turn sync off.");
        return Ok(());
    }
    fs::remove_dir_all(&repo.dir)?;
    store::remove_if_exists(&ctx.paths.sync_base_file())?;
    ui::ok("Sync is off. Your aliases stay here, and the repository stays as it is.");
    Ok(())
}

/// When it was created doesn't matter: two machines can add the same alias.
fn same(a: Option<&Alias>, b: Option<&Alias>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            Alias {
                created_at: String::new(),
                ..a.clone()
            } == Alias {
                created_at: String::new(),
                ..b.clone()
            }
        }
        (None, None) => true,
        _ => false,
    }
}

fn same_files(a: &AliasFile, b: &AliasFile) -> bool {
    differences(a, b).is_empty()
}

/// Names that differ between two files, sorted.
fn differences(a: &AliasFile, b: &AliasFile) -> Vec<String> {
    let mut names: Vec<&String> = a.aliases.keys().chain(b.aliases.keys()).collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter(|n| !same(a.aliases.get(*n), b.aliases.get(*n)))
        .cloned()
        .collect()
}

/// Combines changes made here and elsewhere since `base`. Returns the names
/// changed on both sides, which keep this machine's version for now.
fn merge(base: &AliasFile, mine: &AliasFile, theirs: &AliasFile) -> (AliasFile, Vec<String>) {
    let mut merged = mine.clone();
    let mut conflicts = Vec::new();
    for name in differences(mine, theirs) {
        let (b, m, t) = (
            base.aliases.get(&name),
            mine.aliases.get(&name),
            theirs.aliases.get(&name),
        );
        if same(m, b) {
            take(&mut merged, &name, t);
        } else if !same(t, b) {
            conflicts.push(name);
        }
    }
    (merged, conflicts)
}

fn take(file: &mut AliasFile, name: &str, alias: Option<&Alias>) {
    match alias {
        Some(a) => {
            file.aliases.insert(name.to_string(), a.clone());
        }
        None => {
            file.aliases.remove(name);
        }
    }
}

fn parse(text: &str) -> Result<AliasFile> {
    let file: AliasFile = toml::from_str(text)?;
    if file.version > FORMAT_VERSION {
        bail!("it was written by a newer version of aka. Update aka here first");
    }
    for (name, alias) in &file.aliases {
        safety::validate_name(name)
            .and_then(|()| safety::validate_command(&alias.command))
            .with_context(|| format!("problem with alias `{}`", ui::visible(name)))?;
    }
    Ok(file)
}

fn print_changes(from: &AliasFile, to: &AliasFile) {
    for name in differences(from, to) {
        match (from.aliases.get(&name), to.aliases.get(&name)) {
            (None, Some(new)) => print_alias('+', &name, new, ""),
            (Some(old), None) => ui::print(format!("  - {name}  {}", ui::visible(&old.command))),
            (Some(old), Some(new)) if old.command != new.command => {
                print_alias(
                    '~',
                    &name,
                    new,
                    &format!("  (was {})", ui::visible(&old.command)),
                );
            }
            (_, Some(new)) => print_alias('~', &name, new, "  (settings changed)"),
            (None, None) => {}
        }
    }
}

pub fn run(ctx: &Ctx) -> Result<()> {
    let paths = &ctx.paths;
    let repo = repo(paths)?;
    let head = repo.fetch()?;
    let mine = store::load(paths)?.aliases;
    let theirs = match &head {
        Some(commit) => Some(
            parse(&repo.run(&["show", &format!("{commit}:aliases.toml")])?)
                .context("the aliases in the repository can't be used")?,
        ),
        None => None,
    };
    let base = fs::read_to_string(paths.sync_base_file())
        .ok()
        .and_then(|t| toml::from_str::<AliasFile>(&t).ok())
        .unwrap_or_default();

    let mut merged = mine.clone();
    if let Some(theirs) = &theirs {
        let (result, conflicts) = merge(&base, &mine, theirs);
        merged = result;
        for name in conflicts {
            let show = |a: Option<&Alias>| {
                a.map_or("(removed)".to_string(), |a| {
                    let notes = a.notes();
                    let command = ui::visible(&a.command);
                    if notes.is_empty() {
                        command
                    } else {
                        format!("{command}  ({})", notes.join(", "))
                    }
                })
            };
            ui::info(format!(
                "{} changed here and on another machine:",
                ui::code(&name)
            ));
            ui::info(format!("  mine    {}", show(mine.aliases.get(&name))));
            ui::info(format!("  theirs  {}", show(theirs.aliases.get(&name))));
            let pick = prompt::choose(
                "Which one should every machine use?",
                &[('m', "mine"), ('t', "theirs"), ('c', "cancel")],
                'c',
            )?;
            match pick {
                'm' => {}
                't' => take(&mut merged, &name, theirs.aliases.get(&name)),
                _ => return Err(prompt::cancelled()),
            }
        }
    }

    let incoming = !same_files(&mine, &merged);
    let outgoing = theirs.as_ref().is_none_or(|t| !same_files(t, &merged));
    if !incoming && !outgoing {
        ui::ok("Everything is in sync.");
        return if ctx.dry_run {
            Ok(())
        } else {
            save_base(paths, &merged)
        };
    }

    if outgoing {
        let none = AliasFile::default();
        let sending = theirs.as_ref().unwrap_or(&none);
        let secrets: Vec<String> = differences(sending, &merged)
            .into_iter()
            .filter(|n| {
                merged.aliases.get(n).is_some_and(|a| {
                    safety::holds_secret(&a.command)
                        || a.description.as_deref().is_some_and(safety::holds_secret)
                })
            })
            .collect();
        if !secrets.is_empty() && !ctx.force {
            bail!(
                "{} looks like it has a password or token in it, so nothing was sent or changed. \
                 Move the secret into a variable, or pass --force if it isn't one",
                secrets.join(", ")
            );
        }
        ui::print("To send:");
        print_changes(sending, &merged);
    }
    if incoming {
        ui::print("To receive:");
        print_changes(&mine, &merged);
    }
    if ctx.dry_run {
        ui::hint("Dry run: nothing was sent or changed.");
        return Ok(());
    }
    // `aka undo` after receiving looks the same as removing them on purpose.
    let removed = theirs.as_ref().map_or(0, |t| {
        let gone = |n: &&String| !merged.aliases.contains_key(*n);
        t.aliases.keys().filter(gone).count()
    });
    if removed > 0 {
        let what = if removed == 1 { "alias" } else { "aliases" };
        let question = format!("Remove {removed} {what} from your other machines too?");
        if !prompt::confirm(ctx, &question, false)? {
            return Err(prompt::cancelled());
        }
    }
    if incoming {
        if !prompt::confirm(ctx, "Use the received changes on this machine?", false)? {
            return Err(prompt::cancelled());
        }
        store::mutate(ctx, |state| {
            if state.aliases != mine {
                bail!("your aliases changed in the meantime. Run `aka sync` again");
            }
            for (name, alias) in &mine.aliases {
                if !merged.aliases.contains_key(name) {
                    state.trash.push(name, alias.clone());
                }
            }
            state.aliases = merged.clone();
            Ok(Some("sync".to_string()))
        })?;
    }
    if outgoing {
        repo.publish(&toml::to_string_pretty(&merged)?, head.as_deref())?;
    }
    save_base(paths, &merged)?;
    ui::ok(match (incoming, outgoing) {
        (true, true) => "Sent and received changes.",
        (true, false) => "Received changes. `aka undo` takes them back.",
        _ => "Sent your changes.",
    });
    Ok(())
}

fn save_base(paths: &Paths, file: &AliasFile) -> Result<()> {
    store::write_private(&paths.sync_base_file(), &toml::to_string_pretty(file)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(pairs: &[(&str, &str)]) -> AliasFile {
        let mut f = AliasFile::default();
        for (n, c) in pairs {
            f.aliases.insert(n.to_string(), Alias::new(*c));
        }
        f
    }

    #[test]
    fn merges_both_sides() {
        let base = file(&[("a", "1"), ("b", "1"), ("c", "1"), ("d", "1"), ("e", "1")]);
        let mine = file(&[("a", "2"), ("b", "1"), ("d", "2"), ("e", "3"), ("m", "1")]);
        let theirs = file(&[
            ("a", "1"),
            ("b", "2"),
            ("c", "1"),
            ("d", "3"),
            ("e", "3"),
            ("t", "1"),
        ]);
        let (merged, conflicts) = merge(&base, &mine, &theirs);
        let got: Vec<(&str, &str)> = merged
            .aliases
            .iter()
            .map(|(n, a)| (n.as_str(), a.command.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("a", "2"),
                ("b", "2"),
                ("d", "2"),
                ("e", "3"),
                ("m", "1"),
                ("t", "1")
            ]
        );
        assert_eq!(conflicts, ["d"]);
    }
}
