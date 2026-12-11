"""Check entry point syntax and startup imports without executing them."""

import ast
import importlib.machinery as machinery
import importlib.metadata as metadata
import pathlib
import resource
import sys


def resolvable(name, search_path):
    # An import hook or an initializer can supply a submodule dynamically.
    # Checking past the root would require executing code from the checker venv.
    root = name.partition(".")[0]
    return (
        machinery.BuiltinImporter.find_spec(root)
        or machinery.FrozenImporter.find_spec(root)
        or machinery.PathFinder.find_spec(root, search_path)
    ) is not None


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
