#!/usr/bin/env python3
"""Build and verify a real Android APK. --device SERIAL also drives an authorized test device."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time
import xml.etree.ElementTree as ET
import zipfile

ROOT = Path(__file__).resolve().parents[2]
ID = 'org.saanrulang.test.notebook'
HOST = 'org.saanrulang.webhost.SaanruActivity'


def call(argv, **kw):
    p = subprocess.run([str(a) for a in argv], capture_output=True, **kw)
    if p.returncode:
        raise AssertionError((argv, p.returncode, p.stdout.decode(errors='replace'), p.stderr.decode(errors='replace')))
    return p.stdout


def android_tools():
    sdk = Path(os.environ.get('ANDROID_HOME') or os.environ['ANDROID_SDK_ROOT'])
    candidates = [d for d in (sdk / 'build-tools').iterdir() if re.fullmatch(r'\d+(\.\d+)*', d.name)
                  and all((d / f).exists() for f in ('aapt2','d8','zipalign','apksigner'))]
    return max(candidates, key=lambda d: tuple(map(int, d.name.split('.'))))


def device_check(serial, apk, app_id=ID):
    def adb(*args):
        return call(['adb', '-s', serial, *args]).decode(errors='replace')
    name = adb('shell','pm','list','packages',app_id)
    if f'package:{app_id}' in name.splitlines():
        raise RuntimeError(f'test package {app_id} already exists on {serial}; choose an unused test device')
    adb('install',apk)
    try:
        adb('shell','am','start','-W','-n',f'{app_id}/{HOST}')
        def find(label='', role='', limit=30):
            start=time.monotonic()
            xml=''
            while time.monotonic()-start<limit:
                path='/data/local/tmp/saanru-notebook.xml'
                adb('shell','rm','-f',path)
                # On API 37 the helper can exit 137 after reporting a successful dump.
                # Accept only a fresh, complete hierarchy from this invocation.
                result=subprocess.run(['adb','-s',serial,'shell','uiautomator','dump',path],capture_output=True)
                if result.returncode and b'dumped to:' not in result.stdout:
                    time.sleep(0.25)
                    continue
                xml=adb('shell','cat',path)
                try: tree=ET.fromstring(xml)
                except ET.ParseError: continue
                for n in tree.iter('node'):
                    attrs=n.attrib
                    if role and attrs.get('class')!=role: continue
                    if label and label.lower() not in (attrs.get('text','')+' '+attrs.get('content-desc','')).lower(): continue
                    return attrs
            raise AssertionError((label,role,xml))
        def tap(node):
            x1,y1,x2,y2=map(int,re.findall(r'\d+',node['bounds']))
            adb('shell','input','tap',(x1+x2)//2,(y1+y2)//2)
        tap(find(role='android.widget.EditText'))
        adb('shell','input','text','Orchid')
        tap(find('Add note'))
        find('Orchid',role='android.widget.TextView')
        print('Android WebView accepted input and rendered the new note in its accessibility tree.')
    finally:
        adb('shell','rm','-f','/data/local/tmp/saanru-notebook.xml')
        adb('uninstall',app_id)


def browser_check(apk, work):
    # A desktop run of the exact archived payload can be used before a device
    # is attached. The device check additionally exercises Activity and WebView.
    import sys
    sys.path.insert(0, str(ROOT / 'tests/web'))
    from ui_page import Chrome, serve
    with zipfile.ZipFile(apk) as source:
        for name in source.namelist():
            if name.startswith('assets/web/'):
                source.extract(name, work)
    url, server = serve(work / 'assets/web')
    chrome = Chrome()
    try:
        page = chrome.open(url)
        page.wait("document.querySelector('input') && document.querySelector('button')", seconds=30)
        page.js("let i=document.querySelector('input'); i.value='Orchid'; i.dispatchEvent(new Event('input',{bubbles:true}))")
        page.wait("!document.querySelector('button').disabled")
        page.js("document.querySelector('button').click()")
        page.wait("document.body.innerText.includes('Orchid')")
    finally:
        chrome.close()
        server.shutdown()
        server.server_close()
    print('Desktop Chromium loaded the APK payload and added a note.')


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('compiler',type=Path)
    p.add_argument('--device',metavar='SERIAL')
    p.add_argument('--browser',action='store_true',help='exercise the packaged Wasm and DOM with desktop Chromium')
    args=p.parse_args()
    k=args.compiler.resolve()
    tools=android_tools()
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        app=root/'starter'
        shutil.copytree(ROOT/'examples/ui/starter',app)
        manifest=app/'saanru.toml'
        manifest.write_text(re.sub(r'(?m)^id = "[^"]+"',f'id = "{ID}"',manifest.read_text()))
        key=root/'keys/debug.keystore'
        env=dict(os.environ, SAANRU_ANDROID_DEBUG_KEYSTORE=str(key))
        out=root/'dist'
        command=[k,'bundle',app,'--target','android','-o',out]
        certificates=[]
        for i in range(2):
            call(command,env=env)
            apk=out/'android/notebook.apk'
            cert=call([tools/'apksigner','verify','--verbose','--print-certs',apk]).decode()
            certificates.append(re.search(r'certificate SHA-256 digest: (\w+)',cert)[1])
            call([tools/'zipalign','-c','4',apk])
            contents=call([tools/'aapt2','dump','badging',apk]).decode()
            minimum = re.search(r"(?m)^(?:sdkVersion|minSdkVersion):'(\d+)'$", contents)
            assert ID in contents and HOST in contents and minimum and minimum[1] == '24', contents
            assert 'android.permission.INTERNET' not in contents, contents
            with zipfile.ZipFile(apk) as z:
                assert z.read('classes.dex').startswith(b'dex\n') and z.read('assets/web/app.wasm').startswith(b'\0asm')
                assert b'<html' in z.read('assets/web/index.html') and 'assets/web/app.js' in z.namelist()
                assert not any(n.endswith('.keystore') for n in z.namelist())
        assert certificates[0]==certificates[1] and key.is_file()
        before=hashlib.sha256(apk.read_bytes()).digest()
        assert subprocess.run(command, env=dict(env,ANDROID_HOME=str(root/'missing')),capture_output=True).returncode!=0
        assert hashlib.sha256(apk.read_bytes()).digest()==before
        print('Two signed, aligned APK builds passed. Manifest, DEX, Wasm, bundled assets, update certificate and recovery checked.')
        if args.browser: browser_check(apk,root / 'extracted')
        if args.device: device_check(args.device,apk)


if __name__=='__main__':
    main()
