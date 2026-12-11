"""Check entry point syntax and startup imports without executing them."""

import ast
import importlib.machinery as machinery
import importlib.metadata as metadata
import pathlib
import resource
import sys


def resolvable(name, search_path):
    pieces = name.split(".")
    spec = machinery.BuiltinImporter.find_spec(pieces[0])
    if spec is None:
        spec = machinery.FrozenImporter.find_spec(pieces[0])
    if spec is None:
        spec = machinery.PathFinder.find_spec(pieces[0], search_path)
    for index in range(1, len(pieces)):
        if spec is None or spec.submodule_search_locations is None:
            return False
        spec = machinery.PathFinder.find_spec(
            ".".join(pieces[: index + 1]), spec.submodule_search_locations
        )
    return spec is not None


def main():
    memory_limit = 256 * 1024 * 1024
    resource.setrlimit(resource.RLIMIT_AS, (memory_limit, memory_limit))
    revision = pathlib.Path(sys.argv[1])
    venv_lib = revision / "venv" / "lib"
    packages = venv_lib / f"python{sys.version_info.major}.{sys.version_info.minor}" / "site-packages"
    if not packages.is_dir():
        return 4
    for pin in sys.argv[2:]:
        name, version = pin.split("==", 1)
        distributions = metadata.Distribution.discover(name=name, path=[str(packages)])
        if not any(distribution.version == version for distribution in distributions):
            return 4

    source = revision / "src"
    entry = source / "run.py"
    tree = ast.parse(entry.read_bytes(), filename="run.py")
    compile(tree, "run.py", "exec")
    search_path = [str(source), *sys.path, str(packages)]
    for node in tree.body:
        if isinstance(node, ast.Import):
            modules = [alias.name for alias in node.names]
        elif isinstance(node, ast.ImportFrom) and node.level == 0 and node.module:
            modules = [node.module]
        else:
            continue
        if not all(resolvable(name, search_path) for name in modules):
            return 3
    return 0


raise SystemExit(main())
