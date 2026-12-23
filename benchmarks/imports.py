"""Which module an import names, read without deslop's resolver.

The scorecard uses this to check the edges deslop reports against the import
statements themselves. It reads only imports, so it can miss an edge that has
none, such as a method called on a value; it does not make one up.
"""

import ast
import functools
import json
import os
import pathlib
import re

SOURCE = (".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs")
IMPORT = re.compile(
    r"""(?:^|[;\s])(?:import|export)\s+(?:type\s+)?(?P<names>[^'";]*?)\s*from\s*['"](?P<from>[^'"]+)['"]"""
    r"""|\bimport\s*\(\s*['"](?P<lazy>[^'"]+)['"]"""
    r"""|\brequire\s*\(\s*['"](?P<required>[^'"]+)['"]""",
    re.M,
)


@functools.lru_cache(None)
def read(path):
    return path.read_text(errors="replace")


class Python:
    """The modules of one workspace, by dotted name."""

    def __init__(self, root):
        self.root = root
        self.files = {}
        for path in root.rglob("*.py"):
            parts = list(path.relative_to(root).with_suffix("").parts)
            if parts[0] == "src":
                parts = parts[1:]
            if parts and parts[-1] == "__init__":
                parts = parts[:-1]
            self.files.setdefault(".".join(parts), path)
        self.names = {path: name for name, path in self.files.items()}

    @functools.lru_cache(None)
    def imported(self, path):
        """By local name, the (module, name) each import of `path` names."""
        module = self.names.get(path, "")
        package = module if path.name == "__init__.py" else module.rpartition(".")[0]
        found = {}
        for node in ast.walk(ast.parse(read(path))):
            if isinstance(node, ast.Import):
                for name in node.names:
                    found[name.asname or name.name] = (name.name, None)
            elif isinstance(node, ast.ImportFrom):
                base = node.module or ""
                if node.level:
                    above = package.split(".")[: len(package.split(".")) - node.level + 1]
                    base = ".".join([*above, *filter(None, [node.module])])
                for name in node.names:
                    local = f"* {base}" if name.name == "*" else name.asname or name.name
                    found[local] = (base, name.name)
        return found

    @functools.lru_cache(None)
    def stars(self, path):
        """The modules that `path` imports everything of."""
        names = self.imported(path)
        return [module for local, (module, name) in names.items() if name == "*"]

    @functools.lru_cache(None)
    def defines(self, path):
        """The names that `path` gives a value at its top level."""
        found = set()
        for node in ast.parse(read(path)).body:
            if isinstance(node, (ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)):
                found.add(node.name)
            elif isinstance(node, ast.Assign):
                found |= {target.id for target in node.targets if isinstance(target, ast.Name)}
        return found

    def defining(self, module, name, seen=()):
        """The module that defines `name`, past those that re-export it."""
        if name and f"{module}.{name}" in self.files:
            return f"{module}.{name}"
        path = self.files.get(module)
        if not path or not name or (module, name) in seen:
            return module
        seen = (*seen, (module, name))
        again = self.imported(path).get(name)
        if again:
            return self.defining(*again, seen)
        if name not in self.defines(path):
            for star in self.stars(path):
                origin = self.defining(star, name, seen)
                if origin in self.files and name in self.defines(self.files[origin]):
                    return origin
        return module

    @functools.lru_cache(None)
    def targets(self, path):
        return {self.defining(*target) for target in self.imported(path).values()}


class TypeScript:
    """The files of one workspace, by package name and path."""

    def __init__(self, root):
        self.root = root
        self.packages = {}
        for manifest in root.rglob("package.json"):
            if "node_modules" in manifest.parts:
                continue
            try:
                name = json.loads(read(manifest).lstrip("\ufeff")).get("name")
            except (json.JSONDecodeError, AttributeError):
                continue
            self.packages.setdefault(name or manifest.parent.name, manifest.parent)
        self.paths = []
        for config in [*root.glob("tsconfig*.json"), *root.glob("packages/*/tsconfig*.json")]:
            for alias, target in re.findall(r'"([^"\n]+)"\s*:\s*\[\s*"([^"\n]+)"', read(config)):
                if "/" in target:
                    self.paths.append((alias, config.parent, target))

    def name(self, path):
        """The name deslop gives the module of the file at `path`."""
        inner = [(len(d.parts), n, d) for n, d in self.packages.items() if d in path.parents]
        if not inner:
            return ""
        _, name, directory = max(inner, key=lambda found: found[0])
        parts = list(path.relative_to(directory).parts)
        stem = parts.pop().split(".")
        stem = ".".join(stem[:-1])
        return "/".join([name, *parts, *([stem] if stem != "index" else [])])

    def file(self, base):
        base = pathlib.Path(os.path.normpath(base))
        stem = base.with_suffix("") if base.suffix in SOURCE else base
        candidates = [base, *(stem.parent / (stem.name + s) for s in SOURCE)]
        candidates += [base / ("index" + s) for s in SOURCE]
        return next((c for c in candidates if c.suffix in SOURCE and c.is_file()), None)

    def resolve(self, path, specifier):
        if specifier.startswith("."):
            return self.file(path.parent / specifier)
        for alias, directory, target in self.paths:
            start = alias.removesuffix("*")
            if specifier.startswith(start) if alias.endswith("*") else specifier == alias:
                found = self.file(directory / target.replace("*", specifier[len(start) :]))
                if found:
                    return found
        for name, directory in self.packages.items():
            if specifier == name:
                return self.file(directory / "src") or self.file(directory)
            if name and specifier.startswith(name + "/"):
                return self.file(directory / specifier[len(name) + 1 :])
        return None

    @functools.lru_cache(None)
    def imports(self, path):
        found = []
        for match in IMPORT.finditer(read(path)):
            specifier = match["from"] or match["lazy"] or match["required"]
            names = re.findall(r"([\w$]+)(?:\s+as\s+([\w$]+))?", match["names"] or "")
            to = self.resolve(path, specifier)
            if to:
                found.append((to, {local or name: name for name, local in names}, "*" in (match["names"] or "*")))
        return found

    def defining(self, path, name, seen=()):
        """The files that `name` of `path` can be written in, past re-exports."""
        found = {path}
        if path in seen:
            return found
        for to, names, everything in self.imports(path):
            if name in names:
                found |= self.defining(to, names[name], (*seen, path))
            elif everything and path.stem == "index":
                found |= self.defining(to, name, (*seen, path))
        return found

    @functools.lru_cache(None)
    def targets(self, path):
        found = set()
        for to, names, _ in self.imports(path):
            found.add(self.name(to))
            for name in names.values():
                found |= {self.name(file) for file in self.defining(to, name)}
        return found


def inside(module, outer, separator):
    return module == outer or module.startswith(outer + separator)
