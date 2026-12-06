English | [中文](CONFIG.md) · [Back to README](../README-en.md)

# Configuration

`autohdr.toml` next to the exe stores programs, displays and the interface language. A default file is created on first start. You can change it from the tray menu or edit it by hand.

## Programs

One `[[program]]` block per program. HDR is on while any listed process runs and off once the last one exits.

```toml
[[program]]
exe = "Cyberpunk2077"  # process name, `.exe` optional, case insensitive
display = 12345678901234567  # optional, one id from <AvailableDisplays>; omit for every display
```

Process names keep the spelling they have in the config or in the process list; matching is case insensitive and ignores a trailing `.exe`.

`display` is an optional display id derived from the adapter LUID and the target id. It is stable but can be a very large integer; copy the id from the `<AvailableDisplays>` comment block instead of writing one by hand.

## Interface language

`language` selects the interface language: `default` follows Windows, anything else must be one of the codes in `<AvailableLanguages>`. The key is written on first start and rewritten when the language is changed from the menu.

## Generated blocks

Two comment blocks hold data the app refreshes on every start:

```toml
# <AvailableLanguages>
#   default - Follow system
#   en - English
#   zh-CN - 简体中文
# </AvailableLanguages>

# <AvailableDisplays>
#   12345678901234567 - R27U81
# </AvailableDisplays>
```

Tag names are written in PascalCase; matching on read is case insensitive and ignores spaces inside the tags. The first matching pair is updated in place, everything inside it is replaced. When a pair is missing, the block is put at the very top of the file. Nothing is written when the content is already up to date.

## Editing

Changing anything from the menu goes through `toml_edit`, so hand written comments, blank lines and the order of the blocks survive; new entries are appended with a blank line of their own. Unknown keys are a hard error and show up in the tray tooltip, which is why `verify-config` exists.
