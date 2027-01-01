"""Build an installable standalone app and reload it from a service worker with the server stopped."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from ui_page import Chrome, serve

root = Path(__file__).resolve().parents[2]
compiler = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory(prefix="saanru-web-bundle-") as directory:
    work = Path(directory)
    project = work / "notebook"
    subprocess.run([compiler, "new", "--ui", project], check=True)
    with (project / "saanru.toml").open() as manifest:
        toml = manifest.read()
    (project / "assets").mkdir()
    for name in ["index.html", "APP.wasm", "App.Js", "app.css"]:
        (project / "assets" / name).write_text("resource")
        (project / "saanru.toml").write_text(toml.replace("[app]", f'[app]\nresources = ["assets/{name}"]'))
        result = subprocess.run([compiler, "build", project / "src/main.snru", "--target", "web", "-o", work / "page"],
                                capture_output=True, text=True)
        assert result.returncode == 1 and f"reserved page name `{name}`" in result.stderr, result.stderr
        assert not (work / "page").exists()
    # The same names are safe inside a bundled directory.
    (project / "saanru.toml").write_text(toml.replace("[app]", '[app]\nresources = ["assets"]'))
    (project / "assets" / "café #1.txt").write_text("offline")
    result = subprocess.check_output([compiler, "bundle", project, "--target", "web", "-o", work / "dist", "--json"])
    bundle, = map(Path, json.loads(result)["made"])
    assert (bundle / "assets" / "index.html").read_text() == "resource"
    manifest = json.loads((bundle / "manifest.webmanifest").read_text())
    assert manifest["name"] == "notebook" and manifest["display"] == "standalone"
    assert {"192x192", "512x512"} <= {i["sizes"] for i in manifest["icons"] if (bundle / i["src"]).is_file()}
    worker = bundle / "service-worker.js"
    worker.write_text(worker.read_text().replace("'saanru-app:'", "'krait-app:'"))
    url, server = serve(bundle.parent)
    chrome = Chrome()
    try:
        page = chrome.open(url + "web/")
        page.wait("document.querySelector('input') && navigator.serviceWorker.controller", seconds=60)
        assert page.js("document.querySelector('button').textContent.trim()") == "Add note"
        legacy, = page.js("caches.keys().then(keys => keys.filter(key => key.startsWith('krait-app:' + location.href + ':')))")
        other_scope = legacy.replace("web/:", "web/:other/:")
        page.js(f"caches.open({json.dumps(other_scope)}).then(() => true)")
        page.js("localStorage.setItem('notebook/settings.json', 'legacy settings')")
        # An update waits for the old page, and installation must leave the current app available.
        project_file = project / "src/main.snru"
        project_file.write_text(project_file.read_text().replace("Add note", "Store note"))
        subprocess.run([compiler, "bundle", project, "--target", "web", "-o", work / "dist"], check=True)
        page.js("navigator.serviceWorker.ready.then(reg => reg.update()).then(() => true)")
        page.wait("document.querySelector('button').textContent.trim() === 'Add note'")
        assert page.js("""(async () => { const reg = await navigator.serviceWorker.ready;
            for (let n = 0; n < 300; n++) {
              if (reg.waiting) return true; await new Promise(r => setTimeout(r, 100));
            } return false; })()""")
        # Wait outside the app's scope so a newly opened client cannot keep the old worker active.
        observer = chrome.open(url)
        observer.wait(f"location.href === {json.dumps(url)}")
        page.close()
        assert observer.js(f"""(async () => {{
            for (let n = 0; n < 450; n++) {{
              if (!(await caches.has({json.dumps(legacy)}))) return true;
              await new Promise(resolve => setTimeout(resolve, 100));
            }} return false; }})()""")
        observer.close()
        page = chrome.open(url + "web/")
        page.wait("document.querySelector('button')?.textContent.trim() === 'Store note'", seconds=45)
        keys = page.js("caches.keys()")
        assert legacy not in keys and other_scope in keys
        assert len([key for key in keys if key.startswith(f"saanru-app:{url}web/:")]) == 1
        assert page.js("localStorage.getItem('notebook/settings.json')") == "legacy settings"
        server.shutdown()
        server.server_close()
        page.call("Network.enable")
        page.call("Network.emulateNetworkConditions", offline=True, latency=0, downloadThroughput=0, uploadThroughput=0)
        page.call("Page.navigate", url="about:blank")
        page.wait("location.href === 'about:blank'")
        page.call("Page.navigate", url=url + "web/")
        page.wait("document.querySelector('input') && navigator.serviceWorker.controller", seconds=30)
        page.js("""let input = document.querySelector('input'); input.value = 'Offline note';
                   input.dispatchEvent(new Event('input', {bubbles: true}));""")
        page.wait("!document.querySelector('button').disabled")
        page.js("document.querySelector('button').click()")
        page.wait("document.body.innerText.includes('Offline note')")
        assert page.js("fetch('assets/caf%C3%A9%20%231.txt').then(r=>r.text())") == "offline"
        print("manifest, icons, cache migration, settings, offline navigation, editing and encoded resource URL passed")
    finally:
        chrome.close()
        server.shutdown()
        server.server_close()
