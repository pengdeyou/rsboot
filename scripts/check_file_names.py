#!/usr/bin/env python3
"""检查「文件名 = 该文件主类型名（PascalCase）」这条约定。

约定本身写在 README（源码文件命名）一节里，这里只是把它变成可执行的检查，
免得后来新增的文件慢慢漂回去。四道检查：

1. `src/`、`tests/`、`benches/`、`examples/` 下的 `.rs` 文件名首字母必须大写
   （`lib.rs`、`main.rs`、`mod.rs` 例外，它们是 Cargo/rustc 认的名字）。
2. 文件里定义了顶层 `struct`/`enum`/`trait`/`union` 时，文件名必须等于其中之一。
3. 一类一文件：`src/` 下一个文件里 `pub` 的顶层类型只能有一个（`pub(crate)` 等
   内部可见性不算）。模块文件（`lib.rs`/`mod.rs`/`main.rs`）天然是聚合的，不查。
4. 每个 `#[path = "Xxx.rs"] mod yyy` 里的模块标识符必须是 snake_case，且目标文件
   真实存在；普通 `mod yyy` 同理。

用法：python3 scripts/check_file_names.py [仓库根目录]
"""

import os
import re
import sys

SKIP_STEMS = {"lib", "main", "mod"}
SCAN_DIRS = ("src", "tests", "benches", "examples")

# 模块聚合文件：名字来自它承载的概念/模块，而不是某一个类型。
# 加一条都要写清理由，这份清单越短越好。
AGGREGATE_FILES = {
    # impl App 的生命周期分册（启动/关闭/异常回退），按阶段命名而不是按类型
    "src/runtime/app/Lifecycle.rs",
    # impl Worker 的分册（连接多路复用、协程推进、连接借调）
    "src/server/Worker.rs",
    # mn::co 的宿主：extern "C" 声明 + 栈池 + #[path] 子模块挂载
    "src/server/mn/Co.rs",
    # HTML→Markdown 的模块级 API 是函数（to_markdown/text_blocks），Renderer 是实现细节
    "crates/rsboot-claw/src/Markdown.rs",
    # TLS 1.2 分册：模块级 API 是 handshake()，Error12 只是这一版的专属错误类型
    "crates/rsboot-claw/src/tls/Tls12.rs",
    # 协程式 socket I/O 分册：read/write_some/install_db_hooks 是模块级 API，
    # CoReader 只是给 BufReader 的适配器
    "src/server/mn/Net.rs",
}

# 「一类一文件」的例外：同一个类型按平台各写一份（unix/kqueue、windows/IOCP），
# 拆成两个文件反而要各自维护 `#[cfg]` 挂载。
MULTI_TYPE_FILES = {
    # `Waker`/`PollSet` 在 unix 与 windows 各一份实现，共处一个 `#[cfg]` 家族
    "src/server/PollSet.rs",
}

TYPE_RE = re.compile(
    r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?(?:unsafe[ \t]+)?"
    r"(?:struct|enum|trait|union)[ \t]+([A-Za-z_][A-Za-z0-9_]*)",
    re.M,
)
PUB_TYPE_RE = re.compile(
    r"^[ \t]*pub[ \t]+(?:unsafe[ \t]+)?"
    r"(?:struct|enum|trait|union)[ \t]+([A-Za-z_][A-Za-z0-9_]*)",
    re.M,
)
MOD_RE = re.compile(
    r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+([A-Za-z_][A-Za-z0-9_]*)",
    re.M,
)
PATH_ATTR_RE = re.compile(r'^[ \t]*#[ \t]*path[ \t]*=[ \t]*"([^"]+)"', re.M)


def mask(text):
    """把注释与字符串内容抹成空格（保留换行），这样正则不会看到它们里面的伪类型。"""
    out = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if c == "/" and i + 1 < n and text[i + 1] == "/":
            j = text.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif c == "/" and i + 1 < n and text[i + 1] == "*":
            j = text.find("*/", i + 2)
            j = n if j < 0 else j + 2
            out.append("".join("\n" if ch == "\n" else " " for ch in text[i:j]))
            i = j
        elif c == "r" and i + 1 < n and text[i + 1] in '#"':
            m = re.match(r'r(#*)["]', text[i:])
            if m is None:
                out.append(c)
                i += 1
                continue
            end = '"' + m.group(1)
            j = text.find(end, i + len(m.group(0)))
            j = n if j < 0 else j + len(end)
            out.append("".join("\n" if ch == "\n" else " " for ch in text[i:j]))
            i = j
        elif c == '"':
            j = i + 1
            while j < n:
                if text[j] == "\\":
                    j += 2
                    continue
                if text[j] == '"':
                    j += 1
                    break
                j += 1
            out.append("".join("\n" if ch == "\n" else " " for ch in text[i:j]))
            i = j
        else:
            out.append(c)
            i += 1
    return "".join(out)


def source_dirs(root):
    dirs = []
    for name in SCAN_DIRS:
        d = os.path.join(root, name)
        if os.path.isdir(d):
            dirs.append(d)
    crates = os.path.join(root, "crates")
    if os.path.isdir(crates):
        for c in sorted(os.listdir(crates)):
            for name in SCAN_DIRS:
                d = os.path.join(crates, c, name)
                if os.path.isdir(d):
                    dirs.append(d)
    return dirs


def path_modules(lines):
    """返回 [(目标文件, 模块名, 行号)]：[path] 属性的目标在下一段紧跟的 mod 声明里。"""
    pairs = []
    for idx, line in enumerate(lines):
        m = PATH_ATTR_RE.match(line)
        if m is None:
            continue
        for k in range(idx + 1, min(idx + 6, len(lines))):
            mm = MOD_RE.match(lines[k])
            if mm is not None:
                pairs.append((m.group(1), mm.group(1), k + 1))
                break
            if lines[k].strip().startswith(("mod ", "pub mod ", "pub(crate) mod ")):
                break
    return pairs


def check(root):
    problems = []
    for d in source_dirs(root):
        for dirpath, dirnames, files in os.walk(d):
            # 构建产物里会有 bindgen 生成的 .rs，不是我们的源码
            dirnames[:] = [x for x in dirnames if x not in ("target", ".git")]
            # examples/ 下的子目录是完整的小项目（rsboot-demo 那种），
            # 它有自己的分层与命名习惯，不套这里的约定
            if os.path.basename(d) == "examples":
                dirnames[:] = []
            for fname in sorted(files):
                if not fname.endswith(".rs"):
                    continue
                path = os.path.join(dirpath, fname)
                stem = fname[:-3]
                if stem in SKIP_STEMS:
                    continue
                text = open(path, encoding="utf-8").read()
                masked = mask(text)
                rel = os.path.relpath(path, root)
                in_src = "src" in rel.split(os.sep)

                if not stem[:1].isupper():
                    problems.append(f"{rel}: 文件名不是 PascalCase")

                # 测试/示例/基准里的 struct 多是夹具，不要求与文件名同名；
                # 源码树才要求"文件名 = 主类型名"。
                if not in_src or rel.replace(os.sep, "/") in AGGREGATE_FILES:
                    continue

                publics = PUB_TYPE_RE.findall(masked)
                if len(publics) > 1 and rel.replace(os.sep, "/") not in MULTI_TYPE_FILES:
                    problems.append(
                        f"{rel}: 一类一文件，但这里有多个 pub 类型 {sorted(publics)}"
                    )

                types = set(TYPE_RE.findall(masked))
                if types and stem not in types:
                    problems.append(
                        f"{rel}: 顶层类型 {sorted(types)}，没有与文件名同名的那一个"
                    )

                for mod in MOD_RE.findall(masked):
                    if mod != mod.lower():
                        problems.append(f"{rel}: 模块标识符 {mod} 不是 snake_case")

                for target, mod, line in path_modules(masked.split("\n")):
                    if mod != mod.lower():
                        problems.append(
                            f"{rel}:{line}: 模块标识符 {mod} 不是 snake_case"
                        )
                    head = target.split("/")[0]
                    base = head if head.endswith(".rs") else target
                    if not os.path.isfile(os.path.join(dirpath, base)):
                        problems.append(
                            f"{rel}:{line}: #[path = \"{target}\"] 指向的文件不存在"
                        )
    return problems


def main():
    root = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(os.path.dirname(__file__)))
    problems = check(root)
    for p in problems:
        print(p)
    if problems:
        print(f"\n共 {len(problems)} 处不符合「文件名 = 主类型名」约定", file=sys.stderr)
        return 1
    print("文件命名检查通过")
    return 0


if __name__ == "__main__":
    sys.exit(main())
