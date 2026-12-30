//! Aliases that belong to a project: an `.aka.toml` in its folder, loaded while
//! you're inside. Anyone can put a file in a repository, so nothing in it
//! loads until you've read it and run `aka trust`, and again after it changes.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::context::Ctx;
use crate::model::{Alias, AliasFile, FORMAT_VERSION, Os, Shell, State};
use crate::paths::Paths;
use crate::{prompt, safety, shells, store, ui};

pub const FILE: &str = ".aka.toml";

/// The exact text that was approved, by full path. Keeping the text rather
/// than a checksum lets `aka trust` say what changed.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Trust {
    #[serde(default)]
    projects: BTreeMap<String, String>,
}

fn load_trust(paths: &Paths) -> Result<Trust> {
    match fs::read_to_string(paths.trust_file()) {
        Ok(t) => toml::from_str(&t)
            .with_context(|| format!("{} isn't valid", paths.trust_file().display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Trust::default()),
        Err(e) => Err(e).context("couldn't read the list of trusted projects"),
    }
}

fn save_trust(paths: &Paths, change: impl FnOnce(&mut Trust)) -> Result<()> {
    store::with_lock(paths, || {
        let mut trust = load_trust(paths)?;
        change(&mut trust);
        store::write_private(&paths.trust_file(), &toml::to_string_pretty(&trust)?)
    })
}

fn key(file: &Path) -> Result<String> {
    Ok(fs::canonicalize(file)
        .with_context(|| format!("couldn't find {}", file.display()))?
        .to_string_lossy()
        .into_owned())
}

/// The nearest `.aka.toml`, from `dir` upwards.
fn find(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().map(|d| d.join(FILE)).find(|f| f.is_file())
}

fn here() -> Result<PathBuf> {
    std::env::current_dir().context("couldn't tell which folder this is")
}

fn locate(path: Option<PathBuf>) -> Result<PathBuf> {
    match path {
        Some(p) if p.is_dir() => Ok(p.join(FILE)),
        Some(p) => Ok(p),
        None => find(&here()?).with_context(|| {
            format!("there's no {FILE} here or in a folder above. Start one with `aka project add <name> <command>`")
        }),
    }
}

fn parse(text: &str) -> Result<AliasFile> {
    let file: AliasFile = toml::from_str(text)?;
    if file.version > FORMAT_VERSION {
        bail!("it was written by a newer version of aka");
    }
    Ok(file)
}

fn read(file: &Path) -> Result<(String, AliasFile)> {
    let text =
        fs::read_to_string(file).with_context(|| format!("couldn't read {}", file.display()))?;
    let parsed = parse(&text).with_context(|| format!("{} isn't valid", file.display()))?;
    Ok((text, parsed))
}

/// The aliases that load in `dir`, if its project is trusted as it is now.
pub fn trusted(paths: &Paths, dir: &Path) -> Option<AliasFile> {
    let file = find(dir)?;
    let text = fs::read_to_string(&file).ok()?;
    let trust = load_trust(paths).ok()?;
    (trust.projects.get(&key(&file).ok()?) == Some(&text))
        .then(|| parse(&text).ok())
        .flatten()
}

/// What to know about an alias somebody else wrote.
pub fn cautions(name: &str, alias: &Alias) -> Vec<String> {
    let mut out: Vec<String> = safety::danger(&alias.command)
        .into_iter()
        .map(String::from)
        .collect();
    if safety::is_real_command(name) && !safety::is_wrapper(name, &alias.command) {
        out.push(format!("replaces the real {}", ui::visible(name)));
    }
    if let Err(e) =
        safety::validate_name(name).and_then(|()| safety::validate_command(&alias.command))
    {
        out.push(format!("won't load: {e:#}"));
    }
    out
}

pub fn print_alias(sign: char, name: &str, alias: &Alias, note: &str) {
    ui::print(format!(
        "  {sign} {}  {}{note}",
        ui::visible(name),
        ui::visible(&alias.command)
    ));
    for caution in cautions(name, alias) {
        ui::print(format!("      careful: {}", ui::visible(caution)));
    }
}

pub fn trust(ctx: &Ctx, path: Option<PathBuf>) -> Result<()> {
    let file = locate(path)?;
    let (text, parsed) = read(&file)?;
    let key = key(&file)?;
    let approved = load_trust(&ctx.paths)?.projects.get(&key).cloned();
    let pretty = ctx.paths.pretty(&file);
    if approved.as_deref() == Some(&text) {
        ui::ok(format!("{pretty} is already trusted."));
        return Ok(());
    }
    let before = approved.and_then(|t| parse(&t).ok());
    ui::print(format!("{pretty} has:"));
    for (name, alias) in &parsed.aliases {
        let note = match before.as_ref().map(|b| b.aliases.get(name)) {
            Some(None) => "  (new)",
            Some(Some(old)) if old != alias => "  (changed)",
            _ => "",
        };
        print_alias(' ', name, alias, note);
    }
    if parsed.aliases.is_empty() {
        ui::print("  no aliases");
    }
    if ctx.dry_run {
        return Ok(());
    }
    if !prompt::confirm(ctx, "Load these whenever you're in this project?", false)? {
        return Err(prompt::cancelled());
    }
    // `text` is what was shown, so a file swapped in the meantime isn't trusted.
    save_trust(&ctx.paths, |t| {
        t.projects.insert(key, text);
    })?;
    ui::ok(format!("Trusted {pretty}."));
    Ok(())
}

pub fn untrust(ctx: &Ctx, path: Option<PathBuf>) -> Result<()> {
    let file = locate(path)?;
    // The project may be gone already.
    let key = key(&file).unwrap_or_else(|_| file.to_string_lossy().into_owned());
    if !load_trust(&ctx.paths)?.projects.contains_key(&key) {
        ui::info(format!("{} wasn't trusted.", ctx.paths.pretty(&file)));
        return Ok(());
    }
    if ctx.dry_run {
        ui::info(format!("Would stop trusting {}.", ctx.paths.pretty(&file)));
        return Ok(());
    }
    save_trust(&ctx.paths, |t| {
        t.projects.remove(&key);
    })?;
    ui::ok(format!("{} won't load anymore.", ctx.paths.pretty(&file)));
    Ok(())
}

pub fn list(ctx: &Ctx) -> Result<()> {
    let file = locate(None)?;
    let (text, parsed) = read(&file)?;
    let trusted = load_trust(&ctx.paths)?.projects.get(&key(&file)?) == Some(&text);
    ui::print(format!(
        "{} ({})",
        ctx.paths.pretty(&file),
        if trusted { "trusted" } else { "not trusted" }
    ));
    for (name, alias) in &parsed.aliases {
        print_alias(' ', name, alias, "");
    }
    if !trusted {
        ui::hint("Run `aka trust` to load them.");
    }
    Ok(())
}

/// Changes the project file. If you trusted it before (or it's new), your own
/// change keeps it trusted.
fn change(
    ctx: &Ctx,
    create: bool,
    f: impl FnOnce(&mut AliasFile) -> Result<()>,
) -> Result<PathBuf> {
    let file = match find(&here()?) {
        Some(file) => file,
        None if create => here()?.join(FILE),
        None => locate(None)?,
    };
    let (old, mut parsed) = if file.exists() {
        read(&file)?
    } else {
        (String::new(), AliasFile::default())
    };
    let was_trusted =
        old.is_empty() || load_trust(&ctx.paths)?.projects.get(&key(&file)?) == Some(&old);
    f(&mut parsed)?;
    if ctx.dry_run {
        ui::hint(format!(
            "Dry run: would change {}.",
            ctx.paths.pretty(&file)
        ));
        return Ok(file);
    }
    let text = toml::to_string_pretty(&parsed)?;
    if old.is_empty() {
        // Shared with a team, so it gets normal permissions, not private ones.
        fs::write(&file, &text).with_context(|| format!("couldn't write {}", file.display()))?;
    } else {
        store::write_atomic(&file, &text)?;
    }
    if was_trusted {
        let key = key(&file)?;
        save_trust(&ctx.paths, |t| {
            t.projects.insert(key, text);
        })?;
    } else {
        ui::hint("This file isn't trusted yet. Run `aka trust` to load it.");
    }
    Ok(file)
}

pub fn add(ctx: &Ctx, name: &str, command: &[String], description: Option<String>) -> Result<()> {
    let command = crate::commands::manage::join_command(command);
    safety::validate_name(name)?;
    safety::validate_command(&command)?;
    let file = change(ctx, true, |file| {
        let mut alias = Alias::new(&command);
        // Would only cause merge conflicts in a shared file.
        alias.created_at = String::new();
        alias.description = description;
        let state = State {
            aliases: file.clone(),
            ..State::default()
        };
        if let Some(old) = file.aliases.get(name)
            && old.command != command
        {
            ui::info(format!(
                "{} runs {} now.",
                ui::code(name),
                ui::code(&old.command)
            ));
            if !ctx.force && !prompt::confirm(ctx, "Replace it?", false)? {
                return Err(prompt::cancelled());
            }
        }
        crate::commands::manage::check_safety(ctx, &state, name, &alias, true)?;
        file.aliases.insert(name.to_string(), alias);
        Ok(())
    })?;
    if !ctx.dry_run {
        ui::ok(format!(
            "Added {} → {command} to {}",
            ui::code(name),
            ctx.paths.pretty(&file)
        ));
    }
    Ok(())
}

pub fn rm(ctx: &Ctx, name: &str) -> Result<()> {
    let file = change(ctx, false, |file| {
        file.aliases
            .remove(name)
            .map(|_| ())
            .with_context(|| format!("this project has no alias named {}", ui::code(name)))
    })?;
    if !ctx.dry_run {
        ui::ok(format!(
            "Removed {} from {}",
            ui::code(name),
            ctx.paths.pretty(&file)
        ));
    }
    Ok(())
}

/// Prints the code that loads a trusted project, for the shell hook to run.
/// Only ever prints aliases from text that was approved.
pub fn env(ctx: &Ctx, shell: Shell, file: &Path, quiet: bool) -> Result<()> {
    let say = |message: String| {
        if !quiet {
            ui::hint(message);
        }
    };
    let text = fs::read_to_string(file)?;
    let trust = load_trust(&ctx.paths)?;
    match trust.projects.get(&key(file)?) {
        Some(approved) if *approved == text => {}
        Some(_) => {
            // Said even when quiet: aliases that worked a moment ago are gone.
            ui::hint(format!(
                "aka: {FILE} changed since you trusted it. Run `aka trust` to see it again."
            ));
            return Ok(());
        }
        None => {
            say("aka: this project has aliases. Run `aka trust` to see and load them.".to_string());
            return Ok(());
        }
    }
    let mut state = State {
        aliases: parse(&text)?,
        ..State::default()
    };
    let looping: Vec<String> = state
        .aliases
        .aliases
        .iter()
        .filter(|(n, a)| safety::find_loop(&state, n, &a.command).is_some())
        .map(|(n, _)| n.clone())
        .collect();
    for name in looping {
        state.remove(&name);
    }
    let loaded: Vec<&str> = state
        .aliases
        .aliases
        .iter()
        .filter(|(n, a)| {
            a.applies_to(shell, Os::current()) && safety::unloadable(n, &a.command, shell).is_none()
        })
        .map(|(n, _)| n.as_str())
        .collect();
    if !loaded.is_empty() {
        say(format!(
            "aka: loaded {} for this project",
            loaded.join(", ")
        ));
    }
    let init_path = ctx.paths.init_file(shell);
    let completer = shells::completer_path();
    ui::print(shells::render_project(
        shell,
        &state,
        &shells::RenderCtx {
            init_path: &init_path,
            completer: &completer,
            os: Os::current(),
            is_real: safety::is_real_command,
        },
    ));
    Ok(())
}
