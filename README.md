<img src="assets/icon/kitban.svg" alt="" width="96">

# Kitban

**Herd your GitHub Projects. One board and one timeline across all the projects you pick.**

A desktop app for GitHub Projects, written in Rust with [GPUI Kit](https://github.com/longbridge/gpui-kit).

Early prototype: sign in with GitHub, choose projects, and see their items on one board and one timeline. Drag a card to change its status or its place, on the board and on GitHub. A column that a card's project has no status for says so while you drag. A card outside Done says "Closed" when its issue or pull request is closed. Drag a column by its header to reorder the board, which only this computer remembers. Without signing in you can look around with sample data.

Narrow down the board and timeline by text, status, assignee, label or type, and turn projects on and off in the sidebar. Filters last until you clear them or close Kitban.

Projects often name the same step differently. Under **Settings**, send each status to the board column it belongs in, such as "Backlog" and "Ready" to "Todo". This changes only how Kitban shows them, not your projects on GitHub.

The icons come in three sets, also under **Settings**: Cat, Solid and Color.

A card can go to Claude. Give a [Claude Code routine](https://code.claude.com/docs/en/routines) an API trigger, and paste the trigger's URL and token under **Settings**. The button on a card then shows its link, title and description, and sends them to the routine once you confirm, which starts a run of it. Nothing comes back to Kitban. The token is kept in the system's credential store. Routine triggers are experimental at Anthropic, so this may stop working when they change.

Kitban first asks GitHub to read your projects and organizations. The first time you drag a card, it asks for permission to change your projects. If you decline, everything else keeps working. Items from private repositories stay hidden until you choose "Show private items", because GitHub has no read-only permission for those: granting it gives full access to your private repositories. The sign-in is kept in your system's credential store.

Kitban remembers the projects you opened and shows them as they last loaded while it fetches changes, or when you are offline. That copy, private items included, is an unencrypted file in your user folder (`%LOCALAPPDATA%\kitban` on Windows). Signing out deletes it.

Kitban runs once for each user of a computer. Starting it again opens another window of the Kitban that is running, on the same sign-in, projects and settings. Each window keeps its own screen and filters, and Kitban ends when the last one closes.

"Once" holds for one desktop sign-in. Kitban finds the running one through a lock in a folder of your user (`%LOCALAPPDATA%\kitban` on Windows, `$XDG_RUNTIME_DIR/kitban` on Linux). Two can run on the same sign-in and settings where two launches do not see the same folder, or where the folder cannot be locked or written. If you are signed in to the computer twice (remote desktop beside its own screen, or `ssh -X`), the new window opens where Kitban is already running, and Kitban says so where you started it.

A card you move shows its new place at once. If GitHub refuses the change or there is no connection, the card goes back and Kitban says why. Changes made offline are not kept for later, and closing Kitban right after a move can lose it.

## Run

```sh
cargo run -p kitban-app
```

Rustup installs the pinned toolchain on first use. On Linux, install these first:

```sh
sudo apt install gcc g++ clang libfontconfig-dev libwayland-dev \
  libxkbcommon-x11-dev libx11-xcb-dev libssl-dev libzstd-dev libvulkan1
```

## Layout

- `crates/kitban-core`: projects, and the board and timeline that combine them, with no UI or network dependency
- `crates/kitban-github`: signs in to GitHub, loads projects and moves their items; `graphql/schema.graphql` is GitHub's published schema
- `crates/kitban-app`: the desktop app
- `assets/icon`: the application icon. `kitban-small.svg` is redrawn for 16 and 24 px
- `assets/brand`: the AbyssinianSystems mark, and the cat drawn in the app
- `assets/fonts`: Inter and JetBrains Mono, under the SIL Open Font License beside them
- `assets/glyph`: the icons for statuses, card types and the sidebar, one folder for each set

## Test

```sh
cargo test --workspace
```

## License

[GPL-3.0-only](LICENSE)

Kitban is not affiliated with or endorsed by GitHub.
