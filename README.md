中文 | [English](README-en.md)

# AutoHDR

在指定程序运行时自动在指定显示器上打开 Windows HDR，并在最后一个匹配程序退出后
关闭。

## 用法

```
autohdr-rs.exe                      驻留托盘运行，即常规模式
autohdr-rs.exe verify-config        检查配置文件并报告问题
autohdr-rs.exe --config <path>      使用其他配置文件
autohdr-rs.exe --help
```

## 配置

配置文件是位于 exe 同目录下的 `autohdr.toml`，用于配置指定程序、显示器及界面语言。若文件不存在，运行时会创建一份默认配置。你可以通过托盘菜单修改配置，也可以手动编辑配置文件。

完整说明见 [配置文件](docs/CONFIG.md)（[English](docs/CONFIG-en.md)）。

## 构建

```
cargo build --release
```

产物是单 exe，无运行时依赖；需要 Rust 1.88 或更新版本。

## 备注

- 轮询间隔为 500 ms（`src/watcher.rs`）。HDR 跟随显示器的目标状态，因此睡眠/
  唤醒、热插拔导致已连接显示器集合变化时，会重新应用。
- 优先使用 `DISPLAYCONFIG_DEVICE_INFO_SET_HDR_STATE`（16），在早于 Windows 11
  24H2 的系统上回退到 `SET_ADVANCED_COLOR_STATE`（10）。
