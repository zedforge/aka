# Changelog

## 0.2.1 (2026-12-31)

- `aka suggest --agents` skips what agents only do for themselves (loops, temporary files, reading code) and keeps the useful `| grep ...` after a command
- Long commands in `aka suggest` wrap to fit your terminal

## 0.2.0 (2026-12-31)

**New**

- AI agents get the real command when an alias hides one (`ls` = `eza`), and can't run aliases that ask first. `aka agent` shows and changes this
- `aka agent skill` teaches agents your shortcuts, `aka agent guard` checks commands before Claude Code or Codex runs them
- Project aliases in `.aka.toml`, loaded after `aka trust`
- `aka sync` shares aliases between machines through your own git repository
- `aka audit` notices changes to your shell profiles
- `aka suggest` finds commands that differ in one word, and learns from agent sessions with `--agents`
- A warning when a command has a password or token in it, and many more risky commands recognised

**Fixed**

- One alias with an unclosed quote could stop every alias from loading
- `aka undo` threw away edits made to `aliases.toml` by hand
- Edits by hand or from a dotfiles repo only loaded after another aka command
- `&&` in an alias could stop the init file from loading in Windows PowerShell 5.1

## 0.1.1 (2026-12-29)

- aka now lives at [github.com/zedforge/aka](https://github.com/zedforge/aka). The install scripts and links use the new address.

## 0.1.0 (2026-09-24)

First version.

- Add, list, show, edit, rename, copy, remove and restore aliases
- Works in bash, zsh, fish and PowerShell, on macOS, Linux and Windows
- New aliases work in the current session right away
- Asks before replacing an existing alias
- Aliases with arguments (`$1`, `"$@"`, `$#`), translated for fish and PowerShell
- Tags: `--tag`, `aka tag`, `aka untag`, `aka tags`, and `--tag` on list, enable and disable
- `aka suggest` proposes aliases from your shell history
- Warns about shadowed commands, risky commands and syntax that won't work in some shells, and blocks alias loops
- `--confirm` aliases ask before every run; `--lock` protects an alias
- Undo, history, and a trash that keeps every removed version
- `aka import` brings in aliases from existing shell profiles
- `aka setup`, `aka uninstall`, `aka doctor` and `aka config`
- Tab completion for aka itself, alias descriptions, and completion passthrough for aliases
- `aka setup` offers to turn on zsh tab completion when it's off
- Exit codes: 0 success, 1 error, 2 cancelled
- Install scripts for macOS, Linux and Windows, and a release workflow
