#!/usr/bin/env python3
"""Install, restore, and call a Python wheel from native Saanru without a registry."""
import os
import shlex
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile


SAANRU = Path(sys.argv[1] if len(sys.argv) > 1 else 'target/release/saanru').resolve()
PROGRAM = '''mod std;
use std::result::Result;

fn test_python_package() {
    let value = std::py::call("saanru_py_sample", "Pair.sum", "[15,27]");
    match value {
        Result::Ok(s) => assert(s == "42", "wrong sum"),
        Result::Err(e) => assert(false, e),
    }
}

fn main() -> Result<(), String> {
    let worker = spawn(test_python_package);
    test_python_package();
    join(worker);
    assert(std::py::call("os", "getpid", "[]")? == int_to_str(process_id()), "Python must run in process");
    println(std::py::call("saanru_py_sample", "state", "[]")?);
    println(std::py::call("saanru_py_sample", "state", "[]")?);
    println(std::py::call("saanru_py_sample", "later", "[3]")?);
    println(std::py::call("builtins", "print", "[1]")?);
    println(std::py::call("saanru_py_sample", "echo", "[{\\"text\\":\\"é';$x\\",\\"items\\":[null,true,1]}]")?);
    match std::py::call("saanru_py_sample", "stop", "[]") {
        Result::Err(e) => println(e), Result::Ok(_) => println("missing exception")
    }
    match std::py::call("saanru_py_sample", "echo", "{}") {
        Result::Err(e) => println(e), Result::Ok(_) => println("missing argument error")
    }
    match std::py::call("saanru_py_sample", "echo", "[NaN]") {
        Result::Err(e) => println(e), Result::Ok(_) => println("missing JSON error")
    }
    let shared: i64 = python::saanru_py_sample.state();
    println("shared runtime", shared);
    Result::Ok(())
}
'''
EXPECTED = '''1
2
9
1
null
{"text":"\\u00e9';$x","items":[null,true,1]}
SystemExit: stop
TypeError: Python arguments must be a JSON array
ValueError: invalid JSON number: NaN
shared runtime 3
'''


def wheel(directory):
    name = 'saanru_py_sample'
    dist = name + '-1.0.dist-info/'
    files = {
        name + '.py': '''count = 0
class Pair:
    @staticmethod
    def sum(a, b): return a + b
def state():
    global count
    count += 1
    return count
def echo(value): return value
async def later(n):
    import asyncio
    await asyncio.sleep(0)
    return n * n
def stop(): raise SystemExit("stop")
''',
        dist + 'METADATA': 'Metadata-Version: 2.1\nName: saanru-py-sample\nVersion: 1.0\n',
        dist + 'WHEEL': 'Wheel-Version: 1.0\nGenerator: saanru\nRoot-Is-Purelib: true\nTag: py3-none-any\n',
    }
    filename = directory / (name + '-1.0-py3-none-any.whl')
    with zipfile.ZipFile(filename, 'w') as archive:
        for path, data in files.items():
            archive.writestr(path, data)
        archive.writestr(dist + 'RECORD', ''.join(p + ',,\n' for p in [*files, dist + 'RECORD']))
    return filename


with tempfile.TemporaryDirectory(prefix='saanru python packages ') as tmp:
    root = Path(tmp).resolve()
    (root / 'src').mkdir()
    (root / 'vendor wheels').mkdir()
    local = wheel(root / 'vendor wheels')
    (root / 'saanru.toml').write_text('[package]\nname = "app"\nentry = "src/main.snru"\n')
    (root / 'src/main.snru').write_text(PROGRAM)
    env = dict(os.environ, PIP_NO_INDEX='1', PIP_FIND_LINKS=local.parent.as_uri(), PIP_CONFIG_FILE=os.devnull)

    def saanru(*args, ok=True, cwd=root):
        proc = subprocess.run([SAANRU, *args], cwd=cwd, env=env, text=True, capture_output=True, timeout=600)
        assert (proc.returncode == 0) == ok, (args, proc.returncode, proc.stdout, proc.stderr)
        return proc

    # Selecting a Python for venv creation works with another interpreter name and no python3 on PATH.
    base_python = env.pop('SAANRU_PYTHON', '') or sys.executable
    if os.name == 'posix':
        commands = root / 'commands'
        commands.mkdir()
        marker = root / 'interpreter ran'
        selected = commands / 'chosen python'
        selected.write_text("#!/bin/sh\n: > " + shlex.quote(str(marker)) + "\nexec " +
                            shlex.quote(shutil.which(base_python) or base_python) + ' "$@"\n')
        selected.chmod(0o755)
        saved_path = env['PATH']
        env.update(SAANRU_PYTHON=str(commands / 'missing python'), PATH=str(commands))
        missing = saanru('install', 'pypi', str(local), ok=False)
        assert 'cannot run Python venv' in missing.stderr and not (root / '.saanru/python').exists(), missing
        env['SAANRU_PYTHON'] = selected.name
    else:
        env['SAANRU_PYTHON'] = base_python
    saanru('install', 'pypi', os.path.relpath(local, root / 'src'), cwd=root / 'src')
    if os.name == 'posix':
        assert marker.is_file()
        marker.unlink()
        env.update(PATH=saved_path, SAANRU_PYTHON=str(selected))
    requirements = root / 'interop/python/requirements.txt'
    assert requirements.read_text().splitlines() == ['./vendor wheels/' + local.name]
    requirements.write_text('# project requirements\n' + requirements.read_text())
    saanru('install', 'pypi', 'saanru-py-sample==1.0')
    if os.name == 'posix':
        assert not marker.exists(), 'an existing project environment must be reused'
    assert requirements.read_text() == '# project requirements\nsaanru-py-sample==1.0\n'
    saanru('install', 'pypi', 'saanru-py-sample==1.0')
    initial = requirements.read_bytes()
    saanru('install', 'pypi', 'saanru-py-sample==2.0', ok=False)
    assert requirements.read_bytes() == initial
    shutil.rmtree(root / '.saanru/python')
    saanru('install', 'pypi')
    if os.name == 'posix':
        assert marker.exists(), 'restore must use the selected Python to rebuild the environment'
    env.pop('SAANRU_PYTHON')
    assert saanru('run').stdout == EXPECTED
    saanru('test')
    saanru('build', '-o', str(root / 'app'))
    app = subprocess.run([root / 'app'], cwd=root.parent, capture_output=True, text=True, timeout=120)
    assert (app.returncode, app.stdout) == (0, EXPECTED), (app.stdout, app.stderr)
    interp = saanru('run', '--interp', ok=False)
    assert interp.returncode == 2 and 'extern' in interp.stderr, interp

print('PyPI package install, restore, native calls and errors passed')
