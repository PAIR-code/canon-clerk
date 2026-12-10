#!/usr/bin/env python3
# Copyright 2026 Google LLC
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     https://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
"""
Deterministic syntax and stdlib-only import checker for repository Python scripts.
"""

import ast
import py_compile
import sys
import tempfile
from pathlib import Path

FORBIDDEN_DYNAMIC_IMPORTS = {"__import__", "import_module"}


def collect_sibling_modules(script_dir: Path) -> set[str]:
    """Returns module names of local Python files/packages alongside the script."""
    siblings = {p.stem for p in script_dir.glob("*.py") if p.is_file()}
    for child in script_dir.iterdir():
        if child.is_dir() and (child / "__init__.py").is_file():
            siblings.add(child.name)
    return siblings


def check_file(path: Path) -> list[str]:
    """Validates Python syntax and enforces stdlib-only static imports."""
    errors: list[str] = []

    with tempfile.NamedTemporaryFile(suffix=".pyc") as tmp_pyc:
        try:
            py_compile.compile(str(path), cfile=tmp_pyc.name, doraise=True)
        except py_compile.PyCompileError as err:
            errors.append(f"{path}: syntax error: {err}")
            return errors

    source = path.read_text(encoding="utf-8")
    tree = ast.parse(source, filename=str(path))
    allowed_modules = sys.stdlib_module_names | collect_sibling_modules(path.parent)

    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                top_level = alias.name.split(".", 1)[0]
                if top_level not in allowed_modules:
                    errors.append(
                        f"{path}:{node.lineno}: non-stdlib import '{alias.name}' is forbidden"
                    )
        elif isinstance(node, ast.ImportFrom):
            if node.level == 0 and node.module:
                top_level = node.module.split(".", 1)[0]
                if top_level not in allowed_modules:
                    errors.append(
                        f"{path}:{node.lineno}: non-stdlib import from '{node.module}' is forbidden"
                    )
            for alias in node.names:
                if alias.name in FORBIDDEN_DYNAMIC_IMPORTS:
                    errors.append(
                        f"{path}:{node.lineno}: dynamic import escape hatch '{alias.name}' is forbidden"
                    )
        elif isinstance(node, ast.Call):
            if isinstance(node.func, ast.Name) and node.func.id in FORBIDDEN_DYNAMIC_IMPORTS:
                errors.append(
                    f"{path}:{node.lineno}: dynamic import call '{node.func.id}()' is forbidden"
                )
            elif isinstance(node.func, ast.Attribute) and node.func.attr in FORBIDDEN_DYNAMIC_IMPORTS:
                errors.append(
                    f"{path}:{node.lineno}: dynamic import call '.{node.func.attr}()' is forbidden"
                )

    return errors


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print("Usage: check_python_stdlib.py <script.py> [...]", file=sys.stderr)
        return 2

    all_errors: list[str] = []
    for raw_path in argv[1:]:
        path = Path(raw_path)
        if not path.is_file():
            all_errors.append(f"{path}: file not found")
            continue
        all_errors.extend(check_file(path))

    if all_errors:
        for err in all_errors:
            print(f"FAIL: {err}", file=sys.stderr)
        return 1

    print(
        f"Python stdlib check passed: {len(argv) - 1} file(s) compiled cleanly with stdlib-only imports."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
