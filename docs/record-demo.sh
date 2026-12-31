#!/bin/sh
# Records docs/demo.gif with vhs (https://github.com/charmbracelet/vhs).
#
#   docs/record-demo.sh
#
# Runs in a throwaway HOME with its own minimal .zshrc and history turned off,
# so it never touches your real shell setup.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
for tool in vhs ttyd ffmpeg node npm; do
  command -v "$tool" >/dev/null || { echo "needs $tool: brew install $tool" >&2; exit 1; }
done

# Node's own folder: version managers put stand-ins on PATH that need your real HOME.
node_bin="$(node -p 'path.dirname(process.execPath)')"
[ -x "$node_bin/npm" ] || { echo "needs npm next to $node_bin/node" >&2; exit 1; }

cargo build --release --quiet --manifest-path "$root/Cargo.toml"

demo="$(mktemp -d)"
trap 'rm -rf "$demo"' EXIT INT TERM
mkdir -p "$demo/bin" "$demo/project"
cp "$root/target/release/aka" "$demo/bin/aka"

# A real project, so `npm run dev` starts a real server.
(
  cd "$demo/project"
  echo '{ "name": "app", "version": "1.0.0", "private": true, "scripts": { "dev": "vite" } }' > package.json
  echo '<h1>Hello</h1>' > index.html
  echo 'export default { clearScreen: false }' > vite.config.mjs # Keeps the typed command in view
  npm install --silent --no-audit --no-fund --save-dev vite
  # Some history, so the git alias has something to show.
  echo node_modules > .gitignore
  git init -q -b main
  git config user.name demo && git config user.email demo@example.com
  git add . && git commit -qm "First commit"
)

cat > "$demo/.zshrc" <<EOF
unset HISTFILE
PROMPT='%F{blue}~/project%f %B%F{red}❯%f%b '
autoload -Uz compinit && compinit -i -d "$demo/.zcompdump"
EOF

# The tape is written literally (quotes, backticks and $1 must reach vhs as
# they are), then the two paths are filled in.
cat > "$demo/demo.tape.in" <<'EOF'
Output "@ROOT@/docs/demo.gif"
Set Shell "zsh"
Set FontSize 20
Set Width 1100
Set Height 560
Set Padding 26
Set Theme { "name": "aka", "background": "#0B1050", "foreground": "#DDE3FF", "cursor": "#FF4A1C", "selection": "#2436FF", "black": "#1A2270", "red": "#FF6B4A", "green": "#7FE3B0", "yellow": "#FFD479", "blue": "#8FA0FF", "magenta": "#FF9B7E", "cyan": "#8FD8FF", "white": "#DDE3FF", "brightBlack": "#98A3EE", "brightRed": "#FF8A70", "brightGreen": "#A0F0C8", "brightYellow": "#FFE2A0", "brightBlue": "#B0BCFF", "brightMagenta": "#FFB59E", "brightCyan": "#B5E6FF", "brightWhite": "#FFFFFF" }
Set TypingSpeed 55ms
Env HOME "@DEMO@"
Env ZDOTDIR "@DEMO@"
Env AKA_HOME "@DEMO@/.config/aka"
Env PATH "@DEMO@/bin:@TOOLS@:/usr/bin:/bin"
Env HISTFILE ""
Env NO_COLOR ""
Env NPM_CONFIG_UPDATE_NOTIFIER "false"

Hide
Type "cd @DEMO@/project && aka setup -y --shell zsh --no-completion >/dev/null 2>&1 && source @DEMO@/.config/aka/init.zsh && source @DEMO@/.zshrc && clear"
Enter
Sleep 500ms
Show

Type `aka add nrd "npm run dev" -d "start the dev server"`
Sleep 400ms Enter Sleep 1.2s
Type "nrd"
Sleep 400ms Enter Sleep 2s
Ctrl+C Sleep 300ms
Type "clear" Enter

Type `aka add nrd "npm run dev -- --open"`
Sleep 400ms Enter Sleep 1.5s
Type "c"
Sleep 400ms Enter Sleep 1.2s

Type `aka add mkcd 'mkdir -p "$1" && cd "$1"'`
Sleep 400ms Enter Sleep 1s
Type `aka add gl 'git log --oneline -5' --tag git`
Sleep 400ms Enter Sleep 1s

Type "aka list"
Sleep 400ms Enter Sleep 2.5s

Type "aka rm gl"
Sleep 400ms Enter Sleep 1s
Type "aka undo"
Sleep 400ms Enter Sleep 1s
Type "gl"
Sleep 400ms Enter Sleep 2.5s
EOF
# vhs uses the tape's PATH to start ttyd and ffmpeg, so keep their folders on it.
tools="$(dirname "$(command -v ttyd)"):$(dirname "$(command -v ffmpeg)"):$node_bin"
sed -e "s|@DEMO@|$demo|g" -e "s|@ROOT@|$root|g" -e "s|@TOOLS@|$tools|g" "$demo/demo.tape.in" > "$demo/demo.tape"

vhs "$demo/demo.tape"
echo "Wrote $root/docs/demo.gif"
