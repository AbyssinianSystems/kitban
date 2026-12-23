# Kitban

A desktop app for GitHub Projects, written in Rust with [GPUI Kit](https://github.com/longbridge/gpui-kit).

Early prototype: it shows sample cards from two made-up projects on one board, which you can drag around, and on one timeline. It does not connect to GitHub yet, and changes are not saved.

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
- `crates/kitban-app`: the desktop app

## Test

```sh
cargo test --workspace
```

## License

[GPL-3.0-only](LICENSE)
