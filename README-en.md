[中文](README.md) | English

# AutoHDR

Switches Windows HDR automatically on selected displays while a program is
running, and turns it off after the last matching process exits. The release is
a single exe: it writes its config next to itself on first start.

## usage

```
autohdr-rs.exe                      run in the tray, this is the normal mode
autohdr-rs.exe verify-config        check the config file and report problems
autohdr-rs.exe --config <path>      use another config file
autohdr-rs.exe --help
```

## config

`autohdr.toml` next to the exe stores programs, displays and the interface
language. A default file is created on first start. You can change it from the
tray menu or edit it by hand.

See [Configuration](docs/CONFIG-en.md) for the full guide ([中文](docs/CONFIG.md)).

## build

```
cargo build --release
```

Single exe, no runtime dependency. Rust 1.88 or newer is required.

## notes

- Polling interval is 500 ms (`src/watcher.rs`). HDR follows the display target
  state, so sleep/resume and hot plug are re-applied when the set of connected
  displays changes.
- `DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE` (16) is used first, falling back to
  `SET_ADVANCED_COLOR_STATE` (10) on systems older than Windows 11 24H2.
