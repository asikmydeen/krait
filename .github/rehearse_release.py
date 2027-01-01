"""Install one packaged compiler through its release installer."""
import os
import shutil
import subprocess
import sys
import tarfile
import zipfile
from functools import partial
from hashlib import sha256
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread


def main(asset, target):
    windows = sys.platform == "win32"
    binary = "saanru.exe" if windows else "saanru"
    installer = "install.ps1" if windows else "install.sh"
    archive = Path("dist") / (asset + (".zip" if windows else ".tar.gz"))
    built_bytes = (Path("target") / target / "release" / binary).read_bytes()
    license_bytes = Path("LICENSE").read_bytes()
    if windows:
        with zipfile.ZipFile(archive) as package:
            assert sorted(package.namelist()) == ["LICENSE", binary]
            assert package.read("LICENSE") == license_bytes
            assert package.read(binary) == built_bytes
    else:
        with tarfile.open(archive) as package:
            assert sorted(package.getnames()) == ["LICENSE", binary]
            assert package.extractfile("LICENSE").read() == license_bytes
            assert package.extractfile(binary).read() == built_bytes

    with TemporaryDirectory(prefix="saanru-release-") as work:
        root = Path(work)
        stage = root / "assets"
        stage.mkdir()
        shutil.copyfile(archive, stage / archive.name)
        shutil.copyfile(installer, stage / installer)
        digest = sha256(archive.read_bytes()).hexdigest()
        (stage / "SHA256SUMS").write_text(f"{digest}  {archive.name}\n", encoding="ascii")
        installed = root / "installed compiler"

        with ThreadingHTTPServer(("127.0.0.1", 0), partial(SimpleHTTPRequestHandler, directory=stage)) as server:
            thread = Thread(target=server.serve_forever)
            thread.start()
            try:
                url = f"http://127.0.0.1:{server.server_port}"
                if windows:
                    command = [
                        "pwsh", "-NoProfile", "-File", stage / installer, "-BaseUrl", url,
                        "-Target", target, "-Dir", installed, "-NoModifyPath",
                    ]
                else:
                    command = [
                        "sh", stage / installer, "--base-url", url, "--target", target,
                        "--dir", installed, "--no-modify-path",
                    ]
                env = {key: value for key, value in os.environ.items() if not key.startswith("SAANRU_")}
                # A missing archive must fail even when the runner has Cargo.
                env["SAANRU_REPO_URL"] = "http://127.0.0.1:1"
                run = subprocess.run(command, cwd=root, env=env, capture_output=True, text=True, timeout=120)
                print(run.stdout, end="")
                print(run.stderr, end="", file=sys.stderr)
                run.check_returncode()
                assert "Checksum verified" in run.stdout, run.stdout
            finally:
                server.shutdown()
                thread.join()

        exe = installed / binary
        assert exe.read_bytes() == built_bytes
        version = subprocess.check_output([exe, "version"], cwd=root, text=True).strip()
        expected = subprocess.check_output([Path("target").resolve() / target / "release" / binary, "version"], text=True).strip()
        assert version == expected and version.startswith("saanru "), version


if __name__ == "__main__":
    main(*sys.argv[1:])
