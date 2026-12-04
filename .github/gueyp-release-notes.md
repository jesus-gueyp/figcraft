FigCraft built from the `gueyp-parity` branch of this fork.

## Downloads
| System | File |
|---|---|
| macOS (Apple Silicon) | `figcraft-<version>-macos-aarch64.dmg` |
| macOS CLI / MCP (Apple Silicon) | `figcraft-cli-<version>-macos-aarch64.zip` |
| Linux x86_64 | `figcraft-<version>-linux-x86_64.tar.gz` or `.AppImage` |
| Linux ARM64 | `figcraft-<version>-linux-aarch64.tar.gz` or `.AppImage` |

## Install
**macOS:** open the DMG and drag FigCraft to Applications. The app is not notarized: the first time, right-click it ▸ Open (or allow it in System Settings ▸ Privacy & Security).

**Linux (tar.gz, recommended):**
```bash
tar xzf figcraft-<version>-linux-<arch>.tar.gz
cp -r figcraft-<version>-linux-<arch>/{bin,share} ~/.local/
update-desktop-database ~/.local/share/applications
xdg-mime default ai.storyteller.figcraft.desktop x-scheme-handler/figcraft
```
`~/.local/bin` must be on `PATH`.

**Linux (AppImage):** `chmod +x figcraft-*.AppImage && ./figcraft-*.AppImage` (needs FUSE 2; otherwise add `--appimage-extract-and-run`).

## Team server
Set **Preferences ▸ Server for online sharing** to your team server's address (without `?key=`). Its files then appear under **Home ▸ Online ▸ Shared by your team**.
