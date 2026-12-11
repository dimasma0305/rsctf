"""Check entry point syntax and startup imports without executing them."""

import ast
import importlib.machinery as machinery
import importlib.metadata as metadata
import pathlib
import resource
import sys


def resolvable(name, search_path):
    pieces = name.split(".")
    # Some standard-library modules register aliases without a package path.
    if pieces[0] in sys.stdlib_module_names and sys.modules.get(name) is not None:
        return True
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


def validate_pins(pins, packages):
    # -S disables site initialization. Load the platform's version parser
    # without processing .pth files or importing from the checker environment.
    sys.path.append("/usr/lib/python3/dist-packages")
    try:
        from packaging.specifiers import InvalidSpecifier, Specifier
        from packaging.version import InvalidVersion
    except ImportError:
        return 5
    finally:
        sys.path.pop()

    try:
        for pin in pins:
            name, version = pin.split("==", 1)
            expected = Specifier("==" + version)
            distributions = metadata.Distribution.discover(name=name, path=[str(packages)])
            if not any(expected.contains(distribution.version) for distribution in distributions):
                return 4
    except (InvalidSpecifier, InvalidVersion):
        return 4
    return 0


def main():
    memory_limit = 256 * 1024 * 1024
    resource.setrlimit(resource.RLIMIT_AS, (memory_limit, memory_limit))
    revision = pathlib.Path(sys.argv[1])
    venv_lib = revision / "venv" / "lib"
    packages = venv_lib / f"python{sys.version_info.major}.{sys.version_info.minor}" / "site-packages"
    if not packages.is_dir():
        return 4
    if pins := sys.argv[2:]:
        if failure := validate_pins(pins, packages):
            return failure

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
