#!/usr/bin/env python3
"""检查 Rust 官方命名规范在源码树里是否成立。

约定：文件名 = 模块名，全部 snake_case；不再用 `#[path]` 做大小写桥接。
四道检查：

1. `src/`、`tests/`、`benches/`、`examples/` 下的 `.rs` 文件名必须是 snake_case
   （`lib.rs`、`main.rs`、`mod.rs`、`build.rs` 例外，它们是 Cargo/rustc 认的名字）。
2. 每个 `mod x;` 都必须在同目录找到 `x.rs` 或 `x/`（大小写**精确**匹配）。
   这条正是 Linux 上 E0583 的根源：macOS 不区分大小写，本地永远看不出来。
3. 一类一文件：`src/` 下一个文件里 `pub` 的顶层类型只能有一个（`pub(crate)` 等
   内部可见性不算）。模块聚合文件（`lib.rs`/`mod.rs`/`main.rs`）天然是聚合的，不查。
4. 不允许再出现 `#[path = "..."]`：文件名与模块名一致之后它没有存在理由，
   出现即说明命名漂了。

用法：python3 scripts/check_file_names.py [仓库根目录]
"""

import os
import re
import sys

SKIP_STEMS = {"lib", "main", "mod", "build"}
SCAN_DIRS = ("src", "tests", "benches", "examples")

# 「一类一文件」的例外：同一个类型按平台各写一份，拆开反而要各自维护 `#[cfg]` 挂载。
MULTI_TYPE_FILES = {"src/server/poll.rs"}

PUB_TYPE_RE = re.compile(
    r"^[ \t]*pub[ \t]+(?:unsafe[ \t]+)?"
    r"(?:struct|enum|trait|union)[ \t]+([A-Za-z_][A-Za-z0-9_]*)",
    re.M,
)
MOD_RE = re.compile(
    r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+([A-Za-z_][A-Za-z0-9_]*)[ \t]*;[ \t]*$", re.M
)
PATH_ATTR_RE = re.compile(r'^[ \t]*#[ \t]*path[ \t]*=[ \t]*"([^"]+)"', re.M)
SNAKE_RE = re.compile(r"^[a-z_][a-z0-9_]*$")


def mask(text):
    """把注释与字符串内容抹成空格（保留换行），正则不会看到它们里面的伪代码。"""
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


def module_dir(path):
    """这个 .rs 文件承载的子模块放在哪：模块文件看自己目录，普通文件看同名目录。"""
    parent = os.path.dirname(path)
    stem = os.path.basename(path)[:-3]
    if stem in ("lib", "main", "mod"):
        return parent
    cand = os.path.join(parent, stem)
    return cand if os.path.isdir(cand) else parent


def check(root):
    problems = []
    for d in source_dirs(root):
        for dirpath, dirnames, files in os.walk(d):
            dirnames[:] = [x for x in dirnames if x not in ("target", ".git")]
            # examples/ 下的子目录是完整的小项目（rsboot-demo 那种），不套这里的约定
            if os.path.basename(d) == "examples":
                dirnames[:] = []
            listing = set(os.listdir(dirpath))
            for fname in sorted(files):
                if not fname.endswith(".rs"):
                    continue
                path = os.path.join(dirpath, fname)
                stem = fname[:-3]
                rel = os.path.relpath(path, root)
                if stem in SKIP_STEMS:
                    continue
                text = open(path, encoding="utf-8").read()
                masked = mask(text)

                if not SNAKE_RE.match(stem):
                    problems.append(f"{rel}: 文件名不是 snake_case")

                if PATH_ATTR_RE.search(masked):
                    problems.append(f"{rel}: 还在用 #[path]，文件名应当等于模块名")

                mdir = module_dir(path)
                mlisting = set(os.listdir(mdir)) if os.path.isdir(mdir) else set()
                for mod in MOD_RE.findall(masked):
                    if f"{mod}.rs" not in mlisting and mod not in mlisting:
                        problems.append(
                            f"{rel}: mod {mod}; 找不到同目录的 {mod}.rs（大小写必须精确，"
                            "Linux 上会直接 E0583）"
                        )

                rel_posix = rel.replace(os.sep, "/")
                if "src" in rel_posix.split("/") and rel_posix not in MULTI_TYPE_FILES:
                    pubs = PUB_TYPE_RE.findall(masked)
                    if len(pubs) > 1:
                        problems.append(
                            f"{rel}: 一类一文件，但这里有多个 pub 类型 {sorted(pubs)}"
                        )
    return problems


def main():
    root = os.path.abspath(
        sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(os.path.dirname(__file__))
    )
    problems = check(root)
    for p in problems:
        print(p)
    if problems:
        print(f"\n共 {len(problems)} 处不符合「文件名 = 模块名」约定", file=sys.stderr)
        return 1
    print("文件命名检查通过")
    return 0


if __name__ == "__main__":
    sys.exit(main())
