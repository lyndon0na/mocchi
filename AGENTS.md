## 界面测试

需要点击、键盘输入、截图或真实 Wayland 合成器行为的界面测试，按
[`docs/ui-testing.md`](docs/ui-testing.md) 使用项目 Toolbox 中 `agent-kwin` 的
隔离虚拟 KWin 会话执行。

## Git 提交信息规范

所有提交信息遵循
[Conventional Commits 1.0.0](https://www.conventionalcommits.org/zh-hans/v1.0.0/)。
规范中的 MUST、SHOULD 等词按 RFC 2119 理解。

提交信息结构：

```text
<type>[optional scope][!]: <description>

[optional body]

[optional footer(s)]
```

### 格式要求

- 提交必须以类型开头。类型是名词，后接可选的括号范围、可选的 `!`、必需的冒号
  和一个空格，再接描述。例如：`feat: add image preview`、
  `fix(api): correct request retries`。
- 描述必须紧跟在冒号和一个空格之后，简明说明本次改动。提交信息统一使用英文。
  描述不加句号；代码标识符、协议名和产品名保留原文。
- `fix` 表示修复 bug，对应语义化版本的 PATCH；`feat` 表示新增功能，对应 MINOR；
  破坏性变更对应 MAJOR。
- 范围是可选的，必须写在类型后的括号中，使用一个描述代码模块的名词，例如
  `feat(parser): support array parsing`。
- 正文是可选的。需要正文时，必须在描述后空一行；正文是自由格式，可以由任意多个
  换行分隔的段落组成，用于说明改动原因、影响和必要的实现细节。
- 脚注是可选的。需要脚注时，必须在正文后空一行；如果没有正文，则直接在描述后
  空一行。每个脚注由 token 开头，后接 `: ` 或 ` #`，再接值，例如
  `Reviewed-by: Z`、`Refs: #123`。
- 除 `BREAKING CHANGE` 外，token 中的空格可以用 `-` 代替，例如 `Acked-by`。
  `BREAKING CHANGE` 必须保持大写；`BREAKING-CHANGE` 是允许的同义词。
- 破坏性变更必须在类型或范围后的冒号前加 `!`，或者在脚注中写
  `BREAKING CHANGE: <说明>`，两者可以同时使用。使用 `!` 时可以省略
  `BREAKING CHANGE:` 脚注，但描述必须说明破坏性变更。破坏性变更可以出现在任何
  类型的提交中。
- 除 `feat` 和 `fix` 外允许使用其他类型，例如 `build`、`chore`、`ci`、`docs`、
  `style`、`refactor`、`perf` 和 `test`；这些类型不隐含语义化版本变更，除非包含
  破坏性变更。
- `type` 统一使用小写英文。一次提交只包含一个逻辑改动，避免 `update`、`misc`、
  `changes` 这类笼统描述。

### 示例

```text
feat: support dragging items within the file page
fix: clear file page filters on sign-out
refactor: determine image preview entry by item type
build: automatically install codecs-extra for Flatpak
docs: clarify commit message guidelines
```

带正文和脚注：

```text
fix: prevent request races

Introduce request IDs and record the latest request, ignoring stale responses. Remove the timeout logic that is no longer needed.

Reviewed-by: Z
Refs: #123
```

破坏性变更：

```text
feat!: adopt new configuration object structure

BREAKING CHANGE: Remove `extends`; use `extendsFrom` instead.
```
