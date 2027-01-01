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
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from threading import Thread


def write_checksum(archive):
    digest = sha256(archive.read_bytes()).hexdigest()
    archive.with_name("SHA256SUMS").write_text(f"{digest}  {archive.name}\n", encoding="ascii")


def write_invalid_archive(archive, binary, windows):
    if windows:
        with zipfile.ZipFile(archive, "w") as package:
            package.writestr(binary, b"not a Windows executable\n")
    else:
        # A valid shell program whose version invocation fails on every Unix runner.
        payload = b"#!/bin/sh\nexit 13\n"
        member = tarfile.TarInfo(binary)
        member.mode = 0o755
        member.size = len(payload)
        with tarfile.open(archive, "w:gz") as package:
            package.addfile(member, BytesIO(payload))
    write_checksum(archive)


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
        staged_archive = stage / archive.name
        shutil.copyfile(archive, staged_archive)
        shutil.copyfile(installer, stage / installer)
        write_checksum(staged_archive)
        installed = root / "installed compiler"
        installer_temps = root / "installer temps"
        installer_temps.mkdir()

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
                for name in ("TMPDIR", "TMP", "TEMP"):
                    env[name] = str(installer_temps)
                run = subprocess.run(command, cwd=root, env=env, capture_output=True, text=True, timeout=120)
                print(run.stdout, end="")
                print(run.stderr, end="", file=sys.stderr)
                run.check_returncode()
                assert "Checksum verified" in run.stdout, run.stdout
                assert (installed / binary).read_bytes() == built_bytes

                # Reinstall also exercises the Windows replacement of an existing file.
                upgrade = subprocess.run(command, cwd=root, env=env, capture_output=True, text=True, timeout=120)
                assert upgrade.returncode == 0, upgrade.stdout + upgrade.stderr
                assert "Checksum verified" in upgrade.stdout, upgrade.stdout
                assert (installed / binary).read_bytes() == built_bytes

                write_invalid_archive(staged_archive, binary, windows)
                bad = subprocess.run(command, cwd=root, env=env, capture_output=True, text=True, timeout=120)
                assert bad.returncode != 0, bad.stdout
                assert "Checksum verified" in bad.stdout, bad.stdout
                assert "cannot run the staged compiler" in bad.stderr, bad.stderr
                assert sorted(entry.name for entry in installed.iterdir()) == [binary]
                assert not list(installer_temps.glob("saanru-install*"))
                print("An invalid executable left the existing installation intact.")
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
