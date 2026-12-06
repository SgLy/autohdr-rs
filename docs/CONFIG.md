中文 | [English](CONFIG-en.md) · [返回 README](../README.md)

# 配置

配置文件是位于 exe 同目录下的 `autohdr.toml`。它记录程序规则、显示器选择和界面语言；文件不存在时会在首次启动创建。你可以通过托盘菜单修改配置，也可以手动编辑。

## 程序

每个程序一个 `[[program]]` 块：只要列出的任一进程在运行，HDR 就保持开启；最后一个进程退出后关闭。

```toml
[[program]]
exe = "Cyberpunk2077"  # 进程名，`.exe` 可省略，大小写不敏感
display = 12345678901234567  # 可选，取 <AvailableDisplays> 里的 id；省略表示所有显示器
```

进程名保留配置或进程列表中的原始拼写；匹配时不区分大小写，并忽略末尾的 `.exe`。

`display` 是可选的显示器 id，由适配器 LUID 与目标 id 合成，稳定但可能是一个很大的整数；请直接复制 `<AvailableDisplays>` 注释块里的 id，不要手写。

## 界面语言

`language` 选择界面语言：`default` 表示跟随系统，其他值必须是 `<AvailableLanguages>` 里的某个 code。首次启动会写入该键，从菜单切换语言时也会重写。

## 生成的注释块

两个注释块保存程序每次启动都会刷新的数据：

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

标签名以 PascalCase 书写；读取匹配时不区分大小写，并忽略标签内的空格。会原地更新第一个匹配的块（替换其中全部内容）；若某对标签缺失，则把该块插入文件最顶部。内容已经是最新时不会写任何东西。

## 编辑

从菜单做的任何修改都经过 `toml_edit`，因此手写的注释、空行和块的顺序都会保留；新条目追加时自带空行。未知键属于硬错误，会显示在托盘提示里——这正是 `verify-config` 存在的原因。
